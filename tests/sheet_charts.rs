use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Element, Node, Package},
    layout::{self, Draw, TextEngine},
    model::*,
    sheet_edit::{self, Action, Axis},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-sheet-charts-{}-{}",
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
fn sheets(d: &Document) -> &[Sheet] {
    let Content::Sheets(s) = &d.content else {
        panic!()
    };
    s
}
fn sheets_mut(d: &mut Document) -> &mut Vec<Sheet> {
    let Content::Sheets(s) = &mut d.content else {
        panic!()
    };
    s
}
fn book(kind: &str) -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    let s = &mut sheets_mut(&mut d)[0];
    s.name = "O'Brien !日本語".into();
    s.default_row_height = 12.;
    s.default_column_width = 30.;
    s.print.range = "A1:L25".into();
    s.print.fit_width = false;
    s.print.grid = false;
    for (c, name) in [(2, "売上 😀"), (3, "費用")] {
        s.cells.insert(
            address(1, c),
            Cell {
                input: name.into(),
                ..Default::default()
            },
        );
    }
    for (i, name) in ["日本語", "中文", "한국어", "Tiếng Việt"]
        .into_iter()
        .enumerate()
    {
        let r = i as u32 + 2;
        for (c, text) in [
            (1, name.to_string()),
            (2, ["4", "8", "3", "6"][i].into()),
            (3, ["1", "2", "-1", "3"][i].into()),
        ] {
            s.cells.insert(
                address(r, c),
                Cell {
                    input: text,
                    ..Default::default()
                },
            );
        }
    }
    let mut chart: Chart = serde_json::from_value(
        serde_json::json!({"title":"日本語の比較", "kind":kind, "range":"A2:B5"}),
    )
    .unwrap();
    chart.anchor = Some(DrawingAnchor::TwoCell {
        from: AnchorPoint {
            row: 8,
            column: 2,
            x_offset: 2.,
            y_offset: 3.,
        },
        to: AnchorPoint {
            row: 18,
            column: 9,
            x_offset: 1.,
            y_offset: 2.,
        },
    });
    if !matches!(kind, "円" | "ドーナツ") {
        chart.series = (0..2)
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
                name_cell: Some(address(1, i + 2)),
                range: Some(format!("A2:{}", address(5, i + 2))),
                color: if i == 0 {
                    [200, 70, 70, 255]
                } else {
                    [68, 114, 196, 255]
                },
            })
            .collect();
    }
    s.charts.push(chart);
    d.recalculate();
    d
}

#[test]
fn printed_chart_keeps_its_own_clip_across_pages_with_repeated_columns() {
    let mut doc = book("折れ線");
    let sheet = &mut sheets_mut(&mut doc)[0];
    sheet.print.range = "A1:F15".into();
    sheet.print.column_breaks = vec![2];
    sheet.print.repeat_columns = "A:A".into();
    sheet.charts[0].anchor = Some(DrawingAnchor::Absolute {
        x: 40.,
        y: 72.,
        width: 70.,
        height: 41.,
    });
    let margin = sheet.print.page_margins();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    for (page, offset) in pages.iter().zip([40., 10.]) {
        let chart_clip = page.draws.iter().find_map(|draw| match draw {
            Draw::Clip {
                x,
                y,
                w: 70.,
                h: 41.,
            } => Some((*x, *y)),
            _ => None,
        });
        assert_eq!(chart_clip, Some((margin.left + offset, margin.top + 72.)));
    }
    let without_chart = {
        sheets_mut(&mut doc)[0].charts[0].skip_print = true;
        layout::pages(&doc, &mut engine).unwrap()
    };
    for (page, bare) in pages.iter().zip(&without_chart) {
        let (width, height, pixels) = engine.raster(page, 1.);
        let (_, _, baseline) = engine.raster(bare, 1.);
        let top = (margin.top + 72.).floor() as usize;
        let bottom = (margin.top + 113.).ceil() as usize;
        let stride = width as usize * 4;
        assert_eq!(&pixels[..top * stride], &baseline[..top * stride]);
        assert_eq!(
            &pixels[bottom * stride..height as usize * stride],
            &baseline[bottom * stride..height as usize * stride]
        );
        assert_ne!(pixels, baseline);
    }
}

fn group<'a>(xml: &'a Element, kind: &str) -> &'a Element {
    xml.child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child(match kind {
            "円" => "pieChart",
            "ドーナツ" => "doughnutChart",
            "折れ線" => "lineChart",
            _ => "barChart",
        })
        .unwrap()
}
fn group_mut<'a>(xml: &'a mut Element, kind: &str) -> &'a mut Element {
    xml.child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut(match kind {
            "円" => "pieChart",
            "ドーナツ" => "doughnutChart",
            "折れ線" => "lineChart",
            _ => "barChart",
        })
        .unwrap()
}
fn xml(d: &Document, sheet: usize) -> Element {
    let c = &sheets(d)[sheet].charts[0];
    d.package
        .as_deref()
        .unwrap()
        .get(c.source_part.as_deref().unwrap())
        .unwrap()
}
fn fixture(t: &Temp, kind: &str) -> Document {
    let mut d = book(kind);
    let path = t.0.join("source.xlsx");
    formats::save(&mut d, &path).unwrap();
    let part = sheets(&d)[0].charts[0].source_part.clone().unwrap();
    let mut p = Package::read(&path).unwrap();
    let mut x = p.get(&part).unwrap();
    x.set("preserved-chart", "original");
    let series = group_mut(&mut x, kind).child_mut("ser").unwrap();
    series.set("preserved-series", "original");
    series.remove("dPt");
    for idx in [1, 3] {
        let mut point = Element::new("c:dPt");
        point.push(Element::new("c:idx").with("val", &idx.to_string()));
        let mut paint = Element::new("c:spPr");
        let mut fill = Element::new("a:solidFill");
        fill.push(
            Element::new("a:srgbClr").with("val", if idx == 1 { "FF0000" } else { "0088CC" }),
        );
        paint.push(fill);
        point.push(paint);
        point.set("physical-point", &idx.to_string());
        let pos = series
            .children
            .iter()
            .position(|n| matches!(n,Node::Element(e) if matches!(e.local(),"cat"|"val")))
            .unwrap();
        series.children.insert(pos, Node::Element(point));
    }
    let mut labels = Element::new("c:dLbls");
    let mut label = Element::new("c:dLbl");
    label.push(Element::new("c:idx").with("val", "2"));
    label.set("physical-label", "2");
    labels.push(label);
    let pos = series
        .children
        .iter()
        .position(|n| matches!(n,Node::Element(e) if matches!(e.local(),"cat"|"val")))
        .unwrap();
    series.children.insert(pos, Node::Element(labels));
    for name in ["cat", "val"] {
        let reference = series
            .child_mut(name)
            .unwrap()
            .elements_mut()
            .next()
            .unwrap();
        let cache = reference
            .elements_mut()
            .find(|e| matches!(e.local(), "numCache" | "strCache"))
            .unwrap();
        cache
            .elements_mut()
            .find(|e| e.local() == "pt" && e.attr("idx") == Some("2"))
            .unwrap()
            .set("physical-cache", "row4");
    }
    p.put(&part, &x);
    p.write(&path).unwrap();
    formats::open(&path).unwrap()
}
fn formulas(x: &Element) -> Vec<String> {
    let mut f = vec![];
    x.all("f", &mut f);
    f.into_iter().map(|e| e.text()).collect()
}
fn indexed(parent: &Element, tag: &str) -> Vec<u32> {
    parent
        .elements()
        .filter(|e| e.local() == tag)
        .map(|e| {
            e.child("idx")
                .unwrap()
                .attr("val")
                .unwrap()
                .parse()
                .unwrap()
        })
        .collect()
}
fn compare_save(d: &mut Document, t: &Temp, file: &str) {
    let mut engine = TextEngine::default();
    let pages = layout::pages(d, &mut engine).unwrap();
    let before: Vec<_> = pages.iter().map(|p| engine.raster(p, 1.)).collect();
    let path = t.0.join(format!("{file}.xlsx"));
    formats::save(d, &path).unwrap();
    *d = formats::open(&path).unwrap();
    let pages = layout::pages(d, &mut engine).unwrap();
    assert_eq!(pages.len(), before.len());
    for (p, want) in pages.iter().zip(before) {
        assert_eq!(engine.raster(p, 1.), want);
    }
}

#[test]
fn chart_level_pie_labels_follow_their_data_points_and_linked_cells() {
    for kind in ["円", "ドーナツ"] {
        let t = Temp::new();
        let mut doc = book(kind);
        sheets_mut(&mut doc)[0].ensure_cell(4, 5).input = "Linked label".into();
        doc.recalculate();
        let path = t.0.join("linked.xlsx");
        formats::save(&mut doc, &path).unwrap();
        let part = sheets(&doc)[0].charts[0].source_part.as_ref().unwrap();
        let mut package = Package::read(&path).unwrap();
        let mut chart = package.get(part).unwrap();
        let pie = group_mut(&mut chart, kind);
        let mut labels = pie.new_child("dLbls");
        let mut label = labels.new_child("dLbl").with("preserved-label", "yes");
        label.push(label.new_child("idx").with("val", "2"));
        let mut tx = label.new_child("tx");
        let mut reference = tx.new_child("strRef");
        reference.push(reference.value_child("f", "'O''Brien !日本語'!$E$4"));
        tx.push(reference);
        label.push(tx);
        labels.push(label);
        let at = pie.children.iter().position(|node| {
            matches!(node, Node::Element(e) if matches!(e.local(), "firstSliceAng" | "holeSize" | "extLst"))
        }).unwrap_or(pie.children.len());
        pie.children.insert(at, Node::Element(labels));
        package.put(part, &chart);
        package.write(&path).unwrap();
        doc = formats::open(&path).unwrap();

        sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 3, 2).unwrap();
        sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Insert, 5, 1).unwrap();
        let points = &sheets(&doc)[0].charts[0].pie.labels.points;
        assert!(!points.contains_key(&2));
        assert_eq!(
            points[&4].custom_text_reference.as_deref(),
            Some("'O''Brien !日本語'!$F$6")
        );
        assert_eq!(points[&4].custom_text.as_deref(), Some("Linked label"));
        compare_save(&mut doc, &t, "moved-link");

        sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Delete, 6, 1).unwrap();
        let point = &sheets(&doc)[0].charts[0].pie.labels.points[&4];
        assert_eq!(
            point.custom_text_reference.as_deref(),
            Some("'O''Brien !日本語'!#REF!")
        );
        assert!(point.custom_text.is_none());
        let chart = xml(&doc, 0);
        let label = group(&chart, kind)
            .child("dLbls")
            .unwrap()
            .child("dLbl")
            .unwrap();
        assert_eq!(label.attr("preserved-label"), Some("yes"));
        let mut engine = TextEngine::default();
        let sheet = &sheets(&doc)[0];
        let page = layout::chart_surface(sheet, &sheet.charts[0], &mut engine, 400., 300.);
        let text = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>();
        assert!(text.contains("#REF!"), "{text}");
        compare_save(&mut doc, &t, "broken-link");

        sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Delete, 6, 1).unwrap();
        assert!(sheets(&doc)[0].charts[0].pie.labels.points.is_empty());
    }
}

#[test]
fn all_chart_types_follow_cells_references_point_metadata_and_printing_across_saves() {
    for kind in ["棒", "横棒", "折れ線", "円", "ドーナツ"] {
        let t = Temp::new();
        let mut d = fixture(&t, kind);
        assert!(sheets(&d)[0].source_drawings_supported);
        sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 3, 2).unwrap();
        sheet_edit::apply(&mut d, 0, Axis::Column, Action::Insert, 2, 1).unwrap();
        let c = &sheets(&d)[0].charts[0];
        assert_eq!(c.range, "A2:C7");
        let DrawingAnchor::TwoCell { from, to } = c.anchor.as_ref().unwrap() else {
            panic!()
        };
        assert_eq!((from.row, from.column, to.row, to.column), (10, 3, 20, 10));
        if !c.series.is_empty() {
            assert_eq!(c.series[0].name_cell.as_deref(), Some("C1"));
            assert_eq!(c.series[1].range.as_deref(), Some("A2:D7"));
        }
        let x = xml(&d, 0);
        let ser = group(&x, kind).child("ser").unwrap();
        assert_eq!(indexed(ser, "dPt"), [3, 5]);
        if matches!(kind, "円" | "ドーナツ") {
            assert_eq!(c.pie.point_colors[&3], [255, 0, 0, 255]);
            assert_eq!(c.pie.point_colors[&5], [0, 136, 204, 255]);
        }
        assert_eq!(indexed(ser.child("dLbls").unwrap(), "dLbl"), [4]);
        assert!(
            formulas(&x)
                .iter()
                .any(|f| f == "'O''Brien !日本語'!$C$2:$C$7")
        );
        compare_save(&mut d, &t, "inserted");
        sheet_edit::apply(&mut d, 0, Axis::Row, Action::Delete, 4, 2).unwrap();
        assert_eq!(sheets(&d)[0].charts[0].range, "A2:C5");
        let x = xml(&d, 0);
        assert_eq!(x.attr("preserved-chart"), Some("original"));
        let ser = group(&x, kind).child("ser").unwrap();
        assert_eq!(ser.attr("preserved-series"), Some("original"));
        assert_eq!(indexed(ser, "dPt"), [3]);
        if matches!(kind, "円" | "ドーナツ") {
            assert_eq!(
                sheets(&d)[0].charts[0].pie.point_colors[&3],
                [0, 136, 204, 255]
            );
            assert_eq!(sheets(&d)[0].charts[0].pie.point_colors.len(), 1);
        }
        assert_eq!(indexed(ser.child("dLbls").unwrap(), "dLbl"), [2]);
        for name in ["cat", "val"] {
            let reference = ser.child(name).unwrap().elements().next().unwrap();
            let cache = reference
                .elements()
                .find(|e| matches!(e.local(), "strCache" | "numCache"))
                .unwrap();
            let point = cache
                .elements()
                .find(|e| e.local() == "pt" && e.attr("idx") == Some("2"))
                .unwrap();
            assert_eq!(point.attr("physical-cache"), Some("row4"));
        }
        compare_save(&mut d, &t, "deleted");
        sheet_edit::apply(&mut d, 0, Axis::Row, Action::Delete, 2, 4).unwrap();
        assert_eq!(sheets(&d)[0].charts.len(), 1);
        assert_eq!(sheets(&d)[0].charts[0].range, "#REF!");
        let x = xml(&d, 0);
        assert!(formulas(&x).iter().any(|f| f == "'O''Brien !日本語'!#REF!"));
        let mut caches = vec![];
        x.all("numCache", &mut caches);
        x.all("strCache", &mut caches);
        for cache in caches {
            if cache
                .child("ptCount")
                .is_some_and(|c| c.attr("val") == Some("0"))
            {
                assert!(cache.child("pt").is_none());
            }
        }
        compare_save(&mut d, &t, "empty");
        assert_eq!(sheets(&d)[0].charts.len(), 1);
        d = serde_json::from_slice(&serde_json::to_vec(&d).unwrap()).unwrap();
        assert!(d.package.is_none());
        d.recalculate();
        compare_save(&mut d, &t, "recovered-empty");
        assert_eq!(sheets(&d)[0].charts[0].range, "#REF!");
        assert_eq!(xml(&d, 0).attr("preserved-chart"), Some("original"));
        let chart = &mut sheets_mut(&mut d)[0].charts[0];
        chart.range = "A1:C1".into();
        chart.edits.range = true;
        if let Some(first) = chart.series.first_mut() {
            first.range = Some(chart.range.clone());
        }
        formats::save(&mut d, &t.0.join("rebound-empty.xlsx")).unwrap();
        assert_eq!(sheets(&d)[0].charts[0].range, "A1:C1");
    }
}
#[test]
fn deleting_only_the_name_cell_keeps_data_and_surviving_series_draws_after_value_column_deletion() {
    let t = Temp::new();
    let mut d = fixture(&t, "棒");
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Delete, 1, 1).unwrap();
    let c = &sheets(&d)[0].charts[0];
    assert_eq!(c.range, "A1:B4");
    assert!(c.series[0].name_cell.is_none());
    sheet_edit::apply(&mut d, 0, Axis::Column, Action::Delete, 2, 1).unwrap();
    let c = &sheets(&d)[0].charts[0];
    assert_eq!(c.series.len(), 2);
    assert!(c.series[0].range.is_none());
    assert_eq!(c.series[1].range.as_deref(), Some("A1:B4"));
    let pages = layout::pages(&d, &mut TextEngine::default()).unwrap();
    assert!(pages.iter().flat_map(|p|&p.draws).any(|draw| matches!(draw,Draw::Rect{x:_,y:_,w,h,color} if *color==[68,114,196] && *w>0. && *h>0.)));
    compare_save(&mut d, &t, "remaining-series");
}
#[test]
fn pending_series_reordering_range_and_name_changes_survive_structural_edits() {
    let t = Temp::new();
    let mut d = fixture(&t, "棒");
    let c = &mut sheets_mut(&mut d)[0].charts[0];
    c.series.swap(0, 1);
    c.edits.series_order = Some(vec![Some(1), Some(0)]);
    c.range = "A3:C5".into();
    c.series[0].range = Some(c.range.clone());
    c.edits.series.entry(0).or_default().range = true;
    c.series[1].name = "未保存の系列名 😀".into();
    c.series[1].name_cell = None;
    c.edits.series.entry(1).or_default().name = true;
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 3, 2).unwrap();
    let c = &sheets(&d)[0].charts[0];
    assert_eq!(c.range, "A5:C7");
    assert_eq!(c.series[1].name, "未保存の系列名 😀");
    assert_eq!(c.series[1].range.as_deref(), Some("A2:B7"));
    compare_save(&mut d, &t, "pending");
}
#[test]
fn references_and_caches_on_another_sheet_update_without_moving_its_chart() {
    let t = Temp::new();
    let mut d = book("棒");
    let chart = sheets_mut(&mut d)[0].charts.remove(0);
    let mut other = Sheet::new("別グラフ");
    other.charts.push(chart);
    sheets_mut(&mut d).push(other);
    let path = t.0.join("foreign.xlsx");
    formats::save(&mut d, &path).unwrap();
    let part = sheets(&d)[1].charts[0].source_part.clone().unwrap();
    let mut p = Package::read(&path).unwrap();
    let text = String::from_utf8(p.parts[&part].clone())
        .unwrap()
        .replace("別グラフ", "O&apos;&apos;Brien !日本語");
    p.parts.insert(part.clone(), text.into_bytes());
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    let anchor = sheets(&d)[1].charts[0].anchor.clone();
    let chart_text = |doc: &Document| {
        layout::print_pages_for(
            doc,
            &mut TextEngine::default(),
            layout::PrintScope::Sheet(1),
        )
        .unwrap()
        .iter()
        .flat_map(|page| page.draws.iter())
        .filter_map(|draw| {
            if let Draw::Glyph(glyph) = draw {
                Some(glyph.unicode.as_str())
            } else {
                None
            }
        })
        .collect::<String>()
    };
    assert!(chart_text(&d).contains("Tiếng Việt"));
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 3, 2).unwrap();
    assert_eq!(sheets(&d)[1].charts[0].anchor, anchor);
    let x = xml(&d, 1);
    assert!(
        formulas(&x)
            .iter()
            .any(|f| f == "'O''Brien !日本語'!$B$2:$B$7")
    );
    let cache = group(&x, "棒")
        .child("ser")
        .unwrap()
        .child("val")
        .unwrap()
        .child("numRef")
        .unwrap()
        .child("numCache")
        .unwrap();
    assert_eq!(cache.child("ptCount").unwrap().attr("val"), Some("6"));
    assert!(
        cache
            .elements()
            .any(|e| e.attr("idx") == Some("3") && e.child("v").is_some_and(|v| v.text() == "8"))
    );
    formats::save(&mut d, &path).unwrap();
    assert!(chart_text(&formats::open(&path).unwrap()).contains("Tiếng Việt"));
    assert!(
        formulas(&xml(&formats::open(&path).unwrap(), 1))
            .iter()
            .any(|f| f.ends_with("$B$2:$B$7"))
    );
    for row in [2, 5, 6, 7] {
        let cell = sheets_mut(&mut d)[0].ensure_cell(row, 1);
        cell.input = (45_000 + row).to_string();
        cell.style.number_format = "yyyy-mm-dd".into();
    }
    let chart = &mut sheets_mut(&mut d)[1].charts[0];
    chart.category_labels.date_axis = true;
    chart.edits.category_labels = true;
    formats::save(&mut d, &path).unwrap();
    let mut d = formats::open(&path).unwrap();
    let category_cache = |doc: &Document| {
        group(&xml(doc, 1), "棒")
            .child("ser")
            .unwrap()
            .child("cat")
            .unwrap()
            .child("numRef")
            .unwrap()
            .child("numCache")
            .unwrap()
            .clone()
    };
    assert_eq!(
        category_cache(&d).child("formatCode").unwrap().text(),
        "yyyy-mm-dd"
    );
    sheets_mut(&mut d)[0].ensure_cell(2, 1).style.number_format = "m/d".into();
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 3, 1).unwrap();
    let cache = category_cache(&d);
    assert_eq!(cache.child("formatCode").unwrap().text(), "m/d");
    assert_eq!(cache.child("ptCount").unwrap().attr("val"), Some("7"));
}

#[test]
fn row_insert_updates_preserved_radar_and_cross_sheet_bubble_series() {
    let temp = Temp::new();
    let mut doc = book("棒");
    let mut coordinates = Sheet::new("座標");
    for row in 2..=5 {
        coordinates.ensure_cell(row, 2).input = row.to_string();
    }
    sheets_mut(&mut doc).push(coordinates);
    let path = temp.0.join("radar-combination.xlsx");
    formats::save(&mut doc, &path).unwrap();
    let part = sheets(&doc)[0].charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut chart = package.get(&part).unwrap();
    let plot = chart
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    let bars = plot.child("barChart").unwrap();
    let mut radar = plot.new_child("radarChart");
    radar.push(radar.new_child("radarStyle").with("val", "standard"));
    radar.push(bars.child("ser").unwrap().clone());
    for axis in bars.elements().filter(|node| node.local() == "axId") {
        radar.push(axis.clone());
    }
    let index = plot
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(element) if element.local() == "barChart"))
        .unwrap();
    plot.children.insert(index + 1, Node::Element(radar));
    let mut bubble = plot.new_child("bubbleChart");
    for axis in plot
        .child("barChart")
        .unwrap()
        .elements()
        .filter(|node| node.local() == "axId")
    {
        bubble.push(axis.clone());
    }
    let mut series = bubble.new_child("ser");
    series.push(series.new_child("idx").with("val", "7"));
    series.push(series.new_child("order").with("val", "0"));
    let mut paint = series.new_child("spPr");
    let gradient = formats::Element::new("a:gradFill");
    let mut stops = gradient.new_child("a:gsLst");
    for (position, color) in [("0", "326498"), ("100000", "FFFFFF")] {
        let mut stop = stops.new_child("a:gs").with("pos", position);
        stop.push(stop.new_child("a:srgbClr").with("val", color));
        stops.push(stop);
    }
    let mut gradient = gradient;
    gradient.push(stops);
    gradient.push(gradient.new_child("a:lin").with("ang", "0"));
    paint.push(gradient);
    let mut line = paint.new_child("a:ln").with("w", "25400");
    let mut fill = line.new_child("a:solidFill");
    fill.push(fill.new_child("a:srgbClr").with("val", "AB1234"));
    line.push(fill);
    paint.push(line);
    series.push(paint);
    let mut point = series.new_child("dPt");
    point.push(point.new_child("idx").with("val", "1"));
    series.push(point);
    let mut labels = series.new_child("dLbls");
    let mut label = labels.new_child("dLbl");
    label.push(label.new_child("idx").with("val", "1"));
    labels.push(label);
    series.push(labels);
    let mut y = series.new_child("yVal");
    let mut values = y.new_child("numRef");
    values.push(values.value_child("f", "'座標'!$B$2:$B$5"));
    y.push(values);
    series.push(y);
    let mut size = series.new_child("bubbleSize");
    let mut reference = size.new_child("numRef");
    reference.push(reference.value_child("f", "'O''Brien !日本語'!$C$2:$C$5"));
    size.push(reference);
    series.push(size);
    bubble.children.insert(0, Node::Element(series));
    plot.children.insert(index + 2, Node::Element(bubble));
    package.put(&part, &chart);
    package.write(&path).unwrap();

    let mut doc = formats::open(&path).unwrap();
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 3, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let chart = Package::read(&path).unwrap().get(&part).unwrap();
    let values = chart
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("radarChart")
        .unwrap()
        .child("ser")
        .unwrap()
        .child("val")
        .unwrap()
        .child("numRef")
        .unwrap();
    assert!(values.child("f").unwrap().text().ends_with("$B$2:$B$6"));
    let cache = values.child("numCache").unwrap();
    assert_eq!(cache.child("ptCount").unwrap().attr("val"), Some("5"));
    assert!(cache.elements().any(|point| {
        point.attr("idx") == Some("2") && point.child("v").is_some_and(|value| value.text() == "8")
    }));
    let bubble = chart
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("bubbleChart")
        .unwrap()
        .child("ser")
        .unwrap();
    assert_eq!(
        bubble
            .child("yVal")
            .unwrap()
            .child("numRef")
            .unwrap()
            .child("f")
            .unwrap()
            .text(),
        "'座標'!$B$2:$B$5",
    );
    let index = |point: &Element| point.child("idx").unwrap().attr("val") == Some("2");
    assert!(index(bubble.child("dPt").unwrap()));
    assert!(index(bubble.child("dLbls").unwrap().child("dLbl").unwrap()));
    let size = bubble.child("bubbleSize").unwrap().child("numRef").unwrap();
    assert!(size.child("f").unwrap().text().ends_with("$C$2:$C$6"));
    let cache = size.child("numCache").unwrap();
    assert_eq!(cache.child("ptCount").unwrap().attr("val"), Some("5"));
    assert!(cache.elements().any(|point| {
        point.attr("idx") == Some("2") && point.child("v").is_some_and(|value| value.text() == "2")
    }));
    let mut package = Package::read(&path).unwrap();
    let mut chart = package.get(&part).unwrap();
    let plot = chart
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    plot.remove("barChart");
    plot.remove("radarChart");
    if let Some(axis) = plot.child_mut("catAx") {
        axis.name = axis.name.replace("catAx", "valAx");
    }
    let root = chart.child_mut("chart").unwrap();
    if root.child("legend").is_none() {
        let mut legend = root.new_child("legend");
        legend.push(legend.new_child("legendPos").with("val", "r"));
        let index = root
            .children
            .iter()
            .position(
                |node| matches!(node, Node::Element(element) if element.local() == "plotVisOnly"),
            )
            .unwrap_or(root.children.len());
        root.children.insert(index, Node::Element(legend));
    }
    package.put(&part, &chart);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    assert_eq!(sheets(&doc)[0].charts[0].kind, "バブル");
    let bubble = &mut sheets_mut(&mut doc)[0].charts[0];
    bubble.category_labels.title = "横軸の座標".into();
    bubble.axis_display.title = "縦軸の座標".into();
    bubble.edits.axis_titles = [true; 2];
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::print_pages_for(&doc, &mut engine, layout::PrintScope::Sheet(0)).unwrap();
    let printed_text: String = pages
        .iter()
        .flat_map(|page| &page.draws)
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(printed_text.contains("横軸の座標"), "{printed_text}");
    assert!(printed_text.contains("縦軸の座標"), "{printed_text}");
    let bubbles = pages
        .iter()
        .flat_map(|page| &page.draws)
        .filter(|draw| {
            matches!(draw, Draw::Path { commands, stroke: Some(_), .. }
            if commands.iter().any(|command| matches!(command, PathCommand::Cubic(..))))
        })
        .count();
    assert!(
        bubbles >= 2,
        "expected at least two printed bubbles, found {bubbles}"
    );
    assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
        matches!(draw, Draw::GradientFill { stops, .. } if stops[0].1 == [50, 100, 152, 255])
    }));
    assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
        matches!(draw, Draw::GradientFill { bounds: [_, _, w, h], stops, .. }
            if (*w - 8.).abs() < 0.01 && (*h - 8.).abs() < 0.01
                && stops[0].1 == [50, 100, 152, 255])
    }));
    assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
        matches!(draw, Draw::Path { stroke: Some(stroke), .. }
            if stroke.color == [171, 18, 52, 255] && (stroke.width - 2.).abs() < 0.01)
    }));
    let mut visibility = doc.clone();
    let chart = &mut sheets_mut(&mut visibility)[0].charts[0];
    let mut xml = package.get(&part).unwrap();
    let group = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("bubbleChart")
        .unwrap();
    let mut control = group.child("ser").unwrap().clone();
    control.child_mut("idx").unwrap().set("val", "8");
    control.child_mut("order").unwrap().set("val", "1");
    control.remove("spPr");
    let size = control.child_mut("bubbleSize").unwrap();
    size.remove("numRef");
    let mut literal = size.new_child("numLit");
    literal.push(literal.new_child("ptCount").with("val", "5"));
    for index in 0..5 {
        let mut point = literal.new_child("pt").with("idx", &index.to_string());
        point.push(point.value_child("v", "2"));
        literal.push(point);
    }
    size.push(literal);
    group.children.insert(1, Node::Element(control));
    package.put(&part, &xml);
    chart.source_xml = Some(package.parts[&part].clone().into());
    let mut control_meta = chart.series[0].clone();
    control_meta.fill_gradient = None;
    control_meta.name = "比較".into();
    chart.series.push(control_meta);
    chart.pie.visible_only = true;
    sheets_mut(&mut visibility)[0].hidden_columns.insert(3);
    let hidden_sizes =
        layout::print_pages_for(&visibility, &mut engine, layout::PrintScope::Sheet(0)).unwrap();
    assert!(!hidden_sizes.iter().flat_map(|page| &page.draws).any(|draw| {
        matches!(draw, Draw::GradientFill { stops, .. } if stops[0].1 == [50, 100, 152, 255])
    }));
    assert!(
        hidden_sizes
            .iter()
            .flat_map(|page| &page.draws)
            .any(|draw| { matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "比") })
    );
    package = Package::read(&path).unwrap();
    // The fourth size is negative after the inserted row. Its Y value must
    // not change the plot or its automatic axis.
    let mut outlier = doc.clone();
    sheets_mut(&mut outlier)[1].ensure_cell(5, 2).input = "100000".into();
    outlier.recalculate();
    let after =
        layout::print_pages_for(&outlier, &mut engine, layout::PrintScope::Sheet(0)).unwrap();
    assert_eq!(engine.raster(&pages[0], 1.), engine.raster(&after[0], 1.));
    sheets_mut(&mut doc)[0].ensure_cell(1, 1).input = "確認".into();
    formats::save(&mut doc, &path).unwrap();
    let saved = Package::read(&path).unwrap();
    assert_eq!(saved.parts[&part], package.parts[&part]);
    sheets_mut(&mut doc)[0].ensure_cell(2, 3).input = "17".into();
    let bubble = &mut sheets_mut(&mut doc)[0].charts[0];
    bubble.title = "売上と規模 🦀".into();
    bubble.edits.title = true;
    bubble.scale.maximum = Some(20.);
    bubble.edits.scale = true;
    bubble.major_unit = Some(5.);
    bubble.edits.major_unit = true;
    bubble.edits.series.entry(0).or_default().legend_hidden = Some(true);
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    assert_eq!(sheets(&doc)[0].charts[0].title, "売上と規模 🦀");
    assert_eq!(sheets(&doc)[0].charts[0].scale.maximum, Some(20.));
    assert_eq!(sheets(&doc)[0].charts[0].major_unit, Some(5.));
    let saved = Package::read(&path).unwrap().get(&part).unwrap();
    let legend = saved.child("chart").unwrap().child("legend").unwrap();
    let entry = legend.child("legendEntry").unwrap();
    assert_eq!(entry.child("idx").unwrap().attr("val"), Some("7"));
    assert_eq!(entry.child("delete").unwrap().attr("val"), Some("1"));
    let hidden = layout::print_pages_for(&doc, &mut engine, layout::PrintScope::Sheet(0)).unwrap();
    assert!(!hidden.iter().flat_map(|page| &page.draws).any(|draw| {
        matches!(draw, Draw::GradientFill { bounds: [_, _, w, h], .. }
            if (*w - 8.).abs() < 0.01 && (*h - 8.).abs() < 0.01)
    }));
    let cache = saved
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("bubbleChart")
        .unwrap()
        .child("ser")
        .unwrap()
        .child("bubbleSize")
        .unwrap()
        .child("numRef")
        .unwrap()
        .child("numCache")
        .unwrap();
    assert!(cache.elements().any(|point| point.attr("idx") == Some("0")
        && point.child("v").is_some_and(|value| value.text() == "17")));
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 3, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let chart = Package::read(&path).unwrap().get(&part).unwrap();
    let series = chart
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("bubbleChart")
        .unwrap()
        .child("ser")
        .unwrap();
    let size = series.child("bubbleSize").unwrap().child("numRef").unwrap();
    assert!(size.child("f").unwrap().text().ends_with("$C$2:$C$7"));
}

#[test]
fn value_only_chart_series_keep_live_values_without_category_references() {
    let t = Temp::new();
    let mut doc = book("棒");
    let chart = sheets_mut(&mut doc)[0].charts.remove(0);
    let mut owner = Sheet::new("数値グラフ");
    owner.charts.push(chart);
    sheets_mut(&mut doc).push(owner);
    let path = t.0.join("values-only.xlsx");
    formats::save(&mut doc, &path).unwrap();
    let part = sheets(&doc)[1].charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut xml = package.get(&part).unwrap();
    let group = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("barChart")
        .unwrap();
    for series in group.elements_mut().filter(|node| node.local() == "ser") {
        series.remove("cat");
        let formula = series
            .child_mut("val")
            .unwrap()
            .child_mut("numRef")
            .unwrap()
            .child_mut("f")
            .unwrap();
        let text = formula.text().replace("数値グラフ", "O''Brien !日本語");
        formula.children = vec![Node::Text(text)];
    }
    package.put(&part, &xml);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let raster = |doc: &Document| {
        let mut engine = TextEngine::default();
        let pages =
            layout::print_pages_for(doc, &mut engine, layout::PrintScope::Sheet(1)).unwrap();
        assert!(
            pages
                .iter()
                .flat_map(|page| &page.draws)
                .filter(|draw| matches!(
                    draw,
                    Draw::Rect {
                        color: [200, 70, 70],
                        ..
                    } | Draw::Path {
                        fill: Some([200, 70, 70, 255]),
                        ..
                    }
                ))
                .count()
                >= 4
        );
        pages
            .iter()
            .map(|page| engine.raster(page, 1.))
            .collect::<Vec<_>>()
    };
    let before = raster(&doc);
    sheets_mut(&mut doc)[0].ensure_cell(2, 2).input = "25".into();
    doc.recalculate();
    let updated = raster(&doc);
    assert_ne!(before, updated);
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(raster(&formats::open(&path).unwrap()), updated);

    for (tag, format, labels, expected) in [
        (
            "strLit",
            None,
            [(3, "四番目"), (0, "一番目"), (2, "三番目")],
            ["一番目", "三番目", "四番目"],
        ),
        (
            "numLit",
            Some("0.0%"),
            [(3, "0.125"), (0, "0.01"), (2, "0.075")],
            ["1.0%", "7.5%", "12.5%"],
        ),
        (
            "numLit",
            Some("yyyy-mm-dd"),
            [(3, "3"), (0, "0"), (2, "2")],
            ["1904-01-01", "1904-01-03", "1904-01-04"],
        ),
    ] {
        let mut package = Package::read(&path).unwrap();
        let mut workbook = package.get("xl/workbook.xml").unwrap();
        if workbook.child("workbookPr").is_none() {
            workbook
                .children
                .insert(0, Node::Element(workbook.new_child("workbookPr")));
        }
        workbook
            .child_mut("workbookPr")
            .unwrap()
            .set("date1904", "1");
        package.put("xl/workbook.xml", &workbook);
        let part = sheets(&doc)[1].charts[0].source_part.as_ref().unwrap();
        let mut xml = package.get(part).unwrap();
        let group = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut("barChart")
            .unwrap();
        for series in group.elements_mut().filter(|node| node.local() == "ser") {
            series.remove("cat");
            let mut categories = series.new_child("cat");
            let mut literal = categories.new_child(tag);
            if let Some(format) = format {
                literal.push(literal.value_child("formatCode", format));
            }
            literal.push(literal.new_child("ptCount").with("val", "4"));
            for (index, label) in labels {
                let mut point = literal.new_child("pt").with("idx", &index.to_string());
                point.push(point.value_child("v", label));
                literal.push(point);
            }
            categories.push(literal);
            let index = series
                .children
                .iter()
                .position(|node| {
                    matches!(
                        node, Node::Element(element) if element.local() == "val"
                    )
                })
                .unwrap();
            series.children.insert(index, Node::Element(categories));
        }
        package.put(part, &xml);
        package.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        let mut engine = TextEngine::default();
        let pages =
            layout::print_pages_for(&doc, &mut engine, layout::PrintScope::Sheet(1)).unwrap();
        let text: String = pages
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| {
                if let Draw::Glyph(glyph) = draw {
                    Some(glyph.unicode.as_str())
                } else {
                    None
                }
            })
            .collect();
        assert!(text.find(expected[0]).unwrap() < text.find(expected[1]).unwrap());
        assert!(text.find(expected[1]).unwrap() < text.find(expected[2]).unwrap());
        assert_ne!(raster(&doc), updated);
        if format == Some("yyyy-mm-dd") {
            let mut date_axis = doc.clone();
            let Content::Sheets(sheets) = &mut date_axis.content else {
                unreachable!()
            };
            let chart = &mut sheets[1].charts[0];
            chart.category_labels.date_axis = true;
            // A daily major interval produces a tick for the missing literal point.
            chart.category_labels.date_intervals[0] = Some(("1".into(), "days".into()));
            for single_series in [false, true] {
                if single_series {
                    let Content::Sheets(sheets) = &mut date_axis.content else {
                        unreachable!()
                    };
                    sheets[1].charts[0].series.truncate(1);
                }
                let pages =
                    layout::print_pages_for(&date_axis, &mut engine, layout::PrintScope::Sheet(1))
                        .unwrap();
                let text: String = pages
                    .iter()
                    .flat_map(|page| &page.draws)
                    .filter_map(|draw| match draw {
                        Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                        _ => None,
                    })
                    .collect();
                assert!(text.contains("1904-01-02"), "{text}");
            }
        }
    }
}
#[test]
fn literal_numeric_series_draw_alongside_cell_references() {
    let t = Temp::new();
    let mut doc = book("棒");
    let path = t.0.join("literal-values.xlsx");
    formats::save(&mut doc, &path).unwrap();
    let part = sheets(&doc)[0].charts[0].source_part.as_ref().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut xml = package.get(part).unwrap();
    let series = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("barChart")
        .unwrap()
        .child_mut("ser")
        .unwrap();
    let values = series.child_mut("val").unwrap();
    values.remove("numRef");
    let mut literal = values.new_child("numLit");
    literal.push(literal.value_child("formatCode", "0.0"));
    literal.push(literal.new_child("ptCount").with("val", "4"));
    for (index, value) in [(3, "15"), (0, "9"), (2, "13")] {
        let mut point = literal.new_child("pt").with("idx", &index.to_string());
        point.push(point.value_child("v", value));
        literal.push(point);
    }
    values.push(literal);
    package.put(part, &xml);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let counts = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        [[200, 70, 70], [68, 114, 196]].map(|wanted| {
            pages.iter().flat_map(|page| &page.draws).filter(|draw| matches!(
                draw, Draw::Rect { color, w, h, .. } if *color == wanted && *w > 0. && *h > 0.
            )).count()
        })
    };
    assert_eq!(counts(&doc), [3, 4]);
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(counts(&formats::open(&path).unwrap()), [3, 4]);
}

#[test]
fn unsupported_compound_references_and_chart_overflow_fail_atomically() {
    let t = Temp::new();
    let d = fixture(&t, "棒");
    let mut overflow = d.clone();
    let c = &mut sheets_mut(&mut overflow)[0].charts[0];
    let DrawingAnchor::TwoCell { to, .. } = c.anchor.as_mut().unwrap() else {
        panic!()
    };
    to.row = 1_048_576;
    let before = serde_json::to_vec(&overflow).unwrap();
    assert!(sheet_edit::apply(&mut overflow, 0, Axis::Row, Action::Insert, 1, 1).is_err());
    assert_eq!(serde_json::to_vec(&overflow).unwrap(), before);
    let mut p = d.package.as_deref().unwrap().clone();
    let part = sheets(&d)[0].charts[0].source_part.clone().unwrap();
    let mut x = p.get(&part).unwrap();
    let f = group_mut(&mut x, "棒")
        .child_mut("ser")
        .unwrap()
        .child_mut("val")
        .unwrap()
        .child_mut("numRef")
        .unwrap()
        .child_mut("f")
        .unwrap();
    f.children = vec![Node::Text(
        "('O''Brien !日本語'!$B$2:$B$3,'O''Brien !日本語'!$B$5)".into(),
    )];
    p.put(&part, &x);
    let path = t.0.join("compound.xlsx");
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    let before = serde_json::to_vec(&d).unwrap();
    assert!(sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 3, 1).is_err());
    assert_eq!(serde_json::to_vec(&d).unwrap(), before);
}
#[test]
fn deleting_the_entire_anchor_removes_the_chart_on_repeated_save() {
    let t = Temp::new();
    let mut d = fixture(&t, "棒");
    let chart_part = sheets(&d)[0].charts[0].source_part.clone().unwrap();
    let mut package = d.package.as_deref().unwrap().clone();
    let part = package
        .parts
        .keys()
        .find(|name| name.starts_with("xl/drawings/") && name.ends_with(".xml"))
        .unwrap()
        .clone();
    let drawing = package.get(&part).unwrap();
    let id = drawing
        .elements()
        .find_map(|anchor| anchor.child("graphicFrame"))
        .unwrap()
        .child("nvGraphicFramePr")
        .unwrap()
        .child("cNvPr")
        .unwrap()
        .attr("id")
        .unwrap();
    let connector = format!(
        r#"<xdr:absoluteAnchor>
        <xdr:pos x="127000" y="127000"/><xdr:ext cx="254000" cy="254000"/>
        <xdr:cxnSp><xdr:nvCxnSpPr><xdr:cNvPr id="999" name="Connector"/>
          <xdr:cNvCxnSpPr><a:stCxn id="{id}" idx="0"/></xdr:cNvCxnSpPr>
        </xdr:nvCxnSpPr><xdr:spPr><a:prstGeom prst="line"><a:avLst/></a:prstGeom></xdr:spPr></xdr:cxnSp>
        <xdr:clientData/></xdr:absoluteAnchor>"#
    );
    let source = std::str::from_utf8(&package.parts[&part])
        .unwrap()
        .replace("</xdr:wsDr>", &format!("{connector}</xdr:wsDr>"));
    package.parts.insert(part.clone(), source.into_bytes());
    let source_path = t.0.join("connected.xlsx");
    package.write(&source_path).unwrap();
    d = formats::open(&source_path).unwrap();
    assert_eq!(sheets(&d)[0].shapes.len(), 1);
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Delete, 8, 11).unwrap();
    assert!(sheets(&d)[0].charts.is_empty());
    let path = t.0.join("removed.xlsx");
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        assert!(sheets(&d)[0].charts.is_empty());
        let package = d.package.as_deref().unwrap();
        assert!(!package.parts.contains_key(&chart_part));
        let types = package.get("[Content_Types].xml").unwrap();
        assert!(!types.elements().any(|element| {
            element
                .attr("PartName")
                .is_some_and(|name| name.trim_start_matches('/') == chart_part)
        }));
        let drawing = package.get(&part).unwrap();
        let connector = drawing
            .elements()
            .find_map(|anchor| anchor.child("cxnSp"))
            .unwrap();
        let properties = connector
            .child("nvCxnSpPr")
            .unwrap()
            .child("cNvCxnSpPr")
            .unwrap();
        assert!(properties.child("stCxn").is_none());
    }
}
#[test]
fn horizontal_references_refresh_caches_and_point_metadata_when_columns_move() {
    let t = Temp::new();
    let d = fixture(&t, "棒");
    let part = sheets(&d)[0].charts[0].source_part.clone().unwrap();
    let mut p = d.package.as_deref().unwrap().clone();
    let mut x = p.get(&part).unwrap();
    let ser = group_mut(&mut x, "棒").child_mut("ser").unwrap();
    for (name, area) in [("cat", "$A$2:$D$2"), ("val", "$A$3:$D$3")] {
        let f = ser
            .child_mut(name)
            .unwrap()
            .elements_mut()
            .next()
            .unwrap()
            .child_mut("f")
            .unwrap();
        f.children = vec![Node::Text(format!("'O''Brien !日本語'!{area}"))];
    }
    p.put(&part, &x);
    let path = t.0.join("horizontal.xlsx");
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    sheet_edit::apply(&mut d, 0, Axis::Column, Action::Insert, 2, 1).unwrap();
    let x = xml(&d, 0);
    let ser = group(&x, "棒").child("ser").unwrap();
    assert_eq!(indexed(ser, "dPt"), [2, 4]);
    let value = ser.child("val").unwrap().child("numRef").unwrap();
    assert_eq!(
        value.child("f").unwrap().text(),
        "'O''Brien !日本語'!$A$3:$E$3"
    );
    let cache = value.child("numCache").unwrap();
    assert_eq!(cache.child("ptCount").unwrap().attr("val"), Some("5"));
    let point = cache
        .elements()
        .find(|e| e.local() == "pt" && e.attr("idx") == Some("3"))
        .unwrap();
    assert_eq!(point.child("v").unwrap().text(), "2");
    assert_eq!(point.attr("physical-cache"), Some("row4"));
    formats::save(&mut d, &path).unwrap();
    assert!(
        formulas(&xml(&formats::open(&path).unwrap(), 0))
            .iter()
            .any(|f| f.ends_with("$A$3:$E$3"))
    );
}
#[test]
fn recovered_deleted_references_keep_default_xml_namespaces_and_pending_edits() {
    let t = Temp::new();
    let d = fixture(&t, "棒");
    let part = sheets(&d)[0].charts[0].source_part.clone().unwrap();
    let mut p = d.package.as_deref().unwrap().clone();
    let source = String::from_utf8(p.parts[&part].clone())
        .unwrap()
        .replace("xmlns:c=", "xmlns=")
        .replace("<c:", "<")
        .replace("</c:", "</");
    p.parts.insert(part.clone(), source.into_bytes());
    let path = t.0.join("default-namespace.xlsx");
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Delete, 2, 4).unwrap();
    let c = &mut sheets_mut(&mut d)[0].charts[0];
    c.title = "復旧後のタイトル 😀".into();
    c.edits.title = true;
    c.legend_position = LegendPosition::Left;
    c.edits.legend_position = true;
    d = serde_json::from_slice(&serde_json::to_vec(&d).unwrap()).unwrap();
    d.recalculate();
    formats::save(&mut d, &t.0.join("recovered-default.xlsx")).unwrap();
    let c = &sheets(&d)[0].charts[0];
    assert_eq!(c.title, "復旧後のタイトル 😀");
    assert_eq!(c.range, "#REF!");
    assert_eq!(c.legend_position, LegendPosition::Left);
    let source = xml(&d, 0);
    assert_eq!(source.attr("preserved-chart"), Some("original"));
    let bytes = String::from_utf8(source.bytes()).unwrap();
    assert!(!bytes.contains("<c:"), "Unbound chart prefix: {bytes}");
}
