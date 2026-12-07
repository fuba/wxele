use wxele::{
    formats::{self, Element, Node, Package},
    layout::{self, Draw, TextEngine},
    model::*,
};
fn assert_grid_is_visible(page: &layout::Page, engine: &mut TextEngine) {
    let with_grid = engine.raster(page, 1.).2;
    let mut hidden = page.clone();
    hidden.draws.retain(|draw| {
        !matches!(
            draw,
            Draw::Line {
                color: [215, 223, 230],
                ..
            }
        )
    });
    // Subpixel centered strokes blend with the background; full-color pixels
    // are not required for a visible grid at this resolution.
    assert_ne!(with_grid, engine.raster(&hidden, 1.).2);
}
fn doc(kind: &str) -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut d.content {
        let s = &mut ss[0];
        s.name = "O'Brien 日本語".into();
        for r in 1..=5 {
            for (c, input) in [
                (1, format!("Item {r}")),
                (2, r.to_string()),
                (4, format!("更新項目{r}")),
                (5, (r * 10).to_string()),
            ] {
                s.cells.insert(
                    address(r, c),
                    Cell {
                        input,
                        ..Default::default()
                    },
                );
            }
        }
        s.charts.push({
            let mut chart = Chart::new("Original", kind, "A1:B4");
            chart.series_legend = false;
            chart.z_order = 0;
            chart.anchor = Some(DrawingAnchor::Absolute {
                x: 30.,
                y: 50.,
                width: 400.,
                height: 280.,
            });
            chart
        });
    }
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
fn path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "wxele-chart-edit-{}-{name}.xlsx",
        std::process::id()
    ))
}
fn group(kind: &str) -> &str {
    match kind {
        "棒" | "横棒" => "barChart",
        "折れ線" => "lineChart",
        "面" => "areaChart",
        "円" => "pieChart",
        _ => "doughnutChart",
    }
}

#[test]
fn legend_uses_cached_series_name_only_when_its_sheet_is_missing() {
    let file = path("detached-series-name");
    let mut book = doc("棒");
    sheet_mut(&mut book).charts[0].series_legend = true;
    formats::save(&mut book, &file).unwrap();
    let part = sheet(&book).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&file).unwrap();
    let mut xml = package.get(&part).unwrap();
    let series = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("barChart")
        .unwrap()
        .child_mut("ser")
        .unwrap();
    series.remove("tx");
    let mut title = series.new_child("tx");
    let mut reference = title.new_child("strRef");
    reference.push(reference.value_child("f", "'凡例の元データ'!$A$1"));
    let mut cache = reference.new_child("strCache");
    cache.push(cache.new_child("ptCount").with("val", "1"));
    let mut point = cache.new_child("pt").with("idx", "0");
    point.push(point.value_child("v", "保存済み売上"));
    cache.push(point);
    reference.push(cache);
    title.push(reference);
    series.children.insert(2, Node::Element(title));
    package.put(&part, &xml);
    package.write(&file).unwrap();

    let mut book = formats::open(&file).unwrap();
    let chart_text = |book: &Document| {
        layout::print_pages_for(
            book,
            &mut TextEngine::default(),
            layout::PrintScope::Sheet(0),
        )
        .unwrap()
        .into_iter()
        .flat_map(|page| page.draws)
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode),
            _ => None,
        })
        .collect::<String>()
    };
    assert!(chart_text(&book).contains("保存済み売上"));
    let Content::Sheets(sheets) = &mut book.content else {
        unreachable!()
    };
    let mut names = Sheet::new("凡例の元データ");
    names.ensure_cell(1, 1).display = "現在の売上".into();
    sheets.push(names);
    assert!(chart_text(&book).contains("現在の売上"));
    let Content::Sheets(sheets) = &mut book.content else {
        unreachable!()
    };
    sheets[1].ensure_cell(1, 1).display.clear();
    let text = chart_text(&book);
    assert!(text.contains("系列1"), "{text}");
    assert!(!text.contains("保存済み売上"), "{text}");
    std::fs::remove_file(file).unwrap();
}

#[test]
fn chart_uses_separate_horizontal_ranges_on_the_same_sheet() {
    let file = path("horizontal-series-ranges");
    let mut book = doc("棒");
    for (column, name) in [(4, "北海道"), (5, "東北"), (6, "関東"), (7, "九州")] {
        let sheet = sheet_mut(&mut book);
        sheet.ensure_cell(1, column).input = name.into();
        sheet.ensure_cell(3, column).input = column.to_string();
    }
    formats::save(&mut book, &file).unwrap();
    let part = sheet(&book).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&file).unwrap();
    let mut xml = package.get(&part).unwrap();
    let series = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("barChart")
        .unwrap()
        .child_mut("ser")
        .unwrap();
    for (kind, range) in [("cat", "$D$1:$G$1"), ("val", "$D$3:$G$3")] {
        let reference = series
            .child_mut(kind)
            .unwrap()
            .elements_mut()
            .find(|node| matches!(node.local(), "strRef" | "numRef"))
            .unwrap();
        reference.child_mut("f").unwrap().children =
            vec![Node::Text(format!("'O''Brien 日本語'!{range}"))];
    }
    package.put(&part, &xml);
    package.write(&file).unwrap();

    let mut book = formats::open(&file).unwrap();
    sheet_mut(&mut book).ensure_cell(1, 5).input = "更新項目".into();
    book.recalculate();
    formats::save(&mut book, &file).unwrap();
    let book = formats::open(&file).unwrap();
    let pages = layout::print_pages_for(
        &book,
        &mut TextEngine::default(),
        layout::PrintScope::Workbook,
    )
    .unwrap();
    assert!(pages.iter().any(|page| {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.color == [55, 65, 80] => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
            .contains("北海道更新項目関東九州")
    }));
    let package = Package::read(&file).unwrap();
    let mut xml = package.get(&part).unwrap();
    let category = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("barChart")
        .unwrap()
        .child_mut("ser")
        .unwrap()
        .child_mut("cat")
        .unwrap();
    let missing = "'利用できないシート'!$D$1:$G$1";
    category
        .child_mut("strRef")
        .unwrap()
        .child_mut("f")
        .unwrap()
        .children = vec![Node::Text(missing.into())];
    let cached_text = |package: &Package, xml: &Element| {
        let mut package = package.clone();
        package.put(&part, xml);
        package.write(&file).unwrap();
        let document = formats::open(&file).unwrap();
        let sheet = sheet(&document);
        layout::chart_surface(
            sheet,
            &sheet.charts[0],
            &mut TextEngine::default(),
            400.,
            280.,
        )
        .draws
        .into_iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode),
            _ => None,
        })
        .collect::<String>()
    };
    let text = cached_text(&package, &xml);
    assert!(text.contains("北海道更新項目関東九州"), "{text}");
    let category = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("barChart")
        .unwrap()
        .child_mut("ser")
        .unwrap()
        .child_mut("cat")
        .unwrap();
    category.remove("strRef");
    let mut reference = category.new_child("numRef");
    reference.push(reference.value_child("f", missing));
    let mut cache = reference.new_child("numCache");
    cache.push(cache.value_child("formatCode", "0\"月\""));
    cache.push(cache.new_child("ptCount").with("val", "4"));
    for index in 0..4 {
        let mut point = cache.new_child("pt").with("idx", &index.to_string());
        point.push(point.value_child("v", &(index + 1).to_string()));
        cache.push(point);
    }
    reference.push(cache);
    category.push(reference);
    let text = cached_text(&package, &xml);
    assert!(text.contains("1月2月3月4月"), "{text}");
    std::fs::remove_file(file).unwrap();
}

#[test]
fn multi_level_categories_follow_cells_and_refresh_chart_cache() {
    let file = path("multi-level-categories");
    let mut book = doc("棒");
    for row in 1..=4 {
        let sheet = sheet_mut(&mut book);
        sheet.ensure_cell(row, 3).input = "部門".into();
        sheet.ensure_cell(row, 4).input = if row == 2 { "" } else { "地域" }.into();
        sheet.ensure_cell(row, 5).input = format!("項目{row}");
    }
    sheet_mut(&mut book).merges.push("D1:D2".into());
    formats::save(&mut book, &file).unwrap();
    let part = sheet(&book).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&file).unwrap();
    let mut xml = package.get(&part).unwrap();
    let series = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("barChart")
        .unwrap()
        .child_mut("ser")
        .unwrap();
    let category = series.child_mut("cat").unwrap();
    category.remove("strRef");
    let mut reference = category.new_child("multiLvlStrRef");
    reference.push(reference.value_child("f", "'O''Brien 日本語'!$C$1:$E$4"));
    category.push(reference);
    package.put(&part, &xml);
    package.write(&file).unwrap();

    let mut book = formats::open(&file).unwrap();
    let chart_text_at = |book: &Document, height| {
        let sheet = sheet(book);
        let mut chart = sheet.charts[0].clone();
        chart.title.clear();
        let page = layout::chart_surface(sheet, &chart, &mut TextEngine::default(), 400., height);
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    let chart_text = |book: &Document| chart_text_at(book, 280.);
    let text = chart_text(&book);
    assert!(text.contains("項目1項目2項目3項目4地域"), "{text}");
    assert!(text.contains("部門"), "{text}");
    let compact = chart_text_at(&book, 102.);
    assert!(compact.contains("項目1項目2項目3項目4地域"), "{compact}");
    assert!(!compact.contains("部門"), "{compact}");
    let smallest = chart_text_at(&book, 85.);
    assert!(smallest.contains("項目1項目2項目3項目4"), "{smallest}");
    assert!(
        !smallest.contains("地域") && !smallest.contains("部門"),
        "{smallest}"
    );
    sheet_mut(&mut book).ensure_cell(1, 4).input = "更新".into();
    book.recalculate();
    assert!(chart_text(&book).contains("項目1項目2項目3項目4更新地域"));
    formats::save(&mut book, &file).unwrap();
    let xml = Package::read(&file).unwrap().get(&part).unwrap();
    let mut caches = Vec::new();
    xml.all("multiLvlStrCache", &mut caches);
    let levels: Vec<_> = caches[0]
        .elements()
        .filter(|node| node.local() == "lvl")
        .collect();
    let first = |index: usize| {
        levels[index]
            .child("pt")
            .unwrap()
            .child("v")
            .unwrap()
            .text()
    };
    assert_eq!(first(0), "項目1");
    assert_eq!(first(1), "更新");
    let reopened = formats::open(&file).unwrap();
    assert!(chart_text(&reopened).contains("項目1項目2項目3項目4更新地域"));
    let saved = Package::read(&file).unwrap();
    let mut detached = saved.clone();
    let mut xml = detached.get(&part).unwrap();
    let series = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("barChart")
        .unwrap()
        .child_mut("ser")
        .unwrap();
    let reference = series
        .child_mut("cat")
        .unwrap()
        .child_mut("multiLvlStrRef")
        .unwrap();
    let formula = reference.value_child("f", "'参照できないシート'!$C$1:$E$4");
    *reference.child_mut("f").unwrap() = formula;
    let reference = series
        .child_mut("val")
        .unwrap()
        .child_mut("numRef")
        .unwrap();
    let formula = reference.value_child("f", "'参照できないシート'!$B$1:$B$4");
    *reference.child_mut("f").unwrap() = formula;
    detached.put(&part, &xml);
    detached.write(&file).unwrap();
    let text = chart_text(&formats::open(&file).unwrap());
    assert!(text.contains("項目1項目2項目3項目4"), "{text}");
    assert!(text.contains("更新") && text.contains("地域"), "{text}");
    saved.write(&file).unwrap();
    let pages = layout::print_pages_for(
        &reopened,
        &mut TextEngine::default(),
        layout::PrintScope::Workbook,
    )
    .unwrap();
    assert!(pages.iter().any(|page| {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
            .contains("項目1項目2項目3項目4更新地域")
    }));
    let mut package = Package::read(&file).unwrap();
    let mut xml = package.get(&part).unwrap();
    let axis = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("catAx")
        .unwrap();
    axis.push(axis.new_child("noMultiLvlLbl").with("val", "1"));
    package.put(&part, &xml);
    package.write(&file).unwrap();
    let text = chart_text(&formats::open(&file).unwrap());
    assert!(text.contains("項目2"));
    assert!(!text.contains("更新"));
    let plot = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    plot.child_mut("catAx").unwrap().remove("noMultiLvlLbl");
    plot.child_mut("barChart")
        .unwrap()
        .child_mut("barDir")
        .unwrap()
        .set("val", "bar");
    package.put(&part, &xml);
    package.write(&file).unwrap();
    let text = chart_text(&formats::open(&file).unwrap());
    assert!(text.contains("項目1項目2項目3項目4更新地域"), "{text}");
    let mut edited = formats::open(&file).unwrap();
    let sheet = sheet_mut(&mut edited);
    for row in 1..=4 {
        sheet.ensure_cell(row, 6).input = "新分類".into();
        sheet.ensure_cell(row, 7).input = format!("新{row}");
    }
    sheet.charts[0]
        .edits
        .series
        .entry(0)
        .or_default()
        .source_ranges = Some([
        "'O''Brien 日本語'!$F$1:$G$4".into(),
        "'O''Brien 日本語'!$B$1:$B$4".into(),
    ]);
    edited.recalculate();
    assert!(chart_text(&edited).contains("新1新2新3新4新分類"));
    formats::save(&mut edited, &file).unwrap();
    let xml = Package::read(&file).unwrap().get(&part).unwrap();
    let mut references = Vec::new();
    xml.all("multiLvlStrRef", &mut references);
    assert_eq!(
        references[0].child("f").unwrap().text(),
        "'O''Brien 日本語'!$F$1:$G$4"
    );
    assert!(chart_text(&formats::open(&file).unwrap()).contains("新1新2新3新4新分類"));
    let mut hidden = formats::open(&file).unwrap();
    let chart = &mut sheet_mut(&mut hidden).charts[0];
    assert_eq!(chart.category_labels.show_all_levels, Some(true));
    chart.category_labels.show_all_levels = Some(false);
    chart.edits.category_labels = true;
    let text = chart_text(&hidden);
    assert!(text.contains("新1新2新3新4"), "{text}");
    assert!(!text.contains("新分類"), "{text}");
    formats::save(&mut hidden, &file).unwrap();
    let mut reopened = formats::open(&file).unwrap();
    let chart = &mut sheet_mut(&mut reopened).charts[0];
    assert_eq!(chart.category_labels.show_all_levels, Some(false));
    chart.category_labels.show_all_levels = Some(true);
    chart.edits.category_labels = true;
    assert!(chart_text(&reopened).contains("新1新2新3新4新分類"));
    formats::save(&mut reopened, &file).unwrap();
    assert!(chart_text(&formats::open(&file).unwrap()).contains("新1新2新3新4新分類"));
    std::fs::remove_file(file).unwrap();
}

#[test]
fn imported_chart_error_bars_print_with_direction_and_caps() {
    for (chart_kind, kind, direction, end_caps) in [
        ("折れ線", "fixedVal", "both", true),
        ("折れ線", "percentage", "plus", false),
        ("折れ線", "cust", "both", true),
        ("折れ線", "stdDev", "both", true),
        ("折れ線", "stdErr", "plus", false),
        ("棒", "fixedVal", "both", true),
        ("横棒", "fixedVal", "both", true),
        ("面", "fixedVal", "both", true),
    ] {
        let file = path(&format!("error-bars-{chart_kind}-{kind}"));
        let mut document = doc(chart_kind);
        let custom = kind == "cust";
        if custom {
            for (row, amount) in [(1, "1"), (2, "2"), (4, "1")] {
                sheet_mut(&mut document).ensure_cell(row, 6).input = amount.into();
            }
        }
        formats::save(&mut document, &file).unwrap();
        let part = sheet(&document).charts[0].source_part.clone().unwrap();
        let mut package = Package::read(&file).unwrap();
        let mut xml = package.get(&part).unwrap();
        let group = match chart_kind {
            "折れ線" => "lineChart",
            "面" => "areaChart",
            _ => "barChart",
        };
        let plot = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap();
        if chart_kind == "折れ線" && kind == "fixedVal" {
            let axis = plot.child_mut("catAx").unwrap();
            axis.remove("lblOffset");
            axis.push(axis.new_child("lblOffset").with("val", "300"));
        }
        let series = plot.child_mut(group).unwrap().child_mut("ser").unwrap();
        let mut bars = series.new_child("errBars");
        for (name, value) in [
            ("errBarType", direction),
            ("errValType", kind),
            ("noEndCap", if end_caps { "0" } else { "1" }),
        ] {
            bars.push(bars.new_child(name).with("val", value));
        }
        if chart_kind == "折れ線" {
            bars.children
                .insert(0, Node::Element(bars.new_child("errDir").with("val", "y")));
        }
        if custom {
            let points = |tag, values: &[(u32, &str)]| {
                let mut list = bars.new_child(tag);
                list.push(list.new_child("ptCount").with("val", "4"));
                for (index, value) in values {
                    let mut point = list.new_child("pt").with("idx", &index.to_string());
                    point.push(point.value_child("v", value));
                    list.push(point);
                }
                list
            };
            let mut plus = bars.new_child("plus");
            let mut reference = plus.new_child("numRef");
            reference.push(reference.value_child("f", "'O''Brien 日本語'!$F$1:$F$4"));
            reference.push(points("numCache", &[(2, "99")]));
            plus.push(reference);
            let mut minus = bars.new_child("minus");
            minus.push(points("numLit", &[(0, "2"), (2, "3")]));
            bars.push(plus);
            bars.push(minus);
        } else if kind != "stdErr" {
            bars.push(
                bars.new_child("val")
                    .with("val", if kind == "percentage" { "50" } else { "2" }),
            );
        }
        let mut shape = bars.new_child("spPr");
        let mut stroke = Element::new("a:ln").with("w", "25400");
        let mut fill = Element::new("a:solidFill");
        fill.push(Element::new("a:srgbClr").with("val", "CE1382"));
        stroke.push(fill);
        shape.push(stroke);
        bars.push(shape);
        series.push(bars);
        package.put(&part, &xml);
        package.write(&file).unwrap();

        let check = |document: &Document, removed_value: bool| {
            let sheet = sheet(document);
            let chart = &sheet.charts[0];
            let bars = chart.series[0].error_bars.as_ref().unwrap();
            assert_eq!(bars.end_caps, end_caps);
            assert_eq!(bars.minus, direction == "both");
            let mut engine = TextEngine::default();
            let surface = layout::chart_surface(sheet, chart, &mut engine, 400., 280.);
            let mut shafts = 0;
            let mut caps = 0;
            for (draw_index, draw) in surface.draws.iter().enumerate() {
                if let Draw::Path {
                    stroke: Some(stroke),
                    commands,
                    ..
                } = draw
                    && stroke.color == [206, 19, 130, 255]
                    && let [PathCommand::Move(a), PathCommand::Line(b)] = commands.as_slice()
                {
                    let horizontal = chart_kind == "横棒";
                    let category = usize::from(horizontal);
                    let value = 1 - category;
                    let shaft = a[category] == b[category] && a[value] != b[value];
                    shafts += usize::from(shaft);
                    caps += usize::from(a[value] == b[value] && a[category] != b[category]);
                    if matches!(chart_kind, "棒" | "横棒") && shaft {
                        assert!(surface.draws.iter().any(|draw| matches!(
                            draw, Draw::Rect { x, y, w, h, color: [20, 130, 120] }
                            if ([*x + *w / 2., *y + *h / 2.][category] - a[category]).abs() < 0.01
                        )));
                    }
                    if chart_kind == "折れ線" && kind == "fixedVal" && shaft {
                        let mid_y = (a[1] + b[1]) / 2.;
                        assert!(surface.draws[..draw_index].iter().any(|draw| matches!(
                            draw, Draw::Line { x, y, x2, y2, color: [20, 130, 120], .. }
                            if [(*x, *y), (*x2, *y2)].iter().any(|(x, y)| {
                                (*x - a[0]).abs() < 0.01 && (*y - mid_y).abs() < 0.01
                            })
                        )));
                    }
                    if chart_kind == "面" && shaft {
                        let midpoint = [a[0], (a[1] + b[1]) / 2.];
                        assert!(surface.draws[..draw_index].iter().any(|draw| matches!(
                            draw, Draw::Path { fill: Some([20, 130, 120, 255]), commands, .. }
                            if commands.iter().any(|command| match command {
                                PathCommand::Move(p) | PathCommand::Line(p) => {
                                    (p[0] - midpoint[0]).abs() < 0.01
                                        && (p[1] - midpoint[1]).abs() < 0.01
                                }
                                _ => false,
                            })
                        )));
                    }
                }
            }
            assert_eq!(shafts, if removed_value { 3 } else { 4 }, "{kind}");
            assert_eq!(
                caps,
                if custom {
                    5 - usize::from(removed_value)
                } else if end_caps {
                    8
                } else {
                    0
                },
                "{kind}"
            );
            assert!(
                layout::pages(document, &mut engine)
                    .unwrap()
                    .iter()
                    .flat_map(|page| &page.draws)
                    .any(
                        |draw| matches!(draw, Draw::Path { stroke: Some(stroke), .. }
                    if stroke.color == [206, 19, 130, 255])
                    )
            );
        };
        let mut reopened = formats::open(&file).unwrap();
        check(&reopened, false);
        if custom {
            sheet_mut(&mut reopened).cells.remove("F2");
            check(&reopened, true);
        }
        formats::save(&mut reopened, &file).unwrap();
        check(&formats::open(&file).unwrap(), custom);
        if custom {
            let saved = Package::read(&file).unwrap().get(&part).unwrap();
            let cache = saved
                .child("chart")
                .unwrap()
                .child("plotArea")
                .unwrap()
                .child("lineChart")
                .unwrap()
                .child("ser")
                .unwrap()
                .child("errBars")
                .unwrap()
                .child("plus")
                .unwrap()
                .child("numRef")
                .unwrap()
                .child("numCache")
                .unwrap();
            let values: Vec<_> = cache
                .elements()
                .filter(|point| point.local() == "pt")
                .map(|point| (point.attr("idx").unwrap(), point.child("v").unwrap().text()))
                .collect();
            assert_eq!(values, [("0", "1".into()), ("3", "1".into())]);

            use wxele::sheet_edit::{self, Action, Axis};
            let mut shifted = formats::open(&file).unwrap();
            sheet_edit::apply(&mut shifted, 0, Axis::Row, Action::Insert, 3, 1).unwrap();
            sheet_edit::apply(&mut shifted, 0, Axis::Column, Action::Insert, 6, 1).unwrap();
            check(&shifted, true);
            formats::save(&mut shifted, &file).unwrap();
            let saved = Package::read(&file).unwrap().get(&part).unwrap();
            let bars = saved
                .child("chart")
                .unwrap()
                .child("plotArea")
                .unwrap()
                .child("lineChart")
                .unwrap()
                .child("ser")
                .unwrap()
                .child("errBars")
                .unwrap();
            let reference = bars.child("plus").unwrap().child("numRef").unwrap();
            assert_eq!(
                reference.child("f").unwrap().text(),
                "'O''Brien 日本語'!$G$1:$G$5"
            );
            let literal = bars.child("minus").unwrap().child("numLit").unwrap();
            assert_eq!(literal.child("ptCount").unwrap().attr("val"), Some("5"));
            assert_eq!(
                literal
                    .elements()
                    .filter_map(|point| point.attr("idx"))
                    .collect::<Vec<_>>(),
                ["0", "3"]
            );
            check(&formats::open(&file).unwrap(), true);
        }
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn imported_line_chart_high_low_lines_appear_in_the_chart_and_print() {
    let file = path("high-low-lines");
    let mut doc = doc("折れ線");
    let chart = &mut sheet_mut(&mut doc).charts[0];
    chart.series = ["A1:B4", "D1:E4"]
        .into_iter()
        .enumerate()
        .map(|(index, range)| ChartSeries {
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
            name_cell: None,
            name: format!("Series {index}"),
            range: Some(range.into()),
            color: [20, 90, 120, 255],
        })
        .collect();
    formats::save(&mut doc, &file).unwrap();
    let part = sheet(&doc).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&file).unwrap();
    let mut xml = package.get(&part).unwrap();
    let group = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("lineChart")
        .unwrap();
    let mut lines = group.new_child("hiLowLines");
    let mut shape = lines.new_child("spPr");
    let mut stroke = Element::new("a:ln").with("w", "25400");
    let mut fill = Element::new("a:solidFill");
    fill.push(Element::new("a:srgbClr").with("val", "CE1382"));
    stroke.push(fill);
    stroke.push(Element::new("a:prstDash").with("val", "dash"));
    shape.push(stroke);
    lines.push(shape);
    group.push(lines);
    package.put(&part, &xml);
    package.write(&file).unwrap();
    let mut reopened = formats::open(&file).unwrap();
    let is_high_low = |draw: &Draw| {
        matches!(draw,
            Draw::Path { stroke: Some(stroke), commands, .. }
            if stroke.color == [206, 19, 130, 255]
                && matches!(commands.as_slice(), [PathCommand::Move(a), PathCommand::Line(b)] if a[0] == b[0] && a[1] != b[1])
        )
    };
    let target = sheet(&reopened);
    let mut engine = TextEngine::default();
    let chart = layout::chart_surface(target, &target.charts[0], &mut engine, 400., 280.);
    assert_eq!(
        chart.draws.iter().filter(|draw| is_high_low(draw)).count(),
        4
    );
    let pages = layout::pages(&reopened, &mut engine).unwrap();
    assert!(pages.iter().flat_map(|page| &page.draws).any(is_high_low));
    let mut clipped = target.charts[0].clone();
    clipped.axes.value_reversed = true;
    clipped.scale.minimum = Some(0.);
    clipped.scale.maximum = Some(1.);
    let clipped = layout::chart_surface(target, &clipped, &mut engine, 400., 280.);
    assert!(!clipped.draws.iter().any(|draw| matches!(
        draw, Draw::Path { stroke: Some(stroke), .. } if stroke.color == [206, 19, 130, 255]
    )));
    formats::save(&mut reopened, &file).unwrap();
    let mut reloaded = formats::open(&file).unwrap();
    assert_eq!(
        sheet(&reloaded).charts[0]
            .high_low_lines
            .as_ref()
            .unwrap()
            .color,
        Some([206, 19, 130, 255])
    );
    let chart = &mut sheet_mut(&mut reloaded).charts[0];
    chart.high_low_lines.as_mut().unwrap().outline.width_emu = Some(38_100);
    chart.edits.high_low_width = true;
    formats::save(&mut reloaded, &file).unwrap();
    let mut reloaded = formats::open(&file).unwrap();
    let chart = &mut sheet_mut(&mut reloaded).charts[0];
    let style = chart.high_low_lines.as_mut().unwrap();
    assert_eq!(style.color, Some([206, 19, 130, 255]));
    assert_eq!(style.outline.width_emu, Some(38_100));
    assert_eq!(style.outline.preset_dash.as_deref(), Some("dash"));
    style.color = Some([12, 34, 56, 128]);
    chart.edits.high_low_color = true;
    formats::save(&mut reloaded, &file).unwrap();
    let reloaded = formats::open(&file).unwrap();
    let style = sheet(&reloaded).charts[0].high_low_lines.as_ref().unwrap();
    assert_eq!(style.color, Some([12, 34, 56, 128]));
    assert_eq!(style.outline.width_emu, Some(38_100));
    assert_eq!(style.outline.preset_dash.as_deref(), Some("dash"));
    std::fs::remove_file(file).unwrap();
}

#[test]
fn area_charts_roundtrip_with_filled_series_and_print_layout() {
    for grouping in [
        BarGrouping::Clustered,
        BarGrouping::Stacked,
        BarGrouping::PercentStacked,
    ] {
        let file = path(&format!("area-{grouping:?}"));
        let mut document = doc("面");
        let chart = &mut sheet_mut(&mut document).charts[0];
        chart.grouping = grouping;
        chart.axes.category_reversed = true;
        chart.axes.value_reversed = true;
        chart.category_labels.label_offset = Some(240);
        let drop_style = ChartGridline {
            color: Some([130, 75, 25, 255]),
            outline: Default::default(),
        };
        chart.drop_lines = Some(drop_style.clone());
        let colors = [[200, 60, 35, 255], [10, 100, 180, 128]];
        let outline = ChartGridline {
            color: Some([55, 20, 115, 160]),
            outline: ChartMarkerOutline {
                width_emu: Some(25_400),
                preset_dash: Some("dash".into()),
                ..Default::default()
            },
        };
        chart.series = ["A1:B4", "D1:E4"]
            .into_iter()
            .zip(colors)
            .map(|(range, color)| ChartSeries {
                data_labels: None,
                error_bars: None,
                x_error_bars: None,
                range: Some(range.into()),
                name: range.into(),
                name_cell: None,
                color,
                trendlines: Vec::new(),
                smooth: None,
                line_style: Default::default(),
                fill_gradient: None,
                fill_outline: (color == colors[0]).then(|| outline.clone()),
                marker: None,
                point_markers: Default::default(),
                point_gradients: Default::default(),
                negative_fill: None,
                point_outlines: Default::default(),
                point_fills: Default::default(),
            })
            .collect();
        formats::save(&mut document, &file).unwrap();
        let mut document = formats::open(&file).unwrap();
        let data = sheet(&document);
        let chart = &data.charts[0];
        assert_eq!(chart.drop_lines.as_ref(), Some(&drop_style));
        assert_eq!(chart.series[0].fill_outline.as_ref(), Some(&outline));
        assert_eq!(chart.kind, "面");
        assert_eq!(chart.grouping, grouping);
        assert_eq!(
            chart
                .series
                .iter()
                .map(|series| series.color)
                .collect::<Vec<_>>(),
            colors
        );
        let filled_area = |draw: &Draw, color| {
            matches!(draw, Draw::Path {
            fill: Some(fill), commands, ..
        } if *fill == color && commands.len() == 9 && matches!(commands.last(), Some(PathCommand::Close)))
        };
        let mut engine = TextEngine::default();
        let surface = layout::chart_surface(data, chart, &mut engine, 400., 280.);
        let drop_endpoints = |draw: &Draw| match draw {
            Draw::Path {
                commands,
                stroke: Some(stroke),
                ..
            } if Some(stroke.color) == drop_style.color => match commands.as_slice() {
                [PathCommand::Move(start), PathCommand::Line(end)] if start[0] == end[0] => {
                    Some((*start, *end))
                }
                _ => None,
            },
            _ => None,
        };
        let check_drops = |page: &layout::Page| {
            let points = page
                .draws
                .iter()
                .filter_map(drop_endpoints)
                .collect::<Vec<_>>();
            assert_eq!(points.len(), 8);
            for (point, end) in points {
                assert!(page.draws.iter().any(|draw| {
                    matches!(draw, Draw::Path { fill: Some(fill), commands, .. }
                    if colors.contains(fill) && commands.iter().take(4).any(|command| {
                        matches!(command, PathCommand::Move(top) | PathCommand::Line(top)
                            if (point[0] - top[0]).abs() < 0.01 && (point[1] - top[1]).abs() < 0.01)
                    }))
                }));
                assert!(page.draws.iter().any(|draw| {
                    matches!(draw, Draw::Line { x, y, x2, y2, color: [150, 165, 175], .. }
                        if y == y2 && (*y - end[1]).abs() < 0.01 && (*x..=*x2).contains(&end[0]))
                }));
            }
        };
        check_drops(&surface);
        for color in colors {
            assert!(surface.draws.iter().any(|draw| filled_area(draw, color)));
        }
        let outlined_area = |draw: &Draw| {
            filled_area(draw, colors[0])
                && matches!(draw,
                Draw::Path { stroke: Some(stroke), .. }
                    if Some(stroke.color) == outline.color && stroke.width == 2. && !stroke.dash.is_empty())
        };
        assert!(surface.draws.iter().any(outlined_area));
        let pages = layout::pages(&document, &mut engine).unwrap();
        assert!(pages.iter().flat_map(|page| &page.draws).any(outlined_area));
        let printed_chart = pages
            .iter()
            .find(|page| page.draws.iter().any(outlined_area))
            .unwrap();
        check_drops(printed_chart);
        let chart = &mut sheet_mut(&mut document).charts[0];
        chart.title = "売上推移".into();
        chart.edits.title = true;
        chart.series[0].color = [145, 40, 80, 255];
        chart.edits.series.entry(0).or_default().color = true;
        formats::save(&mut document, &file).unwrap();
        let mut loaded = formats::open(&file).unwrap();
        assert_eq!(sheet(&loaded).charts[0].title, "売上推移");
        assert_eq!(sheet(&loaded).charts[0].grouping, grouping);
        assert_eq!(sheet(&loaded).charts[0].series[0].color, [145, 40, 80, 255]);
        assert_eq!(
            sheet(&loaded).charts[0].series[0].fill_outline.as_ref(),
            Some(&outline)
        );
        let chart = &mut sheet_mut(&mut loaded).charts[0];
        let mut edited_outline = outline.clone();
        edited_outline.color = Some([90, 110, 130, 192]);
        chart.series[0].fill_outline = Some(edited_outline.clone());
        chart.edits.series.entry(0).or_default().fill_outline_color = true;
        chart.drop_lines = None;
        chart.edits.drop_lines = true;
        formats::save(&mut loaded, &file).unwrap();
        let loaded = formats::open(&file).unwrap();
        let series = &sheet(&loaded).charts[0].series[0];
        assert_eq!(series.color, [145, 40, 80, 255]);
        assert_eq!(series.fill_outline.as_ref(), Some(&edited_outline));
        assert!(sheet(&loaded).charts[0].drop_lines.is_none());
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn xy_title_layout_and_y_axis_settings_survive_creation_and_edits() {
    let chart_page = |document: &Document, engine: &mut TextEngine| {
        let pages = layout::pages_for(
            document,
            engine,
            layout::PrintScope::Chart { sheet: 0, chart: 0 },
        )
        .unwrap();
        assert_eq!(pages.len(), 1);
        engine.raster(&pages[0], 1.)
    };
    let mut engine = TextEngine::default();
    for kind in ["散布図", "バブル"] {
        let file = path(&format!("{kind}-axis-settings"));
        let mut document = doc(kind);
        let sheet = sheet_mut(&mut document);
        for row in 1..=4 {
            for col in 2..=4 {
                sheet.ensure_cell(row, col).input = (row * col).to_string();
            }
        }
        let chart = &mut sheet.charts[0];
        chart.range = if kind == "バブル" { "B1:D4" } else { "B1:C4" }.into();
        chart.series.push(
            serde_json::from_value(serde_json::json!({
                "name": "測定値",
                "range": chart.range,
                "color": [20, 130, 120, 255],
            }))
            .unwrap(),
        );
        let scatter_line = ChartMarkerOutline {
            width_emu: Some(38_100),
            preset_dash: Some("dash".into()),
            custom_dash: None,
        };
        let bubble_outline = ChartGridline {
            color: Some([180, 10, 50, 255]),
            outline: scatter_line.clone(),
        };
        let bubble_fill = [45, 120, 210, 255];
        if kind == "散布図" {
            chart.series[0].line_style = scatter_line.clone();
            chart.series[0].smooth = Some(true);
        } else {
            chart.series[0].fill_outline = Some(bubble_outline.clone());
            chart.series[0].point_fills.insert(1, bubble_fill);
            chart.series[0].point_outlines.insert(2, bubble_outline.clone());
        }
        chart.major_unit = Some(2.);
        chart.category_crossing = ChartCrossing::Value(3.);
        chart.title = "売上 🦀".into();
        chart.title_style = Some(PieLabelTextStyle {
            font: "Noto Sans CJK JP".into(),
            size_hundredths: 1600,
            ..Default::default()
        });
        chart.title_runs = vec![PieLabelRun {
            range: 0.."売上".len(),
            style: PieLabelRunStyle {
                bold: Some(true),
                ..Default::default()
            },
        }];
        chart.category_labels.title = "日本語\nTiếng Việt".into();
        chart.category_labels.title_style = Some(PieLabelTextStyle {
            font: "Noto Sans CJK KR".into(),
            size_hundredths: 1350,
            ..Default::default()
        });
        chart.category_labels.title_runs = vec![PieLabelRun {
            range: "日本語\n".len().."日本語\nTiếng Việt".len(),
            style: PieLabelRunStyle {
                text_language: Some("vi-VN".into()),
                color: Some([28, 73, 130]),
                ..Default::default()
            },
        }];
        chart.axis_display.display_unit = Some("thousands".into());
        chart.axis_display.display_unit_label = Some(ChartDisplayUnitLabel {
            text: "千単位 🦀".into(),
            runs: vec![
                PieLabelRun {
                    range: 0.."千".len(),
                    style: PieLabelRunStyle {
                        text_language: Some("ja-JP".into()),
                        color: Some([30, 70, 120]),
                        ..Default::default()
                    },
                },
                PieLabelRun {
                    range: "千単位 ".len().."千単位 🦀".len(),
                    style: PieLabelRunStyle {
                        italic: Some(true),
                        ..Default::default()
                    },
                },
            ],
            position: [
                Some(ChartTitleCoordinate {
                    edge: true,
                    millionths: 200_000,
                }),
                None,
            ],
            style: Some(PieLabelTextStyle {
                bold: true,
                size_hundredths: 1250,
                ..Default::default()
            }),
            ..Default::default()
        });
        chart.scatter_x_display = Some(ChartAxisDisplay {
            display_unit: Some("hundreds".into()),
            display_unit_label: Some(ChartDisplayUnitLabel {
                reference: Some("'O''Brien 日本語'!$A$1".into()),
                text: "Item 1".into(),
                ..Default::default()
            }),
            ..Default::default()
        });
        let title_position = [
            Some(ChartTitleCoordinate {
                edge: true,
                millionths: 180_000,
            }),
            Some(ChartTitleCoordinate {
                edge: false,
                millionths: 90_000,
            }),
        ];
        chart.title_position = title_position;
        chart.title_overlay = true;
        document.recalculate();
        formats::save(&mut document, &file).unwrap();

        let mut reopened = formats::open(&file).unwrap();
        let chart = &mut sheet_mut(&mut reopened).charts[0];
        assert_eq!(chart.major_unit, Some(2.), "{kind}");
        assert_eq!(chart.category_crossing, ChartCrossing::Value(3.), "{kind}");
        assert_eq!(chart.title, "売上 🦀", "{kind}");
        let title_style = chart.title_style.as_ref().unwrap();
        assert_eq!((&*title_style.font, title_style.size_hundredths), ("Noto Sans CJK JP", 1600));
        assert_eq!(chart.title_runs[0].style.bold, Some(true), "{kind}");
        assert_eq!(chart.category_labels.title, "日本語\nTiếng Việt", "{kind}");
        let axis_style = chart.category_labels.title_style.as_ref().unwrap();
        assert_eq!((&*axis_style.font, axis_style.size_hundredths), ("Noto Sans CJK KR", 1350));
        let axis_run = chart.category_labels.title_runs.last().unwrap();
        assert_eq!(axis_run.range, "日本語\n".len().."日本語\nTiếng Việt".len(), "{kind}");
        assert_eq!(axis_run.style.text_language.as_deref(), Some("vi-VN"), "{kind}");
        assert_eq!(axis_run.style.color, Some([28, 73, 130]), "{kind}");
        let y_label = chart.axis_display.display_unit_label.as_ref().unwrap();
        assert_eq!(y_label.text, "千単位 🦀", "{kind}");
        assert_eq!(y_label.runs[0].range, 0.."千".len(), "{kind}");
        assert_eq!(y_label.runs[0].style.text_language.as_deref(), Some("ja-JP"), "{kind}");
        assert_eq!(y_label.runs[0].style.color, Some([30, 70, 120]), "{kind}");
        assert_eq!(y_label.runs.last().unwrap().style.italic, Some(true), "{kind}");
        assert_eq!(y_label.position[0].unwrap().millionths, 200_000, "{kind}");
        assert!(y_label.position[0].unwrap().edge, "{kind}");
        assert!(y_label.style.as_ref().unwrap().bold, "{kind}");
        assert_eq!(y_label.style.as_ref().unwrap().size_hundredths, 1250, "{kind}");
        let x_label = chart
            .scatter_x_display
            .as_ref()
            .and_then(|axis| axis.display_unit_label.as_ref())
            .unwrap();
        assert_eq!(
            x_label.reference.as_deref(),
            Some("'O''Brien 日本語'!$A$1"),
            "{kind}"
        );
        assert_eq!(x_label.text, "Item 1", "{kind}");
        assert_eq!(chart.title_position, title_position, "{kind}");
        assert!(chart.title_overlay, "{kind}");
        if kind == "散布図" {
            assert_eq!(chart.series[0].line_style, scatter_line);
            assert_eq!(chart.series[0].smooth, Some(true));
        } else {
            assert_eq!(chart.series[0].fill_outline.as_ref(), Some(&bubble_outline));
            assert_eq!(chart.series[0].point_fills.get(&1), Some(&bubble_fill));
            assert_eq!(chart.series[0].point_outlines.get(&2), Some(&bubble_outline));
        }
        let original_page = chart_page(&reopened, &mut engine);
        let chart = &mut sheet_mut(&mut reopened).charts[0];
        chart.major_unit = Some(4.);
        chart.category_crossing = ChartCrossing::Maximum;
        chart.edits.major_unit = true;
        chart.edits.crossing = true;
        let edited_page = chart_page(&reopened, &mut engine);
        assert!(edited_page != original_page, "{kind} print pixels did not change");
        formats::save(&mut reopened, &file).unwrap();

        let reopened = formats::open(&file).unwrap();
        std::fs::remove_file(file).unwrap();
        let chart = &self::sheet(&reopened).charts[0];
        assert_eq!(chart.major_unit, Some(4.), "{kind}");
        assert_eq!(chart.category_crossing, ChartCrossing::Maximum, "{kind}");
        assert_eq!(chart.title_position, title_position, "{kind}");
        assert!(chart.title_overlay, "{kind}");
        if kind == "散布図" {
            assert_eq!(chart.series[0].line_style, scatter_line);
            assert_eq!(chart.series[0].smooth, Some(true));
        }
        let reloaded_page = chart_page(&reopened, &mut engine);
        assert!(reloaded_page == edited_page, "{kind} print pixels changed on reload");
    }
}

#[test]
fn scatter_error_bars_extend_both_axes_and_survive_saving() {
    for (kind, group, range) in [
        ("散布図", "scatterChart", "B1:C4"),
        ("バブル", "bubbleChart", "B1:D4"),
    ] {
        check_xy_error_bars(kind, group, range);
    }
}

fn check_xy_error_bars(kind: &str, group: &str, range: &str) {
    let file = path(&format!("{group}-error-bars"));
    let mut document = doc(kind);
    let sheet = sheet_mut(&mut document);
    sheet.charts[0].range = range.into();
    sheet.charts[0].series.push(ChartSeries {
        data_labels: None,
        name: "測定値".into(),
        range: Some(range.into()),
        color: [20, 130, 120, 255],
        name_cell: None,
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
        point_outlines: Default::default(),
        point_fills: Default::default(),
        negative_fill: None,
    });
    for row in 1..=4 {
        sheet.ensure_cell(row, 3).input = (row * 10).to_string();
        sheet.ensure_cell(row, 4).input = row.to_string();
    }
    let chart = &mut sheet.charts[0];
    chart.title_reference = Some("'O''Brien 日本語'!$A$1".into());
    chart.category_labels.title_reference = Some("'O''Brien 日本語'!$A$2".into());
    chart.axis_display.title_reference = Some("'O''Brien 日本語'!$A$3".into());
    formats::save(&mut document, &file).unwrap();
    let part = self::sheet(&document).charts[0]
        .source_part
        .clone()
        .unwrap();
    let mut package = Package::read(&file).unwrap();
    let mut xml = package.get(&part).unwrap();
    let root = xml.child("chart").unwrap();
    let cached_title = |parent: &Element| {
        parent.child("title").unwrap()
            .child("tx").unwrap()
            .child("strRef").unwrap()
            .child("strCache").unwrap()
            .child("pt").unwrap()
            .child("v").unwrap()
            .text()
    };
    assert_eq!(cached_title(root), "Item 1");
    let axis_titles = root.child("plotArea").unwrap().elements()
        .filter(|node| node.local() == "valAx")
        .map(cached_title)
        .collect::<Vec<_>>();
    assert_eq!(axis_titles, ["Item 2", "Item 3"]);
    let series = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut(group)
        .unwrap()
        .child_mut("ser")
        .unwrap();
    for (axis, amount) in [("x", "900"), ("y", "80")] {
        let mut bars = series.new_child("errBars");
        for (tag, value) in [
            ("errDir", axis),
            ("errBarType", "plus"),
            ("errValType", "fixedVal"),
            ("val", amount),
        ] {
            bars.push(bars.new_child(tag).with("val", value));
        }
        let mut properties = bars.new_child("spPr");
        let mut line = Element::new("a:ln");
        let mut fill = Element::new("a:solidFill");
        fill.push(
            Element::new("a:srgbClr").with("val", if axis == "y" { "B40B35" } else { "1107DB" }),
        );
        line.push(fill);
        properties.push(line);
        bars.push(properties);
        let index = series
            .children
            .iter()
            .position(|node| {
                matches!(
                    node, Node::Element(element) if element.local() == "xVal"
                )
            })
            .unwrap();
        series.children.insert(index, Node::Element(bars));
    }
    package.put(&part, &xml);
    package.write(&file).unwrap();
    let check = |document: &Document| {
        let sheet = self::sheet(document);
        let chart = &sheet.charts[0];
        assert_eq!(chart.series[0].error_bars.as_ref().unwrap().amount, "80");
        assert_eq!(chart.series[0].x_error_bars.as_ref().unwrap().amount, "900");
        let mut engine = TextEngine::default();
        let surface = layout::chart_surface(sheet, chart, &mut engine, 400., 280.);
        let shafts = |page: &layout::Page, axis: usize| {
            page.draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Path {
                        commands,
                        stroke: Some(stroke),
                        ..
                    } if stroke.color == [[17, 7, 219, 255], [180, 11, 53, 255]][axis] => {
                        match commands.as_slice() {
                            [PathCommand::Move(a), PathCommand::Line(b)]
                                if a[1 - axis] == b[1 - axis] =>
                            {
                                Some((a[axis] - b[axis]).abs())
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        for axis in 0..2 {
            let lengths = shafts(&surface, axis);
            assert_eq!(lengths.len(), 4);
            assert!(
                lengths
                    .iter()
                    .all(|length| (*length - lengths[0]).abs() < 0.01),
                "{lengths:?}"
            );
            assert!(lengths[0] > 20.);
        }
        assert!(
            layout::pages(document, &mut engine)
                .unwrap()
                .iter()
                .any(|page| (0..2).all(|axis| shafts(page, axis).len() == 4))
        );
    };
    let mut reopened = formats::open(&file).unwrap();
    check(&reopened);
    formats::save(&mut reopened, &file).unwrap();
    check(&formats::open(&file).unwrap());
    std::fs::remove_file(file).unwrap();
}

#[test]
fn line_chart_draws_imported_trendline_in_preview_and_print() {
    check_category_chart_trendlines("折れ線", "lineChart");
}

#[test]
fn column_chart_draws_imported_trendline_in_preview_and_print() {
    check_category_chart_trendlines("棒", "barChart");
}

#[test]
fn horizontal_bar_chart_draws_imported_trendline_in_preview_and_print() {
    check_category_chart_trendlines("横棒", "barChart");
}

#[test]
fn area_chart_draws_imported_trendline_in_preview_and_print() {
    check_category_chart_trendlines("面", "areaChart");
}

#[test]
fn chart_trendline_edits_round_trip_without_replacing_other_xml() {
    let file = path("trendline-edits");
    let mut document = doc("折れ線");
    formats::save(&mut document, &file).unwrap();
    let part = sheet(&document).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&file).unwrap();
    let mut xml = package.get(&part).unwrap();
    let series = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("lineChart")
        .unwrap()
        .child_mut("ser")
        .unwrap();
    let mut original = series.new_child("trendline");
    let mut properties = original.new_child("spPr");
    let mut line = Element::new("a:ln").with("w", "12700");
    let mut fill = Element::new("a:solidFill");
    fill.push(Element::new("a:schemeClr").with("val", "accent1"));
    line.push(fill);
    line.push(Element::new("a:prstDash").with("val", "dash"));
    properties.push(line);
    original.push(properties);
    original.push(original.new_child("trendlineType").with("val", "linear"));
    original.push(original.new_child("dispEq").with("val", "1"));
    let mut label = original.new_child("trendlineLbl");
    label.push(
        label
            .new_child("numFmt")
            .with("formatCode", "0.000")
            .with("sourceLinked", "0"),
    );
    original.push(label);
    let mut unsupported = series.new_child("trendline");
    unsupported.push(unsupported.new_child("trendlineType").with("val", "poly"));
    unsupported.push(unsupported.new_child("order").with("val", "9"));
    let at = series
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(e) if e.local() == "cat"))
        .unwrap();
    series.children.splice(
        at..at,
        [Node::Element(original), Node::Element(unsupported)],
    );
    package.put(&part, &xml);
    package.write(&file).unwrap();

    let mut document = formats::open(&file).unwrap();
    let chart = &mut sheet_mut(&mut document).charts[0];
    let mut replaced = chart.series[0].trendlines[0].clone();
    replaced.name = Some("近似曲線 東京".into());
    replaced.regression = ChartRegression::Polynomial(3);
    replaced.forward = Some("1.5".into());
    replaced.label_number_format = Some("0.00000".into());
    replaced.label_layout[0] = Some(ChartTitleCoordinate {
        edge: true,
        millionths: 250_000,
    });
    replaced.line.as_mut().unwrap().outline.width_emu = Some(25_400);
    let moving = ChartTrendline {
        show_equation: false,
        show_r_squared: false,
        label_layout: Default::default(),
        label_number_format: None,
        name: None,
        regression: ChartRegression::Linear,
        period: Some(3),
        intercept: None,
        backward: None,
        forward: None,
        line: None,
    };
    chart.series[0].trendlines = vec![replaced.clone(), moving.clone()];
    chart.edits.series.entry(0).or_default().trendlines = vec![
        ChartTrendlineEdit::Replace {
            index: 0,
            value: replaced.clone(),
            line_changed: [false, true, false],
            label_layout_changed: true,
            label_number_format_changed: true,
        },
        ChartTrendlineEdit::Add(moving.clone()),
    ];
    formats::save(&mut document, &file).unwrap();
    assert_eq!(
        sheet(&document).charts[0].series[0].trendlines,
        [replaced.clone(), moving]
    );

    let chart = &mut sheet_mut(&mut document).charts[0];
    chart.series[0].trendlines.remove(1);
    chart.edits.series.entry(0).or_default().trendlines = vec![ChartTrendlineEdit::Remove(1)];
    formats::save(&mut document, &file).unwrap();
    formats::save(&mut document, &file).unwrap();
    let document = formats::open(&file).unwrap();
    assert_eq!(sheet(&document).charts[0].series[0].trendlines, [replaced]);
    let xml = Package::read(&file).unwrap().get(&part).unwrap();
    let series = xml
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("lineChart")
        .unwrap()
        .child("ser")
        .unwrap();
    let trends: Vec<_> = series
        .elements()
        .filter(|e| e.local() == "trendline")
        .collect();
    assert_eq!(trends.len(), 2);
    let line = trends[0].child("spPr").unwrap().child("ln").unwrap();
    assert_eq!(line.attr("w"), Some("25400"));
    assert_eq!(line.child("prstDash").unwrap().attr("val"), Some("dash"));
    assert_eq!(
        line.child("solidFill")
            .unwrap()
            .child("schemeClr")
            .unwrap()
            .attr("val"),
        Some("accent1")
    );
    assert_eq!(trends[0].child("dispEq").unwrap().attr("val"), Some("1"));
    let label = trends[0].child("trendlineLbl").unwrap();
    assert_eq!(
        label.child("numFmt").unwrap().attr("formatCode"),
        Some("0.00000")
    );
    assert_eq!(
        label
            .child("layout")
            .unwrap()
            .child("manualLayout")
            .unwrap()
            .child("x")
            .unwrap()
            .attr("val"),
        Some("0.25")
    );
    assert_eq!(trends[1].child("order").unwrap().attr("val"), Some("9"));
    std::fs::remove_file(file).unwrap();
}

fn check_category_chart_trendlines(kind: &str, tag: &str) {
    let file = path(&format!("{tag}-{kind}-trendline"));
    let mut document = doc(kind);
    for row in 1..=4 {
        sheet_mut(&mut document).ensure_cell(row, 2).input = (row * row).to_string();
    }
    document.recalculate();
    formats::save(&mut document, &file).unwrap();
    let part = sheet(&document).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&file).unwrap();
    let mut xml = package.get(&part).unwrap();
    let series = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut(tag)
        .unwrap()
        .child_mut("ser")
        .unwrap();
    let mut trend = series.new_child("trendline");
    let mut properties = trend.new_child("spPr");
    let mut line = Element::new("a:ln").with("w", "25400");
    let mut fill = Element::new("a:solidFill");
    fill.push(Element::new("a:srgbClr").with("val", "8E367C"));
    line.push(fill);
    properties.push(line);
    trend.push(properties);
    trend.push(trend.new_child("trendlineType").with("val", "linear"));
    let mut moving = trend.clone();
    moving
        .child_mut("spPr")
        .unwrap()
        .child_mut("ln")
        .unwrap()
        .child_mut("solidFill")
        .unwrap()
        .child_mut("srgbClr")
        .unwrap()
        .set("val", "116633");
    moving
        .child_mut("spPr")
        .unwrap()
        .child_mut("ln")
        .unwrap()
        .push(Element::new("a:prstDash").with("val", "dash"));
    moving
        .child_mut("trendlineType")
        .unwrap()
        .set("val", "movingAvg");
    moving.push(moving.new_child("period").with("val", "2"));
    let mut exponential = trend.clone();
    exponential
        .child_mut("spPr")
        .unwrap()
        .child_mut("ln")
        .unwrap()
        .child_mut("solidFill")
        .unwrap()
        .child_mut("srgbClr")
        .unwrap()
        .set("val", "C45512");
    exponential
        .child_mut("trendlineType")
        .unwrap()
        .set("val", "exp");
    for (kind, color) in [("log", "294AC8"), ("power", "9133A9"), ("poly", "704510")] {
        let mut curve = trend.clone();
        curve
            .child_mut("spPr")
            .unwrap()
            .child_mut("ln")
            .unwrap()
            .child_mut("solidFill")
            .unwrap()
            .child_mut("srgbClr")
            .unwrap()
            .set("val", color);
        curve.child_mut("trendlineType").unwrap().set("val", kind);
        if kind == "poly" {
            curve.push(curve.new_child("order").with("val", "2"));
        }
        series.children.insert(2, Node::Element(curve));
    }
    series.children.insert(2, Node::Element(exponential));
    series.children.insert(2, Node::Element(moving));
    trend.push(trend.new_child("dispRSqr").with("val", "1"));
    trend.push(trend.new_child("dispEq").with("val", "1"));
    let mut label = trend.new_child("trendlineLbl");
    let mut label_layout = label.new_child("layout");
    let mut manual = label_layout.new_child("manualLayout");
    for (tag, value) in [
        ("xMode", "edge"),
        ("yMode", "edge"),
        ("wMode", "factor"),
        ("hMode", "factor"),
        ("x", "0.2"),
        ("y", "0.03"),
        ("w", "0.4"),
        ("h", "0.2"),
    ] {
        manual.push(manual.new_child(tag).with("val", value));
    }
    label_layout.push(manual);
    label.push(label_layout);
    label.push(
        label
            .new_child("numFmt")
            .with("formatCode", "0.000000")
            .with("sourceLinked", "1"),
    );
    trend.push(label);
    series.children.insert(2, Node::Element(trend));
    package.put(&part, &xml);
    package.write(&file).unwrap();
    let mut document = formats::open(&file).unwrap();
    formats::save(&mut document, &file).unwrap();
    let document = formats::open(&file).unwrap();
    let sheet = sheet(&document);
    let mut engine = TextEngine::default();
    let surface = layout::chart_surface(sheet, &sheet.charts[0], &mut engine, 400., 280.);
    let printed = layout::pages(&document, &mut engine).unwrap();
    assert!(surface.draws.iter().any(|draw| matches!(
        draw, Draw::Glyph(glyph) if glyph.color == [45, 55, 68] && glyph.unicode == "y"
            && (80. ..90.).contains(&glyph.x) && (8. ..24.).contains(&glyph.y)
    )));
    for pages in [std::slice::from_ref(&surface), printed.as_slice()] {
        let annotations: String = pages
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.color == [45, 55, 68] => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            annotations.contains("y = 5.000000x − 5.000000")
                && annotations.contains("R² = 0.968992"),
            "{annotations}"
        );
        assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| matches!(
            draw, Draw::Path { stroke: Some(stroke), commands, .. }
            if stroke.color == [142, 54, 124, 255]
                && matches!(&commands[..], [PathCommand::Move([x, y]), PathCommand::Line([x2, y2])] if x < x2 && y > y2)
        )));
    }
    for pages in [std::slice::from_ref(&surface), printed.as_slice()] {
        let moving: Vec<_> = pages
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Path {
                    stroke: Some(stroke),
                    commands,
                    ..
                } if stroke.color == [17, 102, 51, 255] && !stroke.dash.is_empty() => {
                    Some(commands.as_slice())
                }
                _ => None,
            })
            .collect();
        assert!(
            pages
                .iter()
                .flat_map(|page| &page.draws)
                .any(|draw| matches!(
                    draw, Draw::Path { stroke: Some(stroke), commands, .. }
                    if stroke.color == [196, 85, 18, 255] && commands.len() > 3
                ))
        );
        for color in [[41, 74, 200, 255], [145, 51, 169, 255], [112, 69, 16, 255]] {
            assert!(
                pages
                    .iter()
                    .flat_map(|page| &page.draws)
                    .any(|draw| matches!(
                        draw, Draw::Path { stroke: Some(stroke), commands, .. }
                        if stroke.color == color && commands.len() > 3
                    ))
            );
        }
        assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
            let Draw::Path {
                stroke: Some(stroke),
                commands,
                ..
            } = draw
            else {
                return false;
            };
            if stroke.color != [112, 69, 16, 255] || commands.len() < 3 {
                return false;
            }
            let (
                Some(PathCommand::Move(a)),
                Some(PathCommand::Line(b)),
                Some(PathCommand::Line(c)),
            ) = (
                commands.first(),
                commands.get(commands.len() / 2),
                commands.last(),
            )
            else {
                return false;
            };
            let (category, value) = if kind == "横棒" { (1, 0) } else { (0, 1) };
            let t = (b[category] - a[category]) / (c[category] - a[category]);
            let chord = a[value] + t * (c[value] - a[value]);
            if kind == "横棒" {
                b[value] < chord - 0.1
            } else {
                b[value] > chord + 0.1
            }
        }));
        assert_eq!(moving.len(), 1);
        assert!(
            matches!(moving[0], [PathCommand::Move(a), PathCommand::Line(b), PathCommand::Line(c)]
            if a[0] < b[0] && b[0] < c[0] && a[1] > c[1])
        );
    }
    std::fs::remove_file(file).unwrap();
}

#[test]
fn imported_scatter_chart_uses_live_numeric_x_coordinates_and_keeps_its_series() {
    let file = path("scatter");
    let mut document = doc("棒");
    let data = sheet_mut(&mut document);
    for (row, value) in [1, 3, 9, 10].into_iter().enumerate() {
        let x = data.cells.get_mut(&format!("D{}", row + 1)).unwrap();
        x.input = value.to_string();
        if row > 0 {
            x.style.number_format = "0\"甲\"".into();
            data.cells
                .get_mut(&format!("B{}", row + 1))
                .unwrap()
                .style
                .number_format = "0\"乙\"".into();
        }
    }
    data.charts[0].series_legend = true;
    let Content::Sheets(sheets) = &mut document.content else {
        panic!()
    };
    let mut names = Sheet::new("O'Brien 凡例");
    names.cells.entry("A1".into()).or_default().input = "測定".into();
    sheets.push(names);
    document.recalculate();
    formats::save(&mut document, &file).unwrap();
    let part = sheet(&document).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&file).unwrap();
    let mut xml = package.get(&part).unwrap();
    let plot = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    plot.remove("barChart");
    let mut scatter = plot.new_child("scatterChart");
    scatter.push(scatter.new_child("scatterStyle").with("val", "lineMarker"));
    let mut series = scatter.new_child("ser");
    series.push(series.new_child("idx").with("val", "0"));
    series.push(series.new_child("order").with("val", "0"));
    let mut name = series.new_child("tx");
    let mut reference = name.new_child("strRef");
    reference.push(reference.value_child("f", "'O''Brien 凡例'!$A$1"));
    name.push(reference);
    series.push(name);
    let mut trend = series.new_child("trendline");
    let mut properties = trend.new_child("spPr");
    let mut line = Element::new("a:ln").with("w", "25400");
    let mut fill = Element::new("a:solidFill");
    fill.push(Element::new("a:srgbClr").with("val", "8E367C"));
    line.push(fill);
    properties.push(line);
    trend.push(properties);
    trend.push(trend.value_child("name", "回帰"));
    for (name, value) in [
        ("trendlineType", "linear"),
        ("forward", "2"),
        ("backward", "1"),
        ("intercept", "0"),
    ] {
        trend.push(trend.new_child(name).with("val", value));
    }
    series.push(trend);
    for (name, range) in [("xVal", "$D$1:$D$4"), ("yVal", "$B$1:$B$4")] {
        let mut data = series.new_child(name);
        let mut reference = data.new_child("numRef");
        let mut formula = reference.new_child("f");
        formula
            .children
            .push(Node::Text(format!("'O''Brien 日本語'!{range}")));
        reference.push(formula);
        data.push(reference);
        series.push(data);
    }
    scatter.push(series);
    scatter.push(scatter.new_child("axId").with("val", "10"));
    scatter.push(scatter.new_child("axId").with("val", "20"));
    plot.children.insert(1, Node::Element(scatter));
    let x_axis = plot.child_mut("catAx").unwrap();
    x_axis.name = "c:valAx".into();
    let mut major = x_axis.new_child("majorGridlines");
    let mut properties = major.new_child("spPr");
    let mut line = Element::new("a:ln").with("w", "25400");
    let mut fill = Element::new("a:solidFill");
    fill.push(Element::new("a:srgbClr").with("val", "0D2FBD"));
    line.push(fill);
    properties.push(line);
    major.push(properties);
    x_axis.children.insert(4, Node::Element(major));
    x_axis
        .children
        .insert(5, Node::Element(x_axis.new_child("minorGridlines")));
    x_axis.children.insert(
        6,
        Node::Element(x_axis.new_child("minorTickMark").with("val", "in")),
    );
    x_axis.push(x_axis.new_child("majorUnit").with("val", "4"));
    x_axis.push(x_axis.new_child("minorUnit").with("val", "1"));
    for (index, crossing) in ["5", "10"].into_iter().enumerate() {
        let axis = plot
            .elements_mut()
            .filter(|node| node.local() == "valAx")
            .nth(index)
            .unwrap();
        let scaling = axis.child_mut("scaling").unwrap();
        scaling.push(scaling.new_child("max").with("val", "20"));
        scaling.push(scaling.new_child("min").with("val", "0"));
        let crosses = axis.child_mut("crosses").unwrap();
        crosses.name = "c:crossesAt".into();
        crosses.set("val", crossing);
        axis.remove("numFmt");
        let at = axis.children.iter().position(|node| matches!(node, Node::Element(e)
            if matches!(e.local(), "majorTickMark" | "minorTickMark" | "tickLblPos" | "crossAx")
        )).unwrap();
        axis.children.insert(
            at,
            Node::Element(
                axis.new_child("numFmt")
                    .with("formatCode", "0.000")
                    .with("sourceLinked", "1"),
            ),
        );
    }
    package.put(&part, &xml);
    package.write(&file).unwrap();
    let auto_file = path("scatter-forecast-auto");
    let mut auto_package = package.clone();
    let mut auto_xml = auto_package.get(&part).unwrap();
    let auto_plot = auto_xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    for axis in auto_plot.elements_mut().filter(|e| e.local() == "valAx") {
        let scaling = axis.child_mut("scaling").unwrap();
        scaling.remove("min");
        scaling.remove("max");
        axis.remove("crossesAt");
    }
    auto_plot
        .child_mut("scatterChart")
        .unwrap()
        .child_mut("ser")
        .unwrap()
        .child_mut("trendline")
        .unwrap()
        .child_mut("forward")
        .unwrap()
        .set("val", "20");
    auto_package.put(&part, &auto_xml);
    auto_package.write(&auto_file).unwrap();
    let automatic = formats::open(&auto_file).unwrap();
    let auto_sheet = sheet(&automatic);
    let auto_surface = layout::chart_surface(
        auto_sheet,
        &auto_sheet.charts[0],
        &mut TextEngine::default(),
        400.,
        280.,
    );
    let last_marker = auto_surface
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Path {
                fill: Some([20, 130, 120, 255]),
                commands,
                ..
            } => match commands.first() {
                Some(PathCommand::Move([x, _])) => Some(*x),
                _ => None,
            },
            _ => None,
        })
        .max_by(f32::total_cmp)
        .unwrap();
    let forecast_end = auto_surface
        .draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Path {
                stroke: Some(stroke),
                commands,
                ..
            } if stroke.color == [142, 54, 124, 255] => match commands.last() {
                Some(PathCommand::Line([x, _])) => Some(*x),
                _ => None,
            },
            _ => None,
        })
        .unwrap();
    assert!(forecast_end - last_marker > 100.);
    std::fs::remove_file(auto_file).unwrap();
    let mut document = formats::open(&file).unwrap();
    let mut engine = TextEngine::default();
    let marker_x = |draw: &Draw| match draw {
        Draw::Path {
            fill: Some([20, 130, 120, 255]),
            commands,
            ..
        } => match commands.first() {
            Some(PathCommand::Move([x, _])) => Some(*x),
            _ => None,
        },
        _ => None,
    };
    let data = sheet(&document);
    let chart = &data.charts[0];
    assert_eq!(chart.kind, "散布図");
    let Content::Sheets(sheets) = &document.content else {
        panic!()
    };
    assert_eq!(sheets[1].cells["A1"].display, "測定");
    let surface = layout::chart_surface(data, chart, &mut engine, 400., 280.);
    for label in ["甲", "乙"] {
        assert!(surface.draws.iter().any(|draw| matches!(
            draw, Draw::Glyph(glyph) if glyph.unicode == label
        )));
    }
    // The saved formats are the fallback when the linked cells use General.
    let mut fallback = document.clone();
    let data = sheet_mut(&mut fallback);
    for row in 2..=4 {
        for column in [2, 4] {
            data.ensure_cell(row, column).style.number_format = "General".into();
        }
    }
    fallback.recalculate();
    let data = sheet(&fallback);
    let fallback_surface = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
    let fallback_print = layout::pages(&fallback, &mut engine).unwrap();
    for pages in [
        std::slice::from_ref(&fallback_surface),
        fallback_print.as_slice(),
    ] {
        let labels: String = pages
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.color == [70, 80, 95] => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(labels.matches(".000").count() >= 2, "{labels}");
        assert!(!labels.contains(['甲', '乙']), "{labels}");
    }
    let is_x_gridline = |draw: &Draw| {
        matches!(
            draw,
            Draw::Path { stroke: Some(stroke), commands, .. }
                if stroke.color == [13, 47, 189, 255] && stroke.width == 2.
                    && matches!(&commands[..], [PathCommand::Move([x, y]), PathCommand::Line([x2, y2])]
                        if x == x2 && y != y2)
        )
    };
    assert!(surface.draws.iter().any(is_x_gridline));
    let is_trendline = |draw: &Draw| {
        matches!(
            draw,
            Draw::Path { stroke: Some(stroke), commands, .. }
                if stroke.color == [142, 54, 124, 255] && stroke.width == 2.
                    && matches!(&commands[..], [PathCommand::Move([x, y]), PathCommand::Line([x2, y2])]
                        if x < x2 && y > y2)
        )
    };
    assert!(surface.draws.iter().any(|draw| matches!(
        draw, Draw::Glyph(glyph) if glyph.unicode == "帰"
    )));
    assert!(surface.draws.iter().any(|draw| matches!(
        draw, Draw::Path { stroke: Some(stroke), commands, .. }
            if stroke.color == [142, 54, 124, 255]
                && matches!(&commands[..], [PathCommand::Move([_, y]), PathCommand::Line([_, y2])] if y == y2)
    )));
    assert!(surface.draws.iter().any(is_trendline));
    let axis_lines = surface
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Line {
                x,
                y,
                x2,
                y2,
                width,
                color: [150, 165, 175],
            } if *width == 0.7 => Some([*x, *y, *x2, *y2]),
            _ => None,
        })
        .collect::<Vec<_>>();
    let [left, axis_y, right, _] = axis_lines
        .iter()
        .copied()
        .find(|line| line[1] == line[3])
        .unwrap();
    let [axis_x, top, _, bottom] = axis_lines
        .iter()
        .copied()
        .find(|line| line[0] == line[2])
        .unwrap();
    assert!(((axis_x - left) / (right - left) - 0.25).abs() < 0.001);
    assert!(((axis_y - top) / (bottom - top) - 0.5).abs() < 0.001);
    let horizontal_labels: Vec<_> = surface
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Clip {
                x, y, w, h: 12., ..
            } if (*y - axis_y - 5.).abs() < 0.01 => Some((*x, *w)),
            _ => None,
        })
        .collect();
    assert!(horizontal_labels.len() >= 2);
    assert!(
        horizontal_labels
            .iter()
            .all(|&(x, width)| { x >= left - 0.01 && width > 0. && x + width <= right + 0.01 })
    );
    assert!(surface.draws.iter().any(|draw| matches!(
        draw,
        Draw::Line { color: [231, 236, 241], x, x2, y, y2, .. } if x == x2 && y != y2
    )));
    assert!(surface.draws.iter().any(|draw| matches!(
        draw,
        Draw::Line { color: [150, 165, 175], x, x2, y, y2, .. }
            if x == x2 && (*y - axis_y).abs() < 0.01 && ((y - y2).abs() - 3.).abs() < 0.01
    )));
    let x = surface
        .draws
        .iter()
        .filter_map(marker_x)
        .collect::<Vec<_>>();
    assert_eq!(x.len(), 5); // Four data markers followed by the legend marker.
    let last_data_marker = surface
        .draws
        .iter()
        .enumerate()
        .filter(|(_, draw)| marker_x(draw).is_some())
        .nth(3)
        .unwrap()
        .0;
    let first_axis_label = surface
        .draws
        .iter()
        .position(|draw| {
            matches!(
                draw, Draw::Glyph(glyph) if glyph.color == [70, 80, 95]
            )
        })
        .unwrap();
    assert!(last_data_marker < first_axis_label);
    assert!(((x[2] - x[1]) / (x[1] - x[0]) - 3.).abs() < 0.01);
    let pages = layout::pages(&document, &mut engine).unwrap();
    assert!(
        pages
            .iter()
            .flat_map(|page| &page.draws)
            .any(|draw| matches!(
                draw, Draw::Glyph(glyph) if glyph.unicode == "測"
            ))
    );
    assert!(
        pages
            .iter()
            .flat_map(|page| &page.draws)
            .any(|draw| marker_x(draw).is_some())
    );
    assert!(pages.iter().flat_map(|page| &page.draws).any(is_x_gridline));
    assert!(pages.iter().flat_map(|page| &page.draws).any(is_trendline));
    let data = sheet_mut(&mut document);
    data.cells.get_mut("D2").unwrap().input = "5".into();
    data.charts[0].title = "散布図の編集".into();
    data.charts[0].edits.title = true;
    let Content::Sheets(sheets) = &mut document.content else {
        panic!()
    };
    sheets[1].cells.get_mut("A1").unwrap().input = "計測".into();
    document.recalculate();
    formats::save(&mut document, &file).unwrap();
    let document = formats::open(&file).unwrap();
    let data = sheet(&document);
    let chart = &data.charts[0];
    assert_eq!(chart.title, "散布図の編集");
    assert_eq!(chart.series[0].trendlines[0].forward.as_deref(), Some("2"));
    let surface = layout::chart_surface(data, chart, &mut engine, 400., 280.);
    let pages = layout::pages(&document, &mut engine).unwrap();
    assert!(
        pages
            .iter()
            .flat_map(|page| &page.draws)
            .any(|draw| matches!(
                draw, Draw::Glyph(glyph) if glyph.unicode == "計"
            ))
    );
    let package = Package::read(&file).unwrap();
    let xml = package.get(&part).unwrap();
    let reference = xml
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("scatterChart")
        .unwrap()
        .child("ser")
        .unwrap()
        .child("tx")
        .unwrap()
        .child("strRef")
        .unwrap();
    assert_eq!(reference.child("f").unwrap().text(), "'O''Brien 凡例'!$A$1");
    assert_eq!(
        reference
            .child("strCache")
            .unwrap()
            .child("pt")
            .unwrap()
            .child("v")
            .unwrap()
            .text(),
        "計測"
    );
    assert!(surface.draws.iter().any(is_x_gridline));
    let x = surface
        .draws
        .iter()
        .filter_map(marker_x)
        .collect::<Vec<_>>();
    assert_eq!(x.len(), 5);
    assert!((x[2] - 2. * x[1] + x[0]).abs() < 0.01);
    let mut package = Package::read(&file).unwrap();
    let mut root = package.get(&part).unwrap();
    let plot = root
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    for (axis, direction, angle) in plot
        .elements_mut()
        .filter(|node| node.local() == "valAx")
        .zip([("vert270", "-1800000"), ("vert", "1800000")])
        .map(|(axis, (direction, angle))| (axis, direction, angle))
    {
        let mut text = axis.new_child("txPr");
        text.push(
            Element::new("a:bodyPr")
                .with("vert", direction)
                .with("rot", angle),
        );
        text.push(Element::new("a:p"));
        let index = axis
            .children
            .iter()
            .position(|node| matches!(node, Node::Element(element) if element.local() == "crossAx"))
            .unwrap();
        axis.children.insert(index, Node::Element(text));
    }
    package.put(&part, &root);
    package.write(&file).unwrap();
    let mut document = formats::open(&file).unwrap();
    for _ in 0..2 {
        let data = sheet(&document);
        let chart = &data.charts[0];
        assert_eq!(
            chart.scatter_x_display.as_ref().unwrap().label_rotation,
            -7_200_000
        );
        assert_eq!(chart.axis_display.label_rotation, 7_200_000);
        let surface = layout::chart_surface(data, chart, &mut engine, 400., 280.);
        let pages = layout::pages_for(
            &document,
            &mut engine,
            layout::PrintScope::Chart { sheet: 0, chart: 0 },
        )
        .unwrap();
        for page in [&surface, &pages[0]] {
            for (text, expected_rotation) in [("甲", -120.), ("乙", 120.)] {
                assert!(page.draws.iter().any(|draw|
                    matches!(draw, Draw::Glyph(glyph) if glyph.unicode == text && (glyph.rotation - expected_rotation).abs() < 0.01)));
            }
        }
        formats::save(&mut document, &file).unwrap();
        document = formats::open(&file).unwrap();
    }
    std::fs::remove_file(file).unwrap();
}

#[test]
fn negative_bar_fill_roundtrips_and_uses_the_original_sign() {
    for kind in ["棒", "横棒"] {
        let file = path(&format!("negative-bar-{kind}"));
        let mut document = doc(kind);
        let data = sheet_mut(&mut document);
        data.cells.get_mut("B2").unwrap().input = "-2".into();
        data.cells.get_mut("B4").unwrap().input = "-4".into();
        let chart = &mut data.charts[0];
        let negative = [130, 40, 90, 128];
        let explicit = [20, 60, 140, 192];
        chart.series.push(ChartSeries {
            data_labels: None,
            error_bars: None,
            x_error_bars: None,
            name: "系列".into(),
            name_cell: None,
            range: Some(chart.range.clone()),
            color: [20, 130, 120, 255],
            trendlines: Vec::new(),
            smooth: None,
            line_style: Default::default(),
            fill_gradient: None,
            fill_outline: None,
            marker: None,
            point_markers: Default::default(),
            point_fills: [(3, explicit)].into_iter().collect(),
            point_gradients: Default::default(),
            point_outlines: Default::default(),
            negative_fill: Some(negative),
        });
        document.recalculate();
        formats::save(&mut document, &file).unwrap();
        let mut document = formats::open(&file).unwrap();
        let data = sheet(&document);
        let chart = &data.charts[0];
        assert_eq!(chart.series[0].negative_fill, Some(negative));
        let mut engine = TextEngine::default();
        let has_fill = |draw: &Draw, color| matches!(draw, Draw::Path { fill: Some(fill), .. } if *fill == color);
        for grouping in [BarGrouping::Clustered, BarGrouping::PercentStacked] {
            let mut chart = chart.clone();
            chart.grouping = grouping;
            let surface = layout::chart_surface(data, &chart, &mut engine, 400., 280.);
            let zero = surface
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Line {
                        x,
                        x2,
                        y,
                        y2,
                        color: [150, 165, 175],
                        ..
                    } => {
                        if kind == "横棒" && x == x2 {
                            Some(*x)
                        } else if kind == "棒" && y == y2 {
                            Some(*y)
                        } else {
                            None
                        }
                    }
                    _ => None,
                })
                .unwrap();
            let negative_side = |draw: &Draw| {
                matches!(draw, Draw::Path { commands, .. }
                if commands.iter().all(|command| match command {
                    PathCommand::Move(point) | PathCommand::Line(point) => {
                        if kind == "横棒" { point[0] <= zero + 0.01 } else { point[1] >= zero - 0.01 }
                    }
                    _ => true,
                }))
            };
            assert!(
                surface
                    .draws
                    .iter()
                    .any(|draw| has_fill(draw, negative) && negative_side(draw))
            );
            assert_eq!(
                surface
                    .draws
                    .iter()
                    .filter(|draw| has_fill(draw, negative))
                    .count(),
                1
            );
            assert_eq!(
                surface
                    .draws
                    .iter()
                    .filter(|draw| has_fill(draw, explicit))
                    .count(),
                1
            );
        }
        assert!(
            layout::pages(&document, &mut engine)
                .unwrap()
                .iter()
                .flat_map(|page| &page.draws)
                .any(|draw| has_fill(draw, negative))
        );
        let chart = &mut sheet_mut(&mut document).charts[0];
        chart.series[0].color = [50, 60, 70, 255];
        chart.edits.series.entry(0).or_default().color = true;
        formats::save(&mut document, &file).unwrap();
        let loaded = formats::open(&file).unwrap();
        assert_eq!(
            sheet(&loaded).charts[0].series[0].negative_fill,
            Some(negative)
        );
        let part = sheet(&loaded).charts[0].source_part.clone().unwrap();
        let mut package = Package::read(&file).unwrap();
        let mut xml = package.get(&part).unwrap();
        let extensions = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut("barChart")
            .unwrap()
            .child_mut("ser")
            .unwrap()
            .child_mut("extLst")
            .unwrap();
        extensions.push(extensions.new_child("ext").with("uri", "test:keep"));
        package.put(&part, &xml);
        package.write(&file).unwrap();
        let mut loaded = formats::open(&file).unwrap();
        let chart = &mut sheet_mut(&mut loaded).charts[0];
        let updated = [40, 80, 120, 255];
        chart.series[0].negative_fill = Some(updated);
        chart.edits.series.entry(0).or_default().negative_fill = true;
        formats::save(&mut loaded, &file).unwrap();
        let loaded = formats::open(&file).unwrap();
        assert_eq!(
            sheet(&loaded).charts[0].series[0].negative_fill,
            Some(updated)
        );
        let xml = Package::read(&file).unwrap().get(&part).unwrap();
        let extensions = xml
            .child("chart")
            .unwrap()
            .child("plotArea")
            .unwrap()
            .child("barChart")
            .unwrap()
            .child("ser")
            .unwrap()
            .child("extLst")
            .unwrap();
        assert!(
            extensions
                .elements()
                .any(|extension| extension.attr("uri") == Some("test:keep"))
        );
        assert_eq!(extensions.elements().count(), 2);
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn bar_vary_colors_applies_to_single_series_and_preserves_point_overrides() {
    for kind in ["棒", "横棒"] {
        let file = path(&format!("vary-bar-{kind}"));
        let mut document = doc(kind);
        sheet_mut(&mut document).charts[0].bar_vary_colors = true;
        formats::save(&mut document, &file).unwrap();
        let mut package = Package::read(&file).unwrap();
        let mut theme = Element::new("a:theme").with(
            "xmlns:a",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
        );
        let mut elements = Element::new("a:themeElements");
        let mut scheme = Element::new("a:clrScheme");
        let mut accent = Element::new("a:accent1");
        accent.push(Element::new("a:srgbClr").with("val", "1A8D65"));
        scheme.push(accent);
        elements.push(scheme);
        theme.push(elements);
        package.put("xl/theme/theme1.xml", &theme);
        package.write(&file).unwrap();
        let mut document = formats::open(&file).unwrap();
        let point = [195, 40, 105, 128];
        let chart = &mut sheet_mut(&mut document).charts[0];
        assert!(chart.bar_vary_colors);
        let mut expected_palette = CHART_COLORS;
        expected_palette[0] = [26, 141, 101];
        assert_eq!(chart.bar_palette, expected_palette);
        chart.series[0].point_fills.insert(1, point);
        chart
            .edits
            .series
            .entry(0)
            .or_default()
            .point_fills
            .insert(1);
        let data = sheet(&document);
        let chart = &data.charts[0];
        let mut engine = TextEngine::default();
        let surface = layout::chart_surface(data, chart, &mut engine, 400., 280.);
        let palette_fill = |draw: &Draw| {
            matches!(draw, Draw::Path { fill: Some([r, g, b, 255]), .. }
            if expected_palette.contains(&[*r, *g, *b]))
        };
        assert_eq!(
            surface
                .draws
                .iter()
                .filter(|draw| palette_fill(draw))
                .count(),
            3
        );
        assert!(
            surface
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Path { fill: Some(fill), .. } if *fill == point))
        );
        assert!(surface.draws.iter().any(|draw| matches!(
            draw,
            Draw::Path {
                fill: Some([26, 141, 101, 255]),
                ..
            }
        )));
        assert!(
            layout::pages(&document, &mut engine)
                .unwrap()
                .iter()
                .flat_map(|page| &page.draws)
                .any(palette_fill)
        );
        let mut multiple = chart.clone();
        multiple.series.push(ChartSeries {
            error_bars: None,
            x_error_bars: None,
            color: [42, 88, 144, 255],
            ..chart.series[0].clone()
        });
        let surface = layout::chart_surface(data, &multiple, &mut engine, 400., 280.);
        assert!(!surface.draws.iter().any(palette_fill));
        let chart = &mut sheet_mut(&mut document).charts[0];
        chart.bar_vary_colors = false;
        chart.edits.bar_vary_colors = true;
        formats::save(&mut document, &file).unwrap();
        let reopened = formats::open(&file).unwrap();
        let chart = &sheet(&reopened).charts[0];
        assert!(!chart.bar_vary_colors);
        assert_eq!(chart.bar_palette, expected_palette);
        assert_eq!(chart.series[0].point_fills[&1], point);
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn bar_point_fills_follow_source_indices_after_hidden_rows_and_series_edits() {
    for kind in ["棒", "横棒"] {
        let file = path(&format!("bar-point-fill-{kind}"));
        let mut document = doc(kind);
        let data = sheet_mut(&mut document);
        data.hidden_rows.insert(2);
        let chart = &mut data.charts[0];
        chart.pie.visible_only = true;
        let base = [20, 90, 120, 255];
        let point = [170, 25, 110, 128];
        let outline = ChartGridline {
            color: Some([40, 90, 160, 192]),
            outline: ChartMarkerOutline {
                width_emu: Some(25_400),
                preset_dash: Some("dash".into()),
                ..Default::default()
            },
        };
        chart.series.push(ChartSeries {
            data_labels: None,
            error_bars: None,
            x_error_bars: None,
            name: "系列".into(),
            name_cell: None,
            range: Some(chart.range.clone()),
            color: base,
            trendlines: Vec::new(),
            smooth: None,
            line_style: Default::default(),
            fill_gradient: None,
            fill_outline: None,
            marker: None,
            point_markers: Default::default(),
            point_gradients: Default::default(),
            negative_fill: None,
            point_outlines: [(2, outline.clone())].into_iter().collect(),
            point_fills: [(2, point), (3, [0; 4])].into_iter().collect(),
        });
        formats::save(&mut document, &file).unwrap();
        let mut document = formats::open(&file).unwrap();
        let data = sheet(&document);
        let chart = &data.charts[0];
        assert_eq!(chart.series[0].point_fills[&2], point);
        assert_eq!(chart.series[0].point_fills[&3], [0; 4]);
        assert_eq!(chart.series[0].point_outlines[&2], outline);
        let mut engine = TextEngine::default();
        let mut unstyled = chart.clone();
        unstyled.series[0].point_fills.clear();
        unstyled.series[0].point_outlines.clear();
        let plain = layout::chart_surface(data, &unstyled, &mut engine, 400., 280.);
        let expected_origin = plain
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Rect {
                    x,
                    y,
                    color: [20, 90, 120],
                    ..
                } => Some([*x, *y]),
                _ => None,
            })
            .nth(1)
            .unwrap();
        let styled = layout::chart_surface(data, chart, &mut engine, 400., 280.);
        assert!(styled.draws.iter().any(|draw| matches!(draw, Draw::Path {
            fill: Some(fill), commands, stroke: Some(stroke)
        } if *fill == point && Some(stroke.color) == outline.color && stroke.width == 2.
            && !stroke.dash.is_empty() && matches!(commands.first(), Some(PathCommand::Move(origin)) if *origin == expected_origin))));
        let mut labels = PieLabels::default();
        labels.points.insert(
            2,
            PieLabel {
                legend_key: true,
                ..Default::default()
            },
        );
        sheet_mut(&mut document).charts[0].series[0].data_labels = Some(labels);
        let data = sheet(&document);
        let with_key = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
        let matches_point = |draw: &&Draw| {
            matches!(
                draw, Draw::Path { fill: Some(fill), stroke: Some(stroke), .. }
                    if *fill == point && Some(stroke.color) == outline.color
            )
        };
        assert_eq!(with_key.draws.iter().filter(matches_point).count(), 2);
        assert!(
            layout::pages(&document, &mut engine)
                .unwrap()
                .iter()
                .flat_map(|page| &page.draws)
                .filter(matches_point)
                .count()
                >= 2
        );
        let chart = &mut sheet_mut(&mut document).charts[0];
        chart.series[0].color = [110, 80, 35, 255];
        chart.edits.series.entry(0).or_default().color = true;
        let new_fill = [10, 20, 30, 255];
        chart.series[0].point_fills.insert(2, new_fill);
        chart
            .edits
            .series
            .entry(0)
            .or_default()
            .point_fills
            .insert(2);
        formats::save(&mut document, &file).unwrap();
        let reloaded = formats::open(&file).unwrap();
        assert_eq!(
            sheet(&reloaded).charts[0].series[0].point_fills[&2],
            new_fill
        );
        assert_eq!(
            sheet(&reloaded).charts[0].series[0].point_outlines[&2],
            outline
        );
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn area_gradient_is_clipped_to_the_series_in_chart_and_print() {
    let file = path("area-gradient");
    let mut document = doc("面");
    sheet_mut(&mut document).charts[0].series_legend = true;
    formats::save(&mut document, &file).unwrap();
    let part = sheet(&document).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&file).unwrap();
    let mut xml = package.get(&part).unwrap();
    let series = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("areaChart")
        .unwrap()
        .child_mut("ser")
        .unwrap();
    let mut properties = series.new_child("spPr");
    let mut gradient = Element::new("a:gradFill");
    let mut stops = Element::new("a:gsLst");
    for (position, color) in [("0", "EF3010"), ("50000", "30A040"), ("100000", "1030EF")] {
        let mut stop = Element::new("a:gs").with("pos", position);
        stop.push(Element::new("a:srgbClr").with("val", color));
        stops.push(stop);
    }
    gradient.push(stops);
    gradient.push(
        Element::new("a:lin")
            .with("ang", "5400000")
            .with("scaled", "1"),
    );
    properties.push(gradient);
    let mut line = Element::new("a:ln").with("w", "12700");
    let mut line_color = Element::new("a:solidFill");
    line_color.push(Element::new("a:srgbClr").with("val", "202040"));
    line.push(line_color);
    properties.push(line);
    series.children.insert(2, Node::Element(properties));
    package.put(&part, &xml);
    package.write(&file).unwrap();
    let mut document = formats::open(&file).unwrap();
    let data = sheet(&document);
    assert!(data.charts[0].series[0].fill_gradient.is_some());
    let is_series_gradient = |draw: &Draw| {
        matches!(draw, Draw::GradientFill {
        stops, clip_path: Some(commands), ..
    } if stops == &vec![(0, [239, 48, 16, 255]), (50_000, [48, 160, 64, 255]), (100_000, [16, 48, 239, 255])]
        && matches!(commands.last(), Some(PathCommand::Close)))
    };
    let mut engine = TextEngine::default();
    let surface = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
    let verify = |draws: &[Draw]| {
        assert_eq!(
            draws.iter().filter(|draw| is_series_gradient(draw)).count(),
            2
        );
        assert!(draws.iter().any(
            |draw| matches!(draw, Draw::GradientFill { bounds: [_, _, 8., 8.], .. }
            if is_series_gradient(draw))
        ));
        assert!(draws.iter().any(
            |draw| matches!(draw, Draw::Path { commands, fill: None, stroke: Some(stroke) }
            if commands.len() == 5 && stroke.color == [32, 32, 64, 255] && stroke.width == 1.)
        ));
    };
    verify(&surface.draws);
    let pages = layout::pages(&document, &mut engine).unwrap();
    verify(
        &pages
            .iter()
            .flat_map(|page| page.draws.iter().cloned())
            .collect::<Vec<_>>(),
    );
    let chart = &mut sheet_mut(&mut document).charts[0];
    chart.title = "グラデーション".into();
    chart.edits.title = true;
    formats::save(&mut document, &file).unwrap();
    assert!(
        sheet(&formats::open(&file).unwrap()).charts[0].series[0]
            .fill_gradient
            .is_some()
    );
    let data = sheet_mut(&mut document);
    data.cells.remove("B3");
    data.charts[0].range = "A1:B5".into();
    data.charts[0].series[0].range = Some("A1:B5".into());
    let verify_split = |draws: &[Draw]| {
        let segments = draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::GradientFill {
                    bounds,
                    geometry: layout::GradientGeometry::Linear(axis),
                    clip_path: Some(commands),
                    ..
                } if is_series_gradient(draw) && commands.len() == 5 && bounds[2] > 8. => {
                    Some((bounds, axis))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(segments.len(), 2);
        assert_ne!(segments[0].0, segments[1].0);
        assert_eq!(segments[0].1, segments[1].1);
    };
    let data = sheet(&document);
    verify_split(&layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.).draws);
    let pages = layout::pages(&document, &mut engine).unwrap();
    verify_split(
        &pages
            .into_iter()
            .flat_map(|page| page.draws)
            .collect::<Vec<_>>(),
    );
    std::fs::remove_file(file).unwrap();
}

#[test]
fn area_chart_interpolates_at_an_explicit_axis_boundary() {
    let mut document = doc("面");
    let stroke_color = [170, 20, 95, 255];
    sheet_mut(&mut document).charts[0].series.push(ChartSeries {
        data_labels: None,
        error_bars: None,
        x_error_bars: None,
        range: Some("A1:B4".into()),
        name: "系列".into(),
        name_cell: None,
        color: [20, 130, 120, 255],
        trendlines: Vec::new(),
        smooth: None,
        line_style: Default::default(),
        fill_gradient: None,
        fill_outline: Some(ChartGridline {
            color: Some(stroke_color),
            outline: Default::default(),
        }),
        marker: None,
        point_markers: Default::default(),
        point_gradients: Default::default(),
        negative_fill: None,
        point_outlines: Default::default(),
        point_fills: Default::default(),
    });
    let mut engine = TextEngine::default();
    let vertices = |data: &Sheet, engine: &mut TextEngine| {
        let surface = layout::chart_surface(data, &data.charts[0], engine, 400., 280.);
        surface
            .draws
            .into_iter()
            .find_map(|draw| match draw {
                Draw::Path {
                    commands,
                    fill: Some([20, 130, 120, 255]),
                    ..
                } => Some(commands),
                _ => None,
            })
            .unwrap()
            .into_iter()
            .filter_map(|command| match command {
                PathCommand::Move(point) | PathCommand::Line(point) => Some(point),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let full = vertices(sheet(&document), &mut engine);
    let chart = &mut sheet_mut(&mut document).charts[0];
    chart.scale.minimum = Some(1.5);
    chart.scale.maximum = Some(2.5);
    let clipped = vertices(sheet(&document), &mut engine);
    let top = clipped
        .iter()
        .map(|point| point[1])
        .fold(f32::INFINITY, f32::min);
    let crossing = (full[1][0] + full[2][0]) / 2.;
    assert!(
        clipped
            .iter()
            .any(|point| (point[0] - crossing).abs() < 0.01 && point[1] == top)
    );
    assert!(clipped.iter().all(|point| point[0] > full[0][0]));
    let has_only_original_edges = |draw: &Draw| {
        matches!(draw,
            Draw::Path { fill: None, stroke: Some(stroke), commands }
                if stroke.color == stroke_color
                    && commands.iter().any(|command| matches!(command, PathCommand::Line(_)))
                    && commands.windows(2).all(|pair| match pair {
                        [PathCommand::Move(a) | PathCommand::Line(a), PathCommand::Line(b)] => a[1] != b[1],
                        [_, PathCommand::Close] => false,
                        _ => true,
                    })
        )
    };
    let data = sheet(&document);
    let surface = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
    assert!(surface.draws.iter().any(has_only_original_edges));
    assert!(
        layout::pages(&document, &mut engine)
            .unwrap()
            .iter()
            .flat_map(|page| &page.draws)
            .any(has_only_original_edges)
    );
}

#[test]
fn hidden_workbook_objects_are_retained_but_do_not_extend_print_pages() {
    let file = path("hide-workbook-objects");
    let mut document = doc("折れ線");
    let chart = &mut sheet_mut(&mut document).charts[0];
    chart.anchor = Some(DrawingAnchor::Absolute {
        x: 25.,
        y: 900.,
        width: 400.,
        height: 200.,
    });
    let mut engine = TextEngine::default();
    let page_count = |document: &Document, engine: &mut TextEngine| {
        layout::print_pages_for(document, engine, layout::PrintScope::Workbook)
            .unwrap()
            .len()
    };
    let shown = page_count(&document, &mut engine);
    assert!(shown > 1);
    document.sheet_object_display = SheetObjectDisplay::Hidden;
    formats::save(&mut document, &file).unwrap();
    let mut document = formats::open(&file).unwrap();
    assert_eq!(document.sheet_object_display, SheetObjectDisplay::Hidden);
    assert_eq!(sheet(&document).charts.len(), 1);
    assert_eq!(layout::pages(&document, &mut engine).unwrap().len(), 1);
    assert_eq!(page_count(&document, &mut engine), 1);
    let book = Package::read(&file)
        .unwrap()
        .get("xl/workbook.xml")
        .unwrap();
    assert_eq!(
        book.child("workbookPr").unwrap().attr("showObjects"),
        Some("none")
    );

    document.sheet_object_display = SheetObjectDisplay::All;
    formats::save(&mut document, &file).unwrap();
    let document = formats::open(&file).unwrap();
    assert_eq!(document.sheet_object_display, SheetObjectDisplay::All);
    assert_eq!(page_count(&document, &mut engine), shown);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn bar_date_axes_space_bars_by_days_and_clip_at_fixed_bounds() {
    for kind in ["棒", "横棒"] {
        assert_date_bar_layout(kind);
    }
}

fn assert_date_bar_layout(kind: &str) {
    let file = path("bar-date-axis");
    let mut document = doc(kind);
    let horizontal = kind == "横棒";
    let data = sheet_mut(&mut document);
    for (row, date) in [(1, "45000"), (2, ""), (3, "45004"), (4, "45014")] {
        let cell = data.ensure_cell(row, 1);
        cell.input = date.into();
        cell.style.number_format = "yyyy-mm-dd".into();
    }
    data.charts[0].category_labels.date_axis = true;
    data.charts[0].category_labels.gridlines[0] = true;
    document.recalculate();
    let mut engine = TextEngine::default();
    for (base, fixed) in [
        (DateAxisBaseUnit::Automatic, false),
        (DateAxisBaseUnit::Days, false),
        (DateAxisBaseUnit::Automatic, true),
    ] {
        {
            let chart = &mut sheet_mut(&mut document).charts[0];
            chart.category_labels.date_base_unit = base;
            chart.edits.date_base_unit = true;
            if fixed {
                chart.category_labels.date_bounds = [None, Some("45004".into())];
                chart.edits.date_bounds = true;
            }
        }
        formats::save(&mut document, &file).unwrap();
        document = formats::open(&file).unwrap();
        let data = sheet(&document);
        assert!(data.charts[0].category_labels.date_axis);
        assert_eq!(data.charts[0].category_labels.date_base_unit, base);
        let screen = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
        let printed = layout::pages(&document, &mut engine).unwrap();
        for page in std::iter::once(&screen).chain(&printed) {
            assert!(page.draws.iter().any(|draw| matches!(
                draw,
                Draw::Line { x, y, x2, y2, width, color: [215, 223, 230] }
                    if *width == 0.5 && if horizontal { y == y2 && x != x2 } else { x == x2 && y != y2 }
            )));
            let bars = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Rect {
                        x,
                        y,
                        w,
                        h,
                        color: [20, 130, 120],
                        ..
                    } if *h > 0. && *w > 0. => Some(if horizontal { (-*y, *h) } else { (*x, *w) }),
                    _ => None,
                })
                .collect::<Vec<_>>();
            if fixed {
                assert_eq!(bars.len(), 2, "{bars:?}");
                assert!((bars[1].1 / bars[0].1 - 0.5).abs() < 0.01, "{bars:?}");
            } else {
                assert_eq!(bars.len(), 3, "{bars:?}");
                assert!(bars[0].0 < bars[1].0, "{bars:?}");
                let relative_width = bars[0].1 / (bars[1].0 - bars[0].0);
                let slot = if base == DateAxisBaseUnit::Days {
                    0.25
                } else {
                    1.
                };
                let gap = f32::from(data.charts[0].bar_layout.gap_width) / 100.;
                assert!(
                    (relative_width - slot / (1. + gap)).abs() < 0.01,
                    "{bars:?}"
                );
                assert!(
                    ((bars[2].0 - bars[1].0) / (bars[1].0 - bars[0].0) - 2.5).abs() < 0.01,
                    "{bars:?}"
                );
                assert!(
                    bars.iter().all(|bar| (bar.1 - bars[0].1).abs() < 0.01),
                    "{bars:?}"
                );
            }
        }
    }
    std::fs::remove_file(file).unwrap();
}

#[test]
fn thinned_date_axis_keeps_explicit_minor_gridlines_on_screen_and_in_print() {
    for (unit, dates, first_minor) in [
        ("days", [45000, 47046, 49092, 51138], 45003),
        // January 31, 2024 through September 30, 2194 (2,048 months).
        ("months", [45322, 47046, 49092, 107656], 45351),
    ] {
        let file = path(unit);
        let mut document = doc("折れ線");
        let data = sheet_mut(&mut document);
        for (row, date) in (1..=4).zip(dates) {
            data.ensure_cell(row, 1).input = date.to_string();
        }
        let axis = &mut data.charts[0].category_labels;
        axis.date_axis = true;
        axis.date_bounds = [Some(dates[0].to_string()), Some(dates[3].to_string())];
        axis.date_intervals = [
            Some(("2".into(), unit.into())),
            Some(("1".into(), unit.into())),
        ];
        axis.gridlines = [true, true];
        formats::save(&mut document, &file).unwrap();
        let document = formats::open(&file).unwrap();
        let data = sheet(&document);
        let mut engine = TextEngine::default();
        let screen = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
        let printed = layout::pages(&document, &mut engine).unwrap();
        for page in std::iter::once(&screen).chain(&printed) {
            let positions = |expected_color| {
                page.draws
                    .iter()
                    .filter_map(|draw| match draw {
                        Draw::Line {
                            x,
                            y,
                            x2,
                            y2,
                            color,
                            ..
                        } if *color == expected_color && x == x2 && y != y2 => Some(*x),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            let major = positions([215, 223, 230]);
            let minor = positions([231, 236, 241]);
            assert!(major.len() > 1 && !minor.is_empty());
            let width = major.last().unwrap() - major[0];
            let serial = |x: f32| {
                dates[0] + ((x - major[0]) / width * (dates[3] - dates[0]) as f32).round() as i32
            };
            assert_eq!(serial(minor[0]), first_minor);
            if unit == "days" {
                assert!(minor.into_iter().all(|x| (serial(x) - dates[0]) % 2 == 1));
            } else {
                assert_eq!(serial(minor[1]), 45412);
            }
        }
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn xlsx_1904_date_axis_uses_workbook_calendar_in_screen_and_print() {
    let file = path("chart-date-1904");
    let mut document = doc("折れ線");
    document.date_system = wxele::date_format::DateSystem::Excel1904;
    let data = sheet_mut(&mut document);
    for (index, date) in ["0", "31", "60", "91"].into_iter().enumerate() {
        data.ensure_cell(index as u32 + 1, 1).input = date.into();
    }
    let labels = &mut data.charts[0].category_labels;
    labels.date_axis = true;
    labels.date_bounds = [Some("0".into()), Some("91".into())];
    labels.date_intervals[0] = Some(("1".into(), "months".into()));
    labels.date_intervals[1] = Some(("15".into(), "days".into()));
    labels.gridlines = [true, true];
    formats::save(&mut document, &file).unwrap();
    let document = formats::open(&file).unwrap();
    let data = sheet(&document);
    let mut engine = TextEngine::default();
    let screen = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
    let printed = layout::pages(&document, &mut engine).unwrap();
    for page in std::iter::once(&screen).chain(&printed) {
        let labels: String = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.color == [55, 65, 80] => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(labels, "1904-01-011904-02-011904-03-011904-04-01");
        let positions = |expected_color| {
            page.draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Line {
                        x,
                        y,
                        x2,
                        y2,
                        color,
                        ..
                    } if *color == expected_color && x == x2 && y != y2 => Some(*x),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let major = positions([215, 223, 230]);
        let minor = positions([231, 236, 241]);
        assert_eq!(major.len(), 4);
        assert_eq!(minor.len(), 5);
        let relative = |x| (x - major[0]) / (major[3] - major[0]);
        for (position, day) in minor.into_iter().zip([15., 30., 45., 75., 90.]) {
            assert!((relative(position) - day / 91.).abs() < 0.0001);
        }
    }
    std::fs::remove_file(file).unwrap();
}

#[test]
fn linked_date_axis_uses_a_format_after_general_cells() {
    for grouping in [BarGrouping::Clustered, BarGrouping::Stacked] {
        let mut document = doc("折れ線");
        let data = sheet_mut(&mut document);
        for index in 0..5 {
            let cell = data.ensure_cell(index + 1, 1);
            cell.input = (45000 + index).to_string();
            if index == 1 {
                cell.style.number_format = "yyyy年m月d日".into();
            }
        }
        let chart = &mut data.charts[0];
        chart.grouping = grouping;
        chart.category_labels.date_axis = true;
        chart.category_labels.date_format_linked = true;
        document.recalculate();
        let data = sheet(&document);
        let page = layout::chart_surface(
            data,
            &data.charts[0],
            &mut TextEngine::default(),
            400.,
            280.,
        );
        assert!(
            page.draws.iter().any(|draw| matches!(draw,
                Draw::Glyph(glyph) if glyph.color == [55, 65, 80] && glyph.unicode == "年"
            )),
            "{grouping:?}"
        );
    }
}

#[test]
fn dense_date_axis_keeps_first_and_last_labels_on_screen_and_in_print() {
    for kind in ["折れ線", "棒", "横棒"] {
        let mut document = doc(kind);
        document.date_system = wxele::date_format::DateSystem::Excel1904;
        let data = sheet_mut(&mut document);
        for (index, date) in ["0", "31", "60", "91"].into_iter().enumerate() {
            data.ensure_cell(index as u32 + 1, 1).input = date.into();
        }
        let labels = &mut data.charts[0].category_labels;
        labels.date_axis = true;
        labels.date_bounds = [Some("0".into()), Some("91".into())];
        labels.date_intervals[0] = Some(("1".into(), "days".into()));
        document.recalculate();
        let data = sheet(&document);
        let mut engine = TextEngine::default();
        let screen = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
        let printed = layout::pages(&document, &mut engine).unwrap();
        for page in std::iter::once(&screen).chain(&printed) {
            let labels: String = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.color == [55, 65, 80] => {
                        Some(glyph.unicode.as_str())
                    }
                    _ => None,
                })
                .collect();
            assert!(labels.starts_with("1904-01-01"), "{kind}: {labels}");
            assert!(labels.ends_with("1904-04-01"), "{kind}: {labels}");
            assert!(labels.len() < 92 * 10, "{kind}: {labels}");
        }
    }
}

#[test]
fn horizontal_bar_automatic_date_axis_uses_vertical_space_after_reopen() {
    let file = path("horizontal-bar-automatic-date");
    let mut document = doc("横棒");
    document.date_system = wxele::date_format::DateSystem::Excel1904;
    let data = sheet_mut(&mut document);
    for (index, date) in ["0", "7", "14", "28"].into_iter().enumerate() {
        data.ensure_cell(index as u32 + 1, 1).input = date.into();
    }
    let labels = &mut data.charts[0].category_labels;
    labels.date_axis = true;
    labels.date_bounds = [Some("0".into()), Some("28".into())];
    labels.gridlines[0] = true;
    formats::save(&mut document, &file).unwrap();
    let document = formats::open(&file).unwrap();
    std::fs::remove_file(file).unwrap();
    let data = sheet(&document);
    let mut engine = TextEngine::default();
    let screen = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
    let printed = layout::pages(&document, &mut engine).unwrap();
    for page in std::iter::once(&screen).chain(&printed) {
        let lines: Vec<_> = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Line {
                    x,
                    y,
                    x2,
                    y2,
                    color: [215, 223, 230],
                    ..
                } if y == y2 && x != x2 => Some(*y),
                _ => None,
            })
            .collect();
        assert!(lines.len() >= 5, "{lines:?}");
        assert!(lines.windows(2).all(|pair| pair[0] > pair[1]), "{lines:?}");
    }
}

#[test]
fn unsorted_dates_connect_chronologically_in_lines_and_areas() {
    for kind in ["折れ線", "面"] {
        let file = path("unsorted-chart-dates");
        let mut document = doc(kind);
        let data = sheet_mut(&mut document);
        let dates = ["45007", "45000", "45004", "45002"];
        for (index, date) in dates.into_iter().enumerate() {
            data.ensure_cell(index as u32 + 1, 1).input = date.into();
        }
        data.charts[0].category_labels.date_axis = true;
        document.recalculate();
        let mut engine = TextEngine::default();
        for reversed in [false, true] {
            if reversed {
                let chart = &mut sheet_mut(&mut document).charts[0];
                chart.axes.category_reversed = true;
                chart.edits.axes = true;
            }
            formats::save(&mut document, &file).unwrap();
            document = formats::open(&file).unwrap();
            let data = sheet(&document);
            assert_eq!(data.charts[0].axes.category_reversed, reversed);
            for (index, date) in dates.into_iter().enumerate() {
                assert_eq!(data.cell(index as u32 + 1, 1).unwrap().input, date);
            }
            let screen = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
            let printed = layout::pages(&document, &mut engine).unwrap();
            for page in std::iter::once(&screen).chain(&printed) {
                let x = if kind == "折れ線" {
                    let segments = page
                        .draws
                        .iter()
                        .filter_map(|draw| match draw {
                            Draw::Line {
                                x,
                                x2,
                                color: [20, 130, 120],
                                ..
                            } => Some((*x, *x2)),
                            _ => None,
                        })
                        .collect::<Vec<_>>();
                    assert_eq!(segments.len(), 3);
                    vec![segments[0].0, segments[0].1, segments[1].1, segments[2].1]
                } else {
                    page.draws
                        .iter()
                        .find_map(|draw| match draw {
                            Draw::Path {
                                commands,
                                fill: Some([20, 130, 120, 255]),
                                ..
                            } => Some(
                                commands
                                    .iter()
                                    .take(4)
                                    .filter_map(|command| match command {
                                        PathCommand::Move([x, _]) | PathCommand::Line([x, _]) => {
                                            Some(*x)
                                        }
                                        _ => None,
                                    })
                                    .collect::<Vec<_>>(),
                            ),
                            _ => None,
                        })
                        .unwrap()
                };
                assert_eq!(x.len(), 4);
                let first = x[1] - x[0];
                assert_eq!(first.is_sign_negative(), reversed, "{x:?}");
                assert!(((x[2] - x[1]) / first - 1.).abs() < 0.01, "{x:?}");
                assert!(((x[3] - x[2]) / first - 1.5).abs() < 0.01, "{x:?}");
            }
        }
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn area_date_axis_keeps_two_filled_runs_around_a_missing_date() {
    let mut document = doc("面");
    let sheet = sheet_mut(&mut document);
    for (row, serial) in [
        (1, ""),
        (2, "45000"),
        (3, "45002"),
        (4, "=IF(TRUE,\"\",0)"),
        (5, "45007"),
        (6, "45012"),
    ] {
        let cell = sheet.ensure_cell(row, 1);
        cell.input = serial.into();
        if !serial.is_empty() && !serial.starts_with('=') {
            cell.style.number_format = "yyyy-mm-dd".into();
        }
    }
    sheet.ensure_cell(6, 2).input = "60".into();
    sheet.charts[0].range = "A1:B6".into();
    sheet.charts[0].category_labels.date_axis = true;
    document.recalculate();

    let file = path("area-date-axis-missing");
    formats::save(&mut document, &file).unwrap();
    let document = formats::open(&file).unwrap();
    let sheet = self::sheet(&document);
    let package = Package::read(&file).unwrap();
    let xml = package
        .get(sheet.charts[0].source_part.as_ref().unwrap())
        .unwrap();
    let cache = xml
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("areaChart")
        .unwrap()
        .child("ser")
        .unwrap()
        .child("cat")
        .unwrap()
        .child("numRef")
        .unwrap()
        .child("numCache")
        .unwrap();
    assert_eq!(cache.child("formatCode").unwrap().text(), "yyyy-mm-dd");
    assert_eq!(cache.child("ptCount").unwrap().attr("val"), Some("6"));
    assert_eq!(
        cache
            .elements()
            .filter(|element| element.local() == "pt")
            .map(|element| element.attr("idx").unwrap())
            .collect::<Vec<_>>(),
        ["1", "2", "4", "5"],
    );
    let mut engine = TextEngine::default();
    let screen = layout::chart_surface(sheet, &sheet.charts[0], &mut engine, 400., 280.);
    let printed = layout::pages(&document, &mut engine).unwrap();
    for page in std::iter::once(&screen).chain(&printed) {
        let mut widths = Vec::new();
        for draw in &page.draws {
            let Draw::Path {
                commands,
                fill: Some([20, 130, 120, 255]),
                ..
            } = draw
            else {
                continue;
            };
            let (left, right) = commands.iter().fold(
                (f32::INFINITY, f32::NEG_INFINITY),
                |(left, right), command| match command {
                    PathCommand::Move([x, _]) | PathCommand::Line([x, _]) => {
                        (left.min(*x), right.max(*x))
                    }
                    _ => (left, right),
                },
            );
            widths.push(right - left);
        }
        assert_eq!(widths.len(), 2, "{widths:?}");
        assert!((widths[1] / widths[0] - 2.5).abs() < 0.01, "{widths:?}");
    }
    let mut document = document;
    sheet_mut(&mut document)
        .ensure_cell(2, 1)
        .style
        .number_format = "m/d".into();
    formats::save(&mut document, &file).unwrap();
    let xml = Package::read(&file)
        .unwrap()
        .get(
            self::sheet(&document).charts[0]
                .source_part
                .as_ref()
                .unwrap(),
        )
        .unwrap();
    let cache = xml
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("areaChart")
        .unwrap()
        .child("ser")
        .unwrap()
        .child("cat")
        .unwrap()
        .child("numRef")
        .unwrap()
        .child("numCache")
        .unwrap();
    assert_eq!(cache.child("formatCode").unwrap().text(), "m/d");
    std::fs::remove_file(file).unwrap();
}

#[test]
fn line_chart_drop_lines_reach_the_category_axis_on_screen_and_in_print() {
    let file = path("drop-lines");
    let mut document = doc("折れ線");
    let chart = &mut sheet_mut(&mut document).charts[0];
    chart.category_crossing = ChartCrossing::Value(2.5);
    chart.category_labels.label_offset = Some(240);
    let color = [170, 20, 95, 255];
    let marker_color = [40, 125, 75, 255];
    chart.drop_lines = Some(ChartGridline {
        color: Some(color),
        outline: ChartMarkerOutline {
            width_emu: Some(25_400),
            preset_dash: Some("dash".into()),
            ..Default::default()
        },
    });
    let is_drop_line = |draw: &Draw| {
        matches!(draw,
            Draw::Path { commands, stroke: Some(stroke), .. }
            if stroke.color == color && stroke.width == 2. && !stroke.dash.is_empty()
                && matches!(commands.as_slice(), [PathCommand::Move(a), PathCommand::Line(b)] if a[0] == b[0] && a[1] != b[1])
        )
    };
    let mut engine = TextEngine::default();
    let data = sheet(&document);
    let single = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
    assert_eq!(
        single
            .draws
            .iter()
            .filter(|draw| is_drop_line(draw))
            .count(),
        4
    );
    let chart = &mut sheet_mut(&mut document).charts[0];
    chart.series = ["A1:B4", "D1:E4"]
        .into_iter()
        .map(|range| ChartSeries {
            data_labels: None,
            error_bars: None,
            x_error_bars: None,
            range: Some(range.into()),
            name: range.into(),
            name_cell: None,
            color: [20, 90, 120, 255],
            trendlines: Vec::new(),
            smooth: None,
            line_style: Default::default(),
            fill_gradient: None,
            fill_outline: None,
            marker: Some(ChartMarker {
                symbol: "dash".into(),
                size: 6,
                fill: None,
                stroke: Some(marker_color),
                outline: Default::default(),
            }),
            point_markers: Default::default(),
            point_gradients: Default::default(),
            negative_fill: None,
            point_outlines: Default::default(),
            point_fills: Default::default(),
        })
        .collect();
    formats::save(&mut document, &file).unwrap();
    let mut document = formats::open(&file).unwrap();
    let data = sheet(&document);
    let surface = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
    let axis = surface
        .draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Line {
                y,
                y2,
                color: [150, 165, 175],
                ..
            } if y == y2 => Some(*y),
            _ => None,
        })
        .unwrap();
    let drops = surface
        .draws
        .iter()
        .filter(|draw| is_drop_line(draw))
        .collect::<Vec<_>>();
    assert_eq!(drops.len(), 8);
    assert!(drops.iter().all(|draw| matches!(draw,
        Draw::Path { commands, .. } if matches!(commands.last(), Some(PathCommand::Line(end)) if (end[1] - axis).abs() < 0.01)
    )));
    let marker_centers: Vec<_> = surface
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Path {
                commands,
                stroke: Some(stroke),
                ..
            } if stroke.color == marker_color => match commands.as_slice() {
                [PathCommand::Move(a), PathCommand::Line(b)] => Some([(a[0] + b[0]) / 2., a[1]]),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(marker_centers.len(), 8);
    for draw in drops {
        let Draw::Path { commands, .. } = draw else {
            unreachable!()
        };
        let PathCommand::Move(start) = commands[0] else {
            unreachable!()
        };
        assert!(marker_centers.iter().any(|center| {
            (center[0] - start[0]).abs() < 0.001 && (center[1] - start[1]).abs() < 0.001
        }));
    }
    let pages = layout::pages(&document, &mut engine).unwrap();
    assert!(pages.iter().flat_map(|page| &page.draws).any(is_drop_line));
    let chart = &mut sheet_mut(&mut document).charts[0];
    let mut expected = chart.drop_lines.clone().unwrap();
    expected.color = Some([50, 100, 150, 128]);
    expected.outline.width_emu = Some(38_100);
    chart.drop_lines = Some(expected.clone());
    chart.edits.drop_line_color = true;
    chart.edits.drop_line_width = true;
    formats::save(&mut document, &file).unwrap();
    let mut document = formats::open(&file).unwrap();
    let chart = &mut sheet_mut(&mut document).charts[0];
    assert_eq!(chart.drop_lines.as_ref(), Some(&expected));
    expected.outline.preset_dash = None;
    expected.outline.custom_dash = Some(vec![[400_000, 300_000], [100_000, 200_000]]);
    chart.drop_lines = Some(expected.clone());
    chart.edits.drop_line_dash = true;
    formats::save(&mut document, &file).unwrap();
    let mut document = formats::open(&file).unwrap();
    let chart = &mut sheet_mut(&mut document).charts[0];
    assert_eq!(chart.drop_lines.as_ref(), Some(&expected));
    chart.drop_lines = None;
    chart.edits.drop_lines = true;
    formats::save(&mut document, &file).unwrap();
    assert!(
        sheet(&formats::open(&file).unwrap()).charts[0]
            .drop_lines
            .is_none()
    );
    std::fs::remove_file(file).unwrap();
}

#[test]
fn line_chart_up_down_bars_use_first_and_last_series_on_screen_and_in_print() {
    let file = path("up-down-bars");
    let mut document = doc("折れ線");
    let sheet = sheet_mut(&mut document);
    sheet.cells.get_mut("E3").unwrap().input = "-3".into();
    sheet.cells.get_mut("E4").unwrap().input = "4".into();
    let chart = &mut sheet.charts[0];
    chart.series = ["A1:B4", "D1:E4"]
        .into_iter()
        .map(|range| ChartSeries {
            data_labels: None,
            error_bars: None,
            x_error_bars: None,
            range: Some(range.into()),
            name: range.into(),
            name_cell: None,
            color: [20, 90, 120, 255],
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
        })
        .collect();
    let up = [10, 170, 130, 255];
    let down = [190, 40, 60, 128];
    chart.up_down_bars = Some(ChartUpDownBars {
        gap_width: 80,
        up: ChartUpDownBar {
            fill: Some(up),
            line: None,
        },
        down: ChartUpDownBar {
            fill: Some(down),
            line: Some(ChartGridline {
                color: Some([0; 4]),
                outline: ChartMarkerOutline {
                    width_emu: Some(12_700),
                    custom_dash: Some(vec![[250_000, 150_000]]),
                    ..Default::default()
                },
            }),
        },
    });
    document.recalculate();
    formats::save(&mut document, &file).unwrap();
    let mut document = formats::open(&file).unwrap();
    let data = crate::sheet(&document);
    let bars = data.charts[0].up_down_bars.as_ref().unwrap();
    assert_eq!(bars.gap_width, 80);
    assert_eq!(bars.up.fill, Some(up));
    assert_eq!(bars.down.fill, Some(down));
    let is_bar = |draw: &Draw, color| {
        matches!(draw, Draw::Path { commands, fill: Some(fill), .. }
            if *fill == color && matches!(commands.last(), Some(PathCommand::Close)))
    };
    let mut engine = TextEngine::default();
    let surface = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
    assert_eq!(
        surface.draws.iter().filter(|draw| is_bar(draw, up)).count(),
        2
    );
    assert_eq!(
        surface
            .draws
            .iter()
            .filter(|draw| is_bar(draw, down))
            .count(),
        1
    );
    assert!(
        surface
            .draws
            .iter()
            .any(|draw| is_bar(draw, down) && matches!(draw, Draw::Path { stroke: None, .. }))
    );
    let pages = layout::pages(&document, &mut engine).unwrap();
    assert!(
        pages
            .iter()
            .flat_map(|page| &page.draws)
            .any(|draw| is_bar(draw, down))
    );
    let chart = &mut sheet_mut(&mut document).charts[0];
    let mut expected = chart.up_down_bars.clone().unwrap();
    expected.gap_width = 240;
    chart.up_down_bars.as_mut().unwrap().gap_width = 240;
    chart.edits.up_down_gap = true;
    formats::save(&mut document, &file).unwrap();
    let mut document = formats::open(&file).unwrap();
    let bar_width = |draws: &[Draw]| {
        draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Path {
                    commands,
                    fill: Some(fill),
                    ..
                } if *fill == up => match commands.as_slice() {
                    [PathCommand::Move(left), PathCommand::Line(right), ..] => {
                        Some(right[0] - left[0])
                    }
                    _ => None,
                },
                _ => None,
            })
            .unwrap()
    };
    let data = crate::sheet(&document);
    let narrower = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
    assert!(bar_width(&narrower.draws) < bar_width(&surface.draws));
    let chart = &mut sheet_mut(&mut document).charts[0];
    assert_eq!(chart.up_down_bars.as_ref(), Some(&expected));
    expected.down.fill = Some([55, 65, 75, 128]);
    expected.down.line.as_mut().unwrap().outline.width_emu = Some(31_750);
    chart.up_down_bars.as_mut().unwrap().down = expected.down.clone();
    chart.edits.up_down_fill[1] = true;
    chart.edits.up_down_width[1] = true;
    formats::save(&mut document, &file).unwrap();
    let mut document = formats::open(&file).unwrap();
    let chart = &mut sheet_mut(&mut document).charts[0];
    assert_eq!(chart.up_down_bars.as_ref(), Some(&expected));
    expected.down.line.as_mut().unwrap().color = Some([40, 80, 120, 192]);
    chart.up_down_bars.as_mut().unwrap().down.line = expected.down.line.clone();
    chart.edits.up_down_line_color[1] = true;
    formats::save(&mut document, &file).unwrap();
    let mut document = formats::open(&file).unwrap();
    let chart = &mut sheet_mut(&mut document).charts[0];
    assert_eq!(chart.up_down_bars.as_ref(), Some(&expected));
    expected.down.fill = None;
    expected.down.line.as_mut().unwrap().outline.width_emu = None;
    chart.up_down_bars.as_mut().unwrap().down = expected.down.clone();
    chart.edits.up_down_fill[1] = true;
    chart.edits.up_down_width[1] = true;
    formats::save(&mut document, &file).unwrap();
    let mut document = formats::open(&file).unwrap();
    let chart = &mut sheet_mut(&mut document).charts[0];
    assert_eq!(chart.up_down_bars.as_ref(), Some(&expected));
    let outline = &mut expected.down.line.as_mut().unwrap().outline;
    outline.custom_dash = None;
    outline.preset_dash = Some("dot".into());
    chart.up_down_bars.as_mut().unwrap().down.line = expected.down.line.clone();
    chart.edits.up_down_dash[1] = true;
    formats::save(&mut document, &file).unwrap();
    let mut document = formats::open(&file).unwrap();
    let chart = &mut sheet_mut(&mut document).charts[0];
    assert_eq!(chart.up_down_bars.as_ref(), Some(&expected));
    let outline = &mut expected.down.line.as_mut().unwrap().outline;
    outline.preset_dash = None;
    outline.custom_dash = Some(vec![[400_000, 300_000], [100_000, 200_000]]);
    chart.up_down_bars.as_mut().unwrap().down.line = expected.down.line.clone();
    chart.edits.up_down_dash[1] = true;
    formats::save(&mut document, &file).unwrap();
    let mut document = formats::open(&file).unwrap();
    let chart = &mut sheet_mut(&mut document).charts[0];
    assert_eq!(chart.up_down_bars.as_ref(), Some(&expected));
    chart.up_down_bars = None;
    chart.edits.up_down_bars = true;
    formats::save(&mut document, &file).unwrap();
    assert!(
        crate::sheet(&formats::open(&file).unwrap()).charts[0]
            .up_down_bars
            .is_none()
    );
    std::fs::remove_file(file).unwrap();
}

#[test]
fn titles_and_ranges_survive_multiple_saves_in_all_supported_chart_types() {
    for (i, kind) in ["棒", "横棒", "折れ線", "円", "ドーナツ"]
        .iter()
        .enumerate()
    {
        let file = path(&format!("types-{i}"));
        let mut d = doc(kind);
        formats::save(&mut d, &file).unwrap();
        let title = "日本語 中文 한국어 Tiếng Việt 🦀\n第2行";
        let chart = &mut sheet_mut(&mut d).charts[0];
        chart.title = title.into();
        chart.range = "D2:E5".into();
        chart.edits = ChartEdits {
            title: true,
            range: true,
            ..Default::default()
        };
        for _ in 0..2 {
            formats::save(&mut d, &file).unwrap();
            let chart = &sheet(&d).charts[0];
            assert_eq!(chart.title, title);
            assert_eq!(chart.range, "D2:E5");
            assert!(!chart.edits.title && !chart.edits.range);
            let xml = Package::read(&file)
                .unwrap()
                .get(chart.source_part.as_ref().unwrap())
                .unwrap();
            let series = xml
                .child("chart")
                .unwrap()
                .child("plotArea")
                .unwrap()
                .child(group(kind))
                .unwrap()
                .child("ser")
                .unwrap();
            let reference = series.child("val").unwrap().child("numRef").unwrap();
            assert_eq!(
                reference.child("f").unwrap().text(),
                "'O''Brien 日本語'!$E$2:$E$5"
            );
            assert_eq!(
                reference
                    .child("numCache")
                    .unwrap()
                    .elements()
                    .find(|e| e.local() == "pt")
                    .unwrap()
                    .child("v")
                    .unwrap()
                    .text(),
                "20"
            );
            let reference = series.child("cat").unwrap().child("strRef").unwrap();
            assert_eq!(
                reference.child("f").unwrap().text(),
                "'O''Brien 日本語'!$D$2:$D$5"
            );
        }
        let mut engine = TextEngine::default();
        let s = sheet(&d);
        let page = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
        let text = page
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
        assert!(text.contains("日本語"));
        assert!(text.contains("第2行"));
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn title_edit_keeps_data_references_and_title_layout_and_run_properties() {
    let file = path("title-preservation");
    let mut d = doc("棒");
    formats::save(&mut d, &file).unwrap();
    let part = sheet(&d).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&file).unwrap();
    let mut xml = package.get(&part).unwrap();
    let root = xml.child_mut("chart").unwrap();
    let title = root.child_mut("title").unwrap();
    title.set("test", "keep-title");
    title.push(Element::new("c:layout").with("test", "keep-layout"));
    let r = title
        .child_mut("tx")
        .unwrap()
        .child_mut("rich")
        .unwrap()
        .child_mut("p")
        .unwrap()
        .child_mut("r")
        .unwrap();
    r.children.insert(
        0,
        Node::Element(
            Element::new("a:rPr")
                .with("b", "1")
                .with("test", "keep-style"),
        ),
    );
    let series = root
        .child_mut("plotArea")
        .unwrap()
        .child_mut("barChart")
        .unwrap()
        .child_mut("ser")
        .unwrap();
    series
        .child_mut("val")
        .unwrap()
        .child_mut("numRef")
        .unwrap()
        .child_mut("f")
        .unwrap()
        .children = vec![Node::Text("Other!$B$1:$B$4".into())];
    package.put(&part, &xml);
    package.write(&file).unwrap();
    d = formats::open(&file).unwrap();
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.title = "変更したタイトル".into();
    chart.edits.title = true;
    formats::save(&mut d, &file).unwrap();
    let xml = Package::read(&file).unwrap().get(&part).unwrap();
    let root = xml.child("chart").unwrap();
    let title = root.child("title").unwrap();
    assert_eq!(title.attr("test"), Some("keep-title"));
    assert_eq!(
        title.child("layout").unwrap().attr("test"),
        Some("keep-layout")
    );
    let rpr = title
        .child("tx")
        .unwrap()
        .child("rich")
        .unwrap()
        .child("p")
        .unwrap()
        .child("r")
        .unwrap()
        .child("rPr")
        .unwrap();
    assert_eq!(rpr.attr("test"), Some("keep-style"));
    let reference = root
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
    assert_eq!(reference.child("f").unwrap().text(), "Other!$B$1:$B$4");
    std::fs::remove_file(file).unwrap();
}

#[test]
fn deleting_title_and_invalid_range_preserve_atomic_save_semantics() {
    let file = path("delete-invalid");
    let mut d = doc("円");
    formats::save(&mut d, &file).unwrap();
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.title.clear();
    chart.edits.title = true;
    formats::save(&mut d, &file).unwrap();
    let xml = Package::read(&file)
        .unwrap()
        .get(sheet(&d).charts[0].source_part.as_ref().unwrap())
        .unwrap();
    assert!(xml.child("chart").unwrap().child("title").is_none());
    let before = std::fs::read(&file).unwrap();
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.range = "A0:B4".into();
    chart.edits.range = true;
    assert!(formats::save(&mut d, &file).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), before);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn pending_chart_edits_survive_recovery_without_original_package() {
    let file = path("recovery");
    let mut d = doc("ドーナツ");
    formats::save(&mut d, &file).unwrap();
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.title = "復旧したタイトル".into();
    chart.range = "D2:E5".into();
    chart.edits = ChartEdits {
        title: true,
        range: true,
        ..Default::default()
    };
    let mut recovered: Document =
        serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
    assert!(recovered.package.is_none());
    recovered.recalculate();
    let other = path("recovery-result");
    formats::save(&mut recovered, &other).unwrap();
    let chart = &sheet(&recovered).charts[0];
    assert_eq!(chart.title, "復旧したタイトル");
    assert_eq!(chart.range, "D2:E5");
    std::fs::remove_file(file).unwrap();
    std::fs::remove_file(other).unwrap();
}

#[test]
fn restoring_a_saved_snapshot_restores_the_original_range_and_xml_definition() {
    let file = path("saved-snapshot");
    let mut d = doc("円");
    formats::save(&mut d, &file).unwrap();
    let before = d.content.clone();
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.title = "変更後".into();
    chart.range = "D2:E5".into();
    chart.edits = ChartEdits {
        title: true,
        range: true,
        ..Default::default()
    };
    formats::save(&mut d, &file).unwrap();
    d.content = before;
    sheet_mut(&mut d).charts[0].edits.restore_source = true;
    formats::save(&mut d, &file).unwrap();
    assert_eq!(sheet(&d).charts[0].title, "Original");
    assert_eq!(sheet(&d).charts[0].range, "A1:B4");
    let part = sheet(&d).charts[0].source_part.as_ref().unwrap();
    let xml = Package::read(&file).unwrap().get(part).unwrap();
    assert_eq!(
        xml.child("chart")
            .unwrap()
            .child("plotArea")
            .unwrap()
            .child("pieChart")
            .unwrap()
            .child("ser")
            .unwrap()
            .child("val")
            .unwrap()
            .child("numRef")
            .unwrap()
            .child("f")
            .unwrap()
            .text(),
        "'O''Brien 日本語'!$B$1:$B$4"
    );
    std::fs::remove_file(file).unwrap();
}

#[test]
fn bar_and_line_surfaces_include_more_than_one_hundred_points() {
    for kind in ["棒", "折れ線"] {
        let mut d = doc(kind);
        let s = sheet_mut(&mut d);
        s.charts[0].range = "A1:B150".into();
        for r in 1..=150 {
            s.cells.insert(
                address(r, 2),
                Cell {
                    input: r.to_string(),
                    ..Default::default()
                },
            );
        }
        d.recalculate();
        let s = sheet(&d);
        let page = layout::chart_surface(s, &s.charts[0], &mut TextEngine::default(), 400., 280.);
        let count = page
            .draws
            .iter()
            .filter(|draw| match draw {
                Draw::Rect { color, .. } => kind == "棒" && *color == [20, 130, 120],
                Draw::Line { color, .. } => kind == "折れ線" && *color == [20, 130, 120],
                _ => false,
            })
            .count();
        assert_eq!(count, if kind == "棒" { 150 } else { 149 });
    }
}

#[test]
fn imported_horizontal_direction_and_unknown_properties_survive_editing() {
    let file = path("horizontal-import");
    let mut d = doc("棒");
    formats::save(&mut d, &file).unwrap();
    let part = sheet(&d).charts[0].source_part.clone().unwrap();
    let mut p = Package::read(&file).unwrap();
    let mut xml = p.get(&part).unwrap();
    let plot = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    let bar = plot.child_mut("barChart").unwrap();
    bar.child_mut("barDir").unwrap().set("val", "bar");
    bar.child_mut("gapWidth").unwrap().set("val", "75");
    plot.child_mut("catAx")
        .unwrap()
        .child_mut("axPos")
        .unwrap()
        .set("val", "l");
    plot.child_mut("valAx")
        .unwrap()
        .child_mut("axPos")
        .unwrap()
        .set("val", "b");
    p.put(&part, &xml);
    p.write(&file).unwrap();
    let mut d = formats::open(&file).unwrap();
    assert_eq!(sheet(&d).charts[0].kind, "横棒");
    let c = &mut sheet_mut(&mut d).charts[0];
    c.title = "横棒の更新".into();
    c.range = "D2:E5".into();
    c.edits.title = true;
    c.edits.range = true;
    for _ in 0..2 {
        formats::save(&mut d, &file).unwrap();
        let p = Package::read(&file).unwrap();
        let xml = p.get(&part).unwrap();
        let plot = xml.child("chart").unwrap().child("plotArea").unwrap();
        let bar = plot.child("barChart").unwrap();
        assert_eq!(bar.child("barDir").unwrap().attr("val"), Some("bar"));
        assert_eq!(bar.child("gapWidth").unwrap().attr("val"), Some("75"));
        assert_eq!(
            plot.child("catAx")
                .unwrap()
                .child("axPos")
                .unwrap()
                .attr("val"),
            Some("l")
        );
        assert_eq!(
            plot.child("valAx")
                .unwrap()
                .child("axPos")
                .unwrap()
                .attr("val"),
            Some("b")
        );
        assert_eq!(sheet(&d).charts[0].kind, "横棒");
    }
    std::fs::remove_file(file).unwrap();
}

#[test]
fn horizontal_bars_have_signed_proportions_and_real_raster_pixels() {
    for (case, numbers) in [
        [1e300, -2e300, 0.],
        [1e-300, -2e-300, 0.],
        [-1., -2., 0.],
        [0., 0., 0.],
    ]
    .iter()
    .enumerate()
    {
        let mut d = doc("横棒");
        let s = sheet_mut(&mut d);
        s.charts[0].range = "A1:B3".into();
        for (i, n) in numbers.iter().enumerate() {
            s.cells.get_mut(&address(i as u32 + 1, 2)).unwrap().input = n.to_string();
        }
        d.recalculate();
        let s = sheet(&d);
        let mut engine = TextEngine::default();
        let page = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
        let bars = page
            .draws
            .iter()
            .filter_map(|d| {
                if let Draw::Rect { x, y, w, h, color } = d {
                    (*color == [20, 130, 120]).then_some([*x, *y, *w, *h])
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(bars.len(), 3);
        for b in &bars {
            assert!(b.iter().all(|v| v.is_finite()));
            assert!(b[0] >= 0. && b[1] >= 0. && b[0] + b[2] <= 400. && b[1] + b[3] <= 280.);
        }
        assert!(bars[0][1] > bars[1][1] && bars[1][1] > bars[2][1]);
        if case < 2 {
            assert!((bars[1][2] / bars[0][2] - 2.).abs() < 0.001);
            assert!((bars[1][0] + bars[1][2] - bars[0][0]).abs() < 0.001);
        }
        assert_eq!(bars[2][2], 0.);
        let (width, _, rgba) = engine.raster(&page, 1.);
        for b in &bars {
            if b[2] < 2. {
                continue;
            }
            let px = (b[0] + b[2] / 2.) as usize;
            let py = (b[1] + b[3] / 2.) as usize;
            let i = (py * width as usize + px) * 4;
            assert_eq!(&rgba[i..i + 3], &[20, 130, 120]);
        }
    }
}

#[test]
fn cartesian_charts_exclude_hidden_values_only_when_requested() {
    for (i, kind) in ["棒", "横棒", "折れ線"].iter().enumerate() {
        let file = path(&format!("cartesian-hidden-{i}"));
        let mut d = doc(kind);
        sheet_mut(&mut d).hidden_rows.insert(2);
        let count = |d: &Document| {
            let s = sheet(d);
            layout::chart_surface(s, &s.charts[0], &mut TextEngine::default(), 400., 280.)
                .draws
                .iter()
                .filter(|draw| match draw {
                    Draw::Rect { color, .. } | Draw::Line { color, .. } => *color == [20, 130, 120],
                    _ => false,
                })
                .count()
        };
        assert_eq!(count(&d), if *kind == "折れ線" { 2 } else { 3 });
        sheet_mut(&mut d).charts[0].pie.visible_only = false;
        assert_eq!(count(&d), if *kind == "折れ線" { 3 } else { 4 });
        formats::save(&mut d, &file).unwrap();
        let mut reopened = formats::open(&file).unwrap();
        assert!(!sheet(&reopened).charts[0].pie.visible_only);
        let visible_count = if *kind == "折れ線" { 3 } else { 4 };
        assert_eq!(count(&reopened), visible_count);

        sheet_mut(&mut reopened).widths.insert(2, 0.);
        formats::save(&mut reopened, &file).unwrap();
        let mut reopened = formats::open(&file).unwrap();
        assert_eq!(sheet(&reopened).column_width(2), 0.);
        assert!(!sheet(&reopened).charts[0].pie.visible_only);
        assert_eq!(count(&reopened), visible_count);

        let chart = &mut sheet_mut(&mut reopened).charts[0];
        chart.pie.visible_only = true;
        chart.edits.visible_only = true;
        formats::save(&mut reopened, &file).unwrap();
        let reopened = formats::open(&file).unwrap();
        assert_eq!(sheet(&reopened).column_width(2), 0.);
        assert!(sheet(&reopened).charts[0].pie.visible_only);
        assert_eq!(count(&reopened), 0);

        let mut sparse = doc(kind);
        let data = sheet_mut(&mut sparse);
        data.default_row_height = 0.;
        data.heights.extend([(1, 20.), (3, 20.), (4, 20.)]);
        assert_eq!(count(&sparse), if *kind == "折れ線" { 2 } else { 3 });
        sheet_mut(&mut sparse).charts[0].pie.visible_only = false;
        assert_eq!(count(&sparse), visible_count);
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn axis_order_roundtrips_all_cartesian_types_and_recovery() {
    for (i, kind) in ["棒", "横棒", "折れ線"].iter().enumerate() {
        let file = path(&format!("axis-{i}"));
        let mut d = doc(kind);
        for category_reversed in [false, true] {
            for value_reversed in [false, true] {
                let axes = ChartAxes {
                    category_reversed,
                    value_reversed,
                };
                sheet_mut(&mut d).charts[0].axes = axes.clone();
                sheet_mut(&mut d).charts[0].edits.axes = true;
                formats::save(&mut d, &file).unwrap();
                assert_eq!(sheet(&d).charts[0].axes, axes);
                assert!(!sheet(&d).charts[0].edits.axes);
                assert_eq!(sheet(&formats::open(&file).unwrap()).charts[0].axes, axes);
            }
        }
        let mut recovered: Document =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert!(recovered.package.is_none());
        recovered.recalculate();
        let recovery = path(&format!("axis-recovery-{i}"));
        formats::save(&mut recovered, &recovery).unwrap();
        assert_eq!(
            sheet(&recovered).charts[0].axes,
            ChartAxes {
                category_reversed: true,
                value_reversed: true
            }
        );
        let mut old = serde_json::to_value(&sheet(&d).charts[0]).unwrap();
        old.as_object_mut().unwrap().remove("axes");
        old["edits"].as_object_mut().unwrap().remove("axes");
        assert_eq!(
            serde_json::from_value::<Chart>(old).unwrap().axes,
            ChartAxes::default()
        );
        std::fs::remove_file(file).unwrap();
        std::fs::remove_file(recovery).unwrap();
    }
}

#[test]
fn axis_ids_select_the_used_axes_and_keep_other_scaling_information() {
    let file = path("axis-binding");
    let mut d = doc("横棒");
    formats::save(&mut d, &file).unwrap();
    let part = sheet(&d).charts[0].source_part.clone().unwrap();
    let mut p = Package::read(&file).unwrap();
    let mut xml = p.get(&part).unwrap();
    let plot = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    let mut other = plot.child("valAx").unwrap().clone();
    other.child_mut("axId").unwrap().set("val", "900");
    other
        .child_mut("scaling")
        .unwrap()
        .child_mut("orientation")
        .unwrap()
        .set("val", "maxMin");
    let scale = plot
        .child_mut("valAx")
        .unwrap()
        .child_mut("scaling")
        .unwrap();
    scale.set("test", "keep");
    scale.push(Element::new("c:max").with("val", "100"));
    scale.push(Element::new("c:min").with("val", "-50"));
    let pos = plot
        .children
        .iter()
        .position(|n| matches!(n,Node::Element(e) if e.local()=="catAx"))
        .unwrap();
    plot.children.insert(pos, Node::Element(other));
    p.put(&part, &xml);
    p.write(&file).unwrap();
    let mut d = formats::open(&file).unwrap();
    assert!(!sheet(&d).charts[0].axes.value_reversed);
    sheet_mut(&mut d).charts[0].axes.value_reversed = true;
    sheet_mut(&mut d).charts[0].edits.axes = true;
    formats::save(&mut d, &file).unwrap();
    let xml = Package::read(&file).unwrap().get(&part).unwrap();
    let plot = xml.child("chart").unwrap().child("plotArea").unwrap();
    for id in ["20", "900"] {
        let axis = plot
            .elements()
            .find(|e| e.child("axId").and_then(|a| a.attr("val")) == Some(id))
            .unwrap();
        let scale = axis.child("scaling").unwrap();
        assert_eq!(
            scale.child("orientation").unwrap().attr("val"),
            Some("maxMin")
        );
        if id == "20" {
            assert_eq!(scale.attr("test"), Some("keep"));
            assert_eq!(scale.child("min").unwrap().attr("val"), Some("-50"));
            assert_eq!(scale.child("max").unwrap().attr("val"), Some("100"));
        }
    }
    let before = sheet(&d).charts[0].source_xml.clone().unwrap();
    sheet_mut(&mut d).charts[0].axes = ChartAxes::default();
    sheet_mut(&mut d).charts[0].edits.axes = true;
    formats::save(&mut d, &file).unwrap();
    sheet_mut(&mut d).charts[0].source_xml = Some(before);
    sheet_mut(&mut d).charts[0].axes.value_reversed = true;
    sheet_mut(&mut d).charts[0].edits.restore_source = true;
    formats::save(&mut d, &file).unwrap();
    assert!(sheet(&d).charts[0].axes.value_reversed);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn reversed_axes_change_positions_and_signed_bar_directions() {
    for kind in ["棒", "横棒", "折れ線"] {
        let mut d = doc(kind);
        let s = sheet_mut(&mut d);
        s.charts[0].range = "A1:B3".into();
        s.cells.get_mut("B2").unwrap().input = "-2".into();
        d.recalculate();
        for category_reversed in [false, true] {
            for value_reversed in [false, true] {
                sheet_mut(&mut d).charts[0].axes = ChartAxes {
                    category_reversed,
                    value_reversed,
                };
                let s = sheet(&d);
                let mut engine = TextEngine::default();
                let page = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
                let baseline = page
                    .draws
                    .iter()
                    .find_map(|d| {
                        if let Draw::Line { x, y, color, .. } = d {
                            (*color == [150, 165, 175]).then_some([*x, *y])
                        } else {
                            None
                        }
                    })
                    .unwrap();
                let bars = page
                    .draws
                    .iter()
                    .filter_map(|d| {
                        if let Draw::Rect { x, y, w, h, color } = d {
                            (*color == [20, 130, 120]).then_some([*x, *y, *w, *h])
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>();
                if kind == "棒" {
                    assert_eq!(bars[0][0] > bars[2][0], category_reversed);
                    assert_eq!(bars[0][1] >= baseline[1], value_reversed);
                    assert_eq!(bars[1][1] >= baseline[1], !value_reversed);
                } else if kind == "横棒" {
                    assert_eq!(bars[0][1] < bars[2][1], category_reversed);
                    assert_eq!(bars[0][0] >= baseline[0], !value_reversed);
                    assert_eq!(bars[1][0] >= baseline[0], value_reversed);
                } else {
                    let [x, y, x2, y2] = page
                        .draws
                        .iter()
                        .find_map(|d| {
                            if let Draw::Line {
                                x,
                                y,
                                x2,
                                y2,
                                color,
                                ..
                            } = d
                            {
                                (*color == [20, 130, 120]).then_some([*x, *y, *x2, *y2])
                            } else {
                                None
                            }
                        })
                        .unwrap();
                    assert_eq!(x > x2, category_reversed);
                    assert_eq!(y > y2, value_reversed);
                }
                let (_, _, pixels) = engine.raster(&page, 1.);
                assert!(pixels.chunks_exact(4).any(|p| p[..3] == [20, 130, 120]));
            }
        }
    }
}

#[test]
fn manual_axis_bounds_roundtrip_reset_recover_and_restore_after_save() {
    for (i, kind) in ["棒", "横棒", "折れ線"].iter().enumerate() {
        let file = path(&format!("scale-{i}"));
        let mut d = doc(kind);
        formats::save(&mut d, &file).unwrap();
        let before = sheet(&d).charts[0].clone();
        for scale in [
            ChartScale {
                minimum: Some(-10.),
                maximum: Some(20.),
                log_base: None,
            },
            ChartScale {
                minimum: None,
                maximum: Some(100.),
                log_base: None,
            },
            ChartScale {
                minimum: Some(5.),
                maximum: None,
                log_base: None,
            },
            ChartScale::default(),
        ] {
            sheet_mut(&mut d).charts[0].scale = scale.clone();
            sheet_mut(&mut d).charts[0].edits.scale = true;
            formats::save(&mut d, &file).unwrap();
            assert_eq!(sheet(&d).charts[0].scale, scale);
            assert!(!sheet(&d).charts[0].edits.scale);
            assert_eq!(sheet(&formats::open(&file).unwrap()).charts[0].scale, scale);
        }
        sheet_mut(&mut d).charts[0].scale = ChartScale {
            minimum: Some(-5.),
            maximum: Some(10.),
            log_base: None,
        };
        sheet_mut(&mut d).charts[0].edits.scale = true;
        let mut recovered: Document =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        recovered.recalculate();
        let recovered_path = path(&format!("scale-recovery-{i}"));
        formats::save(&mut recovered, &recovered_path).unwrap();
        assert_eq!(sheet(&recovered).charts[0].scale, sheet(&d).charts[0].scale);
        formats::save(&mut d, &file).unwrap();
        sheet_mut(&mut d).charts[0] = before;
        sheet_mut(&mut d).charts[0].edits.restore_source = true;
        formats::save(&mut d, &file).unwrap();
        assert_eq!(sheet(&d).charts[0].scale, ChartScale::default());
        let mut old = serde_json::to_value(&sheet(&d).charts[0]).unwrap();
        old.as_object_mut().unwrap().remove("scale");
        old["edits"].as_object_mut().unwrap().remove("scale");
        assert_eq!(
            serde_json::from_value::<Chart>(old).unwrap().scale,
            ChartScale::default()
        );
        std::fs::remove_file(file).unwrap();
        std::fs::remove_file(recovered_path).unwrap();
    }
}

#[test]
fn invalid_manual_bounds_leave_the_original_file_unchanged() {
    let file = path("invalid-scale");
    let mut d = doc("横棒");
    formats::save(&mut d, &file).unwrap();
    let bytes = std::fs::read(&file).unwrap();
    for (min, max) in [(2., 1.), (2., 2.), (f64::NAN, 10.), (0., f64::INFINITY)] {
        sheet_mut(&mut d).charts[0].scale = ChartScale {
            minimum: Some(min),
            maximum: Some(max),
            log_base: None,
        };
        sheet_mut(&mut d).charts[0].edits.scale = true;
        assert!(formats::save(&mut d, &file).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
    }
    std::fs::remove_file(file).unwrap();
}

#[test]
fn manual_bound_edits_keep_axis_attributes_extensions_and_schema_order() {
    let file = path("scale-xml");
    let mut d = doc("折れ線");
    formats::save(&mut d, &file).unwrap();
    let part = sheet(&d).charts[0].source_part.clone().unwrap();
    let mut p = Package::read(&file).unwrap();
    let mut xml = p.get(&part).unwrap();
    let scale = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("valAx")
        .unwrap()
        .child_mut("scaling")
        .unwrap();
    scale.set("custom", "keep");
    scale.push(
        Element::new("c:max")
            .with("val", "10")
            .with("custom", "maximum"),
    );
    scale.push(
        Element::new("c:min")
            .with("val", "0")
            .with("custom", "minimum"),
    );
    let mut ext = Element::new("c:extLst");
    ext.push(Element::new("c:ext").with("uri", "urn:scale-preserve"));
    scale.push(ext);
    p.put(&part, &xml);
    p.write(&file).unwrap();
    let mut d = formats::open(&file).unwrap();
    assert_eq!(
        sheet(&d).charts[0].scale,
        ChartScale {
            minimum: Some(0.),
            maximum: Some(10.),
            log_base: None,
        }
    );
    for min in [Some(2.), None] {
        sheet_mut(&mut d).charts[0].scale = ChartScale {
            minimum: min,
            maximum: Some(8.),
            log_base: None,
        };
        sheet_mut(&mut d).charts[0].edits.scale = true;
        formats::save(&mut d, &file).unwrap();
        let xml = Package::read(&file).unwrap().get(&part).unwrap();
        let scale = xml
            .child("chart")
            .unwrap()
            .child("plotArea")
            .unwrap()
            .child("valAx")
            .unwrap()
            .child("scaling")
            .unwrap();
        assert_eq!(scale.attr("custom"), Some("keep"));
        assert_eq!(scale.child("max").unwrap().attr("custom"), Some("maximum"));
        assert_eq!(
            scale
                .child("extLst")
                .unwrap()
                .child("ext")
                .unwrap()
                .attr("uri"),
            Some("urn:scale-preserve")
        );
        let names = scale.elements().map(|e| e.local()).collect::<Vec<_>>();
        assert_eq!(
            names,
            if min.is_some() {
                vec!["orientation", "max", "min", "extLst"]
            } else {
                vec!["orientation", "max", "extLst"]
            }
        );
        if min.is_some() {
            assert_eq!(scale.child("min").unwrap().attr("custom"), Some("minimum"));
        }
    }
    std::fs::remove_file(file).unwrap();
}

#[test]
fn line_chart_skips_segments_that_only_touch_the_axis_boundary() {
    let mut document = doc("折れ線");
    let data = sheet_mut(&mut document);
    for (row, value) in [(1, "100"), (2, "10"), (3, "5"), (4, "-100")] {
        data.ensure_cell(row, 2).input = value.into();
    }
    data.charts[0].scale.minimum = Some(0.);
    data.charts[0].scale.maximum = Some(10.);
    document.recalculate();
    let data = sheet(&document);
    let mut engine = TextEngine::default();
    let chart = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
    let segments: Vec<_> = chart
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Line {
                x,
                y,
                x2,
                y2,
                color: [20, 130, 120],
                ..
            } => Some(([*x, *y], [*x2, *y2])),
            _ => None,
        })
        .collect();
    assert_eq!(segments.len(), 2);
    assert!(segments.iter().all(|(start, end)| start != end));
}

#[test]
fn manual_bounds_clip_bars_and_lines_in_the_shared_surface() {
    for kind in ["棒", "横棒", "折れ線"] {
        let mut d = doc(kind);
        let s = sheet_mut(&mut d);
        s.charts[0].range = "A1:B3".into();
        for (r, n) in [(1, "-100"), (2, "5"), (3, "100")] {
            s.cells.get_mut(&address(r, 2)).unwrap().input = n.into();
        }
        s.charts[0].scale = ChartScale {
            minimum: Some(0.),
            maximum: Some(10.),
            log_base: None,
        };
        d.recalculate();
        for reversed in [false, true] {
            sheet_mut(&mut d).charts[0].axes.value_reversed = reversed;
            let s = sheet(&d);
            let mut engine = TextEngine::default();
            let page = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
            let bars = page
                .draws
                .iter()
                .filter_map(|d| {
                    if let Draw::Rect { x, y, w, h, color } = d {
                        (*color == [20, 130, 120]).then_some([*x, *y, *w, *h])
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>();
            if kind != "折れ線" {
                let dimension = if kind == "横棒" { 2 } else { 3 };
                assert_eq!(bars[0][dimension], 0.);
                assert!((bars[1][dimension] * 2. - bars[2][dimension]).abs() < 0.001);
                assert!(bars[2][dimension] > 100.);
            } else {
                let segments = page
                    .draws
                    .iter()
                    .filter_map(|d| {
                        if let Draw::Line {
                            x,
                            y,
                            x2,
                            y2,
                            color,
                            ..
                        } = d
                        {
                            (*color == [20, 130, 120]).then_some([*x, *y, *x2, *y2])
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>();
                assert_eq!(segments.len(), 2);
                for segment in segments {
                    assert!(segment.iter().all(|v| v.is_finite()));
                    assert!(segment[0] >= 15. && segment[2] <= 390.);
                    assert!(segment[1] >= 30. && segment[3] <= 280.);
                }
            }
            let (_, _, rgba) = engine.raster(&page, 1.);
            assert!(rgba.chunks_exact(4).any(|p| p[..3] == [20, 130, 120]));
        }
    }
}

#[test]
fn logarithmic_base_roundtrips_edits_preserve_metadata_and_linear_reset() {
    for (i, kind) in ["棒", "横棒", "折れ線"].iter().enumerate() {
        let file = path(&format!("log-{i}"));
        let mut d = doc(kind);
        sheet_mut(&mut d).charts[0].scale = ChartScale {
            minimum: Some(0.125),
            maximum: Some(512.),
            log_base: Some(2.5),
        };
        formats::save(&mut d, &file).unwrap();
        let part = sheet(&d).charts[0].source_part.clone().unwrap();
        let mut p = Package::read(&file).unwrap();
        let mut xml = p.get(&part).unwrap();
        xml.child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut("valAx")
            .unwrap()
            .child_mut("scaling")
            .unwrap()
            .child_mut("logBase")
            .unwrap()
            .set("custom", "keep");
        p.put(&part, &xml);
        p.write(&file).unwrap();
        let mut d = formats::open(&file).unwrap();
        assert_eq!(sheet(&d).charts[0].scale.log_base, Some(2.5));
        let original = sheet(&d).charts[0].clone();
        sheet_mut(&mut d).charts[0].scale.log_base = Some(16.);
        sheet_mut(&mut d).charts[0].edits.scale = true;
        for _ in 0..2 {
            formats::save(&mut d, &file).unwrap();
            let xml = Package::read(&file).unwrap().get(&part).unwrap();
            let scale = xml
                .child("chart")
                .unwrap()
                .child("plotArea")
                .unwrap()
                .child("valAx")
                .unwrap()
                .child("scaling")
                .unwrap();
            assert_eq!(scale.child("logBase").unwrap().attr("val"), Some("16"));
            assert_eq!(scale.child("logBase").unwrap().attr("custom"), Some("keep"));
            assert_eq!(
                scale.elements().map(|e| e.local()).collect::<Vec<_>>(),
                vec!["logBase", "orientation", "max", "min"]
            );
        }
        let mut recovered: Document =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        recovered.recalculate();
        let recovery = path(&format!("log-recovery-{i}"));
        formats::save(&mut recovered, &recovery).unwrap();
        assert_eq!(sheet(&recovered).charts[0].scale, sheet(&d).charts[0].scale);
        let mut old = serde_json::to_value(&sheet(&d).charts[0]).unwrap();
        old["scale"].as_object_mut().unwrap().remove("log_base");
        assert!(
            serde_json::from_value::<Chart>(old)
                .unwrap()
                .scale
                .log_base
                .is_none()
        );
        sheet_mut(&mut d).charts[0].scale.log_base = None;
        sheet_mut(&mut d).charts[0].edits.scale = true;
        formats::save(&mut d, &file).unwrap();
        assert_eq!(
            sheet(&d).charts[0].scale,
            ChartScale {
                minimum: Some(0.125),
                maximum: Some(512.),
                log_base: None
            }
        );
        sheet_mut(&mut d).charts[0] = original;
        sheet_mut(&mut d).charts[0].edits.restore_source = true;
        formats::save(&mut d, &file).unwrap();
        assert_eq!(sheet(&d).charts[0].scale.log_base, Some(2.5));
        std::fs::remove_file(file).unwrap();
        std::fs::remove_file(recovery).unwrap();
    }
}

#[test]
fn logarithmic_invalid_settings_do_not_overwrite_the_original_file() {
    let file = path("log-invalid");
    let mut d = doc("棒");
    formats::save(&mut d, &file).unwrap();
    let before = std::fs::read(&file).unwrap();
    for (base, min) in [
        (1., 1.),
        (1001., 1.),
        (f64::INFINITY, 1.),
        (10., 0.),
        (10., -1.),
    ] {
        sheet_mut(&mut d).charts[0].scale = ChartScale {
            minimum: Some(min),
            maximum: Some(100.),
            log_base: Some(base),
        };
        sheet_mut(&mut d).charts[0].edits.scale = true;
        assert!(formats::save(&mut d, &file).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), before);
    }
    std::fs::remove_file(file).unwrap();
}

#[test]
fn logarithmic_surfaces_use_equal_power_intervals_and_leave_nonpositive_gaps() {
    for kind in ["棒", "横棒", "折れ線"] {
        let mut d = doc(kind);
        let s = sheet_mut(&mut d);
        s.charts[0].range = "A1:B8".into();
        s.charts[0].scale = ChartScale {
            minimum: Some(1.),
            maximum: Some(1000.),
            log_base: Some(10.),
        };
        for (i, n) in [1, 10, 100, 1000, 0, -5, 10, 100].iter().enumerate() {
            s.cells.insert(
                address(i as u32 + 1, 2),
                Cell {
                    input: n.to_string(),
                    ..Default::default()
                },
            );
        }
        d.recalculate();
        for reverse in [false, true] {
            sheet_mut(&mut d).charts[0].axes = ChartAxes {
                category_reversed: reverse,
                value_reversed: reverse,
            };
            let s = sheet(&d);
            let mut engine = TextEngine::default();
            let page = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
            if kind == "折れ線" {
                let segments = page
                    .draws
                    .iter()
                    .filter_map(|d| {
                        if let Draw::Line { y, y2, color, .. } = d {
                            (*color == [20, 130, 120]).then_some((*y - *y2).abs())
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>();
                assert_eq!(segments.len(), 4);
                for h in segments {
                    assert!((h - 220. / 3.).abs() < 0.001);
                }
            } else {
                let extents = page
                    .draws
                    .iter()
                    .filter_map(|d| {
                        if let Draw::Rect { w, h, color, .. } = d {
                            (*color == [20, 130, 120]).then_some(if kind == "横棒" {
                                *w
                            } else {
                                *h
                            })
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>();
                assert_eq!(extents.len(), 6);
                assert_eq!(extents[0], 0.);
                assert!((extents[1] * 2. - extents[2]).abs() < 0.001);
                assert!((extents[1] * 3. - extents[3]).abs() < 0.001);
            }
            let (_, _, rgba) = engine.raster(&page, 1.);
            assert!(rgba.chunks_exact(4).any(|p| p[..3] == [20, 130, 120]));
        }
    }
}

#[test]
fn axis_display_roundtrips_all_flags_and_recovers_without_the_source_package() {
    for (i, kind) in ["棒", "横棒", "折れ線"].iter().enumerate() {
        let file = path(&format!("axis-display-{i}"));
        let mut d = doc(kind);
        for labels in [false, true] {
            for gridlines in [false, true] {
                let display = ChartAxisDisplay {
                    display_unit: None,
                    display_unit_label: None,
                    display_unit_label_hidden: false,
                    position: AxisLabelPosition::NextTo,
                    labels,
                    label_style: None,
                    label_rotation: 0,
                    gridlines,
                    minor_gridlines: false,
                    gridline_styles: [None, None],
                    title: String::new(),
                    title_style: None,
                    title_runs: Vec::new(),
                    title_position: [None; 2],
                    title_overlay: false,
                    title_reference: None,
                    axis_hidden: false,
                    axis_line: None,
                    minor_unit: None,
                    tick_marks: [None; 2],
                    number_format: "0.0%".into(),
                    source_linked: false,
                };
                sheet_mut(&mut d).charts[0].axis_display = display.clone();
                sheet_mut(&mut d).charts[0].edits.axis_display = true;
                formats::save(&mut d, &file).unwrap();
                assert_eq!(sheet(&d).charts[0].axis_display, display);
                assert!(!sheet(&d).charts[0].edits.axis_display);
            }
        }
        let original = sheet(&d).charts[0].clone();
        sheet_mut(&mut d).charts[0].axis_display.labels = false;
        sheet_mut(&mut d).charts[0].edits.axis_display = true;
        formats::save(&mut d, &file).unwrap();
        sheet_mut(&mut d).charts[0] = original;
        sheet_mut(&mut d).charts[0].edits.restore_source = true;
        formats::save(&mut d, &file).unwrap();
        assert!(sheet(&d).charts[0].axis_display.labels);
        let mut recovered: Document =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        recovered.recalculate();
        let recovery = path(&format!("axis-display-recovery-{i}"));
        formats::save(&mut recovered, &recovery).unwrap();
        assert_eq!(
            sheet(&recovered).charts[0].axis_display,
            sheet(&d).charts[0].axis_display
        );
        std::fs::remove_file(file).unwrap();
        std::fs::remove_file(recovery).unwrap();
    }
}

#[test]
fn axis_display_edits_preserve_existing_line_format_and_other_xml_attributes() {
    let file = path("axis-display-xml");
    let mut d = doc("棒");
    formats::save(&mut d, &file).unwrap();
    let part = sheet(&d).charts[0].source_part.clone().unwrap();
    let mut p = Package::read(&file).unwrap();
    let mut xml = p.get(&part).unwrap();
    let axis = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("valAx")
        .unwrap();
    axis.child_mut("majorGridlines")
        .unwrap()
        .set("custom", "grid-preserve");
    axis.child_mut("numFmt")
        .unwrap()
        .set("custom", "format-preserve");
    axis.child_mut("tickLblPos").unwrap().set("val", "high");
    let mut properties = axis.new_child("spPr");
    let mut line = Element::new("a:ln")
        .with(
            "xmlns:a",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
        )
        .with("w", "38100");
    let mut fill = line.new_child("solidFill");
    fill.push(line.new_child("srgbClr").with("val", "833817"));
    line.push(fill);
    line.push(line.new_child("prstDash").with("val", "dash"));
    properties.push(line);
    let position = axis
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(element) if element.local() == "crossAx"))
        .unwrap();
    axis.children.insert(position, Node::Element(properties));
    p.put(&part, &xml);
    p.write(&file).unwrap();
    let mut d = formats::open(&file).unwrap();
    sheet_mut(&mut d).charts[0].edits.axis_display = true;
    formats::save(&mut d, &file).unwrap();
    let xml = Package::read(&file).unwrap().get(&part).unwrap();
    let axis = xml
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("valAx")
        .unwrap();
    assert_eq!(
        axis.child("majorGridlines").unwrap().attr("custom"),
        Some("grid-preserve")
    );
    assert_eq!(
        axis.child("numFmt").unwrap().attr("custom"),
        Some("format-preserve")
    );
    assert_eq!(axis.child("tickLblPos").unwrap().attr("val"), Some("high"));
    assert_eq!(
        axis.elements().map(|n| n.local()).collect::<Vec<_>>(),
        vec![
            "axId",
            "scaling",
            "axPos",
            "majorGridlines",
            "numFmt",
            "tickLblPos",
            "spPr",
            "crossAx",
            "crosses"
        ]
    );
    let d = formats::open(&file).unwrap();
    let s = sheet(&d);
    let page = layout::chart_surface(s, &s.charts[0], &mut TextEngine::default(), 400., 280.);
    assert!(page.draws.iter().any(|draw| matches!(
        draw, Draw::Path { commands, stroke: Some(stroke), .. }
            if stroke.color == [131, 56, 23, 255] && stroke.width == 3. && !stroke.dash.is_empty()
                && matches!(commands.as_slice(), [PathCommand::Move([x, y]), PathCommand::Line([x2, y2])] if x == x2 && y < y2)
    )));
    std::fs::remove_file(file).unwrap();
}

#[test]
fn narrow_numeric_axis_preserves_distinct_general_labels_and_explicit_format() {
    let mut d = doc("棒");
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.scale.minimum = Some(1e8);
    chart.scale.maximum = Some(1e8 + 2.);
    chart.major_unit = Some(1.);
    chart.axis_display.source_linked = false;
    let mut engine = TextEngine::default();
    for (format, expected) in [
        ("General", "1E81.00000001E81.00000002E8"),
        ("0.0E+00", "1.0E+081.0E+081.0E+08"),
    ] {
        sheet_mut(&mut d).charts[0].axis_display.number_format = format.into();
        let s = sheet(&d);
        let page = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
        let labels = |pages: &[layout::Page]| {
            pages
                .iter()
                .flat_map(|page| &page.draws)
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.color == [70, 80, 95] => {
                        Some(glyph.unicode.as_str())
                    }
                    _ => None,
                })
                .collect::<String>()
        };
        assert_eq!(labels(&[page]), expected);
        let printed = layout::pages(&d, &mut engine).unwrap();
        assert_eq!(labels(&printed), expected);
    }
}

#[test]
fn linked_value_axis_preserves_saved_format_after_reopening() {
    let file = path("linked-axis-format");
    let mut document = doc("棒");
    let chart = &mut sheet_mut(&mut document).charts[0];
    chart.axis_display.source_linked = true;
    chart.axis_display.number_format = "0.000".into();
    chart.edits.axis_display = true;
    let mut engine = TextEngine::default();
    for linked_cell in [false, true] {
        if linked_cell {
            sheet_mut(&mut document)
                .ensure_cell(2, 2)
                .style
                .number_format = "0%".into();
        }
        document.recalculate();
        formats::save(&mut document, &file).unwrap();
        document = formats::open(&file).unwrap();
        let data = sheet(&document);
        let chart = &data.charts[0];
        assert!(chart.axis_display.source_linked);
        assert_eq!(chart.axis_display.number_format, "0.000");
        let screen = layout::chart_surface(data, chart, &mut engine, 400., 280.);
        let printed = layout::pages(&document, &mut engine).unwrap();
        for pages in [std::slice::from_ref(&screen), printed.as_slice()] {
            let labels: String = pages
                .iter()
                .flat_map(|page| &page.draws)
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.color == [70, 80, 95] => {
                        Some(glyph.unicode.as_str())
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(labels.contains('%'), linked_cell, "{labels}");
            assert_eq!(labels.contains(".000"), !linked_cell, "{labels}");
        }
    }
    std::fs::remove_file(file).unwrap();
}

#[test]
fn numeric_axis_labels_grids_and_linked_formats_change_shared_rendering() {
    for kind in ["棒", "横棒", "折れ線"] {
        let mut d = doc(kind);
        sheet_mut(&mut d)
            .cells
            .get_mut("B2")
            .unwrap()
            .style
            .number_format = "0%".into();
        d.recalculate();
        for linked in [false, true] {
            sheet_mut(&mut d).charts[0].axis_display.source_linked = linked;
            let s = sheet(&d);
            let mut engine = TextEngine::default();
            let page = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
            let text = page
                .draws
                .iter()
                .filter_map(|d| {
                    if let Draw::Glyph(g) = d {
                        (g.color == [70, 80, 95]).then_some(g.unicode.as_str())
                    } else {
                        None
                    }
                })
                .collect::<String>();
            assert!(!text.is_empty());
            assert_eq!(text.contains('%'), linked);
            assert!(page.draws.iter().any(|d| matches!(
                d,
                Draw::Line {
                    color: [215, 223, 230],
                    ..
                }
            )));
            assert_grid_is_visible(&page, &mut engine);
        }
        sheet_mut(&mut d).charts[0].axis_display.labels = false;
        sheet_mut(&mut d).charts[0].axis_display.gridlines = false;
        let s = sheet(&d);
        let page = layout::chart_surface(s, &s.charts[0], &mut TextEngine::default(), 400., 280.);
        assert!(
            !page
                .draws
                .iter()
                .any(|d| matches!(d,Draw::Glyph(g) if g.color==[70,80,95]))
        );
        assert!(!page.draws.iter().any(|d| matches!(
            d,
            Draw::Line {
                color: [215, 223, 230],
                ..
            }
        )));
    }
}

#[test]
fn fixed_major_units_roundtrip_preserve_attributes_and_restore_automatic() {
    for (i, kind) in ["棒", "横棒", "折れ線"].iter().enumerate() {
        let file = path(&format!("major-unit-{i}"));
        let mut d = doc(kind);
        sheet_mut(&mut d).charts[0].major_unit = Some(0.5);
        formats::save(&mut d, &file).unwrap();
        let part = sheet(&d).charts[0].source_part.clone().unwrap();
        let mut p = Package::read(&file).unwrap();
        let mut xml = p.get(&part).unwrap();
        xml.child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut("valAx")
            .unwrap()
            .child_mut("majorUnit")
            .unwrap()
            .set("custom", "keep");
        p.put(&part, &xml);
        p.write(&file).unwrap();
        let mut d = formats::open(&file).unwrap();
        let before = sheet(&d).charts[0].clone();
        sheet_mut(&mut d).charts[0].major_unit = Some(1.);
        sheet_mut(&mut d).charts[0].edits.major_unit = true;
        for _ in 0..2 {
            formats::save(&mut d, &file).unwrap();
            assert_eq!(sheet(&d).charts[0].major_unit, Some(1.));
        }
        let xml = Package::read(&file).unwrap().get(&part).unwrap();
        assert_eq!(
            xml.child("chart")
                .unwrap()
                .child("plotArea")
                .unwrap()
                .child("valAx")
                .unwrap()
                .child("majorUnit")
                .unwrap()
                .attr("custom"),
            Some("keep")
        );
        let mut recovery: Document =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        recovery.recalculate();
        let other = path(&format!("major-recovery-{i}"));
        formats::save(&mut recovery, &other).unwrap();
        assert_eq!(sheet(&recovery).charts[0].major_unit, Some(1.));
        sheet_mut(&mut d).charts[0].major_unit = None;
        sheet_mut(&mut d).charts[0].edits.major_unit = true;
        formats::save(&mut d, &file).unwrap();
        assert!(sheet(&d).charts[0].major_unit.is_none());
        sheet_mut(&mut d).charts[0] = before;
        sheet_mut(&mut d).charts[0].edits.restore_source = true;
        formats::save(&mut d, &file).unwrap();
        assert_eq!(sheet(&d).charts[0].major_unit, Some(0.5));
        let bytes = std::fs::read(&file).unwrap();
        for unit in [0., -1., f64::NAN] {
            sheet_mut(&mut d).charts[0].major_unit = Some(unit);
            sheet_mut(&mut d).charts[0].edits.major_unit = true;
            assert!(formats::save(&mut d, &file).is_err());
            assert_eq!(std::fs::read(&file).unwrap(), bytes);
        }
        std::fs::remove_file(file).unwrap();
        std::fs::remove_file(other).unwrap();
    }
}

#[test]
fn linked_axis_title_updates_from_another_sheet_and_refreshes_its_cache() {
    let file = path("linked-axis-title");
    let mut d = doc("棒");
    let Content::Sheets(sheets) = &mut d.content else {
        panic!()
    };
    let mut source = Sheet::new("O'Brien 参照");
    source.cells.insert(
        "A1".into(),
        Cell {
            input: "旧題".into(),
            ..Default::default()
        },
    );
    sheets.push(source);
    let chart = &mut sheets[0].charts[0];
    chart.category_labels.title = "旧題".into();
    chart.category_labels.title_reference = Some("'O''Brien 参照'!$A$1".into());
    chart.edits.axis_titles[0] = true;
    chart.title_reference = Some("'O''Brien 参照'!$B$1".into());
    sheets[1].cells.insert(
        "B1".into(),
        Cell {
            input: "過去".into(),
            ..Default::default()
        },
    );
    d.recalculate();
    formats::save(&mut d, &file).unwrap();
    let mut d = formats::open(&file).unwrap();
    let Content::Sheets(sheets) = &mut d.content else {
        panic!()
    };
    sheets[1].cells.get_mut("A1").unwrap().input = "新題".into();
    sheets[1].cells.get_mut("B1").unwrap().input = "現況".into();
    d.recalculate();
    let pages = layout::pages(&d, &mut TextEngine::default()).unwrap();
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "況"))
    );
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "新"))
    );
    assert!(
        !pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "旧"))
    );
    formats::save(&mut d, &file).unwrap();
    let d = formats::open(&file).unwrap();
    let chart = &sheet(&d).charts[0];
    assert_eq!(chart.title, "現況");
    assert_eq!(
        chart.title_reference.as_deref(),
        Some("'O''Brien 参照'!$B$1")
    );
    assert_eq!(chart.category_labels.title, "新題");
    assert_eq!(
        chart.category_labels.title_reference.as_deref(),
        Some("'O''Brien 参照'!$A$1")
    );
    let part = chart.source_part.as_deref().unwrap();
    let mut package = Package::read(&file).unwrap();
    let mut xml = package.get(part).unwrap();
    let root = xml.child_mut("chart").unwrap();
    let set_broken_reference = |parent: &mut Element, formula: &str| {
        parent
            .child_mut("title")
            .unwrap()
            .child_mut("tx")
            .unwrap()
            .child_mut("strRef")
            .unwrap()
            .child_mut("f")
            .unwrap()
            .children = vec![Node::Text(formula.into())];
    };
    set_broken_reference(root, "#REF!");
    set_broken_reference(
        root.child_mut("plotArea")
            .unwrap()
            .child_mut("catAx")
            .unwrap(),
        "'O''Brien 参照'!#REF!",
    );
    package.put(part, &xml);
    package.write(&file).unwrap();
    let d = formats::open(&file).unwrap();
    let pages = layout::pages(&d, &mut TextEngine::default()).unwrap();
    let text: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(text.contains("現況") && text.contains("新題"), "{text}");
    assert!(!text.contains("#REF!"), "{text}");
    std::fs::remove_file(file).unwrap();
}

#[test]
fn linked_axis_title_cache_is_recalculated_during_cross_sheet_structural_edits() {
    use wxele::sheet_edit::{self, Action, Axis};

    let mut d = doc("棒");
    let Content::Sheets(sheets) = &mut d.content else {
        panic!()
    };
    let mut source = Sheet::new("O'Brien 参照");
    source.cells.insert(
        "A1".into(),
        Cell {
            input: "=\"軸\"&ROW()&COLUMN()".into(),
            ..Default::default()
        },
    );
    sheets.push(source);
    let chart = &mut sheets[0].charts[0];
    chart.category_labels.title_reference = Some("'O''Brien 参照'!$A$1".into());
    chart.edits.axis_titles[0] = true;

    for (axis, address, title) in [(Axis::Row, "$A$2", "軸21"), (Axis::Column, "$B$2", "軸22")] {
        sheet_edit::apply(&mut d, 1, axis, Action::Insert, 1, 1).unwrap();
        let labels = &sheet(&d).charts[0].category_labels;
        assert_eq!(
            labels.title_reference.as_deref(),
            Some(format!("'O''Brien 参照'!{address}").as_str())
        );
        assert_eq!(labels.title, title);
    }

    sheet_edit::apply(&mut d, 1, Axis::Column, Action::Delete, 2, 1).unwrap();
    let file = path("structural-linked-axis-title");
    formats::save(&mut d, &file).unwrap();
    let reopened = formats::open(&file).unwrap();
    let chart = &sheet(&reopened).charts[0];
    assert_eq!(
        chart.category_labels.title_reference.as_deref(),
        Some("'O''Brien 参照'!#REF!")
    );
    let xml = Package::read(&file)
        .unwrap()
        .get(chart.source_part.as_deref().unwrap())
        .unwrap();
    let cache = xml
        .child("chart")
        .and_then(|chart| chart.child("plotArea"))
        .and_then(|plot| plot.child("catAx"))
        .and_then(|axis| axis.child("title"))
        .and_then(|title| title.child("tx"))
        .and_then(|tx| tx.child("strRef"))
        .and_then(|reference| reference.child("strCache"))
        .unwrap();
    assert_eq!(cache.child("ptCount").unwrap().attr("val"), Some("0"));
    assert!(cache.child("pt").is_none());
    std::fs::remove_file(file).unwrap();
}

#[test]
fn main_title_uses_manual_position_and_overlays_the_chart_after_save() {
    let file = path("main-title-manual-position");
    let mut d = doc("棒");
    formats::save(&mut d, &file).unwrap();
    let part = sheet(&d).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&file).unwrap();
    let mut xml = package.get(&part).unwrap();
    let title = xml
        .child_mut("chart")
        .and_then(|chart| chart.child_mut("title"))
        .unwrap();
    let mut layout = title.new_child("layout");
    let mut manual = layout.new_child("manualLayout");
    for (name, value) in [
        ("xMode", "edge"),
        ("yMode", "factor"),
        ("x", "0.5"),
        ("y", "0.25"),
    ] {
        manual.push(manual.new_child(name).with("val", value));
    }
    layout.push(manual);
    title.push(layout);
    title.push(title.new_child("overlay").with("val", "1"));
    package.put(&part, &xml);
    package.write(&file).unwrap();
    let mut d = formats::open(&file).unwrap();
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.title = "移動".into();
    chart.edits.title = true;
    formats::save(&mut d, &file).unwrap();
    let d = formats::open(&file).unwrap();
    let sheet = sheet(&d);
    let chart = &sheet.charts[0];
    assert!(chart.title_overlay);
    let mut engine = TextEngine::default();
    let overlay = layout::chart_surface(sheet, chart, &mut engine, 400., 280.);
    let mut regular = chart.clone();
    regular.title_overlay = false;
    let regular = layout::chart_surface(sheet, &regular, &mut engine, 400., 280.);
    for page in [&overlay, &regular] {
        assert!(
            page.draws
                .iter()
                .any(|draw| matches!(draw, Draw::Clip { x, y, .. }
            if (*x - 200.).abs() < 0.01 && (*y - 78.).abs() < 0.01))
        );
        assert!(
            page.draws
                .iter()
                .any(|draw| matches!(draw, Draw::Glyph(g) if g.unicode == "移" && g.x >= 200.))
        );
    }
    assert_ne!(engine.raster(&overlay, 1.).2, engine.raster(&regular, 1.).2);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn main_chart_title_renders_mixed_runs_and_retains_them_after_text_edit() {
    let file = path("main-title-runs");
    let mut d = doc("棒");
    formats::save(&mut d, &file).unwrap();
    let part = sheet(&d).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&file).unwrap();
    let mut xml = package.get(&part).unwrap();
    let paragraph = xml
        .child_mut("chart")
        .and_then(|chart| chart.child_mut("title"))
        .and_then(|title| title.child_mut("tx"))
        .and_then(|tx| tx.child_mut("rich"))
        .and_then(|rich| rich.child_mut("p"))
        .unwrap();
    paragraph.remove("r");
    for (text, size, color) in [("北", "1600", "1D367A"), ("南", "1100", "8B1926")] {
        let mut run = paragraph.new_child("r");
        let mut properties = run.new_child("rPr").with("sz", size);
        let mut fill = properties.new_child("solidFill");
        fill.push(fill.new_child("srgbClr").with("val", color));
        properties.push(fill);
        run.push(properties);
        run.push(run.value_child("t", text));
        paragraph.push(run);
    }
    package.put(&part, &xml);
    package.write(&file).unwrap();

    let assert_print = |d: &Document, text: [&str; 2]| {
        let pages = layout::pages(d, &mut TextEngine::default()).unwrap();
        for (character, size, color) in
            [(text[0], 16., [29, 54, 122]), (text[1], 11., [139, 25, 38])]
        {
            assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
                matches!(draw, Draw::Glyph(glyph)
                    if glyph.unicode == character && glyph.size == size && glyph.color == color)
            }));
        }
    };
    let mut d = formats::open(&file).unwrap();
    assert_print(&d, ["北", "南"]);
    let chart = &mut sheet_mut(&mut d).charts[0];
    assert_eq!(chart.title, "北南");
    chart.title = "東西".into();
    chart.edits.title = true;
    formats::save(&mut d, &file).unwrap();
    let d = formats::open(&file).unwrap();
    assert_eq!(sheet(&d).charts[0].title, "東西");
    assert_print(&d, ["東", "西"]);

    let mut package = Package::read(&file).unwrap();
    let mut xml = package.get(&part).unwrap();
    let rich = xml
        .child_mut("chart")
        .and_then(|chart| chart.child_mut("title"))
        .and_then(|title| title.child_mut("tx"))
        .and_then(|tx| tx.child_mut("rich"))
        .unwrap();
    let first = rich.child_mut("p").unwrap();
    let second_run = first
        .elements()
        .filter(|e| e.local() == "r")
        .nth(1)
        .unwrap()
        .clone();
    first.children.retain(|node| {
        !matches!(node, Node::Element(e) if e.local() == "r" && e.child("t").is_some_and(|t| t.text() == "西"))
    });
    let mut second = first.clone();
    second.children.clear();
    second.push(second.new_child("pPr").with("algn", "ctr"));
    second.push(second_run);
    rich.push(second);
    let mut inline_xml = xml.clone();
    package.put(&part, &xml);
    package.write(&file).unwrap();
    let mut d = formats::open(&file).unwrap();
    assert_eq!(sheet(&d).charts[0].title, "東\n西");
    assert_print(&d, ["東", "西"]);
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.title = "北東\n南".into();
    chart.edits.title = true;
    formats::save(&mut d, &file).unwrap();
    let d = formats::open(&file).unwrap();
    assert_eq!(sheet(&d).charts[0].title, "北東\n南");
    assert_print(&d, ["北", "南"]);
    let mut d = d;
    for (text, sizes) in [("朝\n昼\n夜", &[1600, 1100, 1100][..]), ("夕", &[1600][..])] {
        let chart = &mut sheet_mut(&mut d).charts[0];
        chart.title = text.into();
        chart.edits.title = true;
        formats::save(&mut d, &file).unwrap();
        d = formats::open(&file).unwrap();
        let chart = &sheet(&d).charts[0];
        assert_eq!(chart.title, text);
        assert_eq!(
            chart
                .title_runs
                .iter()
                .filter_map(|run| run.style.size_hundredths)
                .collect::<Vec<_>>(),
            sizes
        );
    }
    let rich = inline_xml
        .child_mut("chart")
        .and_then(|chart| chart.child_mut("title"))
        .and_then(|title| title.child_mut("tx"))
        .and_then(|tx| tx.child_mut("rich"))
        .unwrap();
    let second = rich.elements().filter(|e| e.local() == "p").nth(1).unwrap();
    let run = second.child("r").unwrap().clone();
    rich.children.pop();
    let first = rich.child_mut("p").unwrap();
    first.push(first.new_child("br"));
    first.push(run);
    package.put(&part, &inline_xml);
    package.write(&file).unwrap();
    let mut d = formats::open(&file).unwrap();
    assert_eq!(sheet(&d).charts[0].title, "東\n西");
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.title = "北東\n南\n南端".into();
    chart.edits.title = true;
    formats::save(&mut d, &file).unwrap();
    let d = formats::open(&file).unwrap();
    assert_eq!(sheet(&d).charts[0].title, "北東\n南\n南端");
    assert_print(&d, ["北", "南"]);
    let xml = Package::read(&file).unwrap().get(&part).unwrap();
    let mut breaks = Vec::new();
    xml.all("br", &mut breaks);
    assert_eq!(breaks.len(), 1);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn axis_titles_survive_xlsx_save_and_follow_chart_orientation() {
    for kind in ["棒", "横棒"] {
        let file = path(&format!("axis-titles-{kind}"));
        let mut d = doc(kind);
        formats::save(&mut d, &file).unwrap();
        let part = sheet(&d).charts[0].source_part.clone().unwrap();
        let mut package = Package::read(&file).unwrap();
        let mut xml = package.get(&part).unwrap();
        let plot = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap();
        for (name, text) in [("catAx", "年月"), ("valAx", "売上")] {
            let axis = plot.child_mut(name).unwrap();
            let mut title = axis.new_child("title");
            let mut tx = title.new_child("tx");
            let mut rich = tx.new_child("rich");
            rich.push(Element::new("a:bodyPr"));
            rich.push(Element::new("a:lstStyle"));
            let mut p = Element::new("a:p");
            let mut run = Element::new("a:r");
            let mut properties = Element::new("a:rPr").with("sz", "1400").with("b", "1");
            let mut fill = Element::new("a:solidFill");
            fill.push(Element::new("a:srgbClr").with("val", "1D367A"));
            properties.push(fill);
            run.push(properties);
            let (first, second) = text.split_at('年'.len_utf8());
            run.push(Element::value("a:t", first));
            p.push(run);
            let mut run = Element::new("a:r");
            let mut properties = Element::new("a:rPr").with("sz", "1100").with("i", "1");
            let mut fill = Element::new("a:solidFill");
            fill.push(Element::new("a:srgbClr").with("val", "8B1926"));
            properties.push(fill);
            run.push(properties);
            run.push(Element::value("a:t", second));
            p.push(run);
            rich.push(p);
            tx.push(rich);
            title.push(tx);
            let position = axis
                .children
                .iter()
                .position(|node| {
                    matches!(node,
                        Node::Element(element) if matches!(element.local(), "numFmt" | "tickLblPos")
                    )
                })
                .unwrap();
            axis.children.insert(position, Node::Element(title));
        }
        package.put(&part, &xml);
        package.write(&file).unwrap();
        let mut d = formats::open(&file).unwrap();
        formats::save(&mut d, &file).unwrap();
        let d = formats::open(&file).unwrap();
        let s = sheet(&d);
        let chart = &s.charts[0];
        assert_eq!(chart.category_labels.title, "年月");
        assert_eq!(chart.axis_display.title, "売上");
        let page = layout::chart_surface(s, chart, &mut TextEngine::default(), 400., 280.);
        for (text, vertical) in [("年", kind == "横棒"), ("売", kind == "棒")] {
            assert!(
                page.draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::Glyph(glyph)
                if glyph.unicode == text && glyph.size == 14. && glyph.color == [29, 54, 122]
                    && if vertical { glyph.rotation == -90. && glyph.x < 27. }
                    else { glyph.rotation == 0. && glyph.y > 250. }))
            );
        }
        for text in ["月", "上"] {
            assert!(
                page.draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::Glyph(glyph)
                if glyph.unicode == text && glyph.size == 11. && glyph.color == [139, 25, 38]))
            );
        }
        let mut package = Package::read(&file).unwrap();
        let mut xml = package.get(&part).unwrap();
        let plot = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap();
        for name in ["catAx", "valAx"] {
            let title = plot.child_mut(name).unwrap().child_mut("title").unwrap();
            let mut layout = title.new_child("layout");
            let mut manual = layout.new_child("manualLayout");
            for (name, value) in [
                ("xMode", "edge"),
                ("yMode", "factor"),
                ("x", "0.25"),
                ("y", "-0.2"),
            ] {
                manual.push(manual.new_child(name).with("val", value));
            }
            layout.push(manual);
            title.push(layout);
        }
        package.put(&part, &xml);
        package.write(&file).unwrap();
        let mut d = formats::open(&file).unwrap();
        formats::save(&mut d, &file).unwrap();
        let d = formats::open(&file).unwrap();
        let s = sheet(&d);
        let page = layout::chart_surface(s, &s.charts[0], &mut TextEngine::default(), 400., 280.);
        for (text, vertical) in [("年", kind == "横棒"), ("売", kind == "棒")] {
            assert!(
                page.draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::Glyph(glyph)
                if glyph.unicode == text && (100. ..125.).contains(&glyph.x)
                    && if vertical { glyph.rotation == -90. && glyph.y < 130. }
                    else { glyph.rotation == 0. && (190. ..235.).contains(&glyph.y) }))
            );
        }
        let mut package = Package::read(&file).unwrap();
        let mut xml = package.get(&part).unwrap();
        let plot = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap();
        for name in ["catAx", "valAx"] {
            let title = plot.child_mut(name).unwrap().child_mut("title").unwrap();
            let manual = title
                .child_mut("layout")
                .unwrap()
                .child_mut("manualLayout")
                .unwrap();
            for size in ["w", "h"] {
                manual.push(manual.new_child(size).with("val", "0.01"));
            }
            title.push(title.new_child("overlay").with("val", "1"));
        }
        package.put(&part, &xml);
        package.write(&file).unwrap();
        let mut d = formats::open(&file).unwrap();
        formats::save(&mut d, &file).unwrap();
        let d = formats::open(&file).unwrap();
        let s = sheet(&d);
        let chart = &s.charts[0];
        assert!(chart.category_labels.title_overlay && chart.axis_display.title_overlay);
        let mut engine = TextEngine::default();
        let overlay = layout::chart_surface(s, chart, &mut engine, 400., 280.);
        let mut chart = chart.clone();
        chart.category_labels.title.clear();
        chart.axis_display.title.clear();
        let untitled = layout::chart_surface(s, &chart, &mut engine, 400., 280.);
        let bars = |page: &layout::Page| {
            page.draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Rect { x, y, w, h, color } if *color != [248, 250, 252] => {
                        Some([*x, *y, *w, *h])
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert!(!bars(&untitled).is_empty());
        assert_eq!(bars(&overlay), bars(&untitled));
        for text in ["年", "月", "売", "上"] {
            assert!(
                overlay
                    .draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == text))
            );
        }
        let mut d = d;
        let chart = &mut sheet_mut(&mut d).charts[0];
        chart.category_labels.title = "年度別".into();
        chart.category_labels.title_runs[1].range.end = "年度別".len();
        chart.edits.axis_titles[0] = true;
        formats::save(&mut d, &file).unwrap();
        let d = formats::open(&file).unwrap();
        let chart = &sheet(&d).charts[0];
        assert_eq!(chart.category_labels.title, "年度別");
        assert_eq!(chart.axis_display.title, "売上");
        assert!(chart.category_labels.title_overlay);
        assert_eq!(
            chart.category_labels.title_position[0].unwrap().millionths,
            250_000
        );
        assert_eq!(
            chart.category_labels.title_runs[0].style.size_hundredths,
            Some(1400)
        );
        assert_eq!(
            chart.category_labels.title_runs[1].style.size_hundredths,
            Some(1100)
        );
        assert_eq!(
            &chart.category_labels.title[chart.category_labels.title_runs[1].range.clone()],
            "度別"
        );
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn deleted_chart_axes_hide_lines_and_ticks_but_keep_gridlines() {
    let file = path("deleted-chart-axes");
    let mut d = doc("棒");
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.axis_display.tick_marks = [Some(AxisTickMark::Outside), None];
    chart.category_labels.major_tick = Some(AxisTickMark::Outside);
    chart.edits.axis_display = true;
    chart.edits.category_labels = true;
    formats::save(&mut d, &file).unwrap();
    let part = sheet(&d).charts[0].source_part.clone().unwrap();
    let mut package = Package::read(&file).unwrap();
    let mut xml = package.get(&part).unwrap();
    let plot = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    for name in ["catAx", "valAx"] {
        let axis = plot.child_mut(name).unwrap();
        let position = axis
            .children
            .iter()
            .position(|node| matches!(node, Node::Element(element) if element.local() == "axPos"))
            .unwrap();
        axis.children
            .insert(position, Node::Element(axis.new_child("delete")));
    }
    package.put(&part, &xml);
    package.write(&file).unwrap();
    let mut d = formats::open(&file).unwrap();
    formats::save(&mut d, &file).unwrap();
    let mut d = formats::open(&file).unwrap();
    let s = sheet(&d);
    assert!(s.charts[0].axis_display.axis_hidden && s.charts[0].category_labels.axis_hidden);
    assert!(s.charts[0].axis_display.labels && s.charts[0].category_labels.visible);
    let page = layout::chart_surface(s, &s.charts[0], &mut TextEngine::default(), 400., 280.);
    assert!(!page.draws.iter().any(|draw| matches!(
        draw,
        Draw::Line {
            color: [150, 165, 175],
            ..
        }
    )));
    assert!(page.draws.iter().any(|draw| matches!(
        draw,
        Draw::Line {
            color: [215, 223, 230],
            ..
        }
    )));
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.axis_display.axis_hidden = false;
    chart.category_labels.axis_hidden = false;
    chart.edits.axis_display = true;
    chart.edits.category_labels = true;
    formats::save(&mut d, &file).unwrap();
    let d = formats::open(&file).unwrap();
    let chart = &sheet(&d).charts[0];
    assert!(!chart.axis_display.axis_hidden && !chart.category_labels.axis_hidden);
    assert!(chart.axis_display.labels && chart.category_labels.visible);
    assert_eq!(
        chart.axis_display.tick_marks[0],
        Some(AxisTickMark::Outside)
    );
    assert_eq!(
        chart.category_labels.major_tick,
        Some(AxisTickMark::Outside)
    );
    std::fs::remove_file(file).unwrap();
}

#[test]
fn category_axis_line_format_renders_in_both_chart_orientations() {
    for kind in ["棒", "横棒"] {
        let file = path(&format!("category-axis-line-{kind}"));
        let mut d = doc(kind);
        formats::save(&mut d, &file).unwrap();
        let part = sheet(&d).charts[0].source_part.clone().unwrap();
        let mut package = Package::read(&file).unwrap();
        let mut xml = package.get(&part).unwrap();
        let axis = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut("catAx")
            .unwrap();
        let mut properties = axis.new_child("spPr");
        let mut line = Element::new("a:ln")
            .with(
                "xmlns:a",
                "http://schemas.openxmlformats.org/drawingml/2006/main",
            )
            .with("w", "25400");
        let mut fill = line.new_child("solidFill");
        let mut color = line.new_child("srgbClr").with("val", "1D367A");
        color.push(line.new_child("alpha").with("val", "50000"));
        fill.push(color);
        line.push(fill);
        line.push(line.new_child("prstDash").with("val", "dash"));
        properties.push(line);
        let position = axis
            .children
            .iter()
            .position(|node| matches!(node, Node::Element(element) if element.local() == "crossAx"))
            .unwrap();
        axis.children.insert(position, Node::Element(properties));
        package.put(&part, &xml);
        package.write(&file).unwrap();

        let mut d = formats::open(&file).unwrap();
        let chart = &mut sheet_mut(&mut d).charts[0];
        chart.category_labels.position = AxisLabelPosition::High;
        chart.edits.category_labels = true;
        formats::save(&mut d, &file).unwrap();
        let d = formats::open(&file).unwrap();
        let s = sheet(&d);
        let page = layout::chart_surface(s, &s.charts[0], &mut TextEngine::default(), 400., 280.);
        assert!(page.draws.iter().any(|draw| matches!(
            draw, Draw::Path { commands, stroke: Some(stroke), .. }
                if stroke.color == [29, 54, 122, 128] && stroke.width == 2. && !stroke.dash.is_empty()
                    && matches!(commands.as_slice(), [PathCommand::Move([x, y]), PathCommand::Line([x2, y2])]
                        if (kind == "横棒" && x == x2 && y < y2) || (kind == "棒" && y == y2 && x < x2))
        )));
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn styled_numeric_gridlines_render_and_survive_xlsx_round_trip() {
    let file = path("styled-gridlines");
    let mut d = doc("棒");
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.axis_display.minor_gridlines = true;
    chart.axis_display.gridline_styles = [
        Some(ChartGridline {
            color: Some([13, 47, 189, 128]),
            outline: ChartMarkerOutline {
                width_emu: Some(25_400),
                preset_dash: Some("dash".into()),
                custom_dash: None,
            },
        }),
        Some(ChartGridline {
            color: Some([0; 4]),
            outline: Default::default(),
        }),
    ];
    chart.edits.axis_display = true;
    formats::save(&mut d, &file).unwrap();
    let mut reopened = formats::open(&file).unwrap();
    let part = sheet(&reopened).charts[0].source_part.clone().unwrap();
    let read_axis = || {
        Package::read(&file)
            .unwrap()
            .get(&part)
            .unwrap()
            .child("chart")
            .unwrap()
            .child("plotArea")
            .unwrap()
            .child("valAx")
            .unwrap()
            .clone()
    };
    let original = read_axis();
    let worksheet = sheet(&reopened);
    let page = layout::chart_surface(
        worksheet,
        &worksheet.charts[0],
        &mut TextEngine::default(),
        400.,
        280.,
    );
    assert!(page.draws.iter().any(
        |draw| matches!(draw, Draw::Path { stroke: Some(stroke), .. }
        if stroke.color == [13, 47, 189, 128] && stroke.width == 2. && !stroke.dash.is_empty())
    ));
    assert!(!page.draws.iter().any(|draw| matches!(
        draw,
        Draw::Line {
            color: [231, 236, 241],
            ..
        }
    )));
    let chart = &mut sheet_mut(&mut reopened).charts[0];
    let styles = chart.axis_display.gridline_styles.clone();
    chart.axis_display.gridlines = false;
    chart.axis_display.minor_gridlines = false;
    chart.edits.axis_display = true;
    formats::save(&mut reopened, &file).unwrap();
    let hidden = read_axis();
    assert!(hidden.child("majorGridlines").is_none());
    assert!(hidden.child("minorGridlines").is_none());
    let mut reopened = formats::open(&file).unwrap();
    let chart = &mut sheet_mut(&mut reopened).charts[0];
    assert_eq!(chart.axis_display.gridline_styles, styles);
    chart.axis_display.gridlines = true;
    chart.axis_display.minor_gridlines = true;
    chart.edits.axis_display = true;
    formats::save(&mut reopened, &file).unwrap();
    let restored = read_axis();
    for name in ["majorGridlines", "minorGridlines"] {
        assert_eq!(
            restored.child(name).unwrap().bytes(),
            original.child(name).unwrap().bytes()
        );
    }
    std::fs::remove_file(file).unwrap();
}

#[test]
fn minor_gridlines_follow_explicit_intervals_and_survive_xlsx_save() {
    for kind in ["棒", "横棒"] {
        let file = path(&format!("minor-grid-{kind}"));
        let mut d = doc(kind);
        let chart = &mut sheet_mut(&mut d).charts[0];
        chart.scale = ChartScale {
            minimum: Some(0.),
            maximum: Some(10.),
            log_base: None,
        };
        chart.major_unit = Some(2.);
        chart.axis_display.minor_gridlines = true;
        chart.axis_display.minor_unit = Some("0.50".into());
        chart.edits.axis_display = true;
        formats::save(&mut d, &file).unwrap();
        let mut d = formats::open(&file).unwrap();
        let count = |doc: &Document| {
            let sheet = sheet(doc);
            let page = layout::chart_surface(
                sheet,
                &sheet.charts[0],
                &mut TextEngine::default(),
                400.,
                280.,
            );
            page.draws
                .iter()
                .filter(|draw| {
                    matches!(
                        draw,
                        Draw::Line {
                            color: [231, 236, 241],
                            ..
                        }
                    )
                })
                .count()
        };
        assert_eq!(
            sheet(&d).charts[0].axis_display.minor_unit.as_deref(),
            Some("0.50")
        );
        assert_eq!(count(&d), 15);
        let chart = &mut sheet_mut(&mut d).charts[0];
        chart.axis_display.minor_gridlines = false;
        chart.edits.axis_display = true;
        formats::save(&mut d, &file).unwrap();
        let d = formats::open(&file).unwrap();
        assert_eq!(count(&d), 0);
        assert_eq!(
            sheet(&d).charts[0].axis_display.minor_unit.as_deref(),
            Some("0.50")
        );
        let mut d = d;
        let chart = &mut sheet_mut(&mut d).charts[0];
        chart.axis_display.minor_gridlines = true;
        chart.axis_display.minor_unit = None;
        chart.edits.axis_display = true;
        formats::save(&mut d, &file).unwrap();
        let d = formats::open(&file).unwrap();
        assert!(sheet(&d).charts[0].axis_display.minor_unit.is_none());
        assert_eq!(count(&d), 20);
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn numeric_tick_marks_follow_axis_side_and_roundtrip() {
    for (kind, vertical) in [("棒", true), ("横棒", false)] {
        let file = path(&format!("axis-tick-{kind}"));
        let mut d = doc(kind);
        let chart = &mut sheet_mut(&mut d).charts[0];
        chart.scale = ChartScale {
            minimum: Some(0.),
            maximum: Some(10.),
            log_base: None,
        };
        chart.major_unit = Some(2.);
        chart.axis_display.minor_unit = Some("0.5".into());
        chart.axis_display.tick_marks = [Some(AxisTickMark::Inside), Some(AxisTickMark::Cross)];
        chart.edits.axis_display = true;
        formats::save(&mut d, &file).unwrap();
        let d = formats::open(&file).unwrap();
        let sheet = sheet(&d);
        let chart = &sheet.charts[0];
        assert_eq!(
            chart.axis_display.tick_marks,
            [Some(AxisTickMark::Inside), Some(AxisTickMark::Cross)]
        );
        let page = layout::chart_surface(sheet, chart, &mut TextEngine::default(), 400., 280.);
        let marks: Vec<_> = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Line {
                    x,
                    y,
                    x2,
                    y2,
                    width,
                    color: [150, 165, 175],
                } if *width == 0.65 => Some(if vertical { (*x, *x2) } else { (*y, *y2) }),
                _ => None,
            })
            .collect();
        let (minor, major) = marks
            .into_iter()
            .partition::<Vec<_>, _>(|(start, end)| ((end - start).abs() - 3.).abs() < 0.01);
        assert_eq!(minor.len(), 15);
        assert_eq!(major.len(), 6);
        let axis = major[0].0;
        let inward = if vertical { 1. } else { -1. };
        assert!(
            major.iter().all(|(start, end)| (*start - axis).abs() < 0.01
                && (end - start - 5. * inward).abs() < 0.01)
        );
        assert!(
            minor
                .iter()
                .all(|(start, end)| ((start + end) / 2. - axis).abs() < 0.01)
        );
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn logarithmic_minor_gridlines_render_at_log_positions_after_save() {
    let file = path("minor-grid-log");
    let mut d = doc("棒");
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.scale = ChartScale {
        minimum: Some(1.),
        maximum: Some(10.),
        log_base: Some(10.),
    };
    chart.axis_display.minor_gridlines = true;
    chart.edits.axis_display = true;
    formats::save(&mut d, &file).unwrap();
    let d = formats::open(&file).unwrap();
    let sheet = sheet(&d);
    let mut engine = TextEngine::default();
    let page = layout::chart_surface(sheet, &sheet.charts[0], &mut engine, 400., 280.);
    let positions = |page: &layout::Page| {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Line {
                    y,
                    color: [231, 236, 241],
                    ..
                } => Some(*y),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let ys = positions(&page);
    assert_eq!(ys.len(), 8);
    let ratio = (ys[0] - ys[1]) / (ys[1] - ys[2]);
    assert!((ratio - (3_f32 / 2.).ln() / (4_f32 / 3.).ln()).abs() < 0.001);
    let printed = layout::pages(&d, &mut engine).unwrap();
    assert!(printed.iter().any(|page| positions(page).len() == 8));
    let mut d = d;
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.scale = ChartScale {
        minimum: Some(899.5),
        maximum: Some(910.5),
        log_base: Some(1000.),
    };
    chart.edits.scale = true;
    formats::save(&mut d, &file).unwrap();
    let d = formats::open(&file).unwrap();
    let printed = layout::pages(&d, &mut engine).unwrap();
    assert!(printed.iter().any(|page| positions(page).len() == 11));
    let mut d = d;
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.scale = ChartScale {
        minimum: Some(1.),
        maximum: Some(1e51),
        log_base: Some(10.),
    };
    chart.major_unit = Some(1.);
    chart.axis_display.minor_unit = Some("0.01".into());
    chart.edits.scale = true;
    chart.edits.major_unit = true;
    chart.edits.axis_display = true;
    formats::save(&mut d, &file).unwrap();
    let d = formats::open(&file).unwrap();
    let sheet = match &d.content {
        Content::Sheets(sheets) => &sheets[0],
        _ => unreachable!(),
    };
    let surface = layout::chart_surface(sheet, &sheet.charts[0], &mut engine, 400., 280.);
    let count = positions(&surface).len();
    assert!(count > 100 && count <= 256);
    assert!(
        layout::pages(&d, &mut engine)
            .unwrap()
            .iter()
            .any(|page| positions(page).len() == count)
    );
    let mut d = d;
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.axis_display.gridline_styles[1] = Some(ChartGridline {
        color: Some([31, 62, 93, 128]),
        outline: ChartMarkerOutline {
            width_emu: Some(25_400),
            preset_dash: Some("dash".into()),
            custom_dash: None,
        },
    });
    chart.edits.axis_display = true;
    formats::save(&mut d, &file).unwrap();
    let d = formats::open(&file).unwrap();
    let styled_count = |page: &layout::Page| {
        page.draws
            .iter()
            .filter(|draw| {
                matches!(
                    draw, Draw::Path { stroke: Some(stroke), .. }
                        if stroke.color == [31, 62, 93, 128]
                            && (stroke.width - 2.).abs() < 0.001 && !stroke.dash.is_empty()
                )
            })
            .count()
    };
    let worksheet = match &d.content {
        Content::Sheets(sheets) => &sheets[0],
        _ => unreachable!(),
    };
    let surface = layout::chart_surface(worksheet, &worksheet.charts[0], &mut engine, 400., 280.);
    assert_eq!(styled_count(&surface), count);
    assert!(
        layout::pages(&d, &mut engine)
            .unwrap()
            .iter()
            .any(|page| styled_count(page) == count)
    );
    std::fs::remove_file(file).unwrap();
}

#[test]
fn fixed_major_units_change_grid_density_in_shared_rendering() {
    let mut d = doc("横棒");
    sheet_mut(&mut d).charts[0].scale = ChartScale {
        minimum: Some(0.),
        maximum: Some(10.),
        log_base: None,
    };
    for (unit, count) in [(Some(1.), 10), (Some(2.), 5), (Some(5.), 2)] {
        sheet_mut(&mut d).charts[0].major_unit = unit;
        let s = sheet(&d);
        let mut engine = TextEngine::default();
        let page = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
        assert_eq!(
            page.draws
                .iter()
                .filter(|d| matches!(
                    d,
                    Draw::Line {
                        color: [215, 223, 230],
                        ..
                    }
                ))
                .count(),
            count
        );
        assert_grid_is_visible(&page, &mut engine);
    }
}

#[test]
fn numeric_label_positions_roundtrip_recover_and_restore_the_original_xml() {
    for (i, kind) in ["棒", "横棒", "折れ線"].iter().enumerate() {
        let file = path(&format!("label-position-{i}"));
        let mut d = doc(kind);
        for position in [
            AxisLabelPosition::Low,
            AxisLabelPosition::High,
            AxisLabelPosition::NextTo,
        ] {
            sheet_mut(&mut d).charts[0].axis_display.position = position;
            sheet_mut(&mut d).charts[0].edits.axis_display = true;
            formats::save(&mut d, &file).unwrap();
            assert_eq!(sheet(&d).charts[0].axis_display.position, position);
            sheet_mut(&mut d).charts[0].axis_display.labels = false;
            sheet_mut(&mut d).charts[0].edits.axis_display = true;
            formats::save(&mut d, &file).unwrap();
            assert!(!sheet(&d).charts[0].axis_display.labels);
            assert_eq!(sheet(&d).charts[0].axis_display.position, position);
            sheet_mut(&mut d).charts[0].axis_display.labels = true;
            sheet_mut(&mut d).charts[0].edits.axis_display = true;
            formats::save(&mut d, &file).unwrap();
            assert_eq!(sheet(&d).charts[0].axis_display.position, position);
        }
        let original = sheet(&d).charts[0].clone();
        sheet_mut(&mut d).charts[0].axis_display.position = AxisLabelPosition::High;
        sheet_mut(&mut d).charts[0].edits.axis_display = true;
        formats::save(&mut d, &file).unwrap();
        let mut recovered: Document =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        recovered.recalculate();
        let other = path(&format!("label-position-recovery-{i}"));
        formats::save(&mut recovered, &other).unwrap();
        assert_eq!(
            sheet(&recovered).charts[0].axis_display.position,
            AxisLabelPosition::High
        );
        let mut old = serde_json::to_value(&sheet(&d).charts[0]).unwrap();
        old["axis_display"]
            .as_object_mut()
            .unwrap()
            .remove("position");
        assert_eq!(
            serde_json::from_value::<Chart>(old)
                .unwrap()
                .axis_display
                .position,
            AxisLabelPosition::NextTo
        );
        sheet_mut(&mut d).charts[0] = original;
        sheet_mut(&mut d).charts[0].edits.restore_source = true;
        formats::save(&mut d, &file).unwrap();
        assert_eq!(
            sheet(&d).charts[0].axis_display.position,
            AxisLabelPosition::NextTo
        );
        std::fs::remove_file(file).unwrap();
        std::fs::remove_file(other).unwrap();
    }
}

#[test]
fn label_positions_choose_the_requested_plot_side_even_when_categories_reverse() {
    for kind in ["棒", "横棒", "折れ線"] {
        let mut d = doc(kind);
        for position in [
            AxisLabelPosition::Low,
            AxisLabelPosition::High,
            AxisLabelPosition::NextTo,
        ] {
            for reversed in [false, true] {
                let high = match position {
                    AxisLabelPosition::Low => false,
                    AxisLabelPosition::High => true,
                    AxisLabelPosition::NextTo => reversed,
                };
                sheet_mut(&mut d).charts[0].axis_display.position = position;
                sheet_mut(&mut d).charts[0].axes.category_reversed = reversed;
                let s = sheet(&d);
                let mut engine = TextEngine::default();
                let page = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
                let axis = page
                    .draws
                    .iter()
                    .find_map(|d| {
                        if let Draw::Line {
                            x,
                            y,
                            x2,
                            y2,
                            color,
                            ..
                        } = d
                        {
                            (*color == [150, 165, 175]).then_some([*x, *y, *x2, *y2])
                        } else {
                            None
                        }
                    })
                    .unwrap();
                let labels = page
                    .draws
                    .iter()
                    .filter_map(|d| {
                        if let Draw::Glyph(g) = d {
                            (g.color == [70, 80, 95]).then_some(g)
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>();
                assert!(!labels.is_empty());
                for g in labels {
                    if kind == "横棒" {
                        assert!(if high { g.y < axis[1] } else { g.y > axis[3] });
                    } else {
                        assert!(if high { g.x > axis[2] } else { g.x < axis[0] });
                    }
                    assert!(g.x >= 0. && g.x < 400. && g.y >= 0. && g.y < 280.);
                }
                let (_, _, rgba) = engine.raster(&page, 1.);
                let mut without = page.clone();
                without
                    .draws
                    .retain(|d| !matches!(d,Draw::Glyph(g) if g.color==[70,80,95]));
                assert_ne!(
                    rgba,
                    engine.raster(&without, 1.).2,
                    "{kind} {position:?} reversed={reversed}"
                );
            }
        }
    }
}

#[test]
fn crossing_modes_roundtrip_and_recovery_restore_the_saved_definition() {
    for (i, kind) in ["棒", "横棒", "折れ線"].iter().enumerate() {
        let file = path(&format!("crossing-{i}"));
        let mut d = doc(kind);
        formats::save(&mut d, &file).unwrap();
        let before = sheet(&d).charts[0].clone();
        for crossing in [
            ChartCrossing::Minimum,
            ChartCrossing::Maximum,
            ChartCrossing::Value(2.5),
            ChartCrossing::AutoZero,
        ] {
            sheet_mut(&mut d).charts[0].category_crossing = crossing;
            sheet_mut(&mut d).charts[0].edits.crossing = true;
            formats::save(&mut d, &file).unwrap();
            assert_eq!(sheet(&d).charts[0].category_crossing, crossing);
            let part = sheet(&d).charts[0].source_part.clone().unwrap();
            let xml = Package::read(&file).unwrap().get(&part).unwrap();
            let axis = xml
                .child("chart")
                .unwrap()
                .child("plotArea")
                .unwrap()
                .child("valAx")
                .unwrap();
            assert_ne!(
                axis.child("crosses").is_some(),
                axis.child("crossesAt").is_some()
            );
        }
        sheet_mut(&mut d).charts[0].category_crossing = ChartCrossing::Value(3.);
        sheet_mut(&mut d).charts[0].edits.crossing = true;
        let mut recovered: Document =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        recovered.recalculate();
        let other = path(&format!("crossing-recovery-{i}"));
        formats::save(&mut recovered, &other).unwrap();
        assert_eq!(
            sheet(&recovered).charts[0].category_crossing,
            ChartCrossing::Value(3.)
        );
        formats::save(&mut d, &file).unwrap();
        sheet_mut(&mut d).charts[0] = before;
        sheet_mut(&mut d).charts[0].edits.restore_source = true;
        formats::save(&mut d, &file).unwrap();
        assert_eq!(
            sheet(&d).charts[0].category_crossing,
            ChartCrossing::AutoZero
        );
        std::fs::remove_file(file).unwrap();
        std::fs::remove_file(other).unwrap();
    }
}

#[test]
fn crossing_axis_lines_move_without_changing_the_bar_values_or_extents() {
    for kind in ["棒", "横棒"] {
        let mut d = doc(kind);
        sheet_mut(&mut d).charts[0].scale = ChartScale {
            minimum: Some(0.),
            maximum: Some(10.),
            log_base: None,
        };
        for reversed in [false, true] {
            sheet_mut(&mut d).charts[0].axes.value_reversed = reversed;
            let mut positions = vec![];
            let mut original_bars = None;
            for crossing in [
                ChartCrossing::Minimum,
                ChartCrossing::Value(5.),
                ChartCrossing::Maximum,
            ] {
                sheet_mut(&mut d).charts[0].category_crossing = crossing;
                let s = sheet(&d);
                let mut engine = TextEngine::default();
                let page = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
                let axis = page
                    .draws
                    .iter()
                    .find_map(|d| {
                        if let Draw::Line { x, y, color, .. } = d {
                            (*color == [150, 165, 175]).then_some(if kind == "横棒" {
                                *x
                            } else {
                                *y
                            })
                        } else {
                            None
                        }
                    })
                    .unwrap();
                positions.push(axis);
                let bars = page
                    .draws
                    .iter()
                    .filter_map(|d| {
                        if let Draw::Rect { x, y, w, h, color } = d {
                            (*color == [20, 130, 120]).then_some([*x, *y, *w, *h])
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>();
                if let Some(before) = &original_bars {
                    assert_eq!(&bars, before);
                } else {
                    original_bars = Some(bars);
                }
                let (_, _, rgba) = engine.raster(&page, 1.);
                assert!(!rgba.is_empty());
            }
            assert!((positions[1] - (positions[0] + positions[2]) / 2.).abs() < 0.001);
            assert_eq!(
                positions[0] < positions[2],
                if kind == "横棒" {
                    !reversed
                } else {
                    reversed
                }
            );
        }
    }
}

#[test]
fn invalid_crossing_values_cannot_overwrite_the_original_workbook() {
    let file = path("crossing-invalid");
    let mut d = doc("棒");
    formats::save(&mut d, &file).unwrap();
    let bytes = std::fs::read(&file).unwrap();
    sheet_mut(&mut d).charts[0].category_crossing = ChartCrossing::Value(f64::NAN);
    sheet_mut(&mut d).charts[0].edits.crossing = true;
    assert!(formats::save(&mut d, &file).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn category_labels_roundtrip_hidden_positions_and_preserve_axis_metadata() {
    for (i, kind) in ["棒", "横棒", "折れ線"].iter().enumerate() {
        let file = path(&format!("category-labels-{i}"));
        let mut d = doc(kind);
        formats::save(&mut d, &file).unwrap();
        let part = sheet(&d).charts[0].source_part.clone().unwrap();
        let mut p = Package::read(&file).unwrap();
        let mut xml = p.get(&part).unwrap();
        let axis = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut("catAx")
            .unwrap();
        axis.set("custom", "keep");
        let index = axis
            .children
            .iter()
            .position(|n| matches!(n,Node::Element(e) if e.local()=="tickLblPos"))
            .unwrap();
        axis.children.insert(
            index,
            Node::Element(
                Element::new("c:numFmt")
                    .with("formatCode", "0.0")
                    .with("custom", "category-format"),
            ),
        );
        p.put(&part, &xml);
        p.write(&file).unwrap();
        let mut d = formats::open(&file).unwrap();
        let before = sheet(&d).charts[0].clone();
        for position in [
            AxisLabelPosition::NextTo,
            AxisLabelPosition::Low,
            AxisLabelPosition::High,
        ] {
            for visible in [false, true] {
                let labels = CategoryLabels {
                    visible,
                    position,
                    ..Default::default()
                };
                sheet_mut(&mut d).charts[0].category_labels = labels.clone();
                sheet_mut(&mut d).charts[0].edits.category_labels = true;
                formats::save(&mut d, &file).unwrap();
                assert_eq!(sheet(&d).charts[0].category_labels, labels);
                let xml = Package::read(&file).unwrap().get(&part).unwrap();
                let axis = xml
                    .child("chart")
                    .unwrap()
                    .child("plotArea")
                    .unwrap()
                    .child("catAx")
                    .unwrap();
                assert_eq!(axis.attr("custom"), Some("keep"));
                assert_eq!(
                    axis.child("numFmt").unwrap().attr("custom"),
                    Some("category-format")
                );
            }
        }
        let mut recovered: Document =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        recovered.recalculate();
        let other = path(&format!("category-recovery-{i}"));
        formats::save(&mut recovered, &other).unwrap();
        assert_eq!(
            sheet(&recovered).charts[0].category_labels,
            sheet(&d).charts[0].category_labels
        );
        let mut old = serde_json::to_value(&sheet(&d).charts[0]).unwrap();
        old.as_object_mut().unwrap().remove("category_labels");
        assert_eq!(
            serde_json::from_value::<Chart>(old)
                .unwrap()
                .category_labels,
            CategoryLabels::default()
        );
        sheet_mut(&mut d).charts[0] = before;
        sheet_mut(&mut d).charts[0].edits.restore_source = true;
        formats::save(&mut d, &file).unwrap();
        assert_eq!(
            sheet(&d).charts[0].category_labels,
            CategoryLabels::default()
        );
        std::fs::remove_file(file).unwrap();
        std::fs::remove_file(other).unwrap();
    }
}

#[test]
fn category_label_intervals_roundtrip_and_control_the_rendered_labels() {
    for kind in ["棒", "横棒", "折れ線"] {
        let file = path(&format!("category-interval-{kind}"));
        let mut d = doc(kind);
        let mut engine = TextEngine::default();
        let mut counts = Vec::new();
        let count_labels = |page: &layout::Page| {
            page.draws
                .iter()
                .filter(|d| matches!(d, Draw::Glyph(g) if g.color == [55, 65, 80]))
                .count()
        };
        for interval in [Some(1), Some(2), Some(5), None] {
            let chart = &mut sheet_mut(&mut d).charts[0];
            chart.category_labels.interval = interval.and_then(std::num::NonZeroU32::new);
            chart.edits.category_labels = true;
            formats::save(&mut d, &file).unwrap();
            d = formats::open(&file).unwrap();
            let s = sheet(&d);
            assert_eq!(
                s.charts[0].category_labels.interval.map(|n| n.get()),
                interval
            );
            let page = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
            let count = count_labels(&page);
            let print_pages = layout::pages(&d, &mut engine).unwrap();
            assert_eq!(print_pages.iter().map(count_labels).sum::<usize>(), count);
            counts.push(count);
        }
        assert!(counts[2] > 0);
        assert_eq!(counts[0], counts[2] * 4);
        assert_eq!(counts[1], counts[2] * 2);
        assert_eq!(counts[3], counts[0]);
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn category_major_ticks_roundtrip_and_follow_their_own_interval() {
    for kind in ["棒", "横棒", "折れ線"] {
        let file = path(&format!("category-ticks-{kind}"));
        let mut d = doc(kind);
        let mut engine = TextEngine::default();
        for (between, interval, expected_count) in
            [(false, Some(2), 2), (true, Some(2), 3), (true, None, 5)]
        {
            let chart = &mut sheet_mut(&mut d).charts[0];
            chart.category_labels.visible = false;
            chart.category_labels.major_tick = Some(AxisTickMark::Outside);
            chart.category_labels.minor_tick = Some(AxisTickMark::Inside);
            let minor_gridlines = !between || interval.is_none();
            chart.category_labels.gridlines = [true, minor_gridlines];
            chart.category_labels.gridline_styles = [
                Some(ChartGridline {
                    color: Some([20, 70, 130, 255]),
                    outline: Default::default(),
                }),
                Some(ChartGridline {
                    color: Some([190, 45, 20, 255]),
                    outline: Default::default(),
                }),
            ];
            chart.category_labels.tick_interval = interval.and_then(std::num::NonZeroU32::new);
            chart.category_labels.ticks_between = Some(between);
            chart.edits.category_labels = true;
            let expected = chart.category_labels.clone();
            formats::save(&mut d, &file).unwrap();
            d = formats::open(&file).unwrap();
            let s = sheet(&d);
            assert_eq!(s.charts[0].category_labels, expected);
            let page = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
            let ticks = |page: &layout::Page, length: f32| {
                page.draws.iter().filter(|draw| matches!(draw,
                Draw::Line { width, x, y, x2, y2, .. }
                if (*width - 0.65).abs() < 0.001
                    && if kind == "横棒" { y == y2 && (x - x2).abs() == length } else { x == x2 && (y - y2).abs() == length }
            )).count()
            };
            let printed = layout::pages(&d, &mut engine).unwrap();
            for (length, count) in [(5., expected_count), (3., 3 + usize::from(between))] {
                assert_eq!(ticks(&page, length), count);
                assert_eq!(
                    printed
                        .iter()
                        .map(|page| ticks(page, length))
                        .sum::<usize>(),
                    count
                );
            }
            let grids = |page: &layout::Page, color| {
                page.draws
                    .iter()
                    .filter(|draw| {
                        matches!(
                            draw,
                            Draw::Path { stroke: Some(stroke), .. } if stroke.color == color
                        )
                    })
                    .count()
            };
            for (color, count) in [
                ([20, 70, 130, 255], 4 + usize::from(between)),
                (
                    [190, 45, 20, 255],
                    if minor_gridlines {
                        3 + usize::from(between)
                    } else {
                        0
                    },
                ),
            ] {
                assert_eq!(grids(&page, color), count);
                assert_eq!(
                    printed.iter().map(|page| grids(page, color)).sum::<usize>(),
                    count
                );
            }
        }
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn line_series_use_their_own_dates_on_one_shared_axis() {
    let file = path("line-series-date-axis");
    let mut document = doc("折れ線");
    let data = sheet_mut(&mut document);
    for (column, dates) in [
        (1, ["45000", "", "45004", "45010"]),
        (4, ["45002", "45003", "45004", "45014"]),
    ] {
        for (index, date) in dates.into_iter().enumerate() {
            let cell = data.ensure_cell(index as u32 + 1, column);
            cell.input = date.into();
            cell.style.number_format = "yyyy-mm-dd".into();
        }
    }
    let chart = &mut data.charts[0];
    chart.category_labels.date_axis = true;
    let drop_color = [150, 50, 20, 255];
    let high_low_color = [30, 140, 50, 255];
    chart.drop_lines = Some(ChartGridline {
        color: Some(drop_color),
        outline: Default::default(),
    });
    chart.high_low_lines = Some(ChartGridline {
        color: Some(high_low_color),
        outline: Default::default(),
    });
    chart.series = [
        ("A1:B4", [20, 130, 120, 255]),
        ("D1:E4", [80, 90, 180, 255]),
    ]
    .into_iter()
    .map(|(range, color)| ChartSeries {
        data_labels: None,
        error_bars: None,
        x_error_bars: None,
        range: Some(range.into()),
        name: range.into(),
        name_cell: None,
        color,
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
    })
    .collect();
    document.recalculate();
    formats::save(&mut document, &file).unwrap();
    let document = formats::open(&file).unwrap();
    let data = sheet(&document);
    let mut engine = TextEngine::default();
    let screen = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
    let printed = layout::pages(&document, &mut engine).unwrap();
    for page in std::iter::once(&screen).chain(&printed) {
        let segments = |color| {
            page.draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Line {
                        x,
                        x2,
                        color: actual,
                        ..
                    } if *actual == color => Some((*x, *x2)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let first = segments([20, 130, 120]);
        let second = segments([80, 90, 180]);
        assert_eq!(first.len(), 1, "{first:?}");
        assert_eq!(second.len(), 3, "{second:?}");
        let one_day = second[0].1 - second[0].0;
        assert!(one_day > 0.);
        assert!((first[0].0 - second[2].0).abs() < 0.01);
        assert!(((first[0].1 - first[0].0) / one_day - 6.).abs() < 0.01);
        assert!(((second[2].1 - second[2].0) / one_day - 10.).abs() < 0.01);
        let overlay_positions = |color| {
            page.draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Path {
                        commands,
                        stroke: Some(stroke),
                        ..
                    } if stroke.color == color => match commands.as_slice() {
                        [PathCommand::Move([x, _]), PathCommand::Line([end, _])] if x == end => {
                            Some(*x)
                        }
                        _ => None,
                    },
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let drops = overlay_positions(drop_color);
        assert_eq!(drops.len(), 7);
        assert!(drops.iter().any(|x| (*x - second[1].0).abs() < 0.01));
        let high_low = overlay_positions(high_low_color);
        assert_eq!(high_low.len(), 1);
        assert!((high_low[0] - second[2].0).abs() < 0.01);
    }
    let repeated_file = path("line-repeated-date-axis");
    let mut repeated = document.clone();
    let repeated_sheet = sheet_mut(&mut repeated);
    repeated_sheet.ensure_cell(2, 1).input = "45004".into();
    for row in 1..=3 {
        repeated_sheet.ensure_cell(row, 4).input = "45004".into();
    }
    let up = [10, 170, 130, 255];
    let down = [190, 40, 60, 255];
    let chart = &mut repeated_sheet.charts[0];
    chart.up_down_bars = Some(ChartUpDownBars {
        up: ChartUpDownBar {
            fill: Some(up),
            line: None,
        },
        down: ChartUpDownBar {
            fill: Some(down),
            line: None,
        },
        ..Default::default()
    });
    chart.edits.up_down_bars = true;
    for (value, expected_down) in [("20", 1), ("", 0)] {
        sheet_mut(&mut repeated).ensure_cell(2, 2).input = value.into();
        repeated.recalculate();
        formats::save(&mut repeated, &repeated_file).unwrap();
        repeated = formats::open(&repeated_file).unwrap();
        let data = sheet(&repeated);
        let screen = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
        let printed = layout::pages(&repeated, &mut engine).unwrap();
        for page in std::iter::once(&screen).chain(&printed) {
            let fills = |color| {
                page.draws
                    .iter()
                    .filter(|draw| {
                        matches!(
                            draw, Draw::Path { fill: Some(actual), .. } if *actual == color
                        )
                    })
                    .count()
            };
            let high_low = page.draws.iter().filter(|draw| matches!(
                draw, Draw::Path { stroke: Some(stroke), .. } if stroke.color == high_low_color
            )).count();
            assert_eq!(fills(up), 1);
            assert_eq!(fills(down), expected_down);
            assert_eq!(high_low, 1 + expected_down);
        }
    }
    std::fs::remove_file(repeated_file).unwrap();
    let mut stacked = document;
    let data = sheet_mut(&mut stacked);
    data.ensure_cell(2, 4).input = "45004".into();
    data.ensure_cell(3, 4).input = "45007".into();
    let chart = &mut data.charts[0];
    chart.grouping = BarGrouping::Stacked;
    chart.edits.grouping = true;
    chart.blank_mode = ChartBlankMode::Span;
    chart.edits.blank_mode = true;
    stacked.recalculate();
    formats::save(&mut stacked, &file).unwrap();
    let stacked = formats::open(&file).unwrap();
    let data = sheet(&stacked);
    assert_eq!(data.charts[0].grouping, BarGrouping::Stacked);
    let screen = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
    let printed = layout::pages(&stacked, &mut engine).unwrap();
    for page in std::iter::once(&screen).chain(&printed) {
        let second = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Line {
                    x,
                    y,
                    x2,
                    y2,
                    color: [80, 90, 180],
                    ..
                } => Some(([*x, *y], [*x2, *y2])),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(second.len(), 3, "{second:?}");
        let ([x0, y0], [x1, y1]) = second[0];
        let (_, [x2, y2]) = second[1];
        // Dates are two and three days apart. The values are 10, 20 + 3, and 30.
        assert!(((x2 - x1) / (x1 - x0) - 1.5).abs() < 0.01, "{second:?}");
        assert!(((y0 - y1) / (y0 - y2) - 0.65).abs() < 0.01, "{second:?}");
    }
    for grouping in [BarGrouping::Stacked, BarGrouping::PercentStacked] {
        let mut area = doc("面");
        let area_sheet = sheet_mut(&mut area);
        for (column, dates) in [
            (1, ["45000", "", "45004", "45010"]),
            (4, ["45002", "45004", "45007", "45014"]),
        ] {
            for (index, date) in dates.into_iter().enumerate() {
                area_sheet.ensure_cell(index as u32 + 1, column).input = date.into();
            }
        }
        let chart = &mut area_sheet.charts[0];
        chart.series = data.charts[0].series.clone();
        chart.category_labels.date_axis = true;
        chart.grouping = grouping;
        area.recalculate();
        formats::save(&mut area, &file).unwrap();
        let area = formats::open(&file).unwrap();
        let area_sheet = sheet(&area);
        let chart = &area_sheet.charts[0];
        assert_eq!(chart.grouping, grouping);
        let screen = layout::chart_surface(area_sheet, chart, &mut engine, 400., 280.);
        let printed = layout::pages(&area, &mut engine).unwrap();
        for page in std::iter::once(&screen).chain(&printed) {
            let vertices = |color| {
                page.draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Path {
                            commands,
                            fill: Some(fill),
                            ..
                        } if *fill == color => Some(
                            commands
                                .iter()
                                .filter_map(|command| match command {
                                    PathCommand::Move(point) | PathCommand::Line(point) => {
                                        Some(*point)
                                    }
                                    _ => None,
                                })
                                .collect::<Vec<_>>(),
                        ),
                        _ => None,
                    })
                    .unwrap()
            };
            let first = vertices([20, 130, 120, 255]);
            let second = vertices([80, 90, 180, 255]);
            assert_eq!(first.len(), 12);
            assert_eq!(second.len(), 12);
            let baseline = first[11][1];
            assert!((first[2][1] - second[9][1]).abs() < 0.01);
            assert!((second[3][1] - second[8][1]).abs() > 1.);
            assert!((second[4][1] - second[7][1]).abs() < 0.01);
            if grouping == BarGrouping::PercentStacked {
                assert!(
                    ((baseline - first[2][1]) / (baseline - second[2][1]) - 3. / 23.).abs() < 0.01
                );
                assert!((second[2][1] - second[3][1]).abs() < 0.01);
            } else {
                assert!(
                    ((baseline - second[2][1]) / (baseline - second[3][1]) - 23. / 30.).abs()
                        < 0.01
                );
            }
        }
    }
    std::fs::remove_file(file).unwrap();
}

#[test]
fn hidden_series_date_does_not_change_screen_or_print_axis() {
    let file = path("hidden-series-date-axis");
    let mut document = doc("折れ線");
    let data = sheet_mut(&mut document);
    for (row, col, date) in [
        (1, 1, "45004"),
        (2, 1, "45001"),
        (3, 1, "45000"),
        (4, 1, "45002"),
        (3, 4, "45000"),
        (4, 4, "45002"),
        (5, 4, "45004"),
    ] {
        let cell = data.ensure_cell(row, col);
        cell.input = date.into();
        cell.style.number_format = "yyyy-mm-dd".into();
    }
    data.hidden_rows.insert(2);
    let chart = &mut data.charts[0];
    chart.range = "A1:B4".into();
    chart.series = [
        ("A1:B4", [20, 130, 120, 255]),
        ("D3:E5", [80, 90, 180, 255]),
    ]
    .into_iter()
    .map(|(range, color)| {
        serde_json::from_value(serde_json::json!({
            "name": range, "range": range, "color": color
        }))
        .unwrap()
    })
    .collect();
    chart.category_labels.date_axis = true;
    chart.category_labels.date_format_linked = true;
    chart.pie.visible_only = true;
    document.recalculate();
    formats::save(&mut document, &file).unwrap();
    let mut document = formats::open(&file).unwrap();
    assert!(sheet(&document).hidden_rows.contains(&2));
    assert!(sheet(&document).charts[0].category_labels.date_axis);
    assert!(sheet(&document).charts[0].pie.visible_only);
    let mut engine = TextEngine::default();
    let assert_sorted_line = |pages: &[layout::Page]| {
        let segments = pages
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Line {
                    x,
                    x2,
                    color: [20, 130, 120],
                    ..
                } => Some((*x, *x2)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(segments.len(), 2, "{segments:?}");
        assert!(
            segments.iter().all(|(left, right)| left < right),
            "{segments:?}"
        );
        assert!((segments[0].1 - segments[1].0).abs() < 0.01, "{segments:?}");
    };
    let mut measure = |document: &Document| {
        let data = sheet(document);
        let screen = layout::chart_surface(data, &data.charts[0], &mut engine, 400., 280.);
        let print = layout::pages(document, &mut engine).unwrap();
        if data.hidden_rows.contains(&2) {
            assert_sorted_line(std::slice::from_ref(&screen));
            assert_sorted_line(&print);
        }
        let axis_labels = |pages: &[layout::Page]| -> String {
            pages
                .iter()
                .flat_map(|page| &page.draws)
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.color == [55, 65, 80] => {
                        Some(glyph.unicode.as_str())
                    }
                    _ => None,
                })
                .collect()
        };
        (axis_labels(&[screen]), axis_labels(&print))
    };
    let baseline = measure(&document);
    assert!(baseline.0.contains("2023-03"));
    assert!(baseline.1.contains("2023-03"));
    sheet_mut(&mut document).ensure_cell(2, 1).input = "70000".into();
    document.recalculate();
    assert_eq!(measure(&document), baseline);
    formats::save(&mut document, &file).unwrap();
    let mut reopened = formats::open(&file).unwrap();
    assert_eq!(sheet(&reopened).cell(2, 1).unwrap().number(), Some(70000.));
    assert_eq!(measure(&reopened), baseline);
    sheet_mut(&mut reopened).hidden_rows.remove(&2);
    let visible = measure(&reopened);
    assert_ne!(visible.0, baseline.0);
    assert_ne!(visible.1, baseline.1);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn line_date_axis_positions_follow_elapsed_days_in_screen_and_print() {
    let file = path("line-date-axis");
    let mut d = doc("折れ線");
    for (row, serial) in [(1, "45000"), (2, "45001"), (3, "45004"), (4, "45010")] {
        let cell = sheet_mut(&mut d).ensure_cell(row, 1);
        cell.input = serial.into();
        cell.style.number_format = "yyyy-mm-dd".into();
    }
    d.recalculate();
    formats::save(&mut d, &file).unwrap();
    let chart = &mut sheet_mut(&mut d).charts[0];
    chart.category_labels.date_axis = true;
    chart.category_labels.date_format_linked = true;
    chart.edits.category_labels = true;
    formats::save(&mut d, &file).unwrap();
    let mut package = Package::read(&file).unwrap();
    let part = sheet(&formats::open(&file).unwrap()).charts[0]
        .source_part
        .clone()
        .unwrap();
    let mut xml = package.get(&part).unwrap();
    let plot = xml.child("chart").unwrap().child("plotArea").unwrap();
    assert!(plot.child("dateAx").is_some());
    let categories = plot
        .child("lineChart")
        .unwrap()
        .child("ser")
        .unwrap()
        .child("cat")
        .unwrap()
        .child("numRef")
        .unwrap();
    assert_eq!(
        categories
            .child("numCache")
            .unwrap()
            .child("pt")
            .unwrap()
            .child("v")
            .unwrap()
            .text(),
        "45000"
    );
    let d = formats::open(&file).unwrap();
    let s = sheet(&d);
    assert!(s.charts[0].category_labels.date_axis);
    let mut engine = TextEngine::default();
    let screen = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
    let printed = layout::pages(&d, &mut engine).unwrap();
    let line_lengths = |page: &layout::Page| {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Line {
                    x,
                    x2,
                    color: [20, 130, 120],
                    ..
                } => Some((x2 - x).abs()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for page in std::iter::once(&screen).chain(&printed) {
        let labels: String = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.color == [55, 65, 80] => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(labels.contains("2023-03-20"), "{labels}");
        let lengths: Vec<_> = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Line {
                    x,
                    x2,
                    color: [20, 130, 120],
                    ..
                } => Some((x2 - x).abs()),
                _ => None,
            })
            .collect();
        assert_eq!(lengths.len(), 3, "{lengths:?}");
        assert!((lengths[1] / lengths[0] - 3.).abs() < 0.01, "{lengths:?}");
        assert!((lengths[2] / lengths[0] - 6.).abs() < 0.01, "{lengths:?}");
    }
    let mut missing = d.clone();
    sheet_mut(&mut missing).ensure_cell(2, 1).input.clear();
    missing.recalculate();
    let missing_file = path("line-date-axis-missing");
    for mode in [ChartBlankMode::Gap, ChartBlankMode::Span] {
        let chart = &mut sheet_mut(&mut missing).charts[0];
        chart.blank_mode = mode;
        chart.edits.blank_mode = true;
        formats::save(&mut missing, &missing_file).unwrap();
        missing = formats::open(&missing_file).unwrap();
        let s = sheet(&missing);
        assert_eq!(s.charts[0].blank_mode, mode);
        let missing_screen = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
        let missing_printed = layout::pages(&missing, &mut engine).unwrap();
        assert_eq!(printed.len(), missing_printed.len());
        for (baseline, page) in std::iter::once(&screen)
            .chain(&printed)
            .zip(std::iter::once(&missing_screen).chain(&missing_printed))
        {
            let lengths = line_lengths(page);
            let last = line_lengths(baseline)[2];
            match mode {
                ChartBlankMode::Gap => assert_eq!(lengths.len(), 1, "{lengths:?}"),
                ChartBlankMode::Span => {
                    assert_eq!(lengths.len(), 2, "{lengths:?}");
                    assert!(
                        (lengths[0] / lengths[1] - 4. / 6.).abs() < 0.01,
                        "{lengths:?}"
                    );
                }
                ChartBlankMode::Zero => unreachable!(),
            }
            assert!((lengths.last().unwrap() - last).abs() < 0.01, "{lengths:?}");
        }
    }
    std::fs::remove_file(missing_file).unwrap();
    let axis = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("dateAx")
        .unwrap();
    let scaling = axis.child_mut("scaling").unwrap();
    scaling.push(Element::new("c:max").with("val", "45007"));
    scaling.push(Element::new("c:min").with("val", "45000.5"));
    for (name, value) in [
        ("majorTickMark", "out"),
        ("minorTickMark", "in"),
        ("majorUnit", "2"),
        ("majorTimeUnit", "days"),
        ("minorUnit", "1"),
        ("minorTimeUnit", "days"),
    ] {
        axis.remove(name);
        axis.push(Element::new(&format!("c:{name}")).with("val", value));
    }
    axis.remove("numFmt");
    axis.push(
        Element::new("c:numFmt")
            .with("formatCode", "mm/dd")
            .with("sourceLinked", "0"),
    );
    package.put(&part, &xml);
    package.write(&file).unwrap();
    let mut bounded = formats::open(&file).unwrap();
    formats::save(&mut bounded, &file).unwrap();
    let bounded = formats::open(&file).unwrap();
    let s = sheet(&bounded);
    assert_eq!(
        s.charts[0].category_labels.date_bounds,
        [Some("45000.5".into()), Some("45007".into())]
    );
    for automatic_minor in [false, true] {
        let mut bounded = bounded.clone();
        if automatic_minor {
            let labels = &mut sheet_mut(&mut bounded).charts[0].category_labels;
            labels.date_intervals[1] = None;
            labels.gridlines[1] = true;
        }
        let s = sheet(&bounded);
        let screen = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
        let printed = layout::pages(&bounded, &mut engine).unwrap();
        for page in std::iter::once(&screen).chain(&printed) {
            let labels: String = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.color == [55, 65, 80] => {
                        Some(glyph.unicode.as_str())
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(labels, "03/1503/1703/1903/21");
            for (length, count) in [(5., 4), (3., 3)] {
                let marks = page
                .draws
                .iter()
                .filter(|draw| {
                    matches!(
                        draw, Draw::Line { x, x2, y, y2, width, .. }
                            if x == x2 && (*width - 0.65).abs() < 0.001 && (y - y2).abs() == length
                    )
                })
                .count();
                assert_eq!(marks, count);
            }
            let minor_gridlines = page.draws.iter().filter(|draw| matches!(
            draw, Draw::Line { x, x2, width, .. } if x == x2 && (*width - 0.35).abs() < 0.001
        )).count();
            assert_eq!(minor_gridlines, if automatic_minor { 3 } else { 0 });
            let lengths: Vec<_> = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Line {
                        x,
                        x2,
                        color: [20, 130, 120],
                        ..
                    } => Some((x2 - x).abs()),
                    _ => None,
                })
                .collect();
            assert_eq!(lengths.len(), 3, "{lengths:?}");
            assert!((lengths[1] / lengths[0] - 6.).abs() < 0.01, "{lengths:?}");
            assert!((lengths[2] / lengths[0] - 6.).abs() < 0.01, "{lengths:?}");
        }
    }
    xml.child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("dateAx")
        .unwrap()
        .child_mut("numFmt")
        .unwrap()
        .set("sourceLinked", "1");
    package.put(&part, &xml);
    package.write(&file).unwrap();
    let mut linked = formats::open(&file).unwrap();
    for (format, expected) in [("yyyy-mm-dd", "2023-03-17"), ("yyyy/mm/dd", "2023/03/17")] {
        sheet_mut(&mut linked).ensure_cell(1, 1).style.number_format = format.into();
        linked.recalculate();
        formats::save(&mut linked, &file).unwrap();
        linked = formats::open(&file).unwrap();
        let s = sheet(&linked);
        assert!(s.charts[0].category_labels.date_format_linked);
        let screen = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
        let printed = layout::pages(&linked, &mut engine).unwrap();
        for page in std::iter::once(&screen).chain(&printed) {
            let labels: String = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.color == [55, 65, 80] => {
                        Some(glyph.unicode.as_str())
                    }
                    _ => None,
                })
                .collect();
            assert!(labels.contains(expected), "{labels:?}");
        }
    }
    let chart = &mut sheet_mut(&mut linked).charts[0];
    chart.category_labels.date_bounds = [None, Some("45006".into())];
    chart.edits.date_bounds = true;
    chart.category_labels.date_intervals = [Some(("2".into(), "months".into())), None];
    chart.edits.date_intervals = [true, true];
    chart.category_labels.major_tick = Some(AxisTickMark::Cross);
    chart.category_labels.gridlines = [true, false];
    chart.category_labels.date_number_format = Some("yyyy年m月d日".into());
    chart.category_labels.date_format_linked = false;
    chart.edits.date_number_format = true;
    chart.edits.category_labels = true;
    formats::save(&mut linked, &file).unwrap();
    let reopened = formats::open(&file).unwrap();
    assert_eq!(
        sheet(&reopened).charts[0].category_labels.date_bounds,
        [None, Some("45006".into())]
    );
    assert_eq!(
        sheet(&reopened).charts[0].category_labels.date_intervals,
        [Some(("2".into(), "months".into())), None]
    );
    assert_eq!(
        sheet(&reopened).charts[0].category_labels.major_tick,
        Some(AxisTickMark::Cross)
    );
    assert_eq!(
        sheet(&reopened).charts[0].category_labels.gridlines,
        [true, false]
    );
    let labels = &sheet(&reopened).charts[0].category_labels;
    assert_eq!(labels.date_number_format.as_deref(), Some("yyyy年m月d日"));
    assert!(!labels.date_format_linked);
    let printed = layout::pages(&reopened, &mut engine).unwrap();
    let date_text: String = printed
        .iter()
        .flat_map(|page| &page.draws)
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.color == [55, 65, 80] => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(date_text, "2023年3月15日");
    let chart = &mut sheet_mut(&mut linked).charts[0];
    chart.category_labels.date_axis = false;
    chart.edits.category_labels = true;
    formats::save(&mut linked, &file).unwrap();
    let reopened = formats::open(&file).unwrap();
    assert!(!sheet(&reopened).charts[0].category_labels.date_axis);
    assert_eq!(
        sheet(&reopened).charts[0].category_labels.date_bounds,
        [None, None]
    );
    std::fs::remove_file(file).unwrap();
}

#[test]
fn horizontal_category_labels_reserve_measured_width_in_screen_and_print() {
    let mut d = doc("横棒");
    let s = sheet_mut(&mut d);
    s.cells.get_mut("A1").unwrap().input = "東京都営業所・四半期売上集計 Tokyo Sales".into();
    d.recalculate();
    let mut engine = TextEngine::default();
    for position in [AxisLabelPosition::Low, AxisLabelPosition::High] {
        let s = sheet_mut(&mut d);
        s.charts[0].category_labels.position = position;
        let screen = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
        let label_width = |page: &layout::Page| {
            page.draws.windows(2).find_map(|pair| match pair {
                [Draw::Clip { w, .. }, Draw::Glyph(g)] if g.color == [55, 65, 80] => Some(*w),
                _ => None,
            })
        };
        let width = label_width(&screen).unwrap();
        assert!(width > 110. && width <= 180.);
        let pages = layout::pages(&d, &mut engine).unwrap();
        let printed = pages.iter().find_map(label_width).unwrap();
        assert!((width - printed).abs() < 0.01);
    }
}

#[test]
fn line_category_labels_center_on_points_with_either_axis_orientation() {
    let mut d = doc("折れ線");
    let s = sheet_mut(&mut d);
    s.cells.get_mut("A1").unwrap().input = "東京都営業所 Tokyo".into();
    s.charts[0].category_labels.interval = std::num::NonZeroU32::new(3);
    d.recalculate();
    let mut engine = TextEngine::default();
    for reversed in [false, true] {
        let s = sheet_mut(&mut d);
        s.charts[0].axes.category_reversed = reversed;
        let page = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
        let segments: Vec<_> = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Line {
                    x,
                    x2,
                    color: [20, 130, 120],
                    ..
                } => Some((*x, *x2)),
                _ => None,
            })
            .collect();
        let label_boxes: Vec<_> = page
            .draws
            .windows(2)
            .filter_map(|pair| match pair {
                [Draw::Clip { x, w, .. }, Draw::Glyph(g)] if g.color == [55, 65, 80] => {
                    Some((*x, *w))
                }
                _ => None,
            })
            .collect();
        assert_eq!(label_boxes.len(), 2);
        let endpoints = [segments.first().unwrap().0, segments.last().unwrap().1];
        for ((x, width), endpoint) in label_boxes.into_iter().zip(endpoints) {
            assert!(x >= 4. && x + width <= 396.01 && width > 0.);
            assert!((x + width / 2. - endpoint).abs() < 0.01);
        }
    }
}

#[test]
fn spaced_column_labels_use_the_extra_width_without_moving_their_centers() {
    let mut d = doc("棒");
    let s = sheet_mut(&mut d);
    s.charts[0].range = "A1:B12".into();
    for row in 1..=12 {
        for (col, input) in [(1, format!("長い日本語の項目{row}")), (2, row.to_string())] {
            s.cells.insert(
                address(row, col),
                Cell {
                    input,
                    ..Default::default()
                },
            );
        }
    }
    d.recalculate();
    let mut engine = TextEngine::default();
    let mut prior = Vec::new();
    for interval in [1, 3] {
        let s = sheet_mut(&mut d);
        s.charts[0].category_labels.interval = std::num::NonZeroU32::new(interval);
        let screen = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
        let label_boxes = |page: &layout::Page| {
            let mut clip = None;
            let mut labels = Vec::new();
            for draw in &page.draws {
                match draw {
                    Draw::Clip { x, w, .. } => clip = Some((*x, *w)),
                    Draw::Glyph(g) if g.color == [55, 65, 80] => {
                        if let Some((x, width)) = clip.take() {
                            labels.push((x + width / 2., width));
                        }
                    }
                    _ => {}
                }
            }
            labels
        };
        let boxes = label_boxes(&screen);
        let print_widths: Vec<_> = layout::pages(&d, &mut engine)
            .unwrap()
            .iter()
            .flat_map(label_boxes)
            .map(|(_, width)| width)
            .collect();
        assert_eq!(print_widths.len(), boxes.len());
        for (printed, (_, screen)) in print_widths.into_iter().zip(&boxes) {
            assert!((printed - screen).abs() < 0.01);
        }
        if interval == 1 {
            assert_eq!(boxes.len(), 12);
            prior = boxes;
        } else {
            assert_eq!(boxes.len(), 4);
            for ((center, width), (old_center, old_width)) in
                boxes.into_iter().zip(prior.iter().step_by(3))
            {
                assert!((center - old_center).abs() < 0.01);
                assert!(width > old_width * 2.);
            }
        }
    }
}

#[test]
fn adjacent_category_labels_follow_the_axis_but_high_low_positions_stay_outside() {
    for kind in ["棒", "横棒", "折れ線"] {
        for reversed in [false, true] {
            for position in [
                AxisLabelPosition::NextTo,
                AxisLabelPosition::Low,
                AxisLabelPosition::High,
            ] {
                let mut d = doc(kind);
                let s = sheet_mut(&mut d);
                s.charts[0].scale = ChartScale {
                    minimum: Some(0.),
                    maximum: Some(10.),
                    log_base: None,
                };
                s.charts[0].axes.value_reversed = reversed;
                s.charts[0].category_labels.position = position;
                let mut means = vec![];
                for crossing in [0., 5.] {
                    sheet_mut(&mut d).charts[0].category_crossing = ChartCrossing::Value(crossing);
                    let s = sheet(&d);
                    let mut engine = TextEngine::default();
                    let page = layout::chart_surface(s, &s.charts[0], &mut engine, 400., 280.);
                    let labels = page
                        .draws
                        .iter()
                        .filter_map(|d| {
                            if let Draw::Glyph(g) = d {
                                (g.color == [55, 65, 80]).then_some(g)
                            } else {
                                None
                            }
                        })
                        .collect::<Vec<_>>();
                    assert!(!labels.is_empty());
                    means.push(
                        labels
                            .iter()
                            .map(|g| if kind == "横棒" { g.x } else { g.y })
                            .sum::<f32>()
                            / labels.len() as f32,
                    );
                    assert!(
                        labels
                            .iter()
                            .all(|g| g.x >= 0. && g.x < 400. && g.y >= 0. && g.y < 280.)
                    );
                    let (_, _, pixels) = engine.raster(&page, 1.);
                    let mut without = page.clone();
                    without
                        .draws
                        .retain(|d| !matches!(d,Draw::Glyph(g) if g.color==[55,65,80]));
                    assert_ne!(pixels, engine.raster(&without, 1.).2);
                }
                if position == AxisLabelPosition::NextTo {
                    assert!((means[1] - means[0]).abs() > 40.);
                } else {
                    assert!((means[1] - means[0]).abs() < 0.001);
                }
                sheet_mut(&mut d).charts[0].category_labels.visible = false;
                let s = sheet(&d);
                let page =
                    layout::chart_surface(s, &s.charts[0], &mut TextEngine::default(), 400., 280.);
                assert!(
                    !page
                        .draws
                        .iter()
                        .any(|d| matches!(d,Draw::Glyph(g) if g.color==[55,65,80]))
                );
            }
        }
    }
}
