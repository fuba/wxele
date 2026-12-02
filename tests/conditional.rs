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
            "wxele-cf-{}-{}",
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
fn sheet(d: &mut Document) -> &mut Sheet {
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    &mut ss[0]
}
fn book() -> Document {
    let mut doc = Document::new(Kind::Spreadsheet);
    for (addr, input) in [
        ("A1", "10"),
        ("A2", "20"),
        ("A3", "30"),
        ("B1", "15"),
        ("B2", "25"),
        ("B3", "35"),
        ("C1", "日本語"),
        ("C2", "日本語"),
        ("C3", "Tiếng Việt"),
    ] {
        sheet(&mut doc).cells.insert(
            addr.into(),
            Cell {
                input: input.into(),
                ..Default::default()
            },
        );
    }
    doc
}
#[test]
fn patterned_dxf_round_trips_and_takes_priority_over_a_solid_fill() {
    let t = Temp::new();
    let path = t.0.join("conditional-pattern.xlsx");
    let mut doc = book();
    let pattern = StripeFill::from_code(9, [200, 20, 60], [240, 240, 220]);
    sheet(&mut doc).conditional_rules = vec![
        ConditionalRule {
            range: "A1:A3".into(),
            priority: 1,
            formulas: vec!["15".into()],
            format: DifferentialStyle {
                stripe_fill: pattern,
                ..Default::default()
            },
            ..Default::default()
        },
        ConditionalRule {
            range: "A1:A3".into(),
            priority: 2,
            formulas: vec!["5".into()],
            format: DifferentialStyle {
                fill: Some([100, 120, 140]),
                bold: Some(true),
                ..Default::default()
            },
            ..Default::default()
        },
    ];
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let s = sheet(&mut doc);
    assert_eq!(s.conditional_rules[0].format.stripe_fill, pattern);
    assert_eq!(
        s.display_cell(1, 1).unwrap().style.fill,
        Some([100, 120, 140])
    );
    let style = &s.display_cell(2, 1).unwrap().style;
    assert_eq!(style.stripe_fill, pattern);
    assert_eq!(style.fill, None);
    assert!(style.bold);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw,
        Draw::Path {
            fill: Some([200, 20, 60, 255]),
            ..
        }
    )));
}

#[test]
fn conditional_linear_gradient_is_preserved_and_drawn_only_on_matching_cells() {
    let t = Temp::new();
    let path = t.0.join("conditional-gradient.xlsx");
    let mut doc = book();
    let gradient = CellGradient {
        angle: 90.,
        path: None,
        stops: vec![
            (0, [255, 0, 0]),
            (50_000, [0, 255, 0]),
            (100_000, [0, 0, 255]),
        ],
    };
    sheet(&mut doc).conditional_rules.push(ConditionalRule {
        range: "A1:A3".into(),
        formulas: vec!["20".into()],
        format: DifferentialStyle {
            gradient_fill: Some(gradient.clone()),
            ..Default::default()
        },
        ..Default::default()
    });
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let s = sheet(&mut doc);
    assert_eq!(
        s.conditional_rules[0].format.gradient_fill,
        Some(gradient.clone())
    );
    assert!(s.display_cell(1, 1).unwrap().style.gradient_fill.is_none());
    assert_eq!(
        s.display_cell(3, 1).unwrap().style.gradient_fill,
        Some(gradient)
    );
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(
        pages[0]
            .draws
            .iter()
            .filter(|draw| matches!(draw, Draw::GradientFill { .. }))
            .count(),
        1
    );
    wxele::pdf::export(&pages, &mut engine, &path.with_extension("pdf")).unwrap();
}

#[test]
fn priorities_merge_independent_properties_and_stop_blocks_lower_rules() {
    let mut d = book();
    let s = sheet(&mut d);
    s.conditional_rules = vec![
        ConditionalRule {
            range: "A1:A3".into(),
            priority: 1,
            formulas: vec!["5".into()],
            format: DifferentialStyle {
                fill: Some([255, 0, 0]),
                ..Default::default()
            },
            ..Default::default()
        },
        ConditionalRule {
            range: "A1:A3".into(),
            priority: 2,
            formulas: vec!["5".into()],
            format: DifferentialStyle {
                fill: Some([0, 255, 0]),
                bold: Some(true),
                ..Default::default()
            },
            ..Default::default()
        },
    ];
    d.recalculate();
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    let s = sheet(&mut d);
    assert_eq!(s.cell(1, 1).unwrap().style.fill, None);
    assert_eq!(s.display_cell(1, 1).unwrap().style.fill, Some([255, 0, 0]));
    assert!(s.display_cell(1, 1).unwrap().style.bold);
    s.conditional_rules[0].stop_if_true = true;
    d.recalculate();
    assert!(!sheet(&mut d).display_cell(1, 1).unwrap().style.bold);
}
#[test]
fn relative_comparison_formulas_and_anchored_expression_rules_follow_rows() {
    let mut d = book();
    sheet(&mut d).conditional_rules = vec![ConditionalRule {
        range: "A1:A3".into(),
        formulas: vec!["B1".into()],
        operator: "lessThan".into(),
        format: DifferentialStyle {
            italic: Some(true),
            ..Default::default()
        },
        ..Default::default()
    }];
    d.recalculate();
    for r in 1..=3 {
        assert!(sheet(&mut d).display_cell(r, 1).unwrap().style.italic);
    }
    let rule = &mut sheet(&mut d).conditional_rules[0];
    rule.kind = "expression".into();
    rule.formulas = vec!["AND($A1>$B$1,MOD(ROW(),2)=0)".into()];
    d.recalculate();
    assert!(!sheet(&mut d).display_cell(1, 1).unwrap().style.italic);
    assert!(sheet(&mut d).display_cell(2, 1).unwrap().style.italic);
    assert!(!sheet(&mut d).display_cell(3, 1).unwrap().style.italic);
}
#[test]
fn conditional_color_on_blank_cells_preserves_inherited_diagonal_borders() {
    let t = Temp::new();
    let path = t.0.join("conditional-inherited-border.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let s = sheet(&mut doc);
    let base = Style {
        fill: Some([230, 240, 250]),
        borders: CellBorders {
            diagonal: Some(CellBorder {
                style: "thin".into(),
                color: [0, 0, 0],
            }),
            diagonal_up: true,
            ..Default::default()
        },
        ..Default::default()
    };
    s.row_styles.insert(2, base.clone());
    s.column_styles.insert(3, base);
    s.print.range = "A1:C2".into();
    s.print.fit_width = false;
    s.conditional_rules.push(ConditionalRule {
        range: "B2 C1".into(),
        kind: "expression".into(),
        formulas: vec!["1=1".into()],
        format: DifferentialStyle {
            borders: DifferentialBorders {
                diagonal: DifferentialBorder {
                    color: Some([156, 24, 95]),
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    });
    doc.recalculate();
    for (row, col) in [(2, 2), (1, 3)] {
        let style = &sheet(&mut doc).display_cell(row, col).unwrap().style;
        let diagonal = style.borders.diagonal.as_ref().unwrap();
        assert_eq!(diagonal.style, "thin");
        assert_eq!(diagonal.color, [156, 24, 95]);
    }
    sheet(&mut doc).conditional_rules[0]
        .format
        .borders
        .diagonal
        .style = Some("medium".into());
    doc.recalculate();
    formats::save(&mut doc, &path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    for doc in [&mut doc, &mut reopened] {
        for (row, col) in [(2, 2), (1, 3)] {
            let s = sheet(doc);
            assert!(s.cell(row, col).is_none());
            let style = &s.display_cell(row, col).unwrap().style;
            assert_eq!(style.fill, Some([230, 240, 250]));
            assert!(style.borders.diagonal_up);
            let diagonal = style.borders.diagonal.as_ref().unwrap();
            assert_eq!(diagonal.style, "medium");
            assert_eq!(diagonal.color, [156, 24, 95]);
        }
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages[0].draws.iter().filter(|draw| {
            matches!(draw, Draw::Path { stroke: Some(stroke), .. } if stroke.color == [156, 24, 95, 255])
        }).count(), 2);
    }
}

#[test]
fn print_extent_includes_visible_conditional_fill_on_empty_cells() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let s = sheet(&mut doc);
    let fill = [192, 223, 169];
    s.print.fit_width = false;
    s.conditional_rules.push(ConditionalRule {
        range: "D4".into(),
        kind: "expression".into(),
        formulas: vec!["1=1".into()],
        format: DifferentialStyle {
            fill: Some(fill),
            ..Default::default()
        },
        ..Default::default()
    });
    s.conditional_rules.push(ConditionalRule {
        range: "Z200".into(),
        kind: "expression".into(),
        formulas: vec!["1=1".into()],
        format: DifferentialStyle {
            bold: Some(true),
            ..Default::default()
        },
        ..Default::default()
    });
    doc.recalculate();
    let mut engine = TextEngine::default();
    let has_fill = |doc: &Document, engine: &mut TextEngine| {
        let pages = layout::pages(doc, engine).unwrap();
        assert_eq!(pages.len(), 1);
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Rect { color, .. } if *color == fill))
    };
    assert!(sheet(&mut doc).cells.is_empty());
    for range in ["", "4:4", "D:D"] {
        sheet(&mut doc).print.range = range.into();
        assert!(has_fill(&doc, &mut engine));
    }
    sheet(&mut doc).print.range = "A1:C3".into();
    assert!(!has_fill(&doc, &mut engine));
    sheet(&mut doc).print.range.clear();
    sheet(&mut doc).print.black_and_white = true;
    assert!(!has_fill(&doc, &mut engine));
    let s = sheet(&mut doc);
    s.print.black_and_white = false;
    s.hidden_rows.insert(4);
    assert!(!has_fill(&doc, &mut engine));
}

#[test]
fn conditional_styles_roundtrip_without_baking_into_cells_and_survive_recovery() {
    let t = Temp::new();
    let p = t.0.join("conditional.xlsx");
    let mut d = book();
    sheet(&mut d).conditional_rules = vec![ConditionalRule {
        range: "A1:B3".into(),
        formulas: vec!["15".into()],
        format: DifferentialStyle {
            fill: Some([220, 240, 255]),
            number_format: Some("0.00".into()),
            bold: Some(true),
            ..Default::default()
        },
        ..Default::default()
    }];
    for _ in 0..3 {
        formats::save(&mut d, &p).unwrap();
        d = formats::open(&p).unwrap();
        let s = sheet(&mut d);
        assert_eq!(s.conditional_rules.len(), 1);
        assert_eq!(s.display_cell(2, 1).unwrap().display, "20.00");
        assert_eq!(s.cell(2, 1).unwrap().display, "20");
        assert_eq!(s.display_cell(1, 1).unwrap().style.fill, None);
    }
    d.package = None;
    formats::save(&mut d, &t.0.join("recovery.xlsx")).unwrap();
    let mut d = formats::open(&t.0.join("recovery.xlsx")).unwrap();
    assert_eq!(
        sheet(&mut d).display_cell(2, 1).unwrap().style.fill,
        Some([220, 240, 255])
    );
    let pages = layout::pages(&d, &mut TextEngine::default()).unwrap();
    assert!(pages.iter().flat_map(|p| &p.draws).any(|d| matches!(
        d,
        Draw::Rect {
            color: [220, 240, 255],
            ..
        }
    )));
}

#[test]
fn unicode_text_duplicates_and_top_rank_evaluate_from_underlying_values() {
    for (kind, text, rank, expected) in [
        ("duplicateValues", "", 10, vec![1, 2]),
        ("containsText", "viỆt", 10, vec![3]),
        ("top10", "", 2, vec![2, 3]),
    ] {
        let mut d = book();
        let column = if kind == "top10" { 1 } else { 3 };
        sheet(&mut d).conditional_rules = vec![ConditionalRule {
            range: format!("{}:{}", address(1, column), address(3, column)),
            kind: kind.into(),
            text: text.into(),
            rank,
            format: DifferentialStyle {
                bold: Some(true),
                ..Default::default()
            },
            ..Default::default()
        }];
        d.recalculate();
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
        for r in 1..=3 {
            assert_eq!(
                sheet(&mut d).display_cell(r, column).unwrap().style.bold,
                expected.contains(&r),
                "{kind} row {r}"
            );
        }
    }
}

#[test]
fn unsupported_and_large_rules_warn_and_remain_serializable() {
    let t = Temp::new();
    let p = t.0.join("unknown.xlsx");
    let mut d = book();
    sheet(&mut d).conditional_rules = vec![
        ConditionalRule {
            kind: "iconSet".into(),
            ..Default::default()
        },
        ConditionalRule {
            range: "A1:A1048576".into(),
            priority: 2,
            ..Default::default()
        },
        ConditionalRule {
            kind: "timePeriod".into(),
            equal_average: true,
            priority: 3,
            ..Default::default()
        },
    ];
    d.recalculate();
    assert_eq!(d.warnings.len(), 3);
    assert!(sheet(&mut d).conditional_cells.is_empty());
    formats::save(&mut d, &p).unwrap();
    let mut d = formats::open(&p).unwrap();
    assert_eq!(sheet(&mut d).conditional_rules.len(), 3);
    assert!(d.warnings.iter().any(|w| w.contains("1048576")));
}

#[test]
fn custom_number_format_ids_do_not_collide_with_conditional_formats() {
    let t = Temp::new();
    let p = t.0.join("ids.xlsx");
    let mut d = book();
    sheet(&mut d)
        .cells
        .get_mut("A1")
        .unwrap()
        .style
        .number_format = "#,##0.0000".into();
    sheet(&mut d).conditional_rules = vec![ConditionalRule {
        range: "A1:A3".into(),
        format: DifferentialStyle {
            number_format: Some("0.0%".into()),
            ..Default::default()
        },
        ..Default::default()
    }];
    formats::save(&mut d, &p).unwrap();
    let package = formats::Package::read(&p).unwrap();
    let styles = package.get("xl/styles.xml").unwrap();
    let normal = styles
        .child("numFmts")
        .unwrap()
        .elements()
        .find(|e| e.attr("formatCode") == Some("#,##0.0000"))
        .unwrap()
        .attr("numFmtId")
        .unwrap();
    let conditional = styles
        .child("dxfs")
        .unwrap()
        .elements()
        .next()
        .unwrap()
        .child("numFmt")
        .unwrap()
        .attr("numFmtId")
        .unwrap();
    assert_ne!(normal, conditional);
}

#[test]
fn editing_rule_fill_preserves_unknown_rule_group_and_differential_properties() {
    use formats::{Element, Package};
    let t = Temp::new();
    let p = t.0.join("extensions.xlsx");
    let mut d = book();
    sheet(&mut d).conditional_rules = vec![ConditionalRule {
        range: "A1:A3".into(),
        format: DifferentialStyle {
            fill: Some([100, 150, 200]),
            ..Default::default()
        },
        ..Default::default()
    }];
    formats::save(&mut d, &p).unwrap();
    let part = sheet(&mut d).source_part.clone().unwrap();
    let mut package = Package::read(&p).unwrap();
    let mut styles = package.get("xl/styles.xml").unwrap();
    let dxf = styles
        .child_mut("dxfs")
        .unwrap()
        .elements_mut()
        .next()
        .unwrap();
    let mut font = Element::new("font");
    font.push(Element::new("i").with("val", "0").with("test", "keep"));
    dxf.children.insert(0, formats::Node::Element(font));
    let mut border = Element::new("border").with("outline", "0");
    border.push(Element::new("left").with("style", "thin"));
    dxf.push(border);
    package.put("xl/styles.xml", &styles);
    let mut xml = package.get(&part).unwrap();
    xml.set("xmlns:wxcf", "urn:wxele:conditional-test");
    let group = xml.child_mut("conditionalFormatting").unwrap();
    group.set("pivot", "1");
    let rule = group.child_mut("cfRule").unwrap();
    rule.set("test", "keep");
    let mut ext = Element::new("extLst");
    let mut extension = Element::new("ext").with("uri", "urn:wxele:conditional-test");
    extension.push(Element::new("wxcf:flag").with("value", "keep"));
    ext.push(extension);
    rule.push(ext);
    package.put(&part, &xml);
    package.write(&p).unwrap();
    let mut d = formats::open(&p).unwrap();
    sheet(&mut d).conditional_rules[0].format.fill = Some([200, 150, 100]);
    formats::save(&mut d, &p).unwrap();
    let package = Package::read(&p).unwrap();
    let xml = package.get(&part).unwrap();
    let group = xml.child("conditionalFormatting").unwrap();
    assert_eq!(group.attr("pivot"), Some("1"));
    let rule = group.child("cfRule").unwrap();
    assert_eq!(rule.attr("test"), Some("keep"));
    assert!(rule.child("extLst").is_some());
    let styles = package.get("xl/styles.xml").unwrap();
    let dxf = styles
        .child("dxfs")
        .unwrap()
        .elements()
        .nth(rule.attr("dxfId").unwrap().parse().unwrap())
        .unwrap();
    assert_eq!(
        dxf.child("font").unwrap().child("i").unwrap().attr("test"),
        Some("keep")
    );
    assert_eq!(dxf.child("border").unwrap().attr("outline"), Some("0"));
    let mut d = formats::open(&p).unwrap();
    assert_eq!(
        sheet(&mut d).display_cell(1, 1).unwrap().style.fill,
        Some([200, 150, 100])
    );
    assert_eq!(
        sheet(&mut d)
            .display_cell(1, 1)
            .unwrap()
            .style
            .borders
            .left
            .as_ref()
            .unwrap()
            .style,
        "thin"
    );
    let serialized = serde_json::to_vec(&d).unwrap();
    let mut recovered: Document = serde_json::from_slice(&serialized).unwrap();
    assert!(sheet(&mut recovered).conditional_cells.is_empty());
    recovered.recalculate();
    assert_eq!(
        sheet(&mut recovered).display_cell(1, 1).unwrap().style.fill,
        Some([200, 150, 100])
    );
    let restored = t.0.join("restored.xlsx");
    formats::save(&mut recovered, &restored).unwrap();
    let package = Package::read(&restored).unwrap();
    let xml = package.get(&part).unwrap();
    assert_eq!(
        xml.child("conditionalFormatting")
            .unwrap()
            .attr("xmlns:wxcf"),
        Some("urn:wxele:conditional-test")
    );
    let bytes = xml.bytes();
    let mut reader = quick_xml::NsReader::from_reader(bytes.as_slice());
    loop {
        let (namespace, event) = reader.read_resolved_event().unwrap();
        assert!(!matches!(
            namespace,
            quick_xml::name::ResolveResult::Unknown(_)
        ));
        if matches!(event, quick_xml::events::Event::Eof) {
            break;
        }
    }
}

fn threshold(kind: &str, value: &str) -> ConditionalThreshold {
    ConditionalThreshold {
        kind: kind.into(),
        value: value.into(),
    }
}
fn numeric_book() -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    for (i, v) in [0, 10, 20, 100].into_iter().enumerate() {
        sheet(&mut d).cells.insert(
            address(i as u32 + 1, 1),
            Cell {
                input: v.to_string(),
                ..Default::default()
            },
        );
    }
    d
}
#[test]
fn three_arrow_icons_roundtrip_and_print_as_vectors_without_values() {
    let t = Temp::new();
    let path = t.0.join("arrows.xlsx");
    let mut d = numeric_book();
    let s = sheet(&mut d);
    s.print.range = "A1:A4".into();
    s.conditional_rules = vec![ConditionalRule {
        kind: "iconSet".into(),
        range: "A1:A4".into(),
        priority: 1,
        source_rule: Some(r#"<cfRule type="iconSet" priority="1"><iconSet iconSet="3Arrows" reverse="1" showValue="0"><cfvo type="percent" val="0"/><cfvo type="percent" val="10"/><cfvo type="formula" val="20" gte="0"/></iconSet></cfRule>"#.into()),
        ..Default::default()
    }];
    formats::save(&mut d, &path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    assert!(
        reopened
            .warnings
            .iter()
            .all(|warning| !warning.starts_with("条件付き書式の評価")),
        "{:?}",
        reopened.warnings
    );
    let s = sheet(&mut reopened);
    assert_eq!(
        s.conditional_icons
            .values()
            .map(|icon| icon.level)
            .collect::<Vec<_>>(),
        [2, 1, 1, 0]
    );
    assert!(s.conditional_icons.values().all(|icon| !icon.show_value));
    let mut engine = TextEngine::default();
    let pages = layout::pages(&reopened, &mut engine).unwrap();
    let draws = &pages[0].draws;
    assert!(!draws.iter().any(|draw| matches!(draw, Draw::Glyph(_))));
    let fills: Vec<_> = draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Path {
                fill: Some(fill), ..
            } => Some(*fill),
            _ => None,
        })
        .collect();
    assert_eq!(fills.len(), 4);
    assert_eq!(fills[1], fills[2]);
    assert_ne!(fills[0], fills[1]);
    assert_ne!(fills[2], fills[3]);
    let pdf = t.0.join("arrows.pdf");
    assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
    assert!(!String::from_utf8_lossy(&std::fs::read(pdf).unwrap()).contains("/Subtype /Image"));

    let s = sheet(&mut reopened);
    s.right_to_left = true;
    let right = s.print.size().0 - s.print.page_margins().right;
    for icon in std::sync::Arc::make_mut(&mut s.conditional_icons).values_mut() {
        icon.show_value = true;
    }
    let pages = layout::pages(&reopened, &mut engine).unwrap();
    let mut path_points = 0;
    let mut glyphs = 0;
    for draw in &pages[0].draws {
        match draw {
            Draw::Path {
                commands,
                fill: Some(_),
                ..
            } => {
                for command in commands {
                    if let PathCommand::Move([x, _]) | PathCommand::Line([x, _]) = command {
                        assert!((right - 12. ..right).contains(x));
                        path_points += 1;
                    }
                }
            }
            Draw::Glyph(glyph) => {
                assert!(glyph.x + glyph.advance <= right - 12. + 0.01);
                glyphs += 1;
            }
            _ => {}
        }
    }
    assert!(path_points > 0 && glyphs > 0);
}

#[test]
fn sparse_whole_column_visual_rules_evaluate_existing_numbers_once() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let s = sheet(&mut doc);
    for (r, c, input) in [
        (1, 1, "0"),
        (2, 1, "25"),
        (1_048_576, 1, "100"),
        (3, 1, "'20000"),
        (1, 2, "10000"),
    ] {
        s.ensure_cell(r, c).input = input.into();
    }
    s.print.range = "A1:A3".into();
    let area = "A1:A1048576 A1048576";
    s.conditional_rules = vec![
        ConditionalRule {
            kind: "dataBar".into(), range: area.into(), priority: 1,
            data_bar: Some(ConditionalDataBar {
                minimum: threshold("min", "0"), maximum: threshold("max", "0"),
                color: [35, 65, 95], min_length: 0, max_length: 100, show_value: true,
            }),
            ..Default::default()
        },
        ConditionalRule {
            kind: "iconSet".into(), range: area.into(), priority: 2,
            source_rule: Some(r#"<cfRule type="iconSet"><iconSet iconSet="3Arrows"><cfvo type="min"/><cfvo type="percentile" val="50"/><cfvo type="max"/></iconSet></cfRule>"#.into()),
            ..Default::default()
        },
        ConditionalRule {
            kind: "aboveAverage".into(), range: area.into(), priority: 3,
            format: DifferentialStyle { bold: Some(true), ..Default::default() },
            ..Default::default()
        },
        ConditionalRule {
            kind: "colorScale".into(), range: area.into(), priority: 4,
            color_scale: Some(ConditionalColorScale {
                thresholds: vec![threshold("min", "0"), threshold("max", "0")],
                colors: vec![[0; 3], [200; 3]],
            }),
            ..Default::default()
        },
    ];
    let check = |doc: &mut Document| {
        assert!(
            !doc.warnings
                .iter()
                .any(|w| w.starts_with("条件付き書式の評価"))
        );
        let s = sheet(doc);
        assert_eq!(s.conditional_bars.len(), 3);
        assert_eq!(s.conditional_bars["A2"].length, 0.25);
        assert_eq!(s.conditional_icons["A2"].level, 1);
        assert_eq!(s.conditional_icons["A1048576"].level, 2);
        assert!(!s.display_cell(2, 1).unwrap().style.bold);
        assert!(s.display_cell(1_048_576, 1).unwrap().style.bold);
        assert_eq!(s.display_cell(2, 1).unwrap().style.fill, Some([50; 3]));
        assert!(!s.conditional_bars.contains_key("B1"));
        assert!(!s.conditional_bars.contains_key("A3"));
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert!(pages[0].draws.iter().any(|d| matches!(
            d,
            Draw::GradientRect {
                start: [35, 65, 95],
                ..
            }
        )));
    };
    doc.recalculate();
    check(&mut doc);
    let temp = Temp::new();
    let path = temp.0.join("whole-column.xlsx");
    formats::save(&mut doc, &path).unwrap();
    check(&mut formats::open(&path).unwrap());
}

#[test]
fn x14_data_bars_draw_signed_geometry_and_survive_recovery() {
    let t = Temp::new();
    let path = t.0.join("extended-bars.xlsx");
    let mut doc = numeric_book();
    let s = sheet(&mut doc);
    s.print.range = "A1:B4".into();
    for (i, value) in [-50, -25, 0, 100].into_iter().enumerate() {
        for c in 1..=2 {
            s.ensure_cell(i as u32 + 1, c).input = value.to_string();
        }
    }
    formats::save(&mut doc, &path).unwrap();
    let mut package = formats::Package::read(&path).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let xml = String::from_utf8(package.parts[part].clone()).unwrap();
    let base = r#"<conditionalFormatting sqref="A1:A4"><cfRule type="dataBar" priority="1"><dataBar minLength="10" maxLength="90" showValue="0"><cfvo type="min"/><cfvo type="max"/><color rgb="FF306090"/></dataBar><extLst><ext uri="{B025F937-C7B1-47D3-B67F-A62EFF666E3E}" xmlns:e="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><e:id>{12345678-0000-0000-0000-123456789ABC}</e:id></ext></extLst></cfRule></conditionalFormatting>"#;
    let extension = r#"<extLst><ext uri="{78C0D931-6437-407D-A8EE-F0AAD7539E65}" xmlns:e="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" xmlns:m="http://schemas.microsoft.com/office/excel/2006/main"><e:conditionalFormattings><e:conditionalFormatting><e:cfRule type="dataBar" id="{12345678-0000-0000-0000-123456789ABC}"><e:dataBar minLength="0" maxLength="100" gradient="0" border="1" negativeBarBorderColorSameAsPositive="0"><e:cfvo type="autoMin"/><e:cfvo type="autoMax"/><e:borderColor rgb="FF224466"/><e:negativeFillColor rgb="FFAA1100"/><e:negativeBorderColor rgb="FF661100"/><e:axisColor rgb="FF010203"/></e:dataBar></e:cfRule><m:sqref>A1:A4</m:sqref></e:conditionalFormatting><e:conditionalFormatting><e:cfRule type="dataBar" priority="2"><e:dataBar minLength="0" maxLength="100" axisPosition="middle" direction="rightToLeft" showValue="0"><e:cfvo type="autoMin"/><e:cfvo type="autoMax"/><e:fillColor rgb="FF406080"/><e:negativeFillColor rgb="FFAA1100"/><e:axisColor rgb="FF010203"/></e:dataBar></e:cfRule><m:sqref>B1:B4</m:sqref></e:conditionalFormatting></e:conditionalFormattings></ext></extLst>"#;
    let xml = xml
        .replace("<pageMargins", &format!("{base}<pageMargins"))
        .replace("</worksheet>", &format!("{extension}</worksheet>"));
    package.parts.insert(part.into(), xml.into_bytes());
    package.write(&path).unwrap();
    let check = |doc: &mut Document| {
        let bars = &sheet(doc).conditional_bars;
        let negative = &bars["A2"];
        let layout = negative.layout.as_ref().unwrap();
        assert!((layout.axis.unwrap().0 - 1. / 3.).abs() < 0.0001);
        assert!((layout.start - 1. / 6.).abs() < 0.0001);
        assert!((negative.length - 1. / 6.).abs() < 0.0001);
        assert_eq!(negative.color, [170, 17, 0]);
        assert_eq!(layout.border, Some([102, 17, 0]));
        assert_eq!(bars["A3"].length, 0.);
        assert_eq!(bars["A4"].color, [48, 96, 144]);
        assert!(!bars["B1"].layout.as_ref().unwrap().toward_left);
        assert!(bars["B4"].layout.as_ref().unwrap().toward_left);
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let draws = &pages[0].draws;
        assert!(!draws.iter().any(|d| matches!(d, Draw::Glyph(_))));
        assert_eq!(
            draws
                .iter()
                .filter(|d| matches!(
                    d,
                    Draw::Line {
                        color: [1, 2, 3],
                        ..
                    }
                ))
                .count(),
            8
        );
        assert!(draws.iter().any(|d| matches!(
            d,
            Draw::Rect {
                color: [170, 17, 0],
                ..
            }
        )));
        assert!(draws.iter().any(|d| matches!(
            d,
            Draw::GradientRect {
                end: [64, 96, 128],
                ..
            }
        )));
    };
    let mut reopened = formats::open(&path).unwrap();
    check(&mut reopened);
    for name in ["saved", "recovery"] {
        let mut snapshot = if name == "recovery" {
            serde_json::from_slice(&serde_json::to_vec(&reopened).unwrap()).unwrap()
        } else {
            reopened.clone()
        };
        let output = t.0.join(format!("{name}.xlsx"));
        formats::save(&mut snapshot, &output).unwrap();
        check(&mut formats::open(&output).unwrap());
    }
    for (row, value) in [(1, "25"), (2, "50"), (3, "75")] {
        sheet(&mut reopened).ensure_cell(row, 1).input = value.into();
    }
    reopened.recalculate();
    let positive = &sheet(&mut reopened).conditional_bars["A1"];
    assert_eq!(positive.length, 0.25);
    assert!(positive.layout.as_ref().unwrap().axis.is_none());
}

#[test]
fn x14_custom_icons_preserve_source_and_render_mixed_families_and_no_icon() {
    let t = Temp::new();
    let path = t.0.join("custom-icons.xlsx");
    let mut doc = numeric_book();
    sheet(&mut doc).print.range = "A1:A4".into();
    formats::save(&mut doc, &path).unwrap();
    let mut package = formats::Package::read(&path).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let xml = String::from_utf8(package.parts[part].clone()).unwrap();
    let extension = r#"<extLst><ext uri="{78C0D931-6437-407D-A8EE-F0AAD7539E65}" xmlns:e="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" xmlns:m="http://schemas.microsoft.com/office/excel/2006/main"><e:conditionalFormattings><e:conditionalFormatting><e:cfRule type="iconSet" priority="4"><e:iconSet iconSet="3Stars" custom="1" reverse="1" showValue="0"><e:cfvo type="num"><m:f>0</m:f></e:cfvo><e:cfvo type="num"><m:f>10</m:f></e:cfvo><e:cfvo type="formula" gte="0"><m:f>20</m:f></e:cfvo><e:cfIcon iconSet="NoIcons" iconId="0"/><e:cfIcon iconSet="3Triangles" iconId="2"/><e:cfIcon iconSet="5Boxes" iconId="4"/></e:iconSet></e:cfRule><m:sqref>A1:A4</m:sqref></e:conditionalFormatting></e:conditionalFormattings></ext></extLst>"#;
    package.parts.insert(
        part.into(),
        xml.replace("</worksheet>", &format!("{extension}</worksheet>"))
            .into_bytes(),
    );
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let check = |doc: &mut Document| {
        let s = sheet(doc);
        assert!(s.conditional_rules.is_empty());
        assert_eq!(s.conditional_icons["A1"].family, IconFamily::None);
        assert_eq!(s.conditional_icons["A2"].family, IconFamily::Triangles);
        assert_eq!(s.conditional_icons["A3"].family, IconFamily::Triangles);
        assert_eq!(s.conditional_icons["A4"].family, IconFamily::Boxes);
        assert_eq!(s.conditional_icons["A4"].level, 4);
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert!(
            !pages[0]
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Glyph(_)))
        );
        assert_eq!(
            pages[0]
                .draws
                .iter()
                .filter(|draw| matches!(draw, Draw::Path { .. }))
                .count(),
            7
        );
    };
    check(&mut doc);
    for mode in ["normal", "recovery"] {
        let output = t.0.join(format!("{mode}.xlsx"));
        let mut snapshot = if mode == "recovery" {
            serde_json::from_slice(&serde_json::to_vec(&doc).unwrap()).unwrap()
        } else {
            doc.clone()
        };
        formats::save(&mut snapshot, &output).unwrap();
        check(&mut formats::open(&output).unwrap());
    }
}

#[test]
fn standard_icon_families_evaluate_all_levels_and_print() {
    let families = [
        ("3Arrows", 3),
        ("3ArrowsGray", 3),
        ("3Flags", 3),
        ("3TrafficLights1", 3),
        ("3TrafficLights2", 3),
        ("3Signs", 3),
        ("3Symbols", 3),
        ("3Symbols2", 3),
        ("4Arrows", 4),
        ("4ArrowsGray", 4),
        ("4RedToBlack", 4),
        ("4Rating", 4),
        ("4TrafficLights", 4),
        ("5Arrows", 5),
        ("5ArrowsGray", 5),
        ("5Rating", 5),
        ("5Quarters", 5),
    ];
    let mut engine = TextEngine::default();
    for (family, levels) in families {
        let mut doc = Document::new(Kind::Spreadsheet);
        let s = sheet(&mut doc);
        s.print.range = format!("A1:A{levels}");
        for level in 0..levels {
            s.ensure_cell(level + 1, 1).input = level.to_string();
        }
        let cuts: String = (0..levels)
            .map(|level| format!(r#"<cfvo type="num" val="{level}"/>"#))
            .collect();
        s.conditional_rules = vec![ConditionalRule {
            kind: "iconSet".into(),
            range: s.print.range.clone(),
            priority: 1,
            source_rule: Some(format!(
                r#"<cfRule type="iconSet"><iconSet iconSet="{family}" reverse="1">{cuts}</iconSet></cfRule>"#
            )),
            ..Default::default()
        }];
        doc.recalculate();
        assert!(doc.warnings.is_empty(), "{family} {:?}", doc.warnings);
        let icons = &sheet(&mut doc).conditional_icons;
        assert_eq!(
            icons
                .values()
                .map(|icon| u32::from(icon.level))
                .collect::<Vec<_>>(),
            (0..levels).rev().collect::<Vec<_>>(),
            "{family}"
        );
        let pages = layout::pages(&doc, &mut engine).unwrap();
        let draws = &pages[0].draws;
        assert!(
            draws
                .iter()
                .filter(|draw| matches!(draw, Draw::Path { .. }))
                .count()
                >= levels as usize,
            "{family}"
        );
        assert_eq!(
            draws
                .iter()
                .filter(|draw| matches!(draw, Draw::Glyph(_)))
                .count(),
            levels as usize,
            "{family}"
        );
    }
}

#[test]
fn color_scale_percentiles_interpolate_between_values_and_ignore_numeric_text() {
    let mut d = numeric_book();
    sheet(&mut d).cells.insert(
        "A5".into(),
        Cell {
            input: "'10000".into(),
            ..Default::default()
        },
    );
    sheet(&mut d).conditional_rules = vec![ConditionalRule {
        kind: "colorScale".into(),
        range: "A1:A5".into(),
        color_scale: Some(ConditionalColorScale {
            thresholds: vec![
                threshold("min", "0"),
                threshold("percentile", "25"),
                threshold("max", "0"),
            ],
            colors: vec![[0, 0, 0], [255, 0, 0], [255, 255, 255]],
        }),
        ..Default::default()
    }];
    d.recalculate();
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    let s = sheet(&mut d);
    assert_eq!(s.display_cell(1, 1).unwrap().style.fill, Some([0, 0, 0]));
    assert_eq!(s.display_cell(2, 1).unwrap().style.fill, Some([255, 7, 7]));
    assert_eq!(
        s.display_cell(4, 1).unwrap().style.fill,
        Some([255, 255, 255])
    );
    assert_eq!(s.display_cell(5, 1).unwrap().style.fill, None);
}
#[test]
fn visual_threshold_formulas_evaluate_without_overwriting_referenced_cells() {
    let mut d = numeric_book();
    sheet(&mut d).conditional_rules = vec![ConditionalRule {
        kind: "colorScale".into(),
        range: "A1:A4".into(),
        color_scale: Some(ConditionalColorScale {
            thresholds: vec![threshold("formula", "SUM(A1:A2)"), threshold("num", "100")],
            colors: vec![[0, 0, 0], [255, 255, 255]],
        }),
        ..Default::default()
    }];
    d.recalculate();
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    let s = sheet(&mut d);
    assert_eq!(s.display_cell(3, 1).unwrap().style.fill, Some([28, 28, 28]));
    assert_eq!(s.cell(1, 1).unwrap().value, "0");
    assert_eq!(s.cell(2, 1).unwrap().value, "10");
}
#[test]
fn data_bar_lengths_show_value_and_roundtrip_follow_classic_ooxml() {
    let t = Temp::new();
    let p = t.0.join("visual.xlsx");
    let mut d = numeric_book();
    let bar = ConditionalDataBar {
        minimum: threshold("min", "0"),
        maximum: threshold("max", "0"),
        color: [40, 100, 180],
        min_length: 10,
        max_length: 90,
        show_value: false,
    };
    sheet(&mut d).conditional_rules = vec![ConditionalRule {
        kind: "dataBar".into(),
        range: "A1:A4".into(),
        data_bar: Some(bar.clone()),
        ..Default::default()
    }];
    for right_to_left in [false, true, false] {
        sheet(&mut d).right_to_left = right_to_left;
        formats::save(&mut d, &p).unwrap();
        d = formats::open(&p).unwrap();
        let s = sheet(&mut d);
        assert_eq!(s.conditional_rules[0].data_bar.as_ref(), Some(&bar));
        assert_eq!(s.right_to_left, right_to_left);
        assert!((s.conditional_bars["A1"].length - 0.1).abs() < 0.0001);
        assert!((s.conditional_bars["A3"].length - 0.26).abs() < 0.0001);
        assert!((s.conditional_bars["A4"].length - 0.9).abs() < 0.0001);
        assert_eq!(s.cell(3, 1).unwrap().display, "20");
        s.print.range = "A1:A4".into();
        s.print.grid = false;
        let margins = s.print.page_margins();
        let pages = layout::pages(&d, &mut TextEngine::default()).unwrap();
        assert!(
            !pages
                .iter()
                .flat_map(|p| &p.draws)
                .any(|d| matches!(d, Draw::Glyph(_)))
        );
        let bars: Vec<_> = pages[0]
            .draws
            .iter()
            .filter_map(|draw| {
                if let Draw::GradientRect {
                    x, w, start, end, ..
                } = draw
                {
                    Some((*x, *w, *start, *end))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(bars.len(), 4);
        for (x, width, start, end) in bars {
            if right_to_left {
                assert!((pages[0].width - margins.right - x - width - 2.).abs() < 0.01);
                assert_eq!((start, end), ([255; 3], bar.color));
            } else {
                assert!((x - margins.left - 2.).abs() < 0.01);
                assert_eq!((start, end), (bar.color, [255; 3]));
            }
        }
        let pdf = t.0.join("bars.pdf");
        assert_eq!(
            wxele::pdf::export(&pages, &mut TextEngine::default(), &pdf).unwrap(),
            0
        );
        let bytes = std::fs::read(pdf).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/ShadingType 2"));
        assert!(!text.contains("/Subtype /Image"));
    }
    d.package = None;
    formats::save(&mut d, &t.0.join("restored.xlsx")).unwrap();
    let mut d = formats::open(&t.0.join("restored.xlsx")).unwrap();
    assert_eq!(
        sheet(&mut d).conditional_rules[0].data_bar.as_ref(),
        Some(&bar)
    );
}

#[test]
fn invalid_visual_threshold_does_not_replace_an_existing_workbook() {
    let t = Temp::new();
    let p = t.0.join("guard.xlsx");
    let mut d = numeric_book();
    sheet(&mut d).conditional_rules = vec![ConditionalRule {
        kind: "colorScale".into(),
        range: "A1:A4".into(),
        color_scale: Some(ConditionalColorScale {
            thresholds: vec![threshold("min", "0"), threshold("max", "0")],
            colors: vec![[0, 0, 0], [255, 255, 255]],
        }),
        ..Default::default()
    }];
    formats::save(&mut d, &p).unwrap();
    let before = std::fs::read(&p).unwrap();
    let scale = sheet(&mut d).conditional_rules[0]
        .color_scale
        .as_mut()
        .unwrap();
    scale.thresholds[0] = threshold("percentile", "150");
    assert!(formats::save(&mut d, &p).is_err());
    assert_eq!(std::fs::read(&p).unwrap(), before);
}

fn average_book(values: &[&str]) -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    for (i, v) in values.iter().enumerate() {
        sheet(&mut d).cells.insert(
            address(i as u32 + 1, 1),
            Cell {
                input: v.to_string(),
                ..Default::default()
            },
        );
    }
    d
}
#[test]
fn inclusive_average_conditions_ignore_text_booleans_and_overlapping_areas() {
    let mut d = average_book(&["0", "1", "2", "'100", "TRUE", ""]);
    sheet(&mut d).conditional_rules = vec![ConditionalRule {
        kind: "aboveAverage".into(),
        range: "A1:A6 A2:A3".into(),
        equal_average: true,
        format: DifferentialStyle {
            bold: Some(true),
            ..Default::default()
        },
        ..Default::default()
    }];
    d.recalculate();
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    for r in 1..=6 {
        assert_eq!(
            sheet(&mut d).display_cell(r, 1).unwrap().style.bold,
            [2, 3].contains(&r)
        );
    }
    sheet(&mut d).conditional_rules[0].above_average = false;
    d.recalculate();
    for r in 1..=6 {
        assert_eq!(
            sheet(&mut d).display_cell(r, 1).unwrap().style.bold,
            [1, 2].contains(&r)
        );
    }
}
#[test]
fn standard_deviation_conditions_and_signed_multipliers_roundtrip() {
    let t = Temp::new();
    let p = t.0.join("statistics.xlsx");
    let mut d = average_book(&["0", "1", "2"]);
    sheet(&mut d).conditional_rules = vec![ConditionalRule {
        kind: "aboveAverage".into(),
        range: "A1:A3".into(),
        std_dev: 1,
        format: DifferentialStyle {
            bold: Some(true),
            ..Default::default()
        },
        ..Default::default()
    }];
    for _ in 0..2 {
        formats::save(&mut d, &p).unwrap();
        d = formats::open(&p).unwrap();
        for r in 1..=3 {
            assert_eq!(sheet(&mut d).display_cell(r, 1).unwrap().style.bold, r == 3);
        }
        assert!(!d.warnings.iter().any(|w| w.contains("標準偏差")));
    }
    sheet(&mut d).conditional_rules[0].above_average = false;
    d.recalculate();
    for r in 1..=3 {
        assert_eq!(sheet(&mut d).display_cell(r, 1).unwrap().style.bold, r == 1);
    }
    sheet(&mut d).conditional_rules[0].above_average = true;
    sheet(&mut d).conditional_rules[0].std_dev = -1;
    formats::save(&mut d, &p).unwrap();
    d = formats::open(&p).unwrap();
    assert_eq!(sheet(&mut d).conditional_rules[0].std_dev, -1);
    for r in 1..=3 {
        assert_eq!(sheet(&mut d).display_cell(r, 1).unwrap().style.bold, r >= 2);
    }
    sheet(&mut d).conditional_rules[0].std_dev = 0;
    sheet(&mut d).conditional_rules[0].equal_average = true;
    formats::save(&mut d, &p).unwrap();
    d = formats::open(&p).unwrap();
    assert_eq!(sheet(&mut d).conditional_rules[0].std_dev, 0);
    assert!(sheet(&mut d).display_cell(2, 1).unwrap().style.bold);
}
#[test]
fn statistical_rules_handle_large_values_and_decimal_mean_boundaries() {
    for values in [["0.1", "0.2", "0.3"], ["-1e300", "0", "1e300"]] {
        let mut d = average_book(&values);
        sheet(&mut d).conditional_rules = vec![ConditionalRule {
            kind: "aboveAverage".into(),
            range: "A1:A3".into(),
            format: DifferentialStyle {
                italic: Some(true),
                ..Default::default()
            },
            ..Default::default()
        }];
        d.recalculate();
        let s = sheet(&mut d);
        for r in 1..=3 {
            assert_eq!(
                s.display_cell(r, 1).unwrap().style.italic,
                r == 3,
                "values={values:?}, row={r}, cells={:?}",
                s.cells
            );
        }
        sheet(&mut d).conditional_rules[0].equal_average = true;
        d.recalculate();
        assert!(sheet(&mut d).display_cell(2, 1).unwrap().style.italic);
        sheet(&mut d).conditional_rules[0].equal_average = false;
        sheet(&mut d).conditional_rules[0].std_dev = 1;
        d.recalculate();
        assert!(sheet(&mut d).display_cell(3, 1).unwrap().style.italic);
    }
}

#[test]
fn saved_formula_caches_retain_full_numeric_precision_and_large_exponents() {
    use calamine::{Data, Reader};
    let t = Temp::new();
    let p = t.0.join("precision.xlsx");
    let mut d = average_book(&["=1/3", "=1e300", "=1e-300"]);
    formats::save(&mut d, &p).unwrap();
    let mut independent = calamine::open_workbook_auto(&p).unwrap();
    let values = independent.worksheet_range("Sheet1").unwrap();
    for (r, expected) in [(0, 1f64 / 3.), (1, 1e300), (2, 1e-300)] {
        assert_eq!(values.get_value((r, 0)), Some(&Data::Float(expected)));
    }
    let mut d = formats::open(&p).unwrap();
    assert_eq!(
        sheet(&mut d)
            .cell(1, 1)
            .unwrap()
            .value
            .parse::<f64>()
            .unwrap(),
        1f64 / 3.
    );
    assert_eq!(sheet(&mut d).cell(2, 1).unwrap().display, "1E+300");
    assert_eq!(sheet(&mut d).cell(3, 1).unwrap().display, "1E-300");
}

fn border_rule(
    range: &str,
    priority: u32,
    right: bool,
    style: Option<&str>,
    color: Option<[u8; 3]>,
) -> ConditionalRule {
    let mut borders = DifferentialBorders::default();
    let edge = if right {
        &mut borders.right
    } else {
        &mut borders.left
    };
    edge.style = style.map(String::from);
    edge.color = color;
    ConditionalRule {
        range: range.into(),
        priority,
        format: DifferentialStyle {
            borders,
            ..Default::default()
        },
        ..Default::default()
    }
}
fn shared_edge(d: &mut Document) -> Vec<(f32, [u8; 4])> {
    let s = sheet(d);
    let draws = wxele::cells::sheet_draws(
        s,
        &[(1, 0., 20.)],
        &[(1, 0., 64.), (2, 64., 64.)],
        &mut TextEngine::default(),
        1.,
        false,
    );
    draws.into_iter().filter_map(|d|if let Draw::Path{commands,stroke:Some(stroke),..}=d {
        if matches!(commands.as_slice(),[PathCommand::Move(a),PathCommand::Line(b)] if a[0]==64. && b[0]==64.){Some((stroke.width,stroke.color))}else{None}
    }else{None}).collect()
}
#[test]
fn differential_border_style_and_color_merge_independently_over_adjacent_base_borders() {
    let mut d = average_book(&["1"]);
    let s = sheet(&mut d);
    s.cells.get_mut("A1").unwrap().style.borders.right = Some(CellBorder {
        style: "thick".into(),
        color: [0, 0, 255],
    });
    let mut b = Cell {
        input: "1".into(),
        ..Default::default()
    };
    b.style.borders.left = Some(CellBorder {
        style: "thick".into(),
        color: [0, 120, 0],
    });
    s.cells.insert("B1".into(), b);
    s.conditional_rules = vec![
        border_rule("A1", 1, true, Some("thin"), None),
        border_rule("A1", 2, true, None, Some([255, 0, 0])),
    ];
    d.recalculate();
    assert_eq!(shared_edge(&mut d), vec![(0.5, [255, 0, 0, 255])]);
    let s = sheet(&mut d);
    assert_eq!(
        s.cell(1, 1)
            .unwrap()
            .style
            .borders
            .right
            .as_ref()
            .unwrap()
            .style,
        "thick"
    );
    assert_eq!(
        s.display_cell(1, 1)
            .unwrap()
            .style
            .borders
            .right
            .as_ref()
            .unwrap()
            .style,
        "thin"
    );
    s.conditional_rules.remove(0);
    d.recalculate();
    assert_eq!(shared_edge(&mut d), vec![(2.25, [255, 0, 0, 255])]);
}
#[test]
fn conditional_clear_and_priority_override_conflicting_shared_cell_edges() {
    let mut d = average_book(&["1"]);
    sheet(&mut d).cells.insert(
        "B1".into(),
        Cell {
            input: "1".into(),
            ..Default::default()
        },
    );
    sheet(&mut d).conditional_rules = vec![
        border_rule("A1", 1, true, Some("thin"), Some([255, 0, 0])),
        border_rule("B1", 2, false, Some("thick"), Some([0, 0, 255])),
    ];
    d.recalculate();
    assert_eq!(shared_edge(&mut d), vec![(0.5, [255, 0, 0, 255])]);
    sheet(&mut d).conditional_rules[0]
        .format
        .borders
        .right
        .style = Some("none".into());
    d.recalculate();
    assert!(shared_edge(&mut d).is_empty());
}
#[test]
fn conditional_borders_and_diagonal_flags_roundtrip_and_recover() {
    let t = Temp::new();
    let p = t.0.join("border.xlsx");
    let mut d = average_book(&["1"]);
    let mut borders = DifferentialBorders::default();
    borders.bottom.style = Some("double".into());
    borders.bottom.color = Some([20, 80, 160]);
    borders.left.style = Some("none".into());
    borders.diagonal.style = Some("dashed".into());
    borders.diagonal.color = Some([160, 40, 80]);
    borders.diagonal_up = Some(true);
    borders.diagonal_down = Some(true);
    sheet(&mut d).conditional_rules = vec![ConditionalRule {
        format: DifferentialStyle {
            borders: borders.clone(),
            ..Default::default()
        },
        ..Default::default()
    }];
    for _ in 0..3 {
        formats::save(&mut d, &p).unwrap();
        d = formats::open(&p).unwrap();
        assert_eq!(sheet(&mut d).conditional_rules[0].format.borders, borders);
    }
    let s = sheet(&mut d);
    let style = &s.display_cell(1, 1).unwrap().style;
    assert_eq!(style.borders.bottom.as_ref().unwrap().style, "double");
    assert!(style.borders.diagonal_up && style.borders.diagonal_down);
    assert!(style.borders.left.is_none());
    let draws = wxele::cells::sheet_draws(
        s,
        &[(1, 0., 20.)],
        &[(1, 0., 64.)],
        &mut TextEngine::default(),
        1.,
        false,
    );
    assert_eq!(draws.iter().filter(|d|matches!(d,Draw::Path{stroke:Some(stroke),..}if stroke.color==[160,40,80,255]&&!stroke.dash.is_empty())).count(),2);
    let bytes = serde_json::to_vec(&d).unwrap();
    let mut recovered: Document = serde_json::from_slice(&bytes).unwrap();
    recovered.recalculate();
    assert_eq!(
        sheet(&mut recovered)
            .display_cell(1, 1)
            .unwrap()
            .style
            .borders
            .bottom
            .as_ref()
            .unwrap()
            .style,
        "double"
    );
}

#[test]
fn empty_and_aliased_differential_edges_preserve_clear_semantics_and_extensions() {
    use formats::{Element, Package};
    let t = Temp::new();
    let p = t.0.join("edge-source.xlsx");
    let mut d = average_book(&["1"]);
    sheet(&mut d)
        .cells
        .get_mut("A1")
        .unwrap()
        .style
        .borders
        .bottom = Some(CellBorder {
        style: "thick".into(),
        color: [0; 3],
    });
    sheet(&mut d).conditional_rules = vec![ConditionalRule {
        format: DifferentialStyle {
            bold: Some(true),
            ..Default::default()
        },
        ..Default::default()
    }];
    formats::save(&mut d, &p).unwrap();
    let mut package = Package::read(&p).unwrap();
    let mut styles = package.get("xl/styles.xml").unwrap();
    let dxf = styles
        .child_mut("dxfs")
        .unwrap()
        .elements_mut()
        .next()
        .unwrap();
    let mut border = Element::new("border");
    border.push(
        Element::new("start")
            .with("style", "thin")
            .with("test", "keep"),
    );
    border.push(Element::new("bottom"));
    let mut right = Element::new("right");
    right.push(Element::new("color").with("rgb", "FF008800"));
    border.push(right);
    dxf.push(border);
    package.put("xl/styles.xml", &styles);
    package.write(&p).unwrap();
    let mut d = formats::open(&p).unwrap();
    assert_eq!(
        sheet(&mut d).conditional_rules[0]
            .format
            .borders
            .right
            .style
            .as_deref(),
        Some("none")
    );
    assert!(
        sheet(&mut d)
            .display_cell(1, 1)
            .unwrap()
            .style
            .borders
            .bottom
            .is_none()
    );
    sheet(&mut d).conditional_rules[0].format.borders.left.color = Some([30, 80, 160]);
    formats::save(&mut d, &p).unwrap();
    let package = Package::read(&p).unwrap();
    let styles = package.get("xl/styles.xml").unwrap();
    let border = styles
        .child("dxfs")
        .unwrap()
        .elements()
        .last()
        .unwrap()
        .child("border")
        .unwrap();
    assert_eq!(border.child("left").unwrap().attr("test"), Some("keep"));
    assert_eq!(border.child("left").unwrap().attr("style"), Some("thin"));
    assert!(border.child("start").is_none());
    let mut d = formats::open(&p).unwrap();
    let style = &sheet(&mut d).display_cell(1, 1).unwrap().style;
    assert!(style.borders.bottom.is_none());
    assert_eq!(style.borders.left.as_ref().unwrap().color, [30, 80, 160]);
}

#[test]
fn conditional_owner_borders_control_the_perimeter_of_a_merged_cell() {
    let mut d = average_book(&["1"]);
    let s = sheet(&mut d);
    s.merges.push("A1:B2".into());
    for r in 1..=2 {
        s.cells
            .entry(address(r, 2))
            .or_default()
            .style
            .borders
            .right = Some(CellBorder {
            style: "thick".into(),
            color: [0, 0, 255],
        });
    }
    s.cells.get_mut("B2").unwrap().style.borders.bottom = Some(CellBorder {
        style: "thick".into(),
        color: [0, 0, 255],
    });
    let mut rule = border_rule("A1", 1, true, Some("thin"), Some([255, 0, 0]));
    rule.format.borders.bottom.style = Some("none".into());
    s.conditional_rules = vec![rule];
    d.recalculate();
    let draws = wxele::cells::sheet_draws(
        sheet(&mut d),
        &[(1, 0., 20.), (2, 20., 20.)],
        &[(1, 0., 64.), (2, 64., 64.)],
        &mut TextEngine::default(),
        1.,
        false,
    );
    let paths = draws
        .iter()
        .filter_map(|d| {
            if let Draw::Path {
                commands,
                stroke: Some(stroke),
                ..
            } = d
            {
                Some((commands, stroke))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(paths.len(), 2);
    for (commands, stroke) in paths {
        assert_eq!(stroke.color, [255, 0, 0, 255]);
        assert_eq!(stroke.width, 0.5);
        assert!(
            matches!(commands.as_slice(),[PathCommand::Move(a),PathCommand::Line(b)] if a[0]==128.&&b[0]==128.)
        );
    }
}
#[test]
fn priority_and_stop_rules_apply_to_color_scales_and_data_bars() {
    let mut d = numeric_book();
    sheet(&mut d).conditional_rules = vec![
        ConditionalRule {
            range: "A1:A4".into(),
            formulas: vec!["15".into()],
            stop_if_true: true,
            format: DifferentialStyle {
                fill: Some([200, 0, 0]),
                ..Default::default()
            },
            ..Default::default()
        },
        ConditionalRule {
            priority: 2,
            kind: "colorScale".into(),
            range: "A1:A4".into(),
            color_scale: Some(ConditionalColorScale {
                thresholds: vec![threshold("min", "0"), threshold("max", "0")],
                colors: vec![[0, 0, 0], [255, 255, 255]],
            }),
            ..Default::default()
        },
        ConditionalRule {
            priority: 3,
            kind: "dataBar".into(),
            range: "A1:A4".into(),
            data_bar: Some(ConditionalDataBar {
                minimum: threshold("num", "0"),
                maximum: threshold("num", "100"),
                color: [0, 0, 255],
                min_length: 0,
                max_length: 100,
                show_value: true,
            }),
            ..Default::default()
        },
    ];
    d.recalculate();
    let s = sheet(&mut d);
    assert_eq!(s.display_cell(3, 1).unwrap().style.fill, Some([200, 0, 0]));
    assert!(!s.conditional_bars.contains_key("A3"));
    assert!(s.conditional_bars.contains_key("A2"));
}

#[test]
fn color_without_an_explicit_conditional_line_style_is_not_written_as_inheritance() {
    let t = Temp::new();
    let p = t.0.join("border-guard.xlsx");
    let mut d = average_book(&["1"]);
    formats::save(&mut d, &p).unwrap();
    let before = std::fs::read(&p).unwrap();
    sheet(&mut d).conditional_rules = vec![border_rule("A1", 1, true, None, Some([255, 0, 0]))];
    assert!(formats::save(&mut d, &p).is_err());
    assert_eq!(std::fs::read(&p).unwrap(), before);
}
