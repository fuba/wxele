use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Package},
    layout::{self, Draw, Page, PrintScope, TextEngine},
    model::*,
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-header-follow-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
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
fn sheet(d: &mut Document) -> &mut Sheet {
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    &mut ss[0]
}
fn book() -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    let s = sheet(&mut d);
    s.default_column_width = 30.;
    s.print.custom_paper = Some([400., 600.]);
    s.print.range = "A1:B1".into();
    s.print.fit_width = false;
    s.print.scale = 0.5;
    s.print.grid = false;
    s.print.margins = Some(PageMargins {
        left: 80.,
        right: 40.,
        top: 70.,
        bottom: 70.,
        header: 12.,
        footer: 18.,
    });
    s.print.header = "&L&20&KFF0000&UMMMM&U&C&20&K00AA00MMMM&R&20&K0000FFMMMM".into();
    s.print.footer = "&L&20&KFF0000&UMMMM&U".into();
    d
}
fn glyphs(p: &Page, color: [u8; 3]) -> Vec<&layout::Glyph> {
    p.draws
        .iter()
        .filter_map(|d| {
            if let Draw::Glyph(g) = d {
                if g.color == color { Some(g) } else { None }
            } else {
                None
            }
        })
        .collect()
}
#[test]
fn manual_scale_changes_fonts_decorations_and_footer_height_but_keeps_physical_margins() {
    let mut d = book();
    let mut e = TextEngine::default();
    let scaled = layout::pages(&d, &mut e).unwrap();
    assert!(
        glyphs(&scaled[0], [255, 0, 0])
            .iter()
            .all(|g| g.size == 10.)
    );
    assert!((glyphs(&scaled[0], [255, 0, 0])[0].x - 80.).abs() < 0.01);
    sheet(&mut d).print.header_scale_with_doc = false;
    let fixed = layout::pages(&d, &mut e).unwrap();
    assert!(glyphs(&fixed[0], [255, 0, 0]).iter().all(|g| g.size == 20.));
    let lines = |p: &Page| {
        p.draws
            .iter()
            .filter_map(|d| {
                if let Draw::Line { width, color, .. } = d {
                    if *color == [255, 0, 0] {
                        Some(*width)
                    } else {
                        None
                    }
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(lines(&scaled[0]).len(), 2);
    for (a, b) in lines(&scaled[0]).iter().zip(lines(&fixed[0])) {
        assert!((a * 2. - b).abs() < 0.001);
    }
    let footer_scaled = glyphs(&scaled[0], [255, 0, 0]).last().unwrap().y;
    let footer_fixed = glyphs(&fixed[0], [255, 0, 0]).last().unwrap().y;
    assert!(footer_scaled > footer_fixed);
    assert!(footer_scaled < 582. && footer_fixed < 582.);
}
#[test]
fn independent_margins_use_normal_horizontal_margins_and_recenter_asymmetric_headers() {
    let mut d = book();
    sheet(&mut d).print.header_scale_with_doc = false;
    let mut e = TextEngine::default();
    let aligned = layout::pages(&d, &mut e).unwrap();
    sheet(&mut d).print.header_align_with_margins = false;
    let normal = layout::pages(&d, &mut e).unwrap();
    assert!((glyphs(&normal[0], [255, 0, 0])[0].x - 50.4).abs() < 0.001);
    assert!(
        (glyphs(&aligned[0], [0, 170, 0])[0].x - glyphs(&normal[0], [0, 170, 0])[0].x - 20.).abs()
            < 0.001
    );
    assert!(
        (glyphs(&aligned[0], [0, 0, 255])[0].x - glyphs(&normal[0], [0, 0, 255])[0].x - 10.4).abs()
            < 0.001
    );
    assert!(
        (glyphs(&aligned[0], [255, 0, 0])[0].y - glyphs(&normal[0], [255, 0, 0])[0].y).abs()
            < 0.001
    );
}
#[test]
fn fit_scales_follow_each_print_area_and_selected_sheet_or_selection_without_mutating_document() {
    let mut d = book();
    let s = sheet(&mut d);
    s.print.range = "A1:B1,D1:W1".into();
    s.print.fit_width = true;
    s.print.fit_pages = Some([1, 0]);
    s.print.scale = 0.25;
    s.print.margins.as_mut().unwrap().left = 60.;
    s.print.margins.as_mut().unwrap().right = 60.;
    let mut other = s.clone();
    other.name = "Other".into();
    other.print.range = "A1:B1".into();
    other.print.fit_width = false;
    other.print.scale = 0.75;
    if let Content::Sheets(ss) = &mut d.content {
        ss.push(other);
    }
    let before = serde_json::to_value(&d.content).unwrap();
    let mut e = TextEngine::default();
    let pages = layout::pages(&d, &mut e).unwrap();
    assert_eq!(pages.len(), 3);
    for (p, size) in pages.iter().zip([20., 9.2, 15.]) {
        assert!((glyphs(p, [255, 0, 0])[0].size - size).abs() < 0.001);
    }
    let selected = layout::pages_for(&d, &mut e, PrintScope::Sheet(1)).unwrap();
    assert_eq!(selected.len(), 1);
    assert_eq!(glyphs(&selected[0], [255, 0, 0])[0].size, 15.);
    let selected = layout::pages_for(
        &d,
        &mut e,
        PrintScope::Selection {
            sheet: 0,
            area: (1, 1, 1, 2),
        },
    )
    .unwrap();
    assert_eq!(selected.len(), 1);
    assert_eq!(glyphs(&selected[0], [255, 0, 0])[0].size, 20.);
    assert_eq!(serde_json::to_value(&d.content).unwrap(), before);
}
#[test]
fn xlsx_flags_and_unknown_attributes_roundtrip_and_old_json_defaults_are_true() {
    let t = Temp::new();
    let path = t.0.join("flags.xlsx");
    let mut d = book();
    let p = &mut sheet(&mut d).print;
    p.header_scale_with_doc = false;
    p.header_align_with_margins = false;
    formats::save(&mut d, &path).unwrap();
    let Content::Sheets(ss) = &d.content else {
        panic!()
    };
    let part = ss[0].source_part.clone().unwrap();
    let mut pkg = Package::read(&path).unwrap();
    let mut root = pkg.get(&part).unwrap();
    root.child_mut("headerFooter")
        .unwrap()
        .set("sentinel", "keep");
    pkg.put(&part, &root);
    pkg.write(&path).unwrap();
    d = formats::open(&path).unwrap();
    for _ in 0..2 {
        assert!(
            !sheet(&mut d).print.header_scale_with_doc
                && !sheet(&mut d).print.header_align_with_margins
        );
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
    }
    let root = Package::read(&path).unwrap().get(&part).unwrap();
    let hf = root.child("headerFooter").unwrap();
    assert_eq!(hf.attr("scaleWithDoc"), Some("0"));
    assert_eq!(hf.attr("alignWithMargins"), Some("0"));
    assert_eq!(hf.attr("sentinel"), Some("keep"));
    let mut json = serde_json::to_value(PrintSettings::default()).unwrap();
    json.as_object_mut()
        .unwrap()
        .remove("header_scale_with_doc");
    json.as_object_mut()
        .unwrap()
        .remove("header_align_with_margins");
    let p: PrintSettings = serde_json::from_value(json).unwrap();
    assert!(p.header_scale_with_doc && p.header_align_with_margins);
}
#[test]
fn xls_extension_roundtrips_unicode_variants_flags_and_vector_pdf() {
    let t = Temp::new();
    let path = t.0.join("variants.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    let s = sheet(&mut d);
    s.print.range = "A1:C1".into();
    s.print.fit_width = false;
    s.print.scale = 0.5;
    s.print.column_breaks = vec![1, 2];
    s.print.header = "ODD&P".into();
    s.print.header_scale_with_doc = false;
    s.print.header_align_with_margins = false;
    s.print.header_footer_variants = Some(HeaderFooterVariants {
        different_first: true,
        different_odd_even: true,
        first_header: "FIRST日本語😀&P".into(),
        first_footer: "First foot".into(),
        even_header: "EVEN中文&P".into(),
        even_footer: "Even foot".into(),
        ..Default::default()
    });
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        let s = sheet(&mut d);
        assert!(!s.print.header_scale_with_doc && !s.print.header_align_with_margins);
        assert_eq!(
            s.print
                .header_footer_variants
                .as_ref()
                .unwrap()
                .first_header,
            "FIRST日本語😀&P"
        );
    }
    let mut e = TextEngine::default();
    let pages = layout::pages(&d, &mut e).unwrap();
    assert_eq!(pages.len(), 3);
    for (p, expected) in pages.iter().zip(["FIRST日本語😀1", "EVEN中文2", "ODD3"]) {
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
        assert!(text.contains(expected), "{text}");
    }
    let pdf = t.0.join("variants.pdf");
    assert_eq!(wxele::pdf::export(&pages, &mut e, &pdf).unwrap(), 0);
}
#[test]
fn xls_inactive_nonempty_or_overlong_variant_refuses_save_atomically() {
    let t = Temp::new();
    let path = t.0.join("atomic.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    formats::save(&mut d, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    for v in [
        HeaderFooterVariants {
            first_header: "Dormant".into(),
            ..Default::default()
        },
        HeaderFooterVariants {
            different_first: true,
            first_header: "😀".repeat(128),
            ..Default::default()
        },
    ] {
        let mut invalid = d.clone();
        sheet(&mut invalid).print.header_footer_variants = Some(v);
        assert!(formats::save(&mut invalid, &path).is_err());
        assert!(std::fs::read(&path).unwrap() == bytes);
    }
}
#[test]
fn narrow_paper_falls_back_to_sheet_margins_for_independent_header() {
    for scale in [f32::NAN, f32::INFINITY] {
        let mut bad = book();
        sheet(&mut bad).print.scale = scale;
        assert!(
            layout::pages(&bad, &mut TextEngine::default())
                .unwrap_err()
                .contains("倍率")
        );
    }
    let mut d = book();
    let p = &mut sheet(&mut d).print;
    p.custom_paper = Some([80., 200.]);
    p.margins = Some(PageMargins {
        left: 10.,
        right: 10.,
        top: 40.,
        bottom: 40.,
        header: 5.,
        footer: 5.,
    });
    p.header_align_with_margins = false;
    p.header.clear();
    p.footer.clear();
    let mut e = TextEngine::default();
    assert!(layout::pages(&d, &mut e).is_ok());
    sheet(&mut d).print.header = "Text".into();
    let independent = layout::pages(&d, &mut e).unwrap();
    assert!(independent[0].draws.iter().any(|draw| {
        matches!(
            draw,
            Draw::Clip {
                x: 10.,
                y: 0.,
                w: 60.,
                ..
            }
        )
    }));
    sheet(&mut d).print.header_align_with_margins = true;
    assert!(layout::pages(&d, &mut e).is_ok());
}
