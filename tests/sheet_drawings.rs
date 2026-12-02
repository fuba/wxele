use image::ImageEncoder;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Element, Node, Package},
    layout::{self, TextEngine},
    model::*,
    sheet_edit::{self, Action, Axis},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-sheet-drawings-{}-{}",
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
fn sheet(d: &Document) -> &Sheet {
    let Content::Sheets(s) = &d.content else {
        panic!()
    };
    &s[0]
}
fn sheet_mut(d: &mut Document) -> &mut Sheet {
    let Content::Sheets(s) = &mut d.content else {
        panic!()
    };
    &mut s[0]
}
fn drawing(p: &Package) -> String {
    p.parts
        .keys()
        .find(|p| p.starts_with("xl/drawings/") && p.ends_with(".xml") && !p.contains("/_rels/"))
        .unwrap()
        .clone()
}
fn fixture(t: &Temp, mode: &str) -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    let s = sheet_mut(&mut d);
    s.default_row_height = 12.;
    s.default_column_width = 30.;
    s.heights.insert(4, 24.);
    s.hidden_rows.insert(7);
    s.widths.insert(4, 50.);
    s.hidden_columns.insert(5);
    s.print.range = "A1:M20".into();
    s.print.fit_width = false;
    s.print.grid = false;
    let anchor = DrawingAnchor::TwoCell {
        from: AnchorPoint {
            row: 3,
            column: 3,
            x_offset: 3.,
            y_offset: 4.,
        },
        to: AnchorPoint {
            row: 8,
            column: 6,
            x_offset: 2.,
            y_offset: 5.,
        },
    };
    let mut bytes = vec![];
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(
            &[255, 0, 0, 255, 0, 0, 255, 255],
            2,
            1,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    s.pictures.push(Picture {
        name: "日本語・越南 ngữ 😀".into(),
        data: bytes.into(),
        grayscale: None,
        bilevel_thresholds: Vec::new(),
        alpha_multipliers: Vec::new(),
        alpha_effects: Vec::new(),
        color_pipeline: None,
        anchor: anchor.clone(),
        rotation: 0.,
        crop: [0.; 4],
        flip_horizontal: true,
        flip_vertical: false,
        source_part: None,
        source_id: None,
        hidden: false,
        skip_print: false,
        z_order: 0,
    });
    let mut shape = Shape::new("図形", "rect", anchor, 1);
    shape.text[0].text = "移動・伸縮 漢字 한글 Tiếng Việt 😀".into();
    s.shapes.push(shape);
    let p = t.0.join("source.xlsx");
    formats::save(&mut d, &p).unwrap();
    let mut package = Package::read(&p).unwrap();
    let part = drawing(&package);
    let mut xml = package.get(&part).unwrap();
    for node in xml.elements_mut() {
        node.set("editAs", mode);
        node.set("preserved-anchor", "original");
        if let Some(sp) = node.child_mut("sp") {
            sp.child_mut("spPr")
                .unwrap()
                .child_mut("xfrm")
                .unwrap()
                .set("preserved-transform", "original");
        }
    }
    package.put(&part, &xml);
    package.write(&p).unwrap();
    formats::open(&p).unwrap()
}
fn assert_bounds(d: &Document, expected: [f32; 4]) {
    let s = sheet(d);
    assert_eq!(s.pictures.len(), 1);
    assert_eq!(s.shapes.len(), 1);
    for anchor in [&s.pictures[0].anchor, &s.shapes[0].anchor] {
        let actual = anchor.bounds(s).unwrap();
        for (a, b) in actual.into_iter().zip(expected) {
            assert!((a - b).abs() < 0.01, "{actual:?} != {expected:?}");
        }
    }
}
fn save_and_compare(d: &mut Document, t: &Temp, name: &str) {
    let mut engine = TextEngine::default();
    let pages = layout::pages(d, &mut engine).unwrap();
    let baseline: Vec<_> = pages.iter().map(|p| engine.raster(p, 1.)).collect();
    let path = t.0.join(format!("{name}.xlsx"));
    formats::save(d, &path).unwrap();
    *d = formats::open(&path).unwrap();
    assert!(sheet(d).source_drawings_supported);
    let pages = layout::pages(d, &mut engine).unwrap();
    assert_eq!(pages.len(), baseline.len());
    for (p, raster) in pages.iter().zip(baseline) {
        assert_eq!(engine.raster(p, 1.), raster);
    }
    let package = Package::read(&path).unwrap();
    let xml = package.get(&drawing(&package)).unwrap();
    for node in xml.elements() {
        assert_eq!(node.attr("preserved-anchor"), Some("original"));
        if let Some(sp) = node.child("sp") {
            let transform = sp.child("spPr").unwrap().child("xfrm").unwrap();
            assert_eq!(transform.attr("preserved-transform"), Some("original"));
            let bounds = sheet(d).shapes[0].anchor.bounds(sheet(d)).unwrap();
            for (element, keys, values) in [
                ("off", ["x", "y"], [bounds[0], bounds[1]]),
                ("ext", ["cx", "cy"], [bounds[2], bounds[3]]),
            ] {
                for (key, expected) in keys.into_iter().zip(values) {
                    let actual = transform
                        .child(element)
                        .unwrap()
                        .attr(key)
                        .unwrap()
                        .parse::<f64>()
                        .unwrap()
                        / 12700.;
                    assert!((actual - expected as f64).abs() < 0.01);
                }
            }
        }
    }
}
#[test]
fn structural_edits_obey_ooxml_edit_as_and_preserve_printed_objects() {
    for mode in ["twoCell", "oneCell", "absolute"] {
        let t = Temp::new();
        let mut d = fixture(&t, mode);
        assert_bounds(&d, [63., 28., 79., 61.]);
        assert!(sheet(&d).source_drawings_supported);
        save_and_compare(&mut d, &t, "unchanged");
        sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 2, 2).unwrap();
        sheet_edit::apply(&mut d, 0, Axis::Column, Action::Insert, 4, 1).unwrap();
        assert_bounds(
            &d,
            match mode {
                "twoCell" => [63., 52., 109., 61.],
                "oneCell" => [63., 52., 79., 61.],
                _ => [63., 28., 79., 61.],
            },
        );
        save_and_compare(&mut d, &t, "inserted");
        sheet_edit::apply(&mut d, 0, Axis::Row, Action::Delete, 6, 2).unwrap();
        sheet_edit::apply(&mut d, 0, Axis::Column, Action::Delete, 2, 2).unwrap();
        assert_bounds(
            &d,
            match mode {
                "twoCell" => [30., 52., 82., 25.],
                "oneCell" => [30., 52., 79., 61.],
                _ => [63., 28., 79., 61.],
            },
        );
        save_and_compare(&mut d, &t, "deleted");
    }
}
#[test]
fn deleting_the_entire_two_cell_span_removes_objects_without_resurrecting_source_xml() {
    let t = Temp::new();
    let mut d = fixture(&t, "twoCell");
    // Once the six rows are deleted, the raw source anchor would land on hidden
    // rows. Source parsing against the edited geometry cannot identify deletion.
    sheet_mut(&mut d).hidden_rows.extend(9..=14);
    let original = t.0.join("hidden-after-object.xlsx");
    formats::save(&mut d, &original).unwrap();
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Delete, 3, 6).unwrap();
    assert!(sheet(&d).pictures.is_empty() && sheet(&d).shapes.is_empty());
    // The original package still contains both objects until save; another edit must work.
    sheet_edit::apply(&mut d, 0, Axis::Column, Action::Insert, 2, 1).unwrap();
    let path = t.0.join("removed.xlsx");
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        assert!(sheet(&d).pictures.is_empty() && sheet(&d).shapes.is_empty());
        let package = Package::read(&path).unwrap();
        let mut all = vec![];
        let xml = package.get(&drawing(&package)).unwrap();
        xml.all("pic", &mut all);
        xml.all("sp", &mut all);
        assert!(all.is_empty());
    }
}
#[test]
fn one_cell_markers_in_deleted_rows_move_to_the_first_surviving_row() {
    let t = Temp::new();
    let mut d = fixture(&t, "oneCell");
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Delete, 2, 3).unwrap();
    assert_bounds(&d, [63., 12., 79., 61.]);
    save_and_compare(&mut d, &t, "one-cell-deleted");
}
#[test]
fn unknown_drawing_elements_and_overflow_leave_the_workbook_unchanged() {
    let t = Temp::new();
    let d = fixture(&t, "twoCell");
    for axis in [Axis::Row, Axis::Column] {
        let mut d = d.clone();
        {
            let DrawingAnchor::TwoCell { to, .. } = &mut sheet_mut(&mut d).pictures[0].anchor
            else {
                panic!()
            };
            match axis {
                Axis::Row => to.row = 1_048_576,
                Axis::Column => to.column = 16_384,
            }
        }
        let before = serde_json::to_vec(&d).unwrap();
        assert!(sheet_edit::apply(&mut d, 0, axis, Action::Insert, 1, 1).is_err());
        assert_eq!(serde_json::to_vec(&d).unwrap(), before);
    }
    let mut package = d.package.as_deref().unwrap().clone();
    let part = drawing(&package);
    let mut xml = package.get(&part).unwrap();
    xml.push(Element::new("xdr:twoCellAnchor").with("unknown", "drawing"));
    package.put(&part, &xml);
    let path = t.0.join("unsupported.xlsx");
    package.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    assert!(!sheet(&d).source_drawings_supported);
    let before = serde_json::to_vec(&d).unwrap();
    assert!(sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 1, 1).is_err());
    assert_eq!(serde_json::to_vec(&d).unwrap(), before);
}
#[test]
fn shapes_without_a_drawing_relationship_part_can_be_edited() {
    let t = Temp::new();
    let d = fixture(&t, "twoCell");
    let mut package = d.package.as_deref().unwrap().clone();
    let part = drawing(&package);
    let mut xml = package.get(&part).unwrap();
    xml.children
        .retain(|n| !matches!(n, Node::Element(e) if e.child("pic").is_some()));
    package.put(&part, &xml);
    package
        .parts
        .retain(|name, _| !name.starts_with("xl/drawings/_rels/"));
    let path = t.0.join("shape-only.xlsx");
    package.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    assert_eq!(sheet(&d).source_drawing_count, 1);
    assert!(sheet(&d).source_drawings_supported);
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 1, 2).unwrap();
    let s = sheet(&d);
    assert_eq!(s.shapes[0].anchor.bounds(s).unwrap(), [63., 52., 79., 61.]);
    formats::save(&mut d, &path).unwrap();
    assert_eq!(sheet(&formats::open(&path).unwrap()).shapes.len(), 1);
}
