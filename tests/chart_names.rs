use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    defined_names::{self, Entry, Key},
    formats::{self, Element, Package},
    layout::{self, Draw, TextEngine},
    model::*,
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "wxele-chart-names-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn sheets(doc: &Document) -> &[Sheet] {
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    sheets
}
fn sheets_mut(doc: &mut Document) -> &mut Vec<Sheet> {
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets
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

#[test]
fn edited_workbook_name_saves_extension_functions_and_recalculates() {
    let mut doc = Document::new(Kind::Spreadsheet);
    define(&mut doc, "文字番号", None, "=26085");
    let key = Key {
        name: "名札".into(),
        scope: None,
    };
    let entry = Entry {
        key: key.clone(),
        formula: Some(r#"=UNICHAR(文字番号)&"UNICODE(😀)""#.into()),
        hidden: false,
    };
    assert!(defined_names::apply(&mut doc, None, entry.clone()).unwrap());
    assert!(!defined_names::apply(&mut doc, Some(&key), entry).unwrap());
    sheets_mut(&mut doc)[0].ensure_cell(1, 1).input = "=名札".into();
    sheets_mut(&mut doc)[0].ensure_cell(1, 2).input = "=UNICHAR(文字番号)".into();
    let base_name = Key {
        name: "文字番号".into(),
        scope: None,
    };
    assert!(
        defined_names::apply(
            &mut doc,
            Some(&base_name),
            Entry {
                key: Key {
                    name: "文字コード".into(),
                    ..base_name.clone()
                },
                formula: Some("26085".into()),
                hidden: false,
            },
        )
        .unwrap()
    );
    let temp = Temp::new();
    let path = temp.0.join("named-unicode.xlsx");
    formats::save(&mut doc, &path).unwrap();

    let mut reopened = formats::open(&path).unwrap();
    let name = defined_names::list(&reopened)
        .unwrap()
        .into_iter()
        .find(|entry| entry.key == key)
        .unwrap();
    assert_eq!(
        name.formula.as_deref(),
        Some(r#"_xlfn.UNICHAR(文字コード)&"UNICODE(😀)""#)
    );
    reopened.recalculate();
    assert_eq!(sheets(&reopened)[0].cells["A1"].value, "日UNICODE(😀)");
    let direct = &sheets(&reopened)[0].cells["B1"];
    assert_eq!(direct.input, "=_xlfn.UNICHAR(文字コード)");
    assert_eq!(direct.value, "日");
}

fn source(parent: &mut Element, child: &str, kind: &str, formula: &str) {
    let mut container = parent.new_child(child);
    let mut reference = container.new_child(kind);
    reference.push(reference.value_child("f", formula));
    let mut cache = reference.new_child(if kind == "numRef" {
        "numCache"
    } else {
        "strCache"
    });
    cache.push(cache.new_child("ptCount").with("val", "2"));
    for i in 0..2 {
        let mut point = cache.new_child("pt").with("idx", &i.to_string());
        point.push(point.value_child(
            "v",
            if kind == "numRef" {
                "9999"
            } else {
                "古いキャッシュ"
            },
        ));
        cache.push(point);
    }
    reference.push(cache);
    container.push(reference);
    if let Some(index) = parent
        .children
        .iter()
        .position(|node| matches!(node,formats::Node::Element(node) if node.local()==child))
    {
        parent.children[index] = formats::Node::Element(container);
    } else {
        let index = if child == "tx" {
            parent.children.iter().position(|node|matches!(node,formats::Node::Element(node) if !matches!(node.local(),"idx"|"order"))).unwrap_or(parent.children.len())
        } else {
            parent
                .children
                .iter()
                .position(
                    |node| matches!(node,formats::Node::Element(node) if node.local()=="extLst"),
                )
                .unwrap_or(parent.children.len())
        };
        parent
            .children
            .insert(index, formats::Node::Element(container));
    }
}
fn fixture(temp: &Temp, kind: &str, values: &str) -> (Document, String) {
    let mut doc = Document::new(Kind::Spreadsheet);
    let data = &mut sheets_mut(&mut doc)[0];
    data.name = "データ".into();
    for (address, input) in [
        ("A1", "項目"),
        ("A2", "東京"),
        ("A3", "大阪"),
        ("A4", "京都"),
        ("B1", "売上"),
        ("B2", "10"),
        ("B3", "20"),
        ("B4", "30"),
        ("C2", "100"),
        ("C3", "200"),
        ("C4", "300"),
        ("D1", "動的な題名"),
        ("D2", "販売額"),
        ("E1", "2"),
    ] {
        data.cells.insert(
            address.into(),
            Cell {
                input: input.into(),
                ..Default::default()
            },
        );
    }
    let mut owner = Sheet::new("グラフ");
    for (address, input) in [
        ("A1", "古い項目"),
        ("A2", "旧1"),
        ("A3", "旧2"),
        ("B1", "古い系列"),
        ("B2", "-1"),
        ("B3", "-2"),
        ("C2", "5"),
        ("C3", "6"),
    ] {
        owner.cells.insert(
            address.into(),
            Cell {
                input: input.into(),
                ..Default::default()
            },
        );
    }
    owner.charts.push(Chart::new(
        "古い題名",
        kind,
        if kind == "バブル" {
            "A2:C3"
        } else {
            "A2:B3"
        },
    ));
    if matches!(kind, "散布図" | "バブル") {
        owner.charts[0].series.push(ChartSeries {
            data_labels: None,
            error_bars: None,
            x_error_bars: None,
            trendlines: Vec::new(),
            smooth: None,
            line_style: Default::default(),
            fill_outline: None,
            fill_gradient: None,
            marker: None,
            point_markers: Default::default(),
            point_gradients: Default::default(),
            negative_fill: None,
            point_outlines: Default::default(),
            point_fills: Default::default(),
            name: "古い系列".into(),
            name_cell: None,
            range: if kind == "バブル" {
                None
            } else {
                Some("A2:B3".into())
            },
            color: [20, 130, 120, 255],
        });
    }
    sheets_mut(&mut doc).push(owner);
    doc.recalculate();
    let path = temp.0.join("元.xlsx");
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    define(&mut doc, "項目", None, "=データ!$A$2:$A$3");
    define(&mut doc, "数値", None, "=データ!$B$2:$B$3");
    define(&mut doc, "数値", Some(1), "=データ!$C$2:$C$3");
    define(&mut doc, "題名", None, "=データ!$D$1");
    define(&mut doc, "系列名", None, "=データ!$D$2");
    define(
        &mut doc,
        "可変値",
        None,
        "=OFFSET(データ!$B$2,0,0,データ!$E$1,1)",
    );
    define(&mut doc, "横軸", None, "=データ!$B$2:$B$3");
    define(&mut doc, "サイズ", None, "=データ!$C$2:$C$3");
    let part = sheets(&doc)[1].charts[0].source_part.clone().unwrap();
    let mut package = doc.package.as_deref().unwrap().clone();
    let mut xml = package.get(&part).unwrap();
    let chart = xml.child_mut("chart").unwrap();
    let title = chart.child_mut("title").unwrap();
    source(title, "tx", "strRef", "題名");
    let group = chart
        .child_mut("plotArea")
        .unwrap()
        .elements_mut()
        .find(|group| group.local().ends_with("Chart"))
        .unwrap();
    let series = group.child_mut("ser").unwrap();
    source(series, "tx", "strRef", "系列名");
    if matches!(kind, "散布図" | "バブル") {
        source(series, "xVal", "numRef", "横軸");
        source(series, "yVal", "numRef", values);
        if kind == "バブル" {
            source(series, "bubbleSize", "numRef", "サイズ");
        }
    } else {
        source(series, "cat", "strRef", "項目");
        source(series, "val", "numRef", values);
    }
    package.put(&part, &xml);
    package.write(&path).unwrap();
    (formats::open(&path).unwrap(), part)
}
fn chart_text(doc: &Document) -> String {
    layout::pages_for(
        doc,
        &mut TextEngine::default(),
        layout::PrintScope::Sheet(1),
    )
    .unwrap()
    .iter()
    .flat_map(|p| &p.draws)
    .filter_map(|draw| match draw {
        Draw::Glyph(g) => Some(g.unicode.as_str()),
        _ => None,
    })
    .collect()
}
fn reference(package: &Package, part: &str, container: &str) -> Element {
    let xml = package.get(part).unwrap();
    let plot = xml.child("chart").unwrap().child("plotArea").unwrap();
    let group = plot
        .elements()
        .find(|e| e.local().ends_with("Chart"))
        .unwrap();
    let container = group.child("ser").unwrap().child(container).unwrap();
    container
        .child("numRef")
        .or_else(|| container.child("strRef"))
        .unwrap()
        .clone()
}
fn points(reference: &Element) -> Vec<String> {
    reference
        .child("numCache")
        .or_else(|| reference.child("strCache"))
        .unwrap()
        .elements()
        .filter(|e| e.local() == "pt")
        .map(|e| e.child("v").unwrap().text())
        .collect()
}

#[test]
fn save_as_does_not_turn_a_global_chart_name_into_a_same_named_sheet_local_name() {
    let temp = Temp::new();
    let (mut doc, _) = fixture(&temp, "棒", "'元.xlsx'!数値");
    sheets_mut(&mut doc).push(Sheet::new("衝突.XLSX"));
    define(&mut doc, "数値", Some(2), "データ!$C$2:$C$3");
    define(&mut doc, "集計共通", None, "'元.xlsx'!数値");
    let sheet = &mut sheets_mut(&mut doc)[2];
    sheet.ensure_cell(1, 1).input = "=SUM('元.xlsx'!数値)".into();
    sheet.ensure_cell(1, 2).input = "=SUM(集計共通)".into();
    sheet.ensure_cell(2, 1).input = "=\"'元.xlsx'!数値\"".into();
    sheet.conditional_rules.push(ConditionalRule {
        range: "A1".into(),
        kind: "expression".into(),
        formulas: vec!["SUM('元.xlsx'!数値)>50".into()],
        format: DifferentialStyle {
            fill: Some([220, 240, 255]),
            ..Default::default()
        },
        ..Default::default()
    });
    let original_path = doc.path.clone().unwrap();
    let original_bytes = std::fs::read(&original_path).unwrap();
    let target = temp.0.join("衝突.xlsx");
    formats::save(&mut doc, &target).unwrap();
    assert_eq!(std::fs::read(&original_path).unwrap(), original_bytes);
    let mut reopened = formats::open(&target).unwrap();
    sheets_mut(&mut reopened)[0]
        .cells
        .get_mut("B2")
        .unwrap()
        .input = "75".into();
    reopened.recalculate();
    formats::save(&mut reopened, &target).unwrap();
    let part = sheets(&reopened)[1].charts[0].source_part.as_ref().unwrap();
    let values = reference(&Package::read(&target).unwrap(), part, "val");
    assert_eq!(values.child("f").unwrap().text(), "[0]!数値");
    assert_eq!(points(&values), ["75", "20"]);
    let mut reopened = formats::open(&target).unwrap();
    reopened.recalculate();
    let sheet = &sheets(&reopened)[2];
    assert_eq!(sheet.cell(1, 1).unwrap().input, "=SUM([0]!数値)");
    assert_eq!(sheet.cell(1, 1).unwrap().value, "95");
    assert_eq!(sheet.cell(1, 2).unwrap().value, "95");
    assert_eq!(sheet.cell(2, 1).unwrap().value, "'元.xlsx'!数値");
    assert_eq!(sheet.conditional_rules[0].formulas, ["SUM([0]!数値)>50"]);
    assert_eq!(
        sheet.conditional_cells.get("A1").unwrap().style.fill,
        Some([220, 240, 255])
    );
}

#[test]
fn workbook_qualified_names_render_live_and_keep_names_after_save_as() {
    let temp = Temp::new();
    let (mut doc, part) = fixture(&temp, "棒", "'元.xlsx'!数値");
    let text = chart_text(&doc);
    assert!(text.contains("動的な題名"), "{text}");
    assert!(!text.contains("古いキャッシュ"), "{text}");
    assert!(text.contains("東京") && text.contains("大阪"), "{text}");
    assert!(text.contains("販売額"), "{text}");
    let path = temp.0.join("別名😀.xlsx");
    formats::save(&mut doc, &path).unwrap();
    let package = Package::read(&path).unwrap();
    let values = reference(&package, &part, "val");
    assert_eq!(values.child("f").unwrap().text(), "'別名😀.xlsx'!数値");
    assert_eq!(points(&values), ["10", "20"]);
    let mut reopened = formats::open(&path).unwrap();
    sheets_mut(&mut reopened)[0].ensure_cell(2, 2).input = "75".into();
    sheets_mut(&mut reopened)[0].ensure_cell(1, 4).input = "編集後の題名".into();
    reopened.recalculate();
    assert!(chart_text(&reopened).contains("編集後の題名"));
    formats::save(&mut reopened, &path).unwrap();
    assert_eq!(
        points(&reference(&Package::read(&path).unwrap(), &part, "val")),
        ["75", "20"]
    );
    if let Some(directory) = std::env::var_os("WXELE_CHART_NAMES_ARTIFACTS") {
        std::fs::create_dir_all(&directory).unwrap();
        reopened.active_sheet_name = Some("グラフ".into());
        sheets_mut(&mut reopened)[1].print.fit_width = true;
        sheets_mut(&mut reopened)[1].print.fit_pages = Some([1, 0]);
        formats::save(
            &mut reopened,
            &PathBuf::from(directory).join("名前付き範囲のグラフ.xlsx"),
        )
        .unwrap();
    }
}

#[test]
fn explicit_current_workbook_name_survives_save_as_and_ignores_local_shadow() {
    let temp = Temp::new();
    let (mut doc, part) = fixture(&temp, "棒", "[0]!数値");
    sheets_mut(&mut doc).push(Sheet::new("衝突.XLSX"));
    define(&mut doc, "数値", Some(2), "データ!$C$2:$C$3");
    let path = temp.0.join("衝突.xlsx");
    formats::save(&mut doc, &path).unwrap();
    let saved = Package::read(&path).unwrap();
    let values = reference(&saved, &part, "val");
    assert_eq!(values.child("f").unwrap().text(), "[0]!数値");
    assert_eq!(points(&values), ["10", "20"]);
    let mut reopened = formats::open(&path).unwrap();
    sheets_mut(&mut reopened)[0].ensure_cell(2, 2).input = "75".into();
    reopened.recalculate();
    defined_names::apply(
        &mut reopened,
        Some(&Key {
            name: "数値".into(),
            scope: None,
        }),
        Entry {
            key: Key {
                name: "金額".into(),
                scope: None,
            },
            formula: Some("データ!$B$2:$B$3".into()),
            hidden: false,
        },
    )
    .unwrap();
    formats::save(&mut reopened, &path).unwrap();
    let values = reference(&Package::read(&path).unwrap(), &part, "val");
    assert_eq!(values.child("f").unwrap().text(), "[0]!金額");
    assert_eq!(points(&values), ["75", "20"]);
}

#[test]
fn scoped_names_rename_and_delete_without_switching_to_global_values() {
    let temp = Temp::new();
    let (mut doc, part) = fixture(&temp, "棒", "数値");
    let old = Key {
        name: "数値".into(),
        scope: Some(1),
    };
    defined_names::apply(
        &mut doc,
        Some(&old),
        Entry {
            key: Key {
                name: "支店売上".into(),
                scope: Some(1),
            },
            formula: Some("データ!$C$2:$C$3".into()),
            hidden: false,
        },
    )
    .unwrap();
    let path = temp.0.join("renamed.xlsx");
    formats::save(&mut doc, &path).unwrap();
    let package = Package::read(&path).unwrap();
    let values = reference(&package, &part, "val");
    assert_eq!(values.child("f").unwrap().text(), "支店売上");
    assert_eq!(points(&values), ["100", "200"]);
    defined_names::remove(
        &mut doc,
        &Key {
            name: "支店売上".into(),
            scope: Some(1),
        },
    )
    .unwrap();
    formats::save(&mut doc, &path).unwrap();
    let values = reference(&Package::read(&path).unwrap(), &part, "val");
    assert_eq!(values.child("f").unwrap().text(), "#NAME?");
    assert!(points(&values).is_empty());
}

#[test]
fn offset_names_resize_chart_caches_after_data_and_definition_edits() {
    let temp = Temp::new();
    let (mut doc, part) = fixture(&temp, "折れ線", "可変値");
    let path = temp.0.join("dynamic.xlsx");
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(
        points(&reference(&Package::read(&path).unwrap(), &part, "val")),
        ["10", "20"]
    );
    sheets_mut(&mut doc)[0].ensure_cell(1, 5).input = "3".into();
    doc.recalculate();
    defined_names::apply(
        &mut doc,
        Some(&Key {
            name: "項目".into(),
            scope: None,
        }),
        Entry {
            key: Key {
                name: "項目".into(),
                scope: None,
            },
            formula: Some("データ!$A$2:$A$4".into()),
            hidden: false,
        },
    )
    .unwrap();
    formats::save(&mut doc, &path).unwrap();
    let package = Package::read(&path).unwrap();
    assert_eq!(
        points(&reference(&package, &part, "val")),
        ["10", "20", "30"]
    );
    assert_eq!(
        points(&reference(&package, &part, "cat")),
        ["東京", "大阪", "京都"]
    );
    assert_eq!(
        reference(&package, &part, "val").child("f").unwrap().text(),
        "可変値"
    );
}

#[test]
fn scatter_and_bubble_names_refresh_all_coordinate_caches() {
    for kind in ["散布図", "バブル"] {
        let temp = Temp::new();
        let (mut doc, part) = fixture(&temp, kind, "'元.xlsx'!数値");
        let path = temp.0.join("coordinates.xlsx");
        formats::save(&mut doc, &path).unwrap();
        let package = Package::read(&path).unwrap();
        assert_eq!(points(&reference(&package, &part, "xVal")), ["10", "20"]);
        assert_eq!(points(&reference(&package, &part, "yVal")), ["10", "20"]);
        if kind == "バブル" {
            assert_eq!(
                points(&reference(&package, &part, "bubbleSize")),
                ["100", "200"]
            );
        }
        assert!(chart_text(&doc).contains("動的な題名"));
    }
}

#[test]
fn workbook_name_rename_updates_chart_without_renaming_local_names() {
    let temp = Temp::new();
    let (mut doc, part) = fixture(&temp, "棒", "'元.xlsx'!数値");
    defined_names::apply(
        &mut doc,
        Some(&Key {
            name: "数値".into(),
            scope: None,
        }),
        Entry {
            key: Key {
                name: "金額".into(),
                scope: None,
            },
            formula: Some("データ!$B$2:$B$3".into()),
            hidden: false,
        },
    )
    .unwrap();
    assert!(
        defined_names::list(&doc)
            .unwrap()
            .iter()
            .any(|name| name.key.name == "数値" && name.key.scope == Some(1))
    );
    let path = temp.0.join("changed.xlsx");
    formats::save(&mut doc, &path).unwrap();
    let values = reference(&Package::read(&path).unwrap(), &part, "val");
    assert_eq!(values.child("f").unwrap().text(), "'changed.xlsx'!金額");
    assert_eq!(points(&values), ["10", "20"]);
}

#[test]
fn external_workbook_names_keep_their_cached_values_for_all_excel_extensions() {
    let temp = Temp::new();
    for extension in [
        "xls", "xlsx", "xlsm", "xlsb", "xlt", "xltx", "xltm", "xla", "xlam",
    ] {
        let formula = format!("'外部.{extension}'!数値");
        let (mut doc, part) = fixture(&temp, "棒", &formula);
        let path = temp.0.join(format!("外部参照-{extension}.xlsx"));
        formats::save(&mut doc, &path).unwrap();
        let values = reference(&Package::read(&path).unwrap(), &part, "val");
        assert_eq!(values.child("f").unwrap().text(), formula);
        assert_eq!(points(&values), ["9999", "9999"], "{extension}");
    }
}

#[test]
fn save_as_relocates_self_names_even_when_every_chart_name_is_unsupported() {
    fn replace(root: &mut Element) {
        if root.local() == "f" {
            root.children = vec![formats::Node::Text("'元.xlsx'!数値".into())];
        }
        for child in root.elements_mut() {
            replace(child);
        }
    }
    let temp = Temp::new();
    let (doc, part) = fixture(&temp, "棒", "'元.xlsx'!数値");
    let mut package = doc.package.as_deref().unwrap().clone();
    let mut book = package.get("xl/workbook.xml").unwrap();
    let name = book
        .child_mut("definedNames")
        .unwrap()
        .elements_mut()
        .find(|node| node.attr("name") == Some("数値") && node.attr("localSheetId").is_none())
        .unwrap();
    name.children = vec![formats::Node::Text("SUM(データ!B2:B3)".into())];
    package.put("xl/workbook.xml", &book);
    let mut chart = package.get(&part).unwrap();
    replace(&mut chart);
    package.put(&part, &chart);
    let path = temp.0.join("元.xlsx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let path = temp.0.join("未対応名の別名保存.xlsx");
    formats::save(&mut doc, &path).unwrap();
    let values = reference(&Package::read(&path).unwrap(), &part, "val");
    assert_eq!(
        values.child("f").unwrap().text(),
        "'未対応名の別名保存.xlsx'!数値"
    );
    assert_eq!(points(&values), ["9999", "9999"]);
    assert!(
        formats::open(&path)
            .unwrap()
            .warnings
            .iter()
            .any(|w| w.starts_with("グラフの名前参照: "))
    );
}

#[test]
fn unsupported_named_formulas_keep_cached_values_instead_of_becoming_missing_names() {
    let temp = Temp::new();
    let (doc, part) = fixture(&temp, "棒", "'元.xlsx'!数値");
    let mut package = doc.package.as_deref().unwrap().clone();
    let mut xml = package.get("xl/workbook.xml").unwrap();
    let name = xml
        .child_mut("definedNames")
        .unwrap()
        .elements_mut()
        .find(|node| node.attr("name") == Some("数値") && node.attr("localSheetId").is_none())
        .unwrap();
    name.children = vec![formats::Node::Text("SUM(データ!B2:B3)".into())];
    package.put("xl/workbook.xml", &xml);
    let path = temp.0.join("元.xlsx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    assert!(
        doc.warnings
            .iter()
            .any(|warning| warning.starts_with("グラフの名前参照: ")),
        "{:?}",
        doc.warnings
    );
    let path = temp.0.join("unsupported.xlsx");
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(
        points(&reference(&Package::read(&path).unwrap(), &part, "val")),
        ["9999", "9999"]
    );
}

#[test]
fn scalar_names_update_titles_legends_and_single_point_series() {
    let temp = Temp::new();
    let (mut doc, part) = fixture(&temp, "棒", "'元.xlsx'!数値");
    for (name, formula) in [
        ("題名", "\"定数の題名\""),
        ("系列名", "\"定数の系列名\""),
        ("項目", "データ!$A$2"),
        ("数値", "42"),
    ] {
        defined_names::apply(
            &mut doc,
            Some(&Key {
                name: name.into(),
                scope: None,
            }),
            Entry {
                key: Key {
                    name: name.into(),
                    scope: None,
                },
                formula: Some(formula.into()),
                hidden: false,
            },
        )
        .unwrap();
    }
    let text = chart_text(&doc);
    assert!(
        text.contains("定数の題名") && text.contains("定数の系列名"),
        "{text}"
    );
    let path = temp.0.join("scalar.xlsx");
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(
        points(&reference(&Package::read(&path).unwrap(), &part, "val")),
        ["42"]
    );
    let text = chart_text(&formats::open(&path).unwrap());
    assert!(
        text.contains("定数の題名") && text.contains("定数の系列名"),
        "{text}"
    );
}

#[test]
fn deleted_title_names_show_the_name_error_and_clear_saved_text() {
    let temp = Temp::new();
    let (mut doc, part) = fixture(&temp, "棒", "'元.xlsx'!数値");
    defined_names::remove(
        &mut doc,
        &Key {
            name: "題名".into(),
            scope: None,
        },
    )
    .unwrap();
    let text = chart_text(&doc);
    assert!(text.contains("#NAME?"), "{text}");
    assert!(!text.contains("動的な題名"), "{text}");
    let path = temp.0.join("deleted-title.xlsx");
    formats::save(&mut doc, &path).unwrap();
    let xml = Package::read(&path).unwrap().get(&part).unwrap();
    let title = xml
        .child("chart")
        .unwrap()
        .child("title")
        .unwrap()
        .child("tx")
        .unwrap()
        .child("strRef")
        .unwrap();
    assert_eq!(title.child("f").unwrap().text(), "#NAME?");
    assert!(points(title).is_empty());
}

#[test]
fn oversized_named_ranges_warn_and_preserve_the_last_supported_cache() {
    let temp = Temp::new();
    let (mut doc, part) = fixture(&temp, "棒", "'元.xlsx'!数値");
    defined_names::apply(
        &mut doc,
        Some(&Key {
            name: "数値".into(),
            scope: None,
        }),
        Entry {
            key: Key {
                name: "数値".into(),
                scope: None,
            },
            formula: Some("データ!$B$2:$B$20002".into()),
            hidden: false,
        },
    )
    .unwrap();
    assert!(
        doc.warnings
            .iter()
            .any(|warning| warning.starts_with("グラフの名前参照: "))
    );
    let path = temp.0.join("oversized.xlsx");
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(
        points(&reference(&Package::read(&path).unwrap(), &part, "val")),
        ["10", "20"]
    );
}

#[test]
fn grouped_charts_use_evaluated_named_sources_in_print_layout() {
    const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
    let temp = Temp::new();
    let (doc, part) = fixture(&temp, "棒", "'元.xlsx'!数値");
    let chart = &sheets(&doc)[1].charts[0];
    let bounds = chart
        .anchor
        .as_ref()
        .unwrap()
        .bounds(&sheets(&doc)[1])
        .unwrap();
    let (cx, cy) = (
        ((bounds[2] as f64) * 12700.).round() as u64,
        ((bounds[3] as f64) * 12700.).round() as u64,
    );
    let mut package = doc.package.as_deref().unwrap().clone();
    let drawing = package
        .parts
        .keys()
        .find(|part| part.starts_with("xl/drawings/") && part.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut xml = package.get(&drawing).unwrap();
    let anchor = xml
        .elements_mut()
        .find(|node| node.child("graphicFrame").is_some())
        .unwrap();
    let index = anchor
        .children
        .iter()
        .position(
            |node| matches!(node,formats::Node::Element(node) if node.local()=="graphicFrame"),
        )
        .unwrap();
    let mut frame = anchor.child("graphicFrame").unwrap().clone();
    let mut transform = frame.new_child("xfrm");
    transform.push(
        Element::new("a:off")
            .with("xmlns:a", A)
            .with("x", "0")
            .with("y", "0"),
    );
    transform.push(
        Element::new("a:ext")
            .with("xmlns:a", A)
            .with("cx", &cx.to_string())
            .with("cy", &cy.to_string()),
    );
    let at = frame
        .children
        .iter()
        .position(|node| matches!(node,formats::Node::Element(node) if node.local()=="xfrm"))
        .unwrap();
    frame.children[at] = formats::Node::Element(transform);
    let mut group = anchor.new_child("grpSp");
    let mut properties = group.new_child("nvGrpSpPr");
    properties.push(
        properties
            .new_child("cNvPr")
            .with("id", "9000")
            .with("name", "名前付きグラフのグループ"),
    );
    properties.push(properties.new_child("cNvGrpSpPr"));
    group.push(properties);
    let mut properties = group.new_child("grpSpPr");
    let mut transform = Element::new("a:xfrm").with("xmlns:a", A);
    for (name, first, second) in [
        ("off", 0, 0),
        ("ext", cx, cy),
        ("chOff", 0, 0),
        ("chExt", cx, cy),
    ] {
        let element = Element::new(&format!("a:{name}"));
        transform.push(if name.ends_with("Off") || name == "off" {
            element
                .with("x", &first.to_string())
                .with("y", &second.to_string())
        } else {
            element
                .with("cx", &first.to_string())
                .with("cy", &second.to_string())
        });
    }
    properties.push(transform);
    group.push(properties);
    group.push(frame);
    anchor.children[index] = formats::Node::Element(group);
    package.put(&drawing, &xml);
    let path = temp.0.join("元.xlsx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    assert!(sheets(&doc)[1].charts.is_empty());
    let text = chart_text(&doc);
    assert!(
        text.contains("動的な題名") && text.contains("東京") && text.contains("大阪"),
        "{text}"
    );
    assert!(!text.contains("古いキャッシュ"), "{text}");
    let path = temp.0.join("grouped.xlsx");
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(
        points(&reference(&Package::read(&path).unwrap(), &part, "val")),
        ["10", "20"]
    );
}

#[test]
fn builtin_local_names_do_not_fall_back_to_a_same_named_global_definition() {
    let temp = Temp::new();
    let (doc, part) = fixture(&temp, "棒", "'データ'!Print_Area");
    let mut package = doc.package.as_deref().unwrap().clone();
    let mut book = package.get("xl/workbook.xml").unwrap();
    let names = book.child_mut("definedNames").unwrap();
    names.push(
        names
            .value_child("definedName", "データ!$C$2:$C$3")
            .with("name", "Print_Area"),
    );
    names.push(
        names
            .value_child("definedName", "データ!$B$2:$B$3")
            .with("name", "_xlnm.Print_Area")
            .with("localSheetId", "0"),
    );
    package.put("xl/workbook.xml", &book);
    let path = temp.0.join("元.xlsx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    assert!(
        doc.warnings
            .iter()
            .any(|warning| warning.starts_with("グラフの名前参照: ")),
        "{:?}",
        doc.warnings
    );
    let path = temp.0.join("builtin.xlsx");
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(
        points(&reference(&Package::read(&path).unwrap(), &part, "val")),
        ["9999", "9999"]
    );
    let mut package = Package::read(&path).unwrap();
    let mut xml = package.get(&part).unwrap();
    let plot = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    let group = plot
        .elements_mut()
        .find(|node| node.local().ends_with("Chart"))
        .unwrap();
    group
        .child_mut("ser")
        .unwrap()
        .child_mut("val")
        .unwrap()
        .child_mut("numRef")
        .unwrap()
        .child_mut("f")
        .unwrap()
        .children = vec![formats::Node::Text("'グラフ'!Print_Area".into())];
    package.put(&part, &xml);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    assert!(
        !doc.warnings
            .iter()
            .any(|warning| warning.starts_with("グラフの名前参照: ")),
        "{:?}",
        doc.warnings
    );
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(
        points(&reference(&Package::read(&path).unwrap(), &part, "val")),
        ["100", "200"]
    );
}

fn marked_fixture(temp: &Temp, kind: &str, values: &str) -> (Document, String) {
    let (doc, part) = fixture(temp, kind, values);
    let mut package = doc.package.as_deref().unwrap().clone();
    let mut xml = package.get(&part).unwrap();
    let plot = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    let member = plot
        .elements_mut()
        .find(|node| node.local().ends_with("Chart"))
        .unwrap()
        .child_mut("ser")
        .unwrap();
    let mut point = member.new_child("dPt").with("keep", "点の書式");
    point.push(point.new_child("idx").with("val", "1"));
    let mut fill = member.new_child("spPr");
    let mut solid = Element::new("a:solidFill");
    solid.push(Element::new("a:srgbClr").with("val", "AD3297"));
    fill.push(solid);
    point.push(fill);
    member.children.retain(|node| !matches!(node, formats::Node::Element(node) if node.local() == "dPt" && node.child("idx").and_then(|index| index.attr("val")) == Some("1")));
    let at = member.children.iter().position(|node| matches!(node, formats::Node::Element(node) if matches!(node.local(), "dLbls" | "cat" | "val" | "xVal" | "yVal"))).unwrap_or(member.children.len());
    member.children.insert(at, formats::Node::Element(point));
    let field = if matches!(kind, "散布図" | "バブル") {
        "yVal"
    } else {
        "val"
    };
    member
        .child_mut(field)
        .unwrap()
        .child_mut("numRef")
        .unwrap()
        .child_mut("f")
        .unwrap()
        .children
        .push(formats::Node::Raw("<!--名前を保持-->".into()));
    let mut extensions = member
        .child("extLst")
        .cloned()
        .unwrap_or_else(|| member.new_child("extLst"));
    let mut extension = member
        .new_child("ext")
        .with("uri", "urn:wxele:opaque-chart-data");
    let mut opaque = Element::new("o:payload").with("xmlns:o", "urn:wxele:opaque-chart-data");
    opaque.push(Element::value("o:f", "データ!$B$2:$B$3"));
    extension.push(opaque);
    extensions.push(extension);
    member.remove("extLst");
    member.push(extensions);
    package.put(&part, &xml);
    let path = temp.0.join("元.xlsx");
    package.write(&path).unwrap();
    (formats::open(&path).unwrap(), part)
}
fn marked_point(package: &Package, part: &str) -> Option<u32> {
    let xml = package.get(part).unwrap();
    let plot = xml.child("chart").unwrap().child("plotArea").unwrap();
    let member = plot
        .elements()
        .find(|node| node.local().ends_with("Chart"))
        .unwrap()
        .child("ser")
        .unwrap();
    let opaque = member
        .child("extLst")
        .unwrap()
        .elements()
        .find(|entry| entry.attr("uri") == Some("urn:wxele:opaque-chart-data"))
        .unwrap()
        .child("payload")
        .unwrap();
    assert_eq!(opaque.child("f").unwrap().text(), "データ!$B$2:$B$3");
    member
        .elements()
        .find(|point| point.local() == "dPt" && point.attr("keep") == Some("点の書式"))
        .map(|point| {
            assert_eq!(point.attr("keep"), Some("点の書式"));
            point
                .child("idx")
                .unwrap()
                .attr("val")
                .unwrap()
                .parse()
                .unwrap()
        })
}
#[test]
fn named_chart_row_edits_keep_formulas_scope_and_point_styles() {
    use wxele::sheet_edit::{self, Action, Axis};
    for kind in [
        "棒",
        "横棒",
        "折れ線",
        "面",
        "レーダー",
        "円",
        "ドーナツ",
        "散布図",
        "バブル",
    ] {
        let temp = Temp::new();
        let (mut doc, part) = marked_fixture(&temp, kind, "数値");
        sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 3, 1).unwrap();
        assert_eq!(
            marked_point(doc.package.as_deref().unwrap(), &part),
            Some(2),
            "{kind}"
        );
        let field = if matches!(kind, "散布図" | "バブル") {
            "yVal"
        } else {
            "val"
        };
        let saved = reference(doc.package.as_deref().unwrap(), &part, field);
        assert_eq!(saved.child("f").unwrap().text(), "数値");
        assert_eq!(
            saved
                .child("numCache")
                .unwrap()
                .child("ptCount")
                .unwrap()
                .attr("val"),
            Some("3")
        );
        let values = points(&saved);
        assert!(
            values.contains(&"100".into()) && values.contains(&"200".into()),
            "{kind}: {values:?}"
        );
        if let Some(directory) = std::env::var_os("WXELE_NAMED_CHART_EDITS_ARTIFACTS") {
            let directory = PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            let mut exported = doc.clone();
            exported.active_sheet_name = Some("グラフ".into());
            formats::save(
                &mut exported,
                &directory.join(format!("行挿入直後-{kind}.xlsx")),
            )
            .unwrap();
        }
        let path = temp.0.join("元.xlsx");
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        assert!(
            String::from_utf8(doc.package.as_ref().unwrap().parts[&part].clone())
                .unwrap()
                .contains("<!--名前を保持-->")
        );
        sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Delete, 3, 1).unwrap();
        assert_eq!(
            marked_point(doc.package.as_deref().unwrap(), &part),
            Some(1),
            "{kind}"
        );
        if let Some(directory) = std::env::var_os("WXELE_NAMED_CHART_EDITS_ARTIFACTS") {
            let directory = PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            formats::save(
                &mut doc,
                &directory.join(format!("名前参照の行編集-{kind}.xlsx")),
            )
            .unwrap();
        }
    }
}
#[test]
fn named_chart_column_edits_and_deleted_local_name_do_not_rebind_to_global() {
    use wxele::sheet_edit::{self, Action, Axis};
    let temp = Temp::new();
    let (mut doc, part) = marked_fixture(&temp, "棒", "数値");
    sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Insert, 2, 1).unwrap();
    assert_eq!(
        marked_point(doc.package.as_deref().unwrap(), &part),
        Some(1)
    );
    assert_eq!(
        points(&reference(doc.package.as_deref().unwrap(), &part, "val")),
        ["100", "200"]
    );
    sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Delete, 2, 1).unwrap();
    sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Delete, 3, 1).unwrap();
    let saved = reference(doc.package.as_deref().unwrap(), &part, "val");
    assert_eq!(saved.child("f").unwrap().text(), "数値");
    assert!(points(&saved).is_empty());
    assert_eq!(marked_point(doc.package.as_deref().unwrap(), &part), None);
    let local = defined_names::list(&doc)
        .unwrap()
        .into_iter()
        .find(|entry| entry.key.name == "数値" && entry.key.scope == Some(1))
        .unwrap();
    assert_eq!(
        local.formula.as_deref().unwrap().trim_start_matches('='),
        "#REF!"
    );
    let path = temp.0.join("元.xlsx");
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    assert!(
        points(&reference(
            reopened.package.as_deref().unwrap(),
            &part,
            "val"
        ))
        .is_empty()
    );
}
#[test]
fn dynamic_named_chart_window_recomputes_after_row_insertion() {
    use wxele::sheet_edit::{self, Action, Axis};
    let temp = Temp::new();
    let (mut doc, part) = marked_fixture(&temp, "棒", "可変値");
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 3, 1).unwrap();
    let saved = reference(doc.package.as_deref().unwrap(), &part, "val");
    assert_eq!(saved.child("f").unwrap().text(), "可変値");
    assert_eq!(
        saved
            .child("numCache")
            .unwrap()
            .child("ptCount")
            .unwrap()
            .attr("val"),
        Some("2")
    );
    assert!(points(&saved).contains(&"10".into()));
    assert!(!points(&saved).contains(&"20".into()));
    assert_eq!(marked_point(doc.package.as_deref().unwrap(), &part), None);
}
#[test]
fn deleting_all_named_chart_points_clears_cache_and_keeps_name_formula() {
    use wxele::sheet_edit::{self, Action, Axis};
    let temp = Temp::new();
    let (mut doc, part) = marked_fixture(&temp, "円", "数値");
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Delete, 2, 2).unwrap();
    let saved = reference(doc.package.as_deref().unwrap(), &part, "val");
    assert_eq!(saved.child("f").unwrap().text(), "数値");
    assert!(points(&saved).is_empty());
    assert_eq!(marked_point(doc.package.as_deref().unwrap(), &part), None);
}

#[test]
fn qualified_chart_names_keep_their_scope_across_column_edits_and_save_as() {
    use wxele::sheet_edit::{self, Action, Axis};
    for (formula, expected) in [
        ("'元.xlsx'!数値", ["10", "20"]),
        ("グラフ!数値", ["100", "200"]),
    ] {
        let temp = Temp::new();
        let (mut doc, part) = marked_fixture(&temp, "棒", formula);
        sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Insert, 2, 1).unwrap();
        let saved = reference(doc.package.as_deref().unwrap(), &part, "val");
        assert_eq!(saved.child("f").unwrap().text(), formula);
        assert_eq!(points(&saved), expected);
        let path = temp.0.join("列挿入後.xlsx");
        formats::save(&mut doc, &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let saved = reference(doc.package.as_deref().unwrap(), &part, "val");
        assert_eq!(
            saved.child("f").unwrap().text(),
            formula.replace("元.xlsx", "列挿入後.xlsx")
        );
        assert_eq!(points(&saved), expected);
    }
}
