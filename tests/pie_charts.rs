use wxele::{
    formats::{self, Element, Package},
    layout::{self, Draw, TextEngine},
    model::*,
    pdf,
};
fn book(kind: &str, values: &[f64]) -> Document {
    let mut doc = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut doc.content {
        let s = &mut ss[0];
        for (i, v) in values.iter().enumerate() {
            s.cells.insert(
                address(i as u32 + 1, 1),
                Cell {
                    input: format!("Item {}", i + 1),
                    ..Default::default()
                },
            );
            s.cells.insert(
                address(i as u32 + 1, 2),
                Cell {
                    input: v.to_string(),
                    ..Default::default()
                },
            );
        }
        s.charts.push({
            let mut chart = Chart::new("Pie chart", kind, format!("A1:B{}", values.len()));
            chart.z_order = 0;
            chart.anchor = Some(DrawingAnchor::Absolute {
                x: 20.,
                y: 50.,
                width: 400.,
                height: 300.,
            });
            chart
        });
        s.print.range = "A1:L30".into();
    }
    doc.recalculate();
    doc
}
fn sheet(doc: &Document) -> &Sheet {
    let Content::Sheets(ss) = &doc.content else {
        panic!()
    };
    &ss[0]
}
fn sheet_mut(doc: &mut Document) -> &mut Sheet {
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    &mut ss[0]
}
fn surface(doc: &Document, engine: &mut TextEngine) -> layout::Page {
    let s = sheet(doc);
    layout::chart_surface(s, &s.charts[0], engine, 400., 300.)
}
fn temp(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("wxele-pie-{}-{name}", std::process::id()))
}

#[test]
fn pie_and_doughnut_draw_live_categories_and_values_from_another_sheet() {
    for kind in ["円", "ドーナツ"] {
        let path = temp(&format!("workbook-source-{kind}.xlsx"));
        let mut doc = book(kind, &[1., 3.]);
        let owner = sheet_mut(&mut doc);
        owner.name = "グラフ台紙".into();
        if kind == "ドーナツ" {
            owner.ensure_cell(1, 3).input = "5".into();
            owner.ensure_cell(2, 3).input = "7".into();
            owner.charts[0].pie.doughnut_rings.push(DoughnutRing {
                range: Some("A1:C2".into()),
                name: "Outer".into(),
                color: Some([99, 51, 153, 255]),
                ..Default::default()
            });
        }
        let mut data = Sheet::new("参照データ");
        data.cells = owner.cells.clone();
        data.ensure_cell(1, 1).input = "参照先の項目".into();
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets.push(data);
        doc.recalculate();
        formats::save(&mut doc, &path).unwrap();
        let part = sheet(&doc).charts[0].source_part.clone().unwrap();
        let mut package = Package::read(&path).unwrap();
        let xml = String::from_utf8(package.parts[&part].clone()).unwrap();
        package
            .parts
            .insert(part, xml.replace("グラフ台紙", "参照データ").into_bytes());
        package.write(&path).unwrap();
        doc = formats::open(&path).unwrap();
        let draw = |doc: &Document| {
            layout::print_pages_for(
                doc,
                &mut TextEngine::default(),
                layout::PrintScope::Sheet(0),
            )
            .unwrap()
        };
        let page = draw(&doc);
        let text = |pages: &[layout::Page]| {
            pages
                .iter()
                .flat_map(|page| &page.draws)
                .filter_map(|draw| {
                    if let Draw::Glyph(glyph) = draw {
                        Some(glyph.unicode.as_str())
                    } else {
                        None
                    }
                })
                .collect::<String>()
        };
        assert!(text(&page).contains("参照先の項目"));
        if kind == "ドーナツ" {
            assert!(
                page.iter()
                    .flat_map(|page| &page.draws)
                    .any(|draw| matches!(
                        draw,
                        Draw::Path {
                            fill: Some([99, 51, 153, 255]),
                            ..
                        }
                    ))
            );
        }
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[1].ensure_cell(1, 1).input = "変更した項目".into();
        doc.recalculate();
        assert!(text(&draw(&doc)).contains("変更した項目"));
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn pie_and_doughnut_value_labels_use_the_literal_series_format() {
    for (kind, tag) in [("円", "pieChart"), ("ドーナツ", "doughnutChart")] {
        let path = temp(&format!("literal-format-{tag}.xlsx"));
        let mut doc = book(kind, &[1., 3.]);
        formats::save(&mut doc, &path).unwrap();
        let part = sheet(&doc).charts[0].source_part.as_ref().unwrap();
        let mut package = Package::read(&path).unwrap();
        let mut xml = package.get(part).unwrap();
        let group = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut(tag)
            .unwrap();
        let values = group.child_mut("ser").unwrap().child_mut("val").unwrap();
        values.remove("numRef");
        let mut literal = values.new_child("numLit");
        literal.push(literal.value_child("formatCode", "0.0%"));
        literal.push(literal.new_child("ptCount").with("val", "2"));
        for (index, raw) in [(0, "0.125"), (1, "0.375")] {
            let mut point = literal.new_child("pt").with("idx", &index.to_string());
            point.push(point.value_child("v", raw));
            literal.push(point);
        }
        values.push(literal);
        group.remove("dLbls");
        let mut labels = group.new_child("dLbls");
        let mut point = labels.new_child("dLbl");
        point.push(point.new_child("idx").with("val", "1"));
        point.push(
            point
                .new_child("numFmt")
                .with("formatCode", "0.000")
                .with("sourceLinked", "0"),
        );
        labels.push(point);
        labels.push(
            labels
                .new_child("numFmt")
                .with("formatCode", "General")
                .with("sourceLinked", "1"),
        );
        labels.push(labels.new_child("showVal").with("val", "1"));
        group.push(labels);
        package.put(part, &xml);
        package.write(&path).unwrap();
        doc = formats::open(&path).unwrap();
        let label_text = |doc: &Document| {
            layout::pages(doc, &mut TextEngine::default())
                .unwrap()
                .iter()
                .flat_map(|page| &page.draws)
                .filter_map(|draw| {
                    if let Draw::Glyph(glyph) = draw {
                        Some(glyph.unicode.as_str())
                    } else {
                        None
                    }
                })
                .collect::<String>()
        };
        let text = label_text(&doc);
        assert!(text.contains("12.5%") && text.contains("0.375"), "{text}");
        formats::save(&mut doc, &path).unwrap();
        assert_eq!(label_text(&formats::open(&path).unwrap()), text);
        let part = sheet(&doc).charts[0].source_part.clone().unwrap();
        let mut package = Package::read(&path).unwrap();
        let mut xml = package.get(&part).unwrap();
        let values = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut(tag)
            .unwrap()
            .child_mut("ser")
            .unwrap()
            .child_mut("val")
            .unwrap();
        let mut reference = values.new_child("numRef");
        reference.push(reference.value_child("f", "'参照できないシート'!$B$1:$B$2"));
        let mut cache = reference.new_child("numCache");
        cache
            .children
            .clone_from(&values.child("numLit").unwrap().children);
        reference.push(cache);
        values.remove("numLit");
        values.push(reference);
        package.put(&part, &xml);
        package.write(&path).unwrap();
        let mut detached = formats::open(&path).unwrap();
        assert_eq!(label_text(&detached), text);
        formats::save(&mut detached, &path).unwrap();
        assert_eq!(label_text(&formats::open(&path).unwrap()), text);
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn imported_pie_labels_render_and_keep_point_overrides_after_save() {
    check_imported_pie_labels(false);
    check_imported_pie_labels(true);
}

fn check_imported_pie_labels(cross_sheet: bool) {
    let (path, kind, tag) = if cross_sheet {
        (
            temp("doughnut-data-labels.xlsx"),
            "ドーナツ",
            "doughnutChart",
        )
    } else {
        (temp("pie-data-labels.xlsx"), "円", "pieChart")
    };
    let mut doc = book(kind, &[1., 2., 7., 3., 7., 5.]);
    sheet_mut(&mut doc).print.fit_width = true;
    if cross_sheet {
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        let mut source = Sheet::new("O'Brien 売上");
        source.visibility = SheetVisibility::Hidden;
        sheets.push(source);
    } else {
        sheet_mut(&mut doc).name = "O'Brien 売上".into();
    }
    sheet_mut(&mut doc).ensure_cell(1, 2).style.number_format = "0.00".into();
    doc.recalculate();
    formats::save(&mut doc, &path).unwrap();
    let part = sheet(&doc).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut chart = package.get(&part).unwrap();
    let group = chart
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut(tag)
        .unwrap();
    let mut labels = group.new_child("dLbls");
    let mut body = labels.new_child("txPr").with(
        "xmlns:d",
        "http://schemas.openxmlformats.org/drawingml/2006/main",
    );
    body.push(Element::new("d:bodyPr"));
    let mut paragraph = Element::new("d:p");
    let mut properties = Element::new("d:pPr");
    let mut run = Element::new("d:defRPr").with("sz", "900").with("b", "1");
    let mut fill = Element::new("d:solidFill");
    fill.push(Element::new("d:srgbClr").with("val", "923456"));
    run.push(fill);
    properties.push(run);
    paragraph.push(properties);
    body.push(paragraph);
    labels.push(body);
    labels.push(labels.new_child("dLblPos").with("val", "outEnd"));
    labels.push(labels.new_child("showCatName").with("val", "1"));
    labels.push(labels.new_child("showSerName").with("val", "1"));
    labels.push(labels.new_child("showPercent").with("val", "1"));
    labels.push(labels.value_child("separator", " / "));
    labels.push(labels.new_child("showLeaderLines").with("val", "1"));
    let mut leaders = labels.new_child("leaderLines");
    let mut properties = leaders.new_child("spPr");
    let mut line = Element::new("a:ln")
        .with(
            "xmlns:a",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
        )
        .with("w", "12700");
    let mut fill = Element::new("a:solidFill");
    fill.push(Element::new("a:srgbClr").with("val", "123456"));
    line.push(fill);
    line.push(Element::new("a:prstDash").with("val", "dash"));
    properties.push(line);
    leaders.push(properties);
    labels.push(leaders);
    group.push(labels.clone());
    let series = group.child_mut("ser").unwrap();
    let mut name = series.new_child("tx");
    name.push(name.value_child("v", "Revenue"));
    series.children.insert(2, formats::Node::Element(name));
    let mut overrides = series.new_child("dLbls");
    let mut linked_format = overrides.new_child("dLbl");
    linked_format.push(linked_format.new_child("idx").with("val", "0"));
    linked_format.push(
        linked_format
            .new_child("numFmt")
            .with("formatCode", "General")
            .with("sourceLinked", "1"),
    );
    linked_format.push(linked_format.new_child("showVal").with("val", "1"));
    overrides.push(linked_format);
    let mut hidden = overrides.new_child("dLbl");
    hidden.push(hidden.new_child("idx").with("val", "1"));
    hidden.push(hidden.new_child("delete").with("val", "1"));
    overrides.push(hidden);
    let mut explicit_format = overrides.new_child("dLbl");
    explicit_format.push(explicit_format.new_child("idx").with("val", "2"));
    explicit_format.push(
        explicit_format
            .new_child("numFmt")
            .with("formatCode", "0.0%")
            .with("sourceLinked", "0"),
    );
    let mut body = explicit_format.new_child("txPr").with(
        "xmlns:d",
        "http://schemas.openxmlformats.org/drawingml/2006/main",
    );
    body.push(Element::new("d:bodyPr"));
    let mut paragraph = Element::new("d:p");
    paragraph.push(
        Element::new("d:endParaRPr")
            .with("sz", "1000")
            .with("b", "0"),
    );
    body.push(paragraph);
    explicit_format.push(body);
    overrides.push(explicit_format);
    let mut literal = overrides.new_child("dLbl");
    literal.push(literal.new_child("idx").with("val", "3"));
    let mut text = literal.new_child("tx");
    let mut rich = text.new_child("rich").with(
        "xmlns:d",
        "http://schemas.openxmlformats.org/drawingml/2006/main",
    );
    let mut paragraph = Element::new("d:p");
    rich.push(Element::new("d:bodyPr"));
    for value in ["Custom ", "label"] {
        let mut run = Element::new("d:r");
        if value == "label" {
            let mut properties = Element::new("d:rPr").with("sz", "1000").with("b", "0");
            let mut fill = Element::new("d:solidFill");
            fill.push(Element::new("d:srgbClr").with("val", "126A45"));
            properties.push(fill);
            run.push(properties);
        }
        let mut content = Element::new("d:t");
        content.children.push(formats::Node::Text(value.into()));
        run.push(content);
        paragraph.push(run);
    }
    rich.push(paragraph);
    text.push(rich);
    literal.push(text);
    overrides.push(literal);
    let mut cached = overrides.new_child("dLbl");
    cached.push(cached.new_child("idx").with("val", "4"));
    let mut text = cached.new_child("tx");
    let mut reference = text.new_child("strRef");
    let cache_reference = if cross_sheet {
        "'O''Brien 売上'!#REF!"
    } else {
        "'[Other.xlsx]O''Brien 売上'!$E$50"
    };
    reference.push(reference.value_child("f", cache_reference));
    let mut cache = reference.new_child("strCache");
    cache.push(cache.new_child("ptCount").with("val", "1"));
    let mut point = cache.new_child("pt").with("idx", "0");
    point.push(point.value_child("v", "Cached label"));
    cache.push(point);
    reference.push(cache);
    text.push(reference);
    cached.push(text);
    let mut linked = cached.clone();
    linked.child_mut("idx").unwrap().set("val", "5");
    linked
        .child_mut("tx")
        .unwrap()
        .child_mut("strRef")
        .unwrap()
        .child_mut("f")
        .unwrap()
        .children = vec![formats::Node::Text("'O''Brien 売上'!$E$50".into())];
    overrides.push(cached);
    overrides.push(linked);
    let mut leaders = overrides.new_child("leaderLines");
    let mut properties = leaders.new_child("spPr");
    properties.push(
        Element::new("a:ln")
            .with(
                "xmlns:a",
                "http://schemas.openxmlformats.org/drawingml/2006/main",
            )
            .with("w", "25400"),
    );
    leaders.push(properties);
    overrides.push(leaders);
    series.push(overrides);
    package.put(&part, &chart);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let text = |page: &layout::Page| {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    for label in ["Initial linked label", "Updated linked label", ""] {
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[usize::from(cross_sheet)].ensure_cell(50, 5).input = label.into();
        doc.recalculate();
        assert_eq!(
            sheet(&doc).charts[0]
                .pie
                .labels
                .leader_style
                .outline
                .width_emu,
            Some(25400)
        );
        let styled_label = sheet(&doc).charts[0].pie.labels.points[&2]
            .text_style
            .as_ref()
            .unwrap();
        assert_eq!(styled_label.size_hundredths, 1000);
        assert!(!styled_label.bold);
        assert_eq!(styled_label.color, [0x92, 0x34, 0x56]);
        let mut engine = TextEngine::default();
        let mut pages = layout::pages(&doc, &mut engine).unwrap();
        if !cross_sheet {
            pages.push(surface(&doc, &mut engine));
        }
        for page in pages {
            let content = text(&page);
            let styled = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.color == [0x92, 0x34, 0x56] => {
                        Some(glyph.unicode.as_str())
                    }
                    _ => None,
                })
                .collect::<String>();
            assert!(styled.contains("Revenue / Item 3 / 28.0%"), "{styled}");
            let rich_run = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.color == [0x12, 0x6a, 0x45] => {
                        Some(glyph.unicode.as_str())
                    }
                    _ => None,
                })
                .collect::<String>();
            assert_eq!(rich_run, "label");
            // A line break can consume the space before the percentage.
            let compact: String = content.chars().filter(|ch| !ch.is_whitespace()).collect();
            assert!(compact.contains("Revenue/Item1/1.00/4%"), "{content}");
            assert!(content.contains("Revenue / Item 3 / 28.0%"), "{content}");
            assert!(content.contains("Custom label"), "{content}");
            assert_eq!(content.contains("Cached label"), !cross_sheet, "{content}");
            assert_eq!(content.contains("#REF!"), cross_sheet, "{content}");
            assert_eq!(
                content.contains("Initial linked label"),
                label.starts_with("Initial")
            );
            assert_eq!(
                content.contains("Updated linked label"),
                label.starts_with("Updated")
            );
            assert!(!content.contains("Item 2 / 8%"), "{content}");
            assert!(!content.contains("Item 4 / 12%"), "{content}");
            assert!(!content.contains("Item 6 / 20%"), "{content}");
            assert_eq!(
                page.draws
                    .iter()
                    .filter(|draw| matches!(
                        draw,
                        Draw::Path { fill: None, stroke: Some(stroke), .. }
                            if stroke.color == [0x12, 0x34, 0x56, 255]
                                && stroke.width > 0.65 && !stroke.dash.is_empty()
                    ))
                    .count(),
                if label.is_empty() { 4 } else { 5 }
            );
        }
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        assert_eq!(
            sheet(&doc).charts[0].pie.labels.points[&5]
                .custom_text
                .as_deref(),
            Some(label)
        );
        assert_eq!(
            sheet(&doc).charts[0].pie.labels.points[&4]
                .custom_text_reference
                .as_deref(),
            Some(cache_reference)
        );
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn imported_doughnut_renders_outer_series_and_keeps_it_across_save() {
    let path = temp("multiple-doughnut-rings.xlsx");
    let mut doc = book("ドーナツ", &[1., 1.]);
    for (row, input) in [(1, "3"), (2, "1")] {
        sheet_mut(&mut doc).ensure_cell(row, 3).input = input.into();
    }
    doc.recalculate();
    formats::save(&mut doc, &path).unwrap();
    let part = sheet(&doc).charts[0].source_part.as_ref().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut xml = package.get(part).unwrap();
    let group = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("doughnutChart")
        .unwrap();
    let mut ring = group.child("ser").unwrap().clone();
    ring.child_mut("idx").unwrap().set("val", "1");
    ring.child_mut("order").unwrap().set("val", "1");
    ring.remove("dPt");
    let mut paint = ring.new_child("spPr");
    let mut fill = Element::new("a:solidFill").with(
        "xmlns:a",
        "http://schemas.openxmlformats.org/drawingml/2006/main",
    );
    fill.push(Element::new("a:srgbClr").with("val", "663399"));
    paint.push(fill);
    ring.children.insert(2, formats::Node::Element(paint));
    let mut name = ring.new_child("tx");
    name.push(name.value_child("v", "Outer"));
    ring.children.insert(2, formats::Node::Element(name));
    let mut labels = ring.new_child("dLbls");
    let mut hidden = labels.new_child("dLbl");
    hidden.push(hidden.new_child("idx").with("val", "1"));
    hidden.push(hidden.new_child("delete").with("val", "1"));
    labels.push(hidden);
    labels.push(labels.new_child("showSerName").with("val", "1"));
    labels.push(labels.new_child("showPercent").with("val", "1"));
    ring.children.insert(4, formats::Node::Element(labels));
    let reference = ring.child_mut("val").unwrap().child_mut("numRef").unwrap();
    let formula = reference.child("f").unwrap().text().replace("$B$", "$C$");
    reference.child_mut("f").unwrap().children = vec![formats::Node::Text(formula)];
    let at = group
        .children
        .iter()
        .rposition(|node| matches!(node, formats::Node::Element(e) if e.local() == "ser"))
        .unwrap()
        + 1;
    group.children.insert(at, formats::Node::Element(ring));
    package.put(part, &xml);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    assert_eq!(
        sheet(&doc).charts[0].pie.doughnut_rings[0].range.as_deref(),
        Some("A1:C2")
    );
    let outer = |page: &layout::Page| {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Path {
                    commands,
                    fill: Some([0x66, 0x33, 0x99, 255]),
                    ..
                } => Some(commands.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let mut engine = TextEngine::default();
    let labels = |page: &layout::Page| {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    let page = surface(&doc, &mut engine);
    let before = outer(&page);
    assert!(labels(&page).contains("Outer, 75%"));
    assert!(!labels(&page).contains("Outer, 25%"));
    assert_eq!(before.len(), 2);
    sheet_mut(&mut doc).ensure_cell(1, 3).input = "1".into();
    doc.recalculate();
    let updated = outer(&surface(&doc, &mut engine));
    assert_ne!(before, updated);
    let print_page = layout::pages(&doc, &mut engine).unwrap().remove(0);
    let printed = outer(&print_page);
    assert!(labels(&print_page).contains("Outer, 50%"));
    assert_eq!(printed.len(), 2);
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let page = surface(&reopened, &mut engine);
    assert_eq!(updated, outer(&page));
    assert!(labels(&page).contains("Outer, 50%"));
    assert_eq!(
        printed,
        outer(&layout::pages(&reopened, &mut engine).unwrap().remove(0))
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn slice_explosion_uses_series_default_and_point_override_in_print_and_xlsx() {
    for kind in ["円", "ドーナツ"] {
        let path = temp(if kind == "円" {
            "exploded-pie.xlsx"
        } else {
            "exploded-doughnut.xlsx"
        });
        let mut doc = book(kind, &[1., 1.]);
        let mut engine = TextEngine::default();
        let starts = |page: &layout::Page| {
            page.draws
                .iter()
                .filter_map(|draw| {
                    let Draw::Path {
                        commands,
                        fill: Some(_),
                        ..
                    } = draw
                    else {
                        return None;
                    };
                    match commands.as_slice() {
                        [PathCommand::Move(point), PathCommand::Cubic(_), ..] => Some(*point),
                        _ => None,
                    }
                })
                .collect::<Vec<_>>()
        };
        let plain = starts(&surface(&doc, &mut engine));
        let plain_print = layout::pages(&doc, &mut engine).unwrap().remove(0);
        let options = &mut sheet_mut(&mut doc).charts[0].pie;
        options.explosion = 40;
        options.point_explosions.insert(0, 0);
        let moved = starts(&surface(&doc, &mut engine));
        assert_eq!(moved.len(), 2);
        assert!((moved[0][0] - plain[0][0]).abs() < 0.01);
        assert!(moved[1][0] < plain[1][0] - 15.);
        let moved_print = layout::pages(&doc, &mut engine).unwrap().remove(0);
        assert_ne!(starts(&plain_print), starts(&moved_print));
        formats::save(&mut doc, &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        let options = &sheet(&reopened).charts[0].pie;
        assert_eq!(options.explosion, 40);
        assert_eq!(options.point_explosions.get(&0), Some(&0));
        assert_eq!(moved, starts(&surface(&reopened, &mut engine)));
        let reopened_print = layout::pages(&reopened, &mut engine).unwrap().remove(0);
        assert_eq!(starts(&moved_print), starts(&reopened_print));
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn pie_numeric_category_format_uses_live_values_and_the_source_date_system() {
    let path = temp("numeric-category-format.xlsx");
    let mut doc = book("円", &[1., 2.]);
    doc.date_system = wxele::date_format::DateSystem::Excel1904;
    let sheet = sheet_mut(&mut doc);
    sheet.ensure_cell(1, 1).input = "1".into();
    let second = sheet.ensure_cell(2, 1);
    second.input = "2".into();
    second.style.number_format = "0\"個\"".into();
    doc.recalculate();
    formats::save(&mut doc, &path).unwrap();
    let part = sheet_mut(&mut doc).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut xml = package.get(&part).unwrap();
    let category = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("pieChart")
        .unwrap()
        .child_mut("ser")
        .unwrap()
        .child_mut("cat")
        .unwrap();
    let formula = category
        .child("strRef")
        .unwrap()
        .child("f")
        .unwrap()
        .clone();
    category.remove("strRef");
    let mut reference = Element::new("c:numRef");
    reference.push(formula);
    let mut cache = Element::new("c:numCache");
    let mut format = Element::new("c:formatCode");
    format
        .children
        .push(formats::Node::Text("yyyy-mm-dd".into()));
    cache.push(format);
    cache.push(Element::new("c:ptCount").with("val", "2"));
    reference.push(cache);
    category.push(reference);
    package.put(&part, &xml);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let assert_labels = |draws: &[Draw], date: &str| {
        let text: String = draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(text.contains(date) && text.contains("2個"), "{text}");
    };
    assert_labels(&surface(&doc, &mut engine).draws, "1904-01-02");
    sheet_mut(&mut doc).ensure_cell(1, 1).input = "3".into();
    doc.recalculate();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let printed = layout::pages(&reopened, &mut engine).unwrap();
    assert_labels(&printed[0].draws, "1904-01-04");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn horizontal_pie_values_keep_slices_when_the_category_range_is_shorter() {
    use wxele::sheet_edit::{self, Action, Axis};
    let path = temp("horizontal-short-categories.xlsx");
    let mut doc = book("円", &[1., 2., 3.]);
    let sheet = sheet_mut(&mut doc);
    sheet.ensure_cell(1, 1).input = "Alpha".into();
    sheet.ensure_cell(1, 2).input = "Beta".into();
    for (col, value) in [(1, "1"), (2, "2"), (3, "3")] {
        sheet.ensure_cell(2, col).input = value.into();
    }
    sheet.charts[0]
        .pie
        .point_colors
        .insert(2, [22, 69, 153, 255]);
    doc.recalculate();
    formats::save(&mut doc, &path).unwrap();
    let part = sheet_mut(&mut doc).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut xml = package.get(&part).unwrap();
    let series = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("pieChart")
        .unwrap()
        .child_mut("ser")
        .unwrap();
    for (container, reference, area) in [
        ("cat", "strRef", "$A$1:$B$1"),
        ("val", "numRef", "$A$2:$C$2"),
    ] {
        let formula = series
            .child_mut(container)
            .unwrap()
            .child_mut(reference)
            .unwrap()
            .child_mut("f")
            .unwrap();
        let old = formula.text();
        let (sheet, _) = old.rsplit_once('!').unwrap();
        formula.children = vec![formats::Node::Text(format!("{sheet}!{area}"))];
    }
    package.put(&part, &xml);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let assert_draws = |draws: &[Draw]| {
        let fills: Vec<_> = draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Path {
                    commands,
                    fill: Some(fill),
                    ..
                } if commands
                    .iter()
                    .any(|command| matches!(command, PathCommand::Cubic(_))) =>
                {
                    Some(*fill)
                }
                _ => None,
            })
            .collect();
        assert_eq!(fills.len(), 3);
        assert_eq!(fills[2], [22, 69, 153, 255]);
        let text: String = draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(text.contains("Alpha") && text.contains("Beta"), "{text}");
    };
    assert_draws(&surface(&doc, &mut engine).draws);
    sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Insert, 2, 1).unwrap();
    assert_eq!(
        sheet_mut(&mut doc).charts[0].pie.point_colors[&3],
        [22, 69, 153, 255]
    );
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    assert_draws(&surface(&reopened, &mut engine).draws);
    assert_draws(&layout::pages(&reopened, &mut engine).unwrap()[0].draws);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn row_edits_keep_pie_legend_and_outline_on_the_same_points() {
    use wxele::sheet_edit::{self, Action, Axis};
    let path = temp("slice-row-edits.xlsx");
    let mut doc = book("円", &[1., 2., 3.]);
    let chart = &mut sheet_mut(&mut doc).charts[0];
    chart
        .edits
        .legend_points_hidden
        .extend([(1, true), (2, true)]);
    chart.pie.outlines.points.insert(
        1,
        ChartGridline {
            color: Some([40, 70, 90, 255]),
            outline: Default::default(),
        },
    );
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    let legend_indices = |doc: &Document| {
        let source = sheet(doc).charts[0].source_part.as_deref().unwrap();
        let xml = doc.package.as_deref().unwrap().get(source).unwrap();
        xml.child("chart")
            .unwrap()
            .child("legend")
            .unwrap()
            .elements()
            .filter(|node| node.local() == "legendEntry")
            .map(|entry| {
                entry
                    .child("idx")
                    .unwrap()
                    .attr("val")
                    .unwrap()
                    .parse::<u32>()
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(legend_indices(&doc), [1, 2]);
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
    assert_eq!(legend_indices(&doc), [2, 3]);
    assert!(sheet(&doc).charts[0].pie.outlines.points.contains_key(&2));
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Delete, 3, 1).unwrap();
    assert_eq!(legend_indices(&doc), [2]);
    assert!(sheet(&doc).charts[0].pie.outlines.points.is_empty());
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(legend_indices(&formats::open(&path).unwrap()), [2]);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn pie_gradients_inherit_from_series_and_round_trip_point_overrides() {
    let path = temp("slice-gradient-input.xlsx");
    let regenerated = temp("slice-gradient-output.xlsx");
    let mut doc = book("円", &[1., 2., 3.]);
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    let part = sheet(&doc).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut xml = package.get(&part).unwrap();
    let series = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("pieChart")
        .unwrap()
        .child_mut("ser")
        .unwrap();
    let gradient = |color: &str| {
        let mut fill = Element::new("a:gradFill");
        let mut stops = Element::new("a:gsLst");
        for (pos, rgb) in [("0", color), ("100000", "FAFAFA")] {
            let mut stop = Element::new("a:gs").with("pos", pos);
            stop.push(Element::new("a:srgbClr").with("val", rgb));
            stops.push(stop);
        }
        fill.push(stops);
        fill.push(
            Element::new("a:lin")
                .with("ang", "2700000")
                .with("scaled", "1"),
        );
        fill
    };
    let mut properties = Element::new("c:spPr");
    properties.push(gradient("4466AA"));
    series
        .children
        .insert(2, formats::Node::Element(properties));
    for point in series.elements_mut().filter(|el| el.local() == "dPt") {
        let index = point.child("idx").unwrap().attr("val").unwrap().to_owned();
        let shape = point.child_mut("spPr").unwrap();
        if index != "2" {
            shape.remove("solidFill");
        }
        if index == "1" {
            shape.push(gradient("A04060"));
        }
    }
    package.put(&part, &xml);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let original = &sheet(&doc).charts[0].pie;
    let mut fresh = book("円", &[1., 2., 3.]);
    let pie = &mut sheet_mut(&mut fresh).charts[0].pie;
    pie.gradients = original.gradients.clone();
    pie.point_colors = original.point_colors.clone();
    formats::save(&mut fresh, &regenerated).unwrap();
    let mut engine = TextEngine::default();
    for mut doc in [doc, formats::open(&regenerated).unwrap()] {
        for data_label_keys in [false, true] {
            let chart = &mut sheet_mut(&mut doc).charts[0];
            chart.series_legend = !data_label_keys;
            chart.pie.labels.default.legend_key = data_label_keys;
            chart.pie.labels.default.position = PieLabelPosition::Outside;
            let chart = surface(&doc, &mut engine);
            let pages = layout::pages(&doc, &mut engine).unwrap();
            for draws in [&chart.draws, &pages[0].draws] {
                for color in [[0x44, 0x66, 0xAA, 255], [0xA0, 0x40, 0x60, 255]] {
                    let matches = draws
                        .iter()
                        .filter(|draw| {
                            matches!(
                                draw, Draw::GradientFill { stops, clip_path: Some(_), .. }
                                    if stops.first() == Some(&(0, color))
                            )
                        })
                        .count();
                    assert_eq!(matches, 2, "data_label_keys={data_label_keys}");
                }
            }
        }
    }
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(regenerated).unwrap();
}

#[test]
fn pie_slice_outlines_round_trip_and_draw_in_the_plot_legend_and_print() {
    let path = temp("slice-outlines.xlsx");
    let mut doc = book("ドーナツ", &[1., 2.]);
    let chart = &mut sheet_mut(&mut doc).charts[0];
    let series_outline = ChartGridline {
        color: Some([24, 68, 145, 255]),
        outline: ChartMarkerOutline {
            width_emu: Some(19_050),
            preset_dash: Some("dash".into()),
            ..Default::default()
        },
    };
    chart.pie.outlines.series = Some(series_outline);
    chart.pie.outlines.points.insert(
        1,
        ChartGridline {
            color: Some([0; 4]),
            outline: Default::default(),
        },
    );
    chart.pie.doughnut_rings.push(DoughnutRing {
        range: Some(chart.range.clone()),
        outlines: PieSliceOutlines {
            series: Some(ChartGridline {
                color: Some([120, 37, 76, 255]),
                outline: Default::default(),
            }),
            ..Default::default()
        },
        ..Default::default()
    });
    let mut engine = TextEngine::default();
    for _ in 0..2 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let chart = surface(&doc, &mut engine);
        let print = layout::pages(&doc, &mut engine).unwrap();
        for (draws, unscaled) in [(&chart.draws, true), (&print[0].draws, false)] {
            let dark_paths: Vec<_> = draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Path {
                        stroke: Some(stroke),
                        commands,
                        ..
                    } if stroke.color == [24, 68, 145, 255] => Some((stroke, commands)),
                    _ => None,
                })
                .collect();
            assert_eq!(dark_paths.len(), 2);
            assert!(
                dark_paths.iter().all(
                    |(stroke, _)| (!unscaled || stroke.width == 1.5) && !stroke.dash.is_empty()
                )
            );
            assert!(dark_paths.iter().any(|(_, commands)| {
                commands
                    .iter()
                    .any(|command| matches!(command, wxele::model::PathCommand::Cubic(_)))
            }));
            assert!(draws.iter().any(|draw| matches!(draw, Draw::Path {stroke: Some(stroke), ..} if stroke.color == [120, 37, 76, 255])));
        }
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn pie_and_doughnut_round_trip_have_no_axes_and_keep_options_and_point_colors() {
    for kind in ["円", "ドーナツ"] {
        let path = temp(if kind == "円" {
            "pie.xlsx"
        } else {
            "doughnut.xlsx"
        });
        let mut doc = book(kind, &[1., 2., 3.]);
        sheet_mut(&mut doc).charts[0].pie = PieOptions {
            first_angle: 75,
            hole_size: 65,
            ..Default::default()
        };
        sheet_mut(&mut doc).charts[0]
            .pie
            .point_colors
            .insert(0, [8, 16, 24, 128]);
        for _ in 0..2 {
            formats::save(&mut doc, &path).unwrap();
            doc = formats::open(&path).unwrap();
            let c = &sheet(&doc).charts[0];
            assert_eq!(c.kind, kind);
            assert_eq!(c.pie.first_angle, 75);
            if kind == "ドーナツ" {
                assert_eq!(c.pie.hole_size, 65);
            }
            assert_eq!(c.range, "A1:B3");
            assert_eq!(c.pie.point_colors.get(&0), Some(&[8, 16, 24, 128]));
            let xml = Package::read(&path)
                .unwrap()
                .get(c.source_part.as_ref().unwrap())
                .unwrap();
            let plot = xml.child("chart").unwrap().child("plotArea").unwrap();
            assert!(plot.child("catAx").is_none());
            assert!(plot.child("valAx").is_none());
            let group = plot
                .child(if kind == "円" {
                    "pieChart"
                } else {
                    "doughnutChart"
                })
                .unwrap();
            assert!(group.child("axId").is_none());
            let points = group
                .child("ser")
                .unwrap()
                .elements()
                .filter(|e| e.local() == "dPt")
                .count();
            assert_eq!(points, 3);
        }
        let mut recovered: Document =
            serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
        recovered.recalculate();
        let other = temp(if kind == "円" {
            "pie-recovery.xlsx"
        } else {
            "donut-recovery.xlsx"
        });
        formats::save(&mut recovered, &other).unwrap();
        assert_eq!(
            sheet(&formats::open(&other).unwrap()).charts[0]
                .pie
                .first_angle,
            75
        );
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(other).unwrap();
    }
}

#[test]
fn donut_has_a_real_hole_and_angle_rotates_actual_raster_sectors() {
    let mut doc = book("ドーナツ", &[1., 1., 1., 1.]);
    let mut engine = TextEngine::default();
    let pixel = |bytes: &[u8], w: u32, x: usize, y: usize| {
        bytes[(y * w as usize + x) * 4..(y * w as usize + x) * 4 + 3].to_vec()
    };
    let p = surface(&doc, &mut engine);
    // Locate the quarter-circle geometry rather than assuming a fixed legend width.
    let sector = p
        .draws
        .iter()
        .find_map(|d| match d {
            Draw::Path { commands, .. }
                if commands.iter().any(|c| matches!(c, PathCommand::Cubic(_))) =>
            {
                Some(commands)
            }
            _ => None,
        })
        .unwrap();
    let PathCommand::Move(top) = sector[0] else {
        panic!()
    };
    let PathCommand::Cubic(quarter) = sector[1] else {
        panic!()
    };
    let center = [top[0], quarter[5]];
    let radius = quarter[4] - center[0];
    assert!(radius > 40.);
    let sample = [
        (center[0] + radius * 0.7) as usize,
        (center[1] - radius * 0.2) as usize,
    ];
    let (w, _, rgba) = engine.raster(&p, 1.);
    assert_eq!(
        pixel(&rgba, w, center[0] as usize, center[1] as usize),
        vec![248, 250, 252]
    );
    assert_eq!(pixel(&rgba, w, sample[0], sample[1]), CHART_COLORS[0]);
    sheet_mut(&mut doc).charts[0].pie.first_angle = 90;
    let p = surface(&doc, &mut engine);
    let (w, _, rgba) = engine.raster(&p, 1.);
    assert_eq!(pixel(&rgba, w, sample[0], sample[1]), CHART_COLORS[3]);
    sheet_mut(&mut doc).charts[0]
        .pie
        .point_colors
        .insert(3, [10, 20, 30, 255]);
    let p = surface(&doc, &mut engine);
    let (w, _, rgba) = engine.raster(&p, 1.);
    assert_eq!(pixel(&rgba, w, sample[0], sample[1]), [10, 20, 30]);
    sheet_mut(&mut doc).charts[0].kind = "円".into();
    let p = surface(&doc, &mut engine);
    let (w, _, rgba) = engine.raster(&p, 1.);
    assert_ne!(
        pixel(&rgba, w, center[0] as usize, center[1] as usize),
        vec![248, 250, 252]
    );
}

#[test]
fn all_points_are_drawn_and_extreme_values_produce_finite_bezier_geometry() {
    for values in [
        vec![1e300, -2e300, 3e300],
        vec![1e-300, 2e-300, 3e-300],
        vec![1.; 150],
    ] {
        let doc = book("円", &values);
        let p = surface(&doc, &mut TextEngine::default());
        let paths = p
            .draws
            .iter()
            .filter_map(|d| {
                if let Draw::Path {
                    commands,
                    fill: Some(_),
                    ..
                } = d
                {
                    commands
                        .iter()
                        .any(|c| matches!(c, PathCommand::Cubic(_)))
                        .then_some(commands)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(paths.len(), values.len());
        for command in paths.into_iter().flatten() {
            let points: &[f32] = match command {
                PathCommand::Move(a) | PathCommand::Line(a) => a,
                PathCommand::Quad(a) => a,
                PathCommand::Cubic(a) => a,
                PathCommand::Close => &[],
            };
            assert!(points.iter().all(|n| n.is_finite()));
        }
    }
    let doc = book("円", &[0., 0.]);
    assert!(
        !surface(&doc, &mut TextEngine::default())
            .draws
            .iter()
            .any(|d| matches!(d, Draw::Path {commands,..} if commands.iter().any(|c|matches!(c,PathCommand::Cubic(_)))))
    );
}

#[test]
fn editing_options_preserves_chart_extensions_and_invalid_values_do_not_overwrite() {
    let path = temp("extensions.xlsx");
    let mut doc = book("ドーナツ", &[1., 2.]);
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    let part = sheet(&doc).charts[0].source_part.clone().unwrap();
    let mut p = Package::read(&path).unwrap();
    let mut xml = p.get(&part).unwrap();
    let group = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("doughnutChart")
        .unwrap();
    group.child_mut("holeSize").unwrap().set("test", "keep");
    let mut ext = Element::new("c:extLst");
    ext.push(Element::new("c:ext").with("uri", "urn:wxele:pie-test"));
    group.push(ext);
    p.put(&part, &xml);
    p.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let chart = &mut sheet_mut(&mut doc).charts[0];
    chart.pie.first_angle = 120;
    chart.pie.hole_size = 70;
    formats::save(&mut doc, &path).unwrap();
    let xml = Package::read(&path).unwrap().get(&part).unwrap();
    let group = xml
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("doughnutChart")
        .unwrap();
    assert_eq!(group.child("holeSize").unwrap().attr("test"), Some("keep"));
    assert_eq!(
        group
            .child("extLst")
            .unwrap()
            .elements()
            .next()
            .unwrap()
            .attr("uri"),
        Some("urn:wxele:pie-test")
    );
    let before = std::fs::read(&path).unwrap();
    sheet_mut(&mut doc).charts[0].pie.hole_size = 95;
    assert!(formats::save(&mut doc, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn pie_printing_uses_vector_pdf_paths() {
    let doc = book("ドーナツ", &[1., 2., 3.]);
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(
        pages
            .iter()
            .any(|p| p.draws.iter().any(|d| matches!(d, Draw::Path { .. })))
    );
    let path = temp("vector.pdf");
    assert_eq!(pdf::export(&pages, &mut engine, &path).unwrap(), 0);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn hidden_doughnut_series_keeps_the_other_ring_in_its_original_slot() {
    let mut doc = book("ドーナツ", &[1., 3.]);
    let sheet = sheet_mut(&mut doc);
    sheet.ensure_cell(1, 3).input = "5".into();
    sheet.ensure_cell(2, 3).input = "7".into();
    let chart = &mut sheet.charts[0];
    chart.series_legend = false;
    chart.pie.series_color = Some([57, 104, 140, 255]);
    chart.pie.doughnut_rings.push(DoughnutRing {
        range: Some("A1:C2".into()),
        color: Some([99, 51, 153, 255]),
        ..Default::default()
    });
    doc.recalculate();
    let path = temp("hidden-doughnut-ring.xlsx");
    formats::save(&mut doc, &path).unwrap();
    let mut engine = TextEngine::default();
    let paths = |page: &layout::Page, color| {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Path {
                    commands,
                    fill: Some(fill),
                    ..
                } if *fill == color => Some(commands.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for base in [doc, formats::open(&path).unwrap()] {
        for (hidden, color, other) in [
            (2, [57, 104, 140, 255], [99, 51, 153, 255]),
            (3, [99, 51, 153, 255], [57, 104, 140, 255]),
        ] {
            let normal = surface(&base, &mut engine);
            let mut filtered = base.clone();
            sheet_mut(&mut filtered).hidden_columns.insert(hidden);
            let rendered = surface(&filtered, &mut engine);
            assert_eq!(paths(&rendered, other), paths(&normal, other));
            assert_eq!(paths(&rendered, other).len(), 2);
            assert!(paths(&rendered, color).is_empty());
            let printed = layout::pages(&filtered, &mut engine).unwrap();
            assert_eq!(paths(&printed[0], other).len(), 2);
        }
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn hidden_values_follow_plot_vis_only_without_renumbering_point_colors() {
    let mut doc = book("円", &[1., 1., 1.]);
    sheet_mut(&mut doc).hidden_rows.insert(1);
    let mut engine = TextEngine::default();
    let page = surface(&doc, &mut engine);
    let (w, _, rgba) = engine.raster(&page, 1.);
    let offset = (142 * w as usize + 190) * 4;
    assert_eq!(&rgba[offset..offset + 3], &CHART_COLORS[1]);
    sheet_mut(&mut doc).charts[0].pie.visible_only = false;
    let page = surface(&doc, &mut engine);
    let (_, _, rgba) = engine.raster(&page, 1.);
    assert_eq!(&rgba[offset..offset + 3], &CHART_COLORS[0]);
    let path = temp("hidden.xlsx");
    formats::save(&mut doc, &path).unwrap();
    assert!(
        !sheet(&formats::open(&path).unwrap()).charts[0]
            .pie
            .visible_only
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn editing_source_data_refreshes_local_chart_caches_and_preserves_cache_attributes() {
    let path = temp("caches.xlsx");
    let mut doc = book("円", &[1., 2., 3.]);
    sheet_mut(&mut doc).name = "O'Brien".into();
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    let part = sheet(&doc).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut xml = package.get(&part).unwrap();
    let series = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("pieChart")
        .unwrap()
        .child_mut("ser")
        .unwrap();
    let cache = series
        .child_mut("val")
        .unwrap()
        .child_mut("numRef")
        .unwrap()
        .child_mut("numCache")
        .unwrap();
    cache
        .elements_mut()
        .find(|e| e.local() == "pt")
        .unwrap()
        .set("test", "keep-point");
    package.put(&part, &xml);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    sheet_mut(&mut doc).cells.get_mut("A1").unwrap().input = "更新した項目".into();
    sheet_mut(&mut doc).cells.get_mut("B1").unwrap().input = "=4+5".into();
    formats::save(&mut doc, &path).unwrap();
    let xml = Package::read(&path).unwrap().get(&part).unwrap();
    let series = xml
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("pieChart")
        .unwrap()
        .child("ser")
        .unwrap();
    let point = series
        .child("val")
        .unwrap()
        .child("numRef")
        .unwrap()
        .child("numCache")
        .unwrap()
        .elements()
        .find(|e| e.local() == "pt")
        .unwrap();
    assert_eq!(point.attr("test"), Some("keep-point"));
    assert_eq!(point.child("v").unwrap().text(), "9");
    let point = series
        .child("cat")
        .unwrap()
        .child("strRef")
        .unwrap()
        .child("strCache")
        .unwrap()
        .elements()
        .find(|e| e.local() == "pt")
        .unwrap();
    assert_eq!(point.child("v").unwrap().text(), "更新した項目");
    std::fs::remove_file(path).unwrap();
}
