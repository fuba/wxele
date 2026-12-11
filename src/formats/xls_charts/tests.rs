use super::*;
use crate::formats::{self, legacy::record};
use std::io::{Read, Write};

#[test]
fn xls_patterned_chart_lines_round_trip_through_drawingml() {
    for (style, opacity) in [(6, "75000"), (7, "50000"), (8, "25000")] {
        let mut data = vec![20, 80, 140, 0];
        data.extend(words(&[style, 1, 0, 0]));
        let line = LineFormat::read(&data).unwrap().xml();
        let color = line.child("solidFill").unwrap().child("srgbClr").unwrap();
        assert_eq!(color.attr("val"), Some("14508C"));
        assert_eq!(color.child("alpha").unwrap().attr("val"), Some(opacity));
        let rebuilt = line_format_for_write(&line, false, None).unwrap();
        assert_eq!(rebuilt.style, style);
        assert_eq!(rebuilt.weight, 1);
        assert_eq!(rebuilt.color, [20, 80, 140]);
        let mut dashed = line;
        dashed.child_mut("prstDash").unwrap().set("val", "dash");
        assert!(line_format_for_write(&dashed, false, None).is_none());
    }
}

#[test]
fn xls_patterned_series_keep_opacity_in_pdf_after_format_conversion() {
    for (style, alpha) in [(6, 191), (7, 128), (8, 64)] {
        let source = chart_fixture(
            0x1018,
            true,
            false,
            0,
            None,
            Some(LineFormat {
                color: [255, 0, 0],
                style,
                weight: 1,
            }),
        );
        let modern = source.with_extension("xlsx");
        let restored = source.with_extension("restored.xls");
        let pdf_path = source.with_extension("pdf");
        let mut doc = formats::open(&source).unwrap();
        let mut engine = crate::layout::TextEngine::default();
        for path in [&source, &modern, &restored] {
            if path != &source {
                save_xls_with_comparison_details(&mut doc, path);
                doc = formats::open(path).unwrap();
            }
            let pages = crate::layout::print_pages_for(
                &doc,
                &mut engine,
                crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
            )
            .unwrap();
            assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
                matches!(draw, crate::layout::Draw::Path { stroke: Some(stroke), .. }
                    if stroke.color == [255, 0, 0, alpha] && stroke.dash.is_empty())
            }), "{path:?}: missing the patterned series stroke");

            assert_eq!(pages.len(), 1);
            crate::pdf::export(&pages, &mut engine, &pdf_path).unwrap();
            let bytes = std::fs::read(&pdf_path).unwrap();
            let pdf = String::from_utf8_lossy(&bytes);
            assert!(pdf.lines().any(|line| {
                line.trim().strip_prefix("/CA ")
                    .and_then(|value| value.parse::<f32>().ok())
                    .is_some_and(|value| (value - f32::from(alpha) / 255.).abs() < 0.00001)
            }), "{path:?}: missing the stroke opacity in the PDF");
            std::fs::remove_file(&pdf_path).unwrap();
        }
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        let chart = &mut sheets[1].charts[0];
        chart.series[0].color = [0, 0, 255, alpha];
        chart.edits.series.entry(0).or_default().color = true;
        formats::save(&mut doc, &restored).unwrap();
        let reopened = formats::open(&restored).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(sheets[1].charts[0].series[0].color, [0, 0, 255, alpha]);
        for path in [source, modern, restored] {
            std::fs::remove_file(path).unwrap();
        }
    }
}

fn save_xls_with_comparison_details(doc: &mut Document, path: &std::path::Path) {
    formats::save(doc, path).unwrap_or_else(|error| {
        use super::super::xlsx;
        let Some(source) = doc.package.as_deref() else {
            panic!("{error}");
        };
        let mut original = xlsx::read(source.clone()).unwrap();
        original.package = None;
        original.recalculate();
        let rebuilt = xlsx::rebuild_for_xls_comparison(&original, source).unwrap();
        if let Some(part) = xlsx::xls_conversion_difference(source, rebuilt.clone()) {
            panic!(
                "{error}\nSource {part}: {}\nRebuilt {part}: {}",
                String::from_utf8_lossy(source.parts.get(&part).map_or(&[], Vec::as_slice)),
                String::from_utf8_lossy(rebuilt.parts.get(&part).map_or(&[], Vec::as_slice)),
            );
        }
        panic!("{error}");
    });
}

#[test]
fn native_xls_cartesian_charts_keep_data_labels_in_print() {
    for (record_id, option, group_name, position, direction) in [
        (0x1017, 0, "barChart", "inBase", None),
        (0x1018, 0, "lineChart", "t", Some([0, -1])),
        (0x101b, 0, "scatterChart", "r", Some([1, 0])),
        (0x101b, 1, "bubbleChart", "l", Some([-1, 0])),
        (0x101a, 0, "areaChart", "bestFit", None),
        (0x103e, 1, "radarChart", "bestFit", None),
        (0x1040, 1, "radarChart", "bestFit", None),
    ] {
        let source = fixture(record_id, group_name == "barChart", false, option);
        let modern = source.with_extension("labels.xlsx");
        let output = source.with_extension("labels.xls");
        let mut doc = formats::open(&source).unwrap();
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        if group_name == "barChart" {
            sheets[0].ensure_cell(2, 2).style.number_format = "0.00\"箱\"".into();
        }
        let chart = &mut sheets[1].charts[0];
        let mut xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
        let group = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut(group_name)
            .unwrap();
        let mut labels = group.new_child("dLbls");
        if group_name == "barChart" {
            let mut point = group.new_child("dLbl");
            point.push(group.new_child("idx").with("val", "1"));
            point.push(
                group
                    .new_child("numFmt")
                    .with("formatCode", "General")
                    .with("sourceLinked", "1"),
            );
            labels.push(point);
            labels.push(
                group
                    .new_child("numFmt")
                    .with("formatCode", "0.0\"個\"")
                    .with("sourceLinked", "0"),
            );
        }
        append_pie_label_text_style(
            &mut labels,
            Some(&Style {
                color: [141, 39, 112],
                size: 10.,
                ..Default::default()
            }),
        );
        labels.push(group.new_child("dLblPos").with("val", position));
        if group_name == "barChart" {
            labels.push(group.new_child("showLegendKey").with("val", "1"));
        }
        labels.push(group.new_child("showVal").with("val", "1"));
        if matches!(group_name, "scatterChart" | "bubbleChart") {
            labels.push(group.new_child("showCatName").with("val", "1"));
        }
        if matches!(group_name, "areaChart" | "radarChart") {
            labels.push(group.new_child("showSerName").with("val", "1"));
        }
        if group_name == "bubbleChart" {
            labels.push(group.new_child("showBubbleSize").with("val", "1"));
        }
        let index = group
            .children
            .iter()
            .rposition(|node| matches!(node, Node::Element(element) if element.local() == "ser"))
            .unwrap();
        group.children.insert(index + 1, Node::Element(labels));
        chart.source_xml = Some(xml.bytes().into());
        formats::save(&mut doc, &modern).unwrap();
        let mut doc = formats::open(&modern).unwrap();
        save_xls_with_comparison_details(&mut doc, &output);
        let reopened = formats::open(&output).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        let label = &sheets[1].charts[0].series[0]
            .data_labels
            .as_ref()
            .unwrap()
            .default;
        assert!(label.value);
        assert_eq!(label.legend_key, group_name == "barChart");
        assert_eq!(label.bar_inside_base, group_name == "barChart");
        assert_eq!(label.line_position, direction);
        assert_eq!(
            label.category,
            matches!(group_name, "scatterChart" | "bubbleChart")
        );
        assert_eq!(label.bubble_size, group_name == "bubbleChart");
        assert_eq!(
            label.series_name,
            matches!(group_name, "areaChart" | "radarChart")
        );
        let pages = crate::layout::pages_for(
            &reopened,
            &mut crate::layout::TextEngine::default(),
            crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
        )
        .unwrap();
        let printed: String = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                crate::layout::Draw::Glyph(glyph) if glyph.color == [141, 39, 112] => {
                    Some(glyph.unicode.as_str())
                }
                _ => None,
            })
            .collect();
        assert!(
            printed.contains("10") && printed.contains("20"),
            "{group_name}: {printed}"
        );
        if group_name == "barChart" {
            assert_eq!(label.number_format.as_deref(), Some("0.0\"個\""));
            assert!(!label.number_format_source_linked);
            assert!(
                printed.contains("10.0個") && printed.contains("20.00箱"),
                "{printed}"
            );
            assert!(!sheets[1].charts[0].series_legend);
            assert!(pages[0].draws.iter().any(|draw| {
                let crate::layout::Draw::Path {
                    commands,
                    fill: Some(_),
                    ..
                } = draw
                else {
                    return false;
                };
                matches!(commands.as_slice(),
                    [PathCommand::Move([left, top]), PathCommand::Line([right, _]),
                     PathCommand::Line([_, bottom]), PathCommand::Line(_), PathCommand::Close]
                    if (right - left - 6.5).abs() < 0.05 && (bottom - top - 6.5).abs() < 0.05)
            }));
        }
        if group_name == "bubbleChart" {
            assert!(
                printed.contains("30") && printed.contains("60"),
                "{printed}"
            );
        }
        for path in [source, modern, output] {
            std::fs::remove_file(path).unwrap();
        }
    }
}

#[test]
fn native_xls_keeps_pie_category_and_percentage_labels_in_print() {
    let source = fixture(0x1019, false, false, 0);
    let output = source.with_extension("labels.xls");
    let modern = output.with_extension("xlsx");
    let mut doc = formats::open(&source).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    let mut xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
    let pie = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("pieChart")
        .unwrap();
    let mut labels = pie.new_child("dLbls");
    let mut point = pie.new_child("dLbl");
    point.push(pie.new_child("idx").with("val", "0"));
    let point_style = Style {
        font: "Noto Sans".into(),
        color: [120, 18, 92],
        size: 13.25,
        bold: true,
        ..Default::default()
    };
    let series_style = Style {
        font: "Carlito".into(),
        color: [18, 90, 120],
        size: 10.5,
        italic: true,
        ..Default::default()
    };
    append_pie_label_text_style(&mut point, Some(&point_style));
    point.push(pie.new_child("dLblPos").with("val", "ctr"));
    point.push(pie.new_child("showVal").with("val", "1"));
    point.push(pie.new_child("showPercent").with("val", "0"));
    point.push(pie.value_child("separator", "\n｜"));
    labels.push(point);
    PieLabelFrame {
        fill: Some([248, 228, 194]),
        line: Some(AxisLine::Custom(LineFormat {
            color: [72, 86, 124],
            style: 0,
            weight: 1,
        })),
    }
    .append_xml(&mut labels);
    append_pie_label_text_style(&mut labels, Some(&series_style));
    labels.push(pie.new_child("dLblPos").with("val", "outEnd"));
    for name in ["showCatName", "showPercent"] {
        labels.push(labels.new_child(name).with("val", "1"));
    }
    labels.push(pie.value_child("separator", " ・ "));
    labels.push(pie.new_child("showLeaderLines").with("val", "1"));
    let mut leaders = pie.new_child("leaderLines");
    let paint = AxisLine::Custom(LineFormat {
        color: [179, 75, 39],
        style: 1,
        weight: 1,
    })
    .properties(&leaders)
    .unwrap();
    leaders.push(paint);
    labels.push(leaders);
    let index = pie
        .children
        .iter()
        .position(
            |node| matches!(node, Node::Element(element) if element.local() == "firstSliceAng"),
        )
        .unwrap();
    pie.children.insert(index, Node::Element(labels));
    chart.source_xml = Some(xml.bytes().into());
    doc.recalculate();
    formats::save(&mut doc, &modern).unwrap();
    let mut doc = formats::open(&modern).unwrap();
    save_xls_with_comparison_details(&mut doc, &output);
    let reopened = formats::open(&output).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    let chart = &sheets[1].charts[0];
    assert!(chart.pie.labels.default.category && chart.pie.labels.default.percent);
    let first = &chart.pie.labels.points[&0];
    assert!(first.category && first.value && !first.percent);
    let actual = first.text_style.as_ref().unwrap();
    assert_eq!(
        (
            actual.font.as_str(),
            actual.color,
            actual.size_hundredths,
            actual.bold
        ),
        ("Noto Sans", [120, 18, 92], 1325, true)
    );
    let actual = chart.pie.labels.default.text_style.as_ref().unwrap();
    assert_eq!(
        (
            actual.font.as_str(),
            actual.color,
            actual.size_hundredths,
            actual.italic
        ),
        ("Carlito", [18, 90, 120], 1050, true)
    );
    assert_eq!(first.position, PieLabelPosition::Center);
    assert_eq!(first.separator.as_deref(), Some("\n｜"));
    assert_eq!(chart.pie.labels.default.separator.as_deref(), Some(" ・ "));
    assert_eq!(chart.pie.labels.default.position, PieLabelPosition::Outside);
    assert!(chart.pie.labels.default.leader_lines);
    assert_eq!(chart.pie.labels.default.fill, Some([248, 228, 194, 255]));
    assert_eq!(
        chart.pie.labels.default.outline.as_ref().unwrap().color,
        Some([72, 86, 124, 255])
    );
    assert_eq!(
        chart.pie.labels.leader_style.color,
        Some([179, 75, 39, 255])
    );
    assert!(!chart.pie.labels.points.contains_key(&1));
    let pages = crate::layout::pages_for(
        &reopened,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
    )
    .unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, crate::layout::Draw::Glyph(glyph) if glyph.unicode.contains('%') && glyph.color == [18, 90, 120]
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, crate::layout::Draw::Path { stroke: Some(stroke), .. }
            if stroke.color == [179, 75, 39, 255] && !stroke.dash.is_empty()
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, crate::layout::Draw::Path { fill: Some([248, 228, 194, 255]), stroke: Some(stroke), .. }
            if stroke.color == [72, 86, 124, 255]
    )));
    let hidden = source.with_extension("hidden.xls");
    let mut reopened = reopened;
    let Content::Sheets(sheets) = &mut reopened.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    super::super::charts::edit_pie_label_visibility(chart, 0, 1, true, Some(2)).unwrap();
    super::super::charts::edit_pie_custom_label(chart, 0, 0, Some("特記🦀\n日本語"), None, Some(2))
        .unwrap();
    save_xls_with_comparison_details(&mut reopened, &hidden);
    let reopened = formats::open(&hidden).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    let chart = &sheets[1].charts[0];
    assert!(!chart.pie.labels.points[&0].hidden);
    assert_eq!(
        chart.pie.labels.points[&0].custom_text.as_deref(),
        Some("特記🦀\n日本語")
    );
    assert!(chart.pie.labels.points[&1].hidden);
    assert!(chart.pie.labels.points[&1].percent);
    let pages = crate::layout::pages_for(
        &reopened,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
    )
    .unwrap();
    assert!(!pages[0].draws.iter().any(|draw| matches!(
        draw, crate::layout::Draw::Glyph(glyph) if glyph.unicode.contains('%')
    )));
    let printed: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(printed.contains("特記"), "{printed}");
    let linked = source.with_extension("linked.xls");
    let mut reopened = reopened;
    let Content::Sheets(sheets) = &mut reopened.content else {
        panic!()
    };
    sheets[0]
        .ensure_cell(1, 4)
        .set_user_input("最初の文言".into());
    let reference = format!("'{}'!$D$1", sheets[0].name);
    super::super::charts::edit_pie_custom_label(
        &mut sheets[1].charts[0],
        0,
        0,
        None,
        Some(reference),
        Some(2),
    )
    .unwrap();
    reopened.recalculate();
    let manual = [
        Some(ChartTitleCoordinate {
            edge: true,
            millionths: 227_125,
        }),
        Some(ChartTitleCoordinate {
            edge: true,
            millionths: 296_875,
        }),
    ];
    let Content::Sheets(sheets) = &mut reopened.content else {
        panic!()
    };
    super::super::charts::edit_pie_label_position(&mut sheets[1].charts[0], 0, 0, manual, Some(2))
        .unwrap();
    let print_position = |doc: &Document| {
        let pages = crate::layout::pages_for(
            doc,
            &mut crate::layout::TextEngine::default(),
            crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
        )
        .unwrap();
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                crate::layout::Draw::Glyph(glyph) if glyph.unicode == "最" => {
                    Some([glyph.x, glyph.y])
                }
                _ => None,
            })
            .unwrap()
    };
    let before = print_position(&reopened);
    save_xls_with_comparison_details(&mut reopened, &linked);
    let archived = formats::open(&linked).unwrap();
    let after = print_position(&archived);
    assert!(
        (before[0] - after[0]).abs() < 0.1 && (before[1] - after[1]).abs() < 0.1,
        "before: {before:?}, after: {after:?}"
    );
    let mut reopened = formats::open(&linked).unwrap();
    let Content::Sheets(sheets) = &mut reopened.content else {
        panic!()
    };
    let label = &sheets[1].charts[0].pie.labels.points[&0];
    assert_eq!(label.manual_position, manual);
    assert_eq!(
        super::super::charts::qualified_chart_area(label.custom_text_reference.as_deref().unwrap()),
        Some((sheets[0].name.clone(), (1, 4, 1, 4)))
    );
    sheets[0]
        .ensure_cell(1, 4)
        .set_user_input("更新後の文言".into());
    reopened.recalculate();
    let pages = crate::layout::pages_for(
        &reopened,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
    )
    .unwrap();
    let printed: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(printed.contains("更新後"), "{printed}");
    for path in [source, modern, output, hidden, linked] {
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn native_xls_roundtrips_chart_axis_and_legend_text_styles() {
    let source = fixture(0x1017, true, false, 0);
    let output = source.with_extension("axis-labels.xls");
    let mut doc = formats::open(&source).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    let mut xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
    let plot = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    let styles = [
        Style {
            font: "游明朝".into(),
            size: 14.5,
            bold: true,
            color: [150, 35, 50],
            ..Default::default()
        },
        Style {
            font: "Carlito".into(),
            size: 11.25,
            italic: true,
            color: [25, 70, 160],
            ..Default::default()
        },
    ];
    for ((name, style), degrees) in ["catAx", "valAx"].into_iter().zip(&styles).zip([-45, 30]) {
        let axis = plot.child_mut(name).unwrap();
        let mut properties = axis.new_child("txPr");
        super::super::charts::write_chart_text_properties(
            &mut properties,
            style,
            LegendTextEdits::all(),
        );
        super::super::charts::write_axis_label_rotation(&mut properties, degrees * 60_000);
        let index = axis
            .children
            .iter()
            .position(|node| matches!(node, Node::Element(element) if element.local() == "crossAx"))
            .unwrap();
        axis.children.insert(index, Node::Element(properties));
    }
    let body = xml.child_mut("chart").unwrap();
    let mut legend = body.new_child("legend");
    legend.push(legend.new_child("legendPos").with("val", "r"));
    let index = body
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(element) if element.local() == "plotVisOnly"))
        .unwrap();
    body.children.insert(index, Node::Element(legend));
    chart.series_legend = true;
    chart.source_xml = Some(xml.bytes().into());
    let modern = output.with_extension("xlsx");
    doc.recalculate();
    formats::save(&mut doc, &modern).unwrap();
    let mut doc = formats::open(&modern).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    chart.axis_display.label_rotation = 35 * 60_000;
    chart.edits.axis_label_rotation[1] = true;
    let category = chart.category_labels.label_style.as_mut().unwrap();
    category.size_hundredths = 1575;
    chart.edits.axis_label_size[0] = true;
    let value = chart.axis_display.label_style.as_mut().unwrap();
    assert!(value.east_asian_font.is_none());
    value.font = "Noto Sans".into();
    value.size_hundredths = 1275;
    value.color = [30, 125, 90];
    value.bold = true;
    value.italic = false;
    chart.edits.axis_label_text[1] = LegendTextEdits::all();
    let mut styles = styles;
    styles[0].size = 15.75;
    styles[1] = value.style();
    chart.legend_text = Some(Style {
        font: "Noto Sans".into(),
        size: 13.5,
        bold: true,
        italic: true,
        color: [110, 35, 180],
        ..Default::default()
    });
    chart.edits.legend_text = LegendTextEdits::all();
    save_xls_with_comparison_details(&mut doc, &output);
    let reopened = formats::open(&output).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    let chart = &sheets[1].charts[0];
    for (actual, expected) in [
        chart.category_labels.label_style.as_ref().unwrap(),
        chart.axis_display.label_style.as_ref().unwrap(),
    ]
    .into_iter()
    .zip(styles)
    {
        assert_eq!(actual.font, expected.font);
        assert_eq!(actual.size_hundredths, (expected.size * 100.) as u32);
        assert_eq!(actual.color, expected.color);
        assert_eq!(actual.bold, expected.bold);
        assert_eq!(actual.italic, expected.italic);
    }
    assert_eq!(chart.category_labels.label_rotation, -45 * 60_000);
    assert_eq!(chart.axis_display.label_rotation, 35 * 60_000);
    let legend = chart.legend_text.as_ref().unwrap();
    assert_eq!(
        (legend.font.as_str(), legend.size, legend.color),
        ("Noto Sans", 13.5, [110, 35, 180])
    );
    assert!(legend.bold && legend.italic);
    let pages = crate::layout::pages_for(
        &reopened,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
    )
    .unwrap();
    for (color, degrees) in [([150, 35, 50], -45.), ([30, 125, 90], 35.)] {
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw, crate::layout::Draw::Glyph(glyph) if glyph.color == color && glyph.rotation == degrees
        )));
    }
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, crate::layout::Draw::Glyph(glyph) if glyph.color == [110, 35, 180]
    )));
    std::fs::remove_file(modern).unwrap();
    std::fs::remove_file(source).unwrap();
    std::fs::remove_file(output).unwrap();
}

#[test]
fn xls_saves_charts_with_implicit_right_legend_and_schema_booleans() {
    let source = fixture(0x1017, true, false, 0);
    for (position, overlay, varying_colors, expected_colors) in [
        (None, "false", Some("true"), true),
        (Some(None), "0", None, true),
        (Some(Some("r")), " false ", Some("false"), false),
    ] {
        let mut doc = formats::open(&source).unwrap();
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].ensure_cell(1, 1).set_user_input("東京😀".into());
        sheets[0].ensure_cell(2, 1).set_user_input("大阪".into());
        let chart = &mut sheets[1].charts[0];
        chart.series_legend = true;
        chart.legend_position = LegendPosition::Right;
        chart.bar_vary_colors = expected_colors;
        chart.axes.category_reversed = true;
        chart.category_labels.title = "対象月".into();
        chart.axis_display.title = "売上高".into();
        let mut xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
        let body = xml.child_mut("chart").unwrap();
        let plot = body.child_mut("plotArea").unwrap();
        plot.child_mut("catAx")
            .unwrap()
            .child_mut("scaling")
            .unwrap()
            .child_mut("orientation")
            .unwrap()
            .set("val", "maxMin");
        for (axis, name) in [("catAx", "対象月"), ("valAx", "売上高")] {
            let axis = plot.child_mut(axis).unwrap();
            let mut title = literal_chart_title(name).unwrap();
            title.push(title.new_child("overlay").with("val", overlay));
            let index = axis
                .children
                .iter()
                .position(
                    |node| matches!(node, Node::Element(element) if element.local() == "crossAx"),
                )
                .unwrap();
            axis.children.insert(index, Node::Element(title));
        }
        let bar = plot.child_mut("barChart").unwrap();
        bar.remove_ns("varyColors", C);
        let mut vary = bar.new_child("varyColors");
        if let Some(value) = varying_colors {
            vary.set("val", value);
        }
        bar.children.insert(2, Node::Element(vary));
        body.remove_ns("legend", C);
        let mut legend = body.new_child("legend");
        if let Some(position) = position {
            let mut node = legend.new_child("legendPos");
            if let Some(value) = position {
                node.set("val", value);
            }
            legend.push(node);
        }
        legend.push(legend.new_child("overlay").with("val", overlay));
        let index = body
            .children
            .iter()
            .position(
                |node| matches!(node, Node::Element(element) if element.local() == "plotVisOnly"),
            )
            .unwrap_or(body.children.len());
        body.children.insert(index, Node::Element(legend));
        chart.source_xml = Some(xml.bytes().into());
        doc.recalculate();
        let output =
            source.with_file_name(format!("wxele-xls-legend-default-{}.xls", new_chart_id()));
        let modern = output.with_extension("xlsx");
        formats::save(&mut doc, &modern).unwrap();
        let mut doc = formats::open(&modern).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        let xml =
            super::super::xml::parse(sheets[1].charts[0].source_xml.as_ref().unwrap()).unwrap();
        let body = xml.child("chart").unwrap();
        let bar = body.child("plotArea").unwrap().child("barChart").unwrap();
        assert_eq!(bar.child("varyColors").unwrap().attr("val"), varying_colors);
        let legend = body.child("legend").unwrap();
        assert_eq!(
            legend.child("legendPos").map(|node| node.attr("val")),
            position
        );
        assert_eq!(legend.child("overlay").unwrap().attr("val"), Some(overlay));
        formats::save(&mut doc, &output).unwrap();
        let reopened = formats::open(&output).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        let chart = &sheets[1].charts[0];
        assert!(chart.series_legend && !chart.legend_overlay);
        assert_eq!(chart.legend_position, LegendPosition::Right);
        assert_eq!(chart.bar_vary_colors, expected_colors);
        assert!(chart.axes.category_reversed);
        assert_eq!(chart.category_labels.title, "対象月");
        assert_eq!(chart.axis_display.title, "売上高");
        assert!(!chart.category_labels.title_overlay && !chart.axis_display.title_overlay);
        let scope = crate::layout::PrintScope::Chart { sheet: 1, chart: 0 };
        for workbook in [&doc, &reopened] {
            let pages = crate::layout::print_pages_for(
                workbook,
                &mut crate::layout::TextEngine::default(),
                scope,
            )
            .unwrap();
            assert_eq!(pages.len(), 1);
            let glyph_x = |character| {
                pages[0].draws.iter().find_map(|draw| match draw {
                    crate::layout::Draw::Glyph(glyph) if glyph.unicode == character => {
                        Some(glyph.x)
                    }
                    _ => None,
                })
            };
            assert!(glyph_x("阪").is_some(), "missing printed category");
            let osaka = pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    crate::layout::Draw::Glyph(glyph) if glyph.unicode == "阪" => Some(glyph),
                    _ => None,
                })
                .unwrap();
            assert!(
                pages[0].draws.iter().any(|draw| matches!(draw,
                    crate::layout::Draw::Glyph(glyph) if glyph.unicode == "京"
                        && (glyph.y - osaka.y).abs() < 0.1 && glyph.x > osaka.x
                )),
                "printed categories must run from Osaka to Tokyo"
            );
            assert!(
                glyph_x("月").is_some(),
                "missing printed category axis title"
            );
            assert!(glyph_x("高").is_some(), "missing printed value axis title");
            assert!(
                glyph_x("V").unwrap() > glyph_x("阪").unwrap(),
                "printed legend must be right of the category labels"
            );
        }
        std::fs::remove_file(output).unwrap();
        std::fs::remove_file(modern).unwrap();
    }
    std::fs::remove_file(source).unwrap();
}

#[test]
fn xls_preserves_category_label_and_tick_intervals() {
    let path = fixture(0x1017, true, false, 0);
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    chart.title = "月別売上".into();
    chart.edits.title = true;
    chart.category_labels.interval = std::num::NonZeroU32::new(2);
    chart.category_labels.tick_interval = std::num::NonZeroU32::new(31_999);
    chart.category_labels.label_rotation = STACKED_AXIS_LABEL_ROTATION;
    chart.edits.axis_label_rotation[0] = true;
    chart.category_labels.position = AxisLabelPosition::High;
    chart.category_labels.major_tick = Some(AxisTickMark::Cross);
    chart.category_labels.minor_tick = Some(AxisTickMark::Inside);
    chart.category_labels.ticks_between = Some(true);
    chart.category_labels.value_axis_crossing = Some("2".into());
    chart.edits.value_axis_crossing = true;
    chart.category_labels.gridlines[0] = true;
    chart.category_labels.gridline_styles[0] = Some(ChartGridline {
        color: Some([16, 64, 128, 255]),
        outline: ChartMarkerOutline {
            width_emu: Some(19050),
            ..Default::default()
        },
    });
    chart.edits.category_labels = true;
    chart.axis_display.position = AxisLabelPosition::Low;
    chart.axis_display.tick_marks = [Some(AxisTickMark::Outside), Some(AxisTickMark::Cross)];
    chart.axis_display.minor_unit = Some("2.5".into());
    chart.axis_display.minor_gridlines = true;
    chart.edits.axis_display = true;
    let axis_line = ChartGridline {
        color: Some([200, 50, 25, 255]),
        outline: ChartMarkerOutline {
            width_emu: Some(28575),
            preset_dash: Some("dash".into()),
            ..Default::default()
        },
    };
    chart.axis_display.axis_line = Some(axis_line.clone());
    chart.edits.scatter_y_line = [true; 3];
    formats::save(&mut doc, &path).unwrap();

    let mut reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut reopened.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    assert_eq!(chart.category_labels.interval.unwrap().get(), 2);
    assert_eq!(chart.category_labels.tick_interval.unwrap().get(), 31_999);
    assert_eq!(chart.category_labels.label_rotation, STACKED_AXIS_LABEL_ROTATION);
    assert_eq!(chart.category_labels.position, AxisLabelPosition::High);
    assert_eq!(chart.category_labels.major_tick, Some(AxisTickMark::Cross));
    assert_eq!(chart.category_labels.minor_tick, Some(AxisTickMark::Inside));
    assert_eq!(chart.category_labels.ticks_between, Some(true));
    assert_eq!(
        chart.category_labels.value_axis_crossing.as_deref(),
        Some("2")
    );
    assert_eq!(chart.category_labels.gridlines, [true, false]);
    let gridline = chart.category_labels.gridline_styles[0].as_ref().unwrap();
    assert_eq!(gridline.color, Some([16, 64, 128, 255]));
    assert_eq!(gridline.outline.width_emu, Some(19050));
    assert!(!chart.axis_display.gridlines);
    assert!(chart.axis_display.minor_gridlines);
    assert_eq!(chart.axis_display.axis_line.as_ref(), Some(&axis_line));
    assert_eq!(chart.axis_display.position, AxisLabelPosition::Low);
    assert_eq!(chart.axis_display.minor_unit.as_deref(), Some("2.5"));
    assert_eq!(
        chart.axis_display.tick_marks,
        [Some(AxisTickMark::Outside), Some(AxisTickMark::Cross)]
    );
    let original = std::fs::read(&path).unwrap();
    chart.category_labels.tick_interval = std::num::NonZeroU32::new(32_000);
    chart.edits.category_labels = true;
    assert!(
        formats::save(&mut reopened, &path)
            .unwrap_err()
            .contains("31999")
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let Content::Sheets(sheets) = &mut reopened.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    chart.category_labels.tick_interval = std::num::NonZeroU32::new(3);
    chart.category_labels.visible = false;
    chart.category_labels.ticks_between = Some(false);
    chart.category_labels.value_axis_crossing = Some("max".into());
    chart.edits.value_axis_crossing = true;
    chart.axis_display.labels = false;
    chart.axis_display.minor_unit = None;
    chart.axis_display.minor_gridlines = false;
    chart.edits.axis_display = true;
    formats::save(&mut reopened, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    assert!(!sheets[1].charts[0].category_labels.visible);
    assert_eq!(
        sheets[1].charts[0]
            .category_labels
            .value_axis_crossing
            .as_deref(),
        Some("max")
    );
    assert_eq!(
        sheets[1].charts[0].category_labels.ticks_between,
        Some(false)
    );
    assert!(!sheets[1].charts[0].axis_display.labels);
    assert_eq!(sheets[1].charts[0].axis_display.minor_unit, None);
    assert!(!sheets[1].charts[0].axis_display.minor_gridlines);
    assert_eq!(
        sheets[1].charts[0].category_labels.major_tick,
        Some(AxisTickMark::Cross)
    );
    let pages = crate::layout::print_pages_for(
        &reopened,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
    )
    .unwrap();
    assert_eq!(pages.len(), 1);
    let draws = &pages[0].draws;
    assert!(draws.iter().any(|draw| matches!(draw,
        crate::layout::Draw::Glyph(glyph) if glyph.unicode == "月"
    )));
    assert!(!draws.iter().any(|draw| matches!(draw,
        crate::layout::Draw::Glyph(glyph)
            if matches!(glyph.unicode.as_str(), "京" | "阪" | "0" | "1" | "2")
    )));
    assert!(draws.iter().any(|draw| matches!(draw,
        crate::layout::Draw::Path { commands, stroke: Some(stroke), .. }
            if stroke.color == [200, 50, 25, 255] && !stroke.dash.is_empty()
                && matches!(commands.as_slice(), [PathCommand::Move([x1, y1]), PathCommand::Line([x2, y2])]
                    if (x1 - x2).abs() < 0.1 && (y1 - y2).abs() > 20.)
    )));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn xls_rejects_hidden_axis_without_overwriting_workbook() {
    let path = fixture(0x1017, true, false, 0);
    let mut doc = formats::open(&path).unwrap();
    let original = std::fs::read(&path).unwrap();
    for name in ["catAx", "valAx"] {
        for hidden in [" true ", "1"] {
            let mut edited = doc.clone();
            let Content::Sheets(sheets) = &mut edited.content else {
                panic!()
            };
            let chart = &mut sheets[1].charts[0];
            let mut xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
            let axis = xml
                .child_mut("chart")
                .unwrap()
                .child_mut("plotArea")
                .unwrap()
                .child_mut(name)
                .unwrap();
            axis.push(axis.new_child("delete").with("val", hidden));
            chart.source_xml = Some(xml.bytes().into());
            assert!(
                formats::save(&mut edited, &path)
                    .unwrap_err()
                    .contains("XLSX")
            );
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
    }
    formats::save(&mut doc, &path).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn xls_preserves_crossing_at_a_fixed_minimum() {
    let path = fixture(0x1017, true, false, 0);
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    chart.scale.minimum = Some(2.);
    chart.scale.maximum = Some(128.);
    chart.scale.log_base = Some(2.);
    chart.edits.scale = true;
    chart.category_crossing = ChartCrossing::Minimum;
    chart.edits.crossing = true;
    formats::save(&mut doc, &path).unwrap();

    let mut reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut reopened.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    assert_eq!(chart.scale.minimum, Some(2.));
    assert_eq!(chart.category_crossing, ChartCrossing::Value(2.));
    chart.scale.minimum = None;
    chart.edits.scale = true;
    chart.category_crossing = ChartCrossing::Minimum;
    chart.edits.crossing = true;
    let saved = std::fs::read(&path).unwrap();
    assert!(formats::save(&mut reopened, &path).unwrap_err().contains("自動の最小値"));
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn xls_preserves_standard_and_extended_logarithmic_scales() {
    let path = fixture(0x1017, true, false, 0);
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    chart.scale.log_base = Some(10.);
    chart.scale.minimum = Some(0.1);
    chart.scale.maximum = Some(1000.);
    chart.edits.scale = true;
    chart.category_crossing = ChartCrossing::Value(10.);
    chart.edits.crossing = true;
    formats::save(&mut doc, &path).unwrap();

    let mut reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut reopened.content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 2).set_user_input("2".into());
    sheets[0].ensure_cell(2, 2).set_user_input("8".into());
    let chart = &mut sheets[1].charts[0];
    assert_eq!(chart.scale.log_base, Some(10.));
    assert_eq!(chart.scale.minimum, Some(0.1));
    assert_eq!(chart.scale.maximum, Some(1000.));
    assert_eq!(chart.category_crossing, ChartCrossing::Value(10.));
    chart.scale.log_base = Some(2.);
    chart.scale.minimum = Some(1.1);
    chart.scale.maximum = Some(11.5);
    chart.edits.scale = true;
    chart.category_crossing = ChartCrossing::Maximum;
    chart.edits.crossing = true;
    formats::save(&mut reopened, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    let chart = &sheets[1].charts[0];
    assert_eq!(chart.scale.log_base, Some(2.));
    assert_eq!(chart.scale.minimum, Some(1.1));
    assert_eq!(chart.scale.maximum, Some(11.5));
    assert_eq!(chart.category_crossing, ChartCrossing::Maximum);
    let pages = crate::layout::print_pages_for(
        &reopened,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
    )
    .unwrap();
    assert_eq!(pages.len(), 1);
    let digit_positions = |digit| {
        pages[0].draws.iter().filter_map(move |draw| match draw {
            crate::layout::Draw::Glyph(glyph) if glyph.unicode == digit => Some([glyph.x, glyph.y]),
            _ => None,
        })
    };
    assert!(
        digit_positions("2").any(|[x2, y2]| digit_positions("4").any(|[x4, y4]| {
            digit_positions("8").any(|[x8, y8]| {
                (x2 - x4).abs() < 1.
                    && (x4 - x8).abs() < 1.
                    && y2 - y4 > 1.
                    && ((y2 - y4) - (y4 - y8)).abs() < 0.1
            })
        })),
        "printed labels 2, 4 and 8 should be equally spaced vertically: {:?}",
        ["2", "4", "8"].map(|digit| digit_positions(digit).collect::<Vec<_>>())
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn xls_roundtrip_keeps_signed_legend_offsets_and_anchor_modes() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("research/compatibility-fixtures/apache-poi/WithChart.xls");
    let mut document = formats::open(&source).unwrap();
    let Content::Sheets(sheets) = &mut document.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    let mut xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
    let legend = xml.child_mut("chart").unwrap().child_mut("legend").unwrap();
    legend.remove("layout");
    let mut layout = legend.new_child("layout");
    let mut manual = layout.new_child("manualLayout");
    for (name, value) in [
        ("x", "-0.08"),
        ("yMode", "edge"),
        ("y", "0.21"),
        ("wMode", "factor"),
        ("w", "0.24"),
    ] {
        manual.push(manual.new_child(name).with("val", value));
    }
    layout.push(manual);
    legend.push(layout);
    chart.source_xml = Some(xml.bytes().into());
    let expected = Some([
        Some((false, -0.08)),
        Some((true, 0.21)),
        Some((false, 0.24)),
        None,
    ]);
    assert_eq!(formats::legend_manual_layout(chart), expected);
    let output = std::env::temp_dir().join(format!("wxele-legend-offset-{}.xls", new_chart_id()));
    formats::save(&mut document, &output).unwrap();
    let mut reopened = formats::open(&output).unwrap();
    std::fs::remove_file(&output).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    assert_eq!(
        formats::legend_manual_layout(&sheets[1].charts[0]),
        expected
    );
    let xlsx = output.with_extension("xlsx");
    formats::save(&mut reopened, &xlsx).unwrap();
    let converted = formats::open(&xlsx).unwrap();
    std::fs::remove_file(&xlsx).unwrap();
    let Content::Sheets(sheets) = &converted.content else {
        panic!()
    };
    assert_eq!(
        formats::legend_manual_layout(&sheets[1].charts[0]),
        expected
    );
}

#[test]
fn external_chart_workbooks_reopen_after_native_xls_save() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("research/compatibility-fixtures/apache-poi");
    let chart_sources = |document: &Document| {
        let Content::Sheets(sheets) = &document.content else {
            panic!()
        };
        let mut sources = Vec::new();
        for sheet in sheets {
            for chart in &sheet.charts {
                let xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
                let mut formulas = Vec::new();
                xml.all("f", &mut formulas);
                let formulas = formulas
                    .iter()
                    .map(|node| super::super::charts::qualified_chart_area(&node.text()).unwrap())
                    .collect::<Vec<_>>();
                sources.push((
                    sheet.name.clone(),
                    chart.kind.clone(),
                    formulas,
                    chart.series_legend.then(|| chart.legend_side()),
                ));
            }
        }
        sources
    };
    for (name, embedded, standalone) in [
        ("SimpleChart", 1, 0),
        ("SimpleScatterChart", 1, 1),
        ("WithChart", 1, 0),
    ] {
        let source = directory.join(format!("{name}.xls"));
        let mut document = formats::open(&source).unwrap();
        let expected_sources = chart_sources(&document);
        let output = std::env::temp_dir().join(format!("wxele-{name}-{}.xls", new_chart_id()));
        formats::save(&mut document, &output).unwrap_or_else(|error| panic!("{name}: {error}"));
        let reopened = formats::open(&output).unwrap();
        assert_eq!(chart_sources(&reopened), expected_sources, "{name}");
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        let count = |chart_sheet| {
            sheets
                .iter()
                .filter(|sheet| sheet.chart_sheet_print.is_some() == chart_sheet)
                .map(|sheet| sheet.charts.len())
                .sum::<usize>()
        };
        assert_eq!(
            (count(false), count(true)),
            (embedded, standalone),
            "{name}: {:?}",
            reopened.warnings
        );
        assert!(
            !sheets.iter().any(|sheet| sheet.unsupported_xls_charts),
            "{name}: {:?}",
            reopened.warnings
        );
        if name == "WithChart" {
            use crate::layout::{Draw, PrintScope, TextEngine, pages_for};
            let mut engine = TextEngine::default();
            let pages = pages_for(
                &reopened,
                &mut engine,
                PrintScope::Chart { sheet: 1, chart: 0 },
            )
            .unwrap();
            let labels: String = pages[0]
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect();
            assert!(labels.contains("1st Column"), "{labels}");
            assert!(labels.contains("2nd Column"), "{labels}");
            let legend = super::super::legend_manual_layout(&sheets[1].charts[0]).unwrap();
            assert!(legend[2].is_some() && legend[3].is_some());
        }
        std::fs::remove_file(output).unwrap();
    }
}

#[test]
fn xls_chart_sheet_tab_and_print_geometry_survive_format_conversion() {
    use crate::layout::{Draw, PrintScope, TextEngine, pages_for};
    use crate::model::XlsChartPrintSize::{Actual, FillPage, Proportional};

    let source = fixture(0x1017, true, false, 0);
    let mut document = formats::open(&source).unwrap();
    let mut engine = TextEngine::default();
    let tab_color = Some([24, 105, 173]);
    for (mode, expected) in [
        (FillPage, [400., 400.]),
        (Proportional, [400., 200.]),
        (Actual, [200., 100.]),
    ] {
        let Content::Sheets(sheets) = &mut document.content else {
            panic!()
        };
        let sheet = &mut sheets[1];
        sheet.cells.clear();
        sheet.tab_color = tab_color;
        sheet.print.paper = "Letter".into();
        sheet.print.landscape = false;
        sheet.print.margins = Some(PageMargins {
            left: 106.,
            right: 106.,
            top: 196.,
            bottom: 196.,
            ..sheet.print.page_margins()
        });
        sheet.chart_sheet_print = Some(sheet.print.clone());
        sheet.xls_chart_print_size = mode;
        sheet.chart_print_centering = Some([true, false]);
        sheet.charts[0].anchor = Some(DrawingAnchor::Absolute {
            x: 0.,
            y: 0.,
            width: 200.,
            height: 100.,
        });
        let output =
            source.with_file_name(format!("wxele-chart-print-size-{}.xls", new_chart_id()));
        formats::save(&mut document, &output).unwrap();
        let mut reopened = formats::open(&output).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(sheets[1].xls_chart_print_size, mode);
        assert_eq!(sheets[1].tab_color, tab_color);
        assert!(matches!(
            sheets[1].charts[0].anchor,
            Some(DrawingAnchor::Absolute {
                width: 200.,
                height: 100.,
                ..
            })
        ));
        let mut check_dimensions = |document: &Document, expected: [f32; 2]| {
            let pages = pages_for(document, &mut engine, PrintScope::Sheet(1)).unwrap();
            assert_eq!(pages.len(), 1);
            let dimensions = pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Clip { x, y, w, h } => {
                        assert!((*x - (106. + (400. - *w) / 2.)).abs() < 0.01);
                        assert!((*y - 196.).abs() < 0.01);
                        Some([*w, *h])
                    }
                    _ => None,
                })
                .unwrap();
            for (actual, expected) in dimensions.into_iter().zip(expected) {
                assert!((actual - expected).abs() < 0.01, "{mode:?}: {dimensions:?}");
            }
        };
        check_dimensions(&reopened, expected);
        let converted = output.with_extension("xlsx");
        formats::save(&mut reopened, &converted).unwrap();
        let mut reopened = formats::open(&converted).unwrap();
        assert!(matches!(&reopened.content, Content::Sheets(sheets)
            if sheets[1].xls_chart_print_size == mode && sheets[1].tab_color == tab_color));
        check_dimensions(&reopened, expected);
        formats::save(&mut reopened, &converted).unwrap();
        check_dimensions(&formats::open(&converted).unwrap(), expected);
        for (changed_mode, dimensions) in [(Actual, [200., 100.]), (Proportional, [400., 200.])] {
            let Content::Sheets(sheets) = &mut reopened.content else {
                panic!()
            };
            sheets[1].xls_chart_print_size = changed_mode;
            formats::save(&mut reopened, &converted).unwrap();
            let file = formats::open(&converted).unwrap();
            assert!(matches!(&file.content, Content::Sheets(sheets)
                if sheets[1].xls_chart_print_size == changed_mode && sheets[1].tab_color == tab_color));
            check_dimensions(&file, dimensions);
        }
        formats::save(&mut reopened, &output).unwrap();
        let xls_again = formats::open(&output).unwrap();
        assert!(matches!(&xls_again.content, Content::Sheets(sheets)
            if sheets[1].xls_chart_print_size == Proportional && sheets[1].tab_color == tab_color));
        check_dimensions(&xls_again, [400., 200.]);
        std::fs::remove_file(converted).unwrap();
        std::fs::remove_file(output).unwrap();
    }
    std::fs::remove_file(source).unwrap();
}

#[test]
fn embedded_chart_print_feed_retains_independent_worksheet_inheritance() {
    let source = fixture(0x1017, true, false, 0);
    let mut doc = formats::open(&source).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[1].print.paper_source = Some(2);
    sheets[1].print.duplex = Some(PrintDuplex::LongEdge);
    let chart = &mut sheets[1].charts[0];
    let mut xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
    super::super::charts::ensure_chart_print_settings(&mut xml);
    super::super::charts::write_imported_chart_print_feed(
        &mut xml,
        &PrintSettings {
            paper_source: Some(4),
            ..PrintSettings::default()
        },
    );
    chart.source_xml = Some(std::sync::Arc::new(xml.bytes()));
    let xls = source.with_file_name(format!("wxele-chart-feed-{}.xls", new_chart_id()));
    let xlsx = xls.with_extension("xlsx");
    let mut inherited = doc.clone();
    let Content::Sheets(sheets) = &mut inherited.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    xml.remove_ns("printSettings", C);
    chart.source_xml = Some(std::sync::Arc::new(xml.bytes()));
    formats::save(&mut inherited, &xls).unwrap();
    let inherited = formats::open(&xls).unwrap();
    let Content::Sheets(sheets) = &inherited.content else {
        panic!()
    };
    let settings = formats::chart_print_settings(&sheets[1], &sheets[1].charts[0]).unwrap();
    assert_eq!(settings.feed_inheritance, [true, true]);
    assert_eq!(settings.print.paper_source, Some(2));
    assert_eq!(settings.print.duplex, Some(PrintDuplex::LongEdge));
    for path in [&xls, &xlsx, &xls] {
        formats::save(&mut doc, path).unwrap();
        doc = formats::open(path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        let sheet = &sheets[1];
        let settings = formats::chart_print_settings(sheet, &sheet.charts[0]).unwrap();
        assert_eq!(settings.feed_inheritance, [false, true]);
        assert_eq!(settings.print.paper_source, Some(4));
        assert_eq!(settings.print.duplex, Some(PrintDuplex::LongEdge));
    }
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let mut other = sheets[1].charts[0].clone();
    other.id = new_chart_id();
    other.source_part = None;
    other.z_order += 1;
    sheets[1].charts.push(other);
    let mut dedicated = formats::move_chart_to_sheet(&doc, 1, (0, false)).unwrap();
    formats::save(&mut dedicated, &xlsx).unwrap();
    let mut dedicated = formats::open(&xlsx).unwrap();
    save_xls_with_comparison_details(&mut dedicated, &xls);
    let reopened = formats::open(&xls).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    let print = &sheets
        .iter()
        .find(|sheet| sheet.chart_sheet_print.is_some())
        .unwrap()
        .print;
    assert_eq!(print.paper_source, Some(4));
    assert_eq!(print.duplex, Some(PrintDuplex::LongEdge));
    let index = sheets
        .iter()
        .position(|sheet| sheet.chart_sheet_print.is_some())
        .unwrap();
    let (mut returned, sheet, chart) =
        formats::move_chart_to_worksheet(&reopened, index, &sheets[1].name).unwrap();
    formats::save(&mut returned, &xlsx).unwrap();
    let mut returned = formats::open(&xlsx).unwrap();
    save_xls_with_comparison_details(&mut returned, &xls);
    let returned = formats::open(&xls).unwrap();
    let Content::Sheets(sheets) = &returned.content else {
        panic!()
    };
    assert_eq!(sheets[sheet].charts.len(), 2);
    let settings =
        formats::chart_print_settings(&sheets[sheet], &sheets[sheet].charts[chart]).unwrap();
    assert_eq!(settings.feed_inheritance, [false, false]);
    assert_eq!(settings.print.paper_source, Some(4));
    assert_eq!(settings.print.duplex, Some(PrintDuplex::LongEdge));
    for path in [source, xls, xlsx] {
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn embedded_chart_print_size_roundtrips_through_xls_and_xlsx() {
    use crate::layout::{Draw, PrintScope, TextEngine, pages_for};
    let source = fixture(0x1017, true, false, 0);
    let mut doc = formats::open(&source).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    let mut xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
    super::super::charts::ensure_chart_print_settings(&mut xml);
    let actual = [123.25, 67.5];
    super::super::xlsx::write_chart_actual_print_dimensions(
        &mut xml,
        C,
        XlsChartPrintSize::Actual,
        actual,
    );
    super::super::xlsx::write_chart_print_centering(&mut xml, C, Some([false, true]));
    chart.source_xml = Some(std::sync::Arc::new(xml.bytes()));
    let output = source.with_file_name(format!("wxele-embedded-print-{}.xls", new_chart_id()));
    let converted = output.with_extension("xlsx");
    let mut engine = TextEngine::default();
    let mut check_dimensions = |doc: &Document, scope| {
        let pages = pages_for(doc, &mut engine, scope).unwrap();
        assert!(
            pages[0]
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Clip { w, h, .. } if [*w, *h] == actual))
        );
    };
    for path in [&output, &converted] {
        formats::save(&mut doc, path).unwrap();
        doc = formats::open(path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        let sheet = &sheets[1];
        assert!(sheet.chart_sheet_print.is_none());
        let settings = formats::chart_print_settings(sheet, &sheet.charts[0]).unwrap();
        assert_eq!(settings.print_size, XlsChartPrintSize::Actual);
        assert_eq!(settings.actual_print_dimensions, Some(actual));
        assert_eq!(settings.centering, Some([false, true]));
        check_dimensions(&doc, PrintScope::Chart { sheet: 1, chart: 0 });
    }
    let dedicated = formats::move_chart_to_sheet(&doc, 1, (0, false)).unwrap();
    let Content::Sheets(sheets) = &dedicated.content else {
        panic!()
    };
    let index = sheets
        .iter()
        .position(|sheet| sheet.chart_sheet_print.is_some())
        .unwrap();
    let package = dedicated.package.as_ref().unwrap();
    let worksheet = package
        .get(sheets[1].source_part.as_deref().unwrap())
        .unwrap();
    assert!(worksheet.child_in_vocabulary("drawing").is_none());
    assert_eq!(
        sheets[index].xls_chart_print_size,
        XlsChartPrintSize::Actual
    );
    assert_eq!(sheets[index].chart_print_centering, Some([false, true]));
    check_dimensions(&dedicated, PrintScope::Sheet(index));
    let dedicated_xlsx =
        output.with_file_name(format!("wxele-moved-print-{}.xlsx", new_chart_id()));
    formats::save(&mut dedicated.clone(), &dedicated_xlsx).unwrap();
    check_dimensions(
        &formats::open(&dedicated_xlsx).unwrap(),
        PrintScope::Sheet(index),
    );
    let (returned, sheet, chart) =
        formats::move_chart_to_worksheet(&dedicated, index, &sheets[1].name).unwrap();
    check_dimensions(&returned, PrintScope::Chart { sheet, chart });
    let dedicated_xls = output.with_file_name(format!("wxele-moved-print-{}.xls", new_chart_id()));
    let mut dedicated = dedicated;
    for mode in [
        XlsChartPrintSize::FillPage,
        XlsChartPrintSize::Proportional,
        XlsChartPrintSize::Actual,
    ] {
        doc = formats::edit_chart_print_option(&doc, 1, (0, false), ChartPrintOption::Size(mode))
            .unwrap()
            .unwrap();
        formats::save(&mut doc, &output).unwrap();
        doc = formats::open(&output).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        let sheet = &sheets[1];
        let settings = formats::chart_print_settings(sheet, &sheet.charts[0]).unwrap();
        assert_eq!(settings.print_size, mode);
        assert_eq!(settings.actual_print_dimensions, Some(actual));
    }
    check_dimensions(&doc, PrintScope::Chart { sheet: 1, chart: 0 });
    formats::save(&mut dedicated, &dedicated_xls).unwrap();
    let direct = formats::open(&dedicated_xls).unwrap();
    check_dimensions(&direct, PrintScope::Sheet(index));
    let mut dedicated = formats::open(&dedicated_xlsx).unwrap();
    save_xls_with_comparison_details(&mut dedicated, &dedicated_xls);
    let reopened = formats::open(&dedicated_xls).unwrap();
    check_dimensions(&reopened, PrintScope::Sheet(index));
    for path in [source, output, converted, dedicated_xls, dedicated_xlsx] {
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn embedded_xls_chart_keeps_its_own_paper_and_orientation() {
    use crate::layout::{Draw, PrintScope, TextEngine, pages_for};
    let source = fixture(0x1017, true, false, 0);
    let mut doc = formats::open(&source).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[1].print.paper = "Letter".into();
    sheets[1].print.automatic_paper = false;
    sheets[1].print.header = "&Lシート見出し".into();
    sheets[1].print.footer = "&Rシート &P".into();
    let margins = PageMargins {
        left: 90.,
        right: 36.,
        top: 43.,
        bottom: 22.,
        header: 14.,
        footer: 16.,
    };
    for option in [
        ChartPrintOption::Paper("A4".into()),
        ChartPrintOption::Landscape(true),
        ChartPrintOption::Details {
            custom_paper: None,
            margins,
            dpi: [Some(300), Some(600)],
            copies: 2,
            first_page: Some(4),
        },
        ChartPrintOption::Size(XlsChartPrintSize::FillPage),
    ] {
        if let Some(updated) =
            formats::edit_chart_print_option(&doc, 1, (0, false), option).unwrap()
        {
            doc = updated;
        }
    }
    for (variant, header, footer) in [
        (
            ChartPrintHeaderVariant::Ordinary,
            "&Lグラフ用😀",
            "&Rグラフ &P/&N",
        ),
        (
            ChartPrintHeaderVariant::First,
            "&L先頭のグラフ",
            "&R先頭 &P",
        ),
        (ChartPrintHeaderVariant::Even, "&L偶数のグラフ", "&R偶数 &P"),
    ] {
        doc = formats::edit_chart_print_header(&doc, 1, (0, false), variant, header, footer)
            .unwrap()
            .unwrap();
    }
    let output = source.with_file_name(format!("wxele-chart-own-paper-{}.xls", new_chart_id()));
    let converted = output.with_extension("xlsx");
    for path in [&output, &converted] {
        if path == &output {
            save_xls_with_comparison_details(&mut doc, path);
        } else {
            formats::save(&mut doc, path).unwrap();
        }
        doc = formats::open(path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        let sheet = &sheets[1];
        assert_eq!(sheet.print.size(), (612., 792.));
        assert_eq!(sheet.print.header, "&Lシート見出し");
        assert_eq!(sheet.print.footer, "&Rシート &P");
        let settings = formats::chart_print_settings(sheet, &sheet.charts[0]).unwrap();
        assert_eq!(settings.print.paper, "A4");
        assert!(settings.print.landscape);
        assert_eq!(settings.print.page_margins(), margins);
        assert_eq!(settings.print.print_dpi, [Some(300), Some(600)]);
        assert_eq!(settings.print.copies, 2);
        assert_eq!(settings.print.first_page_number, Some(4));
        assert!(settings.own_header);
        assert_eq!(settings.print.header, "&Lグラフ用😀");
        assert_eq!(settings.print.footer, "&Rグラフ &P/&N");
        let variants = settings.print.header_footer_variants.as_ref().unwrap();
        assert!(variants.different_first && variants.different_odd_even);
        assert_eq!(variants.first_header, "&L先頭のグラフ");
        assert_eq!(variants.first_footer, "&R先頭 &P");
        assert_eq!(variants.even_header, "&L偶数のグラフ");
        assert_eq!(variants.even_footer, "&R偶数 &P");
        let pages = pages_for(
            &doc,
            &mut TextEngine::default(),
            PrintScope::Chart { sheet: 1, chart: 0 },
        )
        .unwrap();
        assert_eq!((pages[0].width, pages[0].height), settings.print.size());
        let [width, height] = [
            pages[0].width - margins.left - margins.right,
            pages[0].height - margins.top - margins.bottom,
        ];
        assert!(pages[0].draws.iter().any(
            |draw| matches!(draw, Draw::Clip { w, h, .. } if (*w-width).abs() < 0.01 && (*h-height).abs() < 0.01)
        ));
    }
    for path in [source, output, converted] {
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn embedded_xls_chart_header_picture_round_trips_and_prints() {
    use crate::layout::{Draw, PrintScope, TextEngine, pages_for};
    use image::ImageEncoder;

    let source = fixture(0x1017, true, false, 0);
    let doc = formats::open(&source).unwrap();
    let mut doc = formats::edit_chart_print_header(
        &doc,
        1,
        (0, false),
        ChartPrintHeaderVariant::Ordinary,
        "&C&G",
        "",
    )
    .unwrap()
    .unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&[12, 34, 56, 255], 1, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    sheets[1].header_images.insert(
        "CH".into(),
        HeaderImageEdit {
            data: png.clone().into(),
            width: 30.,
            height: 12.,
            rotation: 0.,
            crop: [0; 4],
            flip: [false; 2],
        },
    );
    super::super::xls_print::header_pictures::write::prepare(&mut doc).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[1].charts[0].xls_header_pictures = std::mem::take(&mut sheets[1].xls_header_pictures);
    let output = source.with_file_name(format!("wxele-chart-picture-{}.xls", new_chart_id()));
    let converted = output.with_extension("xlsx");
    let back = source.with_file_name(format!("wxele-chart-picture-back-{}.xls", new_chart_id()));
    for path in [&output, &converted, &back] {
        formats::save(&mut doc, path).unwrap();
        doc = formats::open(path).unwrap();
        let has_image = |scope| {
            pages_for(&doc, &mut TextEngine::default(), scope).unwrap()
                .iter().flat_map(|page| &page.draws)
                .any(|draw| matches!(draw, Draw::Image { w, h, .. } if (*w - 30.).abs() < 0.01 && (*h - 12.).abs() < 0.01))
        };
        assert!(has_image(PrintScope::Chart { sheet: 1, chart: 0 }));
        assert!(!has_image(PrintScope::Sheet(1)));
    }
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.footer = "&R&G".into();
    sheets[0].header_images.insert(
        "RF".into(),
        HeaderImageEdit {
            data: png.into(),
            width: 24.,
            height: 9.,
            rotation: 0.,
            crop: [0; 4],
            flip: [false; 2],
        },
    );
    let sheet_picture = sheets[0].header_images["RF"].clone();
    sheets[1].print.footer = "&R&G".into();
    sheets[1].header_images.insert("RF".into(), sheet_picture);
    formats::save(&mut doc, &back).unwrap();
    let before = formats::open(&back).unwrap();
    let mut edited =
        formats::edit_chart_print_option(&before, 1, (0, false), ChartPrintOption::Landscape(true))
            .unwrap()
            .unwrap();
    formats::save(&mut edited, &back).unwrap();
    let edited = formats::open(&back).unwrap();
    for (scope, width, height) in [
        (PrintScope::Sheet(0), 24., 9.),
        (PrintScope::Chart { sheet: 1, chart: 0 }, 30., 12.),
    ] {
        let pages = pages_for(&edited, &mut TextEngine::default(), scope).unwrap();
        assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
            matches!(draw, Draw::Image { w, h, .. } if (*w - width).abs() < 0.01 && (*h - height).abs() < 0.01)
        }));
    }
    let hidden = formats::edit_chart_print_header(
        &edited,
        1,
        (0, false),
        ChartPrintHeaderVariant::Ordinary,
        "",
        "",
    )
    .unwrap()
    .unwrap();
    let hidden_path =
        output.with_file_name(format!("wxele-chart-picture-hidden-{}.xls", new_chart_id()));
    formats::save(&mut hidden.clone(), &hidden_path).unwrap();
    let native_hidden = formats::open(&hidden_path).unwrap();
    let removed_path = output.with_file_name(format!(
        "wxele-chart-picture-removed-{}.xls",
        new_chart_id()
    ));
    for doc in [&hidden, &native_hidden] {
        let mut removed = formats::edit_chart_print_picture(
            doc,
            1,
            (0, false),
            (ChartPrintHeaderVariant::Ordinary, false, 1),
            None,
        )
        .unwrap()
        .expect("the image is removable even without its marker");
        formats::save(&mut removed, &removed_path).unwrap();
        let removed = formats::open(&removed_path).unwrap();
        let Content::Sheets(sheets) = &removed.content else {
            panic!()
        };
        assert!(sheets[1].charts[0].xls_header_pictures.is_empty());
        assert!(
            sheets
                .iter()
                .all(|sheet| !sheet.xls_header_pictures.is_empty())
        );
    }
    std::fs::remove_file(hidden_path).unwrap();
    std::fs::remove_file(removed_path).unwrap();

    let mut inherited = formats::edit_chart_print_option(
        &edited,
        1,
        (0, false),
        ChartPrintOption::InheritSheetHeader,
    )
    .unwrap()
    .unwrap();
    formats::save(&mut inherited, &back).unwrap();
    let Content::Sheets(sheets) = &inherited.content else {
        panic!()
    };
    assert!(sheets[1].charts[0].xls_header_pictures.is_empty());
    let reopened = formats::open(&back).unwrap();
    let pages = pages_for(
        &reopened,
        &mut TextEngine::default(),
        PrintScope::Chart { sheet: 1, chart: 0 },
    )
    .unwrap();
    assert!(!pages.iter().flat_map(|page| &page.draws).any(|draw| {
        matches!(draw, Draw::Image { w, h, .. } if (*w - 30.).abs() < 0.01 && (*h - 12.).abs() < 0.01)
    }));
    assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
        matches!(draw, Draw::Image { w, h, .. } if (*w - 24.).abs() < 0.01 && (*h - 9.).abs() < 0.01)
    }));
    let pages = pages_for(&reopened, &mut TextEngine::default(), PrintScope::Sheet(0)).unwrap();
    assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
        matches!(draw, Draw::Image { w, h, .. } if (*w - 24.).abs() < 0.01 && (*h - 9.).abs() < 0.01)
    }));
    for path in [source, output, converted, back] {
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn native_xls_chart_sheet_keeps_reference_and_print_settings() {
    let path = fixture(0x1017, true, false, 0);
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 4).input = "Original title".into();
    sheets[0].ensure_cell(2, 4).input = "対象月".into();
    let sheet = &mut sheets[1];
    sheet.charts[0].title_reference = Some("'入力'!$D$1".into());
    let title_position = [
        Some(ChartTitleCoordinate {
            edge: true,
            millionths: 125_001,
        }),
        Some(ChartTitleCoordinate {
            edge: false,
            millionths: -25_001,
        }),
    ];
    sheet.charts[0].title_position = title_position;
    let title_style = PieLabelTextStyle {
        text_language: None,
        east_asian_font: Some("游ゴシック".into()),
        font: "游ゴシック".into(),
        size_hundredths: 1700,
        bold: true,
        italic: true,
        color: [37, 92, 145],
    };
    sheet.charts[0].title_style = Some(title_style.clone());
    sheet.charts[0].edits.title_position = true;
    sheet.charts[0].category_labels.title = "対象月".into();
    sheet.charts[0].category_labels.title_reference = Some("'入力'!$D$2".into());
    sheet.charts[0].axis_display.title = "売上高".into();
    sheet.charts[0].axis_display.title_style = Some(title_style.clone());
    sheet.charts[0].edits.axis_titles = [true; 2];
    let category_position = [
        None,
        Some(ChartTitleCoordinate {
            edge: true,
            millionths: 800_000,
        }),
    ];
    let value_position = [
        Some(ChartTitleCoordinate {
            edge: false,
            millionths: 50_001,
        }),
        None,
    ];
    sheet.charts[0].category_labels.title_position = category_position;
    sheet.charts[0].axis_display.title_position = value_position;
    sheet.charts[0].edits.axis_title_positions = [true; 2];
    sheet.cells.clear();
    sheet.print.paper = "A4".into();
    sheet.print.landscape = true;
    sheet.print.header = "&Cグラフ".into();
    sheet.print.header_footer_variants = Some(HeaderFooterVariants {
        different_first: true,
        first_header: "&C先頭😀".into(),
        ..Default::default()
    });
    sheet.chart_sheet_print = Some(sheet.print.clone());
    doc.active_sheet_name = Some("グラフ".into());
    doc.recalculate();
    let output = path.with_file_name(format!("wxele-chart-sheet-{}.xls", new_chart_id()));
    formats::save(&mut doc, &output).unwrap();
    let mut reopened = formats::open(&output).unwrap();
    assert_eq!(reopened.active_sheet_name.as_deref(), Some("グラフ"));
    let Content::Sheets(sheets) = &mut reopened.content else {
        panic!()
    };
    assert_eq!(
        sheets[1].charts[0].title_reference.as_deref(),
        Some("'入力'!$D$1")
    );
    assert_eq!(sheets[1].charts[0].title_position, title_position);
    assert_eq!(sheets[1].charts[0].title_style.as_ref(), Some(&title_style));
    assert_eq!(sheets[1].charts[0].category_labels.title, "対象月");
    assert_eq!(
        sheets[1].charts[0]
            .category_labels
            .title_reference
            .as_deref(),
        Some("'入力'!$D$2")
    );
    assert_eq!(sheets[1].charts[0].axis_display.title, "売上高");
    assert_eq!(
        sheets[1].charts[0].category_labels.title_position,
        category_position
    );
    assert_eq!(
        sheets[1].charts[0].axis_display.title_position,
        value_position
    );
    assert_eq!(
        sheets[1].charts[0].axis_display.title_style.as_ref(),
        Some(&title_style)
    );
    sheets[0].ensure_cell(1, 4).input = "Updated title".into();
    sheets[0].ensure_cell(2, 4).input = "集計月".into();
    reopened.recalculate();
    let mut engine = crate::layout::TextEngine::default();
    let pages = crate::layout::pages_for(
        &reopened,
        &mut engine,
        crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
    )
    .unwrap();
    assert_eq!(pages.len(), 1);
    let page = &pages[0];
    let (width, height) = PrintSettings {
        paper: "A4".into(),
        landscape: true,
        ..Default::default()
    }
    .size();
    assert!((page.width - width).abs() < 0.1);
    assert!((page.height - height).abs() < 0.1);
    assert!(!page.draws.is_empty());
    let printed_text: String = page
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(printed_text.contains("Updated title"), "{printed_text}");
    assert!(!printed_text.contains("Original title"), "{printed_text}");
    assert!(printed_text.contains("集計月"), "{printed_text}");
    assert!(printed_text.contains("売上高"), "{printed_text}");
    let title_origin = |page: &crate::layout::Page| {
        page.draws
            .iter()
            .find_map(|draw| match draw {
                crate::layout::Draw::Glyph(glyph) if glyph.unicode == "U" => {
                    Some([glyph.x, glyph.y])
                }
                _ => None,
            })
            .unwrap()
    };
    let mut automatic = reopened.clone();
    let Content::Sheets(sheets) = &mut automatic.content else {
        unreachable!()
    };
    sheets[1].charts[0].title_position = [None; 2];
    let automatic_page = crate::layout::pages_for(
        &automatic,
        &mut engine,
        crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
    )
    .unwrap();
    assert!(title_origin(&pages[0])[0] > title_origin(&automatic_page[0])[0] + 1.);
    let xlsx = output.with_extension("xlsx");
    formats::save(&mut reopened.clone(), &xlsx).unwrap();
    let converted = formats::open(&xlsx).unwrap();
    let Content::Sheets(converted_sheets) = &converted.content else {
        unreachable!()
    };
    let converted_chart = &converted_sheets[1].charts[0];
    assert_eq!(converted_chart.title_position, title_position);
    assert_eq!(converted_chart.title_style.as_ref(), Some(&title_style));
    assert_eq!(converted_chart.category_labels.title, "集計月");
    assert_eq!(
        converted_chart.category_labels.title_reference.as_deref(),
        Some("'入力'!$D$2")
    );
    assert_eq!(converted_chart.axis_display.title, "売上高");
    assert_eq!(
        converted_chart.category_labels.title_position,
        category_position
    );
    assert_eq!(converted_chart.axis_display.title_position, value_position);
    assert_eq!(
        converted_chart.title_reference.as_deref(),
        Some("'入力'!$D$1")
    );
    let converted_pages = crate::layout::pages_for(
        &converted,
        &mut engine,
        crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
    )
    .unwrap();
    for (actual, original) in title_origin(&converted_pages[0])
        .into_iter()
        .zip(title_origin(&pages[0]))
    {
        assert!((actual - original).abs() < 0.1, "{actual} vs {original}");
    }
    let mut legacy = reopened.clone();
    let Content::Sheets(legacy_sheets) = &mut legacy.content else {
        unreachable!()
    };
    let legacy_chart = &mut legacy_sheets[1].charts[0];
    legacy_chart.category_labels.title_position = [None; 2];
    let mut source = super::super::xml::parse(legacy_chart.source_xml.as_ref().unwrap()).unwrap();
    let title = source
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("catAx")
        .unwrap()
        .child_mut("title")
        .unwrap();
    title.remove_ns("layout", C);
    legacy_chart.source_xml = Some(std::sync::Arc::new(source.bytes()));
    let category_x = |doc: &Document, engine: &mut crate::layout::TextEngine| {
        let pages = crate::layout::pages_for(
            doc,
            engine,
            crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
        )
        .unwrap();
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                crate::layout::Draw::Glyph(glyph) if glyph.unicode == "集" => Some(glyph.x),
                _ => None,
            })
            .unwrap()
    };
    let automatic_x = category_x(&legacy, &mut engine);
    let Content::Sheets(legacy_sheets) = &mut legacy.content else {
        unreachable!()
    };
    let title = source
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("catAx")
        .unwrap()
        .child_mut("title")
        .unwrap();
    append_axis_title_offset(title, [100, 0]);
    legacy_sheets[1].charts[0].source_xml = Some(std::sync::Arc::new(source.bytes()));
    let legacy_xls = output.with_file_name(format!("wxele-legacy-axis-{}.xls", new_chart_id()));
    formats::save(&mut legacy, &legacy_xls).unwrap();
    let mut legacy = formats::open(&legacy_xls).unwrap();
    let legacy_x = category_x(&legacy, &mut engine);
    assert!(legacy_x > automatic_x + 10.);
    formats::save(&mut legacy, &xlsx).unwrap();
    let mut legacy_xlsx = formats::open(&xlsx).unwrap();
    assert!((category_x(&legacy_xlsx, &mut engine) - legacy_x).abs() < 0.1);
    formats::save(&mut legacy_xlsx, &legacy_xls).unwrap();
    let roundtrip = formats::open(&legacy_xls).unwrap();
    assert!((category_x(&roundtrip, &mut engine) - legacy_x).abs() < 0.1);
    std::fs::remove_file(legacy_xls).unwrap();
    std::fs::remove_file(xlsx).unwrap();
    let Content::Sheets(sheets) = reopened.content else {
        panic!()
    };
    let sheet = &sheets[1];
    assert!(sheet.chart_sheet_print.is_some());
    assert!(sheet.cells.is_empty());
    assert_eq!(sheet.print.paper, "A4");
    assert!(sheet.print.landscape);
    assert_eq!(sheet.print.header, "&Cグラフ");
    assert_eq!(
        sheet
            .print
            .header_footer_variants
            .as_ref()
            .unwrap()
            .first_header,
        "&C先頭😀"
    );
    assert_eq!(sheet.charts.len(), 1, "{:?}", reopened.warnings);
    let xml = super::super::xml::parse(sheet.charts[0].source_xml.as_ref().unwrap()).unwrap();
    let series = xml
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("barChart")
        .unwrap()
        .child("ser")
        .unwrap();
    let values = series.child("val").unwrap().child("numRef").unwrap();
    assert_eq!(values.child("f").unwrap().text(), "'入力'!$B$1:$B$2");
    assert_eq!(
        values
            .child("numCache")
            .unwrap()
            .child("pt")
            .unwrap()
            .child("v")
            .unwrap()
            .text(),
        "10"
    );
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(output).unwrap();
}

#[test]
fn native_xls_save_reopens_chart_and_note_on_same_sheet() {
    let path = fixture(0x1017, true, false, 0);
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    let mut xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
    let body = xml.child_mut("chart").unwrap();
    let mut legend = body.new_child("legend");
    legend.push(legend.new_child("legendPos").with("val", "r"));
    let mut layout = legend.new_child("layout");
    let mut manual = layout.new_child("manualLayout");
    for (axis, mode, kind, value) in [
        ("x", "xMode", "edge", "0.1"),
        ("w", "wMode", "factor", "0.25"),
        ("h", "hMode", "factor", "0.2"),
    ] {
        manual.push(manual.new_child(mode).with("val", kind));
        manual.push(manual.new_child(axis).with("val", value));
    }
    layout.push(manual);
    legend.push(layout);
    body.push(legend);
    chart.scale.minimum = Some(5.);
    chart.scale.maximum = Some(50.);
    chart.major_unit = Some(5.);
    chart.axes.value_reversed = true;
    chart.edits.scale = true;
    chart.edits.major_unit = true;
    chart.edits.axes = true;
    chart.source_xml = Some(xml.bytes().into());
    chart.skip_print = true;
    chart.anchor = Some(DrawingAnchor::OneCell {
        from: AnchorPoint {
            row: 4,
            column: 2,
            x_offset: 4.,
            y_offset: 3.,
        },
        width: 312.,
        height: 180.,
    });
    let expected_bounds = chart.anchor.clone().unwrap().bounds(&sheets[1]).unwrap();
    sheets[1].legacy_notes.insert(
        "A1".into(),
        LegacyCellNote {
            alignment: Default::default(),
            author: "作者".into(),
            text: "注釈".into(),
            visible: false,
            anchor: None,
            runs: Vec::new(),
            appearance: Default::default(),
            skip_print: false,
        },
    );
    let output = path.with_file_name(format!("wxele-chart-saved-{}.xls", new_chart_id()));
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 2).input = "42".into();
    doc.recalculate();
    formats::save(&mut doc, &output).unwrap();
    let before = std::fs::read(&output).unwrap();
    let mut workbook = Vec::new();
    cfb::open(&output)
        .unwrap()
        .open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut workbook)
        .unwrap();
    let mut position = 0;
    loop {
        let (kind, data) = next(&workbook, &mut position).unwrap();
        if kind == 0x0809 && word(data, 2).unwrap() == 0x0020 {
            break;
        }
    }
    let records = chart_records(&workbook, &mut position).unwrap();
    let references = ChartReferences::read(&workbook).unwrap();
    let binary = BinaryChart::parse(
        &records,
        &references,
        "グラフ",
        &super::super::xls_fonts::Fonts::default(),
    )
    .unwrap();
    assert_eq!(
        binary.series[0].points[0].get(&0).map(String::as_str),
        Some("42")
    );
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    let mut xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
    let series = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("barChart")
        .unwrap()
        .child_mut("ser")
        .unwrap();
    series.push(series.new_child("trendline"));
    chart.source_xml = Some(xml.bytes().into());
    assert!(
        formats::save(&mut doc, &output)
            .unwrap_err()
            .contains("trendline")
    );
    assert_eq!(std::fs::read(&output).unwrap(), before);
    let reopened = formats::open(&output).unwrap();
    let Content::Sheets(sheets) = reopened.content else {
        panic!()
    };
    assert_eq!(sheets[1].legacy_notes["A1"].text, "注釈");
    assert_eq!(sheets[1].charts.len(), 1, "{:?}", reopened.warnings);
    let chart = &sheets[1].charts[0];
    assert!(chart.skip_print);
    assert_eq!(chart.title, "東京😀");
    assert_eq!(
        (chart.scale.minimum, chart.scale.maximum),
        (Some(5.), Some(50.))
    );
    assert_eq!(chart.major_unit, Some(5.));
    assert!(chart.axes.value_reversed);
    let actual_bounds = chart.anchor.as_ref().unwrap().bounds(&sheets[1]).unwrap();
    let [x, y, width, height] = formats::legend_manual_layout(chart).unwrap();
    assert_eq!([x, y], [Some((true, 0.1)), None]);
    let (false, width) = width.unwrap() else {
        panic!("expected a legend width factor")
    };
    let (false, height) = height.unwrap() else {
        panic!("expected a legend height factor")
    };
    assert!((width * actual_bounds[2] - 78.).abs() < 0.01);
    assert!((height * actual_bounds[3] - 36.).abs() < 0.01);
    for (expected, actual) in expected_bounds.into_iter().zip(actual_bounds) {
        assert!((expected - actual).abs() < 0.15, "{expected} != {actual}");
    }
    let xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
    assert_eq!(
        xml.child("chart")
            .unwrap()
            .child("legend")
            .unwrap()
            .child("legendPos")
            .unwrap()
            .attr("val"),
        Some("r")
    );
    let series = xml
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("barChart")
        .unwrap()
        .child("ser")
        .unwrap();
    let reference = series.child("val").unwrap().child("numRef").unwrap();
    assert_eq!(reference.child("f").unwrap().text(), "'入力'!$B$1:$B$2");
    assert_eq!(
        reference
            .child("numCache")
            .unwrap()
            .child("pt")
            .unwrap()
            .child("v")
            .unwrap()
            .text(),
        "42"
    );
    let mut edited = formats::open(&output).unwrap();
    let Content::Sheets(sheets) = &mut edited.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    chart.edits.legend_layout = Some([123_456, 632_123, 250_123, 200_123].map(Some));
    chart.anchor = None;
    chart.legend_fill = Some([17, 93, 141, 255]);
    chart.legend_line = Some(ChartGridline {
        color: Some([101, 42, 193, 255]),
        outline: ChartMarkerOutline {
            width_emu: Some(17780),
            preset_dash: Some("dot".into()),
            ..Default::default()
        },
    });
    chart.edits.legend_paint = [true; 3];
    chart.edits.legend_line_dash = true;
    formats::save(&mut edited, &output).unwrap();
    let Content::Sheets(sheets) = &edited.content else {
        panic!()
    };
    assert_eq!(
        sheets[1].charts[0].edits.legend_layout,
        Some([123_456, 632_123, 250_123, 200_123].map(Some))
    );
    assert_eq!(
        sheets[1].charts[0]
            .legend_line
            .as_ref()
            .unwrap()
            .outline
            .width_emu,
        Some(19050)
    );
    let mut edited = formats::open(&output).unwrap();
    let Content::Sheets(sheets) = &mut edited.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    assert_eq!(chart.legend_fill, Some([17, 93, 141, 255]));
    let line = chart.legend_line.as_ref().unwrap();
    assert_eq!(line.color, Some([101, 42, 193, 255]));
    assert_eq!(line.outline.width_emu, Some(19050));
    assert_eq!(line.outline.preset_dash.as_deref(), Some("dot"));
    let [x, y, width, height] = formats::legend_manual_layout(chart).unwrap();
    assert_eq!([x, y], [Some((true, 0.123456)), Some((true, 0.632123))]);
    assert_eq!(width, Some((false, 0.250123)));
    assert_eq!(height, Some((false, 0.200123)));
    chart.edits.legend_position = true;
    formats::save(&mut edited, &output).unwrap();
    let edited = formats::open(&output).unwrap();
    let Content::Sheets(sheets) = &edited.content else {
        panic!()
    };
    assert!(formats::legend_manual_layout(&sheets[1].charts[0]).is_none());
    let pages = crate::layout::print_pages_for(
        &edited,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
    )
    .unwrap();
    assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
        matches!(
            draw,
            crate::layout::Draw::Path {
                fill: Some([17, 93, 141, 255]),
                stroke: Some(line),
                ..
            } if line.color == [101, 42, 193, 255] && !line.dash.is_empty()
        )
    }));
    let mut cleared = edited;
    let Content::Sheets(sheets) = &mut cleared.content else {
        panic!()
    };
    sheets[1].charts[0].legend_fill = None;
    sheets[1].charts[0].edits.legend_paint[0] = true;
    formats::save(&mut cleared, &output).unwrap();
    let cleared = formats::open(&output).unwrap();
    let Content::Sheets(sheets) = &cleared.content else {
        panic!()
    };
    assert_eq!(sheets[1].charts[0].legend_fill, Some([0; 4]));
    assert_eq!(
        sheets[1].charts[0].legend_line.as_ref().unwrap().color,
        Some([101, 42, 193, 255])
    );
    let pages = crate::layout::print_pages_for(
        &cleared,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
    )
    .unwrap();
    assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
        matches!(draw, crate::layout::Draw::Path { fill: None, stroke: Some(line), .. }
            if line.color == [101, 42, 193, 255])
    }));
    let mut cleared = cleared;
    let Content::Sheets(sheets) = &mut cleared.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    chart.legend_fill = Some([17, 93, 141, 255]);
    chart.legend_line.as_mut().unwrap().color = Some([0; 4]);
    chart.edits.legend_paint = [true, true, false];
    formats::save(&mut cleared, &output).unwrap();
    let cleared = formats::open(&output).unwrap();
    let Content::Sheets(sheets) = &cleared.content else {
        panic!()
    };
    assert_eq!(sheets[1].charts[0].legend_fill, Some([17, 93, 141, 255]));
    assert_eq!(
        sheets[1].charts[0].legend_line.as_ref().unwrap().color,
        Some([0; 4])
    );
    let pages = crate::layout::print_pages_for(
        &cleared,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
    )
    .unwrap();
    assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
        matches!(
            draw,
            crate::layout::Draw::Path {
                fill: Some([17, 93, 141, 255]),
                stroke: None,
                ..
            }
        )
    }));
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(output).unwrap();
}

#[test]
fn xls_ignores_the_vary_colors_bit_for_multiple_series_and_area_charts() {
    let doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    for (kind, series_count, expected) in [
        ("barChart", 1, true),
        ("barChart", 2, false),
        ("areaChart", 1, false),
    ] {
        let chart = BinaryChart {
            kind,
            vary_colors: true,
            series: (0..series_count).map(|_| Series::default()).collect(),
            ..Default::default()
        };
        let xml = chart.xml(None, DateSystem::Excel1900).unwrap();
        let group = xml
            .child("chart")
            .unwrap()
            .child("plotArea")
            .unwrap()
            .child(kind)
            .unwrap();
        assert_eq!(group.child("varyColors").is_some(), expected);

        let mut bytes = Vec::new();
        let mut compiler = super::super::xls_formula::Compiler::new(sheets);
        let mut fonts = super::super::xls_fonts::Writer::new(&doc).unwrap();
        chart
            .write_formats(&mut bytes, sheets, &mut compiler, None, &mut fonts)
            .unwrap();
        record(0x000a, &[], &mut bytes);
        let format = chart_records(&bytes, &mut 0)
            .unwrap()
            .into_iter()
            .find(|(id, _)| *id == 0x1014)
            .unwrap()
            .1;
        assert_eq!(word(format, 16).unwrap() & 1 != 0, expected);
    }
}

#[test]
fn binary_chart_writer_roundtrips_grouping_and_sparse_cache() {
    let sheet = Sheet::new("Data");
    let sheets = std::slice::from_ref(&sheet);
    let mut compiler = super::super::xls_formula::Compiler::new(sheets);
    let chart = BinaryChart {
        kind: "barChart",
        transpose: true,
        grouping: "percentStacked",
        legend: true,
        vary_colors: true,
        visible_only: Some(false),
        blank_mode: ChartBlankMode::Zero,
        series: vec![Series {
            counts: [3, 3, 0],
            name: "売上".into(),
            points: [
                BTreeMap::from([(2, "#N/A".into())]),
                BTreeMap::new(),
                BTreeMap::new(),
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut workbook = Vec::new();
    record(
        0x0085,
        &[0, 0, 0, 0, 0, 0, 4, 0, b'D', b'a', b't', b'a'],
        &mut workbook,
    );
    record(0x000a, &[], &mut workbook);
    let references = ChartReferences::read(&workbook).unwrap();
    let mut encoded = Vec::new();
    let mut fonts =
        super::super::xls_fonts::Writer::new(&Document::new(Kind::Spreadsheet)).unwrap();
    chart
        .write_formats(&mut encoded, sheets, &mut compiler, None, &mut fonts)
        .unwrap();
    chart.write_cache(&mut encoded, &sheet).unwrap();
    record(0x000a, &[], &mut encoded);
    let records = chart_records(&encoded, &mut 0).unwrap();
    let decoded = BinaryChart::parse(
        &records,
        &references,
        "Data",
        &super::super::xls_fonts::Fonts::default(),
    )
    .unwrap();
    assert_eq!(decoded.grouping, "percentStacked");
    assert!(decoded.transpose);
    assert!(decoded.legend);
    assert!(decoded.vary_colors);
    assert_eq!(decoded.visible_only, Some(false));
    assert_eq!(decoded.blank_mode, ChartBlankMode::Zero);
    assert_eq!(decoded.series[0].name, "売上");
    assert_eq!(decoded.series[0].points[0], chart.series[0].points[0]);

    let expected_font = PieLabelTextStyle {
        text_language: None,
        east_asian_font: None,
        font: "游明朝".into(),
        size_hundredths: 1850,
        bold: false,
        italic: true,
        color: [255, 0, 0],
    };
    let index = fonts.chart_font(&expected_font.style()).unwrap();
    let mut font_records = Vec::new();
    fonts.write(&mut font_records);
    let mut cursor = 0;
    let mut global_fonts = super::super::xls_fonts::Fonts::default();
    for _ in 1..index {
        let (kind, font) = next(&font_records, &mut cursor).unwrap();
        assert_eq!(kind, 0x0031);
        global_fonts.global(kind, font).unwrap();
    }
    let (kind, font) = next(&font_records, &mut cursor).unwrap();
    assert_eq!(kind, 0x0031);
    let mut wrapped = words(&[0x0851, 0, kind, font.len() as u16]);
    wrapped.extend_from_slice(font);
    let list = words(&[0x085a, 0, 0x0009, 0]);
    let start = words(&[0x0854, 0, 0x0011, 0, 0x0009, 0]);
    let end = words(&[0x0855, 0, 0x0011, 0, 0, 0]);
    let font_link = words(&[index]);
    let title_link = words(&[1, 0, 0]);
    let title_format = [
        0, 0, 1, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 2, 0, 0, 0,
        0, 0,
    ];
    let mut local_records = records.clone();
    local_records.splice(
        2..2,
        [
            (0x085a, list.as_slice()),
            (0x0854, &start),
            (0x0851, &wrapped),
            (0x0855, &end),
        ],
    );
    let chart_end = local_records
        .iter()
        .rposition(|(kind, _)| *kind == 0x1034)
        .unwrap();
    local_records.splice(
        chart_end..chart_end,
        [
            (0x1025, title_format.as_slice()),
            (0x1033, &[]),
            (0x1026, &font_link),
            (0x1027, &title_link),
            (0x1034, &[]),
        ],
    );
    let local = BinaryChart::parse(&local_records, &references, "Data", &global_fonts).unwrap();
    assert_eq!(local.title_style, Some(expected_font));
    let mut text_record = Vec::new();
    write_series_text(&mut text_record, "売上高").unwrap();
    let axis_offset = [-37i16, 182i16];
    let [x, y] = axis_offset;
    let title_pos = words(&[2, 2, x as u16, 0, y as u16, 0, 0, 0, 0, 0]);
    let value_axis_title = words(&[2, 0, 0]);
    let mut layout = [0; 60];
    layout[..2].copy_from_slice(&CHART_LABEL_LAYOUT.to_le_bytes());
    layout[12..16].copy_from_slice(&title_layout_checksum(axis_offset, false).to_le_bytes());
    layout[18..20].copy_from_slice(&2u16.to_le_bytes());
    layout[26..34].copy_from_slice(&0.125f64.to_le_bytes());
    local_records.splice(
        chart_end..chart_end,
        [
            (0x1025, title_format.as_slice()),
            (0x1033, &[]),
            (0x104f, &title_pos),
            (0x100d, &text_record[4..]),
            (0x1027, &value_axis_title),
            (CHART_LABEL_LAYOUT, &layout),
            (0x1034, &[]),
        ],
    );
    let local = BinaryChart::parse(&local_records, &references, "Data", &global_fonts).unwrap();
    assert_eq!(local.axis_title_offsets, [[0; 2], axis_offset]);
    let chart_xml = local.xml(None, DateSystem::Excel1900).unwrap();
    let chart = read_internal_chart(&chart_xml, &sheet, (None, 0, false))
        .unwrap()
        .unwrap();
    assert_eq!(chart.axis_display.title, "売上高");
    assert_eq!(
        chart.axis_display.title_position,
        [
            Some(ChartTitleCoordinate {
                edge: true,
                millionths: 125_000
            }),
            None,
        ]
    );
    assert_eq!(chart.title_position, [None; 2]);
    let xml = super::super::xml::parse(&chart_xml.bytes()).unwrap();
    let plot = xml.child("chart").unwrap().child("plotArea").unwrap();
    let val_axis = plot.child("valAx").unwrap();
    let extension = val_axis
        .child("title")
        .unwrap()
        .child("extLst")
        .unwrap()
        .child("ext")
        .unwrap();
    assert_eq!(axis_title_offset(extension), Some(axis_offset));
    let mut rewritten = Vec::new();
    local
        .write_formats(&mut rewritten, sheets, &mut compiler, None, &mut fonts)
        .unwrap();
    record(0x000a, &[], &mut rewritten);
    let rewritten_records = chart_records(&rewritten, &mut 0).unwrap();
    let rewritten =
        BinaryChart::parse(&rewritten_records, &references, "Data", &global_fonts).unwrap();
    assert_eq!(rewritten.axis_title_offsets, local.axis_title_offsets);
    assert_eq!(rewritten.axis_title_positions, local.axis_title_positions);
    local_records.retain(|(kind, _)| *kind != CHART_LABEL_LAYOUT);
    let legacy = BinaryChart::parse(&local_records, &references, "Data", &global_fonts).unwrap();
    assert_eq!(legacy.axis_title_offsets, [[0; 2], axis_offset]);
    assert_eq!(legacy.axis_title_positions, [[None; 2]; 2]);

    let mut legend = records
        .iter()
        .find(|(id, _)| *id == 0x1015)
        .unwrap()
        .1
        .to_vec();
    legend[18..20].copy_from_slice(&0x12u16.to_le_bytes());
    let position = words(&[5, 2, 400, 0, 3000, 0, 0, 0, 0, 0]);
    let mut records = records;
    let index = records.iter().position(|(id, _)| *id == 0x1015).unwrap();
    assert_eq!(records[index + 2].0, 0x104f);
    records[index].1 = &legend;
    records[index + 2].1 = &position;
    let decoded = BinaryChart::parse(
        &records,
        &references,
        "Data",
        &super::super::xls_fonts::Fonts::default(),
    )
    .unwrap();
    assert_eq!(decoded.legend_origin, [Some(400), Some(3000)]);
    let xml = decoded
        .xml(Some([320., 200.]), DateSystem::Excel1900)
        .unwrap();
    let layout = xml
        .child("chart")
        .unwrap()
        .child("legend")
        .unwrap()
        .child("layout")
        .unwrap()
        .child("manualLayout")
        .unwrap();
    assert_eq!(layout.child("xMode").unwrap().attr("val"), Some("edge"));
    assert_eq!(layout.child("x").unwrap().attr("val"), Some("0.1"));
    assert_eq!(layout.child("y").unwrap().attr("val"), Some("0.75"));
    assert!(layout.child("w").is_none());

    let fixed_position = words(&[5, 1, 400, 0, 3000, 0, 80, 0, 40, 0]);
    records[index + 2].1 = &fixed_position;
    let decoded = BinaryChart::parse(
        &records,
        &references,
        "Data",
        &super::super::xls_fonts::Fonts::default(),
    )
    .unwrap();
    assert_eq!(decoded.legend_size_points, Some([80, 40]));
    let xml = decoded
        .xml(Some([320., 200.]), DateSystem::Excel1900)
        .unwrap();
    let layout = xml
        .child("chart")
        .unwrap()
        .child("legend")
        .unwrap()
        .child("layout")
        .unwrap()
        .child("manualLayout")
        .unwrap();
    assert_eq!(layout.child("wMode").unwrap().attr("val"), Some("factor"));
    assert_eq!(layout.child("w").unwrap().attr("val"), Some("0.25"));
    assert_eq!(layout.child("h").unwrap().attr("val"), Some("0.2"));
}

#[test]
fn write_series_reads_sparse_chart_points_without_renumbering() {
    let xml = super::super::xml::parse(br#"<ser><tx><v>Revenue</v></tx><val><numRef><f>'Data'!$A$1:$A$3</f><numCache><ptCount val="3"/><pt idx="2"><v>#N/A</v></pt></numCache></numRef></val></ser>"#).unwrap();
    let series = Series::from_xml(&xml, false, false).unwrap();
    assert_eq!(series.name, "Revenue");
    assert_eq!(series.counts, [3, 3, 0]);
    assert_eq!(series.formulas[1].as_deref(), Some("'Data'!$A$1:$A$3"));
    assert_eq!(series.points[0], BTreeMap::from([(2, "#N/A".to_owned())]));
    assert!(series.automatic_categories);
}

fn art(kind: u16, payload: &[u8], container: bool) -> Vec<u8> {
    let mut bytes = words(&[if container { 15 } else { 0 }, kind]);
    bytes.extend((payload.len() as u32).to_le_bytes());
    bytes.extend(payload);
    bytes
}
fn series_text(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().collect::<Vec<_>>();
    let mut data = vec![0, 0, units.len() as u8, 1];
    data.extend(units.into_iter().flat_map(u16::to_le_bytes));
    data
}

fn fixture(kind: u16, linked: bool, corrupt: bool, option: u16) -> std::path::PathBuf {
    chart_fixture(kind, linked, corrupt, option, None, None)
}

fn chart_fixture(
    kind: u16,
    linked: bool,
    corrupt: bool,
    option: u16,
    combination_axis: Option<u16>,
    line: Option<LineFormat>,
) -> std::path::PathBuf {
    let point_count = if matches!(kind, 0x103e | 0x1040) && option == 1 {
        3
    } else {
        2
    };
    let path = std::env::temp_dir().join(format!("wxele-xls-chart-{}.xls", new_chart_id()));
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].name = "入力".into();
    for (row, label, value) in [(1, "東京😀", 10), (2, "大阪", 20)] {
        sheets[0].ensure_cell(row, 1).input = label.into();
        sheets[0].ensure_cell(row, 2).input = value.to_string();
        sheets[0].ensure_cell(row, 3).input = (value * 2).to_string();
    }
    if point_count == 3 {
        sheets[0].ensure_cell(3, 1).input = "京都".into();
        sheets[0].ensure_cell(3, 2).input = "15".into();
    }
    sheets.push(Sheet::new("グラフ"));
    // Force a valid self-SupBook/ExternSheet entry into the generated workbook.
    sheets[1].ensure_cell(1, 1).input = "='入力'!B1".into();
    doc.recalculate();
    formats::save(&mut doc, &path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    let mut compiler = super::super::xls_formula::Compiler::new(sheets);
    compiler.sheet_link(0).unwrap();
    let mut chart = Vec::new();
    let mut bof = words(&[0x0600, 0x0020]);
    bof.resize(16, 0);
    record(0x0809, &bof, &mut chart);
    record(0x1002, &[0; 16], &mut chart);
    record(0x1033, &[], &mut chart);
    let bubble = kind == 0x101b && option & 1 != 0;
    Series {
        counts: [point_count, point_count, if bubble { 2 } else { 0 }],
        formulas: [
            None,
            linked.then(|| format!("'入力'!$B$1:$B${point_count}")),
            linked.then(|| format!("'入力'!$A$1:$A${point_count}")),
            (linked && bubble).then(|| "'入力'!$C$1:$C$2".to_owned()),
        ],
        name: "売上・Tiếng Việt".into(),
        line,
        ..Default::default()
    }
    .write(
        &mut chart,
        sheets,
        &mut compiler,
        kind == 0x101b,
        (
            0,
            &mut super::super::xls_fonts::Writer::new(&doc).unwrap(),
            false,
        ),
    )
    .unwrap();
    if combination_axis.is_some() {
        Series {
            group: Some(1),
            counts: [point_count, point_count, 0],
            formulas: [
                None,
                Some("'入力'!$C$1:$C$2".into()),
                Some("'入力'!$A$1:$A$2".into()),
                None,
            ],
            name: "折れ線・한국어".into(),
            ..Default::default()
        }
        .write(
            &mut chart,
            sheets,
            &mut compiler,
            false,
            (
                1,
                &mut super::super::xls_fonts::Writer::new(&doc).unwrap(),
                false,
            ),
        )
        .unwrap();
    }
    record(0x100d, &series_text("東京😀"), &mut chart);
    record(0x1027, &words(&[1, 0, 0]), &mut chart);
    if combination_axis == Some(1) {
        record(0x1041, &[0; 18], &mut chart);
        record(0x1033, &[], &mut chart);
    }
    record(0x1014, &[0; 20], &mut chart);
    record(0x1033, &[], &mut chart);
    let settings = match kind {
        0x1017 => words(&[0, 150, option]),
        0x1019 => words(&[45, option, 0]),
        0x101b => words(&[100, 1, option]),
        _ => words(&[0]),
    };
    record(kind, &settings, &mut chart);
    record(0x1034, &[], &mut chart);
    if let Some(axis_parent) = combination_axis {
        if axis_parent == 1 {
            record(0x1034, &[], &mut chart);
            let mut parent = [0; 18];
            parent[0] = 1;
            record(0x1041, &parent, &mut chart);
            record(0x1033, &[], &mut chart);
            let mut axis = [0; 18];
            axis[0] = 1;
            record(0x101d, &axis, &mut chart);
            record(0x1033, &[], &mut chart);
            let mut range = Vec::new();
            for value in [0.0f64, 100.0, 20.0, 0.0, 0.0] {
                range.extend(value.to_le_bytes());
            }
            range.extend(0x0019u16.to_le_bytes());
            record(0x101f, &range, &mut chart);
            record(0x1034, &[], &mut chart);
            BinaryChart {
                axis_titles: ["上側の日付・Tiếng Việt".into(), "右側の数量・한국어".into()],
                axis_title_positions: [
                    [
                        Some(ChartTitleCoordinate {
                            edge: true,
                            millionths: 250_000,
                        }),
                        None,
                    ],
                    [
                        None,
                        Some(ChartTitleCoordinate {
                            edge: false,
                            millionths: 120_000,
                        }),
                    ],
                ],
                ..Default::default()
            }
            .write_axis_titles(
                &mut chart,
                sheets,
                &mut compiler,
                &mut super::super::xls_fonts::Writer::new(&doc).unwrap(),
                (1, false),
            )
            .unwrap();
        }
        let mut format = [0; 20];
        format[18] = 1;
        record(0x1014, &format, &mut chart);
        record(0x1033, &[], &mut chart);
        record(0x1018, &[0, 0], &mut chart);
        record(0x1034, &[], &mut chart);
        if axis_parent == 1 {
            record(0x0853, &words(&[0x0853, 0, 0, 0, 0, 0]), &mut chart);
            record(0x1034, &[], &mut chart);
            record(0x0853, &words(&[0x0853, 0, 0x000d, 0, 0, 0]), &mut chart);
        }
    }
    record(0x1034, &[], &mut chart);
    let mut cache = BinaryChart {
        kind: if kind == 0x101b {
            "scatterChart"
        } else {
            "barChart"
        },
        series: vec![Series {
            counts: [point_count, point_count, if bubble { 2 } else { 0 }],
            ..Default::default()
        }],
        ..Default::default()
    };
    if !linked {
        for (index, points) in cache.series[0].points.iter_mut().enumerate() {
            if index == 2 && !bubble {
                continue;
            }
            for point in 0..2 {
                let value = if index == 1 && kind != 0x101b {
                    if point == 0 { "東京😀" } else { "大阪" }.to_owned()
                } else {
                    ((point + 1) * 10 * (index as u32 + 1)).to_string()
                };
                points.insert(point, value);
            }
        }
    }
    cache.write_cache(&mut chart, &sheets[1]).unwrap();
    if corrupt {
        write_cache_point(&mut chart, 0, 9, "10", true).unwrap();
    }
    record(0x000a, &[], &mut chart);
    let mut shape = art(0xf010, &words(&[0, 1, 128, 3, 32, 8, 512, 18, 64]), false);
    shape.extend(art(0xf011, &[], false));
    let drawing = art(0xf002, &art(0xf003, &art(0xf004, &shape, true), true), true);
    let mut extension = Vec::new();
    record(0x00ec, &drawing, &mut extension);
    let mut object = words(&[0x15, 0x12, 5, 7, 0x4011]);
    object.resize(26, 0);
    record(0x005d, &object, &mut extension);
    extension.extend(chart);
    let mut compound = cfb::open_rw(&path).unwrap();
    let mut workbook = Vec::new();
    compound
        .open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut workbook)
        .unwrap();
    assert_eq!(&workbook[workbook.len() - 4..], &[10, 0, 0, 0]);
    workbook.splice(workbook.len() - 4..workbook.len() - 4, extension);
    let mut stream = compound.create_stream("/Workbook").unwrap();
    stream.write_all(&workbook).unwrap();
    drop(stream);
    drop(compound);
    path
}

#[test]
fn xls_combination_keeps_secondary_axis_scale_through_native_and_xlsx_saves() {
    let xls = chart_fixture(0x1017, true, false, 0, Some(1), None);
    let xlsx = xls.with_extension("xlsx");
    let mut doc = formats::open(&xls).unwrap();
    let inspect = |doc: &Document| {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let chart = &sheets[1].charts[0];
        let axis = chart.shared_axis_series[0].secondary_axis.as_ref().unwrap();
        assert!(axis.right);
        assert_eq!(axis.source_id, Some(4));
        assert_eq!(axis.category_source_id, Some(3));
        assert_eq!(axis.major_unit, Some(20.));
        assert_eq!(axis.display.title, "右側の数量・한국어");
        assert_eq!(
            axis.display.title_position[1],
            Some(ChartTitleCoordinate {
                edge: false,
                millionths: 120_000,
            })
        );
        assert_eq!(
            axis.category_title.as_ref().unwrap().title_position[0],
            Some(ChartTitleCoordinate {
                edge: true,
                millionths: 250_000,
            })
        );
        assert_eq!(
            axis.category_title.as_ref().unwrap().title,
            "上側の日付・Tiếng Việt"
        );
        assert!(chart.axis_display.title.is_empty());
        let xml = super::super::xml::parse(chart.source_xml.as_deref().unwrap()).unwrap();
        let plot = xml.child("chart").unwrap().child("plotArea").unwrap();
        let category = plot
            .elements()
            .find(|element| {
                element.local() == "catAx"
                    && element.child("axId").and_then(|id| id.attr("val")) == Some("3")
            })
            .unwrap();
        assert_eq!(
            super::super::charts::read_chart_title(
                Some(category),
                None,
                &BTreeMap::new(),
                10.,
                false
            )
            .0,
            "上側の日付・Tiếng Việt"
        );
        let axis = plot
            .elements()
            .find(|element| {
                element.local() == "valAx"
                    && element.child("axId").and_then(|id| id.attr("val")) == Some("4")
            })
            .unwrap();
        assert_eq!(
            axis.child("scaling")
                .unwrap()
                .child("max")
                .unwrap()
                .attr("val"),
            Some("100")
        );
        let pages = crate::layout::pages_for(
            doc,
            &mut crate::layout::TextEngine::default(),
            crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
        )
        .unwrap();
        let printed: String = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(printed.contains("上側の日付"), "{printed}");
        assert!(printed.contains("右側の数量"), "{printed}");
    };
    inspect(&doc);
    save_xls_with_comparison_details(&mut doc, &xls);
    inspect(&formats::open(&xls).unwrap());
    formats::save(&mut doc, &xlsx).unwrap();
    inspect(&formats::open(&xlsx).unwrap());
    std::fs::remove_file(xls).unwrap();
    std::fs::remove_file(xlsx).unwrap();
}

#[test]
fn linked_combination_import_survives_xlsx_save_and_print() {
    let xls = chart_fixture(0x1017, true, false, 0, Some(0), None);
    let xlsx = xls.with_extension("xlsx");
    let mut doc = formats::open(&xls).unwrap();
    let mut engine = crate::layout::TextEngine::default();
    let mut inspect_print = |doc: &Document| {
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        assert_eq!(sheets[1].charts.len(), 1, "{:?}", doc.warnings);
        let chart = &sheets[1].charts[0];
        assert_eq!(chart.kind, "棒");
        assert_eq!(chart.shared_axis_series.len(), 1);
        assert_eq!(chart.shared_axis_series[0].series.name, "折れ線・한국어");
        let source = chart.source_xml.as_deref().unwrap();
        let xml = super::super::xml::parse(source).unwrap();
        let plot = xml.child("chart").unwrap().child("plotArea").unwrap();
        for (group, reference) in [
            ("barChart", "'入力'!$B$1:$B$2"),
            ("lineChart", "'入力'!$C$1:$C$2"),
        ] {
            let series = plot.child(group).unwrap().child("ser").unwrap();
            let formula = series
                .child("val")
                .unwrap()
                .child("numRef")
                .unwrap()
                .child("f")
                .unwrap();
            assert_eq!(formula.text(), reference);
        }
        let pages = crate::layout::pages_for(
            doc,
            &mut engine,
            crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
        )
        .unwrap();
        assert_eq!(pages.len(), 1);
        let text: String = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(text.contains("東京"), "{text}");
        text
    };
    let before = inspect_print(&doc);
    save_xls_with_comparison_details(&mut doc, &xls);
    assert_eq!(inspect_print(&formats::open(&xls).unwrap()), before);
    formats::save(&mut doc, &xlsx).unwrap();
    assert_eq!(inspect_print(&formats::open(&xlsx).unwrap()), before);
    std::fs::remove_file(xls).unwrap();
    std::fs::remove_file(xlsx).unwrap();
}

#[test]
fn cached_chart_imports_multilingual_points_and_keeps_them_through_xlsx_save() {
    for (kind, option, expected) in [
        (0x1017, 0, "棒"),
        (0x1017, 1, "横棒"),
        (0x1018, 0, "折れ線"),
        (0x1019, 0, "円"),
        (0x1019, 50, "ドーナツ"),
        (0x101a, 0, "面"),
        (0x101b, 0, "散布図"),
        (0x101b, 1, "バブル"),
        (0x103e, 0, "レーダー"),
        (0x1040, 0, "レーダー"),
    ] {
        let path = fixture(kind, false, false, option);
        let mut doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        assert_eq!(sheets[1].charts.len(), 1, "{kind:x}: {:?}", doc.warnings);
        assert!(!sheets[1].unsupported_xls_charts);
        let chart = &sheets[1].charts[0];
        assert_eq!(chart.kind, expected);
        assert_eq!(chart.title, "東京😀");
        let anchor = chart.anchor.as_ref().unwrap().clone();
        assert!(anchor.bounds(&sheets[1]).is_some());
        let source =
            String::from_utf8(chart.source_xml.as_ref().unwrap().as_ref().clone()).unwrap();
        assert!(source.contains("東京😀"));
        assert!(source.contains("売上・Tiếng Việt"));
        let xlsx = path.with_extension("xlsx");
        formats::save(&mut doc, &xlsx).unwrap();
        let reopened = formats::open(&xlsx).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(sheets[1].charts.len(), 1);
        let DrawingAnchor::TwoCell { from, to } = &anchor else {
            panic!()
        };
        let Some(DrawingAnchor::TwoCell {
            from: saved_from,
            to: saved_to,
        }) = &sheets[1].charts[0].anchor
        else {
            panic!()
        };
        for (original, saved) in [(from, saved_from), (to, saved_to)] {
            assert_eq!((original.row, original.column), (saved.row, saved.column));
            // XLS fractions become integral OOXML EMUs (1/12700 point).
            assert!((original.x_offset - saved.x_offset).abs() <= 1.0 / 12700.0);
            assert!((original.y_offset - saved.y_offset).abs() <= 1.0 / 12700.0);
        }
        let mut engine = crate::layout::TextEngine::default();
        let pages = crate::layout::pages_for(
            &reopened,
            &mut engine,
            crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
        )
        .unwrap();
        assert_eq!(pages.len(), 1);
        assert!(!pages[0].draws.is_empty());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(xlsx).unwrap();
    }
}

#[test]
fn xls_scatter_keeps_explicitly_hidden_lines_and_markers() {
    let path = fixture(0x101b, true, false, 0);
    for mark_one_point in [false, true] {
        let mut doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].ensure_cell(1, 1).set_user_input("2".into());
        sheets[0].ensure_cell(2, 1).set_user_input("4".into());
        let chart = &mut sheets[1].charts[0];
        let mut xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
        let group = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut("scatterChart")
            .unwrap();
        group.child_mut("scatterStyle").unwrap().set("val", "none");
        let series = group.child_mut("ser").unwrap();
        series.remove_ns("marker", C);
        series.remove_ns("spPr", C);
        if mark_one_point {
            let mut point = series.new_child("dPt");
            point.push(point.new_child("idx").with("val", "1"));
            let mut marker = point.new_child("marker");
            marker.push(marker.new_child("symbol").with("val", "diamond"));
            let mut paint = marker.new_child("spPr");
            let mut fill = Element::new("a:solidFill").with("xmlns:a", A);
            fill.push(Element::new("a:srgbClr").with("val", "AD3695"));
            paint.push(fill);
            marker.push(paint);
            point.push(marker);
            series.children.insert(3, Node::Element(point));
        }
        chart.source_xml = Some(xml.bytes().into());

        doc.recalculate();
        let output = path.with_file_name(format!("wxele-scatter-markers-{}.xls", new_chart_id()));
        formats::save(&mut doc, &output).unwrap();
        let modern = output.with_extension("xlsx");
        let mut reopened = formats::open(&output).unwrap();
        formats::save(&mut reopened, &modern).unwrap();
        for workbook in [reopened, formats::open(&modern).unwrap()] {
            let Content::Sheets(sheets) = &workbook.content else {
                panic!()
            };
            let chart = &sheets[1].charts[0];
            let style = if mark_one_point { "marker" } else { "none" };
            assert_eq!(super::super::scatter_style(chart).as_deref(), Some(style));
            assert_eq!(chart.series[0].marker.as_ref().unwrap().symbol, "none");
            let overrides = &chart.series[0].point_markers;
            assert_eq!(overrides.len(), usize::from(mark_one_point));
            if mark_one_point {
                assert_eq!(overrides[&1].symbol.as_deref(), Some("diamond"));
            }
            let pages = crate::layout::print_pages_for(
                &workbook,
                &mut crate::layout::TextEngine::default(),
                crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
            )
            .unwrap();
            assert_eq!(pages.len(), 1);
            assert_eq!(
                pages[0]
                    .draws
                    .iter()
                    .filter(|draw| matches!(
                        draw,
                        crate::layout::Draw::Path {
                            fill: Some([173, 54, 149, 255]),
                            ..
                        }
                    ))
                    .count(),
                usize::from(mark_one_point),
                "print page must contain only the individually styled marker"
            );
        }
        std::fs::remove_file(modern).unwrap();
        std::fs::remove_file(output).unwrap();
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn xls_scatter_roundtrip_keeps_connected_and_unconnected_series() {
    let path = fixture(0x101b, true, false, 0);
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    let mut xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
    let plot = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    for axis in plot.elements_mut().filter(|node| node.local() == "valAx") {
        let horizontal = axis.child("axPos").unwrap().attr("val") == Some("b");
        let [minimum, maximum, major, minor] = if horizontal {
            [" 0 ", " 10 ", " 2 ", " 0.5 "]
        } else {
            [" -10 ", " 30 ", " 10 ", " 2 "]
        };
        let scaling = axis.child_mut("scaling").unwrap();
        scaling.push(scaling.new_child("max").with("val", maximum));
        scaling.push(scaling.new_child("min").with("val", minimum));
        axis.push(axis.new_child("majorUnit").with("val", major));
        axis.push(axis.new_child("minorUnit").with("val", minor));
    }
    let group = plot.child_mut("scatterChart").unwrap();
    group
        .child_mut("scatterStyle")
        .unwrap()
        .set("val", "lineMarker");
    let series = group.child_mut("ser").unwrap();
    let mut points_only = series.clone();
    for key in ["idx", "order"] {
        points_only.child_mut(key).unwrap().set("val", "1");
    }
    let paint = |series: &mut Element, line: Element| {
        let mut properties = series.new_child("spPr").with(
            "xmlns:a",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
        );
        properties.push(line);
        series.children.insert(3, Node::Element(properties));
    };
    paint(
        series,
        LineFormat {
            color: [36, 86, 138],
            style: 0,
            weight: 0,
        }
        .xml(),
    );
    let mut outline = Element::new("a:ln");
    outline.push(Element::new("a:noFill"));
    paint(&mut points_only, outline);
    let mut marker = series.new_child("marker");
    marker.push(marker.new_child("symbol").with("val", "x"));
    marker.push(marker.new_child("size").with("val", "8"));
    series.children.insert(4, Node::Element(marker));
    series.push(series.new_child("smooth").with("val", " true "));
    let extra_series = [("2", "dot"), ("3", "dash"), ("4", "auto")].map(|(index, symbol)| {
        let mut series = series.clone();
        for key in ["idx", "order"] {
            series.child_mut(key).unwrap().set("val", index);
        }
        let marker = series.child_mut("marker").unwrap();
        marker.child_mut("symbol").unwrap().set("val", symbol);
        if symbol == "auto" {
            let mut paint = marker.new_child("spPr");
            let mut line = Element::new("a:ln")
                .with(
                    "xmlns:a",
                    "http://schemas.openxmlformats.org/drawingml/2006/main",
                )
                .with("w", "25400");
            line.push(Element::new("a:noFill"));
            line.push(Element::new("a:prstDash").with("val", "dash"));
            paint.push(line);
            marker.push(paint);
        }
        series.child_mut("smooth").unwrap().set("val", " false ");
        series
    });
    let mut point = series.new_child("dPt");
    point.push(point.new_child("idx").with("val", "1"));
    let mut point_marker = point.new_child("marker");
    point_marker.push(point_marker.new_child("size").with("val", "11"));
    point.push(point_marker);
    series.children.insert(5, Node::Element(point));
    let mut explicit_points = points_only.clone();
    for key in ["idx", "order"] {
        explicit_points.child_mut(key).unwrap().set("val", "5");
    }
    let mut marker = explicit_points.new_child("marker");
    marker.push(marker.new_child("symbol").with("val", "plus"));
    explicit_points.children.insert(4, Node::Element(marker));
    group.push(points_only);
    for series in extra_series {
        group.push(series);
    }
    group.push(explicit_points);
    chart.source_xml = Some(xml.bytes().into());
    formats::save(&mut doc, &path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    formats::save(&mut reopened, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    let chart = &sheets[1].charts[0];
    let xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
    let plot = xml.child("chart").unwrap().child("plotArea").unwrap();
    for position in ["b", "l"] {
        let axis = plot
            .elements()
            .find(|axis| {
                axis.local() == "valAx"
                    && axis
                        .child("axPos")
                        .and_then(|position| position.attr("val"))
                        == Some(position)
            })
            .unwrap();
        let scaling = axis.child("scaling").unwrap();
        let actual = [
            scaling.child("min").unwrap().attr("val").unwrap(),
            scaling.child("max").unwrap().attr("val").unwrap(),
            axis.child("majorUnit").unwrap().attr("val").unwrap(),
            axis.child("minorUnit").unwrap().attr("val").unwrap(),
        ];
        assert_eq!(
            actual,
            if position == "b" {
                ["0", "10", "2", "0.5"]
            } else {
                ["-10", "30", "10", "2"]
            }
        );
    }
    assert_eq!(
        super::super::scatter_style(chart).as_deref(),
        Some("lineMarker")
    );
    assert_eq!(chart.series.len(), 6);
    assert_eq!(chart.series[0].smooth, Some(true));
    assert_eq!(chart.series[2].smooth, Some(false));
    assert_eq!(chart.series[0].color, [36, 86, 138, 255]);
    let marker = chart.series[0].marker.as_ref().unwrap();
    assert_eq!((marker.symbol.as_str(), marker.size), ("x", 8));
    assert_eq!(marker.stroke, Some([36, 86, 138, 255]));
    let points = &chart.series[0].point_markers;
    assert_eq!(points.len(), 1);
    assert_eq!(points[&1].symbol.as_deref(), Some("x"));
    assert_eq!(points[&1].size, Some(11));
    assert_eq!(points[&1].stroke, Some([36, 86, 138, 255]));
    assert_eq!(chart.series[1].color[3], 0);
    assert_eq!(chart.series[1].marker.as_ref().unwrap().symbol, "circle");
    for (series, symbol) in chart.series[2..5].iter().zip(["dot", "dash", "circle"]) {
        let marker = series.marker.as_ref().unwrap();
        assert_eq!((marker.symbol.as_str(), marker.size), (symbol, 8));
    }
    let automatic_marker = chart.series[4].marker.as_ref().unwrap();
    assert_eq!(automatic_marker.stroke, Some([0; 4]));
    assert_eq!(automatic_marker.fill, Some([36, 86, 138, 255]));
    let series = &chart.series[5];
    assert_eq!(series.color[3], 0);
    let marker = series.marker.as_ref().unwrap();
    assert_eq!(marker.symbol, "plus");
    assert_eq!(
        marker.stroke,
        Some(crate::layout::scatter_marker_color(series.color, 5))
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn xls_bar_and_bubble_point_fills_survive_save_and_reopen() {
    for (record, options, group, outline, inherit_point_color) in [
        (0x1017, 0, "barChart", None, false),
        (0x101b, 1, "bubbleChart", None, false),
        (0x101b, 1, "bubbleChart", Some([31, 64, 92, 255]), false),
        (0x101b, 1, "bubbleChart", None, true),
    ] {
        check_point_fill_roundtrip(record, options, group, outline, inherit_point_color);
    }
}

fn check_point_fill_roundtrip(
    record: u16,
    options: u16,
    group: &str,
    bubble_outline: Option<[u8; 4]>,
    inherit_point_color: bool,
) {
    let path = fixture(record, true, false, options);
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    if group == "bubbleChart" {
        sheets[0].ensure_cell(1, 1).set_user_input("10".into());
        sheets[0].ensure_cell(2, 1).set_user_input("20".into());
    }
    let chart = &mut sheets[1].charts[0];
    let mut xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
    let series = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut(group)
        .unwrap()
        .child_mut("ser")
        .unwrap();
    let mut point = series.new_child("dPt");
    point.push(point.new_child("idx").with("val", "1"));
    let mut paint = point.new_child("spPr");
    let mut fill = Element::new("a:solidFill").with(
        "xmlns:a",
        "http://schemas.openxmlformats.org/drawingml/2006/main",
    );
    fill.push(Element::new("a:srgbClr").with("val", "A32917"));
    paint.push(fill);
    if group == "bubbleChart" {
        paint.push(
            Element::new("a:ln")
                .with(
                    "xmlns:a",
                    "http://schemas.openxmlformats.org/drawingml/2006/main",
                )
                .with("w", "19050"),
        );
    }
    point.push(paint);
    series.children.insert(3, Node::Element(point));
    if group == "bubbleChart" {
        let mut no_fill = series.new_child("dPt");
        no_fill.push(no_fill.new_child("idx").with("val", "0"));
        let mut paint = no_fill.new_child("spPr");
        paint.push(Element::new("a:noFill").with(
            "xmlns:a",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
        ));
        no_fill.push(paint);
        series.children.insert(3, Node::Element(no_fill));
        let mut properties = series.new_child("spPr");
        properties.push(Element::new("a:noFill").with(
            "xmlns:a",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
        ));
        let mut line = Element::new("a:ln").with(
            "xmlns:a",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
        );
        let paint = if let Some([r, g, b, _]) = bubble_outline {
            let mut fill = Element::new("a:solidFill");
            fill.push(Element::new("a:srgbClr").with("val", &format!("{r:02X}{g:02X}{b:02X}")));
            fill
        } else {
            Element::new("a:noFill")
        };
        line.push(paint);
        if !inherit_point_color {
            properties.push(line);
        }
        series.children.insert(3, Node::Element(properties));
    }
    chart.source_xml = Some(xml.bytes().into());
    if group == "barChart" {
        chart.series[0].negative_fill = Some([190, 40, 60, 255]);
        chart.series[0].fill_outline = Some(ChartGridline {
            color: Some([31, 64, 92, 255]),
            outline: ChartMarkerOutline {
                preset_dash: Some("dash".into()),
                ..Default::default()
            },
        });
        chart.series[0].point_fills.insert(0, [53, 111, 58, 255]);
        chart.series[0].point_outlines.insert(
            0,
            ChartGridline {
                color: Some([0; 4]),
                outline: ChartMarkerOutline {
                    width_emu: Some(20_000),
                    preset_dash: Some("dash".into()),
                    ..Default::default()
                },
            },
        );
        chart.series[0].point_fills.insert(1, [163, 41, 23, 255]);
        chart.series[0].point_outlines.insert(
            1,
            ChartGridline {
                color: None,
                outline: ChartMarkerOutline {
                    width_emu: Some(20_000),
                    ..Default::default()
                },
            },
        );
        let edits = chart.edits.series.entry(0).or_default();
        edits.fill_outline_color = true;
        edits.negative_fill = true;
        edits.line_dash = true;
        edits.point_fills.insert(0);
        edits.point_outline_edits.insert(0, [true; 3]);
        edits.point_fills.insert(1);
        edits.point_outline_edits.insert(1, [false, true, false]);
    }
    for _ in 0..2 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let series = &sheets[1].charts[0].series[0];
        assert_eq!(series.point_fills.get(&1), Some(&[163, 41, 23, 255]));
        if group == "bubbleChart" {
            assert_eq!(series.color, [0; 4]);
            let outline = &sheets[1].charts[0].series[0].fill_outline;
            let expected_outline =
                (!inherit_point_color).then_some(bubble_outline.unwrap_or([0; 4]));
            let point_outline = if inherit_point_color {
                Some([163, 41, 23, 255])
            } else {
                expected_outline
            };
            assert_eq!(
                outline.as_ref().and_then(|line| line.color),
                expected_outline
            );
            assert_eq!(series.point_outlines[&1].color, point_outline);
            assert_eq!(series.point_fills[&0], [0; 4]);
            let pages = crate::layout::pages_for(
                &doc,
                &mut crate::layout::TextEngine::default(),
                crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
            )
            .unwrap();
            assert_eq!(pages.len(), 1);
            let bubbles: Vec<_> = pages[0]
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    crate::layout::Draw::Path {
                        commands,
                        fill,
                        stroke,
                    } if commands
                        .iter()
                        .any(|command| matches!(command, PathCommand::Cubic(_))) =>
                    {
                        Some((*fill, stroke.as_ref().map(|line| line.color)))
                    }
                    _ => None,
                })
                .collect();
            let mut expected = Vec::new();
            if let Some(outline) = bubble_outline {
                expected.push((None, Some(outline)));
            }
            expected.push((
                Some([163, 41, 23, 255]),
                point_outline.filter(|color| color[3] != 0),
            ));
            assert_eq!(bubbles, expected);
        }
        if group == "barChart" {
            assert_eq!(series.negative_fill, Some([190, 40, 60, 255]));
            assert_eq!(
                series.fill_outline.as_ref().unwrap().color,
                Some([31, 64, 92, 255])
            );
            assert_eq!(series.point_outlines[&0].color, Some([0; 4]));
            let outline = &series.point_outlines[&1];
            assert_eq!(outline.color, Some([31, 64, 92, 255]));
            assert_eq!(outline.outline.width_emu, Some(19_050));
            assert_eq!(outline.outline.preset_dash.as_deref(), Some("dash"));
            let mut engine = crate::layout::TextEngine::default();
            let pages = crate::layout::pages_for(
                &doc,
                &mut engine,
                crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
            )
            .unwrap();
            assert_eq!(pages.len(), 1);
            let styled_bars = pages
                .iter()
                .flat_map(|page| &page.draws)
                .filter(|draw| {
                    matches!(
                        draw,
                        crate::layout::Draw::Path {
                            fill: Some([163, 41, 23, 255]),
                            stroke: Some(stroke),
                            ..
                        } if stroke.color == [31, 64, 92, 255]
                            && (stroke.width - 1.5).abs() < 0.01
                            && !stroke.dash.is_empty()
                    )
                })
                .count();
            assert_eq!(styled_bars, 1);
            assert!(pages[0].draws.iter().any(|draw| matches!(
                draw,
                crate::layout::Draw::Path {
                    fill: Some([53, 111, 58, 255]),
                    stroke: None,
                    ..
                }
            )));
        }
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn xls_negative_bar_fill_reaches_print_layout() {
    use crate::layout::{Draw, PrintScope, TextEngine, pages_for};

    let path = fixture(0x1017, true, false, 0);
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 2).set_user_input("-10".into());
    let chart = &mut sheets[1].charts[0];
    let positive = chart.series[0].color;
    let negative = [190, 40, 60, 255];
    let white = [255; 4];
    chart.series[0].negative_fill = Some(white);
    chart.edits.series.entry(0).or_default().negative_fill = true;
    formats::save(&mut doc, &path).unwrap();
    let mut white_fill = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &white_fill.content else {
        unreachable!()
    };
    let chart = &sheets[1].charts[0];
    assert_eq!(chart.series[0].negative_fill, Some(white));
    let source = super::super::xml::parse(chart.source_xml.as_deref().unwrap()).unwrap();
    let series = source
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("barChart")
        .unwrap()
        .child("ser")
        .unwrap();
    assert!(
        series
            .child("spPr")
            .and_then(|paint| paint.child("solidFill"))
            .is_none()
    );
    formats::save(&mut white_fill, &path).unwrap();
    doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    for enabled in [true, false, true] {
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let chart = &mut sheets[1].charts[0];
        chart.series[0].negative_fill = enabled.then_some(negative);
        chart.edits.series.entry(0).or_default().negative_fill = true;
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(
            sheets[1].charts[0].series[0].negative_fill,
            enabled.then_some(negative)
        );
        let pages = pages_for(&doc, &mut engine, PrintScope::Chart { sheet: 1, chart: 0 }).unwrap();
        assert_eq!(pages.len(), 1);
        for (color, expected) in [
            (positive, if enabled { 1 } else { 2 }),
            (negative, usize::from(enabled)),
        ] {
            assert_eq!(
                pages[0]
                    .draws
                    .iter()
                    .filter(|draw| match draw {
                        Draw::Path {
                            fill: Some(fill), ..
                        } => *fill == color,
                        Draw::Rect {
                            color: [r, g, b], ..
                        } => [*r, *g, *b, 255] == color,
                        _ => false,
                    })
                    .count(),
                expected,
                "{color:?}, enabled={enabled}"
            );
        }
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn xls_line_and_radar_point_markers_keep_their_shape_and_size() {
    for (record, group) in [(0x1018, "lineChart"), (0x103e, "radarChart")] {
        check_point_marker_roundtrip(record, group);
    }
}

fn check_point_marker_roundtrip(record: u16, group: &str) {
    let path = fixture(record, true, false, u16::from(group == "radarChart"));
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let chart = &mut sheets[1].charts[0];
    let mut xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
    let series = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut(group)
        .unwrap()
        .child_mut("ser")
        .unwrap();
    let mut point = series.new_child("dPt");
    point.push(point.new_child("idx").with("val", "1"));
    let color = [124, 12, 82, 255];
    super::super::charts::write_marker(
        &mut point,
        &ChartMarker {
            symbol: "star".into(),
            size: 12,
            fill: Some([0; 4]),
            stroke: Some(color),
            outline: Default::default(),
        },
    );
    series.children.insert(3, Node::Element(point));
    let mut paint = series.new_child("spPr");
    let mut line = Element::new("a:ln").with(
        "xmlns:a",
        "http://schemas.openxmlformats.org/drawingml/2006/main",
    );
    line.push(Element::new("a:noFill"));
    paint.push(line);
    series.children.insert(3, Node::Element(paint));
    chart.source_xml = Some(xml.bytes().into());
    for _ in 0..2 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let series = &sheets[1].charts[0].series[0];
        assert_eq!(series.color, [0; 4]);
        assert!(
            series
                .marker
                .as_ref()
                .is_none_or(|marker| marker.symbol == "none")
        );
        assert_eq!(series.point_markers.len(), 1);
        let marker = &series.point_markers[&1];
        assert_eq!(marker.stroke, Some(color));
        assert_eq!(
            (marker.symbol.as_deref(), marker.size),
            (Some("star"), Some(12))
        );
        let pages = crate::layout::pages_for(
            &doc,
            &mut crate::layout::TextEngine::default(),
            crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
        )
        .unwrap();
        assert_eq!(pages.len(), 1);
        let stars = pages[0].draws.iter().filter(|draw| matches!(
            draw,
            crate::layout::Draw::Path { commands, fill: None, stroke: Some(stroke) }
                if stroke.color == color
                    && commands.len() == 8
                    && commands.iter().filter(|command| matches!(command, PathCommand::Line(_))).count() == 4
        )).count();
        assert_eq!(stars, 1, "{group}");
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn xls_marker_edit_can_hide_previously_styled_outline() {
    let path = fixture(0x1018, true, false, 0);
    let original = std::fs::read(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let chart = &mut sheets[1].charts[0];
    let fill = [110, 40, 60, 255];
    chart.series[0].marker = Some(ChartMarker {
        symbol: "circle".into(),
        size: 8,
        fill: Some(fill),
        stroke: Some([12, 48, 76, 255]),
        outline: ChartMarkerOutline {
            width_emu: Some(25400),
            preset_dash: Some("dash".into()),
            ..Default::default()
        },
    });
    let edits = chart.edits.series.entry(0).or_default();
    edits.marker = true;
    edits.marker_fill = true;
    edits.marker_stroke = true;
    edits.marker_width = true;
    edits.marker_dash = true;
    let error = formats::save(&mut doc, &path).unwrap_err();
    assert!(error.contains("XLSX"), "{error}");
    assert_eq!(std::fs::read(&path).unwrap(), original);

    let converted_path = path.with_extension("xlsx");
    formats::save(&mut doc.clone(), &converted_path).unwrap();
    let converted = formats::open(&converted_path);
    std::fs::remove_file(converted_path).unwrap();
    let converted = converted.unwrap();
    let Content::Sheets(sheets) = &converted.content else {
        unreachable!()
    };
    let marker = sheets[1].charts[0].series[0].marker.as_ref().unwrap();
    assert_eq!((marker.symbol.as_str(), marker.size), ("circle", 8));
    assert_eq!(marker.fill, Some(fill));
    assert_eq!(marker.stroke, Some([12, 48, 76, 255]));
    assert_eq!(marker.outline.width_emu, Some(25400));
    assert_eq!(marker.outline.preset_dash.as_deref(), Some("dash"));
    assert_eq!(std::fs::read(&path).unwrap(), original);

    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let chart = &mut sheets[1].charts[0];
    chart.series[0].marker.as_mut().unwrap().stroke = Some([0; 4]);
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path);
    std::fs::remove_file(path).unwrap();
    let reopened = reopened.unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let marker = sheets[1].charts[0].series[0].marker.as_ref().unwrap();
    assert_eq!(marker.fill, Some(fill));
    assert_eq!(marker.stroke, Some([0; 4]));
}

#[test]
fn xls_line_width_and_dash_edits_keep_the_automatic_series_color() {
    let path = fixture(0x1018, true, false, 0);
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let chart = &mut sheets[1].charts[0];
    let color = chart.series[0].color;
    chart.series[0].line_style.width_emu = Some(25_400);
    chart.series[0].line_style.preset_dash = Some("dash".into());
    let edits = chart.edits.series.entry(0).or_default();
    edits.line_width = true;
    edits.line_dash = true;
    formats::save(&mut doc, &path).unwrap();

    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    let series = &sheets[1].charts[0].series[0];
    assert_eq!(series.color, color);
    assert_eq!(series.line_style.width_emu, Some(28_575));
    assert_eq!(series.line_style.preset_dash.as_deref(), Some("dash"));
    let pages = crate::layout::pages_for(
        &reopened,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
    )
    .unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw,
        crate::layout::Draw::Path { stroke: Some(stroke), .. }
            if stroke.color == color && (stroke.width - 2.25).abs() < 0.01 && !stroke.dash.is_empty()
    )));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn xls_chart_keeps_linked_multilingual_series_names_and_categories() {
    let path = fixture(0x1017, true, false, 0);
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let series_name = "売上 🌸 _x0041_";
    let category = "東京😀 _x0042_";
    sheets[0].ensure_cell(1, 1).input = category.into();
    sheets[0].ensure_cell(1, 4).input = series_name.into();
    let chart = &mut sheets[1].charts[0];
    chart.series_legend = true;
    chart.edits.legend = true;
    chart.series[0].name_cell = Some("'入力'!$D$1".into());
    chart.edits.series.entry(0).or_default().name = true;
    formats::save(&mut doc, &path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    let chart = &sheets[1].charts[0];
    assert_eq!(chart.series[0].name, series_name);
    assert_eq!(chart.series[0].name_cell.as_deref(), Some("'入力'!$D$1"));
    let workbook = std::fs::read(&path).unwrap();
    let utf16 = |value: &str| {
        value
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    };
    let escaped_category = utf16("東京😀 _x005F_x0042_");
    assert!(
        !workbook
            .windows(escaped_category.len())
            .any(|bytes| bytes == escaped_category)
    );
    let changed_series_name = "売上速報 🌸";
    let Content::Sheets(sheets) = &mut reopened.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 4).input = changed_series_name.into();
    reopened.recalculate();
    formats::save(&mut reopened, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let series = &sheets[1].charts[0].series[0];
    assert_eq!(series.name_cell.as_deref(), Some("'入力'!$D$1"));
    assert_eq!(series.name, changed_series_name);

    let pages = crate::layout::pages_for(
        &reopened,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
    )
    .unwrap();
    let printed: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(printed.contains(category), "{printed}");
    assert!(printed.contains(changed_series_name), "{printed}");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn linked_chart_retains_cross_sheet_sources_and_refreshes_after_cell_edit() {
    let path = fixture(0x1017, true, false, 0);
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    assert_eq!(sheets[1].charts.len(), 1, "{:?}", doc.warnings);
    sheets[0].ensure_cell(2, 2).input = "777".into();
    doc.recalculate();
    let xlsx = path.with_extension("xlsx");
    formats::save(&mut doc, &xlsx).unwrap();
    let reopened = formats::open(&xlsx).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    let xml = super::super::xml::parse(sheets[1].charts[0].source_xml.as_ref().unwrap()).unwrap();
    let val = xml
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("barChart")
        .unwrap()
        .child("ser")
        .unwrap()
        .child("val")
        .unwrap()
        .child("numRef")
        .unwrap();
    assert_eq!(val.child("f").unwrap().text(), "'入力'!$B$1:$B$2");
    assert!(String::from_utf8(val.bytes()).unwrap().contains("777"));
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(xlsx).unwrap();
}

#[test]
fn xls_chart_title_and_series_follow_cells_moved_to_another_sheet() {
    let path = fixture(0x1017, true, false, 0);
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 4).input = "Moved title".into();
    sheets[1].charts[0].title_reference = Some("'入力'!$D$1".into());
    sheets.push(Sheet::new("移動先"));
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    let chart = &sheets[1].charts[0];
    let id = chart.id.clone();
    let bounds = chart.placement(&sheets[1], 0).bounds(&sheets[1]);
    crate::sheet_clipboard::move_range_between(&mut doc, 0, 2, (1, 1, 2, 4), (3, 3)).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    let chart = &sheets[1].charts[0];
    assert_eq!(chart.id, id);
    assert_eq!(chart.placement(&sheets[1], 0).bounds(&sheets[1]), bounds);
    assert_eq!(chart.title_reference.as_deref(), Some("'移動先'!$F$3"));
    assert_eq!(chart.title, "Moved title");
    formats::save(&mut doc, &path).unwrap();

    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    let chart = &sheets[1].charts[0];
    assert_eq!(chart.title_reference.as_deref(), Some("'移動先'!$F$3"));
    let xml = super::super::xml::parse(chart.source_xml.as_ref().unwrap()).unwrap();
    let mut formulas = Vec::new();
    xml.all("f", &mut formulas);
    let formulas: Vec<_> = formulas.iter().map(|node| node.text()).collect();
    for expected in ["'移動先'!$C$3:$C$4", "'移動先'!$D$3:$D$4"] {
        assert!(formulas.iter().any(|f| f == expected), "{formulas:?}");
    }
    let pages = crate::layout::pages_for(
        &reopened,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Chart { sheet: 1, chart: 0 },
    )
    .unwrap();
    let printed: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(printed.contains("Moved title"), "{printed}");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn shared_axis_combination_uses_physical_group_links_and_drawing_order() {
    let mut later = [0; 20];
    later[18] = 1;
    let records: Records<'_> = vec![
        (0x1003, &[0; 12]),
        (0x1033, &[]),
        (0x1045, &[0, 0]),
        (0x1034, &[]),
        (0x1003, &[0; 12]),
        (0x1033, &[]),
        (0x1045, &[1, 0]),
        (0x1034, &[]),
        (0x1041, &[0; 18]),
        (0x1014, &later),
        (0x1018, &[0; 2]),
        (0x1014, &[0; 20]),
        (0x1017, &[0, 0, 150, 0, 0, 0]),
    ];
    let chart = BinaryChart::parse(
        &records,
        &ChartReferences::read(&[0x0a, 0, 0, 0]).unwrap(),
        "Sheet1",
        &super::super::xls_fonts::Fonts::default(),
    )
    .unwrap();
    let xml = chart.xml(None, DateSystem::Excel1900).unwrap();
    let plot = xml.child("chart").unwrap().child("plotArea").unwrap();
    let groups: Vec<_> = plot
        .elements()
        .filter(|element| matches!(element.local(), "barChart" | "lineChart"))
        .collect();
    for (group, kind, index) in [(groups[0], "barChart", "1"), (groups[1], "lineChart", "0")] {
        assert_eq!(group.local(), kind);
        assert_eq!(
            group
                .child("ser")
                .unwrap()
                .child("idx")
                .unwrap()
                .attr("val"),
            Some(index)
        );
        assert_eq!(
            group
                .elements()
                .filter(|node| node.local() == "axId")
                .count(),
            2
        );
    }
    let doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let mut compiler = super::super::xls_formula::Compiler::new(sheets);
    let mut fonts = super::super::xls_fonts::Writer::new(&doc).unwrap();
    let mut encoded = Vec::new();
    chart
        .write_formats(&mut encoded, sheets, &mut compiler, None, &mut fonts)
        .unwrap();
    record(0x000a, &[], &mut encoded);
    let records = chart_records(&encoded, &mut 0).unwrap();
    let values = |record_id, offset| {
        records
            .iter()
            .filter(|(id, _)| *id == record_id)
            .map(|(_, data)| word(data, offset).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(values(0x1014, 18), [1, 0]);
    assert_eq!(values(0x1045, 0), [0, 1]);
    let reopened = BinaryChart::parse(
        &records,
        &ChartReferences::read(&[0x0a, 0, 0, 0]).unwrap(),
        "Sheet1",
        &super::super::xls_fonts::Fonts::default(),
    )
    .unwrap();
    assert_eq!(reopened.groups[0].style.kind, "lineChart");
    assert_eq!(reopened.groups[1].style.kind, "barChart");
}

#[test]
fn malformed_chart_cache_is_reported_and_native_save_preserves_original_file() {
    let path = fixture(0x1017, false, true, 0);
    let original = std::fs::read(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert!(sheets[1].charts.is_empty());
    assert!(sheets[1].unsupported_xls_charts);
    assert!(
        doc.warnings
            .iter()
            .any(|warning| warning.contains("キャッシュ系列"))
    );
    assert!(
        formats::save(&mut doc, &path)
            .unwrap_err()
            .contains("未対応グラフ")
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let mut staged = formats::materialize_sheet_edit(&doc).unwrap();
    assert!(crate::sheet_rename::apply(&mut staged, 1, "変更後").unwrap());
    assert!(
        formats::save(&mut staged, &path)
            .unwrap_err()
            .contains("未対応グラフ")
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn external_xls_charts_keep_series_and_print_after_xlsx_roundtrip() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("research/compatibility-fixtures/apache-poi");
    for (name, count, kind) in [
        ("SimpleChart", 1, "棒"),
        ("SimpleScatterChart", 2, "散布図"),
        ("WithChart", 1, "折れ線"),
    ] {
        let source = directory.join(format!("{name}.xls"));
        let original = std::fs::read(&source).unwrap();
        let mut doc = formats::open(&source).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        assert_eq!(
            sheets.iter().map(|s| s.charts.len()).sum::<usize>(),
            count,
            "{name}: {:?}",
            doc.warnings
        );
        assert!(
            !sheets.iter().any(|s| s.unsupported_xls_charts),
            "{name}: {:?}",
            doc.warnings
        );
        for chart in sheets.iter().flat_map(|s| &s.charts) {
            assert_eq!(chart.kind, kind, "{name}");
        }
        if name == "SimpleScatterChart" {
            let chart_sheet = sheets.iter().find(|s| s.name == "Chart1").unwrap();
            assert!(chart_sheet.chart_sheet_print.is_some());
            assert!(chart_sheet.cells.is_empty());
        }
        let output =
            std::env::temp_dir().join(format!("wxele-external-{name}-{}.xlsx", new_chart_id()));
        formats::save(&mut doc, &output).unwrap();
        let reopened = formats::open(&output).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        if name == "SimpleScatterChart" {
            assert!(
                sheets
                    .iter()
                    .find(|s| s.name == "Chart1")
                    .unwrap()
                    .chart_sheet_print
                    .is_some()
            );
        }
        assert_eq!(sheets.iter().map(|s| s.charts.len()).sum::<usize>(), count);
        for (sheet_index, sheet) in sheets.iter().enumerate() {
            for (chart_index, chart) in sheet.charts.iter().enumerate() {
                assert_eq!(chart.kind, kind);
                assert!(chart.anchor.as_ref().unwrap().bounds(sheet).is_some());
                let mut engine = crate::layout::TextEngine::default();
                let pages = crate::layout::pages_for(
                    &reopened,
                    &mut engine,
                    crate::layout::PrintScope::Chart {
                        sheet: sheet_index,
                        chart: chart_index,
                    },
                )
                .unwrap();
                assert_eq!(pages.len(), 1);
                assert!(!pages[0].draws.is_empty());
                if let Some(artifacts) = std::env::var_os("WXELE_XLS_CHART_ARTIFACTS") {
                    let artifacts = std::path::PathBuf::from(artifacts);
                    std::fs::create_dir_all(&artifacts).unwrap();
                    let stem = format!("{name}-{sheet_index}-{chart_index}");
                    std::fs::copy(&output, artifacts.join(format!("{name}.xlsx"))).unwrap();
                    assert_eq!(
                        crate::pdf::export(
                            &pages,
                            &mut engine,
                            &artifacts.join(format!("{stem}.pdf"))
                        )
                        .unwrap(),
                        0
                    );
                    let (width, height, rgba) = engine.raster(&pages[0], 1.5);
                    ::image::save_buffer(
                        artifacts.join(format!("{stem}.png")),
                        &rgba,
                        width,
                        height,
                        ::image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
            }
        }
        assert_eq!(std::fs::read(&source).unwrap(), original);
        std::fs::remove_file(output).unwrap();
    }
}
