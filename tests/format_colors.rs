use wxele::{
    formats,
    layout::{self, Draw, TextEngine},
    model::*,
    number_format,
};

#[test]
fn colors_follow_numeric_conditions_signs_dates_and_text_sections() {
    for (raw, kind, format, expected) in [
        ("2", 1, "[Blue]0;[Red](0);[Green]0", Some([0, 0, 255])),
        ("-2", 1, "[Blue]0;[Red](0);[Green]0", Some([255, 0, 0])),
        ("0", 1, "[Blue]0;[Red](0);[Green]0", Some([0, 255, 0])),
        ("20", 1, "[Red][>10]0;[Cyan]0", Some([255, 0, 0])),
        ("2", 1, "[Red][>10]0;[Cyan]0", Some([0, 255, 255])),
        ("45292", 1, "[Magenta]yyyy/mm/dd", Some([255, 0, 255])),
        ("日本語", 2, "0;0;0;[Blue]\"項目: \"@", Some([0, 0, 255])),
        ("TRUE", 4, "[Red]0", None),
        ("#VALUE!", 16, "[Red]0", None),
        ("2", 1, "\"[Red]\"0", None),
        ("NaN", 1, "[Red]0", None),
    ] {
        assert_eq!(
            number_format::color(raw, kind, format, &[]),
            expected,
            "{raw} {format}"
        );
    }
}

#[test]
fn palette_indices_use_excel_offset_and_named_colors_remain_fixed() {
    let mut palette = vec![[1, 2, 3]; 64];
    palette[10] = [12, 34, 56];
    assert_eq!(
        number_format::color("1", 1, "[Color3]0", &[]),
        Some([255, 0, 0])
    );
    assert_eq!(
        number_format::color("1", 1, "[Color3]0", &palette),
        Some([12, 34, 56])
    );
    assert_eq!(
        number_format::color("1", 1, "[Red]0", &palette),
        Some([255, 0, 0])
    );
    assert_eq!(
        number_format::color("1", 1, "[color 56]0", &[]),
        Some([51, 51, 51])
    );
    for n in [0, 57, 999] {
        assert_eq!(
            number_format::color("1", 1, &format!("[Color{n}]0"), &[]),
            None
        );
    }
    assert_eq!(format_number("45292", "[Color3]yyyy/mm/dd"), "2024/01/01");
    assert_eq!(
        number_format::text("日本語", "0;0;0;[Color3]\"項目: \"@"),
        "項目: 日本語"
    );
}

fn glyph_colors(doc: &Document) -> Vec<[u8; 3]> {
    layout::pages(doc, &mut TextEngine::default())
        .unwrap()
        .iter()
        .flat_map(|p| &p.draws)
        .filter_map(|d| {
            if let Draw::Glyph(g) = d {
                Some(g.color)
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn colors_are_rendered_without_baking_them_into_source_font_and_survive_recovery() {
    let path =
        std::env::temp_dir().join(format!("wxele-format-colors-{}.xlsx", std::process::id()));
    let recovered_path = path.with_file_name(format!(
        "wxele-format-colors-recovered-{}.xlsx",
        std::process::id()
    ));
    let mut doc = Document::new(Kind::Spreadsheet);
    doc.indexed_colors = (0..64).map(|_| [1, 2, 3]).collect();
    doc.indexed_colors[10] = [12, 34, 56];
    if let Content::Sheets(ss) = &mut doc.content {
        ss[0].widths.insert(1, 200.);
        ss[0].cells.insert(
            "A1".into(),
            Cell {
                input: "=-12.5".into(),
                style: Style {
                    color: [100, 110, 120],
                    number_format: "[Color3]0.00;[Color3](0.00)".into(),
                    underline: "single".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
    }
    for _ in 0..2 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Sheets(ss) = &doc.content else {
            panic!()
        };
        let cell = &ss[0].cells["A1"];
        assert_eq!(cell.style.color, [100, 110, 120]);
        assert_eq!(cell.display_color, Some([12, 34, 56]));
        assert_eq!(cell.value, "-12.5");
        let colors = glyph_colors(&doc);
        assert!(!colors.is_empty());
        assert!(colors.iter().all(|c| *c == [12, 34, 56]));
        let mut engine = TextEngine::default();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert!(
            pages[0]
                .draws
                .iter()
                .any(|d| matches!(d,Draw::Line{color,..} if *color==[12,34,56]))
        );
        let (_, _, rgba) = engine.raster(&pages[0], 2.);
        assert!(
            rgba.chunks_exact(4)
                .any(|p| p[0] < p[1] && p[1] < p[2] && p[2] < 100),
            "the raster must contain actual palette-colored ink"
        );
    }
    let mut recovered: Document =
        serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
    assert!(recovered.package.is_none());
    recovered.recalculate();
    assert_eq!(glyph_colors(&recovered), glyph_colors(&doc));
    formats::save(&mut recovered, &recovered_path).unwrap();
    let loaded = formats::open(&recovered_path).unwrap();
    assert_eq!(loaded.indexed_colors[10], [12, 34, 56]);
    assert_eq!(glyph_colors(&loaded), glyph_colors(&doc));
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(recovered_path).unwrap();
}

#[test]
fn conditional_font_color_overrides_format_color_but_fill_only_does_not() {
    let mut doc = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut doc.content {
        let s = &mut ss[0];
        s.cells.insert(
            "A1".into(),
            Cell {
                input: "-2".into(),
                style: Style {
                    number_format: "[Red]0".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        s.conditional_rules = vec![ConditionalRule {
            range: "A1".into(),
            kind: "expression".into(),
            formulas: vec!["TRUE".into()],
            format: DifferentialStyle {
                color: Some([0, 0, 255]),
                ..Default::default()
            },
            ..Default::default()
        }];
    }
    doc.recalculate();
    assert!(glyph_colors(&doc).iter().all(|c| *c == [0, 0, 255]));
    if let Content::Sheets(ss) = &mut doc.content {
        ss[0].conditional_rules[0].format.color = None;
        ss[0].conditional_rules[0].format.fill = Some([220, 230, 240]);
    }
    doc.recalculate();
    assert!(glyph_colors(&doc).iter().all(|c| *c == [255, 0, 0]));
}

#[test]
fn palette_updates_keep_style_schema_order_and_unrelated_extensions() {
    use formats::{Element, Package};
    let path =
        std::env::temp_dir().join(format!("wxele-palette-order-{}.xlsx", std::process::id()));
    let mut doc = Document::new(Kind::Spreadsheet);
    formats::save(&mut doc, &path).unwrap();
    let mut p = Package::read(&path).unwrap();
    let mut styles = p.get("xl/styles.xml").unwrap();
    let mut ext = Element::new("extLst");
    ext.push(Element::new("ext").with("uri", "urn:wxele:test"));
    styles.push(ext);
    p.put("xl/styles.xml", &styles);
    p.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    doc.indexed_colors = number_format::default_palette();
    formats::save(&mut doc, &path).unwrap();
    let mut p = Package::read(&path).unwrap();
    let mut styles = p.get("xl/styles.xml").unwrap();
    let names = styles
        .elements()
        .map(|e| e.local().to_string())
        .collect::<Vec<_>>();
    assert!(
        names.iter().position(|s| s == "colors").unwrap()
            < names.iter().position(|s| s == "extLst").unwrap()
    );
    let colors = styles.child_mut("colors").unwrap();
    colors
        .child_mut("indexedColors")
        .unwrap()
        .set("test", "keep-unchanged");
    let mut mru = Element::new("mruColors");
    mru.push(
        Element::new("color")
            .with("rgb", "FF010203")
            .with("test", "keep-mru"),
    );
    colors.push(mru);
    p.put("xl/styles.xml", &styles);
    p.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let styles = Package::read(&path).unwrap().get("xl/styles.xml").unwrap();
    assert_eq!(
        styles
            .child("colors")
            .unwrap()
            .child("indexedColors")
            .unwrap()
            .attr("test"),
        Some("keep-unchanged")
    );
    doc.indexed_colors[10] = [7, 8, 9];
    formats::save(&mut doc, &path).unwrap();
    let styles = Package::read(&path).unwrap().get("xl/styles.xml").unwrap();
    let colors = styles.child("colors").unwrap();
    assert_eq!(colors.elements().next().unwrap().local(), "indexedColors");
    assert_eq!(
        colors
            .child("mruColors")
            .unwrap()
            .elements()
            .next()
            .unwrap()
            .attr("test"),
        Some("keep-mru")
    );
    assert_eq!(
        styles
            .child("extLst")
            .unwrap()
            .elements()
            .next()
            .unwrap()
            .attr("uri"),
        Some("urn:wxele:test")
    );
    std::fs::remove_file(path).unwrap();
}
