use super::*;
use crate::defined_names::{self, Entry, Key};
use crate::formats::{Element, Node, Package};

struct Fixture {
    app: App,
    path: PathBuf,
    part: String,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
fn define(doc: &mut Document, name: &str, scope: Option<usize>, formula: &str) {
    defined_names::apply(
        doc,
        None,
        Entry {
            key: Key {
                name: name.into(),
                scope,
            },
            formula: Some(formula.into()),
            hidden: false,
        },
    )
    .unwrap();
}
fn fixture(kind: &str, hierarchical: bool) -> Fixture {
    fixture_axis(kind, hierarchical, false)
}
fn fixture_axis(kind: &str, hierarchical: bool, secondary: bool) -> Fixture {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    for (i, label) in ["日本語", "中文", "한국어", "Tiếng Việt"]
        .iter()
        .enumerate()
    {
        let row = i as u32 + 1;
        sheets[0].ensure_cell(row, 1).input = (*label).into();
        for col in 2..=5 {
            sheets[0].ensure_cell(row, col).input = (col * 10 + row).to_string();
        }
        sheets[0].ensure_cell(row, 6).input = if row <= 2 { "東部" } else { "西部" }.into();
        sheets[0].ensure_cell(row, 7).input = (*label).into();
    }
    sheets[0]
        .charts
        .push(Chart::new("複合グラフ", "棒", "A1:B4"));
    doc.recalculate();
    let path = std::env::temp_dir().join(format!("wxele-additional-{}.xlsx", new_chart_id()));
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    define(&mut doc, "項目名", None, "Sheet1!$A$1:$A$4");
    define(&mut doc, "値名", None, "Sheet1!$D$1:$D$4");
    define(&mut doc, "値名", Some(0), "Sheet1!$E$1:$E$4");
    define(&mut doc, "短い名", None, "Sheet1!$D$1:$D$2");
    define(&mut doc, "定数名", None, "42");
    define(&mut doc, "階層名", None, "Sheet1!$F$1:$G$4");
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    let part = sheets[0].charts[0].source_part.clone().unwrap();
    let mut xml = package.get(&part).unwrap();
    let plot = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    let primary = plot.child("barChart").unwrap().clone();
    let mut member = primary.child("ser").unwrap().clone();
    member.child_mut("idx").unwrap().set("val", "9");
    member.child_mut("order").unwrap().set("val", "1");
    let val = member
        .child_mut("val")
        .unwrap()
        .child_mut("numRef")
        .unwrap();
    val.set("xmlns:e", "urn:wxele:source-test");
    val.set("e:keep", "保持");
    let formula = val.child_mut("f").unwrap();
    formula.children = vec![
        Node::Text("Sheet1!$C$1:$C$4".into()),
        Node::Raw("<!--保持-->".into()),
    ];
    if hierarchical {
        let cat = member.child_mut("cat").unwrap();
        let mut reference = cat.new_child("multiLvlStrRef");
        reference.push(reference.value_child("f", "Sheet1!$F$1:$G$4"));
        let mut cache = reference.new_child("multiLvlStrCache");
        cache.push(cache.new_child("ptCount").with("val", "4"));
        for _ in 0..2 {
            cache.push(cache.new_child("lvl"));
        }
        reference.push(cache);
        cat.children = vec![Node::Element(reference)];
    }
    let mut group = plot.new_child(kind);
    if kind == "barChart" {
        group.push(group.new_child("barDir").with("val", "col"));
    }
    group.push(group.new_child("grouping").with(
        "val",
        if kind == "barChart" {
            "clustered"
        } else {
            "standard"
        },
    ));
    group.push(member);
    for axis in primary.elements().filter(|node| node.local() == "axId") {
        let mut axis = axis.clone();
        if secondary && axis.attr("val") == Some("20") {
            axis.set("val", "30");
        }
        group.push(axis);
    }
    let after_primary = plot
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(node) if node.local() == "barChart"))
        .unwrap()
        + 1;
    plot.children.insert(after_primary, Node::Element(group));
    if secondary {
        let mut axis = plot.child("valAx").unwrap().clone();
        axis.child_mut("axId").unwrap().set("val", "30");
        axis.child_mut("axPos").unwrap().set("val", "r");
        plot.push(axis);
    }
    package.put(&part, &xml);
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let mut app = App::from_tabs(
        vec![Tab::new(doc)],
        0,
        String::new(),
        PathBuf::new(),
        Some("additional-test.png".into()),
    );
    let _ = app.update(Message::ChartSelect(0));
    assert_eq!(
        app.additional_chart_sources
            .target
            .as_ref()
            .map(|target| target.series),
        Some(9)
    );
    Fixture { app, path, part }
}
fn apply(app: &mut App, cat: &str, val: &str) {
    let target = app.additional_chart_sources.target.clone().unwrap();
    app.edit_additional_chart_source(target.clone(), 0, cat.into());
    app.edit_additional_chart_source(target.clone(), 1, val.into());
    app.apply_additional_chart_source(target);
}
fn chart(app: &App) -> &Chart {
    let Content::Sheets(sheets) = &app.doc().content else {
        panic!()
    };
    &sheets[0].charts[0]
}
fn series_by_id<'a>(xml: &'a Element, kind: &str, id: &str) -> &'a Element {
    xml.child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .elements()
        .filter(|node| node.local() == kind)
        .flat_map(Element::elements)
        .find(|node| {
            node.local() == "ser"
                && node
                    .child("idx")
                    .is_some_and(|index| index.attr("val") == Some(id))
        })
        .unwrap()
}
fn protected(doc: &Document, part: &str) -> Vec<Vec<u8>> {
    let staged = formats::materialize_sheet_edit(doc).unwrap();
    let xml = staged.package.as_ref().unwrap().get(part).unwrap();
    xml.child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .elements()
        .enumerate()
        .filter(|(index, node)| *index == 1 || matches!(node.local(), "catAx" | "valAx"))
        .map(|(_, node)| node)
        .map(Element::bytes)
        .collect()
}

#[test]
fn combination_legend_order_keeps_axis_roles_hidden_entries_and_trendline_names() {
    for secondary in [false, true] {
        for grouped in [false, true] {
            for hidden in [false, true] {
                let mut f = fixture_axis("lineChart", false, secondary);
                let mut package = Package::read(&f.path).unwrap();
                let mut xml = package.get(&f.part).unwrap();
                let plot = xml
                    .child_mut("chart")
                    .unwrap()
                    .child_mut("plotArea")
                    .unwrap();
                for (tag, order, name, paint) in [
                    (
                        "barChart",
                        "1",
                        "主系列",
                        r#"<c:spPr xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:solidFill><a:srgbClr val="123456"/></a:solidFill></c:spPr>"#,
                    ),
                    (
                        "lineChart",
                        "0",
                        "追加系列",
                        r#"<c:spPr xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:ln w="25400"><a:solidFill><a:srgbClr val="E9825D"/></a:solidFill></a:ln></c:spPr>"#,
                    ),
                ] {
                    let group = plot.child_mut(tag).unwrap();
                    if tag == "lineChart" {
                        // This series is not eligible for trendlines; its
                        // legend position must not shift the primary's name.
                        group.child_mut("grouping").unwrap().set("val", "stacked");
                    }
                    let member = group.child_mut("ser").unwrap();
                    member.child_mut("order").unwrap().set("val", order);
                    if member.child("tx").is_none() {
                        let at = member.children.iter().position(|node|
                            matches!(node, Node::Element(node) if !matches!(node.local(), "idx" | "order")))
                            .unwrap_or(member.children.len());
                        member
                            .children
                            .insert(at, Node::Element(member.new_child("tx")));
                    }
                    let tx = member.child_mut("tx").unwrap();
                    tx.children = vec![Node::Element(tx.value_child("v", name))];
                    let paint = formats::xml_for_structural_edit(paint).unwrap();
                    if let Some(properties) = member.child_mut("spPr") {
                        *properties = paint;
                    } else {
                        let at = member.children.iter().position(|node|
                            matches!(node, Node::Element(node) if !matches!(node.local(), "idx" | "order" | "tx")))
                            .unwrap_or(member.children.len());
                        member.children.insert(at, Node::Element(paint));
                    }
                    if tag == "barChart" {
                        let trend = formats::xml_for_structural_edit(r#"<c:trendline xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:trendlineType val="linear"/></c:trendline>"#).unwrap();
                        let at = member
                            .children
                            .iter()
                            .position(
                                |node| matches!(node, Node::Element(node) if node.local() == "cat"),
                            )
                            .unwrap();
                        member.children.insert(at, Node::Element(trend));
                    }
                }
                if hidden {
                    let legend = xml.child_mut("chart").unwrap().child_mut("legend").unwrap();
                    let entry = formats::xml_for_structural_edit(r#"<c:legendEntry xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:idx val="9"/><c:delete val="1"/></c:legendEntry>"#).unwrap();
                    let at = legend
                        .children
                        .iter()
                        .position(
                            |node| matches!(node, Node::Element(node) if node.local() == "layout"),
                        )
                        .unwrap_or(legend.children.len());
                    legend.children.insert(at, Node::Element(entry));
                }
                package.put(&f.part, &xml);
                package.write(&f.path).unwrap();
                f.app.tabs[0].doc = formats::open(&f.path).unwrap();
                if grouped {
                    nested_group(&mut f);
                } else {
                    let _ = f.app.update(Message::ChartSelect(0));
                }
                let current = selected_chart(&f.app);
                assert_eq!(formats::charts::chart_series_legend_ranks(current), [1, 0]);
                assert_eq!(
                    current.shared_axis_series[0].secondary_axis.is_some(),
                    secondary
                );
                formats::save(f.app.doc_mut(), &f.path).unwrap();
                let reopened = formats::open(&f.path).unwrap();
                let Content::Sheets(sheets) = &reopened.content else {
                    panic!()
                };
                let chart = sheets[0].chart_for_print((0, grouped)).unwrap();
                assert_eq!(formats::charts::chart_series_legend_ranks(chart), [1, 0]);
                assert_eq!(chart.series[0].color, [18, 52, 86, 255]);
                assert_eq!(
                    chart.shared_axis_series[0].series.color,
                    [233, 130, 93, 255]
                );
                let scope = if grouped {
                    layout::PrintScope::GroupedChart { sheet: 0, chart: 0 }
                } else {
                    layout::PrintScope::Chart { sheet: 0, chart: 0 }
                };
                let mut engine = layout::TextEngine::default();
                let pages = layout::print_pages_for(&reopened, &mut engine, scope).unwrap();
                assert_eq!(pages.len(), 1);
                let text: String = pages[0]
                    .draws
                    .iter()
                    .filter_map(|draw| match draw {
                        layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                        _ => None,
                    })
                    .collect();
                assert!(text.contains("線形近似 (主系列)"), "{text}");
                assert!(!text.contains("線形近似 (追加系列)"));
                if hidden {
                    assert!(!text.contains("追加系列"), "{text}");
                } else {
                    assert!(
                        text.find("追加系列").unwrap() < text.find("主系列").unwrap(),
                        "{text}"
                    );
                }
                if let Some(directory) = std::env::var_os("WXELE_COMBO_LEGEND_ARTIFACTS") {
                    let directory = PathBuf::from(directory);
                    std::fs::create_dir_all(&directory).unwrap();
                    let name = format!("legend-{secondary}-{grouped}-{hidden}");
                    std::fs::copy(&f.path, directory.join(format!("{name}.xlsx"))).unwrap();
                    assert_eq!(
                        crate::pdf::export(
                            &pages,
                            &mut engine,
                            &directory.join(format!("{name}.pdf"))
                        )
                        .unwrap(),
                        0
                    );
                    let (width, height, rgba) = engine.raster(&pages[0], 1.5);
                    ::image::save_buffer(
                        directory.join(format!("{name}.png")),
                        &rgba,
                        width,
                        height,
                        ::image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
            }
        }
    }
}

#[test]
fn legend_ranks_respect_pending_manual_order_and_reopened_source() {
    let mut f = fixture("lineChart", false);
    let mut package = Package::read(&f.path).unwrap();
    let mut xml = package.get(&f.part).unwrap();
    let plot = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    plot.remove("lineChart");
    let group = plot.child_mut("barChart").unwrap();
    group
        .child_mut("ser")
        .unwrap()
        .child_mut("order")
        .unwrap()
        .set("val", "1");
    let mut member = group.child("ser").unwrap().clone();
    member.child_mut("idx").unwrap().set("val", "2");
    member.child_mut("order").unwrap().set("val", "0");
    let at = group
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(node) if node.local() == "axId"))
        .unwrap();
    group.children.insert(at, Node::Element(member));
    package.put(&f.part, &xml);
    f.app.tabs[0].doc = formats::reload_sheet_edit(f.app.doc(), package).unwrap();
    assert_eq!(
        formats::charts::chart_series_legend_ranks(chart(&f.app)),
        [1, 0]
    );
    assert_eq!(
        formats::charts::chart_series_legend_ranks(chart(&f.app)),
        [1, 0]
    );
    let _ = f.app.update(Message::ChartSelect(0));
    let _ = f.app.update(Message::MoveChartSeries(false));
    assert!(chart(&f.app).edits.series_order.is_some());
    assert_eq!(
        formats::charts::chart_series_legend_ranks(chart(&f.app)),
        [0, 1]
    );
    formats::save(f.app.doc_mut(), &f.path).unwrap();
    assert_eq!(
        formats::charts::chart_series_legend_ranks(chart(&f.app)),
        [0, 1]
    );
}

#[test]
fn duplicate_or_foreign_series_orders_fall_back_without_mutating_source() {
    let mut f = fixture("lineChart", false);
    for foreign in [false, true] {
        let mut package = Package::read(&f.path).unwrap();
        let mut xml = package.get(&f.part).unwrap();
        let member = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut("lineChart")
            .unwrap()
            .child_mut("ser")
            .unwrap();
        if foreign {
            member.remove("order");
            member.push(
                formats::xml_for_structural_edit(r#"<e:order xmlns:e="urn:extension" val="0"/>"#)
                    .unwrap(),
            );
        } else {
            member.child_mut("order").unwrap().set("val", "0");
        }
        package.put(&f.part, &xml);
        f.app.tabs[0].doc = formats::reload_sheet_edit(f.app.doc(), package).unwrap();
        let source = chart(&f.app).source_xml.clone().unwrap();
        assert_eq!(
            formats::charts::chart_series_legend_ranks(chart(&f.app)),
            [0, 1]
        );
        assert_eq!(
            chart(&f.app).source_xml.as_ref().unwrap().as_ref(),
            source.as_ref()
        );
    }
}

#[test]
fn additional_array_names_keep_axes_other_groups_and_sparse_points() {
    for kind in ["lineChart", "areaChart", "barChart"] {
        for secondary in [false, true] {
            let mut f = fixture_axis(kind, false, secondary);
            define(
                f.app.doc_mut(),
                "配列項目",
                None,
                "{\"東京\",\"大阪\",\"福岡\",\"札幌\"}",
            );
            define(f.app.doc_mut(), "配列値", None, "{11;#N/A;33;44}");
            let baseline = protected(f.app.doc(), &f.part);
            let history = f.app.tabs[0].undo.len();
            apply(&mut f.app, "配列項目", "配列値");
            assert_eq!(
                f.app.tabs[0].undo.len(),
                history + 1,
                "{kind}: {}",
                f.app.status
            );
            assert_eq!(
                f.app.additional_chart_sources.ranges,
                ["配列項目", "配列値"]
            );
            assert_eq!(protected(f.app.doc(), &f.part), baseline);
            apply(&mut f.app, "配列項目", "配列値");
            assert_eq!(f.app.tabs[0].undo.len(), history + 1);
            let _ = f.app.update(Message::Undo);
            let _ = f.app.update(Message::Redo);
            formats::save(f.app.doc_mut(), &f.path).unwrap();
            let reopened = formats::open(&f.path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            let source = sheets[0].charts[0].shared_axis_series[0]
                .source
                .as_ref()
                .unwrap();
            let values = source.literal_values.as_ref().unwrap();
            assert_eq!(values.count, 4);
            assert_eq!(
                values.points,
                [
                    (0, "11".into()),
                    (1, "#N/A".into()),
                    (2, "33".into()),
                    (3, "44".into())
                ]
                .into()
            );
            assert_eq!(
                source
                    .literal_categories
                    .as_ref()
                    .unwrap()
                    .get(&3)
                    .map(String::as_str),
                Some("札幌")
            );
            assert_eq!(
                formats::charts::additional_chart_series_references(&sheets[0].charts[0], 9)
                    .unwrap()
                    .0,
                ["配列項目", "配列値"]
            );
        }
    }
}

#[test]
fn additional_scalar_names_refresh_one_point_without_changing_other_groups() {
    for kind in ["lineChart", "areaChart", "barChart"] {
        for secondary in [false, true] {
            let mut f = fixture_axis(kind, false, secondary);
            define(f.app.doc_mut(), "単一項目", None, "\"東京\"");
            let baseline = protected(f.app.doc(), &f.part);
            let history = f.app.tabs[0].undo.len();
            apply(&mut f.app, "単一項目", "定数名");
            assert_eq!(
                f.app.tabs[0].undo.len(),
                history + 1,
                "{kind}: {}",
                f.app.status
            );
            assert_eq!(
                f.app.additional_chart_sources.ranges,
                ["単一項目", "定数名"]
            );
            assert_eq!(protected(f.app.doc(), &f.part), baseline);
            let source = chart(&f.app).shared_axis_series[0].source.as_ref().unwrap();
            assert_eq!(
                source.literal_values.as_ref().unwrap().points.get(&0),
                Some(&"42".to_string())
            );
            assert_eq!(
                source
                    .literal_categories
                    .as_ref()
                    .unwrap()
                    .get(&0)
                    .map(String::as_str),
                Some("東京")
            );
            apply(&mut f.app, "単一項目", "定数名");
            assert_eq!(f.app.tabs[0].undo.len(), history + 1);
            let _ = f.app.update(Message::Undo);
            assert_ne!(f.app.additional_chart_sources.ranges[1], "定数名");
            let _ = f.app.update(Message::Redo);
            formats::save(f.app.doc_mut(), &f.path).unwrap();
            let reopened = formats::open(&f.path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            let source = sheets[0].charts[0].shared_axis_series[0]
                .source
                .as_ref()
                .unwrap();
            assert_eq!(
                source.literal_values.as_ref().unwrap().points.get(&0),
                Some(&"42".to_string())
            );
            assert_eq!(
                source
                    .literal_categories
                    .as_ref()
                    .unwrap()
                    .get(&0)
                    .map(String::as_str),
                Some("東京")
            );
            let xml = Package::read(&f.path).unwrap().get(&f.part).unwrap();
            let mut formulas = Vec::new();
            xml.all("f", &mut formulas);
            assert!(formulas.iter().any(|f| f.text() == "定数名"));
        }
    }
}

#[test]
fn additional_named_sources_preserve_primary_and_roundtrip_with_undo() {
    for kind in ["lineChart", "areaChart", "barChart"] {
        let mut f = fixture(kind, false);
        let baseline = protected(f.app.doc(), &f.part);
        let history = f.app.tabs[0].undo.len();
        apply(&mut f.app, "項目名", "値名");
        assert_eq!(f.app.tabs[0].undo.len(), history + 1, "{}", f.app.status);
        assert_eq!(f.app.additional_chart_sources.ranges, ["項目名", "値名"]);
        assert_eq!(protected(f.app.doc(), &f.part), baseline);
        assert_eq!(
            chart(&f.app).shared_axis_series[0]
                .source
                .as_ref()
                .unwrap()
                .values
                .as_ref()
                .unwrap()
                .area,
            (1, 5, 4, 5)
        );
        apply(&mut f.app, "項目名", "値名");
        assert_eq!(f.app.tabs[0].undo.len(), history + 1);
        let _ = f.app.update(Message::Undo);
        assert!(f.app.additional_chart_sources.ranges[1].contains("C$1"));
        let _ = f.app.update(Message::Redo);
        assert_eq!(f.app.additional_chart_sources.ranges, ["項目名", "値名"]);
        formats::save(f.app.doc_mut(), &f.path).unwrap();
        let saved = Package::read(&f.path).unwrap();
        let bytes = String::from_utf8(saved.parts[&f.part].clone()).unwrap();
        assert!(bytes.contains("<!--保持-->"));
        assert!(bytes.contains("e:keep=\"保持\""));
        if let Some(directory) = std::env::var_os("WXELE_ADDITIONAL_SOURCES_ARTIFACTS") {
            let directory = PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            formats::save(
                f.app.doc_mut(),
                &directory.join(format!("追加系列-{kind}.xlsx")),
            )
            .unwrap();
        }
        let reopened = formats::open(&f.path).unwrap();
        let Content::Sheets(sheets) = reopened.content else {
            panic!()
        };
        assert_eq!(
            formats::charts::additional_chart_series_references(&sheets[0].charts[0], 9)
                .unwrap()
                .0,
            ["項目名", "値名"]
        );
    }
}

#[test]
fn additional_source_errors_and_readonly_are_atomic() {
    let mut f = fixture("lineChart", false);
    let history = f.app.tabs[0].undo.len();
    let before = serde_json::to_vec(f.app.doc()).unwrap();
    for values in [
        ["項目名", "短い名"],
        ["項目名", "定数名"],
        ["項目名", "存在しない名前"],
        ["A1:A4", "'[external.xlsx]Sheet1'!B1:B4"],
    ] {
        apply(&mut f.app, values[0], values[1]);
        assert_eq!(serde_json::to_vec(f.app.doc()).unwrap(), before);
        assert_eq!(f.app.tabs[0].undo.len(), history);
    }
    f.app.doc_mut().read_only = true;
    let before = serde_json::to_vec(f.app.doc()).unwrap();
    apply(&mut f.app, "項目名", "値名");
    assert_eq!(serde_json::to_vec(f.app.doc()).unwrap(), before);
    assert_eq!(f.app.tabs[0].undo.len(), history);
}

#[test]
fn additional_source_events_do_not_cross_tabs() {
    let mut f = fixture("areaChart", false);
    let stale = f.app.additional_chart_sources.target.clone().unwrap();
    f.app.tabs.push(Tab::new(Document::new(Kind::Spreadsheet)));
    f.app.active = 1;
    let before = serde_json::to_vec(f.app.doc()).unwrap();
    f.app.choose_additional_chart_source(stale.clone());
    f.app
        .edit_additional_chart_source(stale.clone(), 1, "値名".into());
    f.app.apply_additional_chart_source(stale);
    assert_eq!(serde_json::to_vec(f.app.doc()).unwrap(), before);
    assert!(f.app.tabs[1].undo.is_empty());
}

#[test]
fn primary_hierarchical_array_series_keep_orientation_before_and_after_save() {
    for kind in ["lineChart", "areaChart", "barChart"] {
        for grouped in [false, true] {
            for vertical in [false, true] {
                let mut f = fixture(kind, true);
                let mut package = Package::read(&f.path).unwrap();
                let mut xml = package.get(&f.part).unwrap();
                let plot = xml
                    .child_mut("chart")
                    .unwrap()
                    .child_mut("plotArea")
                    .unwrap();
                plot.children.retain(|node| !matches!(node,Node::Element(group) if group.local().ends_with("Chart") && !group.elements().filter(|node|node.local()=="ser").any(|series|series.child("idx").unwrap().attr("val")==Some("9"))));
                plot.child_mut(kind)
                    .unwrap()
                    .child_mut("ser")
                    .unwrap()
                    .child_mut("order")
                    .unwrap()
                    .set("val", "0");
                package.put(&f.part, &xml);
                package.write(&f.path).unwrap();
                f.app.tabs[0].doc = formats::open(&f.path).unwrap();
                let _ = f.app.update(Message::ChartSelect(0));
                let drawing = grouped.then(|| {
                    let part = nested_group(&mut f);
                    let bytes = f.app.doc().package.as_ref().unwrap().parts[&part].clone();
                    (part, bytes)
                });
                let Content::Sheets(sheets) = &mut f.app.doc_mut().content else {
                    panic!()
                };
                for (r, c, label) in [
                    (1, 9, "北西"),
                    (1, 10, "北東"),
                    (2, 9, "南西"),
                    (2, 10, "南東"),
                ] {
                    sheets[0].ensure_cell(r, c).input = label.into();
                }
                f.app.doc_mut().recalculate();
                define(f.app.doc_mut(), "二階層", None, "Sheet1!$I$1:$J$2");
                define(
                    f.app.doc_mut(),
                    "配列値",
                    None,
                    if vertical { "{10;20}" } else { "{10,20}" },
                );
                let history = f.app.tabs[0].undo.len();
                let _ = f
                    .app
                    .update(Message::ScatterSeriesRange(0, "二階層".into()));
                let _ = f
                    .app
                    .update(Message::ScatterSeriesRange(1, "配列値".into()));
                let _ = f.app.update(Message::ApplyScatterSeriesRanges);
                assert_eq!(
                    f.app.tabs[0].undo.len(),
                    history + 1,
                    "{kind}/{grouped}/{vertical}: {}",
                    f.app.status
                );
                let _ = f.app.update(Message::ApplyScatterSeriesRanges);
                assert_eq!(f.app.tabs[0].undo.len(), history + 1);
                let _ = f.app.update(Message::Undo);
                let _ = f.app.update(Message::Redo);
                let check = |doc: &Document| {
                    let Content::Sheets(sheets) = &doc.content else {
                        panic!()
                    };
                    let chart = sheets[0].chart_for_print((0, grouped)).unwrap();
                    let source = formats::workbook_chart_series_sources(chart, &sheets[0])
                        .remove(0)
                        .unwrap();
                    let levels = source.category_levels.as_ref().unwrap();
                    assert_eq!(
                        levels.points_by_row, vertical,
                        "{kind}/{grouped}/{vertical}"
                    );
                    assert_eq!(
                        levels.labels_for_workbook(sheets, false),
                        if vertical {
                            vec![vec!["北西", "北東"], vec!["南西", "南東"]]
                        } else {
                            vec![vec!["北西", "南西"], vec!["北東", "南東"]]
                        }
                    );
                };
                check(f.app.doc());
                formats::save(f.app.doc_mut(), &f.path).unwrap();
                let reopened = formats::open(&f.path).unwrap();
                check(&reopened);
                if let Some((part, bytes)) = drawing {
                    assert_eq!(reopened.package.as_ref().unwrap().parts[&part], bytes);
                }
                assert!(
                    !String::from_utf8(
                        Package::read(&f.path)
                            .unwrap()
                            .get(&f.part)
                            .unwrap()
                            .bytes()
                    )
                    .unwrap()
                    .contains("wxeleRenderPointsByRow")
                );
                if let Some(directory) = std::env::var_os("WXELE_HIERARCHY_ARRAY_ARTIFACTS") {
                    let directory = PathBuf::from(directory);
                    std::fs::create_dir_all(&directory).unwrap();
                    let name = format!("primary-{kind}-{grouped}-{vertical}");
                    std::fs::copy(&f.path, directory.join(format!("{name}.xlsx"))).unwrap();
                    let mut engine = TextEngine::default();
                    let pages = crate::layout::pages_for(
                        &reopened,
                        &mut engine,
                        if grouped {
                            crate::layout::PrintScope::GroupedChart { sheet: 0, chart: 0 }
                        } else {
                            crate::layout::PrintScope::Chart { sheet: 0, chart: 0 }
                        },
                    )
                    .unwrap();
                    assert_eq!(
                        crate::pdf::export(
                            &pages,
                            &mut engine,
                            &directory.join(format!("{name}.pdf"))
                        )
                        .unwrap(),
                        0
                    );
                    let (w, h, rgba) = engine.raster(&pages[0], 1.5);
                    ::image::save_buffer(
                        directory.join(format!("{name}.png")),
                        &rgba,
                        w,
                        h,
                        ::image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
            }
        }
    }
}

#[test]
fn hierarchical_array_values_preserve_square_orientation_in_live_and_saved_charts() {
    for kind in ["lineChart", "areaChart", "barChart"] {
        for secondary in [false, true] {
            for grouped in [false, true] {
                for named in [false, true] {
                    for vertical in [false, true] {
                        let mut f = fixture_axis(kind, true, secondary);
                        let drawing = grouped.then(|| {
                            let part = nested_group(&mut f);
                            let bytes = f.app.doc().package.as_ref().unwrap().parts[&part].clone();
                            (part, bytes)
                        });
                        let Content::Sheets(sheets) = &mut f.app.doc_mut().content else {
                            panic!()
                        };
                        for (row, col, label) in [
                            (1, 9, "北西"),
                            (1, 10, "北東"),
                            (2, 9, "南西"),
                            (2, 10, "南東"),
                        ] {
                            sheets[0].ensure_cell(row, col).input = label.into();
                        }
                        f.app.doc_mut().recalculate();
                        define(f.app.doc_mut(), "二階層", None, "Sheet1!$I$1:$J$2");
                        define(
                            f.app.doc_mut(),
                            "配列値",
                            None,
                            if vertical { "{10;20}" } else { "{10,20}" },
                        );
                        let categories = if named { "二階層" } else { "Sheet1!I1:J2" };
                        let baseline = protected(f.app.doc(), &f.part);
                        let history = f.app.tabs[0].undo.len();
                        apply(&mut f.app, categories, "配列値");
                        assert_eq!(
                            f.app.tabs[0].undo.len(),
                            history + 1,
                            "{kind}/{secondary}/{grouped}/{named}/{vertical}: {}",
                            f.app.status
                        );
                        apply(&mut f.app, categories, "配列値");
                        assert_eq!(f.app.tabs[0].undo.len(), history + 1);
                        let _ = f.app.update(Message::Undo);
                        let _ = f.app.update(Message::Redo);
                        for step in 0..2 {
                            let direction = if step == 0 { vertical } else { !vertical };
                            if step == 1 {
                                let Content::Sheets(sheets) = &mut f.app.doc_mut().content else {
                                    panic!()
                                };
                                sheets[0].ensure_cell(1, 9).input = "更新".into();
                                f.app.doc_mut().recalculate();
                                let key = Key {
                                    name: "配列値".into(),
                                    scope: None,
                                };
                                defined_names::apply(
                                    f.app.doc_mut(),
                                    Some(&key),
                                    Entry {
                                        key: key.clone(),
                                        formula: Some(
                                            if direction { "{10;20}" } else { "{10,20}" }.into(),
                                        ),
                                        hidden: false,
                                    },
                                )
                                .unwrap();
                            }
                            let northwest = if step == 0 { "北西" } else { "更新" };
                            let check = |doc: &Document| {
                                let Content::Sheets(sheets) = &doc.content else {
                                    panic!()
                                };
                                let chart = sheets[0].chart_for_print((0, grouped)).unwrap();
                                let source = chart.shared_axis_series[0].source.as_ref().unwrap();
                                let levels = source.category_levels.as_ref().unwrap();
                                assert_eq!(
                                    levels.points_by_row, direction,
                                    "{kind}/{grouped}/{named}/{vertical}/{step}"
                                );
                                assert_eq!(
                                    levels.labels_for_workbook(sheets, false),
                                    if direction {
                                        vec![vec![northwest, "北東"], vec!["南西", "南東"]]
                                    } else {
                                        vec![vec![northwest, "南西"], vec!["北東", "南東"]]
                                    }
                                );
                            };
                            check(f.app.doc());
                            formats::save(f.app.doc_mut(), &f.path).unwrap();
                            let reopened = formats::open(&f.path).unwrap();
                            check(&reopened);
                            assert_eq!(protected(f.app.doc(), &f.part), baseline);
                            if let Some((part, bytes)) = &drawing {
                                assert_eq!(&reopened.package.as_ref().unwrap().parts[part], bytes);
                            }
                            let raw = Package::read(&f.path).unwrap();
                            let xml = raw.get(&f.part).unwrap();
                            assert!(
                                !String::from_utf8(xml.bytes())
                                    .unwrap()
                                    .contains("wxeleRenderPointsByRow")
                            );
                            let reference = series_by_id(&xml, kind, "9")
                                .child("cat")
                                .unwrap()
                                .child("multiLvlStrRef")
                                .unwrap();
                            let cache = reference.child("multiLvlStrCache").unwrap();
                            assert_eq!(cache.child("ptCount").unwrap().attr("val"), Some("2"));
                            let levels = cache
                                .elements()
                                .filter(|node| node.local() == "lvl")
                                .map(|level| {
                                    level
                                        .elements()
                                        .filter(|node| node.local() == "pt")
                                        .map(|node| node.child("v").unwrap().text())
                                        .collect::<Vec<_>>()
                                })
                                .collect::<Vec<_>>();
                            let expected = if direction {
                                vec![vec!["北東", "南東"], vec![northwest, "南西"]]
                            } else {
                                vec![vec!["南西", "南東"], vec![northwest, "北東"]]
                            };
                            assert_eq!(
                                levels, expected,
                                "{kind}/{grouped}/{named}/{vertical}/{step}"
                            );
                            if let Some(directory) =
                                std::env::var_os("WXELE_HIERARCHY_ARRAY_ARTIFACTS")
                            {
                                let directory = PathBuf::from(directory);
                                std::fs::create_dir_all(&directory).unwrap();
                                let name = format!(
                                    "階層-{kind}-{secondary}-{grouped}-{named}-{vertical}-{step}"
                                );
                                std::fs::copy(&f.path, directory.join(format!("{name}.xlsx")))
                                    .unwrap();
                                let mut engine = TextEngine::default();
                                let pages = crate::layout::pages_for(
                                    &reopened,
                                    &mut engine,
                                    if grouped {
                                        crate::layout::PrintScope::GroupedChart {
                                            sheet: 0,
                                            chart: 0,
                                        }
                                    } else {
                                        crate::layout::PrintScope::Chart { sheet: 0, chart: 0 }
                                    },
                                )
                                .unwrap();
                                assert_eq!(pages.len(), 1);
                                assert_eq!(
                                    crate::pdf::export(
                                        &pages,
                                        &mut engine,
                                        &directory.join(format!("{name}.pdf"))
                                    )
                                    .unwrap(),
                                    0
                                );
                                let (w, h, rgba) = engine.raster(&pages[0], 1.5);
                                ::image::save_buffer(
                                    directory.join(format!("{name}.png")),
                                    &rgba,
                                    w,
                                    h,
                                    ::image::ColorType::Rgba8,
                                )
                                .unwrap();
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn hierarchical_categories_accept_scalar_and_linear_array_names_as_one_level() {
    for kind in ["lineChart", "areaChart", "barChart"] {
        for grouped in [false, true] {
            for array in [false, true] {
                let mut f = fixture_axis(kind, true, true);
                let drawing = grouped.then(|| {
                    let part = nested_group(&mut f);
                    let bytes = f.app.doc().package.as_ref().unwrap().parts[&part].clone();
                    (part, bytes)
                });
                define(
                    f.app.doc_mut(),
                    "固定項目",
                    None,
                    if array {
                        "{\"東京\",\"大阪\"}"
                    } else {
                        "\"東京\""
                    },
                );
                define(
                    f.app.doc_mut(),
                    "固定値",
                    None,
                    if array { "{10;20}" } else { "42" },
                );
                let history = f.app.tabs[0].undo.len();
                apply(&mut f.app, "固定項目", "固定値");
                assert_eq!(
                    f.app.tabs[0].undo.len(),
                    history + 1,
                    "{kind}/{grouped}/{array}: {}",
                    f.app.status
                );
                apply(&mut f.app, "固定項目", "固定値");
                assert_eq!(f.app.tabs[0].undo.len(), history + 1);
                let _ = f.app.update(Message::Undo);
                let _ = f.app.update(Message::Redo);
                formats::save(f.app.doc_mut(), &f.path).unwrap();
                let reopened = formats::open(&f.path).unwrap();
                let Content::Sheets(sheets) = &reopened.content else {
                    panic!()
                };
                let source = sheets[0]
                    .chart_for_print((0, grouped))
                    .unwrap()
                    .shared_axis_series[0]
                    .source
                    .as_ref()
                    .unwrap();
                assert!(source.category_levels.is_none());
                assert_eq!(
                    source.literal_categories.as_ref().unwrap().len(),
                    if array { 2 } else { 1 }
                );
                assert_eq!(source.literal_categories.as_ref().unwrap()[&0], "東京");
                if let Some((part, bytes)) = drawing {
                    assert_eq!(reopened.package.as_ref().unwrap().parts[&part], bytes);
                }
                let xml = Package::read(&f.path).unwrap().get(&f.part).unwrap();
                assert!(
                    !String::from_utf8(xml.bytes())
                        .unwrap()
                        .contains("wxeleRenderPointsByRow")
                );
                let series = series_by_id(&xml, kind, "9");
                let reference = series
                    .child("cat")
                    .unwrap()
                    .child("multiLvlStrRef")
                    .unwrap();
                assert_eq!(reference.child("f").unwrap().text(), "固定項目");
                let cache = reference.child("multiLvlStrCache").unwrap();
                assert_eq!(
                    cache.child("ptCount").unwrap().attr("val"),
                    Some(if array { "2" } else { "1" })
                );
                assert_eq!(
                    cache
                        .elements()
                        .filter(|node| node.local() == "lvl")
                        .count(),
                    1
                );
                let before = serde_json::to_vec(f.app.doc()).unwrap();
                let history = f.app.tabs[0].undo.len();
                apply(
                    &mut f.app,
                    "固定項目",
                    if array { "定数名" } else { "値名" },
                );
                assert_eq!(serde_json::to_vec(f.app.doc()).unwrap(), before);
                assert_eq!(f.app.tabs[0].undo.len(), history);
            }
        }
    }
}

#[test]
fn additional_hierarchical_names_refresh_print_cache() {
    let mut f = fixture("lineChart", true);
    apply(&mut f.app, "階層名", "値名");
    assert_eq!(
        f.app.additional_chart_sources.ranges,
        ["階層名", "値名"],
        "{}",
        f.app.status
    );
    let Content::Sheets(sheets) = &mut f.app.doc_mut().content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 7).input = "更新した項目".into();
    f.app.doc_mut().recalculate();
    formats::save(f.app.doc_mut(), &f.path).unwrap();
    let xml = Package::read(&f.path).unwrap().get(&f.part).unwrap();
    let reference = xml
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("lineChart")
        .unwrap()
        .child("ser")
        .unwrap()
        .child("cat")
        .unwrap()
        .child("multiLvlStrRef")
        .unwrap();
    assert_eq!(reference.child("f").unwrap().text(), "階層名");
    let cache = reference.child("multiLvlStrCache").unwrap();
    assert_eq!(
        cache
            .elements()
            .filter(|node| node.local() == "lvl")
            .count(),
        2
    );
    assert!(
        String::from_utf8(cache.bytes())
            .unwrap()
            .contains("更新した項目")
    );
}

#[test]
fn additional_broken_reference_can_be_repaired() {
    let mut f = fixture("lineChart", false);
    let mut package = Package::read(&f.path).unwrap();
    let mut xml = package.get(&f.part).unwrap();
    let formula = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("lineChart")
        .unwrap()
        .child_mut("ser")
        .unwrap()
        .child_mut("val")
        .unwrap()
        .child_mut("numRef")
        .unwrap()
        .child_mut("f")
        .unwrap();
    formula.children = vec![Node::Text("#REF!".into())];
    package.put(&f.part, &xml);
    package.write(&f.path).unwrap();
    f.app.tabs[0].doc = formats::open(&f.path).unwrap();
    f.app.sync_additional_chart_sources();
    assert_eq!(f.app.additional_chart_sources.ranges[1], "#REF!");
    apply(&mut f.app, "項目名", "値名");
    assert_eq!(
        f.app.additional_chart_sources.ranges,
        ["項目名", "値名"],
        "{}",
        f.app.status
    );
    assert_eq!(
        chart(&f.app).shared_axis_series[0]
            .source
            .as_ref()
            .unwrap()
            .values
            .as_ref()
            .unwrap()
            .area,
        (1, 5, 4, 5)
    );
}

#[test]
fn additional_unknown_formula_elements_are_preserved_on_rejection() {
    let mut f = fixture("lineChart", false);
    let mut package = Package::read(&f.path).unwrap();
    let mut xml = package.get(&f.part).unwrap();
    let reference = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("lineChart")
        .unwrap()
        .child_mut("ser")
        .unwrap()
        .child_mut("val")
        .unwrap()
        .child_mut("numRef")
        .unwrap();
    reference
        .child_mut("f")
        .unwrap()
        .push(Element::new("e:keep"));
    package.put(&f.part, &xml);
    package.write(&f.path).unwrap();
    f.app.tabs[0].doc = formats::open(&f.path).unwrap();
    f.app.sync_additional_chart_sources();
    let before = serde_json::to_vec(f.app.doc()).unwrap();
    let history = f.app.tabs[0].undo.len();
    apply(&mut f.app, "項目名", "値名");
    assert_eq!(serde_json::to_vec(f.app.doc()).unwrap(), before);
    assert_eq!(f.app.tabs[0].undo.len(), history);
    assert!(f.app.status.contains("未知要素"), "{}", f.app.status);
}

#[test]
fn additional_secondary_axis_sources_keep_axes_and_primary() {
    for kind in ["lineChart", "areaChart", "barChart"] {
        let mut f = fixture_axis(kind, false, true);
        assert!(chart(&f.app).shared_axis_series[0].secondary_axis.is_some());
        let baseline = protected(f.app.doc(), &f.part);
        apply(&mut f.app, "項目名", "値名");
        assert_eq!(
            f.app.additional_chart_sources.ranges,
            ["項目名", "値名"],
            "{}",
            f.app.status
        );
        assert_eq!(protected(f.app.doc(), &f.part), baseline);
        assert!(chart(&f.app).shared_axis_series[0].secondary_axis.is_some());
        if let Some(directory) = std::env::var_os("WXELE_ADDITIONAL_SOURCES_ARTIFACTS") {
            let directory = PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            formats::save(
                f.app.doc_mut(),
                &directory.join(format!("追加系列-第2軸-{kind}.xlsx")),
            )
            .unwrap();
        }
    }
}

fn nested_group(f: &mut Fixture) -> String {
    let mut package = Package::read(&f.path).unwrap();
    let part = package
        .parts
        .keys()
        .find(|part| part.starts_with("xl/drawings/") && part.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut drawing = package.get(&part).unwrap();
    let anchor = drawing.elements_mut().next().unwrap();
    let mut frame = anchor.child("graphicFrame").unwrap().clone();
    let transform = frame.child_mut("xfrm").unwrap();
    transform.child_mut("ext").unwrap().set("cx", "6000000");
    transform.child_mut("ext").unwrap().set("cy", "4000000");
    let group = |id: u32| {
        formats::xml_for_structural_edit(&format!(r#"<xdr:grpSp xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><xdr:nvGrpSpPr><xdr:cNvPr id="{id}" name="入れ子のグループ"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr><xdr:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="6000000" cy="4000000"/><a:chOff x="0" y="0"/><a:chExt cx="6000000" cy="4000000"/></a:xfrm></xdr:grpSpPr></xdr:grpSp>"#)).unwrap()
    };
    let mut inner = group(901);
    inner.push(frame);
    let mut outer = group(902);
    outer.push(inner);
    let sibling = formats::xml_for_structural_edit(r#"<xdr:sp xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><xdr:nvSpPr><xdr:cNvPr id="903" name="保持する図形"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="5800000" y="0"/><a:ext cx="200000" cy="200000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="123456"/></a:solidFill></xdr:spPr></xdr:sp>"#).unwrap();
    outer.push(sibling);
    let client = anchor.child("clientData").unwrap().clone();
    anchor.remove("graphicFrame");
    anchor.remove("clientData");
    anchor.push(outer);
    anchor.push(client);
    package.put(&part, &drawing);
    package.write(&f.path).unwrap();
    f.app.tabs[0].doc = formats::open(&f.path).unwrap();
    let _ = f.app.update(Message::DrawingGroupSelect(0));
    let _ = f
        .app
        .update(Message::GroupChildChoice("chart-0: 複合グラフ".into()));
    assert_eq!(f.app.selected_chart_print_target(), Some((0, true)));
    if !selected_chart(&f.app).shared_axis_series.is_empty() {
        assert_eq!(
            f.app
                .additional_chart_sources
                .target
                .as_ref()
                .map(|target| target.series),
            Some(9)
        );
    }
    part
}
fn selected_chart(app: &App) -> &Chart {
    let Content::Sheets(sheets) = &app.doc().content else {
        panic!()
    };
    sheets[0]
        .chart_for_print(app.selected_chart_print_target().unwrap())
        .unwrap()
}

#[test]
fn additional_grouped_sources_preserve_nested_drawing_and_pending_style() {
    for secondary in [false, true] {
        for kind in ["lineChart", "areaChart", "barChart"] {
            let mut f = fixture_axis(kind, false, secondary);
            let drawing_part = nested_group(&mut f);
            let _ = f.app.update(Message::ChartSeriesName("主系列 🌸".into()));
            let _ = f.app.update(Message::ChartSeriesColor("#24568A".into()));
            let _ = f.app.update(Message::ApplyChartSeries);
            let staged = formats::materialize_sheet_edit(f.app.doc()).unwrap();
            let drawing = staged
                .package
                .as_ref()
                .unwrap()
                .get(&drawing_part)
                .unwrap()
                .bytes();
            let baseline = protected(f.app.doc(), &f.part);
            let history = f.app.tabs[0].undo.len();
            apply(&mut f.app, "項目名", "値名");
            assert_eq!(f.app.tabs[0].undo.len(), history + 1, "{}", f.app.status);
            assert_eq!(f.app.selected_chart_print_target(), Some((0, true)));
            assert_eq!(f.app.additional_chart_sources.ranges, ["項目名", "値名"]);
            assert_eq!(selected_chart(&f.app).series[0].name, "主系列 🌸");
            assert_eq!(protected(f.app.doc(), &f.part), baseline);
            let staged = formats::materialize_sheet_edit(f.app.doc()).unwrap();
            assert_eq!(
                staged
                    .package
                    .as_ref()
                    .unwrap()
                    .get(&drawing_part)
                    .unwrap()
                    .bytes(),
                drawing
            );
            assert_eq!(
                selected_chart(&f.app).shared_axis_series[0]
                    .source
                    .as_ref()
                    .unwrap()
                    .values
                    .as_ref()
                    .unwrap()
                    .area,
                (1, 5, 4, 5)
            );
            let _ = f.app.update(Message::Undo);
            assert!(f.app.additional_chart_sources.ranges[1].contains("C$1"));
            let _ = f.app.update(Message::Redo);
            assert_eq!(f.app.additional_chart_sources.ranges, ["項目名", "値名"]);
            formats::save(f.app.doc_mut(), &f.path).unwrap();
            let reopened = formats::open(&f.path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            assert_eq!(
                formats::charts::additional_chart_series_references(
                    &sheets[0].grouped_charts[0].chart,
                    9
                )
                .unwrap()
                .0,
                ["項目名", "値名"]
            );
            let mut engine = crate::layout::TextEngine::default();
            let pages = crate::layout::print_pages_for(
                f.app.doc(),
                &mut engine,
                crate::layout::PrintScope::Sheet(0),
            )
            .unwrap();
            assert_eq!(
                pages.len(),
                1,
                "グループ端の図形から白紙ページを生成しない: {kind}, secondary={secondary}"
            );
            if let Some(directory) = std::env::var_os("WXELE_ADDITIONAL_SOURCES_ARTIFACTS") {
                let directory = PathBuf::from(directory);
                std::fs::create_dir_all(&directory).unwrap();
                formats::save(
                    f.app.doc_mut(),
                    &directory.join(format!("入れ子の追加系列-{secondary}-{kind}.xlsx")),
                )
                .unwrap();
                for (index, page) in pages.iter().enumerate() {
                    let (width, height, rgba) = engine.raster(page, 1.5);
                    ::image::save_buffer(
                        directory
                            .join(format!("全印刷ページ-{secondary}-{kind}-{}.png", index + 1)),
                        &rgba,
                        width,
                        height,
                        ::image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
            }
        }
    }
}

#[test]
fn additional_grouped_sources_reject_old_frame_events() {
    let mut f = fixture("lineChart", false);
    let stale = f.app.additional_chart_sources.target.clone().unwrap();
    nested_group(&mut f);
    let before = serde_json::to_vec(f.app.doc()).unwrap();
    let ranges = f.app.additional_chart_sources.ranges.clone();
    f.app
        .edit_additional_chart_source(stale.clone(), 1, "値名".into());
    f.app.apply_additional_chart_source(stale);
    assert_eq!(serde_json::to_vec(f.app.doc()).unwrap(), before);
    assert_eq!(f.app.additional_chart_sources.ranges, ranges);
}

fn select_grouped(app: &mut App) {
    let _ = app.update(Message::DrawingGroupSelect(0));
    let _ = app.update(Message::GroupChildChoice("chart-0: 複合グラフ".into()));
    assert_eq!(app.selected_chart_print_target(), Some((0, true)));
}
fn grouped_anchor(doc: &Document, sheet: usize) -> DrawingAnchor {
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    sheets[sheet].grouped_charts[0].group_anchor.clone()
}
#[test]
fn grouped_chart_row_and_column_edits_preserve_sources_styles_and_undo() {
    for secondary in [false, true] {
        for kind in ["lineChart", "areaChart", "barChart"] {
            let mut f = fixture_axis(kind, false, secondary);
            nested_group(&mut f);
            apply(&mut f.app, "項目名", "値名");
            let _ = f
                .app
                .update(Message::ChartSeriesName("保持する主系列 🌸".into()));
            let _ = f.app.update(Message::ChartSeriesColor("#24568A".into()));
            let _ = f.app.update(Message::ApplyChartSeries);
            let original_anchor = grouped_anchor(f.app.doc(), 0);
            let _ = f.app.update(Message::GridSelect(2, 1));
            let history = f.app.tabs[0].undo.len();
            let _ = f.app.update(Message::EditRows(false));
            assert_eq!(f.app.tabs[0].undo.len(), history + 1, "{}", f.app.status);
            select_grouped(&mut f.app);
            let chart = selected_chart(&f.app);
            assert_eq!(chart.series[0].name, "保持する主系列 🌸");
            assert_eq!(
                chart.shared_axis_series[0]
                    .source
                    .as_ref()
                    .unwrap()
                    .values
                    .as_ref()
                    .unwrap()
                    .area,
                (1, 5, 5, 5)
            );
            assert_eq!(
                formats::charts::additional_chart_series_references(chart, 9)
                    .unwrap()
                    .0,
                ["項目名", "値名"]
            );
            let DrawingAnchor::OneCell { from, .. } = grouped_anchor(f.app.doc(), 0) else {
                panic!()
            };
            assert_eq!(from.row, 9);
            if let Some(directory) = std::env::var_os("WXELE_GROUPED_SHEET_EDITS_ARTIFACTS") {
                let directory = PathBuf::from(directory);
                std::fs::create_dir_all(&directory).unwrap();
                let mut exported = f.app.doc().clone();
                formats::save(
                    &mut exported,
                    &directory.join(format!("入れ子の行挿入-{secondary}-{kind}.xlsx")),
                )
                .unwrap();
            }
            let _ = f.app.update(Message::Undo);
            assert_eq!(grouped_anchor(f.app.doc(), 0), original_anchor);
            let _ = f.app.update(Message::Redo);
            select_grouped(&mut f.app);
            let _ = f.app.update(Message::GridSelect(1, 2));
            let _ = f.app.update(Message::EditColumns(false));
            select_grouped(&mut f.app);
            assert_eq!(
                selected_chart(&f.app).shared_axis_series[0]
                    .source
                    .as_ref()
                    .unwrap()
                    .values
                    .as_ref()
                    .unwrap()
                    .area,
                (1, 6, 5, 6)
            );
            let _ = f.app.update(Message::GridSelect(1, 2));
            let _ = f.app.update(Message::EditColumns(true));
            let _ = f.app.update(Message::GridSelect(2, 1));
            let _ = f.app.update(Message::EditRows(true));
            formats::save(f.app.doc_mut(), &f.path).unwrap();
            let doc = formats::open(&f.path).unwrap();
            assert_eq!(grouped_anchor(&doc, 0), original_anchor);
            let Content::Sheets(sheets) = &doc.content else {
                panic!()
            };
            assert_eq!(sheets[0].grouped_shapes.len(), 1);
            assert_eq!(
                sheets[0].grouped_charts[0].chart.series[0].name,
                "保持する主系列 🌸"
            );
            assert_eq!(
                sheets[0].grouped_charts[0].chart.shared_axis_series[0]
                    .source
                    .as_ref()
                    .unwrap()
                    .values
                    .as_ref()
                    .unwrap()
                    .area,
                (1, 5, 4, 5)
            );
        }
    }
}

#[test]
fn deleting_an_entire_group_anchor_removes_all_members_and_chart_assets() {
    use crate::sheet_edit::{self, Action, Axis};
    let mut f = fixture("lineChart", false);
    let drawing_part = nested_group(&mut f);
    let mut package = Package::read(&f.path).unwrap();
    let mut drawing = package.get(&drawing_part).unwrap();
    let anchor = drawing.elements_mut().next().unwrap();
    anchor.name = "xdr:twoCellAnchor".into();
    for tag in ["from", "to", "ext", "pos"] {
        anchor.remove(tag);
    }
    for (tag, row, col) in [("to", 9, 8), ("from", 7, 0)] {
        let mut marker = anchor.new_child(tag);
        for (field, value) in [("col", col), ("colOff", 0), ("row", row), ("rowOff", 0)] {
            marker.push(marker.value_child(field, &value.to_string()));
        }
        anchor.children.insert(0, Node::Element(marker));
    }
    package.put(&drawing_part, &drawing);
    package.write(&f.path).unwrap();
    let mut doc = formats::open(&f.path).unwrap();
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Delete, 8, 2).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert!(sheets[0].grouped_charts.is_empty());
    assert!(sheets[0].grouped_shapes.is_empty());
    assert!(!doc.package.as_ref().unwrap().parts.contains_key(&f.part));
    formats::save(&mut doc, &f.path).unwrap();
    let doc = formats::open(&f.path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert!(sheets[0].grouped_charts.is_empty());
    assert!(sheets[0].grouped_shapes.is_empty());
}

#[test]
fn grouped_row_edits_reject_unknown_members_and_overflow_atomically() {
    use crate::sheet_edit::{self, Action, Axis};
    for unknown in [false, true] {
        let mut f = fixture("lineChart", false);
        let drawing_part = nested_group(&mut f);
        let mut package = Package::read(&f.path).unwrap();
        let mut drawing = package.get(&drawing_part).unwrap();
        let anchor = drawing.elements_mut().next().unwrap();
        if unknown {
            anchor
                .child_mut("grpSp")
                .unwrap()
                .push(Element::new("xdr:unsupportedObject"));
        } else {
            anchor
                .child_mut("from")
                .unwrap()
                .child_mut("row")
                .unwrap()
                .children = vec![Node::Text("1048575".into())];
        }
        package.put(&drawing_part, &drawing);
        package.write(&f.path).unwrap();
        let mut doc = formats::open(&f.path).unwrap();
        let before = serde_json::to_vec(&doc).unwrap();
        assert!(sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 1, 1).is_err());
        assert_eq!(serde_json::to_vec(&doc).unwrap(), before);
    }
}

#[test]
fn grouped_chart_on_another_sheet_follows_data_edits_without_moving_its_anchor() {
    use crate::sheet_edit::{self, Action, Axis};
    let mut f = fixture("lineChart", false);
    nested_group(&mut f);
    let Content::Sheets(sheets) = &mut f.app.doc_mut().content else {
        panic!()
    };
    sheets.push(Sheet::new("グラフ"));
    formats::save(f.app.doc_mut(), &f.path).unwrap();
    let Content::Sheets(sheets) = &f.app.doc().content else {
        panic!()
    };
    let data_part = sheets[0].source_part.clone().unwrap();
    let owner_part = sheets[1].source_part.clone().unwrap();
    let mut package = Package::read(&f.path).unwrap();
    let mut data = package.get(&data_part).unwrap();
    let mut owner = package.get(&owner_part).unwrap();
    let link = data.child("drawing").unwrap().clone();
    let id = link.attr("r:id").unwrap().to_owned();
    data.remove("drawing");
    owner.ensure_namespace(
        "r",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    );
    owner.push(link);
    let data_rels = formats::relpath(&data_part);
    let mut rels = package.get(&data_rels).unwrap();
    let drawing_link = rels
        .elements()
        .find(|rel| rel.attr("Id") == Some(&id))
        .unwrap()
        .clone();
    rels.children
        .retain(|node| !matches!(node, Node::Element(rel) if rel.attr("Id") == Some(&id)));
    let owner_rels = formats::relpath(&owner_part);
    let mut target_rels = Element::new("Relationships").with(
        "xmlns",
        "http://schemas.openxmlformats.org/package/2006/relationships",
    );
    target_rels.push(drawing_link);
    package.put(&data_part, &data);
    package.put(&owner_part, &owner);
    package.put(&data_rels, &rels);
    package.put(&owner_rels, &target_rels);
    package.write(&f.path).unwrap();
    let mut doc = formats::open(&f.path).unwrap();
    let anchor = grouped_anchor(&doc, 1);
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
    assert_eq!(grouped_anchor(&doc, 1), anchor);
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    let part = sheets[1].grouped_charts[0]
        .chart
        .source_part
        .as_ref()
        .unwrap();
    let xml = doc.package.as_ref().unwrap().get(part).unwrap();
    let formula = xml
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("lineChart")
        .unwrap()
        .child("ser")
        .unwrap()
        .child("val")
        .unwrap()
        .child("numRef")
        .unwrap()
        .child("f")
        .unwrap()
        .text();
    assert!(formula.contains("$C$5"), "{formula}");
    formats::save(&mut doc, &f.path).unwrap();
    let doc = formats::open(&f.path).unwrap();
    assert_eq!(grouped_anchor(&doc, 1), anchor);
}

fn shared_drawing_fixture(grouped: bool, named: bool) -> Fixture {
    let mut f = fixture("lineChart", false);
    if grouped {
        nested_group(&mut f);
    }
    if named {
        apply(&mut f.app, "項目名", "値名");
    }
    let Content::Sheets(sheets) = &mut f.app.doc_mut().content else {
        panic!()
    };
    sheets.push(Sheet::new("共有先"));
    sheets[1].print.fit_width = true;
    sheets[1].print.fit_pages = Some([1, 0]);
    define(f.app.doc_mut(), "値名", Some(1), "Sheet1!$C$1:$C$4");
    formats::save(f.app.doc_mut(), &f.path).unwrap();
    let Content::Sheets(sheets) = &f.app.doc().content else {
        panic!()
    };
    let original = sheets[0].source_part.as_ref().unwrap();
    let owner = sheets[1].source_part.as_ref().unwrap();
    let mut package = Package::read(&f.path).unwrap();
    let source = package.get(original).unwrap();
    let mut destination = package.get(owner).unwrap();
    destination.ensure_namespace(
        "r",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    );
    destination.push(source.child("drawing").unwrap().clone());
    package.put(owner, &destination);
    let relationships = package.get(&formats::relpath(original)).unwrap();
    package.put(&formats::relpath(owner), &relationships);
    package.write(&f.path).unwrap();
    f.app.tabs[0].doc = formats::open(&f.path).unwrap();
    f
}
fn owned_chart(doc: &Document, index: usize, grouped: bool) -> &Chart {
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    sheets[index].chart_for_print((0, grouped)).unwrap()
}
fn owner_drawing(doc: &Document, index: usize) -> String {
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    let owner = sheets[index].source_part.as_deref().unwrap();
    let package = doc.package.as_ref().unwrap();
    let root = package.get(owner).unwrap();
    let id = root.child("drawing").unwrap().attr("r:id").unwrap();
    let rels = package.get(&formats::relpath(owner)).unwrap();
    let target = rels
        .elements()
        .find(|rel| rel.attr("Id") == Some(id))
        .unwrap()
        .attr("Target")
        .unwrap();
    formats::resolve_part(owner, target).unwrap()
}
#[test]
fn shared_drawings_are_isolated_before_rows_and_columns_are_edited() {
    use crate::sheet_edit::{self, Action, Axis};
    for grouped in [false, true] {
        let f = shared_drawing_fixture(grouped, true);
        let mut doc = f.app.doc().clone();
        let other_anchor = if grouped {
            grouped_anchor(&doc, 1)
        } else {
            owned_chart(&doc, 1, false).anchor.clone().unwrap()
        };
        assert_eq!(owner_drawing(&doc, 0), owner_drawing(&doc, 1));
        assert_eq!(
            owned_chart(&doc, 0, grouped).source_part,
            owned_chart(&doc, 1, grouped).source_part
        );
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        for (index, title) in [(0, "編集側の題名"), (1, "共有先の題名")] {
            let chart = if grouped {
                &mut sheets[index].grouped_charts[0].chart
            } else {
                &mut sheets[index].charts[0]
            };
            chart.title = title.into();
            chart.edits.title = true;
        }
        sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
        assert_ne!(owner_drawing(&doc, 0), owner_drawing(&doc, 1));
        assert_ne!(
            owned_chart(&doc, 0, grouped).source_part,
            owned_chart(&doc, 1, grouped).source_part
        );
        assert_eq!(owned_chart(&doc, 0, grouped).title, "編集側の題名");
        assert_eq!(owned_chart(&doc, 1, grouped).title, "共有先の題名");
        let unchanged = if grouped {
            grouped_anchor(&doc, 1)
        } else {
            owned_chart(&doc, 1, false).anchor.clone().unwrap()
        };
        assert_eq!(unchanged, other_anchor);
        assert_eq!(
            owned_chart(&doc, 0, grouped).shared_axis_series[0]
                .source
                .as_ref()
                .unwrap()
                .values
                .as_ref()
                .unwrap()
                .area,
            (1, 5, 5, 5)
        );
        assert_eq!(
            owned_chart(&doc, 1, grouped).shared_axis_series[0]
                .source
                .as_ref()
                .unwrap()
                .values
                .as_ref()
                .unwrap()
                .area,
            (1, 3, 5, 3)
        );
        sheet_edit::apply(&mut doc, 1, Axis::Column, Action::Insert, 1, 1).unwrap();
        let other = if grouped {
            grouped_anchor(&doc, 1)
        } else {
            owned_chart(&doc, 1, false).anchor.clone().unwrap()
        };
        let DrawingAnchor::OneCell { from, .. } = other else {
            panic!()
        };
        assert_eq!(from.column, 2);
        let first = if grouped {
            grouped_anchor(&doc, 0)
        } else {
            owned_chart(&doc, 0, false).anchor.clone().unwrap()
        };
        let DrawingAnchor::OneCell { from, .. } = first else {
            panic!()
        };
        assert_eq!((from.row, from.column), (9, 1));
        let mut saved = doc.clone();
        formats::save(&mut saved, &f.path).unwrap();
        let reopened = formats::open(&f.path).unwrap();
        assert_eq!(owned_chart(&reopened, 0, grouped).title, "編集側の題名");
        assert_eq!(owned_chart(&reopened, 1, grouped).title, "共有先の題名");
        assert_ne!(owner_drawing(&reopened, 0), owner_drawing(&reopened, 1));
        if let Some(directory) = std::env::var_os("WXELE_SHARED_DRAWINGS_ARTIFACTS") {
            let directory = PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            for (index, name) in [(0, "Sheet1"), (1, "共有先")] {
                let mut exported = reopened.clone();
                exported.active_sheet_name = Some(name.into());
                formats::save(
                    &mut exported,
                    &directory.join(format!("描画の分離-{grouped}-{index}.xlsx")),
                )
                .unwrap();
            }
        }
    }
}

#[test]
fn removing_a_flat_anchor_reindexes_and_preserves_the_following_group() {
    use crate::sheet_edit::{self, Action, Axis};
    let mut f = fixture("lineChart", false);
    let drawing_part = nested_group(&mut f);
    let mut package = Package::read(&f.path).unwrap();
    let mut drawing = package.get(&drawing_part).unwrap();
    let mut sibling = drawing
        .elements()
        .next()
        .unwrap()
        .child("grpSp")
        .unwrap()
        .child("sp")
        .unwrap()
        .clone();
    sibling
        .child_mut("nvSpPr")
        .unwrap()
        .child_mut("cNvPr")
        .unwrap()
        .set("id", "1903");
    let mut anchor = drawing.new_child("twoCellAnchor");
    for (tag, row, col) in [("from", 0, 0), ("to", 1, 1)] {
        let mut marker = anchor.new_child(tag);
        for (field, value) in [("col", col), ("colOff", 0), ("row", row), ("rowOff", 0)] {
            marker.push(marker.value_child(field, &value.to_string()));
        }
        anchor.push(marker);
    }
    anchor.push(sibling);
    anchor.push(anchor.new_child("clientData"));
    drawing.children.insert(0, Node::Element(anchor));
    package.put(&drawing_part, &drawing);
    package.write(&f.path).unwrap();
    let mut doc = formats::open(&f.path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].shapes.len(), 1);
    assert_eq!(sheets[0].grouped_charts[0].chart.z_order, 1);
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Delete, 1, 1).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert!(sheets[0].shapes.is_empty());
    assert_eq!(sheets[0].grouped_charts[0].chart.z_order, 0);
    assert_eq!(sheets[0].grouped_shapes.len(), 1);
    let DrawingAnchor::OneCell { from, .. } = grouped_anchor(&doc, 0) else {
        panic!()
    };
    assert_eq!(from.row, 7);
    assert_eq!(
        sheets[0].grouped_charts[0].chart.shared_axis_series[0]
            .source
            .as_ref()
            .unwrap()
            .values
            .as_ref()
            .unwrap()
            .area,
        (1, 3, 3, 3)
    );
    formats::save(&mut doc, &f.path).unwrap();
    let doc = formats::open(&f.path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].grouped_charts[0].chart.z_order, 0);
    assert_eq!(sheets[0].grouped_shapes.len(), 1);
}

#[test]
fn shared_chart_dependencies_are_cloned_with_their_relationships_and_types() {
    use crate::sheet_edit::{self, Action, Axis};
    let f = shared_drawing_fixture(true, true);
    let mut package = Package::read(&f.path).unwrap();
    let dependency = "xl/printerSettings/ownership.bin";
    package
        .parts
        .insert(dependency.into(), b"opaque printer settings".to_vec());
    formats::add_type(
        &mut package,
        &format!("/{dependency}"),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.printerSettings",
    )
    .unwrap();
    let mut rels = Element::new("Relationships").with(
        "xmlns",
        "http://schemas.openxmlformats.org/package/2006/relationships",
    );
    rels.push(rels.new_child("Relationship").with("Id", "printer").with("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/printerSettings").with("Target", "../printerSettings/ownership.bin"));
    rels.push(
        rels.new_child("Relationship")
            .with("Id", "link")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink",
            )
            .with("Target", "https://example.invalid/保持")
            .with("TargetMode", "External"),
    );
    package.put(&formats::relpath(&f.part), &rels);
    package.write(&f.path).unwrap();
    let mut doc = formats::open(&f.path).unwrap();
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
    let copied_chart = owned_chart(&doc, 1, true).source_part.as_ref().unwrap();
    let package = doc.package.as_ref().unwrap();
    let rels = package.get(&formats::relpath(copied_chart)).unwrap();
    let target = rels
        .elements()
        .find(|rel| rel.attr("Id") == Some("printer"))
        .unwrap()
        .attr("Target")
        .unwrap();
    let target = formats::resolve_part(copied_chart, target).unwrap();
    assert_ne!(target, dependency);
    assert_eq!(package.parts[&target], package.parts[dependency]);
    let types = package.get("[Content_Types].xml").unwrap();
    assert!(
        types
            .elements()
            .any(|entry| entry.attr("PartName") == Some(&format!("/{target}")))
    );
    let external = rels
        .elements()
        .find(|rel| rel.attr("Id") == Some("link"))
        .unwrap();
    assert_eq!(
        external.attr("Target"),
        Some("https://example.invalid/保持")
    );
    assert_eq!(external.attr("TargetMode"), Some("External"));
}

#[test]
fn failure_after_shared_drawing_isolation_leaves_the_document_unchanged() {
    use crate::sheet_edit::{self, Action, Axis};
    let f = shared_drawing_fixture(true, true);
    let mut doc = f.app.doc().clone();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(1_048_576, 1).input = "末尾".into();
    let before = serde_json::to_vec(&doc).unwrap();
    let package = doc.package.as_ref().unwrap().parts.clone();
    assert!(sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 1, 1).is_err());
    assert_eq!(serde_json::to_vec(&doc).unwrap(), before);
    assert_eq!(doc.package.as_ref().unwrap().parts, package);
    assert_eq!(owner_drawing(&doc, 0), owner_drawing(&doc, 1));
}

#[test]
fn shared_charts_in_separate_drawings_are_isolated_without_moving_the_other_sheet() {
    use crate::sheet_edit::{self, Action, Axis};
    let f = shared_drawing_fixture(true, true);
    let doc = formats::isolate_shared_drawings(f.app.doc())
        .unwrap()
        .unwrap();
    let first_chart = owned_chart(&doc, 0, true)
        .source_part
        .as_ref()
        .unwrap()
        .clone();
    let other_drawing = owner_drawing(&doc, 1);
    let mut package = doc.package.as_ref().unwrap().as_ref().clone();
    let mut rels = package.get(&formats::relpath(&other_drawing)).unwrap();
    rels.elements_mut()
        .find(|rel| {
            rel.attr("Type")
                .is_some_and(|kind| kind.ends_with("/chart"))
        })
        .unwrap()
        .set("Target", &format!("/{first_chart}"));
    package.put(&formats::relpath(&other_drawing), &rels);
    let mut doc = formats::reload_sheet_edit(&doc, package).unwrap();
    let other_anchor = grouped_anchor(&doc, 1);
    assert_eq!(
        owned_chart(&doc, 0, true).source_part,
        owned_chart(&doc, 1, true).source_part
    );
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
    assert_ne!(
        owned_chart(&doc, 0, true).source_part,
        owned_chart(&doc, 1, true).source_part
    );
    assert_eq!(owner_drawing(&doc, 1), other_drawing);
    assert_eq!(grouped_anchor(&doc, 1), other_anchor);
}

#[test]
fn deleting_one_isolated_group_preserves_the_other_sheet_and_chart_assets() {
    use crate::sheet_edit::{self, Action, Axis};
    let f = shared_drawing_fixture(true, true);
    let drawing_part = owner_drawing(f.app.doc(), 0);
    let mut package = Package::read(&f.path).unwrap();
    let mut drawing = package.get(&drawing_part).unwrap();
    let anchor = drawing.elements_mut().next().unwrap();
    anchor.name = "xdr:twoCellAnchor".into();
    for tag in ["from", "to", "ext", "pos"] {
        anchor.remove(tag);
    }
    for (tag, row, col) in [("to", 9, 8), ("from", 7, 0)] {
        let mut marker = anchor.new_child(tag);
        for (field, value) in [("col", col), ("colOff", 0), ("row", row), ("rowOff", 0)] {
            marker.push(marker.value_child(field, &value.to_string()));
        }
        anchor.children.insert(0, Node::Element(marker));
    }
    package.put(&drawing_part, &drawing);
    package.write(&f.path).unwrap();
    let mut doc = formats::open(&f.path).unwrap();
    let other_anchor = grouped_anchor(&doc, 1);
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Delete, 8, 2).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert!(sheets[0].grouped_charts.is_empty());
    assert!(sheets[0].grouped_shapes.is_empty());
    assert_eq!(grouped_anchor(&doc, 1), other_anchor);
    let remaining = sheets[1].grouped_charts[0]
        .chart
        .source_part
        .as_ref()
        .unwrap();
    assert!(doc.package.as_ref().unwrap().parts.contains_key(remaining));
    formats::save(&mut doc, &f.path).unwrap();
    let doc = formats::open(&f.path).unwrap();
    assert_eq!(grouped_anchor(&doc, 1), other_anchor);
}

#[test]
fn shared_drawing_isolation_and_geometry_are_one_undoable_gui_action() {
    let mut f = shared_drawing_fixture(true, true);
    let before = grouped_anchor(f.app.doc(), 0);
    let other = grouped_anchor(f.app.doc(), 1);
    let _ = f.app.update(Message::GridSelect(2, 1));
    let history = f.app.tabs[0].undo.len();
    let _ = f.app.update(Message::EditRows(false));
    assert_eq!(f.app.tabs[0].undo.len(), history + 1, "{}", f.app.status);
    assert_ne!(owner_drawing(f.app.doc(), 0), owner_drawing(f.app.doc(), 1));
    assert_ne!(grouped_anchor(f.app.doc(), 0), before);
    assert_eq!(grouped_anchor(f.app.doc(), 1), other);
    let _ = f.app.update(Message::Undo);
    assert_eq!(owner_drawing(f.app.doc(), 0), owner_drawing(f.app.doc(), 1));
    assert_eq!(grouped_anchor(f.app.doc(), 0), before);
    let _ = f.app.update(Message::Redo);
    assert_ne!(owner_drawing(f.app.doc(), 0), owner_drawing(f.app.doc(), 1));
    assert_ne!(
        owned_chart(f.app.doc(), 0, true).source_part,
        owned_chart(f.app.doc(), 1, true).source_part
    );
    assert_eq!(grouped_anchor(f.app.doc(), 1), other);
    formats::save(f.app.doc_mut(), &f.path).unwrap();
    let doc = formats::open(&f.path).unwrap();
    assert_ne!(owner_drawing(&doc, 0), owner_drawing(&doc, 1));
    assert_eq!(grouped_anchor(&doc, 1), other);
}

fn select_owned_chart(app: &mut App, owner: usize, grouped: bool) {
    app.sheet = owner;
    if grouped {
        select_grouped(app);
    } else {
        let _ = app.update(Message::ChartSelect(0));
    }
}
#[test]
fn direct_shared_chart_titles_and_series_formatting_save_independently() {
    for grouped in [false, true] {
        let mut f = shared_drawing_fixture(grouped, true);
        select_owned_chart(&mut f.app, 0, grouped);
        let other_name = owned_chart(f.app.doc(), 1, grouped).series[0].name.clone();
        let other_color = owned_chart(f.app.doc(), 1, grouped).series[0].color;
        let _ = f
            .app
            .update(Message::ChartTitleDraft("直接編集の題名 🌸".into()));
        let _ = f.app.update(Message::ApplyChartTitle);
        assert_eq!(
            owned_chart(f.app.doc(), 0, grouped).title,
            "直接編集の題名 🌸",
            "{}",
            f.app.status
        );
        let _ = f
            .app
            .update(Message::ChartSeriesName("直接編集の主系列".into()));
        let _ = f.app.update(Message::ChartSeriesColor("#24568A".into()));
        let _ = f.app.update(Message::ApplyChartSeries);
        assert_eq!(
            owned_chart(f.app.doc(), 0, grouped).series[0].name,
            "直接編集の主系列",
            "{}",
            f.app.status
        );
        let history = f.app.tabs[0].undo.len();
        let _ = f.app.update(Message::Save);
        assert!(f.app.status.starts_with("保存しました"), "{}", f.app.status);
        assert_eq!(f.app.tabs[0].undo.len(), history);
        let doc = formats::open(&f.path).unwrap();
        assert_ne!(owner_drawing(&doc, 0), owner_drawing(&doc, 1));
        assert_eq!(owned_chart(&doc, 0, grouped).title, "直接編集の題名 🌸");
        assert_eq!(
            owned_chart(&doc, 0, grouped).series[0].color,
            [36, 86, 138, 255]
        );
        assert_eq!(owned_chart(&doc, 1, grouped).title, "複合グラフ");
        assert_eq!(owned_chart(&doc, 1, grouped).series[0].name, other_name);
        assert_eq!(owned_chart(&doc, 1, grouped).series[0].color, other_color);
        if let Some(directory) = std::env::var_os("WXELE_SHARED_DIRECT_ARTIFACTS") {
            let directory = PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            for (owner, name) in [(0, "Sheet1"), (1, "共有先")] {
                let mut exported = doc.clone();
                exported.active_sheet_name = Some(name.into());
                formats::save(
                    &mut exported,
                    &directory.join(format!("共有の書式編集-{grouped}-{owner}.xlsx")),
                )
                .unwrap();
            }
        }
    }
}
#[test]
fn direct_shared_additional_sources_isolate_and_undo_without_changing_the_other_owner() {
    for grouped in [false, true] {
        let mut f = shared_drawing_fixture(grouped, true);
        select_owned_chart(&mut f.app, 1, grouped);
        let qualified = format!("'{}'!値名", f.app.doc().title.replace('\'', "''"));
        let history = f.app.tabs[0].undo.len();
        apply(&mut f.app, "項目名", &qualified);
        assert_eq!(f.app.tabs[0].undo.len(), history + 1, "{}", f.app.status);
        assert_ne!(owner_drawing(f.app.doc(), 0), owner_drawing(f.app.doc(), 1));
        assert_eq!(
            owned_chart(f.app.doc(), 0, grouped).shared_axis_series[0]
                .source
                .as_ref()
                .unwrap()
                .values
                .as_ref()
                .unwrap()
                .area,
            (1, 5, 4, 5)
        );
        assert_eq!(
            owned_chart(f.app.doc(), 1, grouped).shared_axis_series[0]
                .source
                .as_ref()
                .unwrap()
                .values
                .as_ref()
                .unwrap()
                .area,
            (1, 4, 4, 4)
        );
        assert_eq!(
            formats::charts::additional_chart_series_references(
                owned_chart(f.app.doc(), 0, grouped),
                9
            )
            .unwrap()
            .0[1],
            "値名"
        );
        assert_eq!(
            formats::charts::additional_chart_series_references(
                owned_chart(f.app.doc(), 1, grouped),
                9
            )
            .unwrap()
            .0[1],
            qualified
        );
        let _ = f.app.update(Message::Undo);
        assert_eq!(owner_drawing(f.app.doc(), 0), owner_drawing(f.app.doc(), 1));
        let _ = f.app.update(Message::Redo);
        assert_ne!(owner_drawing(f.app.doc(), 0), owner_drawing(f.app.doc(), 1));
        assert_eq!(
            owned_chart(f.app.doc(), 1, grouped).shared_axis_series[0]
                .source
                .as_ref()
                .unwrap()
                .values
                .as_ref()
                .unwrap()
                .area,
            (1, 4, 4, 4)
        );
        let doc = if grouped {
            formats::save(f.app.doc_mut(), &f.path).unwrap();
            formats::open(&f.path).unwrap()
        } else {
            select_owned_chart(&mut f.app, 1, false);
            let destination = f.path.with_extension("saved-as.xlsx");
            f.app.path = destination.to_string_lossy().into_owned();
            let _ = f.app.update(Message::Save);
            assert!(f.app.status.starts_with("保存しました"), "{}", f.app.status);
            assert_eq!(
                f.app.additional_chart_sources.ranges[1],
                qualified.replace(
                    f.path.file_name().unwrap().to_str().unwrap(),
                    destination.file_name().unwrap().to_str().unwrap()
                )
            );
            let doc = formats::open(&destination).unwrap();
            std::fs::remove_file(destination).unwrap();
            doc
        };
        assert_eq!(
            owned_chart(&doc, 1, grouped).shared_axis_series[0]
                .source
                .as_ref()
                .unwrap()
                .values
                .as_ref()
                .unwrap()
                .area,
            (1, 4, 4, 4)
        );
        if let Some(directory) = std::env::var_os("WXELE_SHARED_DIRECT_ARTIFACTS") {
            let directory = PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            for (owner, name) in [(0, "Sheet1"), (1, "共有先")] {
                let mut exported = doc.clone();
                exported.active_sheet_name = Some(name.into());
                formats::save(
                    &mut exported,
                    &directory.join(format!("共有の直接編集-{grouped}-{owner}.xlsx")),
                )
                .unwrap();
            }
        }
    }
}
#[test]
fn a_failed_shared_save_retains_pending_edits_and_the_original_package() {
    let mut f = shared_drawing_fixture(true, true);
    select_grouped(&mut f.app);
    let _ = f
        .app
        .update(Message::ChartTitleDraft("保存前の変更".into()));
    let _ = f.app.update(Message::ApplyChartTitle);
    let before = serde_json::to_vec(f.app.doc()).unwrap();
    let parts = f.app.doc().package.as_ref().unwrap().parts.clone();
    let original = std::fs::read(&f.path).unwrap();
    let missing = std::env::temp_dir()
        .join(format!("wxele-missing-save-{}", new_chart_id()))
        .join("保存先.xlsx");
    assert!(formats::save(f.app.doc_mut(), &missing).is_err());
    assert_eq!(serde_json::to_vec(f.app.doc()).unwrap(), before);
    assert_eq!(f.app.doc().package.as_ref().unwrap().parts, parts);
    assert_eq!(std::fs::read(&f.path).unwrap(), original);
    assert_eq!(owner_drawing(f.app.doc(), 0), owner_drawing(f.app.doc(), 1));
}

#[test]
fn shared_foreign_chart_identity_and_unapplied_inputs_survive_save() {
    let mut f = shared_drawing_fixture(false, true);
    let mut package = Package::read(&f.path).unwrap();
    let mut xml = package.get(&f.part).unwrap();
    if let Some(extensions) = xml.child_mut("extLst") {
        extensions.children.retain(|node| !matches!(node, Node::Element(entry) if entry.attr("uri") == Some("urn:wxele:chart-identity:1")));
    }
    package.put(&f.part, &xml);
    package.write(&f.path).unwrap();
    f.app.tabs[0].doc = formats::open(&f.path).unwrap();
    select_owned_chart(&mut f.app, 1, false);
    let identity = owned_chart(f.app.doc(), 1, false).id.clone();
    assert_eq!(identity, f.part);
    let target = f.app.additional_chart_sources.target.clone().unwrap();
    f.app
        .edit_additional_chart_source(target, 1, "Sheet1!D1:D4".into());
    let history = f.app.tabs[0].undo.len();
    let _ = f.app.update(Message::Save);
    assert!(f.app.status.starts_with("保存しました"), "{}", f.app.status);
    assert_eq!(f.app.tabs[0].undo.len(), history);
    assert_eq!(owned_chart(f.app.doc(), 1, false).id, identity);
    assert_ne!(
        owned_chart(f.app.doc(), 1, false).source_part.as_deref(),
        Some(identity.as_str())
    );
    assert_eq!(f.app.additional_chart_sources.ranges[1], "Sheet1!D1:D4");
    let target = f.app.additional_chart_sources.target.clone().unwrap();
    assert!(target.matches(&f.app));
    f.app
        .edit_additional_chart_source(target, 1, "Sheet1!E1:E4".into());
    assert_eq!(f.app.additional_chart_sources.ranges[1], "Sheet1!E1:E4");
}

fn locally_shared_fixture(mode: u8) -> Fixture {
    let mut f = fixture("lineChart", false);
    let drawing_part = if mode != 0 {
        nested_group(&mut f)
    } else {
        owner_drawing(f.app.doc(), 0)
    };
    let mut package = Package::read(&f.path).unwrap();
    let mut drawing = package.get(&drawing_part).unwrap();
    fn renumber(node: &mut Element) {
        if node.local() == "cNvPr" {
            let id = node.attr("id").unwrap().parse::<u32>().unwrap() + 2000;
            node.set("id", &id.to_string());
        }
        for child in node.elements_mut() {
            renumber(child);
        }
    }
    if mode == 2 {
        let inner = drawing
            .elements_mut()
            .next()
            .unwrap()
            .child_mut("grpSp")
            .unwrap()
            .child_mut("grpSp")
            .unwrap();
        let mut frame = inner.child("graphicFrame").unwrap().clone();
        renumber(&mut frame);
        inner.push(frame);
    } else {
        let mut anchor = drawing.elements().next().unwrap().clone();
        renumber(&mut anchor);
        if let Some(from) = anchor.child_mut("from") {
            let row = from.child_mut("row").unwrap();
            row.children = vec![Node::Text("26".into())];
        }
        drawing.push(anchor);
    }
    package.put(&drawing_part, &drawing);
    package.write(&f.path).unwrap();
    f.app.tabs[0].doc = formats::open(&f.path).unwrap();
    let Content::Sheets(sheets) = &f.app.doc().content else {
        panic!()
    };
    assert_eq!(
        if mode == 0 {
            sheets[0].charts.len()
        } else {
            sheets[0].grouped_charts.len()
        },
        2
    );
    f
}
fn select_local_copy(app: &mut App, mode: u8) {
    if mode == 0 {
        let _ = app.update(Message::ChartSelect(1));
    } else {
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        let member = &sheets[0].grouped_charts[1];
        let group = member.chart.z_order;
        let order = member.order;
        let _ = app.update(Message::DrawingGroupSelect(group));
        let _ = app.update(Message::GroupChildChoice(format!("chart-{order}: グラフ")));
    }
    assert_eq!(app.selected_chart_print_target(), Some((1, mode != 0)));
}
fn local_chart(doc: &Document, mode: u8, index: usize) -> &Chart {
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    sheets[0].chart_for_print((index, mode != 0)).unwrap()
}
#[test]
fn same_sheet_chart_copies_save_independent_titles_and_series_colors() {
    for mode in 0..3 {
        let mut f = locally_shared_fixture(mode);
        select_local_copy(&mut f.app, mode);
        let original_color = local_chart(f.app.doc(), mode, 0).series[0].color;
        let _ = f
            .app
            .update(Message::ChartTitleDraft("配置ごとの題名 🌸".into()));
        let _ = f.app.update(Message::ApplyChartTitle);
        let _ = f.app.update(Message::ChartSeriesColor("#24568A".into()));
        let _ = f.app.update(Message::ApplyChartSeries);
        assert_eq!(
            local_chart(f.app.doc(), mode, 1).title,
            "配置ごとの題名 🌸",
            "{}",
            f.app.status
        );
        let _ = f.app.update(Message::Save);
        assert!(f.app.status.starts_with("保存しました"), "{}", f.app.status);
        let doc = formats::open(&f.path).unwrap();
        assert_ne!(
            local_chart(&doc, mode, 0).source_part,
            local_chart(&doc, mode, 1).source_part
        );
        assert_eq!(local_chart(&doc, mode, 0).title, "複合グラフ");
        assert_eq!(local_chart(&doc, mode, 0).series[0].color, original_color);
        assert_eq!(local_chart(&doc, mode, 1).title, "配置ごとの題名 🌸");
        assert_eq!(
            local_chart(&doc, mode, 1).series[0].color,
            [36, 86, 138, 255]
        );
        if let Some(directory) = std::env::var_os("WXELE_LOCAL_SHARED_ARTIFACTS") {
            let directory = PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            formats::save(
                &mut doc.clone(),
                &directory.join(format!("同一シートの共有-{mode}.xlsx")),
            )
            .unwrap();
        }
    }
}
#[test]
fn same_sheet_additional_chart_source_edit_and_undo_are_per_placement() {
    for mode in 0..3 {
        let mut f = locally_shared_fixture(mode);
        select_local_copy(&mut f.app, mode);
        let history = f.app.tabs[0].undo.len();
        apply(&mut f.app, "Sheet1!A1:A4", "Sheet1!D1:D4");
        assert_eq!(f.app.tabs[0].undo.len(), history + 1, "{}", f.app.status);
        let target = local_chart(f.app.doc(), mode, 1);
        let member = if let Content::Sheets(sheets) = &f.app.doc().content {
            f.app
                .selected_group_chart()
                .map(|index| &sheets[f.app.sheet].grouped_charts[index])
        } else {
            None
        };
        assert!(
            f.app
                .chart_source_locations(target, member)
                .iter()
                .any(|source| source.sheet == "Sheet1"
                    && source.area == (1, 4, 4, 4)
                    && source.description == format!("系列{}・値", target.series.len() + 1))
        );
        assert_ne!(
            local_chart(f.app.doc(), mode, 0).source_part,
            local_chart(f.app.doc(), mode, 1).source_part
        );
        assert_eq!(
            local_chart(f.app.doc(), mode, 0).shared_axis_series[0]
                .source
                .as_ref()
                .unwrap()
                .values
                .as_ref()
                .unwrap()
                .area,
            (1, 3, 4, 3)
        );
        assert_eq!(
            local_chart(f.app.doc(), mode, 1).shared_axis_series[0]
                .source
                .as_ref()
                .unwrap()
                .values
                .as_ref()
                .unwrap()
                .area,
            (1, 4, 4, 4)
        );
        let _ = f.app.update(Message::Undo);
        assert_eq!(
            local_chart(f.app.doc(), mode, 0).source_part,
            local_chart(f.app.doc(), mode, 1).source_part
        );
        let _ = f.app.update(Message::Redo);
        formats::save(f.app.doc_mut(), &f.path).unwrap();
        let doc = formats::open(&f.path).unwrap();
        assert_eq!(
            local_chart(&doc, mode, 0).shared_axis_series[0]
                .source
                .as_ref()
                .unwrap()
                .values
                .as_ref()
                .unwrap()
                .area,
            (1, 3, 4, 3)
        );
        assert_eq!(
            local_chart(&doc, mode, 1).shared_axis_series[0]
                .source
                .as_ref()
                .unwrap()
                .values
                .as_ref()
                .unwrap()
                .area,
            (1, 4, 4, 4)
        );
    }
}
#[test]
fn unmatched_same_sheet_chart_placement_does_not_change_the_document() {
    let mut f = locally_shared_fixture(0);
    let Content::Sheets(sheets) = &mut f.app.doc_mut().content else {
        panic!()
    };
    sheets[0].charts[1].z_order = 1000;
    let before = serde_json::to_vec(f.app.doc()).unwrap();
    let parts = f.app.doc().package.as_ref().unwrap().parts.clone();
    assert!(formats::materialize_sheet_edit(f.app.doc()).is_err());
    assert_eq!(before, serde_json::to_vec(f.app.doc()).unwrap());
    assert_eq!(parts, f.app.doc().package.as_ref().unwrap().parts);
}

#[test]
fn removing_a_shared_chart_copy_preserves_other_placements_and_is_undoable() {
    for mode in 0..3 {
        let mut f = locally_shared_fixture(mode);
        select_local_copy(&mut f.app, mode);
        let Content::Sheets(sheets) = &f.app.doc().content else {
            panic!()
        };
        let shapes = sheets[0].grouped_shapes.len();
        let history = f.app.tabs[0].undo.len();
        let _ = f.app.update(Message::RemoveChart);
        assert_eq!(f.app.status, "グラフを削除しました");
        assert_eq!(f.app.tabs[0].undo.len(), history + 1);
        let verify = |doc: &Document| {
            let Content::Sheets(sheets) = &doc.content else {
                panic!()
            };
            assert_eq!(
                if mode == 0 {
                    sheets[0].charts.len()
                } else {
                    sheets[0].grouped_charts.len()
                },
                1
            );
            assert_eq!(sheets[0].grouped_shapes.len(), shapes);
            assert_eq!(local_chart(doc, mode, 0).title, "複合グラフ");
            let package = doc.package.as_ref().unwrap();
            assert_eq!(
                package
                    .parts
                    .keys()
                    .filter(|part| part.starts_with("xl/charts/")
                        && part.ends_with(".xml")
                        && !part.contains("/_rels/"))
                    .count(),
                1
            );
        };
        verify(f.app.doc());
        assert!(f.app.additional_chart_sources.target.is_none());
        let _ = f.app.update(Message::Undo);
        assert_eq!(
            local_chart(f.app.doc(), mode, 0).source_part,
            local_chart(f.app.doc(), mode, 1).source_part
        );
        let _ = f.app.update(Message::Redo);
        verify(f.app.doc());
        formats::save(f.app.doc_mut(), &f.path).unwrap();
        verify(&formats::open(&f.path).unwrap());
        if let Some(directory) = std::env::var_os("WXELE_CHART_REMOVAL_ARTIFACTS") {
            let directory = PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            formats::save(
                f.app.doc_mut(),
                &directory.join(format!("共有配置の削除-{mode}.xlsx")),
            )
            .unwrap();
        }
    }
}
#[test]
fn removing_a_shared_chart_on_one_sheet_preserves_the_other_sheet() {
    for grouped in [false, true] {
        let mut f = shared_drawing_fixture(grouped, true);
        let before = owned_chart(f.app.doc(), 0, grouped).clone();
        select_owned_chart(&mut f.app, 1, grouped);
        let _ = f.app.update(Message::RemoveChart);
        assert_eq!(f.app.status, "グラフを削除しました");
        let Content::Sheets(sheets) = &f.app.doc().content else {
            panic!()
        };
        assert!(sheets[1].charts.is_empty());
        assert!(sheets[1].grouped_charts.is_empty());
        assert_eq!(sheets[1].grouped_shapes.len(), usize::from(grouped));
        assert_eq!(owned_chart(f.app.doc(), 0, grouped).title, before.title);
        assert_eq!(
            owned_chart(f.app.doc(), 0, grouped).source_part,
            before.source_part
        );
        formats::save(f.app.doc_mut(), &f.path).unwrap();
        let doc = formats::open(&f.path).unwrap();
        assert_eq!(owned_chart(&doc, 0, grouped).title, before.title);
        assert_eq!(
            owned_chart(&doc, 0, grouped).shared_axis_series[0]
                .source
                .as_ref()
                .unwrap()
                .values
                .as_ref()
                .unwrap()
                .area,
            (1, 5, 4, 5)
        );
    }
}
#[test]
fn removing_the_only_grouped_chart_keeps_the_group_shape() {
    let mut f = fixture("lineChart", false);
    nested_group(&mut f);
    let _ = f.app.update(Message::RemoveChart);
    assert_eq!(f.app.status, "グラフを削除しました");
    formats::save(f.app.doc_mut(), &f.path).unwrap();
    let doc = formats::open(&f.path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert!(sheets[0].grouped_charts.is_empty());
    assert_eq!(sheets[0].grouped_shapes.len(), 1);
    assert_eq!(sheets[0].grouped_shapes[0].shape.name, "保持する図形");
}
#[test]
fn chart_removal_rejects_read_only_and_invalid_selections_without_changes() {
    let mut f = locally_shared_fixture(2);
    let before = serde_json::to_vec(f.app.doc()).unwrap();
    let package = f.app.doc().package.as_ref().unwrap().parts.clone();
    assert!(formats::remove_chart_frame(f.app.doc(), 0, (99, true)).is_err());
    assert_eq!(before, serde_json::to_vec(f.app.doc()).unwrap());
    assert_eq!(package, f.app.doc().package.as_ref().unwrap().parts);
    select_local_copy(&mut f.app, 2);
    f.app.doc_mut().read_only = true;
    let before = serde_json::to_vec(f.app.doc()).unwrap();
    let history = f.app.tabs[0].undo.len();
    let _ = f.app.update(Message::RemoveChart);
    assert_eq!(before, serde_json::to_vec(f.app.doc()).unwrap());
    assert_eq!(history, f.app.tabs[0].undo.len());
    assert!(formats::remove_chart_frame(f.app.doc(), 0, (1, true)).is_err());
}

fn delete_key_event(modifiers: keyboard::Modifiers) -> iced::Event {
    let key = keyboard::Key::Named(keyboard::key::Named::Delete);
    iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Delete),
        location: keyboard::Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    })
}
#[test]
fn delete_key_removes_the_selected_chart_copy_without_clearing_the_cell() {
    for mode in 0..3 {
        let mut f = locally_shared_fixture(mode);
        select_local_copy(&mut f.app, mode);
        let Content::Sheets(sheets) = &f.app.doc().content else {
            panic!()
        };
        let before = sheets[0].cell(1, 1).unwrap().input.clone();
        let history = f.app.tabs[0].undo.len();
        let message = App::event_message(
            delete_key_event(keyboard::Modifiers::empty()),
            iced::event::Status::Ignored,
        )
        .unwrap();
        let _ = f.app.update(message);
        assert_eq!(f.app.status, "グラフを削除しました");
        let mut repeated = delete_key_event(keyboard::Modifiers::empty());
        if let iced::Event::Keyboard(keyboard::Event::KeyPressed { repeat, .. }) = &mut repeated {
            *repeat = true;
        }
        if let Some(message) = App::event_message(repeated, iced::event::Status::Ignored) {
            let _ = f.app.update(message);
        }
        assert_eq!(f.app.tabs[0].undo.len(), history + 1);
        let Content::Sheets(sheets) = &f.app.doc().content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(1, 1).unwrap().input, before);
        assert_eq!(
            if mode == 0 {
                sheets[0].charts.len()
            } else {
                sheets[0].grouped_charts.len()
            },
            1
        );
        let _ = f.app.update(Message::Undo);
        assert_eq!(
            local_chart(f.app.doc(), mode, 0).source_part,
            local_chart(f.app.doc(), mode, 1).source_part
        );
        let _ = f.app.update(Message::Redo);
        formats::save(f.app.doc_mut(), &f.path).unwrap();
        let doc = formats::open(&f.path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(1, 1).unwrap().input, before);
        assert_eq!(
            if mode == 0 {
                sheets[0].charts.len()
            } else {
                sheets[0].grouped_charts.len()
            },
            1
        );
    }
}
#[test]
fn delete_key_does_not_remove_a_chart_in_preview_browser_read_only_or_with_modifiers() {
    let mut f = locally_shared_fixture(2);
    select_local_copy(&mut f.app, 2);
    for case in 0..6 {
        f.app.preview = case == 0;
        f.app.browser = case == 1;
        f.app.doc_mut().read_only = case == 2;
        let modifiers = match case {
            3 => keyboard::Modifiers::SHIFT,
            4 => keyboard::Modifiers::CTRL,
            5 => keyboard::Modifiers::ALT,
            _ => keyboard::Modifiers::empty(),
        };
        let before = serde_json::to_vec(f.app.doc()).unwrap();
        let history = f.app.tabs[0].undo.len();
        let message =
            App::event_message(delete_key_event(modifiers), iced::event::Status::Ignored).unwrap();
        let _ = f.app.update(message);
        assert_eq!(
            serde_json::to_vec(f.app.doc()).unwrap(),
            before,
            "case {case}"
        );
        assert_eq!(f.app.tabs[0].undo.len(), history, "case {case}");
    }
}
#[test]
fn a_delete_key_consumed_by_a_text_input_is_not_dispatched_to_chart_removal() {
    assert!(
        App::event_message(
            delete_key_event(keyboard::Modifiers::empty()),
            iced::event::Status::Captured
        )
        .is_none()
    );
    let mut f = locally_shared_fixture(2);
    select_local_copy(&mut f.app, 2);
    f.app.selected_group_child = None;
    let before = serde_json::to_vec(f.app.doc()).unwrap();
    let history = f.app.tabs[0].undo.len();
    let message = App::event_message(
        delete_key_event(keyboard::Modifiers::empty()),
        iced::event::Status::Ignored,
    )
    .unwrap();
    let _ = f.app.update(message);
    assert_eq!(serde_json::to_vec(f.app.doc()).unwrap(), before);
    assert_eq!(f.app.tabs[0].undo.len(), history);
}

fn escape_key() -> Message {
    Message::Key(
        keyboard::Key::Named(keyboard::key::Named::Escape),
        keyboard::Modifiers::empty(),
    )
}
#[test]
fn escape_releases_chart_and_group_selection_without_committing_inputs_or_history() {
    for mode in 0..3 {
        let mut f = locally_shared_fixture(mode);
        select_local_copy(&mut f.app, mode);
        f.app.cell_input = "未確定の日本語 🦀".into();
        let target = f.app.additional_chart_sources.target.clone().unwrap();
        f.app
            .edit_additional_chart_source(target, 1, "Sheet1!D1:D4".into());
        let before = serde_json::to_vec(f.app.doc()).unwrap();
        let parts = f.app.doc().package.as_ref().unwrap().parts.clone();
        let history = f.app.tabs[0].undo.len();
        let redo = f.app.tabs[0].redo.len();
        let selected = f.app.selected;
        let _ = f.app.update(escape_key());
        assert!(f.app.selected_chart_print_target().is_none());
        assert!(f.app.selected_chart.is_none());
        assert!(f.app.selected_group.is_none());
        assert!(f.app.selected_group_child.is_none());
        assert!(f.app.additional_chart_sources.target.is_none());
        assert_eq!(f.app.ribbon_tab, "ホーム");
        assert_eq!(f.app.cell_input, "未確定の日本語 🦀");
        assert_eq!(f.app.selected, selected);
        assert_eq!(serde_json::to_vec(f.app.doc()).unwrap(), before);
        assert_eq!(f.app.doc().package.as_ref().unwrap().parts, parts);
        assert_eq!(f.app.tabs[0].undo.len(), history);
        assert_eq!(f.app.tabs[0].redo.len(), redo);
        let _ = f.app.update(escape_key());
        assert_eq!(serde_json::to_vec(f.app.doc()).unwrap(), before);
        assert_eq!(f.app.tabs[0].undo.len(), history);
    }
}
#[test]
fn escape_keeps_selection_in_preview_or_browser_and_allows_deselecting_read_only() {
    let mut f = locally_shared_fixture(2);
    select_local_copy(&mut f.app, 2);
    for browser in [false, true] {
        f.app.browser = browser;
        f.app.preview = !browser;
        let before = serde_json::to_vec(f.app.doc()).unwrap();
        let selection = f.app.selected_chart_print_target();
        let history = f.app.tabs[0].undo.len();
        let _ = f.app.update(escape_key());
        assert_eq!(f.app.selected_chart_print_target(), selection);
        assert_eq!(serde_json::to_vec(f.app.doc()).unwrap(), before);
        assert_eq!(f.app.tabs[0].undo.len(), history);
    }
    f.app.preview = false;
    f.app.browser = false;
    f.app.doc_mut().read_only = true;
    f.app.selected_group_child = None;
    let before = serde_json::to_vec(f.app.doc()).unwrap();
    let history = f.app.tabs[0].undo.len();
    let _ = f.app.update(escape_key());
    assert!(f.app.selected_group.is_none());
    assert_eq!(f.app.ribbon_tab, "ホーム");
    assert_eq!(serde_json::to_vec(f.app.doc()).unwrap(), before);
    assert_eq!(f.app.tabs[0].undo.len(), history);
}

#[test]
fn additional_series_index_names_remain_references_when_the_rectangle_has_one_row() {
    for grouped in [false, true] {
        let mut f = fixture("lineChart", false);
        if grouped {
            nested_group(&mut f);
        }
        define(f.app.doc_mut(), "表", None, "Sheet1!$A$1:$E$1");
        define(f.app.doc_mut(), "表項目", None, "INDEX(表,0,1)");
        define(f.app.doc_mut(), "表値", None, "INDEX(表,0,5)");
        let history = f.app.tabs[0].undo.len();
        apply(&mut f.app, "表項目", "表値");
        assert_eq!(f.app.tabs[0].undo.len(), history + 1, "{}", f.app.status);
        assert_eq!(
            selected_chart(&f.app).shared_axis_series[0]
                .source
                .as_ref()
                .unwrap()
                .values
                .as_ref()
                .unwrap()
                .area,
            (1, 5, 1, 5)
        );
        let _ = f.app.update(Message::Undo);
        let _ = f.app.update(Message::Redo);
        formats::save(f.app.doc_mut(), &f.path).unwrap();
        let doc = formats::open(&f.path).unwrap();
        let chart = owned_chart(&doc, 0, grouped);
        assert_eq!(
            formats::charts::additional_chart_series_references(chart, 9)
                .unwrap()
                .0,
            ["表項目", "表値"]
        );
        assert_eq!(
            chart.shared_axis_series[0]
                .source
                .as_ref()
                .unwrap()
                .values
                .as_ref()
                .unwrap()
                .area,
            (1, 5, 1, 5)
        );
        if let Some(directory) = std::env::var_os("WXELE_INDEX_REFERENCE_ARTIFACTS") {
            let directory = PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            formats::save(
                &mut doc.clone(),
                &directory.join(format!("名前から1セルを参照-{grouped}.xlsx")),
            )
            .unwrap();
        }
    }
}

#[test]
fn table_resize_keeps_secondary_sources_live_and_preserves_axis_and_unknown_xml() {
    for kind in ["lineChart", "areaChart", "barChart"] {
        let f = fixture_axis(kind, false, true);
        let mut doc = f.app.doc().clone();
        for (old, last) in [(4, 6), (6, 3)] {
            let Content::Sheets(sheets) = &mut doc.content else { panic!() };
            formats::charts::resize_record_charts(sheets, 0, (1, 1, old, 3), last);
            let check = |book: &Document| {
                let Content::Sheets(sheets) = &book.content else { panic!() };
                let chart = &sheets[0].charts[0];
                assert_eq!(chart.range, format!("A1:B{last}"));
                let member = &chart.shared_axis_series[0];
                assert!(member.secondary_axis.is_some());
                assert_eq!(member.source_id, Some(9));
                let source = member.source.as_ref().unwrap();
                assert_eq!(source.categories.as_ref().unwrap().area, (1, 1, last, 1));
                assert_eq!(source.values.as_ref().unwrap().area, (1, 3, last, 3));
            };
            check(&doc);
            doc.dirty = true;
            formats::save(&mut doc, &f.path).unwrap();
            doc = formats::open(&f.path).unwrap();
            check(&doc);
            let package = Package::read(&f.path).unwrap();
            let xml = std::str::from_utf8(&package.parts[&f.part]).unwrap();
            assert!(xml.contains("<!--保持-->") && xml.contains("e:keep="));
        }
    }
}

#[test]
fn whole_combination_range_follows_global_order_and_preserves_axes_and_groups() {
    for kind in ["lineChart", "areaChart", "barChart"] {
        for secondary in [false, true] {
            for grouped in [false, true] {
                let mut f = fixture_axis(kind, false, secondary);
                let mut package = Package::read(&f.path).unwrap();
                let mut xml = package.get(&f.part).unwrap();
                let plot = xml
                    .child_mut("chart")
                    .unwrap()
                    .child_mut("plotArea")
                    .unwrap();
                let mut groups = plot.elements_mut().filter(|node| {
                    node.namespace_uri()
                        == Some("http://schemas.openxmlformats.org/drawingml/2006/chart")
                        && node.local().ends_with("Chart")
                });
                groups
                    .next()
                    .unwrap()
                    .child_mut("ser")
                    .unwrap()
                    .child_mut("order")
                    .unwrap()
                    .set("val", "1");
                groups
                    .next()
                    .unwrap()
                    .child_mut("ser")
                    .unwrap()
                    .child_mut("order")
                    .unwrap()
                    .set("val", "0");
                drop(groups);
                package.put(&f.part, &xml);
                package.write(&f.path).unwrap();
                f.app.tabs[0].doc = formats::open(&f.path).unwrap();
                let drawing = if grouped {
                    Some(nested_group(&mut f))
                } else {
                    let _ = f.app.update(Message::ChartSelect(0));
                    None
                };
                define(f.app.doc_mut(), "全体表", None, "Sheet1!$A$1:$C$4");
                let before = formats::materialize_sheet_edit(f.app.doc()).unwrap();
                let snapshot_axes = |doc: &Document| {
                    let xml = doc.package.as_ref().unwrap().get(&f.part).unwrap();
                    xml.child("chart")
                        .unwrap()
                        .child("plotArea")
                        .unwrap()
                        .elements()
                        .filter(|node| matches!(node.local(), "catAx" | "valAx"))
                        .map(Element::bytes)
                        .collect::<Vec<_>>()
                };
                let axes = snapshot_axes(&before);
                let history = f.app.tabs[0].undo.len();
                let _ = f.app.update(Message::ChartRangeDraft("全体表".into()));
                let _ = f.app.update(Message::ApplyChartRange);
                assert_eq!(
                    f.app.tabs[0].undo.len(),
                    history + 1,
                    "{kind}/{secondary}/{grouped}: {}",
                    f.app.status
                );
                assert_eq!(snapshot_axes(f.app.doc()), axes);
                let chart = selected_chart(&f.app);
                assert_eq!(formats::charts::chart_series_legend_ranks(chart), [1, 0]);
                assert_eq!(chart.shared_axis_series.len(), 1);
                assert_eq!(
                    chart.shared_axis_series[0].secondary_axis.is_some(),
                    secondary
                );
                let refs = formats::charts::combination_data_references(chart)
                    .unwrap()
                    .unwrap();
                assert_eq!(refs.len(), 2);
                assert_ne!(refs[0][1], refs[1][1]);
                assert_eq!(
                    super::super::series::named_chart_data_range(f.app.doc(), 0, chart),
                    Some("全体表".into())
                );
                // XML group order is primary first, but the additional series
                // has global order zero and must receive the first value column.
                assert_eq!(
                    chart.shared_axis_series[0]
                        .source
                        .as_ref()
                        .unwrap()
                        .values
                        .as_ref()
                        .unwrap()
                        .area,
                    (1, 2, 4, 2)
                );
                let parts = &f.app.doc().package.as_ref().unwrap().parts;
                if let Some(drawing) = &drawing {
                    assert_eq!(
                        parts[drawing],
                        before.package.as_ref().unwrap().parts[drawing]
                    );
                }
                let _ = f.app.update(Message::ApplyChartRange);
                assert_eq!(
                    f.app.tabs[0].undo.len(),
                    history + 1,
                    "unchanged range is a no-op"
                );
                let _ = f.app.update(Message::Undo);
                assert_eq!(snapshot_axes(f.app.doc()), axes);
                let _ = f.app.update(Message::Redo);
                formats::save(f.app.doc_mut(), &f.path).unwrap();
                let reopened = formats::open(&f.path).unwrap();
                let chart = owned_chart(&reopened, 0, grouped);
                assert_eq!(formats::charts::chart_series_legend_ranks(chart), [1, 0]);
                assert_eq!(
                    super::super::series::named_chart_data_range(&reopened, 0, chart),
                    Some("全体表".into())
                );
                assert_eq!(snapshot_axes(&reopened), axes);
            }
        }
    }
}

#[test]
fn whole_combination_range_rejects_unsupported_changes_atomically() {
    for hierarchical in [false, true] {
        let mut f = fixture("lineChart", hierarchical);
        define(
            f.app.doc_mut(),
            "全体表",
            None,
            if hierarchical {
                "Sheet1!$A$1:$C$4"
            } else {
                "Sheet1!$A$1:$BN$4"
            },
        );
        let before = serde_json::to_vec(f.app.doc()).unwrap();
        let parts = f.app.doc().package.as_ref().unwrap().parts.clone();
        let history = f.app.tabs[0].undo.len();
        let _ = f.app.update(Message::ChartRangeDraft("全体表".into()));
        let _ = f.app.update(Message::ApplyChartRange);
        assert_eq!(serde_json::to_vec(f.app.doc()).unwrap(), before);
        assert_eq!(f.app.doc().package.as_ref().unwrap().parts, parts);
        assert_eq!(f.app.tabs[0].undo.len(), history);
        assert!(
            f.app
                .status
                .contains(if hierarchical { "未対応" } else { "1〜64" }),
            "{}",
            f.app.status
        );
    }
}

#[test]
fn whole_combination_range_resizes_without_losing_empty_group_configuration() {
    const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
    let history_snapshot = |doc: &Document| {
        let mut doc = doc.clone();
        // History restores the current sheet and marks chart sources for
        // restoration. Neither changes document data or saved chart XML.
        doc.active_sheet_name = None;
        if let Content::Sheets(sheets) = &mut doc.content {
            for sheet in sheets {
                for chart in sheet.charts.iter_mut().chain(
                    sheet
                        .grouped_charts
                        .iter_mut()
                        .map(|member| &mut member.chart),
                ) {
                    chart.edits.restore_source = false;
                }
            }
        }
        serde_json::to_vec(&doc).unwrap()
    };
    for kind in ["lineChart", "areaChart", "barChart"] {
        for secondary in [false, true] {
            for grouped in [false, true] {
                for reversed in [false, true] {
                    let mut f = fixture_axis(kind, false, secondary);
                    let mut package = Package::read(&f.path).unwrap();
                    let mut xml = package.get(&f.part).unwrap();
                    let plot = xml
                        .child_mut("chart")
                        .unwrap()
                        .child_mut("plotArea")
                        .unwrap();
                    for (index, group) in plot
                        .elements_mut()
                        .filter(|node| {
                            node.namespace_uri() == Some(C) && node.local().ends_with("Chart")
                        })
                        .enumerate()
                    {
                        let member = group.child_ns_mut("ser", C).unwrap();
                        member.remove_ns("spPr", C);
                        member.child_ns_mut("order", C).unwrap().set(
                            "val",
                            &(if reversed { 1 - index } else { index }).to_string(),
                        );
                        let mut name = member.new_child("tx");
                        name.push(name.value_child(
                            "v",
                            if index == 0 {
                                "主系列"
                            } else {
                                "追加系列"
                            },
                        ));
                        member.remove_ns("tx", C);
                        member.children.insert(2, Node::Element(name));
                    }
                    if secondary {
                        for axis in plot.elements_mut().filter(|node| node.local() == "valAx") {
                            let primary = axis.child("axId").unwrap().attr("val") == Some("20");
                            let scaling = axis.child_mut("scaling").unwrap();
                            scaling.push(scaling.new_child("min").with("val", "0"));
                            scaling.push(
                                scaling
                                    .new_child("max")
                                    .with("val", if primary { "100" } else { "50" }),
                            );
                            axis.push(
                                axis.new_child("majorUnit")
                                    .with("val", if primary { "25" } else { "10" }),
                            );
                        }
                    }
                    package.put(&f.part, &xml);
                    package.write(&f.path).unwrap();
                    f.app.tabs[0].doc = formats::open(&f.path).unwrap();
                    let drawing = if grouped {
                        Some(nested_group(&mut f))
                    } else {
                        let _ = f.app.update(Message::ChartSelect(0));
                        None
                    };
                    let Content::Sheets(sheets) = &mut f.app.doc_mut().content else {
                        panic!()
                    };
                    sheets[0].ensure_cell(1, 9).input = "4".into();
                    sheets[0].ensure_cell(1, 10).input = "4".into();
                    f.app.doc_mut().recalculate();
                    define(
                        f.app.doc_mut(),
                        "可変表",
                        None,
                        "OFFSET(Sheet1!$A$1,0,0,Sheet1!$J$1,Sheet1!$I$1)",
                    );
                    let baseline = formats::materialize_sheet_edit(f.app.doc()).unwrap();
                    let original = owned_chart(&baseline, 0, grouped);
                    let original_colors = [
                        original.series[0].color,
                        original.shared_axis_series[0].series.color,
                    ];
                    let axes = |doc: &Document| {
                        let xml = doc.package.as_ref().unwrap().get(&f.part).unwrap();
                        xml.child("chart")
                            .unwrap()
                            .child("plotArea")
                            .unwrap()
                            .elements()
                            .filter(|node| matches!(node.local(), "catAx" | "valAx"))
                            .map(Element::bytes)
                            .collect::<Vec<_>>()
                    };
                    let expected_axes = axes(&baseline);
                    // Grow, remove one type entirely, then grow it again.
                    // Shrink the height to one row on the last application.
                    for (step, (width, rows)) in [(4, 4), (2, 4), (4, 1)].into_iter().enumerate() {
                        let Content::Sheets(sheets) = &mut f.app.doc_mut().content else {
                            panic!()
                        };
                        sheets[0].ensure_cell(1, 9).input = width.to_string();
                        sheets[0].ensure_cell(1, 10).input = rows.to_string();
                        f.app.doc_mut().recalculate();
                        let history = f.app.tabs[0].undo.len();
                        let _ = f.app.update(Message::ChartRangeDraft("可変表".into()));
                        let _ = f.app.update(Message::ApplyChartRange);
                        assert_eq!(
                            f.app.tabs[0].undo.len(),
                            history + 1,
                            "{kind}/{secondary}/{grouped}/{reversed}/{step}: {}",
                            f.app.status
                        );
                        assert_eq!(axes(f.app.doc()), expected_axes);
                        let chart = selected_chart(&f.app);
                        let count = width as usize - 1;
                        assert_eq!(chart.series.len() + chart.shared_axis_series.len(), count);
                        for member in chart
                            .series
                            .iter()
                            .chain(chart.shared_axis_series.iter().map(|member| &member.series))
                        {
                            if member.name == "主系列" {
                                assert_eq!(member.color, original_colors[0]);
                            } else if member.name == "追加系列" {
                                assert_eq!(member.color, original_colors[1]);
                            }
                        }
                        assert_eq!(
                            super::super::series::named_chart_data_range(f.app.doc(), 0, chart),
                            Some("可変表".into())
                        );
                        let refs = formats::charts::combination_data_references(chart)
                            .unwrap()
                            .unwrap();
                        assert_eq!(refs.len(), count);
                        if step == 1 {
                            assert_eq!(chart.series.len(), usize::from(!reversed));
                            assert_eq!(chart.shared_axis_series.len(), usize::from(reversed));
                        }
                        if reversed {
                            assert_eq!(chart.shared_axis_series.len(), 1);
                            assert_eq!(chart.shared_axis_series[0].source_id, Some(9));
                            assert_eq!(
                                chart.shared_axis_series[0].secondary_axis.is_some(),
                                secondary
                            );
                            assert_eq!(
                                chart.shared_axis_series[0]
                                    .source
                                    .as_ref()
                                    .unwrap()
                                    .values
                                    .as_ref()
                                    .unwrap()
                                    .area,
                                (1, 2, rows, 2)
                            );
                        }
                        if let Some(drawing) = &drawing {
                            assert_eq!(
                                f.app.doc().package.as_ref().unwrap().parts[drawing],
                                baseline.package.as_ref().unwrap().parts[drawing]
                            );
                        }
                        let after = history_snapshot(f.app.doc());
                        let _ = f.app.update(Message::Undo);
                        let _ = f.app.update(Message::Redo);
                        assert!(
                            history_snapshot(f.app.doc()) == after,
                            "history changed document data: {kind}/{secondary}/{grouped}/{reversed}/{step}"
                        );
                        formats::save(f.app.doc_mut(), &f.path).unwrap();
                        let reopened = formats::open(&f.path).unwrap();
                        let chart = owned_chart(&reopened, 0, grouped);
                        assert_eq!(chart.series.len() + chart.shared_axis_series.len(), count);
                        assert_eq!(axes(&reopened), expected_axes);
                        let mut engine = layout::TextEngine::default();
                        let scope = if grouped {
                            layout::PrintScope::GroupedChart { sheet: 0, chart: 0 }
                        } else {
                            layout::PrintScope::Chart { sheet: 0, chart: 0 }
                        };
                        let pages = layout::print_pages_for(&reopened, &mut engine, scope).unwrap();
                        assert_eq!(pages.len(), 1);
                        let text: String = pages[0]
                            .draws
                            .iter()
                            .filter_map(|draw| match draw {
                                layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                                _ => None,
                            })
                            .collect();
                        assert!(
                            text.contains(if reversed {
                                "追加系列"
                            } else {
                                "主系列"
                            }),
                            "{text}"
                        );
                        if secondary {
                            assert!(
                                text.contains("100"),
                                "primary axis lost its manual maximum: {text}"
                            );
                            assert!(
                                text.contains("50"),
                                "secondary axis lost its manual maximum: {text}"
                            );
                        }
                        if step == 1 {
                            assert!(
                                !text.contains(if reversed {
                                    "主系列"
                                } else {
                                    "追加系列"
                                }),
                                "{text}"
                            );
                        }
                        if let Some(directory) = std::env::var_os("WXELE_COMBO_RANGE_ARTIFACTS") {
                            let directory = PathBuf::from(directory);
                            std::fs::create_dir_all(&directory).unwrap();
                            let name =
                                format!("matrix-{kind}-{secondary}-{grouped}-{reversed}-{step}");
                            std::fs::copy(&f.path, directory.join(format!("{name}.xlsx"))).unwrap();
                            assert_eq!(
                                crate::pdf::export(
                                    &pages,
                                    &mut engine,
                                    &directory.join(format!("{name}.pdf"))
                                )
                                .unwrap(),
                                0
                            );
                            let (w, h, rgba) = engine.raster(&pages[0], 1.5);
                            ::image::save_buffer(
                                directory.join(format!("{name}.png")),
                                &rgba,
                                w,
                                h,
                                ::image::ColorType::Rgba8,
                            )
                            .unwrap();
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn whole_combination_range_reserves_global_ids_and_prunes_deleted_legend_entries() {
    let mut f = fixture("lineChart", false);
    let mut package = Package::read(&f.path).unwrap();
    let mut xml = package.get(&f.part).unwrap();
    let legend = xml.child_mut("chart").unwrap().child_mut("legend").unwrap();
    let mut entry = legend.new_child("legendEntry");
    entry.push(entry.new_child("idx").with("val", "9"));
    entry.push(entry.new_child("delete").with("val", "1"));
    let position = legend
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(node) if node.local() != "legendPos"))
        .unwrap_or(legend.children.len());
    legend.children.insert(position, Node::Element(entry));
    package.put(&f.part, &xml);
    f.app.tabs[0].doc = formats::reload_sheet_edit(f.app.doc(), package).unwrap();
    define(f.app.doc_mut(), "最大表", None, "Sheet1!$A$1:$BM$4");
    define(f.app.doc_mut(), "最小表", None, "Sheet1!$A$1:$B$4");
    let _ = f.app.update(Message::ChartRangeDraft("最大表".into()));
    let _ = f.app.update(Message::ApplyChartRange);
    assert_eq!(selected_chart(&f.app).series.len(), 63, "{}", f.app.status);
    assert_eq!(selected_chart(&f.app).shared_axis_series.len(), 1);
    let ids = |doc: &Document| {
        let xml = doc.package.as_ref().unwrap().get(&f.part).unwrap();
        xml.child("chart")
            .unwrap()
            .child("plotArea")
            .unwrap()
            .elements()
            .filter(|node| node.local().ends_with("Chart"))
            .flat_map(|group| group.elements().filter(|node| node.local() == "ser"))
            .map(|member| {
                member
                    .child("idx")
                    .unwrap()
                    .attr("val")
                    .unwrap()
                    .parse::<u32>()
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    let values = ids(f.app.doc());
    assert_eq!(values.len(), 64);
    assert_eq!(
        values
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        64
    );
    assert!(selected_chart(&f.app).shared_axis_series[0].legend_hidden);
    let _ = f.app.update(Message::ChartRangeDraft("最小表".into()));
    let _ = f.app.update(Message::ApplyChartRange);
    assert_eq!(ids(f.app.doc()), [0]);
    assert!(formats::hidden_legend_entries(selected_chart(&f.app), false).is_empty());
    formats::save(f.app.doc_mut(), &f.path).unwrap();
    let reopened = formats::open(&f.path).unwrap();
    assert_eq!(ids(&reopened), [0]);
    assert!(formats::hidden_legend_entries(owned_chart(&reopened, 0, false), false).is_empty());
}

#[test]
fn table_edits_resize_hierarchical_chart_labels_and_value_caches_together() {
    for kind in ["lineChart", "areaChart", "barChart"] {
        for primary in [true, false] {
            let mut f = fixture(kind, true);
            if primary {
                let mut package = Package::read(&f.path).unwrap();
                let mut xml = package.get(&f.part).unwrap();
                let plot = xml.child_mut("chart").unwrap().child_mut("plotArea").unwrap();
                plot.children.retain(|node| !matches!(node, Node::Element(group)
                    if group.local().ends_with("Chart") && !group.elements().any(|s|
                        s.child("idx").is_some_and(|idx| idx.attr("val") == Some("9")))));
                plot.child_mut(kind).unwrap().child_mut("ser").unwrap()
                    .child_mut("order").unwrap().set("val", "0");
                package.put(&f.part, &xml);
                package.write(&f.path).unwrap();
                f.app.tabs[0].doc = formats::open(&f.path).unwrap();
            }
            for (old, end) in [(4, 5), (5, 2)] {
                let doc = f.app.doc_mut();
                let Content::Sheets(ss) = &mut doc.content else { panic!() };
                ss[0].ensure_cell(5, 3).input = "105".into();
                ss[0].ensure_cell(5, 6).input = "北部".into();
                ss[0].ensure_cell(5, 7).input = "青森".into();
                formats::charts::resize_record_charts(ss, 0, (1, 1, old, 7), end);
                doc.recalculate();
                doc.dirty = true;
                formats::save(doc, &f.path).unwrap();
                let xml = Package::read(&f.path).unwrap().get(&f.part).unwrap();
                let series = series_by_id(&xml, kind, "9");
                for (field, reference, cache, cols) in [
                    ("cat", "multiLvlStrRef", "multiLvlStrCache", ("F", "G")),
                    ("val", "numRef", "numCache", ("C", "C")),
                ] {
                    let node = series.child(field).unwrap().child(reference).unwrap();
                    let formula = node.child("f").unwrap().text();
                    assert!(formula.ends_with(&format!("!${}$1:${}${end}", cols.0, cols.1)),
                        "{kind} primary={primary} {formula} end={end}");
                    let points = node.child(cache).unwrap();
                    assert_eq!(points.child("ptCount").unwrap().attr("val"), Some(end.to_string().as_str()));
                    if field == "cat" {
                        assert_eq!(String::from_utf8(points.bytes()).unwrap().contains("青森"), end == 5);
                    }
                }
                f.app.tabs[0].doc = formats::open(&f.path).unwrap();
            }
        }
    }
}

#[test]
fn table_edits_keep_ordinal_categories_and_leave_partial_series_alone() {
    for partial in [false, true] {
        let f = fixture("lineChart", false);
        let mut package = Package::read(&f.path).unwrap();
        let mut xml = package.get(&f.part).unwrap();
        let plot = xml.child_mut("chart").unwrap().child_mut("plotArea").unwrap();
        for kind in ["barChart", "lineChart"] {
            let series = plot.child_mut(kind).unwrap().child_mut("ser").unwrap();
            series.remove("cat");
            if partial {
                let node = series.child_mut("val").unwrap().child_mut("numRef").unwrap();
                let formula = node.child_mut("f").unwrap();
                formula.children = vec![Node::Text(formula.text().replace("$4", "$3"))];
            }
        }
        package.put(&f.part, &xml);
        package.write(&f.path).unwrap();
        for (old, last) in [(4, 6), (6, 2)] {
            let mut doc = formats::open(&f.path).unwrap();
            let Content::Sheets(sheets) = &mut doc.content else { panic!() };
            for row in 5..=6 {
                for col in 2..=3 {
                    sheets[0].ensure_cell(row, col).input = (row * col).to_string();
                }
            }
            formats::charts::resize_record_charts(sheets, 0, (1, 1, old, 3), last);
            doc.recalculate();
            doc.dirty = true;
            formats::save(&mut doc, &f.path).unwrap();
            let xml = Package::read(&f.path).unwrap().get(&f.part).unwrap();
            for kind in ["barChart", "lineChart"] {
                let series = xml.child("chart").unwrap().child("plotArea").unwrap()
                    .child(kind).unwrap().child("ser").unwrap();
                assert!(series.child("cat").is_none());
                let values = series.child("val").unwrap().child("numRef").unwrap();
                let formula = values.child("f").unwrap().text();
                let expected = if partial { 3 } else { last };
                assert!(formula.ends_with(&format!("${expected}")), "{kind} {formula} {expected}");
                let count = values.child("numCache").unwrap().child("ptCount").unwrap();
                assert_eq!(count.attr("val"), Some(expected.to_string().as_str()));
            }
        }
    }
}
