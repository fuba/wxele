use wxele::{
    formats::{self, Element, Package},
    layout::{self, Draw, TextEngine},
    model::*,
};
// Namespace declarations may move when a subtree becomes self-contained.
// Compare expanded names and all content, rather than lexical xmlns placement.
fn xml_content(bytes: &[u8]) -> Vec<String> {
    use quick_xml::{NsReader, events::Event, name::ResolveResult};
    fn name(namespace: ResolveResult<'_>, local: &str) -> String {
        let uri = match namespace {
            ResolveResult::Bound(uri) => uri.0.to_string(),
            ResolveResult::Unbound => String::new(),
            ResolveResult::Unknown(prefix) => panic!("unbound XML prefix: {prefix:?}"),
        };
        format!("{{{uri}}}{local}")
    }
    let mut reader = NsReader::from_reader(bytes);
    let mut result = Vec::new();
    loop {
        match reader.read_event().unwrap() {
            Event::Start(element) | Event::Empty(element) => {
                let empty = bytes[reader.buffer_position() as usize - 2] == b'/';
                let (ns, local) = reader.resolver().resolve_element(element.name());
                let tag = name(ns, local.as_ref());
                let mut attributes = Vec::new();
                for attribute in element.attributes() {
                    let attribute = attribute.unwrap();
                    if attribute.key.as_ref() == "xmlns"
                        || attribute.key.as_ref().starts_with("xmlns:")
                    {
                        continue;
                    }
                    let (ns, local) = reader.resolver().resolve_attribute(attribute.key);
                    attributes.push((
                        name(ns, local.as_ref()),
                        attribute
                            .normalized_value(quick_xml::XmlVersion::Explicit1_0)
                            .unwrap()
                            .into_owned(),
                    ));
                }
                attributes.sort();
                result.push(format!("start:{tag}:{attributes:?}"));
                if empty {
                    result.push(format!("end:{tag}"));
                }
            }
            Event::End(element) => {
                let (ns, local) = reader.resolver().resolve_element(element.name());
                result.push(format!("end:{}", name(ns, local.as_ref())));
            }
            Event::Decl(_) => {}
            Event::Eof => break,
            event => result.push(format!("{event:?}")),
        }
    }
    result
}
const COLORS: [[u8; 4]; 3] = [[200, 70, 70, 255], [68, 114, 196, 128], [30, 150, 100, 255]];
#[test]
fn styled_axis_labels_draw_after_all_series() {
    let category_color = [190, 30, 160];
    let numeric_color = [15, 65, 180];
    for kind in ["折れ線", "棒", "横棒"] {
        let mut doc = book(kind);
        let chart = &mut sheet_mut(&mut doc).charts[0];
        chart.series_legend = false;
        chart.category_labels.label_style = Some(PieLabelTextStyle {
            color: category_color,
            ..Default::default()
        });
        chart.axis_display.label_style = Some(PieLabelTextStyle {
            color: numeric_color,
            ..Default::default()
        });
        let source = sheet(&doc);
        let mut engine = TextEngine::default();
        let screen = layout::chart_surface(source, &source.charts[0], &mut engine, 500., 320.);
        let printed = layout::pages(&doc, &mut engine).unwrap();
        for page in std::iter::once(&screen).chain(&printed) {
            let series = page
                .draws
                .iter()
                .rposition(|draw| {
                    matches!(
                        draw,
                        Draw::Line {
                            color: [30, 150, 100],
                            ..
                        } | Draw::Rect {
                            color: [30, 150, 100],
                            ..
                        }
                    )
                })
                .unwrap();
            for color in [category_color, numeric_color] {
                let label = page
                    .draws
                    .iter()
                    .position(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.color == color))
                    .unwrap();
                assert!(label > series, "{kind}: {color:?}");
            }
        }
    }
}

#[test]
fn stacked_line_groupings_roundtrip_and_render_all_series() {
    let path = file("stacked-line");
    let mut doc = book("折れ線");
    for grouping in [
        BarGrouping::Stacked,
        BarGrouping::PercentStacked,
        BarGrouping::Clustered,
    ] {
        let chart = &mut sheet_mut(&mut doc).charts[0];
        chart.grouping = grouping;
        chart.edits.grouping = true;
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let source = sheet(&doc);
        let chart = &source.charts[0];
        assert_eq!(chart.grouping, grouping);
        assert!(chart.series.iter().all(|series| series.range.is_some()));
        let page = layout::chart_surface(source, chart, &mut TextEngine::default(), 500., 320.);
        assert!(page.draws.iter().any(|draw| matches!(
            draw,
            Draw::Line {
                color: [30, 150, 100],
                width: 2.,
                ..
            }
        )));
        if grouping == BarGrouping::PercentStacked {
            assert!(
                page.draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::Glyph(g) if g.unicode.contains('%')))
            );
        }
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn line_series_smoothing_roundtrips_without_changing_other_series() {
    let path = file("series-smooth");
    let mut doc = book("折れ線");
    sheet_mut(&mut doc).charts[0].series[0].smooth = Some(true);
    for (smooth, count) in [(true, 3), (false, 0)] {
        let chart = &mut sheet_mut(&mut doc).charts[0];
        chart.series[0].smooth = Some(smooth);
        chart.edits.series.entry(0).or_default().smooth = true;
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let source = sheet(&doc);
        assert_eq!(source.charts[0].series[0].smooth, Some(smooth));
        assert_eq!(source.charts[0].series[1].smooth, None);
        let surface = layout::chart_surface(
            source,
            &source.charts[0],
            &mut TextEngine::default(),
            500.,
            320.,
        );
        assert_eq!(
            surface
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Path {
                        commands,
                        stroke: Some(stroke),
                        ..
                    } if stroke.color == COLORS[0] => Some(
                        commands
                            .iter()
                            .filter(|command| matches!(command, PathCommand::Cubic(_)))
                            .count()
                    ),
                    _ => None,
                })
                .sum::<usize>(),
            count
        );
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn hidden_source_columns_remove_series_and_legend_until_included() {
    let path = file("hidden-chart-data");
    let mut doc = book("折れ線");
    let source = sheet_mut(&mut doc);
    source.hidden_rows.insert(4);
    source.hidden_columns.insert(2);
    source.charts[0].series[1].marker = Some(ChartMarker {
        symbol: "diamond".into(),
        size: 6,
        fill: Some([18, 29, 222, 255]),
        stroke: Some([0; 4]),
        outline: Default::default(),
    });
    for include in [false, true, false] {
        let chart = &mut sheet_mut(&mut doc).charts[0];
        chart.pie.visible_only = !include;
        chart.edits.visible_only = true;
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let source = sheet(&doc);
        let chart = &source.charts[0];
        assert_eq!(chart.pie.visible_only, !include);
        let page = layout::chart_surface(source, chart, &mut TextEngine::default(), 500., 320.);
        assert_eq!(
            page.draws
                .iter()
                .any(|draw| matches!(draw, Draw::Glyph(g) if g.unicode.contains('売'))),
            include
        );
        assert_eq!(
            page.draws
                .iter()
                .filter(|draw| matches!(
                    draw,
                    Draw::Path {
                        fill: Some([18, 29, 222, 255]),
                        ..
                    }
                ))
                .count(),
            if include { 4 } else { 3 },
        );
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn line_chart_blank_modes_roundtrip_and_keep_errors_as_gaps() {
    let path = file("blank-modes");
    let error_path = file("na-modes");
    let mut doc = book("折れ線");
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let chart_part = sheet(&doc).charts[0].source_part.clone().unwrap();
    let mut xml = package.get(&chart_part).unwrap();
    let chart = xml.child_mut("chart").unwrap();
    chart
        .child_mut("plotVisOnly")
        .unwrap()
        .set("val", " false ");
    let mut extension = chart.new_child("extLst");
    let mut display = extension
        .new_child("ext")
        .with("uri", "{56B9EC1D-385E-4148-901F-78D8002777C0}");
    display.push(
        Element::new("options:dispNaAsBlank")
            .with(
                "xmlns:options",
                "http://schemas.microsoft.com/office/drawing/2017/03/chart",
            )
            .with("options:val", " false "),
    );
    extension.push(display);
    chart.push(extension);
    for (name, value) in [("plotVisOnly", "1"), ("dispBlanksAs", "gap")] {
        chart.children.insert(
            0,
            formats::Node::Element(
                Element::new(&format!("extra:{name}"))
                    .with("xmlns:extra", "urn:chart-display-metadata")
                    .with("val", value),
            ),
        );
    }
    package.put(&chart_part, &xml);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    assert!(!sheet(&doc).charts[0].pie.visible_only);
    for (mode, count) in [
        (ChartBlankMode::Span, 2),
        (ChartBlankMode::Zero, 3),
        (ChartBlankMode::Gap, 1),
    ] {
        let chart = &mut sheet_mut(&mut doc).charts[0];
        chart.blank_mode = mode;
        chart.edits.blank_mode = true;
        chart.edits.visible_only = true;
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let source = sheet(&doc);
        let chart = &source.charts[0];
        assert_eq!(chart.blank_mode, mode);
        let line_count = |source: &Sheet| {
            layout::chart_surface(
                source,
                &source.charts[0],
                &mut TextEngine::default(),
                500.,
                320.,
            )
            .draws
            .iter()
            .filter(|draw| {
                matches!(draw, Draw::Path { stroke: Some(stroke), .. }
                    if stroke.color == COLORS[1] && stroke.width == 2.)
            })
            .count()
        };
        assert_eq!(line_count(source), count);
        let mut error = doc.clone();
        sheet_mut(&mut error).ensure_cell(3, 3).input = "=NA()".into();
        error.recalculate();
        assert_eq!(line_count(sheet(&error)), 1);
        for enabled in [true, false] {
            let chart = &mut sheet_mut(&mut error).charts[0];
            chart.na_as_blank = enabled;
            chart.edits.na_as_blank = true;
            formats::save(&mut error, &error_path).unwrap();
            error = formats::open(&error_path).unwrap();
            assert_eq!(sheet(&error).charts[0].na_as_blank, enabled);
            assert_eq!(line_count(sheet(&error)), if enabled { count } else { 1 });
            let xml = Package::read(&error_path)
                .unwrap()
                .get(&chart_part)
                .unwrap();
            let display = xml
                .child("chart")
                .unwrap()
                .child("extLst")
                .unwrap()
                .child("ext")
                .unwrap()
                .child("dispNaAsBlank")
                .unwrap();
            assert_eq!(
                display.attr("options:val"),
                Some(if enabled { "1" } else { "0" })
            );
            assert!(display.attr("val").is_none());
            if enabled {
                let mut different_error = error.clone();
                sheet_mut(&mut different_error).ensure_cell(3, 3).input = "=1/0".into();
                different_error.recalculate();
                assert_eq!(line_count(sheet(&different_error)), 1);
            }
        }
        std::fs::remove_file(&error_path).unwrap();
    }
    let xml = Package::read(&path).unwrap().get(&chart_part).unwrap();
    for (name, value) in [("plotVisOnly", "1"), ("dispBlanksAs", "gap")] {
        assert!(xml.child("chart").unwrap().elements().any(|node| {
            node.local() == name
                && node.namespace_uri() == Some("urn:chart-display-metadata")
                && node.attr("val") == Some(value)
        }));
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn line_series_width_and_custom_dash_reach_plot_legend_and_print() {
    let path = file("series-dash");
    let mut doc = book("折れ線");
    sheet_mut(&mut doc).charts[0].series[0].line_style = ChartMarkerOutline {
        width_emu: Some(38_100),
        custom_dash: Some(vec![[400_000, 300_000]]),
        ..Default::default()
    };
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    let source = sheet(&doc);
    let mut engine = TextEngine::default();
    let surface = layout::chart_surface(source, &source.charts[0], &mut engine, 500., 320.);
    let lines: Vec<_> = surface
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Path {
                stroke: Some(stroke),
                commands,
                ..
            } if stroke.color == COLORS[0] => Some((
                stroke.width,
                stroke.dash.as_slice(),
                commands.len(),
                commands
                    .iter()
                    .filter(|command| matches!(command, PathCommand::Move(_)))
                    .count(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        lines,
        [(3., &[12., 9.][..], 4, 1), (1.5, &[6., 4.5][..], 2, 1)]
    );
    assert!(
        layout::pages(&doc, &mut engine)
            .unwrap()
            .iter()
            .any(|page| {
                page.draws.iter().any(|draw| {
                    matches!(draw, Draw::Path { stroke: Some(stroke), .. }
            if stroke.color == COLORS[0] && !stroke.dash.is_empty())
                })
            })
    );
    let chart = &mut sheet_mut(&mut doc).charts[0];
    chart.series[0].line_style.width_emu = Some(50_800);
    chart.edits.series.entry(0).or_default().line_width = true;
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    let chart = &mut sheet_mut(&mut doc).charts[0];
    assert_eq!(chart.series[0].line_style.width_emu, Some(50_800));
    assert_eq!(
        chart.series[0].line_style.custom_dash.as_deref(),
        Some(&[[400_000, 300_000]][..])
    );
    assert_eq!(chart.series[0].color, COLORS[0]);
    chart.series[0].line_style.custom_dash = None;
    chart.series[0].line_style.preset_dash = Some("dot".into());
    chart.edits.series.entry(0).or_default().line_dash = true;
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let chart = &sheet(&reopened).charts[0];
    assert_eq!(
        chart.series[0].line_style.preset_dash.as_deref(),
        Some("dot")
    );
    assert_eq!(chart.series[0].line_style.width_emu, Some(50_800));
    assert!(chart.series[0].line_style.custom_dash.is_none());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn line_point_markers_follow_source_indices_after_hiding_rows() {
    let path = file("point-markers");
    let mut doc = book("折れ線");
    let target = sheet_mut(&mut doc);
    target.hidden_rows.insert(3);
    let chart = &mut target.charts[0];
    chart.series_legend = false;
    chart.pie.visible_only = true;
    chart.series[0].marker = Some(ChartMarker {
        outline: ChartMarkerOutline {
            width_emu: Some(38_100),
            preset_dash: None,
            custom_dash: Some(vec![[400_000, 300_000], [100_000, 200_000]]),
        },
        symbol: "circle".into(),
        size: 12,
        fill: Some([240, 25, 50, 255]),
        stroke: Some([30, 50, 90, 255]),
    });
    for (index, symbol, fill) in [
        (0, Some("none"), None),
        (1, Some("square"), Some([17, 211, 22, 255])),
        (2, Some("diamond"), Some([20, 170, 219, 255])),
    ] {
        chart.series[0].point_markers.insert(
            index,
            ChartPointMarker {
                outline: ChartMarkerOutline {
                    preset_dash: (index == 2).then(|| "solid".into()),
                    ..Default::default()
                },
                symbol: symbol.map(str::to_owned),
                size: None,
                fill,
                stroke: None,
            },
        );
    }
    for _ in 0..2 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let sheet = sheet(&doc);
        let chart = &sheet.charts[0];
        assert_eq!(chart.series[0].point_markers.len(), 3);
        let page = layout::chart_surface(sheet, chart, &mut TextEngine::default(), 500., 320.);
        let outlines: Vec<_> = page
            .draws
            .iter()
            .filter_map(|d| match d {
                Draw::Path {
                    fill: Some(fill),
                    stroke: Some(stroke),
                    ..
                } => Some((*fill, stroke.width, stroke.dash.as_slice())),
                _ => None,
            })
            .collect();
        assert_eq!(
            outlines,
            [
                ([20, 170, 219, 255], 3., &[][..]),
                ([240, 25, 50, 255], 3., &[12., 9., 3., 6.][..]),
            ]
        );
    }
    let chart = &mut sheet_mut(&mut doc).charts[0];
    chart.series[0].marker.as_mut().unwrap().outline.width_emu = Some(25_400);
    chart.edits.series.entry(0).or_default().marker_width = true;
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    let chart = &mut sheet_mut(&mut doc).charts[0];
    let outline = &mut chart.series[0].marker.as_mut().unwrap().outline;
    assert_eq!(outline.width_emu, Some(25_400));
    assert_eq!(
        outline.custom_dash.as_deref(),
        Some(&[[400_000, 300_000], [100_000, 200_000]][..])
    );
    outline.custom_dash = None;
    outline.preset_dash = Some("dot".into());
    chart.edits.series.entry(0).or_default().marker_dash = true;
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let outline = &sheet(&reopened).charts[0].series[0]
        .marker
        .as_ref()
        .unwrap()
        .outline;
    assert_eq!(outline.width_emu, Some(25_400));
    assert!(outline.custom_dash.is_none());
    assert_eq!(outline.preset_dash.as_deref(), Some("dot"));
    let chart = &mut sheet_mut(&mut doc).charts[0];
    let outline = &mut chart.series[0].marker.as_mut().unwrap().outline;
    outline.preset_dash = None;
    outline.custom_dash = Some(vec![[400_000, 300_000], [100_125, 200_000]]);
    chart.edits.series.entry(0).or_default().marker_dash = true;
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let outline = &sheet(&reopened).charts[0].series[0]
        .marker
        .as_ref()
        .unwrap()
        .outline;
    assert_eq!(
        outline.custom_dash.as_deref(),
        Some(&[[400_000, 300_000], [100_125, 200_000]][..])
    );
    assert!(outline.preset_dash.is_none());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn line_markers_roundtrip_and_draw_only_visible_data_points() {
    let path = file("line-markers");
    let mut doc = book("折れ線");
    let chart = &mut sheet_mut(&mut doc).charts[0];
    chart.series_legend = false;
    chart.scale.minimum = Some(0.);
    chart.scale.maximum = Some(7.);
    let marker = ChartMarker {
        outline: Default::default(),
        symbol: "diamond".into(),
        size: 11,
        fill: Some([219, 31, 121, 255]),
        stroke: Some([0; 4]),
    };
    chart.series[0].marker = Some(marker.clone());
    formats::save(&mut doc, &path).unwrap();
    let part = sheet(&doc).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut xml = package.get(&part).unwrap();
    let group = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("lineChart")
        .unwrap();
    let third = group
        .elements_mut()
        .filter(|e| e.local() == "ser")
        .nth(2)
        .unwrap();
    let mut none = Element::new("c:marker");
    none.push(Element::new("c:symbol").with("val", "none"));
    third.push(none);
    group.push(Element::new("c:marker").with("val", "1"));
    package.put(&part, &xml);
    package.write(&path).unwrap();
    for _ in 0..2 {
        doc = formats::open(&path).unwrap();
        let sheet = sheet(&doc);
        let chart = &sheet.charts[0];
        assert_eq!(chart.series[0].marker.as_ref(), Some(&marker));
        assert_eq!(chart.series[1].marker.as_ref().unwrap().symbol, "auto");
        assert!(chart.series[2].marker.is_none());
        let mut engine = TextEngine::default();
        let surface = layout::chart_surface(sheet, chart, &mut engine, 500., 320.);
        for (fill, count) in [(marker.fill, 2), (Some(COLORS[1]), 2)] {
            assert_eq!(
                surface
                    .draws
                    .iter()
                    .filter(|d| matches!(d, Draw::Path { fill: actual, .. } if *actual == fill))
                    .count(),
                count
            );
        }
        let mut with_legend = chart.clone();
        with_legend.series_legend = true;
        with_legend.series[0].color[3] = 0;
        let legend = layout::chart_surface(sheet, &with_legend, &mut engine, 500., 320.);
        assert_eq!(
            legend
                .draws
                .iter()
                .filter(|draw| { matches!(draw, Draw::Path { fill, .. } if *fill == marker.fill) })
                .count(),
            3,
        );
        assert!(legend.draws.iter().any(|draw| {
            matches!(draw, Draw::Line { x, y, x2, y2, color: [30, 150, 100], .. }
                if x2 - x == 16. && y == y2)
        }));
        assert!(!legend.draws.iter().any(|draw| {
            matches!(
                draw,
                Draw::Line {
                    color: [200, 70, 70],
                    ..
                }
            )
        }));
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert!(pages.iter().any(|page| {
            page.draws
                .iter()
                .any(|d| matches!(d, Draw::Path { fill, .. } if *fill == marker.fill))
        }));
        formats::save(&mut doc, &path).unwrap();
    }
    let chart = &mut sheet_mut(&mut doc).charts[0];
    chart.series[0].marker.as_mut().unwrap().symbol = "triangle".into();
    chart.series[0].marker.as_mut().unwrap().size = 17;
    chart.edits.series.entry(0).or_default().marker = true;
    chart.series[1].marker.as_mut().unwrap().symbol = "none".into();
    chart.edits.series.entry(1).or_default().marker = true;
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    let chart = &sheet(&doc).charts[0];
    let edited = chart.series[0].marker.as_ref().unwrap();
    assert_eq!(
        (
            edited.symbol.as_str(),
            edited.size,
            edited.fill,
            edited.stroke
        ),
        ("triangle", 17, marker.fill, marker.stroke)
    );
    assert!(chart.series[1].marker.is_none());
    assert!(chart.series[2].marker.is_none());
    let chart = &mut sheet_mut(&mut doc).charts[0];
    chart.series[0].marker.as_mut().unwrap().fill = None;
    chart.series[0].marker.as_mut().unwrap().stroke = Some([32, 64, 96, 128]);
    chart.edits.series.entry(0).or_default().marker_fill = true;
    chart.edits.series.entry(0).or_default().marker_stroke = true;
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let chart = &sheet(&reopened).charts[0];
    let edited = chart.series[0].marker.as_ref().unwrap();
    assert_eq!(
        (
            edited.symbol.as_str(),
            edited.size,
            edited.fill,
            edited.stroke
        ),
        ("triangle", 17, None, Some([32, 64, 96, 128]))
    );
    assert!(chart.series[1].marker.is_none());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn disjoint_chart_printing_matches_individual_areas_and_refreshes_after_edits() {
    let mut doc = book("棒");
    sheet_mut(&mut doc).print.range = "A1:B20,D1:F20".into();
    sheet_mut(&mut doc).print.repeat_columns = "A:A".into();
    sheet_mut(&mut doc).print.repeat_rows = "1:1".into();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    let rasters = pages
        .iter()
        .map(|p| engine.raster(p, 1.))
        .collect::<Vec<_>>();
    for (index, area) in ["A1:B20", "D1:F20"].iter().enumerate() {
        let mut single = doc.clone();
        sheet_mut(&mut single).print.range = (*area).into();
        let separate = layout::pages(&single, &mut engine).unwrap();
        assert_eq!(separate.len(), 1);
        assert_eq!(engine.raster(&separate[0], 1.), rasters[index]);
    }
    sheet_mut(&mut doc).cells.get_mut("B2").unwrap().input = "100".into();
    doc.recalculate();
    let changed = layout::pages(&doc, &mut engine).unwrap();
    assert_ne!(engine.raster(&changed[0], 1.).2, rasters[0].2);
    assert_ne!(engine.raster(&changed[1], 1.).2, rasters[1].2);
}
fn book(kind: &str) -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    let s = &mut ss[0];
    s.name = "O'Brien 日本語".into();
    for (c, name) in [(2, "売上 🦀"), (3, "費用"), (4, "利益")] {
        s.cells.insert(
            address(1, c),
            Cell {
                input: name.into(),
                ..Default::default()
            },
        );
    }
    for (r, label) in [(2, "日本語"), (3, "中文"), (4, "한국어"), (5, "Tiếng Việt")] {
        s.cells.insert(
            address(r, 1),
            Cell {
                input: label.into(),
                ..Default::default()
            },
        );
    }
    for (c, values) in [
        (2, ["4", "8", "-3", "6"]),
        (3, ["1", "", "-1", "3"]),
        (4, ["3", "6", "-2", "3"]),
    ] {
        for (i, value) in values.iter().enumerate() {
            s.cells.insert(
                address(i as u32 + 2, c),
                Cell {
                    input: (*value).into(),
                    ..Default::default()
                },
            );
        }
    }
    let mut chart: Chart = serde_json::from_value(
        serde_json::json!({"kind":kind,"range":"A2:B5","title":"複数系列の比較"}),
    )
    .unwrap();
    chart.anchor = Some(DrawingAnchor::Absolute {
        x: 0.,
        y: 0.,
        width: 500.,
        height: 320.,
    });
    chart.series = (0..3)
        .map(|i| ChartSeries {
            data_labels: None,
            error_bars: None,
            x_error_bars: None,
            trendlines: Vec::new(),
            smooth: None,
            line_style: Default::default(),
            fill_gradient: None,
            fill_outline: None,
            marker: None,
            point_markers: Default::default(),
            point_gradients: Default::default(),
            negative_fill: None,
            point_outlines: Default::default(),
            point_fills: Default::default(),
            name: format!("系列{}", i + 1),
            name_cell: Some(address(1, i as u32 + 2)),
            range: Some(format!("A2:{}", address(5, i as u32 + 2))),
            color: COLORS[i],
        })
        .collect();
    s.charts.push(chart);
    d.recalculate();
    d
}
fn sheet(d: &Document) -> &Sheet {
    let Content::Sheets(ss) = &d.content else {
        panic!()
    };
    &ss[0]
}
fn sheet_mut(d: &mut Document) -> &mut Sheet {
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    &mut ss[0]
}
fn file(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("wxele-multiple-{}-{name}.xlsx", std::process::id()))
}
fn group(xml: &Element, kind: &str) -> Element {
    xml.child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child(if kind == "折れ線" {
            "lineChart"
        } else {
            "barChart"
        })
        .unwrap()
        .clone()
}

#[test]
fn series_names_colors_references_and_sparse_caches_roundtrip() {
    for (i, kind) in ["棒", "横棒", "折れ線"].iter().enumerate() {
        let path = file(&format!("roundtrip-{i}"));
        let mut d = book(kind);
        for _ in 0..2 {
            formats::save(&mut d, &path).unwrap();
            let chart = &sheet(&d).charts[0];
            assert_eq!(chart.series.len(), 3);
            assert_eq!(chart.series[0].name, "売上 🦀");
            assert!(chart.series_legend);
            for (i, series) in chart.series.iter().enumerate() {
                assert_eq!(series.color, COLORS[i]);
                assert_eq!(series.name_cell, Some(address(1, i as u32 + 2)));
            }
            let xml = Package::read(&path)
                .unwrap()
                .get(chart.source_part.as_ref().unwrap())
                .unwrap();
            let group = group(&xml, kind);
            let series = group
                .elements()
                .filter(|e| e.local() == "ser")
                .collect::<Vec<_>>();
            assert_eq!(series.len(), 3);
            let cache = series[1]
                .child("val")
                .unwrap()
                .child("numRef")
                .unwrap()
                .child("numCache")
                .unwrap();
            assert_eq!(cache.child("ptCount").unwrap().attr("val"), Some("4"));
            assert!(
                !cache
                    .elements()
                    .any(|e| e.local() == "pt" && e.attr("idx") == Some("1"))
            );
        }
        let mut recovery: Document =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        recovery.recalculate();
        let other = file(&format!("recovery-{i}"));
        formats::save(&mut recovery, &other).unwrap();
        assert_eq!(
            sheet(&recovery).charts[0].series,
            sheet(&d).charts[0].series
        );
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(other).unwrap();
    }
}

#[test]
fn grouped_bars_and_line_gaps_use_one_shared_value_scale() {
    for kind in ["棒", "横棒", "折れ線"] {
        let d = book(kind);
        let s = sheet(&d);
        let mut engine = TextEngine::default();
        let page = layout::chart_surface(s, &s.charts[0], &mut engine, 500., 320.);
        let opaque = page
            .draws
            .iter()
            .filter_map(|d| match d {
                Draw::Rect { x, y, w, h, color }
                    if *color == [200, 70, 70] || *color == [30, 150, 100] =>
                {
                    Some([*x, *y, *w, *h])
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let alpha = page
            .draws
            .iter()
            .filter(|d| {
                matches!(
                    d,
                    Draw::Path {
                        fill: Some([68, 114, 196, 128]),
                        ..
                    }
                )
            })
            .count();
        if kind == "折れ線" {
            assert_eq!(
                page.draws
                    .iter()
                    .filter(|d| matches!(
                        d,
                        Draw::Line {
                            color: [200, 70, 70],
                            width: 2.,
                            ..
                        }
                    ))
                    .count(),
                3
            );
            assert_eq!(page.draws.iter().filter(|d|matches!(d,Draw::Path{stroke:Some(stroke),..} if stroke.color==COLORS[1] && stroke.width == 2.)).count(),1);
        } else {
            assert_eq!(opaque.len(), 10); // 8 bars + 2 opaque legend swatches
            assert_eq!(alpha, 4); // 3 bars + translucent legend swatch
            let dimension = if kind == "横棒" { 2 } else { 3 };
            assert!((opaque[0][dimension] / opaque[4][dimension] - 4. / 3.).abs() < 0.001);
            if kind == "棒" {
                assert!(opaque[0][0] + opaque[0][2] <= opaque[4][0]);
            } else {
                assert!(opaque[0][1] + opaque[0][3] <= opaque[4][1]);
            }
        }
        let (_, _, rgba) = engine.raster(&page, 1.);
        assert!(rgba.chunks_exact(4).any(|p| p[..3] == [200, 70, 70]));
        assert!(
            page.draws
                .iter()
                .any(|d| matches!(d,Draw::Glyph(g) if g.unicode.contains('売')))
        );
    }
}

#[test]
fn editing_data_and_first_range_preserves_other_series_and_unknown_xml() {
    let path = file("preserve");
    let mut d = book("棒");
    formats::save(&mut d, &path).unwrap();
    let part = sheet(&d).charts[0].source_part.clone().unwrap();
    let mut p = Package::read(&path).unwrap();
    let mut xml = p.get(&part).unwrap();
    let series = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("barChart")
        .unwrap()
        .elements_mut()
        .filter(|e| e.local() == "ser")
        .nth(1)
        .unwrap();
    series.set("custom", "preserve-second");
    p.put(&part, &xml);
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    sheet_mut(&mut d).cells.get_mut("C2").unwrap().input = "55".into();
    sheet_mut(&mut d).cells.get_mut("B1").unwrap().input = "更新した売上".into();
    sheet_mut(&mut d).charts[0].range = "A3:B5".into();
    sheet_mut(&mut d).charts[0].edits.range = true;
    formats::save(&mut d, &path).unwrap();
    let chart = &sheet(&d).charts[0];
    assert_eq!(chart.series[0].range.as_deref(), Some("A3:B5"));
    assert_eq!(chart.series[1].range.as_deref(), Some("A2:C5"));
    assert_eq!(chart.series[0].name, "更新した売上");
    let xml = Package::read(&path).unwrap().get(&part).unwrap();
    let group = group(&xml, "棒");
    let series = group
        .elements()
        .filter(|e| e.local() == "ser")
        .nth(1)
        .unwrap();
    assert_eq!(series.attr("custom"), Some("preserve-second"));
    assert_eq!(
        series
            .child("val")
            .unwrap()
            .child("numRef")
            .unwrap()
            .child("numCache")
            .unwrap()
            .child("pt")
            .unwrap()
            .child("v")
            .unwrap()
            .text(),
        "55"
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn unsupported_groupings_or_foreign_references_are_not_reinterpreted_as_local_series() {
    let path = file("unsupported");
    let mut d = book("棒");
    formats::save(&mut d, &path).unwrap();
    let part = sheet(&d).charts[0].source_part.clone().unwrap();
    let mut p = Package::read(&path).unwrap();
    let mut xml = p.get(&part).unwrap();
    xml.child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("barChart")
        .unwrap()
        .child_mut("grouping")
        .unwrap()
        .set("val", "standard");
    p.put(&part, &xml);
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    assert!(sheet(&d).charts[0].series.iter().all(|s| s.range.is_none()));
    assert!(!d.warnings.is_empty());
    formats::save(&mut d, &path).unwrap();
    assert_eq!(
        group(&Package::read(&path).unwrap().get(&part).unwrap(), "棒")
            .child("grouping")
            .unwrap()
            .attr("val"),
        Some("standard")
    );
    let mut p = Package::read(&path).unwrap();
    let mut xml = p.get(&part).unwrap();
    let g = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("barChart")
        .unwrap();
    g.child_mut("grouping").unwrap().set("val", "clustered");
    g.child_mut("ser")
        .unwrap()
        .child_mut("val")
        .unwrap()
        .child_mut("numRef")
        .unwrap()
        .child_mut("f")
        .unwrap()
        .children = vec![wxele::formats::Node::Text("Other!$B$2:$B$5".into())];
    p.put(&part, &xml);
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    assert!(sheet(&d).charts[0].series[0].range.is_none());
    assert!(sheet(&d).charts[0].series[1].range.is_some());
    formats::save(&mut d, &path).unwrap();
    let g = group(&Package::read(&path).unwrap().get(&part).unwrap(), "棒");
    assert_eq!(
        g.child("ser")
            .unwrap()
            .child("val")
            .unwrap()
            .child("numRef")
            .unwrap()
            .child("f")
            .unwrap()
            .text(),
        "Other!$B$2:$B$5"
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn linked_series_names_and_missing_cells_update_before_saving() {
    let mut d = book("折れ線");
    sheet_mut(&mut d).cells.get_mut("B1").unwrap().input = "新しい系列名".into();
    d.recalculate();
    let s = sheet(&d);
    let page = layout::chart_surface(s, &s.charts[0], &mut TextEngine::default(), 500., 320.);
    assert!(
        page.draws
            .iter()
            .any(|d| matches!(d,Draw::Glyph(g) if g.unicode.contains('新')))
    );
    assert!(
        !page
            .draws
            .iter()
            .any(|d| matches!(d,Draw::Glyph(g) if g.unicode.contains('売')))
    );
    let before = page
        .draws
        .iter()
        .filter(|d| matches!(d,Draw::Path{stroke:Some(stroke),..} if stroke.color==COLORS[1] && stroke.width == 2.))
        .count();
    sheet_mut(&mut d).cells.get_mut("C3").unwrap().input = "2".into();
    d.recalculate();
    let s = sheet(&d);
    let page = layout::chart_surface(s, &s.charts[0], &mut TextEngine::default(), 500., 320.);
    let after = page
        .draws
        .iter()
        .filter(|d| matches!(d,Draw::Path{stroke:Some(stroke),..} if stroke.color==COLORS[1] && stroke.width == 2.))
        .count();
    assert_eq!((before, after), (1, 3));
}

#[test]
fn individual_series_edits_preserve_siblings_and_unedited_source_properties() {
    for kind in ["棒", "横棒", "折れ線"] {
        let path = file(&format!("individual-{kind}"));
        let mut d = book(kind);
        formats::save(&mut d, &path).unwrap();
        let part = sheet(&d).charts[0].source_part.clone().unwrap();
        let mut p = Package::read(&path).unwrap();
        let mut xml = p.get(&part).unwrap();
        let g = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut(if kind == "折れ線" {
                "lineChart"
            } else {
                "barChart"
            })
            .unwrap();
        let second = g
            .elements_mut()
            .filter(|e| e.local() == "ser")
            .nth(1)
            .unwrap();
        second.set("custom", "second-source");
        second
            .child_mut("tx")
            .unwrap()
            .set("custom", "keep-title-wrapper");
        let sp = second.child_mut("spPr").unwrap();
        sp.set("custom", "keep-shape-wrapper");
        if kind == "折れ線" {
            let ln = sp.child_mut("ln").unwrap();
            ln.set("w", "12345");
            ln.push(Element::new("a:prstDash").with("val", "dash"));
        }
        p.put(&part, &xml);
        p.write(&path).unwrap();
        let mut d = formats::open(&path).unwrap();
        let original = group(&Package::read(&path).unwrap().get(&part).unwrap(), kind);
        let old_series = original
            .elements()
            .filter(|e| e.local() == "ser")
            .cloned()
            .collect::<Vec<_>>();
        let chart = &mut sheet_mut(&mut d).charts[0];
        chart.series[1].name = "変更した系列 🦀".into();
        chart.series[1].name_cell = None;
        chart.edits.series.insert(
            1,
            ChartSeriesEdits {
                name: true,
                ..Default::default()
            },
        );
        formats::save(&mut d, &path).unwrap();
        assert_eq!(sheet(&d).charts[0].series[1].name, "変更した系列 🦀");
        assert_eq!(sheet(&d).charts[0].series[1].name_cell, None);
        let updated = group(&Package::read(&path).unwrap().get(&part).unwrap(), kind);
        let series = updated
            .elements()
            .filter(|e| e.local() == "ser")
            .collect::<Vec<_>>();
        for i in [0, 2] {
            assert_eq!(series[i].bytes(), old_series[i].bytes());
        }
        assert_eq!(
            series[1].child("spPr").map(Element::bytes),
            old_series[1].child("spPr").map(Element::bytes)
        );
        assert_eq!(
            series[1].child("cat").map(Element::bytes),
            old_series[1].child("cat").map(Element::bytes)
        );
        assert_eq!(
            series[1].child("val").map(Element::bytes),
            old_series[1].child("val").map(Element::bytes)
        );
        assert_eq!(
            series[1].child("tx").unwrap().attr("custom"),
            Some("keep-title-wrapper")
        );
        let chart = &mut sheet_mut(&mut d).charts[0];
        chart.series[1].range = Some("A3:C5".into());
        chart.series[1].color = [100, 30, 220, 77];
        chart.edits.series.insert(
            1,
            ChartSeriesEdits {
                range: true,
                color: true,
                ..Default::default()
            },
        );
        formats::save(&mut d, &path).unwrap();
        let chart = &sheet(&d).charts[0];
        assert_eq!(chart.series[1].range.as_deref(), Some("A3:C5"));
        assert_eq!(chart.series[1].color, [100, 30, 220, 77]);
        assert_eq!(chart.series[1].name, "変更した系列 🦀");
        let updated = group(&Package::read(&path).unwrap().get(&part).unwrap(), kind);
        let series = updated
            .elements()
            .filter(|e| e.local() == "ser")
            .collect::<Vec<_>>();
        for i in [0, 2] {
            assert_eq!(series[i].bytes(), old_series[i].bytes());
        }
        assert_eq!(series[1].attr("custom"), Some("second-source"));
        let sp = series[1].child("spPr").unwrap();
        assert_eq!(sp.attr("custom"), Some("keep-shape-wrapper"));
        if kind == "折れ線" {
            let ln = sp.child("ln").unwrap();
            assert_eq!(ln.attr("w"), Some("12345"));
            assert_eq!(ln.child("prstDash").unwrap().attr("val"), Some("dash"));
        }
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn series_structure_moves_original_xml_and_assigns_unique_ids_to_additions() {
    for kind in ["棒", "横棒", "折れ線"] {
        let path = file(&format!("structure-{kind}"));
        let mut d = book(kind);
        formats::save(&mut d, &path).unwrap();
        let part = sheet(&d).charts[0].source_part.clone().unwrap();
        let mut p = Package::read(&path).unwrap();
        let mut xml = p.get(&part).unwrap();
        let root = xml.child_mut("chart").unwrap();
        let g = root
            .child_mut("plotArea")
            .unwrap()
            .child_mut(if kind == "折れ線" {
                "lineChart"
            } else {
                "barChart"
            })
            .unwrap();
        for (i, ser) in g.elements_mut().filter(|e| e.local() == "ser").enumerate() {
            ser.child_mut("idx")
                .unwrap()
                .set("val", &((i + 1) * 10).to_string());
            ser.set("source", &format!("original-{i}"));
            let mut ext = Element::new("c:extLst");
            ext.push(Element::new("c:ext").with("uri", &format!("unknown-{i}")));
            ser.push(ext);
        }
        let legend = root.child_mut("legend").unwrap();
        for id in [20, 30] {
            let mut entry = Element::new("c:legendEntry").with("custom", &format!("entry-{id}"));
            entry.push(Element::new("c:idx").with("val", &id.to_string()));
            entry.push(Element::new("c:delete").with("val", "1"));
            legend.push(entry);
        }
        p.put(&part, &xml);
        p.write(&path).unwrap();
        let original = group(&xml, kind)
            .elements()
            .filter(|e| e.local() == "ser")
            .cloned()
            .collect::<Vec<_>>();
        let mut d = formats::open(&path).unwrap();
        let c = &mut sheet_mut(&mut d).charts[0];
        let mut added = c.series[1].clone();
        added.name_cell = None;
        added.name = "追加した系列 🦀".into();
        added.color = [40, 80, 210, 180];
        c.series = vec![c.series[2].clone(), c.series[0].clone(), added];
        c.range = c.series[0].range.clone().unwrap();
        c.edits.series_order = Some(vec![Some(2), Some(0), None]);
        let mut recovery: Document =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(
            sheet(&recovery).charts[0].edits.series_order,
            Some(vec![Some(2), Some(0), None])
        );
        let recovered_path = file(&format!("structure-recovery-{kind}"));
        formats::save(&mut recovery, &recovered_path).unwrap();
        assert_eq!(
            sheet(&recovery).charts[0].series,
            sheet(&d).charts[0].series
        );
        std::fs::remove_file(recovered_path).unwrap();
        formats::save(&mut d, &path).unwrap();
        for _ in 0..2 {
            let xml = Package::read(&path).unwrap().get(&part).unwrap();
            let g = group(&xml, kind);
            let series = g
                .elements()
                .filter(|e| e.local() == "ser")
                .collect::<Vec<_>>();
            for (index, origin) in [(0, 2), (1, 0)] {
                let mut expected = original[origin].clone();
                expected
                    .child_mut("order")
                    .unwrap()
                    .set("val", &index.to_string());
                assert_eq!(series[index].bytes(), expected.bytes());
            }
            assert_eq!(series[2].attr("source"), None);
            assert_eq!(series[2].child("idx").unwrap().attr("val"), Some("0"));
            assert_eq!(series[2].child("order").unwrap().attr("val"), Some("2"));
            let entries = xml
                .child("chart")
                .unwrap()
                .child("legend")
                .unwrap()
                .elements()
                .filter(|e| e.local() == "legendEntry")
                .collect::<Vec<_>>();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].attr("custom"), Some("entry-30"));
            assert_eq!(sheet(&d).charts[0].series[2].name, "追加した系列 🦀");
            assert_eq!(sheet(&d).charts[0].series[2].color, [40, 80, 210, 180]);
            formats::save(&mut d, &path).unwrap();
        }
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn invalid_structure_is_rejected_before_overwriting_the_source() {
    let path = file("invalid-structure");
    let mut d = book("棒");
    formats::save(&mut d, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    for order in [
        vec![],
        vec![Some(0), Some(0), Some(2)],
        vec![Some(0), Some(1), Some(50)],
        vec![Some(0)],
    ] {
        let mut attempt = d.clone();
        sheet_mut(&mut attempt).charts[0].edits.series_order = Some(order);
        assert!(formats::save(&mut attempt, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
    let part = sheet(&d).charts[0].source_part.clone().unwrap();
    let mut p = Package::read(&path).unwrap();
    let mut xml = p.get(&part).unwrap();
    let plot = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    let mut extra = plot.child("barChart").unwrap().clone();
    extra.name = "c:lineChart".into();
    plot.push(extra);
    p.put(&part, &xml);
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    sheet_mut(&mut d).charts[0].edits.series_order = Some(vec![Some(2), Some(1), Some(0)]);
    assert!(formats::save(&mut d, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn stacked_groupings_roundtrip_and_preserve_source_attributes() {
    for kind in ["棒", "横棒"] {
        let path = file(&format!("stacked-{kind}"));
        let mut d = book(kind);
        formats::save(&mut d, &path).unwrap();
        let part = sheet(&d).charts[0].source_part.clone().unwrap();
        let mut p = Package::read(&path).unwrap();
        let mut xml = p.get(&part).unwrap();
        let g = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut("barChart")
            .unwrap();
        g.set("custom", "group-source");
        g.child_mut("grouping")
            .unwrap()
            .set("custom", "grouping-source");
        g.child_mut("overlap")
            .unwrap()
            .set("custom", "overlap-source");
        p.put(&part, &xml);
        p.write(&path).unwrap();
        let mut d = formats::open(&path).unwrap();
        for grouping in [
            BarGrouping::Stacked,
            BarGrouping::PercentStacked,
            BarGrouping::Clustered,
        ] {
            let c = &mut sheet_mut(&mut d).charts[0];
            c.grouping = grouping;
            c.edits.grouping = true;
            for _ in 0..2 {
                formats::save(&mut d, &path).unwrap();
                let c = &sheet(&d).charts[0];
                assert_eq!(c.grouping, grouping);
                assert!(!c.edits.grouping);
                assert!(c.series.iter().all(|s| s.range.is_some()));
                let g = group(&Package::read(&path).unwrap().get(&part).unwrap(), kind);
                assert_eq!(g.attr("custom"), Some("group-source"));
                assert_eq!(
                    g.child("grouping").unwrap().attr("val"),
                    Some(grouping.xml())
                );
                assert_eq!(
                    g.child("grouping").unwrap().attr("custom"),
                    Some("grouping-source")
                );
                assert_eq!(
                    g.child("overlap").unwrap().attr("custom"),
                    Some("overlap-source")
                );
                assert_eq!(
                    g.child("overlap").unwrap().attr("val"),
                    Some(if grouping == BarGrouping::Clustered {
                        "0"
                    } else {
                        "100"
                    })
                );
            }
            let mut recovery: Document =
                serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
            let other = file(&format!("stacked-recovery-{kind}"));
            formats::save(&mut recovery, &other).unwrap();
            assert_eq!(sheet(&recovery).charts[0].grouping, grouping);
            std::fs::remove_file(other).unwrap();
        }
        std::fs::remove_file(path).unwrap();
    }
}

fn series_rects(page: &layout::Page, index: usize) -> Vec<[f32; 4]> {
    page.draws
        .iter()
        .filter_map(|d| match d {
            Draw::Rect { x, y, w, h, color }
                if *color == COLORS[index][..3] && !(*w == 8. && *h == 8.) =>
            {
                Some([*x, *y, *w, *h])
            }
            _ => None,
        })
        .collect()
}
fn opaque_chart(d: &mut Document, grouping: BarGrouping) {
    let c = &mut sheet_mut(d).charts[0];
    c.grouping = grouping;
    for s in &mut c.series {
        s.color[3] = 255;
    }
}
#[test]
fn stacked_bars_share_category_slots_and_accumulate_by_sign_or_absolute_percent() {
    for kind in ["棒", "横棒"] {
        for grouping in [BarGrouping::Stacked, BarGrouping::PercentStacked] {
            for reversed in [false, true] {
                let mut d = book(kind);
                opaque_chart(&mut d, grouping);
                sheet_mut(&mut d).charts[0].axes = ChartAxes {
                    category_reversed: reversed,
                    value_reversed: reversed,
                };
                let s = sheet(&d);
                let mut engine = TextEngine::default();
                let page = layout::chart_surface(s, &s.charts[0], &mut engine, 500., 320.);
                let [red, blue, green] = [0, 1, 2].map(|i| series_rects(&page, i));
                assert_eq!(red.len(), 4);
                assert_eq!(blue.len(), 3);
                assert_eq!(green.len(), 4);
                let (slot, size, position) = if kind == "棒" { (0, 3, 1) } else { (1, 2, 0) };
                assert!((red[0][slot] - blue[0][slot]).abs() < 0.001);
                assert!((red[0][slot] - green[0][slot]).abs() < 0.001);
                assert!((red[0][size] / blue[0][size] - 4.).abs() < 0.001);
                assert!((green[0][size] / blue[0][size] - 3.).abs() < 0.001);
                let direction = if kind == "棒" { !reversed } else { reversed };
                if direction {
                    assert!((red[0][position] - (blue[0][position] + blue[0][size])).abs() < 0.001);
                    assert!(
                        (blue[0][position] - (green[0][position] + green[0][size])).abs() < 0.001
                    );
                } else {
                    assert!((red[0][position] + red[0][size] - blue[0][position]).abs() < 0.001);
                    assert!((blue[0][position] + blue[0][size] - green[0][position]).abs() < 0.001);
                }
                let ratio = red[0][size] / red[1][size];
                let expected = if grouping == BarGrouping::PercentStacked {
                    0.875
                } else {
                    0.5
                };
                assert!((ratio - expected).abs() < 0.001);
                if grouping == BarGrouping::PercentStacked {
                    assert!((red[0][size] - red[2][size]).abs() < 0.001);
                }
                let (_, _, pixels) = engine.raster(&page, 1.);
                for color in COLORS {
                    assert!(pixels.chunks_exact(4).any(|p| p[..3] == color[..3]));
                }
            }
        }
    }
}
#[test]
fn stacked_ranges_clip_segments_and_percent_normalization_handles_extreme_numbers() {
    for kind in ["棒", "横棒"] {
        let mut d = book(kind);
        opaque_chart(&mut d, BarGrouping::Stacked);
        sheet_mut(&mut d).charts[0].scale = ChartScale {
            minimum: Some(2.),
            maximum: Some(6.),
            log_base: None,
        };
        let s = sheet(&d);
        let page = layout::chart_surface(s, &s.charts[0], &mut TextEngine::default(), 500., 320.);
        let size = if kind == "棒" { 3 } else { 2 };
        let red = series_rects(&page, 0);
        let blue = series_rects(&page, 1);
        let green = series_rects(&page, 2);
        assert!((red[0][size] / blue[0][size] - 2.).abs() < 0.001);
        assert!((green[0][size] / blue[0][size] - 1.).abs() < 0.001);
        let s = sheet_mut(&mut d);
        for col in 2..=4 {
            s.cells.get_mut(&address(2, col)).unwrap().input = f64::MAX.to_string();
        }
        s.charts[0].scale = ChartScale::default();
        s.charts[0].grouping = BarGrouping::PercentStacked;
        d.recalculate();
        let s = sheet(&d);
        let page = layout::chart_surface(s, &s.charts[0], &mut TextEngine::default(), 500., 320.);
        for i in 0..3 {
            let bars = series_rects(&page, i);
            assert!(bars[0].iter().all(|n| n.is_finite()));
        }
        let red = series_rects(&page, 0);
        let green = series_rects(&page, 2);
        assert!((red[0][size] - green[0][size]).abs() < 0.001);
        sheet_mut(&mut d).charts[0].grouping = BarGrouping::Stacked;
        let s = sheet(&d);
        let page = layout::chart_surface(s, &s.charts[0], &mut TextEngine::default(), 500., 320.);
        assert!(series_rects(&page, 0).is_empty());
        assert!(
            page.draws
                .iter()
                .any(|d| matches!(d,Draw::Glyph(g) if g.unicode.contains('超')))
        );
    }
}

#[test]
fn bar_spacing_uses_bar_width_units_and_respects_overlap_for_both_directions() {
    for kind in ["棒", "横棒"] {
        for grouping in [BarGrouping::Clustered, BarGrouping::Stacked] {
            for gap in [0, 150, 500] {
                for overlap in [-100, 0, 50, 100] {
                    let mut d = book(kind);
                    opaque_chart(&mut d, grouping);
                    sheet_mut(&mut d).charts[0].bar_layout = BarLayout {
                        gap_width: gap,
                        overlap: Some(overlap),
                    };
                    let s = sheet(&d);
                    let page = layout::chart_surface(
                        s,
                        &s.charts[0],
                        &mut TextEngine::default(),
                        500.,
                        320.,
                    );
                    let [red, blue, green] = [0, 1, 2].map(|i| series_rects(&page, i));
                    let (position, size) = if kind == "棒" { (0, 2) } else { (1, 3) };
                    let width = red[0][size];
                    let step = (red[1][position] - red[0][position]).abs();
                    assert!(width > 0.);
                    assert!((blue[0][size] - width).abs() < 0.001);
                    let separation = 1. - overlap as f32 / 100.;
                    assert!(
                        ((blue[0][position] - red[0][position]) / width - separation).abs() < 0.001
                    );
                    let cluster = green[0][position] + green[0][size] - red[0][position];
                    assert!(((step - cluster) / width - gap as f32 / 100.).abs() < 0.002);
                }
            }
        }
    }
}

#[test]
fn bar_spacing_roundtrips_and_preserves_attributes_and_unedited_series() {
    for kind in ["棒", "横棒"] {
        let path = file(&format!("spacing-{kind}"));
        let mut d = book(kind);
        formats::save(&mut d, &path).unwrap();
        let part = sheet(&d).charts[0].source_part.clone().unwrap();
        let mut p = Package::read(&path).unwrap();
        let mut xml = p.get(&part).unwrap();
        let g = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut("barChart")
            .unwrap();
        g.child_mut("gapWidth").unwrap().set("custom", "gap-source");
        g.child_mut("overlap")
            .unwrap()
            .set("custom", "overlap-source");
        g.child_mut("gapWidth").unwrap().set("val", "75%");
        g.child_mut("overlap").unwrap().set("val", "-25%");
        p.put(&part, &xml);
        p.write(&path).unwrap();
        let mut d = formats::open(&path).unwrap();
        assert_eq!(
            sheet(&d).charts[0].bar_layout,
            BarLayout {
                gap_width: 75,
                overlap: Some(-25)
            }
        );
        let original = group(&xml, kind)
            .elements()
            .filter(|e| e.local() == "ser")
            .map(Element::bytes)
            .collect::<Vec<_>>();
        for (gap, overlap) in [(0, -100), (500, 100), (150, 0)] {
            let c = &mut sheet_mut(&mut d).charts[0];
            c.bar_layout = BarLayout {
                gap_width: gap,
                overlap: Some(overlap),
            };
            c.edits.bar_layout = true;
            for _ in 0..2 {
                formats::save(&mut d, &path).unwrap();
                assert_eq!(
                    sheet(&d).charts[0].bar_layout,
                    BarLayout {
                        gap_width: gap,
                        overlap: Some(overlap)
                    }
                );
                let g = group(&Package::read(&path).unwrap().get(&part).unwrap(), kind);
                assert_eq!(
                    g.child("gapWidth").unwrap().attr("custom"),
                    Some("gap-source")
                );
                assert_eq!(
                    g.child("overlap").unwrap().attr("custom"),
                    Some("overlap-source")
                );
                assert_eq!(
                    g.elements()
                        .filter(|e| e.local() == "ser")
                        .map(Element::bytes)
                        .collect::<Vec<_>>(),
                    original
                );
            }
        }
        let bytes = std::fs::read(&path).unwrap();
        for settings in [
            BarLayout {
                gap_width: 501,
                overlap: None,
            },
            BarLayout {
                gap_width: 100,
                overlap: Some(-101),
            },
            BarLayout {
                gap_width: 100,
                overlap: Some(101),
            },
        ] {
            let mut attempt = d.clone();
            let c = &mut sheet_mut(&mut attempt).charts[0];
            c.bar_layout = settings;
            c.edits.bar_layout = true;
            assert!(formats::save(&mut attempt, &path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
        let mut recovery: Document =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        let other = file(&format!("spacing-recovery-{kind}"));
        formats::save(&mut recovery, &other).unwrap();
        assert_eq!(
            sheet(&recovery).charts[0].bar_layout,
            sheet(&d).charts[0].bar_layout
        );
        std::fs::remove_file(other).unwrap();
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn hidden_legends_restore_original_xml_and_keep_visibility_in_recovery() {
    for kind in ["棒", "横棒", "折れ線", "円", "ドーナツ"] {
        let path = file(&format!("legend-{kind}"));
        let mut d = book(kind);
        formats::save(&mut d, &path).unwrap();
        let part = sheet(&d).charts[0].source_part.clone().unwrap();
        let mut p = Package::read(&path).unwrap();
        let mut xml = p.get(&part).unwrap();
        let legend = xml.child_mut("chart").unwrap().child_mut("legend").unwrap();
        legend.set("custom", "preserve-legend");
        legend.child_mut("legendPos").unwrap().set("val", "r");
        legend
            .child_mut("layout")
            .unwrap()
            .set("custom", "preserve-layout");
        legend.child_mut("overlay").unwrap().set("val", "1");
        let original = legend.bytes();
        p.put(&part, &xml);
        p.write(&path).unwrap();
        let mut d = formats::open(&path).unwrap();
        sheet_mut(&mut d).charts[0].series_legend = false;
        sheet_mut(&mut d).charts[0].edits.legend = true;
        for _ in 0..2 {
            formats::save(&mut d, &path).unwrap();
            assert!(!sheet(&d).charts[0].series_legend);
            let xml = Package::read(&path).unwrap().get(&part).unwrap();
            assert!(xml.child("chart").unwrap().child("legend").is_none());
            let stored = xml
                .child("extLst")
                .unwrap()
                .elements()
                .find(|e| e.attr("uri") == Some("urn:wxele:hidden-legend:1"))
                .unwrap()
                .child("hiddenLegend")
                .unwrap()
                .child("legend")
                .unwrap();
            assert_eq!(xml_content(&stored.bytes()), xml_content(&original));
        }
        let mut recovery: Document =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        let other = file(&format!("legend-recovery-{kind}"));
        formats::save(&mut recovery, &other).unwrap();
        assert!(!sheet(&recovery).charts[0].series_legend);
        std::fs::remove_file(other).unwrap();
        sheet_mut(&mut d).charts[0].series_legend = true;
        sheet_mut(&mut d).charts[0].edits.legend = true;
        for _ in 0..2 {
            formats::save(&mut d, &path).unwrap();
            assert!(sheet(&d).charts[0].series_legend);
            let xml = Package::read(&path).unwrap().get(&part).unwrap();
            assert_eq!(
                xml_content(&xml.child("chart").unwrap().child("legend").unwrap().bytes()),
                xml_content(&original)
            );
            assert!(
                !xml.child("extLst")
                    .unwrap()
                    .elements()
                    .any(|e| e.attr("uri") == Some("urn:wxele:hidden-legend:1"))
            );
        }
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn legend_visibility_controls_single_series_pies_and_the_space_available_for_data() {
    for kind in ["棒", "横棒", "折れ線", "円", "ドーナツ"] {
        let mut d = book(kind);
        sheet_mut(&mut d).charts[0].title = "Legend visibility".into();
        sheet_mut(&mut d).charts[0].series.clear();
        let s = sheet(&d);
        let mut engine = TextEngine::default();
        let visible = layout::chart_surface(s, &s.charts[0], &mut engine, 300., 320.);
        sheet_mut(&mut d).charts[0].series_legend = false;
        let s = sheet(&d);
        let hidden = layout::chart_surface(s, &s.charts[0], &mut engine, 300., 320.);
        let marker = if matches!(kind, "円" | "ドーナツ") {
            '日'
        } else {
            '系'
        };
        assert!(
            visible
                .draws
                .iter()
                .any(|d| matches!(d,Draw::Glyph(g) if g.unicode.contains(marker)))
        );
        assert!(
            !hidden
                .draws
                .iter()
                .any(|d| matches!(d,Draw::Glyph(g) if g.unicode.contains(marker)))
        );
        let (_, _, pixels) = engine.raster(&visible, 1.);
        let (_, _, other) = engine.raster(&hidden, 1.);
        assert_ne!(pixels, other);
    }
}

#[test]
fn pie_legend_entry_is_hidden_without_removing_the_printed_slice() {
    for kind in ["円", "ドーナツ"] {
        let path = file(&format!("pie-hidden-entry-{kind}"));
        let mut doc = book(kind);
        let chart = &mut sheet_mut(&mut doc).charts[0];
        chart.series.clear();
        chart.pie.point_colors.insert(0, [189, 43, 127, 255]);
        formats::save(&mut doc, &path).unwrap();
        let part = sheet(&doc).charts[0].source_part.clone().unwrap();
        let mut package = Package::read(&path).unwrap();
        let mut xml = package.get(&part).unwrap();
        let legend = xml.child_mut("chart").unwrap().child_mut("legend").unwrap();
        let mut entry = legend.new_child("legendEntry");
        entry.push(entry.new_child("idx").with("val", "0"));
        entry.push(entry.new_child("delete").with("val", "1"));
        legend.children.insert(1, formats::Node::Element(entry));
        package.put(&part, &xml);
        package.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        let pages = layout::pages_for(
            &doc,
            &mut TextEngine::default(),
            layout::PrintScope::Chart { sheet: 0, chart: 0 },
        )
        .unwrap();
        let text: String = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(!text.contains("日本語"), "{kind}: {text}");
        assert!(text.contains("中文"), "{kind}: {text}");
        assert!(
            pages[0].draws.iter().any(|draw| matches!(
                draw,
                Draw::Path {
                    fill: Some([189, 43, 127, 255]),
                    ..
                }
            )),
            "{kind}"
        );
        let mut doc = doc;
        sheet_mut(&mut doc).charts[0]
            .edits
            .legend_points_hidden
            .insert(0, false);
        formats::save(&mut doc, &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        let pages = layout::pages_for(
            &reopened,
            &mut TextEngine::default(),
            layout::PrintScope::Chart { sheet: 0, chart: 0 },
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
        assert!(labels.contains("日本語"), "{kind}: {labels}");
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn series_legend_visibility_edits_survive_save_and_reopen() {
    let path = file("legend-visibility-edit");
    let mut doc = book("棒");
    for visible in [false, true] {
        sheet_mut(&mut doc).charts[0]
            .edits
            .series
            .entry(1)
            .or_default()
            .legend_hidden = Some(!visible);
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let source = sheet(&doc);
        let page = layout::chart_surface(
            source,
            &source.charts[0],
            &mut TextEngine::default(),
            500.,
            320.,
        );
        let labels: String = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(labels.contains("費用"), visible);
        if !visible {
            let part = source.charts[0].source_part.as_ref().unwrap();
            let mut package = Package::read(&path).unwrap();
            let mut xml = package.get(part).unwrap();
            let legend = xml.child_mut("chart").unwrap().child_mut("legend").unwrap();
            let entry = legend.child_mut("legendEntry").unwrap();
            entry.set("custom", "keep");
            let duplicate = entry.clone();
            legend.children.insert(1, formats::Node::Element(duplicate));
            package.put(part, &xml);
            package.write(&path).unwrap();
            doc = formats::open(&path).unwrap();
        } else {
            let part = source.charts[0].source_part.as_ref().unwrap();
            let xml = Package::read(&path).unwrap().get(part).unwrap();
            let legend = xml.child("chart").unwrap().child("legend").unwrap();
            assert_eq!(
                legend
                    .elements()
                    .filter(|entry| entry.attr("custom") == Some("keep"))
                    .count(),
                2
            );
        }
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn deleted_legend_entry_hides_the_label_but_preserves_its_series() {
    let path = file("legend-entry-delete");
    let mut doc = book("棒");
    formats::save(&mut doc, &path).unwrap();
    let part = sheet(&doc).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut xml = package.get(&part).unwrap();
    let legend = xml.child_mut("chart").unwrap().child_mut("legend").unwrap();
    let mut entry = legend.new_child("legendEntry");
    entry.push(entry.new_child("idx").with("val", "1"));
    entry.push(entry.new_child("delete").with("val", " true "));
    legend.children.insert(1, formats::Node::Element(entry));
    package.put(&part, &xml);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let chart = &mut sheet_mut(&mut doc).charts[0];
    chart.series.swap(0, 1);
    chart.edits.series_order = Some(vec![Some(1), Some(0), Some(2)]);
    let source = sheet(&doc);
    let page = layout::chart_surface(
        source,
        &source.charts[0],
        &mut TextEngine::default(),
        500.,
        320.,
    );
    let labels: String = page
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(!labels.contains("費用"));
    assert!(labels.contains("利益"));
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let sheet = sheet(&doc);
    let page = layout::chart_surface(
        sheet,
        &sheet.charts[0],
        &mut TextEngine::default(),
        500.,
        320.,
    );
    let labels: String = page
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(!labels.contains("費用"));
    assert!(labels.contains("利益"));
    assert!(page.draws.iter().any(|draw| matches!(draw,
        Draw::Path { fill: Some(color), .. } if *color == COLORS[1]
    )));
    let mut doc = doc;
    for visible in [false, true] {
        let chart = &mut sheet_mut(&mut doc).charts[0];
        chart.series_legend = visible;
        chart.edits.legend = true;
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let source = self::sheet(&doc);
        let page = layout::chart_surface(
            source,
            &source.charts[0],
            &mut TextEngine::default(),
            500.,
            320.,
        );
        let labels: String = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(!labels.contains("費用"));
        assert_eq!(labels.contains("利益"), visible);
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn deleting_a_series_also_prunes_its_hidden_legend_entry() {
    let path = file("hidden-legend-delete");
    let mut d = book("棒");
    formats::save(&mut d, &path).unwrap();
    let part = sheet(&d).charts[0].source_part.clone().unwrap();
    let mut p = Package::read(&path).unwrap();
    let mut xml = p.get(&part).unwrap();
    let legend = xml.child_mut("chart").unwrap().child_mut("legend").unwrap();
    let mut entry = Element::new("c:legendEntry").with("custom", "removed-series");
    entry.push(Element::new("c:idx").with("val", " 01 "));
    legend.children.insert(1, formats::Node::Element(entry));
    p.put(&part, &xml);
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    sheet_mut(&mut d).charts[0].series_legend = false;
    sheet_mut(&mut d).charts[0].edits.legend = true;
    formats::save(&mut d, &path).unwrap();
    let c = &mut sheet_mut(&mut d).charts[0];
    c.series.remove(1);
    c.edits.series_order = Some(vec![Some(0), Some(2)]);
    formats::save(&mut d, &path).unwrap();
    let c = &mut sheet_mut(&mut d).charts[0];
    c.series_legend = true;
    c.edits.legend = true;
    formats::save(&mut d, &path).unwrap();
    let xml = Package::read(&path).unwrap().get(&part).unwrap();
    assert!(
        xml.child("chart")
            .unwrap()
            .child("legend")
            .unwrap()
            .child("legendEntry")
            .is_none()
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn legend_positions_and_overlay_roundtrip_while_hidden_and_recover_without_a_package() {
    for kind in ["棒", "横棒", "折れ線", "円", "ドーナツ"] {
        let path = file(&format!("legend-position-{kind}"));
        let mut d = book(kind);
        formats::save(&mut d, &path).unwrap();
        let part = sheet(&d).charts[0].source_part.clone().unwrap();
        let mut p = Package::read(&path).unwrap();
        let mut xml = p.get(&part).unwrap();
        let l = xml.child_mut("chart").unwrap().child_mut("legend").unwrap();
        l.child_mut("legendPos")
            .unwrap()
            .set("custom", "keep-position");
        l.child_mut("overlay")
            .unwrap()
            .set("custom", "keep-overlay");
        l.child_mut("overlay")
            .unwrap()
            .attrs
            .retain(|(key, _)| key != "val");
        l.child_mut("layout").unwrap().set("custom", "keep-layout");
        let mut manual = Element::new("c:manualLayout");
        for (name, value) in [
            ("xMode", "edge"),
            ("yMode", "edge"),
            ("wMode", "factor"),
            ("hMode", "factor"),
            ("x", "0.625"),
            ("y", "0.25"),
            ("w", "0.25"),
            ("h", "0.25"),
        ] {
            manual.push(Element::new(&format!("c:{name}")).with("val", value));
        }
        l.child_mut("layout").unwrap().push(manual);
        let mut paint = Element::new("c:spPr").with(
            "xmlns:a",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
        );
        let mut fill = Element::new("a:solidFill");
        let mut color = Element::new("a:srgbClr").with("val", "336699");
        color.push(Element::new("a:alpha").with("val", "50000"));
        fill.push(color);
        paint.push(fill);
        let mut outline = Element::new("a:ln").with("w", "25400");
        let mut fill = Element::new("a:solidFill");
        fill.push(Element::new("a:srgbClr").with("val", "FF6600"));
        outline.push(fill);
        outline.push(Element::new("a:prstDash").with("val", "dash"));
        paint.push(outline);
        l.push(paint);
        p.put(&part, &xml);
        p.write(&path).unwrap();
        let mut d = formats::open(&path).unwrap();
        assert!(sheet(&d).charts[0].legend_overlay);
        let legend = xml.child_mut("chart").unwrap().child_mut("legend").unwrap();
        legend.child_mut("legendPos").unwrap().set("val", " l ");
        legend.child_mut("overlay").unwrap().set("val", " false ");
        p.put(&part, &xml);
        p.write(&path).unwrap();
        d = formats::open(&path).unwrap();
        assert_eq!(sheet(&d).charts[0].legend_position, LegendPosition::Left);
        assert!(!sheet(&d).charts[0].legend_overlay);
        let legend = xml.child_mut("chart").unwrap().child_mut("legend").unwrap();
        legend.child_mut("overlay").unwrap().set("val", " true ");
        p.put(&part, &xml);
        p.write(&path).unwrap();
        d = formats::open(&path).unwrap();
        assert!(sheet(&d).charts[0].legend_overlay);
        let assert_manual_frame = |document: &Document| {
            let sheet = sheet(document);
            let page = layout::chart_surface(
                sheet,
                &sheet.charts[0],
                &mut TextEngine::default(),
                400.,
                240.,
            );
            assert!(
                page.draws.iter().any(|draw| matches!(draw,
                    Draw::Clip { x, y, w, h } if (*x, *y, *w, *h) == (250., 60., 100., 60.)
                )),
                "{kind}"
            );
            assert!(page.draws.iter().any(|draw| matches!(draw,
                Draw::Path { fill: Some([51, 102, 153, 128]), stroke: Some(stroke), .. }
                    if stroke.color == [255, 102, 0, 255] && stroke.width == 2. && !stroke.dash.is_empty()
            )), "{kind}");
        };
        assert_manual_frame(&d);
        formats::save(&mut d, &path).unwrap();
        assert_manual_frame(&formats::open(&path).unwrap());
        let chart = &mut sheet_mut(&mut d).charts[0];
        chart.legend_line.as_mut().unwrap().outline.width_emu = Some(38_100);
        chart.edits.legend_paint[2] = true;
        formats::save(&mut d, &path).unwrap();
        let chart = &sheet(&d).charts[0];
        assert_eq!(chart.legend_fill, Some([51, 102, 153, 128]));
        let line = chart.legend_line.as_ref().unwrap();
        assert_eq!(line.outline.width_emu, Some(38_100));
        assert_eq!(line.outline.preset_dash.as_deref(), Some("dash"));
        assert_eq!(line.color, Some([255, 102, 0, 255]));
        for position in [
            LegendPosition::Bottom,
            LegendPosition::Top,
            LegendPosition::Left,
            LegendPosition::Right,
            LegendPosition::TopRight,
        ] {
            for overlay in [false, true] {
                let c = &mut sheet_mut(&mut d).charts[0];
                c.legend_position = position;
                c.legend_overlay = overlay;
                c.series_legend = false;
                c.edits.legend = true;
                c.edits.legend_position = true;
                c.edits.legend_overlay = true;
                formats::save(&mut d, &path).unwrap();
                let c = &sheet(&d).charts[0];
                assert_eq!(c.legend_side(), position);
                assert_eq!(c.legend_overlay, overlay);
                assert!(!c.series_legend);
                let mut recovered: Document =
                    serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
                let other = file(&format!("legend-position-recovery-{kind}"));
                formats::save(&mut recovered, &other).unwrap();
                assert_eq!(sheet(&recovered).charts[0].legend_side(), position);
                assert_eq!(sheet(&recovered).charts[0].legend_overlay, overlay);
                std::fs::remove_file(other).unwrap();
                let c = &mut sheet_mut(&mut d).charts[0];
                c.series_legend = true;
                c.edits.legend = true;
                formats::save(&mut d, &path).unwrap();
                let xml = Package::read(&path).unwrap().get(&part).unwrap();
                let l = xml.child("chart").unwrap().child("legend").unwrap();
                assert_eq!(
                    l.child("legendPos").unwrap().attr("val"),
                    Some(position.xml())
                );
                assert_eq!(
                    l.child("legendPos").unwrap().attr("custom"),
                    Some("keep-position")
                );
                assert_eq!(
                    l.child("overlay").unwrap().attr("custom"),
                    Some("keep-overlay")
                );
                assert_eq!(
                    l.child("layout").unwrap().attr("custom"),
                    Some("keep-layout")
                );
                assert!(l.child("layout").unwrap().child("manualLayout").is_none());
            }
        }
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn legend_layout_moves_labels_preserves_the_heading_and_overlay_keeps_the_plot_full_size() {
    for kind in ["棒", "横棒", "折れ線", "円", "ドーナツ"] {
        let mut d = book(kind);
        let c = &mut sheet_mut(&mut d).charts[0];
        c.title = "題名".into();
        c.series[0].name = "専用凡例".into();
        c.series[0].name_cell = None;
        let mut heading = None;
        for side in [
            LegendPosition::Bottom,
            LegendPosition::Top,
            LegendPosition::Left,
            LegendPosition::Right,
            LegendPosition::TopRight,
        ] {
            sheet_mut(&mut d).charts[0].legend_position = side;
            let s = sheet(&d);
            let mut engine = TextEngine::default();
            let page = layout::chart_surface(s, &s.charts[0], &mut engine, 500., 320.);
            let title = page
                .draws
                .iter()
                .find_map(|d| match d {
                    Draw::Glyph(g) if g.unicode.contains('題') => Some((g.x, g.y)),
                    _ => None,
                })
                .unwrap();
            if let Some(before) = heading {
                assert_eq!(title, before);
            } else {
                heading = Some(title);
            }
            let marker = if matches!(kind, "円" | "ドーナツ") {
                '日'
            } else {
                '専'
            };
            let label = page
                .draws
                .iter()
                .find_map(|d| match d {
                    Draw::Glyph(g) if g.unicode.contains(marker) => Some((g.x, g.y)),
                    _ => None,
                })
                .unwrap();
            match side {
                LegendPosition::Left => assert!(label.0 < 150.),
                LegendPosition::Right | LegendPosition::TopRight => assert!(label.0 > 290.),
                LegendPosition::Top => assert!(label.1 < 90. && label.1 > title.1),
                LegendPosition::Bottom => assert!(label.1 > 270.),
                _ => unreachable!(),
            }
            let (_, _, pixels) = engine.raster(&page, 1.);
            assert!(pixels.chunks_exact(4).any(|p| p[..3] != [255, 255, 255]));
        }
    }
    let mut d = book("棒");
    opaque_chart(&mut d, BarGrouping::Clustered);
    sheet_mut(&mut d).charts[0].legend_position = LegendPosition::Right;
    let s = sheet(&d);
    let before = layout::chart_surface(s, &s.charts[0], &mut TextEngine::default(), 500., 320.);
    sheet_mut(&mut d).charts[0].legend_overlay = true;
    let s = sheet(&d);
    let after = layout::chart_surface(s, &s.charts[0], &mut TextEngine::default(), 500., 320.);
    assert!(series_rects(&after, 0)[0][2] > series_rects(&before, 0)[0][2] * 1.3);
    sheet_mut(&mut d).charts[0].legend_overlay = false;
    for width in [120., 160.] {
        let s = sheet(&d);
        let page = layout::chart_surface(s, &s.charts[0], &mut TextEngine::default(), width, 140.);
        let bars = series_rects(&page, 0);
        assert_eq!(bars.len(), 4);
        assert!(
            bars.iter()
                .all(|b| b.iter().all(|v| v.is_finite()) && b[2] > 0. && b[3] > 0.)
        );
    }
}

#[test]
fn legend_text_inherits_chart_defaults_and_partial_edits_preserve_other_xml() {
    let path = file("legend-text-inheritance");
    let mut d = book("棒");
    formats::save(&mut d, &path).unwrap();
    let part = sheet(&d).charts[0].source_part.clone().unwrap();
    let mut p = Package::read(&path).unwrap();
    let mut xml = p.get(&part).unwrap();
    let mut root = Element::new("c:txPr");
    root.push(Element::new("a:bodyPr"));
    root.push(Element::new("a:lstStyle"));
    let mut para = Element::new("a:p");
    let mut ppr = Element::new("a:pPr");
    let mut pr = Element::new("a:defRPr")
        .with("sz", "1300")
        .with("b", "1")
        .with("i", "1");
    let mut fill = Element::new("a:solidFill");
    fill.push(Element::new("a:schemeClr").with("val", "accent2"));
    pr.push(fill);
    pr.push(Element::new("a:latin").with("typeface", "+mn-lt"));
    ppr.push(pr);
    para.push(ppr);
    root.push(para);
    let root_bytes = root.bytes();
    let pos = xml
        .children
        .iter()
        .position(|n| matches!(n,formats::Node::Element(e) if e.local()=="extLst"))
        .unwrap();
    xml.children.insert(pos, formats::Node::Element(root));
    let mut tx = Element::new("c:txPr").with("custom", "legend-text");
    tx.push(Element::new("a:bodyPr").with("custom", "body"));
    tx.push(Element::new("a:lstStyle"));
    let mut para = Element::new("a:p");
    let mut ppr = Element::new("a:pPr");
    let mut pr = Element::new("a:defRPr")
        .with("b", "0")
        .with("kern", "1200")
        .with("custom", "keep-rpr");
    pr.push(
        Element::new("a:cs")
            .with("typeface", "Special CS")
            .with("custom", "keep-script"),
    );
    let mut untouched = Element::new("a:extLst");
    let mut extension = Element::new("a:ext").with("uri", "urn:test:font-metadata");
    extension.push(
        Element::new("meta:rPr")
            .with("xmlns:meta", "urn:test")
            .with("custom", "must-not-edit"),
    );
    untouched.push(extension);
    let untouched_bytes = untouched.bytes();
    pr.push(untouched);
    ppr.push(pr);
    para.push(ppr);
    tx.push(para);
    xml.child_mut("chart")
        .unwrap()
        .child_mut("legend")
        .unwrap()
        .push(tx);
    p.put(&part, &xml);
    p.parts.insert("xl/theme/theme1.xml".into(),br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:clrScheme name="test"><a:accent2><a:srgbClr val="204080"/></a:accent2></a:clrScheme><a:fontScheme name="test"><a:minorFont><a:latin typeface="Arial"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#.to_vec());
    let mut rels = p.get("xl/_rels/workbook.xml.rels").unwrap();
    rels.push(
        Element::new("Relationship")
            .with("Id", "legend-theme")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme",
            )
            .with("Target", "theme/theme1.xml"),
    );
    p.put("xl/_rels/workbook.xml.rels", &rels);
    formats::add_type(
        &mut p,
        "/xl/theme/theme1.xml",
        "application/vnd.openxmlformats-officedocument.theme+xml",
    )
    .unwrap();
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    let style = sheet(&d).charts[0].legend_style();
    assert_eq!(style.font, "Arial");
    assert_eq!(style.size, 13.);
    assert!(!style.bold);
    assert!(style.italic);
    assert_eq!(style.color, [32, 64, 128]);
    let c = &mut sheet_mut(&mut d).charts[0];
    c.legend_text.as_mut().unwrap().color = [170, 40, 60];
    c.edits.legend_text.color = true;
    formats::save(&mut d, &path).unwrap();
    let saved = Package::read(&path).unwrap().get(&part).unwrap();
    assert_eq!(
        xml_content(&saved.child("txPr").unwrap().bytes()),
        xml_content(&root_bytes)
    );
    let tx = saved
        .child("chart")
        .unwrap()
        .child("legend")
        .unwrap()
        .child("txPr")
        .unwrap();
    let pr = tx
        .child("p")
        .unwrap()
        .child("pPr")
        .unwrap()
        .child("defRPr")
        .unwrap();
    assert_eq!(pr.attr("sz"), None);
    assert_eq!(pr.attr("i"), None);
    assert_eq!(pr.attr("kern"), Some("1200"));
    assert_eq!(pr.attr("custom"), Some("keep-rpr"));
    assert_eq!(
        xml_content(&pr.child("extLst").unwrap().bytes()),
        xml_content(&untouched_bytes)
    );
    assert!(pr.child("latin").is_none());
    assert_eq!(pr.child("cs").unwrap().attr("typeface"), Some("Special CS"));
    let c = &mut sheet_mut(&mut d).charts[0];
    c.legend_text.as_mut().unwrap().font = "Consolas".into();
    c.edits.legend_text.font = true;
    formats::save(&mut d, &path).unwrap();
    let saved = Package::read(&path).unwrap().get(&part).unwrap();
    let pr = saved
        .child("chart")
        .unwrap()
        .child("legend")
        .unwrap()
        .child("txPr")
        .unwrap()
        .child("p")
        .unwrap()
        .child("pPr")
        .unwrap()
        .child("defRPr")
        .unwrap();
    assert_eq!(
        pr.elements()
            .filter(|e| matches!(e.local(), "latin" | "ea" | "cs"))
            .map(Element::local)
            .collect::<Vec<_>>(),
        vec!["latin", "ea", "cs"]
    );
    assert_eq!(pr.child("cs").unwrap().attr("custom"), Some("keep-script"));
    assert_eq!(
        xml_content(&pr.child("extLst").unwrap().bytes()),
        xml_content(&untouched_bytes)
    );
    assert_eq!(sheet(&d).charts[0].legend_style().color, [170, 40, 60]);
    let mut p = Package::read(&path).unwrap();
    let mut xml = p.get(&part).unwrap();
    let l = xml.child_mut("chart").unwrap().child_mut("legend").unwrap();
    l.remove("txPr");
    let mut ext = Element::new("c:extLst");
    let mut entry = Element::new("c:ext").with("uri", "urn:test:legend");
    entry.push(Element::new("test:payload").with("xmlns:test", "urn:test"));
    ext.push(entry);
    let ext_bytes = ext.bytes();
    l.push(ext);
    p.put(&part, &xml);
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    let c = &mut sheet_mut(&mut d).charts[0];
    c.legend_text.as_mut().unwrap().bold = false;
    c.edits.legend_text.bold = true;
    formats::save(&mut d, &path).unwrap();
    let xml = Package::read(&path).unwrap().get(&part).unwrap();
    let l = xml.child("chart").unwrap().child("legend").unwrap();
    assert_eq!(
        xml_content(&l.child("extLst").unwrap().bytes()),
        xml_content(&ext_bytes)
    );
    let names = l.elements().map(Element::local).collect::<Vec<_>>();
    assert!(
        names.iter().position(|n| *n == "txPr").unwrap()
            < names.iter().position(|n| *n == "extLst").unwrap()
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn legend_font_properties_render_and_recover_for_all_chart_types() {
    for kind in ["棒", "横棒", "折れ線", "円", "ドーナツ"] {
        let path = file(&format!("legend-font-{kind}"));
        let mut d = book(kind);
        let c = &mut sheet_mut(&mut d).charts[0];
        c.legend_text = Some(Style {
            font: "sans-serif".into(),
            size: 18.25,
            bold: true,
            italic: true,
            color: [145, 35, 105],
            wrap: false,
            ..Default::default()
        });
        c.legend_position = LegendPosition::Left;
        formats::save(&mut d, &path).unwrap();
        for _ in 0..2 {
            let c = &sheet(&d).charts[0];
            let style = c.legend_style();
            assert_eq!(style.size, 18.25);
            assert!(style.bold && style.italic);
            assert_eq!(style.color, [145, 35, 105]);
            let mut engine = TextEngine::default();
            let page = layout::chart_surface(sheet(&d), c, &mut engine, 500., 320.);
            assert!(
                page.draws
                    .iter()
                    .any(|d| matches!(d,Draw::Glyph(g) if g.size==18.25 && g.color==[145,35,105]))
            );
            let (_, _, pixels) = engine.raster(&page, 1.);
            assert!(pixels.chunks_exact(4).any(|p| p[..3] == [145, 35, 105]));
            formats::save(&mut d, &path).unwrap();
        }
        let mut recovery: Document =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        let other = file(&format!("legend-font-recovery-{kind}"));
        formats::save(&mut recovery, &other).unwrap();
        assert_eq!(
            sheet(&recovery).charts[0].legend_text,
            sheet(&d).charts[0].legend_text
        );
        let bytes = std::fs::read(&path).unwrap();
        let c = &mut sheet_mut(&mut d).charts[0];
        c.legend_text.as_mut().unwrap().size = f32::NAN;
        c.edits.legend_text.size = true;
        assert!(formats::save(&mut d, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(other).unwrap();
    }
}
