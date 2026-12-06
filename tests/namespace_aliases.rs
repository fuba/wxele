use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Element, Package},
    model::*,
};
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-alias-{}-{}",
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
fn rename(e: &mut Element, old: &str, new: &str) {
    if let Some(local) = e.name.strip_prefix(&format!("{old}:")) {
        e.name = format!("{new}:{local}");
    }
    for (k, _) in &mut e.attrs {
        if *k == format!("xmlns:{old}") {
            *k = format!("xmlns:{new}");
        } else if let Some(local) = k.strip_prefix(&format!("{old}:")) {
            *k = format!("{new}:{local}");
        }
    }
    for c in e.elements_mut() {
        rename(c, old, new);
    }
}
fn parse(text: &str) -> Element {
    let mut p = Package::default();
    p.parts.insert("xml".into(), text.as_bytes().to_vec());
    p.get("xml").unwrap()
}
fn check_xml(p: &Package) {
    use quick_xml::{events::Event, name::ResolveResult};
    for (name, bytes) in &p.parts {
        if !name.ends_with(".xml") && !name.ends_with(".rels") {
            continue;
        }
        let mut r = quick_xml::NsReader::from_reader(bytes.as_slice());
        loop {
            let (ns, event) = r.read_resolved_event().unwrap();
            assert!(!matches!(ns, ResolveResult::Unknown(_)), "{name}");
            if let Event::Start(e) | Event::Empty(e) = &event {
                let mut keys = std::collections::BTreeSet::new();
                for a in e.attributes() {
                    let a = a.unwrap();
                    let (ns, local) = r.resolver().resolve_attribute(a.key);
                    assert!(
                        !matches!(ns, ResolveResult::Unknown(_)),
                        "{name}: {:?}",
                        a.key
                    );
                    let ns = if let ResolveResult::Bound(n) = ns {
                        n.0
                    } else {
                        ""
                    };
                    assert!(
                        keys.insert((ns.to_string(), local.as_ref().to_string())),
                        "duplicate expanded attribute in {name}"
                    );
                }
            }
            if matches!(event, Event::Eof) {
                break;
            }
        }
    }
}
#[test]
fn attribute_aliases_follow_nested_scope_and_set_preserves_the_original_prefix() {
    let text = format!(
        "<root xmlns:r=\"{R}\" xmlns:q=\"{R}\"><item q:id=\"one\"/><item xmlns:q=\"urn:other\" q:id=\"foreign\" r:id=\"two\"/><item xmlns:r=\"urn:foreign\" q:id=\"three\" r:id=\"foreign\"/><item q:id=\"four\"/></root>"
    );
    let mut xml = parse(&text);
    let items: Vec<_> = xml.elements().collect();
    assert_eq!(
        items
            .iter()
            .map(|e| e.attr("r:id").unwrap())
            .collect::<Vec<_>>(),
        ["one", "two", "three", "four"]
    );
    let item = xml.elements_mut().next().unwrap();
    item.set("r:id", "changed");
    assert_eq!(item.attr("q:id"), Some("changed"));
    assert!(!item.attrs.iter().any(|(k, _)| k == "r:id"));
    item.attrs.retain(|(k, _)| k != "q:id");
    item.set("r:id", "new");
    item.set("r:id", "newer");
    assert_eq!(item.attrs.iter().filter(|(k, _)| k == "r:id").count(), 1);
    assert_eq!(
        parse(&String::from_utf8(xml.bytes()).unwrap())
            .elements()
            .next()
            .unwrap()
            .attr("r:id"),
        Some("newer")
    );
}
#[test]
fn workbook_relationship_attribute_alias_opens_and_survives_save() {
    let t = Temp::new();
    let path = t.0.join("alias.xlsx");
    let mut d = Document::new(Kind::Spreadsheet);
    let Content::Sheets(s) = &mut d.content else {
        panic!()
    };
    s[0].cells.insert(
        "A1".into(),
        Cell {
            input: "=2+3".into(),
            ..Default::default()
        },
    );
    s[0].cells.insert(
        "B1".into(),
        Cell {
            input: "4".into(),
            ..Default::default()
        },
    );
    let mut png = vec![];
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new(&mut png),
        &[200, 40, 80, 255],
        1,
        1,
        image::ExtendedColorType::Rgba8,
    )
    .unwrap();
    s[0].pictures.push(Picture {
        name: "別名接頭辞の画像".into(),
        data: png.into(),
        grayscale: None,
        bilevel_thresholds: Vec::new(),
        alpha_multipliers: Vec::new(),
        alpha_effects: Vec::new(),
        color_pipeline: None,
        anchor: DrawingAnchor::Absolute {
            x: 20.,
            y: 60.,
            width: 30.,
            height: 30.,
        },
        rotation: 0.,
        crop: [0.; 4],
        flip_horizontal: false,
        flip_vertical: false,
        source_part: None,
        source_id: None,
        hidden: false,
        skip_print: false,
        z_order: 0,
    });
    let mut chart: Chart =
        serde_json::from_value(serde_json::json!({"title":"グラフ","kind":"棒","range":"A1:B1"}))
            .unwrap();
    chart.anchor = Some(DrawingAnchor::Absolute {
        x: 20.,
        y: 100.,
        width: 300.,
        height: 200.,
    });
    s[0].charts.push(chart);
    formats::save(&mut d, &path).unwrap();
    let mut p = Package::read(&path).unwrap();
    let names: Vec<_> = p
        .parts
        .keys()
        .filter(|n| n.ends_with(".xml"))
        .cloned()
        .collect();
    for name in names {
        let mut root = p.get(&name).unwrap();
        rename(&mut root, "r", "link");
        p.put(&name, &root);
    }
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        let Content::Sheets(s) = &d.content else {
            panic!()
        };
        assert_eq!(s[0].cells["A1"].value, "5");
        assert_eq!(s[0].pictures.len(), 1);
        assert_eq!(s[0].charts.len(), 1);
        let Content::Sheets(s) = &mut d.content else {
            panic!()
        };
        s[0].pictures[0].flip_horizontal = true;
        check_xml(&Package::read(&path).unwrap());
    }
}
#[test]
fn word_alias_attributes_preserve_fonts_page_geometry_and_edits() {
    let t = Temp::new();
    let path = t.0.join("alias.docx");
    let mut d = Document::new(Kind::Document);
    d.content = Content::Text(vec![Paragraph {
        format: Default::default(),
        page_break_before: false,
        text: "日本語 / 中文 / 한국어 / Tiếng Việt 😀".into(),
        style: Style {
            bold: true,
            italic: true,
            size: 18.,
            font: "Yu Gothic".into(),
            ..Default::default()
        },
    }]);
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
    formats::save(&mut d, &path).unwrap();
    let mut p = Package::read(&path).unwrap();
    let mut root = p.get("word/document.xml").unwrap();
    rename(&mut root, "w", "word");
    root.set("xmlns:foreign", "urn:foreign");
    root.set(
        "xmlns:mc",
        "http://schemas.openxmlformats.org/markup-compatibility/2006",
    );
    root.set("mc:Ignorable", "foreign");
    root.child_mut("body").unwrap().push(
        Element::value("foreign:p", "foreign paragraph must stay")
            .with("xmlns:foreign", "urn:foreign"),
    );
    p.put("word/document.xml", &root);
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    assert_eq!(d.print.size(), (700., 400.));
    let Content::Text(ps) = &mut d.content else {
        panic!()
    };
    assert!(ps[0].style.bold && ps[0].style.italic);
    assert_eq!(ps[0].style.size, 18.);
    assert_eq!(ps[0].style.font, "Yu Gothic");
    ps[0].text = "編集済みの日本語 😀".into();
    ps[0].style.size = 24.;
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        check_xml(&Package::read(&path).unwrap());
        d = formats::open(&path).unwrap();
        let Content::Text(ps) = &d.content else {
            panic!()
        };
        assert_eq!(ps.len(), 1);
        assert!(
            Package::read(&path)
                .unwrap()
                .get("word/document.xml")
                .unwrap()
                .text()
                .contains("foreign paragraph must stay")
        );
        assert_eq!(ps[0].text, "編集済みの日本語 😀");
        assert_eq!(ps[0].style.size, 24.);
        assert_eq!(d.print.size(), (700., 400.));
    }
    let before = std::fs::read(&path).unwrap();
    let Content::Text(ps) = &mut d.content else {
        panic!()
    };
    ps.push(Paragraph {
        format: Default::default(),
        page_break_before: false,
        text: "追加の段落".into(),
        style: Style::default(),
    });
    assert!(formats::save(&mut d, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}
#[test]
fn powerpoint_reads_and_edits_drawingml_aliases_without_treating_foreign_a_as_text() {
    let t = Temp::new();
    let path = t.0.join("alias.pptx");
    let mut d = Document::new(Kind::Presentation);
    d.content = Content::Slides(vec![Slide {
        background: None,
        inherited_background: None,
        hidden: false,
        title: "見出し 😀".into(),
        body: "日本語\nTiếng Việt".into(),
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
    }]);
    formats::save(&mut d, &path).unwrap();
    let mut p = Package::read(&path).unwrap();
    let Content::Slides(slides) = &d.content else {
        panic!()
    };
    let part = slides[0].source_part.clone().unwrap();
    let mut root = p.get("ppt/presentation.xml").unwrap();
    rename(&mut root, "r", "link");
    p.put("ppt/presentation.xml", &root);
    let mut slide = p.get(&part).unwrap();
    rename(&mut slide, "a", "draw");
    let mut ext = Element::new("p:extLst");
    let mut item = Element::new("p:ext").with("uri", "urn:wxele:alias-test");
    item.push(Element::value("a:p", "foreign text must stay").with("xmlns:a", "urn:foreign"));
    ext.push(item);
    slide.push(ext);
    p.put(&part, &slide);
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    let Content::Slides(slides) = &mut d.content else {
        panic!()
    };
    assert_eq!(slides[0].title, "見出し 😀");
    assert_eq!(slides[0].body, "日本語\nTiếng Việt");
    slides[0].title = "編集した見出し 😀".into();
    slides[0].body = "中文\n한국어\nTiếng Việt".into();
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        let p = Package::read(&path).unwrap();
        check_xml(&p);
        let raw = p.get(&part).unwrap();
        assert!(raw.text().contains("foreign text must stay"));
        d = formats::open(&path).unwrap();
        let Content::Slides(slides) = &d.content else {
            panic!()
        };
        assert_eq!(slides[0].title, "編集した見出し 😀");
        assert_eq!(slides[0].body, "中文\n한국어\nTiếng Việt");
    }
}
