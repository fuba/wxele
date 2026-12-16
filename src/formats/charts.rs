use super::xlsx::{encode_xstring, encode_xstring_attribute};
use super::*;
use crate::date_format::DateSystem;
use crate::header_footer::decode_xml_text as decode_xstring;
use std::collections::BTreeSet;
const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
pub(super) const CHART_2010: &str = "http://schemas.microsoft.com/office/drawing/2007/8/2/chart";
pub(super) const INVERT_SOLID_FILL_EXT: &str = "{6F2FDCE9-48DA-4B69-8628-5D25D57E5C99}";
const DATA_DISPLAY_EXT: &str = "{56B9EC1D-385E-4148-901F-78D8002777C0}";
const CHART_2017: &str = "http://schemas.microsoft.com/office/drawing/2017/03/chart";
const HIDDEN_DISPLAY_UNIT_LABEL_URI: &str = "urn:wxele:hidden-display-unit-label:1";
const CHART_PRINT_FEED_URI: &str = "urn:wxele:chart-print-feed:1";

#[derive(Default)]
pub(crate) struct ChartTextLanguages {
    pub heading: Option<String>,
    pub category: Option<String>,
    pub value: Option<String>,
    pub secondary: Option<String>,
    pub secondary_category: Option<String>,
    pub legend: Option<String>,
}

pub(crate) fn chart_text_languages(chart: &Chart) -> (Option<String>, ChartTextLanguages) {
    let Some(root) = chart
        .render_source_xml()
        .and_then(|xml| super::xml::parse(xml).ok())
    else {
        return (None, ChartTextLanguages::default());
    };
    let main = root.child_ns("chart", C);
    let plot = main.and_then(|main| main.child_ns("plotArea", C));
    let group = plot.and_then(primary_chart_group);
    let secondary_axis = chart
        .shared_axis_series
        .iter()
        .find_map(|series| series.secondary_axis.as_ref());
    let axis_by_id = |id: u32| {
        plot?.elements().find(|axis| {
            axis.namespace_uri() == Some(C)
                && matches!(axis.local(), "catAx" | "dateAx" | "valAx")
                && axis
                    .child_ns("axId", C)
                    .and_then(|node| node.attr("val"))
                    .and_then(|value| value.trim().parse::<u32>().ok())
                    == Some(id)
        })
    };
    let secondary = secondary_axis
        .and_then(|axis| axis.source_id)
        .and_then(axis_by_id);
    let secondary_category = chart
        .secondary_category_axis()
        .and_then(|axis| axis.category_source_id)
        .and_then(axis_by_id);
    let title_language = |parent: Option<&Element>| {
        let title = parent?.child_ns("title", C)?;
        title
            .child_ns("tx", C)
            .and_then(|tx| tx.child_ns("rich", C))
            .and_then(chart_paragraph_language)
            .or_else(|| title.child_ns("txPr", C).and_then(chart_paragraph_language))
            .map(str::to_owned)
    };
    let default = root.child_ns("txPr", C).and_then(chart_paragraph_language);
    (
        default.map(str::to_owned),
        ChartTextLanguages {
            heading: title_language(main),
            category: title_language(group.and_then(|group| chart_axis(plot, group, false))),
            value: title_language(group.and_then(|group| chart_axis(plot, group, true))),
            secondary: title_language(secondary),
            secondary_category: title_language(secondary_category),
            legend: main
                .and_then(|main| main.child_ns("legend", C))
                .and_then(|legend| legend.child_ns("txPr", C))
                .and_then(chart_paragraph_language)
                .map(str::to_owned),
        },
    )
}

fn chart_paragraph_language(body: &Element) -> Option<&str> {
    let paragraph = body.child_ns("p", A)?;
    let properties = paragraph
        .child_ns("pPr", A)
        .and_then(|properties| properties.child_ns("defRPr", A));
    properties
        .and_then(|properties| properties.attr("lang"))
        .or_else(|| paragraph.child_ns("endParaRPr", A)?.attr("lang"))
        .map(str::trim)
        .filter(|language| !language.is_empty())
}

fn chart_value(element: &Element) -> String {
    decode_xstring(&element.text())
}

#[test]
fn chart_numeric_format_literals_round_trip_and_format_labels() {
    let xml = format!(
        r#"<c:valAx xmlns:c="{C}"><c:numFmt formatCode='0" 件_xD83D__xDE42_ _x005F_x0041_"' sourceLinked="0"/></c:valAx>"#
    );
    let mut axis = super::xml::parse(xml.as_bytes()).unwrap();
    let expected = r#"0" 件🙂 _x0041_""#;
    assert_eq!(axis_number_format(&axis).as_deref(), Some(expected));
    write_axis_number_format(&mut axis, expected, false);
    let axis = super::xml::parse(&axis.bytes()).unwrap();
    assert_eq!(axis_number_format(&axis).as_deref(), Some(expected));
    let cache = super::xml::parse(br#"<numCache><formatCode>0" _xD83D__xDE42_ _x005F_x0041_"</formatCode><pt idx="0"><v> 7 </v></pt></numCache>"#).unwrap();
    let (labels, numbers) =
        chart_category_points(&cache, 1, crate::date_format::DateSystem::default()).unwrap();
    assert_eq!(labels[&0], "7 🙂 _x0041_");
    assert_eq!(numbers.unwrap().points[&0], "7");
}

#[test]
fn chart_numeric_cache_normalizes_xml_spacing_around_values_and_errors() {
    let cache = super::xml::parse(
        b"<numLit><ptCount val=' 6 '/><pt idx='0'><v>\n 12.5\t</v></pt>\
          <pt idx='1'><v> #N/A </v></pt><pt idx='2'><v> \n </v></pt>\
          <pt idx='3'/><pt idx=' 4 '><v>23</v></pt><pt idx='9'><v>99</v></pt></numLit>",
    )
    .unwrap();
    let values = chart_numeric_points(&cache, None).unwrap();
    assert_eq!(values.count, 6);
    assert_eq!(
        values.points,
        BTreeMap::from([
            (0, "12.5".into()),
            (1, "#N/A".into()),
            (2, String::new()),
            (3, String::new()),
            (4, "23".into()),
        ])
    );
    let (labels, _) =
        chart_category_points(&cache, 6, crate::date_format::DateSystem::default()).unwrap();
    assert_eq!(labels[&3], "");
    assert_eq!(labels[&4], "23");
    assert!(!labels.contains_key(&9));
    let referenced = chart_numeric_points(&cache, Some(10)).unwrap();
    assert_eq!(referenced.count, 10);
    assert_eq!(referenced.points[&9], "99");
}

#[test]
fn multilevel_chart_cache_preserves_point_positions_and_ignores_foreign_nodes() {
    let xml = format!(
        r#"<c:multiLvlStrRef xmlns:c="{C}" xmlns:x="urn:example">
          <c:f>'参照先'!$A$1:$B$3</c:f>
          <c:multiLvlStrCache>
            <c:lvl>
              <c:pt idx=" 0 "><x:v>foreign</x:v><c:v>東京</c:v></c:pt>
              <x:pt idx="1"><c:v>foreign</c:v></x:pt>
              <c:pt idx="2"><c:v>大阪</c:v></c:pt>
            </c:lvl>
            <x:lvl><c:pt idx="0"><c:v>foreign</c:v></c:pt></x:lvl>
            <c:lvl><c:pt idx="0"><c:v>日本</c:v></c:pt></c:lvl>
          </c:multiLvlStrCache>
        </c:multiLvlStrRef>"#
    );
    let reference = super::xml::parse(xml.as_bytes()).unwrap();
    let levels = chart_category_levels(&reference, 3, None, None).unwrap();
    assert_eq!(
        levels.labels_for_workbook(&[], true),
        [vec!["日本", "東京"], vec!["", ""], vec!["", "大阪"]]
    );
}

#[test]
fn chart_series_and_category_cache_round_trip_escaped_text() {
    let sheet = Sheet::new("売上");
    let mut series = super::xml::parse(format!(r#"<c:ser xmlns:c="{C}"><c:tx><c:v>東京_x000D__xD83D__xDE42__x005F_x0041_</c:v></c:tx></c:ser>"#).as_bytes()).unwrap();
    let name = "東京\r🙂_x0041_";
    assert_eq!(read_series_name(&series, &sheet, 0), name);
    write_chart_series_name(&mut series, &sheet, name, Some("A1")).unwrap();
    let reopened = super::xml::parse(&series.bytes()).unwrap();
    assert_eq!(read_series_name(&reopened, &sheet, 0), name);
    let mut cache = reopened
        .child("tx")
        .unwrap()
        .child("strRef")
        .unwrap()
        .child("strCache")
        .unwrap()
        .clone();
    let values = |text: &str| vec![Some(text.to_owned())];
    assert!(!rewrite_chart_cache(
        &mut cache,
        values(name),
        false,
        Element::new
    ));
    let category = " 東日本\rか\u{3099} _x000D_ ";
    assert!(rewrite_chart_cache(
        &mut cache,
        values(category),
        false,
        Element::new
    ));
    let cache = super::xml::parse(&cache.bytes()).unwrap();
    let (labels, _) =
        chart_category_points(&cache, 1, crate::date_format::DateSystem::default()).unwrap();
    assert_eq!(labels[&0], category);
}
// Only the transient rendering XML carries this hint. numLit has no source
// range from which a square multi-level category layout can infer direction.
const RENDER_POINTS_BY_ROW: &str = "wxeleRenderPointsByRow";
const AXIS_LABEL_POSITION_URI: &str = "urn:wxele:axis-label-position:1";

fn rendering_xml(chart: &Chart) -> Option<Element> {
    let mut xml = super::xml::parse(chart.render_source_xml()?).ok()?;
    if !chart.named_source_current() && !chart.named_references.is_empty() {
        refresh_named_references(&mut xml, &chart.named_references, &[], true);
    }
    Some(xml)
}

#[test]
fn named_cache_respects_formula_namespace_and_preserves_extensions() {
    use crate::chart_names::Value;
    let sheets = [Sheet::new("売上")];
    let values = BTreeMap::from([
        ("明細".to_string(), Value::Range {
            sheet: "売上".into(),
            area: (1, 1, 2, 1),
        }),
        ("単価".to_string(), Value::Scalar {
            value: "120".into(),
            numeric: true,
        }),
    ]);
    let parse = |children: &str| {
        super::xml::parse(format!(
            r#"<c:numRef xmlns:c="{C}" xmlns:c15="{C15}">{children}</c:numRef>"#
        ).as_bytes()).unwrap()
    };
    let mut foreign = parse("<c15:f>明細</c15:f>");
    assert!(!refresh_named_references(&mut foreign, &values, &sheets, true));
    assert_eq!(foreign.child_ns("f", C15).unwrap().text(), "明細");

    let mut display = parse("<c:f>単価</c:f><c15:numCache/>");
    assert!(refresh_named_references(&mut display, &values, &sheets, true));
    assert_eq!(display.local(), "numLit");
    let point = display.child_ns("pt", C).unwrap();
    assert_eq!(point.child_ns("v", C).unwrap().text(), "120");

    let mut reference = parse(
        r#"<c:f>単価</c:f><c:extLst><c:ext uri="keep"/></c:extLst>"#,
    );
    assert!(refresh_named_references(&mut reference, &values, &sheets, false));
    let bytes = reference.bytes();
    let reopened = super::xml::parse(&bytes).unwrap();
    assert_eq!(
        reopened.elements().map(|e| e.local()).collect::<Vec<_>>(),
        ["f", "numCache", "extLst"]
    );
    let cache = reopened.child_ns("numCache", C).unwrap();
    let point = cache.child_ns("pt", C).unwrap();
    assert_eq!(point.child_ns("v", C).unwrap().text(), "120");
    let ext = reopened.child_ns("extLst", C).unwrap().child_ns("ext", C).unwrap();
    assert_eq!(ext.attr("uri"), Some("keep"));
}

pub(crate) fn refresh_named_references(
    root: &mut Element,
    values: &BTreeMap<String, crate::chart_names::Value>,
    sheets: &[Sheet],
    render: bool,
) -> bool {
    use crate::chart_names::{Value, body};
    let mut changed = false;
    for child in root.elements_mut() {
        changed |= refresh_named_references(child, values, sheets, render);
    }
    changed |= refresh_named_category_levels(root, values, sheets, render);
    let (cache_name, namespace) = match (root.local(), root.namespace_uri()) {
        ("numRef", Some(C)) => ("numCache", C),
        ("strRef", Some(C)) => ("strCache", C),
        ("datalabelsRange", Some(C15)) => ("dlblRangeCache", C15),
        _ => return changed,
    };
    let Some(value) = root
        .child_ns("f", namespace)
        .and_then(|formula| values.get(body(&formula.text())))
    else {
        return changed;
    };
    if let Value::Range { sheet, .. } = value {
        if let Some(source) = sheets.iter().find(|s| sheet_names_match(&s.name, sheet)) {
            if cache_name != "dlblRangeCache" {
                let original = root.child_ns("f", C).unwrap().children.clone();
                root.child_ns_mut("f", C).unwrap().children =
                    vec![Node::Text(value.formula().unwrap())];
                changed |= refresh_reference_cache(root, source);
                root.child_ns_mut("f", C).unwrap().children = original;
            } else if let Value::Range {
                area: (a, b, z, d), ..
            } = value
                && (*a == *z || *b == *d)
                && (*z - *a).max(*d - *b) < 10_000
            {
                let points = if b == d {
                    (*a..=*z)
                        .map(|r| {
                            source
                                .cell(r, *b)
                                .map_or(String::new(), |c| c.display.clone())
                        })
                        .collect::<Vec<_>>()
                } else {
                    (*b..=*d)
                        .map(|c| {
                            source
                                .cell(*a, c)
                                .map_or(String::new(), |c| c.display.clone())
                        })
                        .collect()
                };
                changed |= named_cache(
                    root,
                    cache_name,
                    points.into_iter().map(Some).collect(),
                    false,
                );
            }
        }
    } else {
        let points = value
            .literal_points()
            .map(|points| {
                points
                    .iter()
                    .map(|point| {
                        (cache_name != "numCache" || point.numeric || point.error)
                            .then(|| point.value.clone())
                    })
                    .collect()
            })
            .unwrap_or_default();
        changed |= named_cache(root, cache_name, points, cache_name == "numCache");
    }
    if render && let Some(formula) = value.formula() {
        let node = root.child_ns_mut("f", namespace).unwrap();
        node.children
            .retain(|child| !matches!(child, Node::Text(_)));
        node.children.push(Node::Text(formula));
        changed = true;
    }
    if render
        && matches!(value, Value::Scalar { .. } | Value::Array { .. })
        && matches!(root.local(), "numRef" | "strRef")
    {
        let literal = if root.local() == "numRef" {
            "numLit"
        } else {
            "strLit"
        };
        if let Some(cache) = root.child_ns(cache_name, namespace).cloned() {
            root.name = root.new_child(literal).name;
            root.children = cache.children;
            if literal == "numLit" {
                root.set(
                    RENDER_POINTS_BY_ROW,
                    if value.points_by_row().unwrap_or(true) {
                        "1"
                    } else {
                        "0"
                    },
                );
            }
            changed = true;
        }
    }
    changed
}

fn refresh_named_category_levels(
    series: &mut Element,
    values: &BTreeMap<String, crate::chart_names::Value>,
    sheets: &[Sheet],
    render: bool,
) -> bool {
    use crate::chart_names::{Value, body};
    if series.local() != "ser" || series.namespace_uri() != Some(C) {
        return false;
    }
    let Some(formula) = series
        .child_ns("cat", C)
        .and_then(|cat| cat.child_ns("multiLvlStrRef", C))
        .and_then(|reference| reference.child_ns("f", C))
        .map(Element::text)
    else {
        return false;
    };
    let Some(value) = values.get(body(&formula)).cloned().or_else(|| {
        let (sheet, area) = qualified_chart_area(&formula)?;
        Some(Value::Range { sheet, area })
    }) else {
        return false;
    };
    let literal_points = value.literal_points();
    let mut cache = None;
    if let Some(points) = &literal_points {
        let reference = series
            .child_ns("cat", C)
            .unwrap()
            .child_ns("multiLvlStrRef", C)
            .unwrap();
        let mut next = reference
            .child_ns("multiLvlStrCache", C)
            .cloned()
            .unwrap_or_else(|| reference.new_child("multiLvlStrCache"));
        next.remove_ns("lvl", C);
        next.remove_ns("ptCount", C);
        let count = next
            .new_child("ptCount")
            .with("val", &points.len().to_string());
        let mut level = next.new_child("lvl");
        for (index, point) in points.iter().enumerate() {
            let mut node = level.new_child("pt").with("idx", &index.to_string());
            node.push(node.value_child("v", &encode_xstring(&point.value)));
            level.push(node);
        }
        next.children
            .splice(0..0, [Node::Element(count), Node::Element(level)]);
        cache = Some(next);
    }
    if let Value::Range { sheet, .. } = &value
        && let Some(source) = sheets
            .iter()
            .find(|source| sheet_names_match(&source.name, sheet))
    {
        let mut staged = series.clone();
        let literal_values = staged
            .child_ns("val", C)
            .and_then(|data| data.child_ns("numRef", C))
            .and_then(|reference| reference.child_ns("f", C))
            .and_then(|formula| {
                let value = values.get(body(&formula.text()))?;
                Some((
                    value.literal_points()?.len() as u32,
                    value.points_by_row().unwrap_or(true),
                ))
            });
        for field in ["cat", "val"] {
            if let Some(reference) = staged.child_ns_mut(field, C).and_then(|data| {
                data.elements_mut().find(|node| {
                    node.namespace_uri() == Some(C)
                        && matches!(node.local(), "multiLvlStrRef" | "numRef" | "strRef")
                })
            }) && let Some(formula) = reference.child_ns_mut("f", C)
                && let Some(resolved) = values.get(body(&formula.text())).and_then(Value::formula)
            {
                formula
                    .children
                    .retain(|node| !matches!(node, Node::Text(_)));
                formula.children.push(Node::Text(resolved));
            }
        }
        if refresh_category_levels_with_values(&mut staged, source, sheets, literal_values) {
            cache = staged
                .child_ns("cat", C)
                .and_then(|cat| cat.child_ns("multiLvlStrRef", C))
                .and_then(|reference| reference.child_ns("multiLvlStrCache", C))
                .cloned();
        }
    }
    let reference = series
        .child_ns_mut("cat", C)
        .unwrap()
        .child_ns_mut("multiLvlStrRef", C)
        .unwrap();
    let mut changed = false;
    if matches!(value, Value::Error(_)) {
        let mut empty = reference
            .child_ns("multiLvlStrCache", C)
            .cloned()
            .unwrap_or_else(|| reference.new_child("multiLvlStrCache"));
        empty.remove_ns("lvl", C);
        empty.remove_ns("ptCount", C);
        empty.children.insert(
            0,
            Node::Element(empty.new_child("ptCount").with("val", "0")),
        );
        cache = Some(empty);
    }
    if let Some(cache) = cache {
        reference.remove_ns("multiLvlStrCache", C);
        let at = reference.children.iter().position(|node| matches!(node, Node::Element(node) if node.local() == "extLst" && node.namespace_uri() == Some(C))).unwrap_or(reference.children.len());
        reference.children.insert(at, Node::Element(cache));
        changed = true;
    }
    if render && let Some(resolved) = value.formula() {
        let formula = reference.child_ns_mut("f", C).unwrap();
        formula
            .children
            .retain(|node| !matches!(node, Node::Text(_)));
        formula.children.push(Node::Text(resolved));
        changed = true;
    }
    if render && let Some(points) = literal_points {
        let mut literal = reference.new_child("strLit");
        literal.push(
            literal
                .new_child("ptCount")
                .with("val", &points.len().to_string()),
        );
        for (index, point) in points.iter().enumerate() {
            let mut node = literal.new_child("pt").with("idx", &index.to_string());
            node.push(node.value_child("v", &encode_xstring(&point.value)));
            literal.push(node);
        }
        reference.name = literal.name;
        reference.children = literal.children;
        changed = true;
    }
    changed
}

pub(crate) fn sync_named_metadata(
    chart: &mut Chart,
    view: &Element,
    date_system: crate::date_format::DateSystem,
) {
    let Some(source) = chart
        .source_xml
        .as_deref()
        .and_then(|bytes| super::xml::parse(bytes).ok())
    else {
        return;
    };
    let groups = |xml: &Element| {
        xml.child("chart")
            .and_then(|c| c.child("plotArea"))
            .and_then(primary_chart_group)
            .cloned()
    };
    let (Some(original), Some(group)) = (groups(&source), groups(view)) else {
        return;
    };
    let has_name = |root: &Element| -> bool {
        fn contains(root: &Element, refs: &BTreeMap<String, crate::chart_names::Value>) -> bool {
            (root.local() == "f" && refs.contains_key(crate::chart_names::body(&root.text())))
                || root.elements().any(|child| contains(child, refs))
        }
        contains(root, &chart.named_references)
    };
    let originals: Vec<_> = original.elements().filter(|e| e.local() == "ser").collect();
    let rendered: Vec<_> = group.elements().filter(|e| e.local() == "ser").collect();
    let mut updates = Vec::new();
    for (index, (raw, series)) in originals.iter().zip(&rendered).enumerate() {
        let name = raw
            .child("tx")
            .filter(|tx| has_name(tx))
            .map(|_| read_series_name(series, &Sheet::new(""), index));
        let labels = raw
            .elements()
            .find(|node| node.local() == "extLst")
            .filter(|ext| has_name(ext))
            .map(|_| read_styled_pie_labels(&group, Some(series), None, None, &BTreeMap::new()));
        let errors = raw
            .elements()
            .any(|node| node.local() == "errBars" && has_name(node))
            .then(|| {
                let axis = if group.local() == "barChart"
                    && group.child("barDir").and_then(|d| d.attr("val")) == Some("bar")
                {
                    "x"
                } else {
                    "y"
                };
                (
                    read_series_error_bars(series, &BTreeMap::new(), axis, axis, false)
                        .and_then(|bars| bars.custom),
                    read_series_error_bars(series, &BTreeMap::new(), "x", "y", false)
                        .and_then(|bars| bars.custom),
                )
            });
        updates.push((name, labels, errors));
    }
    let mut dummy = Sheet::new("");
    dummy.date_system = date_system;
    let fresh = view
        .child("chart")
        .and_then(|root| {
            root.child("plotArea").and_then(|plot| {
                primary_chart_group(plot).map(|primary| {
                    read_shared_axis_series(
                        root,
                        Some(plot),
                        primary,
                        &dummy,
                        &BTreeMap::new(),
                        None,
                        false,
                    )
                })
            })
        })
        .unwrap_or_default();
    let original_plot = source
        .child("chart")
        .and_then(|root| root.child("plotArea"));
    let shared_updates: Vec<_> = chart
        .shared_axis_series
        .iter()
        .map(|member| {
            let group = original_plot?.elements().nth(member.plot_group)?;
            if !has_name(group) {
                return None;
            }
            Some(
                fresh
                    .iter()
                    .find(|next| {
                        next.plot_group == member.plot_group && next.source_id == member.source_id
                    })
                    .and_then(|next| next.source.clone()),
            )
        })
        .collect();
    for (index, series) in chart.series.iter_mut().enumerate() {
        let edits = chart.edits.series.get(&index);
        let original = chart
            .edits
            .series_order
            .as_ref()
            .and_then(|order| order.get(index))
            .copied()
            .flatten()
            .or_else(|| edits.and_then(|e| e.source_template))
            .unwrap_or(index);
        let Some((name, labels, errors)) = updates.get(original) else {
            continue;
        };
        if !edits.is_some_and(|e| e.name)
            && let Some(name) = name
        {
            series.name.clone_from(name);
        }
        if let (Some(labels), Some(current)) = (labels, series.data_labels.as_mut()) {
            current.cell_range = labels.cell_range.clone();
            current.cell_cache.clone_from(&labels.cell_cache);
        }
        if let Some((vertical, horizontal)) = errors {
            if !edits.is_some_and(|e| e.error_bars)
                && let Some(current) = series.error_bars.as_mut()
            {
                current.custom = vertical.clone();
            }
            if !edits.is_some_and(|e| e.x_error_bars)
                && let Some(current) = series.x_error_bars.as_mut()
            {
                current.custom = horizontal.clone();
            }
        }
    }
    if matches!(chart.kind.as_str(), "円" | "ドーナツ") {
        if let Some((_, Some(labels), _)) = updates.first() {
            chart.pie.labels.cell_range = labels.cell_range.clone();
            chart.pie.labels.cell_cache.clone_from(&labels.cell_cache);
        }
        for (index, ring) in chart.pie.doughnut_rings.iter_mut().enumerate() {
            if let Some((name, labels, _)) = updates.get(index + 1) {
                if !chart.edits.pie_ring_names.contains(&(index + 1))
                    && let Some(name) = name
                {
                    ring.name.clone_from(name);
                }
                if let Some(labels) = labels {
                    ring.labels.cell_range = labels.cell_range.clone();
                    ring.labels.cell_cache.clone_from(&labels.cell_cache);
                }
            }
        }
    }
    for (member, update) in chart.shared_axis_series.iter_mut().zip(shared_updates) {
        if let Some(source) = update {
            member.source = source;
        }
    }
}

fn named_cache(
    reference: &mut Element,
    name: &str,
    values: Vec<Option<String>>,
    numeric: bool,
) -> bool {
    let namespace = if name == "dlblRangeCache" { C15 } else { C };
    let mut cache = reference
        .child_ns(name, namespace)
        .cloned()
        .unwrap_or_else(|| reference.new_child(name));
    if !rewrite_chart_cache(&mut cache, values, numeric, new_default_chart_node) {
        return false;
    }
    install_reference_cache(reference, name, namespace, cache);
    true
}

fn install_reference_cache(reference: &mut Element, name: &str, namespace: &str, cache: Element) {
    if let Some(old) = reference.child_ns_mut(name, namespace) {
        *old = cache;
    } else {
        let index = reference
            .children
            .iter()
            .position(|node| matches!(node, Node::Element(e)
                if e.local() == "extLst" && e.namespace_uri() == Some(namespace)))
            .unwrap_or(reference.children.len());
        reference.children.insert(index, Node::Element(cache));
    }
}

pub(super) fn refresh_named_chart_parts(package: &mut Package, sheets: &[Sheet]) -> Result<()> {
    let mut seen = BTreeMap::new();
    for sheet in sheets {
        for chart in sheet
            .charts
            .iter()
            .chain(sheet.grouped_charts.iter().map(|m| &m.chart))
        {
            let Some(part) = chart
                .source_part
                .as_deref()
                .filter(|_| !chart.named_references.is_empty())
            else {
                continue;
            };
            if let Some(previous) = seen.insert(part, &chart.named_references) {
                if previous != &chart.named_references {
                    return Err("共有グラフの名前参照が異なるため保存できません".into());
                }
                continue;
            }
            let mut xml = package.get(part)?;
            if refresh_named_references(&mut xml, &chart.named_references, sheets, false) {
                package.put(part, &xml);
            }
        }
    }
    Ok(())
}

pub(crate) fn named_chart_text<'a>(
    chart: &'a Chart,
    formula: &str,
    sheets: &'a [Sheet],
) -> Option<&'a str> {
    match chart.resolved_reference(formula)? {
        crate::chart_names::Value::Range {
            sheet,
            area: (a, b, z, d),
        } => {
            if (a, b) != (z, d) {
                return Some("#VALUE!");
            }
            sheets
                .iter()
                .find(|s| sheet_names_match(&s.name, sheet))
                .map(|s| s.cell(*a, *b).map_or("", |c| c.display.as_str()))
        }
        crate::chart_names::Value::Scalar { value, .. }
        | crate::chart_names::Value::Error(value) => Some(value),
        crate::chart_names::Value::Array { points, .. } => Some(if points.len() == 1 {
            &points[0].value
        } else {
            "#VALUE!"
        }),
    }
}
fn local_area(reference: &Element, sheet: &Sheet) -> Option<(u32, u32, u32, u32)> {
    local_formula_area(&reference.child("f")?.text(), sheet)
}

fn local_formula_area(formula: &str, sheet: &Sheet) -> Option<(u32, u32, u32, u32)> {
    let (name, area) = qualified_chart_area(formula)?;
    sheet_names_match(&name, &sheet.name).then_some(area)
}

pub(crate) fn qualified_chart_area(formula: &str) -> Option<(String, PrintArea)> {
    let (name, area) = split_sheet_reference(formula)?;
    Some((name, range(area)?))
}

pub(crate) struct ChartPrintSettings {
    pub print: PrintSettings,
    pub centering: Option<[bool; 2]>,
    pub print_size: XlsChartPrintSize,
    pub actual_print_dimensions: Option<[f32; 2]>,
    pub feed_inheritance: [bool; 2],
    pub own_header: bool,
    pub source_part: Option<String>,
    pub xls_header_pictures: Vec<Vec<u8>>,
}

pub(crate) fn chart_actual_print_dimensions(chart: &Chart) -> Option<[f32; 2]> {
    super::xlsx::chart_actual_print_dimensions(&rendering_xml(chart)?, C)
}

pub(crate) fn chart_print_settings(sheet: &Sheet, chart: &Chart) -> Option<ChartPrintSettings> {
    if sheet.chart_sheet_print.is_some() {
        return None;
    }
    let xml = rendering_xml(chart)?;
    let settings = xml.child_ns("printSettings", C);
    let centering = super::xlsx::chart_print_centering(&xml, C);
    let print_size = super::xlsx::chart_print_size(&xml, C);
    let actual_print_dimensions = super::xlsx::chart_actual_print_dimensions(&xml, C);
    if settings.is_none()
        && centering.is_none()
        && print_size == XlsChartPrintSize::Proportional
        && actual_print_dimensions.is_none()
    {
        return None;
    }
    let mut print = inherited_chart_print(sheet);
    let feed = settings.and_then(|_| chart_print_feed(&xml));
    let feed_inheritance = ["inheritTray", "inheritSides"]
        .map(|name| feed.is_none_or(|feed| feed.attr(name) == Some("1")));
    if let Some(feed) = feed {
        if !feed_inheritance[0] {
            print.paper_source = feed
                .attr("tray")
                .and_then(|tray| tray.parse::<i16>().ok())
                .filter(|tray| *tray > 0);
        }
        if !feed_inheritance[1] {
            print.duplex = match feed.attr("sides") {
                Some("one-sided") => Some(PrintDuplex::SingleSided),
                Some("two-sided-long-edge") => Some(PrintDuplex::LongEdge),
                Some("two-sided-short-edge") => Some(PrintDuplex::ShortEdge),
                _ => None,
            };
        }
    }
    if let Some(setup) = settings.and_then(|settings| settings.child_ns("pageSetup", C)) {
        let paper = setup.attr("paperSize").unwrap_or("1");
        if paper.trim().parse::<u32>() != Ok(0) {
            print.paper = crate::paper::name(paper);
            print.custom_paper = None;
            print.automatic_paper = false;
        }
        if let Some(dimensions) = super::xlsx::custom_paper(setup) {
            print.custom_paper = Some(dimensions);
            print.automatic_paper = false;
        }
        match setup.attr("orientation").map(str::trim) {
            Some("landscape") => print.landscape = true,
            Some("portrait") => print.landscape = false,
            _ => {}
        }
        for (name, value) in [
            ("blackAndWhite", &mut print.black_and_white),
            ("draft", &mut print.draft),
        ] {
            *value = matches!(setup.attr(name).map(str::trim), Some("1" | "true"));
        }
        for (index, name) in ["horizontalDpi", "verticalDpi"].into_iter().enumerate() {
            print.print_dpi[index] = setup.attr(name).map_or(Some(600), |dpi| {
                dpi.trim()
                    .parse::<i32>()
                    .ok()
                    .filter(|&dpi| dpi > 0)
                    .map(|dpi| dpi as u32)
            });
        }
        print.copies = setup
            .attr("copies")
            .and_then(|value| value.trim().parse::<u16>().ok())
            .filter(|copies| (1..=32767).contains(copies))
            .unwrap_or(1);
        print.first_page_number = matches!(
            setup.attr("useFirstPageNumber").map(str::trim),
            Some("1" | "true")
        )
        .then(|| {
            setup
                .attr("firstPageNumber")
                .and_then(|value| value.trim().parse::<i32>().ok())
                .unwrap_or(1)
        });
    }
    if let Some(margins) = settings.and_then(|settings| settings.child_ns("pageMargins", C)) {
        let inherited = print.page_margins();
        let points = |name, fallback| super::xlsx::margin_points(margins, name).unwrap_or(fallback);
        print.margins = Some(PageMargins {
            left: points("l", inherited.left),
            right: points("r", inherited.right),
            top: points("t", inherited.top),
            bottom: points("b", inherited.bottom),
            header: points("header", inherited.header),
            footer: points("footer", inherited.footer),
        });
        print.margin = print.page_margins().left;
    }
    let header = settings.and_then(|settings| settings.child_ns("headerFooter", C));
    if let Some(header) = header {
        super::xlsx::read_header_footer(header, &mut print);
    }
    Some(ChartPrintSettings {
        print,
        centering,
        print_size,
        actual_print_dimensions,
        feed_inheritance,
        own_header: header.is_some()
            || settings.is_some_and(|settings| {
                ["legacyDrawingHF", "drawingHF"]
                    .iter()
                    .any(|name| settings.child_ns(name, C).is_some())
            }),
        source_part: chart.source_part.clone(),
        xls_header_pictures: chart.xls_header_pictures.clone(),
    })
}

pub(crate) fn inherited_chart_print(sheet: &Sheet) -> PrintSettings {
    PrintSettings {
        automatic_paper: true,
        ..sheet.print.clone()
    }
}

#[cfg(test)]
#[test]
fn chart_print_extensions_work_without_standard_print_settings() {
    let mut sheet = Sheet::new("用紙");
    sheet.print.landscape = true;
    sheet.print.margin = 36.;
    sheet.print.paper_source = Some(4);
    let mut chart: Chart = serde_json::from_value(serde_json::json!({
        "kind": "棒", "range": "A1:B3", "title": "比較"
    }))
    .unwrap();
    let mut xml = Element::new("chartSpace").with("xmlns", C);
    chart.source_xml = Some(std::sync::Arc::new(xml.bytes()));
    assert!(chart_print_settings(&sheet, &chart).is_none());

    super::xlsx::write_chart_print_centering(&mut xml, C, Some([false, true]));
    chart.source_xml = Some(std::sync::Arc::new(xml.bytes()));
    assert_eq!(
        chart_print_settings(&sheet, &chart).unwrap().centering,
        Some([false, true])
    );

    super::xlsx::write_chart_actual_print_dimensions(
        &mut xml,
        C,
        XlsChartPrintSize::Actual,
        [320., 220.],
    );
    chart.source_xml = Some(std::sync::Arc::new(xml.bytes()));
    let settings = chart_print_settings(&sheet, &chart).unwrap();
    assert_eq!(settings.centering, Some([false, true]));
    assert_eq!(settings.print_size, XlsChartPrintSize::Actual);
    assert_eq!(settings.actual_print_dimensions, Some([320., 220.]));
    assert!(settings.print.landscape && settings.print.automatic_paper);
    assert_eq!(settings.print.page_margins().left, 36.);
    assert_eq!(settings.print.paper_source, Some(4));
    assert_eq!(settings.feed_inheritance, [true; 2]);
    assert!(!settings.own_header);
}

#[cfg(test)]
#[test]
fn chart_page_setup_uses_schema_defaults_and_can_materialize_inherited_settings() {
    let mut sheet = Sheet::new("用紙");
    sheet.print.paper = crate::paper::name("9");
    sheet.print.custom_paper = Some([420., 300.]);
    sheet.print.landscape = true;
    sheet.print.black_and_white = true;
    sheet.print.draft = true;
    sheet.print.copies = 4;
    sheet.print.print_dpi = [None, Some(300)];
    sheet.print.first_page_number = Some(8);
    let mut chart: Chart = serde_json::from_value(serde_json::json!({
        "kind": "棒", "range": "A1:B3", "title": "比較"
    }))
    .unwrap();
    let mut chart_xml = Element::new("chartSpace").with("xmlns", C);
    let mut settings = chart_xml.new_child("printSettings");
    settings.push(settings.new_child("pageSetup"));
    chart_xml.push(settings);
    chart.source_xml = Some(std::sync::Arc::new(chart_xml.bytes()));
    let print = chart_print_settings(&sheet, &chart).unwrap().print;
    assert_eq!(print.paper, crate::paper::name("1"));
    assert_eq!(print.custom_paper, None);
    assert_eq!(print.copies, 1);
    assert_eq!(print.print_dpi, [Some(600); 2]);
    assert_eq!(print.first_page_number, None);
    assert!(!print.black_and_white && !print.draft);

    let settings = chart_xml.child_ns_mut("printSettings", C).unwrap();
    settings.push(
        settings
            .new_child("pageMargins")
            .with("l", " 0.5 ")
            .with("r", " 0.75 ")
            .with("t", "NaN"),
    );
    let setup = settings.child_ns_mut("pageSetup", C).unwrap();
    setup.set("useFirstPageNumber", " true ");
    setup.set("firstPageNumber", " -3 ");
    setup.set("horizontalDpi", "2147483648");
    setup.set("verticalDpi", "1200");
    setup.set("blackAndWhite", " true ");
    setup.set("draft", " 1 ");
    chart.source_xml = Some(std::sync::Arc::new(chart_xml.bytes()));
    let print = chart_print_settings(&sheet, &chart).unwrap().print;
    assert_eq!(print.first_page_number, Some(-3));
    assert_eq!(print.print_dpi, [None, Some(1200)]);
    assert!(print.black_and_white && print.draft);
    assert_eq!(print.page_margins().left, 36.);
    assert_eq!(print.margin, 36.);
    assert_eq!(print.page_margins().top, sheet.print.page_margins().top);
    assert_eq!(print.page_margins().right, 54.);
    chart_xml
        .child_ns_mut("printSettings", C)
        .unwrap()
        .remove("pageMargins");

    let setup = chart_xml
        .child_ns_mut("printSettings", C)
        .unwrap()
        .child_ns_mut("pageSetup", C)
        .unwrap();
    setup.set("paperSize", " 000 ");
    chart.source_xml = Some(std::sync::Arc::new(chart_xml.bytes()));
    let print = chart_print_settings(&sheet, &chart).unwrap().print;
    assert_eq!(print.paper, sheet.print.paper);
    assert_eq!(print.custom_paper, sheet.print.custom_paper);
    assert_eq!(print.size(), sheet.print.size());
    let setup = chart_xml
        .child_ns_mut("printSettings", C)
        .unwrap()
        .child_ns_mut("pageSetup", C)
        .unwrap();
    let before = setup.clone();
    let out_of_range = PrintSettings {
        print_dpi: [Some(i32::MAX as u32 + 1), None],
        ..sheet.print.clone()
    };
    assert!(write_chart_page_setup(setup, &out_of_range, false).is_err());
    assert_eq!(setup.attrs, before.attrs);
    write_chart_page_setup(setup, &sheet.print, false).unwrap();
    chart.source_xml = Some(std::sync::Arc::new(chart_xml.bytes()));
    assert_eq!(
        chart_print_settings(&sheet, &chart).unwrap().print,
        sheet.print
    );
}

pub(crate) fn edit_chart_print_header(
    doc: &Document,
    sheet_index: usize,
    chart_target: (usize, bool),
    variant: ChartPrintHeaderVariant,
    header: &str,
    footer: &str,
) -> Result<Option<Document>> {
    edit_chart_print(doc, sheet_index, chart_target, |sheet, _| {
        let print = &mut sheet.print;
        match variant {
            ChartPrintHeaderVariant::Ordinary => {
                if (print.header.as_str(), print.footer.as_str()) == (header, footer) {
                    return Ok(None);
                }
                print.header = header.into();
                print.footer = footer.into();
            }
            ChartPrintHeaderVariant::First => {
                let fields = print
                    .header_footer_variants
                    .get_or_insert_with(Default::default);
                if fields.different_first
                    && (fields.first_header.as_str(), fields.first_footer.as_str())
                        == (header, footer)
                {
                    return Ok(None);
                }
                fields.different_first = true;
                fields.first_header = header.into();
                fields.first_footer = footer.into();
            }
            ChartPrintHeaderVariant::Even => {
                if print.header_footer_variants.as_ref().is_some_and(|fields| {
                    fields.different_odd_even && fields.even_text(print) == (header, footer)
                }) {
                    return Ok(None);
                }
                let fields = print
                    .header_footer_variants
                    .get_or_insert_with(Default::default);
                fields.different_odd_even = true;
                fields.inherit_even_header = false;
                fields.inherit_even_footer = false;
                fields.even_header = header.into();
                fields.even_footer = footer.into();
            }
        }
        Ok(Some(ChartPrintChange::Header))
    })
}

pub(crate) fn edit_chart_print_picture(
    doc: &Document,
    sheet_index: usize,
    chart_target: (usize, bool),
    (variant, footer, align): (ChartPrintHeaderVariant, bool, usize),
    data: Option<Vec<u8>>,
) -> Result<Option<Document>> {
    use super::xlsx_header_images::{self, Variant};
    let variant = match variant {
        ChartPrintHeaderVariant::Ordinary => Variant::Ordinary,
        ChartPrintHeaderVariant::First => Variant::First,
        ChartPrintHeaderVariant::Even => Variant::Even,
    };
    edit_chart_print(doc, sheet_index, chart_target, |sheet, package| {
        if let Some(data) = data {
            xlsx_header_images::insert(sheet, variant, footer, align, data)?;
            Ok(Some(ChartPrintChange::HeaderPicture))
        } else {
            let pictures = if let Content::Sheets(sheets) = &doc.content
                && let Some(host) = sheets.get(sheet_index)
                && let Some(chart) = host.chart_for_print(chart_target)
            {
                if chart_print_settings(host, chart).is_some_and(|settings| settings.own_header) {
                    &chart.xls_header_pictures
                } else {
                    &host.xls_header_pictures
                }
            } else {
                return Ok(None);
            };
            Ok(xlsx_header_images::remove_with_xls_images(
                sheet,
                package,
                (variant, footer, align),
                &doc.xls_header_picture_groups,
                Some(pictures),
            )?
            .then_some(ChartPrintChange::HeaderPicture))
        }
    })
}

enum ChartPrintChange {
    Size(XlsChartPrintSize),
    Centering([bool; 2]),
    Header,
    HeaderPicture,
    InheritSheetHeader,
    InheritSheetPageSetup,
    Feed {
        field: &'static str,
        inherit: &'static str,
        value: Option<String>,
        use_sheet: bool,
    },
    InheritSheetFeed,
    Setup {
        attributes: Vec<(&'static str, String)>,
        margins: Option<PageMargins>,
        custom_paper: Option<[f32; 2]>,
    },
}

pub(crate) fn edit_chart_print_option(
    doc: &Document,
    sheet_index: usize,
    chart_target: (usize, bool),
    option: ChartPrintOption,
) -> Result<Option<Document>> {
    edit_chart_print(doc, sheet_index, chart_target, |sheet, _| {
        match option {
            ChartPrintOption::Size(size) => {
                return Ok(
                    (sheet.xls_chart_print_size != size).then_some(ChartPrintChange::Size(size))
                );
            }
            ChartPrintOption::CenterHorizontal(value) | ChartPrintOption::CenterVertical(value) => {
                let mut centering = sheet.chart_print_centering.unwrap_or([true; 2]);
                let axis = usize::from(matches!(option, ChartPrintOption::CenterVertical(_)));
                if centering[axis] == value {
                    return Ok(None);
                }
                centering[axis] = value;
                return Ok(Some(ChartPrintChange::Centering(centering)));
            }
            ChartPrintOption::PaperSource(_) | ChartPrintOption::InheritSheetPaperSource => {
                return Ok(Some(ChartPrintChange::Feed {
                    field: "tray",
                    inherit: "inheritTray",
                    value: match option {
                        ChartPrintOption::PaperSource(value) => value.map(|tray| tray.to_string()),
                        _ => None,
                    },
                    use_sheet: matches!(option, ChartPrintOption::InheritSheetPaperSource),
                }));
            }
            ChartPrintOption::Duplex(_) | ChartPrintOption::InheritSheetDuplex => {
                return Ok(Some(ChartPrintChange::Feed {
                    field: "sides",
                    inherit: "inheritSides",
                    value: match option {
                        ChartPrintOption::Duplex(value) => {
                            value.map(chart_print_sides).map(str::to_owned)
                        }
                        _ => None,
                    },
                    use_sheet: matches!(option, ChartPrintOption::InheritSheetDuplex),
                }));
            }
            ChartPrintOption::InheritSheetFeed => {
                return Ok(Some(ChartPrintChange::InheritSheetFeed));
            }
            ChartPrintOption::InheritSheetHeader => {
                return Ok(Some(ChartPrintChange::InheritSheetHeader));
            }
            ChartPrintOption::InheritSheetPageSetup => {
                return Ok(Some(ChartPrintChange::InheritSheetPageSetup));
            }
            _ => {}
        }
        let flag_edit = match option {
            ChartPrintOption::HeaderAlignWithMargins(value) => {
                Some((&mut sheet.print.header_align_with_margins, value))
            }
            ChartPrintOption::HeaderDifferentFirst(value)
            | ChartPrintOption::HeaderDifferentOddEven(value) => {
                let fields = sheet
                    .print
                    .header_footer_variants
                    .get_or_insert_with(Default::default);
                let enabled = if matches!(option, ChartPrintOption::HeaderDifferentFirst(_)) {
                    &mut fields.different_first
                } else {
                    &mut fields.different_odd_even
                };
                Some((enabled, value))
            }
            _ => None,
        };
        if let Some((flag, value)) = flag_edit {
            let changed = *flag != value;
            *flag = value;
            return Ok(changed.then_some(ChartPrintChange::Header));
        }
        let print = &sheet.print;
        let flag = |value| if value { "1" } else { "0" }.to_string();
        if let ChartPrintOption::Details {
            custom_paper,
            margins,
            dpi,
            copies,
            first_page,
        } = option
        {
            if !(1..=32767).contains(&copies)
                || dpi
                    .into_iter()
                    .flatten()
                    .any(|value| value == 0 || value > i32::MAX as u32)
            {
                return Err("グラフの印刷解像度・部数を確認してください".into());
            }
            let mut updated = print.clone();
            updated.margins = Some(margins);
            if doc.is_legacy_xls() {
                updated.first_page_number = first_page;
                updated.print_dpi = dpi;
                super::xls_print::checked_page_setup_fields(&updated)?;
            }
            if custom_paper.is_some_and(|size| !crate::paper::valid(size)) {
                return Err("グラフの用紙寸法が不正です".into());
            }
            let mut attributes = Vec::new();
            if custom_paper.is_none() && print.custom_paper.is_some() {
                let code = crate::paper::code(&print.paper)
                    .filter(|_| crate::paper::dimensions(&print.paper).is_some())
                    .ok_or("用紙一覧から規格用紙を選択してください")?;
                attributes.push(("paperSize", code.to_string()));
                updated.custom_paper = None;
            }
            let custom_paper = custom_paper.filter(|&size| print.custom_paper != Some(size));
            if let Some(size) = custom_paper {
                if doc.is_legacy_xls() {
                    super::xls_print::validate_custom_paper(sheet, size)?;
                }
                updated.custom_paper = Some(size);
            }
            let (width, height) = updated.size();
            crate::layout::page_margins(&updated, width, height)?;
            for (index, name) in ["horizontalDpi", "verticalDpi"].into_iter().enumerate() {
                if dpi[index] != print.print_dpi[index] {
                    attributes.push((name, dpi[index].unwrap_or(0).to_string()));
                }
            }
            if copies != print.copies {
                attributes.push(("copies", copies.to_string()));
            }
            if first_page != print.first_page_number {
                attributes.push(("useFirstPageNumber", flag(first_page.is_some())));
                if let Some(number) = first_page {
                    attributes.push(("firstPageNumber", number.to_string()));
                }
            }
            let margins = (margins != print.page_margins()).then_some(margins);
            return Ok(
                (!attributes.is_empty() || margins.is_some() || custom_paper.is_some()).then_some(
                    ChartPrintChange::Setup {
                        attributes,
                        margins,
                        custom_paper,
                    },
                ),
            );
        }
        let validate_paper = |paper: &PrintSettings| {
            let (width, height) = paper.size();
            crate::layout::page_margins(paper, width, height).map(|_| ())
        };
        let (attribute, value) = match option {
            ChartPrintOption::Paper(paper)
                if paper != print.paper
                    || print.custom_paper.is_some()
                    || print.automatic_paper =>
            {
                let code = crate::paper::code(&paper)
                    .filter(|&code| code > 0 && crate::paper::dimensions(&paper).is_some())
                    .ok_or("用紙サイズを認識できません")?;
                validate_paper(&PrintSettings {
                    paper,
                    custom_paper: None,
                    ..print.clone()
                })?;
                ("paperSize", code.to_string())
            }
            ChartPrintOption::Landscape(landscape) if landscape != print.landscape => {
                validate_paper(&PrintSettings {
                    landscape,
                    ..print.clone()
                })?;
                (
                    "orientation",
                    if landscape { "landscape" } else { "portrait" }.into(),
                )
            }
            ChartPrintOption::Monochrome(value) if value != print.black_and_white => {
                ("blackAndWhite", flag(value))
            }
            ChartPrintOption::Draft(value) if value != print.draft => ("draft", flag(value)),
            _ => return Ok(None),
        };
        Ok(Some(ChartPrintChange::Setup {
            attributes: vec![(attribute, value)],
            margins: None,
            custom_paper: None,
        }))
    })
}

fn edit_chart_print(
    doc: &Document,
    sheet_index: usize,
    chart_target: (usize, bool),
    edit: impl FnOnce(&mut Sheet, Option<&Package>) -> Result<Option<ChartPrintChange>>,
) -> Result<Option<Document>> {
    let Content::Sheets(sheets) = &doc.content else {
        return Err("表計算のグラフを選択してください".into());
    };
    let sheet = sheets.get(sheet_index).ok_or("シートがありません")?;
    let chart = sheet
        .chart_for_print(chart_target)
        .ok_or("グラフがありません")?;
    if sheet.chart_sheet_print.is_some() {
        return Err("専用グラフシートのヘッダーはシートのリボンで設定してください".into());
    }
    let mut header_sheet = Sheet::new(&sheet.name);
    let chart_settings = chart_print_settings(sheet, chart);
    if let Some(settings) = &chart_settings {
        header_sheet.xls_chart_print_size = settings.print_size;
        header_sheet.chart_print_centering = settings.centering;
    }
    let own_header = chart_settings
        .as_ref()
        .is_some_and(|settings| settings.own_header);
    header_sheet.source_part.clone_from(if own_header {
        &chart.source_part
    } else {
        &sheet.source_part
    });
    header_sheet.print =
        chart_settings.map_or_else(|| inherited_chart_print(sheet), |settings| settings.print);
    let Some(change) = edit(&mut header_sheet, doc.package.as_deref())? else {
        return Ok(None);
    };
    if matches!(change, ChartPrintChange::InheritSheetHeader) && !own_header {
        return Ok(None);
    }
    let staged = super::materialize_sheet_edit(doc)?;
    let Content::Sheets(sheets) = &staged.content else {
        return Err("シートがありません".into());
    };
    let part = sheets
        .get(sheet_index)
        .and_then(|sheet| sheet.chart_for_print(chart_target))
        .and_then(|chart| chart.source_part.as_deref())
        .ok_or("グラフの保存先を取得できません")?;
    if sheets
        .iter()
        .flat_map(|sheet| {
            sheet
                .charts
                .iter()
                .chain(sheet.grouped_charts.iter().map(|member| &member.chart))
        })
        .filter(|chart| chart.source_part.as_deref() == Some(part))
        .take(2)
        .count()
        != 1
    {
        return Err("複数の描画で共有されているグラフは変更できません".into());
    }
    let mut package = staged
        .package
        .as_deref()
        .ok_or("グラフのパッケージがありません")?
        .clone();
    let mut xml = package.get(part)?;
    let mut previous_header_ids = chart_header_drawing_ids(&xml);
    if matches!(change, ChartPrintChange::InheritSheetFeed) && !remove_chart_print_feed(&mut xml) {
        return Ok(None);
    }
    if matches!(change, ChartPrintChange::InheritSheetPageSetup)
        && !xml.child_ns("printSettings", C).is_some_and(|settings| {
            settings.child_ns("pageSetup", C).is_some()
                || settings.child_ns("pageMargins", C).is_some()
        })
    {
        return Ok(None);
    }
    let carry_sheet_images = matches!(
        change,
        ChartPrintChange::Header | ChartPrintChange::HeaderPicture
    );
    let inherited_header_images = if carry_sheet_images
        && !own_header
        && let Some(owner) = sheets[sheet_index].source_part.as_deref()
    {
        let source = package.get(owner)?;
        let vml = source
            .child_in_vocabulary("legacyDrawingHF")
            .map(|reference| {
                let id = reference
                    .attr("r:id")
                    .ok_or("ヘッダー画像の参照がありません")?;
                drawing_target(&package, owner, id, "vmlDrawing")
            })
            .transpose()?;
        let drawing = source
            .child_in_vocabulary("drawingHF")
            .map(|reference| {
                super::xlsx_header_images::drawing_as_vml(
                    &package,
                    owner,
                    reference,
                    &header_sheet.print,
                    &header_sheet.removed_header_images,
                )
            })
            .transpose()?;
        Some((vml, drawing))
    } else {
        None
    };
    if let Some((_, Some(converted))) = &inherited_header_images {
        header_sheet.print = converted.print.clone();
    }
    let images_changed =
        !header_sheet.header_images.is_empty() || !header_sheet.removed_header_images.is_empty();
    if images_changed || inherited_header_images.is_some() {
        xml.ensure_namespace("r", R);
    }
    ensure_chart_print_settings(&mut xml);
    if let ChartPrintChange::Size(size) = change {
        super::xlsx::write_chart_print_size(&mut xml, C, size);
    }
    if let ChartPrintChange::Centering(centering) = change {
        super::xlsx::write_chart_print_centering(&mut xml, C, Some(centering));
    }
    if let ChartPrintChange::Feed {
        field,
        inherit,
        ref value,
        use_sheet,
    } = change
    {
        let previous = chart_print_feed(&xml);
        let mut feed = previous.cloned().unwrap_or_else(|| {
            new_chart_print_feed()
                .with("inheritTray", "1")
                .with("inheritSides", "1")
        });
        if use_sheet {
            feed.set(inherit, "1");
        } else {
            feed.remove_attribute(inherit);
        }
        if let Some(value) = value {
            feed.set(field, value);
        } else {
            feed.remove_attribute(field);
        }
        if previous.is_some_and(|previous| previous.attrs == feed.attrs)
            || (previous.is_none() && use_sheet)
        {
            return Ok(None);
        }
        put_chart_print_feed(&mut xml, feed);
    }
    let settings = xml
        .child_ns_mut("printSettings", C)
        .expect("print settings inserted above");
    match change {
        ChartPrintChange::Size(_)
        | ChartPrintChange::Centering(_)
        | ChartPrintChange::Feed { .. }
        | ChartPrintChange::InheritSheetFeed => {}
        ChartPrintChange::InheritSheetHeader | ChartPrintChange::InheritSheetPageSetup => {
            let fields: &[&str] = if matches!(change, ChartPrintChange::InheritSheetHeader) {
                &["headerFooter", "legacyDrawingHF", "drawingHF"]
            } else {
                &["pageSetup", "pageMargins"]
            };
            for name in fields {
                settings.remove_ns(name, C);
            }
        }
        ChartPrintChange::Header | ChartPrintChange::HeaderPicture => {
            super::xlsx_header_images::set_chart_header(settings, &header_sheet.print);
        }
        ChartPrintChange::Setup {
            attributes,
            margins,
            custom_paper,
        } => {
            if let Some(margins) = margins {
                let mut element = settings
                    .child_ns("pageMargins", C)
                    .cloned()
                    .unwrap_or_else(|| settings.new_child("pageMargins"));
                for (name, points) in [
                    ("l", margins.left),
                    ("r", margins.right),
                    ("t", margins.top),
                    ("b", margins.bottom),
                    ("header", margins.header),
                    ("footer", margins.footer),
                ] {
                    super::xlsx::set_margin_points(&mut element, name, points)?;
                }
                if let Some(existing) = settings.child_ns_mut("pageMargins", C) {
                    *existing = element;
                } else {
                    let index = settings
                        .children
                        .iter()
                        .position(|node| {
                            matches!(node, Node::Element(e)
                        if e.namespace_uri() == Some(C) && matches!(e.local(), "pageSetup" | "legacyDrawingHF"))
                        })
                        .unwrap_or(settings.children.len());
                    settings.children.insert(index, Node::Element(element));
                }
            }
            if (!attributes.is_empty() || custom_paper.is_some())
                && settings.child_ns("pageSetup", C).is_none()
            {
                let index = settings.children.iter().position(|node| {
                    matches!(node, Node::Element(element)
                        if element.namespace_uri() == Some(C) && element.local() == "legacyDrawingHF")
                }).unwrap_or(settings.children.len());
                let mut setup = settings.new_child("pageSetup");
                write_chart_page_setup(
                    &mut setup,
                    &header_sheet.print,
                    header_sheet.print.automatic_paper,
                )?;
                // A newly created override still follows the worksheet's
                // orientation unless the edit explicitly supplies one.
                setup.remove_attribute("orientation");
                settings.children.insert(index, Node::Element(setup));
            }
            if let Some(setup) = settings.child_ns_mut("pageSetup", C) {
                for (attribute, value) in attributes {
                    if attribute == "paperSize" {
                        super::xlsx::write_custom_paper(setup, None)?;
                    }
                    setup.set(attribute, &value);
                }
                if let Some(size) = custom_paper {
                    super::xlsx::write_custom_paper(setup, Some(size))?;
                }
            }
        }
    }
    if let Some((vml, converted)) = inherited_header_images {
        if let Some(target) = vml {
            let id = super::xlsx_header_images::add_relationship(
                &mut package,
                part,
                &target,
                "vmlDrawing",
            )?;
            let reference = settings.new_child("legacyDrawingHF").with("r:id", &id);
            if let Some(existing) = settings.child_ns_mut("legacyDrawingHF", C) {
                *existing = reference;
            } else {
                settings.push(reference);
            }
        }
        if let Some(converted) = converted {
            previous_header_ids.extend(super::xlsx_header_images::write(
                &mut package,
                part,
                settings,
                &converted,
            )?);
        }
    }
    if images_changed {
        previous_header_ids.extend(super::xlsx_header_images::write(
            &mut package,
            part,
            settings,
            &header_sheet,
        )?);
    }
    prune_chart_header_drawings(&mut package, part, &xml, &previous_header_ids)?;
    package.put(part, &xml);
    let mut updated = super::reload_sheet_edit(&staged, package)?;
    updated.dirty = true;
    Ok(Some(updated))
}

fn label_formula_cell<'a>(formula: &str, sheets: &'a [Sheet]) -> Option<(&'a Sheet, u32, u32)> {
    let (name, (row, col, last_row, last_col)) = qualified_chart_area(formula)?;
    if (row, col) != (last_row, last_col) || name.contains(['[', ']']) {
        return None;
    }
    let sheet = sheets
        .iter()
        .find(|sheet| sheet_names_match(&name, &sheet.name))?;
    Some((sheet, row, col))
}

pub(crate) fn pie_label_display_text<'a>(
    label: &'a PieLabel,
    sheets: &'a [Sheet],
    prefer_cached: bool,
    chart: Option<&'a Chart>,
) -> Option<&'a str> {
    let reference = label.custom_text_reference.as_deref();
    let cached = label.custom_text.as_deref();
    if !prefer_cached
        && let Some(value) = chart.and_then(|chart| {
            reference.and_then(|formula| named_chart_text(chart, formula, sheets))
        })
    {
        return Some(value);
    }
    if let Some(error) = reference.and_then(chart_reference_error) {
        return Some(error);
    }
    if prefer_cached && cached.is_some_and(|text| !text.is_empty()) {
        return cached;
    }
    chart_text_with_cache(reference, cached, sheets)
}

pub(crate) fn broken_chart_reference(formula: &str) -> bool {
    chart_reference_error(formula).is_some()
}

pub(crate) fn chart_reference_error(formula: &str) -> Option<&'static str> {
    let formula = formula.trim();
    match formula {
        "#REF!" => Some("#REF!"),
        "#NAME?" => Some("#NAME?"),
        "#VALUE!" => Some("#VALUE!"),
        "#DIV/0!" => Some("#DIV/0!"),
        "#N/A" => Some("#N/A"),
        "#NUM!" => Some("#NUM!"),
        "#CIRC!" => Some("#CIRC!"),
        _ if formula.ends_with("!#REF!") => Some("#REF!"),
        _ => None,
    }
}

pub(crate) fn clear_error_reference_caches(root: &mut Element) {
    for child in root.elements_mut() {
        clear_error_reference_caches(child);
    }
    if root
        .child_ns("f", C)
        .is_some_and(|f| broken_chart_reference(&f.text()))
    {
        match root.local() {
            "numRef" => {
                named_cache(root, "numCache", Vec::new(), true);
            }
            "strRef" => {
                named_cache(root, "strCache", Vec::new(), false);
            }
            _ => {}
        }
    }
}

pub(crate) fn chart_text_with_cache<'a>(
    reference: Option<&str>,
    cached: Option<&'a str>,
    sheets: &'a [Sheet],
) -> Option<&'a str> {
    reference
        .filter(|formula| cached.is_none_or(str::is_empty) || !broken_chart_reference(formula))
        .and_then(|formula| chart_linked_cell_text(formula, sheets))
        .or(cached)
}

pub(crate) fn chart_linked_cell_text<'a>(formula: &str, sheets: &'a [Sheet]) -> Option<&'a str> {
    if let Some(error) = chart_reference_error(formula) {
        return Some(error);
    }
    let (sheet, row, col) = label_formula_cell(formula, sheets)?;
    Some(
        sheet
            .cell(row, col)
            .map_or("", |cell| cell.display.as_str()),
    )
}

pub(crate) fn chart_cell_link<'a>(
    input: &str,
    current: &'a Sheet,
    sheets: &'a [Sheet],
) -> Result<(String, &'a str)> {
    let input = input
        .trim()
        .strip_prefix('=')
        .unwrap_or(input.trim())
        .trim();
    let target = if let Some((_, cell)) = input.rsplit_once('!') {
        parse_address(cell).and_then(|_| label_formula_cell(input, sheets))
    } else {
        parse_address(input).map(|(row, col)| (current, row, col))
    };
    let (sheet, row, col) =
        target.ok_or("同じブックのセルを A1 または 'シート名'!A1 の形式で指定してください")?;
    let name = sheet.name.replace('\'', "''");
    let col_name = column_heading(col, false);
    let formula = format!("'{name}'!${col_name}${row}");
    Ok((
        formula,
        sheet
            .cell(row, col)
            .map_or("", |cell| cell.display.as_str()),
    ))
}
fn series_range(ser: &Element, sheet: &Sheet) -> Option<String> {
    let value = ser
        .child("val")
        .and_then(|v| v.child("numRef"))
        .and_then(|r| local_area(r, sheet));
    let category = ser
        .child("cat")
        .and_then(|c| c.child("strRef").or_else(|| c.child("numRef")))
        .and_then(|r| local_area(r, sheet));
    match (value, category) {
        (Some((a, b, z, d)), Some((ca, cb, cz, cd)))
            if b == d && cb == cd && cb <= b && a == ca && z == cz && z - a < 10000 =>
        {
            Some(format!("{}:{}", address(a, cb), address(z, b)))
        }
        _ => None,
    }
}
fn read_series(
    group: &Element,
    sheet: &Sheet,
    theme: &BTreeMap<String, [u8; 3]>,
    drawing_theme: Option<&Element>,
    prefer_cached_points: bool,
) -> Vec<ChartSeries> {
    let radar_line = group.local() == "radarChart"
        && group
            .child("radarStyle")
            .and_then(|style| style.attr("val"))
            != Some("filled");
    let error_axis = match group.local() {
        "barChart" if group.child("barDir").and_then(|e| e.attr("val")) == Some("bar") => Some("x"),
        "lineChart" | "barChart" | "areaChart" | "scatterChart" | "bubbleChart" => Some("y"),
        _ => None,
    };
    group
        .elements()
        .filter(|e| e.local() == "ser" && e.namespace_uri() == group.namespace_uri())
        .take(65)
        .enumerate()
        .map(|(i, ser)| {
            let range = series_range(ser, sheet);
            let range = range.filter(|_| {
                group.local() == "radarChart"
                    || matches!(
                        (
                            group.local(),
                            group.child("grouping").and_then(|g| g.attr("val"))
                        ),
                        (
                            "barChart",
                            None | Some("clustered" | "stacked" | "percentStacked")
                        ) | (
                            "lineChart" | "areaChart",
                            None | Some("standard" | "stacked" | "percentStacked")
                        )
                    )
            });
            let name = read_series_name(ser, sheet, i);
            let paint = ser.child("spPr").and_then(|sp| {
                if radar_line || matches!(group.local(), "lineChart" | "scatterChart") {
                    sp.child("ln")
                } else {
                    Some(sp)
                }
            });
            let color = paint
                .and_then(|p| {
                    if p.child("noFill").is_some() {
                        Some([0, 0, 0, 0])
                    } else {
                        p.child("solidFill")
                            .and_then(|f| super::shapes::color(f, theme))
                    }
                })
                .unwrap_or(if i == 0 {
                    [20, 130, 120, 255]
                } else {
                    let [r, g, b] = CHART_COLORS[i % CHART_COLORS.len()];
                    [r, g, b, 255]
                });
            ChartSeries {
                data_labels: (matches!(
                    group.local(),
                    "lineChart"
                        | "barChart"
                        | "areaChart"
                        | "scatterChart"
                        | "bubbleChart"
                        | "radarChart"
                ) && (group.child_ns("dLbls", C).is_some()
                    || ser.child_ns("dLbls", C).is_some()))
                .then(|| read_styled_pie_labels(group, Some(ser), None, drawing_theme, theme)),
                error_bars: error_axis.and_then(|axis| {
                    read_series_error_bars(ser, theme, axis, axis, prefer_cached_points)
                }),
                x_error_bars: matches!(group.local(), "scatterChart" | "bubbleChart")
                    .then(|| read_series_error_bars(ser, theme, "x", "y", prefer_cached_points))
                    .flatten(),
                negative_fill: (group.local() == "barChart")
                    .then(|| read_negative_bar_fill(ser, theme))
                    .flatten(),
                point_outlines: if matches!(group.local(), "barChart" | "bubbleChart") {
                    pie_points(ser)
                        .filter(|(index, _)| *index < 10_000)
                        .filter_map(|(index, point)| Some((index, read_axis_line(point, theme)?)))
                        .collect()
                } else {
                    Default::default()
                },
                point_gradients: if matches!(group.local(), "barChart" | "bubbleChart") {
                    pie_points(ser)
                        .filter(|(index, _)| *index < 10_000)
                        .filter_map(|(index, point)| {
                            let gradient = point.child("spPr")?.child("gradFill")?;
                            Some((
                                index,
                                super::pptx::sheet_shape_gradient(gradient, drawing_theme)?,
                            ))
                        })
                        .collect()
                } else {
                    Default::default()
                },
                point_fills: if matches!(group.local(), "barChart" | "bubbleChart") {
                    pie_point_colors(ser, theme)
                        .into_iter()
                        .filter(|(index, _)| *index < 10_000)
                        .collect()
                } else {
                    Default::default()
                },
                fill_gradient: (matches!(group.local(), "areaChart" | "barChart" | "bubbleChart")
                    || (group.local() == "radarChart" && !radar_line))
                    .then(|| {
                        let gradient = ser.child("spPr")?.child("gradFill")?;
                        super::pptx::sheet_shape_gradient(gradient, drawing_theme)
                    })
                    .flatten(),
                fill_outline: (matches!(group.local(), "areaChart" | "barChart" | "bubbleChart")
                    || (group.local() == "radarChart" && !radar_line))
                    .then(|| read_axis_line(ser, theme))
                    .flatten(),
                trendlines: if matches!(
                    group.local(),
                    "scatterChart" | "lineChart" | "barChart" | "areaChart"
                ) {
                    ser.elements()
                        .filter(|node| node.local() == "trendline")
                        .filter_map(|node| {
                            let value = |name| {
                                node.child(name)
                                    .and_then(|value| value.attr("val"))
                                    .map(str::to_owned)
                            };
                            let (regression, period) = trendline_kind(node)?;
                            Some(ChartTrendline {
                                label_number_format: node
                                    .child("trendlineLbl")
                                    .and_then(|label| label.child("numFmt"))
                                    .and_then(|format| format.attr("formatCode"))
                                    .filter(|format| !format.trim().is_empty())
                                    .map(decode_xstring),
                                label_layout: node
                                    .child("trendlineLbl")
                                    .and_then(|label| label.child("layout"))
                                    .and_then(|layout| layout.child("manualLayout"))
                                    .and_then(read_manual_chart_layout)
                                    .map(|coordinates| {
                                        coordinates.map(|value| {
                                            value.map(|(edge, value)| ChartTitleCoordinate {
                                                edge,
                                                millionths: (value * 1_000_000.).round() as i32,
                                            })
                                        })
                                    })
                                    .unwrap_or_default(),
                                show_equation: node.child("dispEq").is_some_and(|flag| {
                                    flag.attr("val")
                                        .is_none_or(|v| matches!(v.trim(), "1" | "true"))
                                }),
                                show_r_squared: node.child("dispRSqr").is_some_and(|flag| {
                                    flag.attr("val")
                                        .is_none_or(|v| matches!(v.trim(), "1" | "true"))
                                }),
                                name: node
                                    .child("name")
                                    .map(Element::text)
                                    .filter(|name| !name.trim().is_empty()),
                                regression,
                                period,
                                intercept: value("intercept"),
                                backward: value("backward"),
                                forward: value("forward"),
                                line: read_axis_line(node, theme),
                            })
                        })
                        .collect()
                } else {
                    Vec::new()
                },
                smooth: if matches!(group.local(), "lineChart" | "scatterChart") {
                    ser.child("smooth")
                        .or_else(|| group.child("smooth"))
                        .map(chart_boolean_enabled)
                } else {
                    None
                },
                line_style: if radar_line || matches!(group.local(), "lineChart" | "scatterChart") {
                    read_chart_line_style(paint)
                } else {
                    Default::default()
                },
                marker: (group.local() == "radarChart"
                    || matches!(group.local(), "lineChart" | "scatterChart"))
                .then(|| read_marker(ser, group, theme))
                .flatten(),
                point_markers: if matches!(
                    group.local(),
                    "lineChart" | "scatterChart" | "radarChart"
                ) {
                    ser.elements()
                        .filter(|e| e.local() == "dPt")
                        .filter_map(|point| {
                            let index = point.child("idx")?.attr("val")?.parse::<u32>().ok()?;
                            (index < 10_000).then_some((
                                index,
                                read_marker_fields(point.child("marker")?, theme),
                            ))
                        })
                        .collect()
                } else {
                    BTreeMap::new()
                },
                name,
                range,
                color,
                name_cell: series_name_cell(ser, sheet, prefer_cached_points),
            }
        })
        .collect()
}

fn read_negative_bar_fill(series: &Element, theme: &BTreeMap<String, [u8; 3]>) -> Option<[u8; 4]> {
    let invert = series.child("invertIfNegative")?;
    if matches!(invert.attr("val").map(str::trim), Some("0" | "false")) {
        return None;
    }
    let explicit = series.child("extLst").and_then(|list| {
        let format = list
            .elements()
            .filter(|ext| ext.local() == "ext")
            .find_map(|ext| ext.child_ns("invertSolidFillFmt", CHART_2010))?;
        pie_fill(format.child_ns("spPr", CHART_2010)?, theme)
    });
    Some(explicit.unwrap_or([255; 4]))
}

pub(super) fn update_negative_bar_fill(series: &mut Element, color: Option<[u8; 4]>) {
    let value = if color.is_some() { "1" } else { "0" };
    if let Some(invert) = series.child_mut("invertIfNegative") {
        invert.set("val", value);
    } else if color.is_some() {
        let at = series.children.iter().position(|node| {
            matches!(node, Node::Element(e) if !matches!(e.local(), "idx" | "order" | "tx" | "spPr"))
        }).unwrap_or(series.children.len());
        series.children.insert(
            at,
            Node::Element(series.new_child("invertIfNegative").with("val", value)),
        );
    }
    let Some(color) = color else { return };
    if series.child("extLst").is_none() {
        series.push(series.new_child("extLst"));
    }
    let list = series.child_mut("extLst").unwrap();
    let extension = list.elements_mut().find(|ext| {
        ext.local() == "ext"
            && (ext.attr("uri") == Some(INVERT_SOLID_FILL_EXT)
                || ext.child_ns("invertSolidFillFmt", CHART_2010).is_some())
    });
    let properties = || {
        let mut properties = Element::new("c14:spPr");
        properties.push(marker_paint(color));
        properties
    };
    let format = || {
        let mut format = Element::new("c14:invertSolidFillFmt").with("xmlns:c14", CHART_2010);
        format.push(properties());
        format.resolve_created_namespaces();
        format
    };
    if let Some(extension) = extension {
        if let Some(existing) = extension.child_ns_mut("invertSolidFillFmt", CHART_2010) {
            if let Some(existing) = existing.child_ns_mut("spPr", CHART_2010) {
                replace_paint(existing, Some(color), true);
            } else {
                existing.push(properties().with("xmlns:c14", CHART_2010));
            }
        } else {
            extension.push(format());
        }
    } else {
        let mut extension = list.new_child("ext").with("uri", INVERT_SOLID_FILL_EXT);
        extension.push(format());
        list.push(extension);
    }
}
fn read_series_name(ser: &Element, sheet: &Sheet, i: usize) -> String {
    ser.child("tx")
        .and_then(|tx| {
            tx.child("v")
                .map(chart_value)
                .or_else(|| {
                    tx.child("strRef")
                        .and_then(|r| local_area(r, sheet))
                        .and_then(|(a, b, z, d)| {
                            ((a, b) == (z, d)).then(|| sheet.cell(a, b)).flatten()
                        })
                        .map(|c| {
                            if c.display.is_empty() {
                                c.input.clone()
                            } else {
                                c.display.clone()
                            }
                        })
                })
                .or_else(|| {
                    tx.child("strRef")
                        .and_then(|r| r.child("strCache"))
                        .or_else(|| tx.child("strLit"))
                        .and_then(|r| r.child("pt"))
                        .and_then(|p| p.child("v"))
                        .map(chart_value)
                })
        })
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| format!("系列{}", i + 1))
}
fn chart_text_formula(tx: &Element, prefer_cached_points: bool) -> Option<String> {
    let reference = tx.child_ns("strRef", C)?;
    if prefer_cached_points
        && reference
            .child_ns("strCache", C)
            .is_some_and(has_cached_points)
    {
        return None;
    }
    Some(reference.child_ns("f", C)?.text())
}

fn series_name_cell(ser: &Element, sheet: &Sheet, prefer_cached_points: bool) -> Option<String> {
    let formula = chart_text_formula(ser.child_ns("tx", C)?, prefer_cached_points)?;
    let (name, (a, b, z, d)) = qualified_chart_area(&formula)?;
    if (a, b) != (z, d) || name.contains(['[', ']']) {
        return None;
    }
    if sheet_names_match(&name, &sheet.name) {
        Some(address(a, b))
    } else {
        Some(formula)
    }
}
fn read_marker(
    series: &Element,
    group: &Element,
    theme: &BTreeMap<String, [u8; 3]>,
) -> Option<ChartMarker> {
    let marker = series.child("marker");
    let symbol = marker
        .and_then(|m| m.child("symbol"))
        .and_then(|s| s.attr("val"))
        .or_else(|| {
            (marker.is_some()
                || group
                    .child("marker")
                    .is_some_and(|m| !matches!(m.attr("val").map(str::trim), Some("0" | "false"))))
            .then_some("auto")
        })?;
    let valid_symbol = matches!(
        symbol,
        "auto"
            | "circle"
            | "dash"
            | "diamond"
            | "dot"
            | "plus"
            | "square"
            | "star"
            | "triangle"
            | "x"
    ) || (symbol == "none"
        && matches!(group.local(), "radarChart" | "scatterChart"));
    if !valid_symbol {
        return None;
    }
    let fields = marker.map(|m| read_marker_fields(m, theme));
    Some(ChartMarker {
        symbol: symbol.into(),
        size: fields.as_ref().and_then(|m| m.size).unwrap_or(5),
        fill: fields.as_ref().and_then(|m| m.fill),
        stroke: fields.as_ref().and_then(|m| m.stroke),
        outline: fields.map(|m| m.outline).unwrap_or_default(),
    })
}

fn read_marker_fields(marker: &Element, theme: &BTreeMap<String, [u8; 3]>) -> ChartPointMarker {
    let paint = |node: &Element| {
        if node.child("noFill").is_some() {
            Some([0; 4])
        } else {
            node.child("solidFill")
                .and_then(|f| super::shapes::color(f, theme))
        }
    };
    let sp = marker.child("spPr");
    let line = sp.and_then(|s| s.child("ln"));
    ChartPointMarker {
        symbol: marker
            .child("symbol")
            .and_then(|e| e.attr("val"))
            .map(str::to_owned),
        size: marker
            .child("size")
            .and_then(|s| s.attr("val"))
            .and_then(|v| v.parse().ok())
            .filter(|v| (2..=72).contains(v)),
        fill: sp.and_then(paint),
        stroke: line.and_then(paint),
        outline: read_chart_line_style(line),
    }
}

fn read_chart_line_style(line: Option<&Element>) -> ChartMarkerOutline {
    ChartMarkerOutline {
        width_emu: line
            .and_then(|e| e.attr("w"))
            .and_then(|w| w.parse().ok())
            .filter(|&w| w <= 20_116_800),
        preset_dash: line
            .and_then(|e| e.child_ns("prstDash", A))
            .and_then(|e| e.attr("val"))
            .map(str::to_owned),
        custom_dash: line
            .and_then(|e| e.child_ns("custDash", A))
            .and_then(read_marker_dash),
    }
}
fn read_marker_dash(element: &Element) -> Option<Vec<[u32; 2]>> {
    let ratio = |value: &str| -> Option<u32> {
        let units = if let Some(percent) = value.strip_suffix('%') {
            ChartMarkerOutline::dash_units(percent)?
        } else {
            value.parse().ok()?
        };
        (units > 0 && units <= i32::MAX as u32).then_some(units)
    };
    let mut pairs = Vec::new();
    for pair in element.elements().filter(|e| e.local() == "ds") {
        if pairs.len() == 128 {
            return None;
        }
        pairs.push([ratio(pair.attr("d")?)?, ratio(pair.attr("sp")?)?]);
    }
    Some(pairs)
}
fn marker_paint([r, g, b, a]: [u8; 4]) -> Element {
    if a == 0 {
        return Element::new("a:noFill").with(
            "xmlns:a",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
        );
    }
    let mut rgb = Element::new("a:srgbClr").with("val", &format!("{r:02X}{g:02X}{b:02X}"));
    if a != 255 {
        rgb.push(
            Element::new("a:alpha").with("val", &((u32::from(a) * 100000 + 127) / 255).to_string()),
        );
    }
    let mut fill = Element::new("a:solidFill").with(
        "xmlns:a",
        "http://schemas.openxmlformats.org/drawingml/2006/main",
    );
    fill.push(rgb);
    fill
}
fn marker_dash_element(outline: &ChartMarkerOutline) -> Option<Element> {
    let mut dash = if let Some(pairs) = &outline.custom_dash {
        let mut dash = Element::new("a:custDash");
        for [length, space] in pairs {
            dash.push(
                Element::new("a:ds")
                    .with("d", &length.to_string())
                    .with("sp", &space.to_string()),
            );
        }
        dash
    } else {
        Element::new("a:prstDash").with("val", outline.preset_dash.as_deref()?)
    };
    dash.set(
        "xmlns:a",
        "http://schemas.openxmlformats.org/drawingml/2006/main",
    );
    Some(dash)
}
fn write_series_line_style(series: &mut Element, style: &ChartMarkerOutline) {
    let line = series.child_mut("spPr").unwrap().child_mut("ln").unwrap();
    line.set("w", &style.width_emu.unwrap_or(25_400).to_string());
    if let Some(dash) = marker_dash_element(style) {
        line.push(dash);
    }
}
fn write_filled_series_outline(series: &mut Element, style: &ChartGridline) {
    update_filled_series_outline(
        series,
        style,
        ChartSeriesEdits {
            fill_outline_color: true,
            line_width: true,
            line_dash: true,
            ..Default::default()
        },
    );
}
fn write_series_smoothing(series: &mut Element, smooth: Option<bool>) {
    if let Some(smooth) = smooth {
        let value = if smooth { "1" } else { "0" };
        if let Some(existing) = series.child_mut("smooth") {
            existing.set("val", value);
            return;
        }
        let node = Element::new(&qualified(series, "smooth")).with("val", value);
        let at = series
            .children
            .iter()
            .position(|node| matches!(node, Node::Element(e) if e.local() == "extLst"))
            .unwrap_or(series.children.len());
        series.children.insert(at, Node::Element(node));
    }
}

fn trendline_kind(node: &Element) -> Option<(ChartRegression, Option<u8>)> {
    let number = |name| {
        node.child(name)
            .and_then(|child| child.attr("val"))
            .map_or(Some(2), |raw| raw.trim().parse::<u8>().ok())
    };
    let kind = node.child("trendlineType")?.attr("val")?;
    let regression = match kind {
        "linear" => ChartRegression::Linear,
        "exp" => ChartRegression::Exponential,
        "log" => ChartRegression::Logarithmic,
        "power" => ChartRegression::Power,
        "poly" => {
            ChartRegression::Polynomial(number("order").filter(|order| (2..=6).contains(order))?)
        }
        "movingAvg" => return Some((ChartRegression::Linear, Some(number("period")?.max(2)))),
        _ => return None,
    };
    Some((regression, None))
}

fn write_trendline(
    node: &mut Element,
    trendline: &ChartTrendline,
    line_changed: [bool; 3],
) -> Result<()> {
    let (kind, order) = if let Some(period) = trendline.period {
        if period < 2 {
            return Err("移動平均の期間は2以上にしてください".into());
        }
        ("movingAvg", None)
    } else {
        match trendline.regression {
            ChartRegression::Linear => ("linear", None),
            ChartRegression::Exponential => ("exp", None),
            ChartRegression::Logarithmic => ("log", None),
            ChartRegression::Power => ("power", None),
            ChartRegression::Polynomial(order @ 2..=6) => ("poly", Some(order)),
            ChartRegression::Polynomial(_) => return Err("多項式の次数は2〜6にしてください".into()),
        }
    };
    let mut fields = Vec::new();
    if let Some(name) = &trendline.name {
        let mut child = node.new_child("name");
        child.children.push(Node::Text(name.clone()));
        fields.push(Node::Element(child));
    }
    let [color_changed, width_changed, dash_changed] = line_changed;
    if !line_changed.contains(&true) {
        fields.extend(node.child("spPr").cloned().map(Node::Element));
    } else if let Some(style) = &trendline.line {
        let mut properties = node
            .child("spPr")
            .cloned()
            .unwrap_or_else(|| node.new_child("spPr"));
        if properties.child("ln").is_none() {
            properties
                .children
                .insert(0, Node::Element(new_drawingml_line()));
        }
        let line = properties.child_mut("ln").unwrap();
        if color_changed {
            replace_paint(line, style.color, false);
        }
        update_line_outline(line, &style.outline, width_changed, dash_changed);
        fields.push(Node::Element(properties));
    }
    fields.push(Node::Element(
        node.new_child("trendlineType").with("val", kind),
    ));
    for (tag, value) in [("order", order), ("period", trendline.period)] {
        if let Some(value) = value {
            fields.push(Node::Element(
                node.new_child(tag).with("val", &value.to_string()),
            ));
        }
    }
    for (tag, value) in [
        ("forward", &trendline.forward),
        ("backward", &trendline.backward),
        ("intercept", &trendline.intercept),
    ] {
        if let Some(value) = value {
            let number = value
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite() && (tag == "intercept" || *value >= 0.))
                .ok_or("近似曲線の予測または切片が不正です")?;
            fields.push(Node::Element(
                node.new_child(tag).with("val", &number.to_string()),
            ));
        }
    }
    for (tag, enabled) in [
        ("dispRSqr", trendline.show_r_squared),
        ("dispEq", trendline.show_equation),
    ] {
        if enabled || node.child(tag).is_some() {
            fields.push(Node::Element(
                node.new_child(tag)
                    .with("val", if enabled { "1" } else { "0" }),
            ));
        }
    }
    node.children.retain(|child| !matches!(child, Node::Element(e) if matches!(
        e.local(), "name" | "spPr" | "trendlineType" | "order" | "period" | "forward" | "backward" | "intercept" | "dispRSqr" | "dispEq"
    )));
    node.children.splice(..0, fields);
    Ok(())
}

fn ensure_trendline_label(node: &mut Element) -> &mut Element {
    if node.child("trendlineLbl").is_none() {
        let at = node
            .children
            .iter()
            .position(|child| matches!(child, Node::Element(e) if e.local() == "extLst"))
            .unwrap_or(node.children.len());
        node.children
            .insert(at, Node::Element(node.new_child("trendlineLbl")));
    }
    node.child_mut("trendlineLbl").unwrap()
}

fn write_trendline_label_number_format(node: &mut Element, code: Option<&str>) {
    let Some(code) = code else {
        if let Some(label) = node.child_mut("trendlineLbl") {
            label.remove("numFmt");
        }
        return;
    };
    let label = ensure_trendline_label(node);
    let code = encode_xstring_attribute(code);
    if let Some(format) = label.child_mut("numFmt") {
        format.set("formatCode", &code);
    } else {
        let at = label.children.iter().position(|child| matches!(child, Node::Element(e) if matches!(e.local(), "spPr" | "txPr" | "extLst")))
            .unwrap_or(label.children.len());
        let format = label
            .new_child("numFmt")
            .with("formatCode", &code)
            .with("sourceLinked", "0");
        label.children.insert(at, Node::Element(format));
    }
}

fn write_trendline_label_layout(
    node: &mut Element,
    coordinates: [Option<ChartTitleCoordinate>; 4],
) {
    if coordinates.iter().all(Option::is_none) {
        if let Some(layout) = node
            .child_mut("trendlineLbl")
            .and_then(|label| label.child_mut("layout"))
        {
            layout.remove("manualLayout");
        }
        return;
    }
    let label = ensure_trendline_label(node);
    if label.child("layout").is_none() {
        label
            .children
            .insert(0, Node::Element(label.new_child("layout")));
    }
    let layout = label.child_mut("layout").unwrap();
    if layout.child("manualLayout").is_none() {
        layout
            .children
            .insert(0, Node::Element(layout.new_child("manualLayout")));
    }
    let manual = layout.child_mut("manualLayout").unwrap();
    let tags = [
        "xMode", "yMode", "wMode", "hMode", "x", "y", "w", "h", "extLst",
    ];
    for (index, coordinate) in coordinates.into_iter().enumerate() {
        let mode = tags[index];
        let value = tags[index + 4];
        if let Some(coordinate) = coordinate {
            set_axis_value(
                manual,
                mode,
                if coordinate.edge { "edge" } else { "factor" },
                &tags[index + 1..],
            );
            set_axis_value(
                manual,
                value,
                &(f64::from(coordinate.millionths) / 1_000_000.).to_string(),
                &tags[index + 5..],
            );
        } else {
            manual.remove(mode);
            manual.remove(value);
        }
    }
}

fn append_series_trendline(series: &mut Element, value: &ChartTrendline) -> Result<()> {
    let mut node = series.new_child("trendline");
    write_trendline(&mut node, value, [true; 3])?;
    write_trendline_label_layout(&mut node, value.label_layout);
    write_trendline_label_number_format(&mut node, value.label_number_format.as_deref());
    let at = series.children.iter().position(|child| matches!(child, Node::Element(e) if matches!(
        e.local(), "errBars" | "cat" | "val" | "xVal" | "yVal" | "smooth" | "shape" | "extLst"
    ))).unwrap_or(series.children.len());
    series.children.insert(at, Node::Element(node));
    Ok(())
}

fn apply_trendline_edits(series: &mut Element, edits: &[ChartTrendlineEdit]) -> Result<()> {
    for edit in edits {
        let index = match edit {
            ChartTrendlineEdit::Add(value) => {
                append_series_trendline(series, value)?;
                continue;
            }
            ChartTrendlineEdit::Replace { index, .. } | ChartTrendlineEdit::Remove(index) => *index,
        };
        let (position, node) = series
            .children
            .iter_mut()
            .enumerate()
            .filter_map(|(at, child)| match child {
                Node::Element(node)
                    if node.local() == "trendline" && trendline_kind(node).is_some() =>
                {
                    Some((at, node))
                }
                _ => None,
            })
            .nth(index)
            .ok_or("編集する近似曲線がありません")?;
        if let ChartTrendlineEdit::Replace {
            value,
            line_changed,
            label_layout_changed,
            label_number_format_changed,
            ..
        } = edit
        {
            write_trendline(node, value, *line_changed)?;
            if *label_layout_changed {
                write_trendline_label_layout(node, value.label_layout);
            }
            if *label_number_format_changed {
                write_trendline_label_number_format(node, value.label_number_format.as_deref());
            }
        } else {
            series.children.remove(position);
        }
    }
    Ok(())
}

fn write_series_error_bars(
    series: &mut Element,
    settings: Option<&ChartErrorBars>,
    direction: Option<&str>,
    paired: bool,
) {
    let matches_axis = |node: &Element| {
        node.local() == "errBars"
            && (!paired
                || Some(
                    node.child("errDir")
                        .and_then(|axis| axis.attr("val"))
                        .map(str::trim)
                        .unwrap_or("y"),
                ) == direction)
    };
    let original = series.elements().find(|node| matches_axis(node)).cloned();
    series
        .children
        .retain(|node| !matches!(node, Node::Element(node) if matches_axis(node)));
    let Some(settings) = settings else { return };
    let mut bars = series.new_child("errBars");
    if let Some(direction) = direction {
        bars.push(bars.new_child("errDir").with("val", direction));
    }
    for (name, value) in [
        (
            "errBarType",
            match (settings.plus, settings.minus) {
                (true, true) => "both",
                (true, false) => "plus",
                _ => "minus",
            },
        ),
        (
            "errValType",
            if settings.custom.is_some() {
                "cust"
            } else if let Some(statistic) = settings.statistic {
                match statistic {
                    ChartErrorStatistic::Deviation => "stdDev",
                    ChartErrorStatistic::Error => "stdErr",
                }
            } else if settings.percentage {
                "percentage"
            } else {
                "fixedVal"
            },
        ),
        ("noEndCap", if settings.end_caps { "0" } else { "1" }),
    ] {
        bars.push(bars.new_child(name).with("val", value));
    }
    if let Some([minus, plus]) = &settings.custom {
        for (name, values) in [("plus", plus), ("minus", minus)] {
            let original_side = original.as_ref().and_then(|node| node.child(name));
            let mut side = bars.new_child(name);
            if let Some(reference) = &values.reference {
                if let Some(previous) = original_side
                    && let Some((sheet, area)) = previous
                        .child("numRef")
                        .and_then(|node| node.child("f"))
                        .and_then(|formula| qualified_chart_area(&formula.text()))
                    && sheet_names_match(&sheet, &reference.sheet)
                    && area == reference.area
                {
                    bars.push(previous.clone());
                    continue;
                }
                let name = reference.sheet.replace('\'', "''");
                let (top, left, bottom, right) = reference.area;
                let first = format!("${}${top}", column_heading(left, false));
                let last = format!("${}${bottom}", column_heading(right, false));
                let mut linked = side.new_child("numRef");
                linked.push(linked.value_child("f", &format!("'{name}'!{first}:{last}")));
                side.push(linked);
            } else if let Some(count) = values.literal_count {
                if let Some(previous) = original_side
                    && let Some(existing) = previous.child("numLit")
                    && chart_numeric_points(existing, None)
                        .is_some_and(|old| old.count == count && old.points == values.cached)
                {
                    bars.push(previous.clone());
                    continue;
                }
                let mut list = side.new_child("numLit");
                list.push(list.new_child("ptCount").with("val", &count.to_string()));
                for (&index, value) in &values.cached {
                    let mut point = list.new_child("pt").with("idx", &index.to_string());
                    point.push(point.value_child("v", &encode_xstring(value)));
                    list.push(point);
                }
                side.push(list);
            } else if let Some(original) = original_side {
                side = original.clone();
            } else {
                continue;
            }
            bars.push(side);
        }
    } else if settings.statistic != Some(ChartErrorStatistic::Error) {
        bars.push(bars.new_child("val").with("val", &settings.amount));
    }
    if let Some(shape) = original.as_ref().and_then(|node| node.child("spPr")) {
        bars.push(shape.clone());
    }
    if let Some(extensions) = original.as_ref().and_then(|node| node.child("extLst")) {
        bars.push(extensions.clone());
    }
    let index = series.children.iter().position(|node| {
        matches!(node, Node::Element(e) if matches!(e.local(), "cat" | "val" | "xVal" | "yVal" | "smooth" | "extLst"))
    }).unwrap_or(series.children.len());
    series.children.insert(index, Node::Element(bars));
}

fn marker_element(
    parent: &Element,
    symbol: Option<&str>,
    size: Option<u8>,
    fill: Option<[u8; 4]>,
    stroke: Option<[u8; 4]>,
    outline: &ChartMarkerOutline,
) -> Element {
    let mut element = Element::new(&qualified(parent, "marker"));
    if let Some(symbol) = symbol {
        element.push(Element::new(&qualified(parent, "symbol")).with("val", symbol));
    }
    if let Some(size) = size {
        element.push(
            Element::new(&qualified(parent, "size")).with("val", &size.clamp(2, 72).to_string()),
        );
    }
    if fill.is_some()
        || stroke.is_some()
        || outline.width_emu.is_some()
        || outline.preset_dash.is_some()
        || outline.custom_dash.is_some()
    {
        let mut style = Element::new(&qualified(parent, "spPr")).with(
            "xmlns:a",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
        );
        if let Some(fill) = fill {
            style.push(marker_paint(fill));
        }
        if stroke.is_some()
            || outline.width_emu.is_some()
            || outline.preset_dash.is_some()
            || outline.custom_dash.is_some()
        {
            let mut line = Element::new("a:ln");
            if let Some(width) = outline.width_emu {
                line.set("w", &width.to_string());
            }
            if let Some(stroke) = stroke {
                line.push(marker_paint(stroke));
            }
            if let Some(dash) = marker_dash_element(outline) {
                line.push(dash);
            }
            style.push(line);
        }
        element.push(style);
    }
    element
}
pub(super) fn write_marker(series: &mut Element, marker: &ChartMarker) {
    let element = marker_element(
        series,
        Some(&marker.symbol),
        Some(marker.size),
        marker.fill,
        marker.stroke,
        &marker.outline,
    );
    let position = series.children.iter().position(|node| {
        matches!(node, Node::Element(e) if !matches!(e.local(), "idx" | "order" | "tx" | "spPr"))
    }).unwrap_or(series.children.len());
    series.children.insert(position, Node::Element(element));
}
fn patch_scatter_point_marker(
    series: &mut Element,
    index: u32,
    style: Option<&ChartPointMarker>,
    edits: [bool; 2],
    paint: [bool; 4],
) {
    let matches_index = |point: &Element| {
        point.local() == "dPt"
            && point
                .child("idx")
                .and_then(|idx| idx.attr("val"))
                .and_then(|value| value.parse::<u32>().ok())
                == Some(index)
    };
    if !series.elements().any(matches_index) {
        if style.is_none() {
            return;
        }
        let mut point = series.new_child("dPt");
        point.push(point.new_child("idx").with("val", &index.to_string()));
        let at = series.children.iter().position(|node| matches!(node, Node::Element(e)
            if matches!(e.local(), "dLbls" | "trendline" | "errBars" | "xVal" | "yVal" | "smooth" | "extLst")
        )).unwrap_or(series.children.len());
        series.children.insert(at, Node::Element(point));
    }
    let point = series
        .elements_mut()
        .find(|point| matches_index(point))
        .unwrap();
    if point.child("marker").is_none() {
        if style.is_none() {
            return;
        }
        let at = point.children.iter().position(|node| matches!(node, Node::Element(e)
            if matches!(e.local(), "bubble3D" | "explosion" | "spPr" | "pictureOptions" | "extLst")
        )).unwrap_or(point.children.len());
        point
            .children
            .insert(at, Node::Element(point.new_child("marker")));
    }
    let marker = point.child_mut("marker").unwrap();
    let symbol = style.and_then(|style| style.symbol.clone());
    let size = style.and_then(|style| style.size.map(|size| size.to_string()));
    for (index, (name, value)) in [("symbol", symbol), ("size", size)].into_iter().enumerate() {
        if !edits[index] {
            continue;
        }
        if let Some(value) = value {
            set_axis_value(
                marker,
                name,
                &value,
                if index == 0 {
                    &["size", "spPr", "extLst"]
                } else {
                    &["spPr", "extLst"]
                },
            );
        } else {
            marker.remove(name);
        }
    }
    if paint.iter().any(|&edited| edited) {
        let style = style.cloned().unwrap_or_default();
        patch_marker_paint(marker, style.fill, style.stroke, &style.outline, paint);
        let empty = |element: &Element| {
            element.children.is_empty()
                && element
                    .attrs
                    .iter()
                    .all(|(name, _)| name == "xmlns" || name.starts_with("xmlns:"))
        };
        if let Some(properties) = marker.child_mut("spPr") {
            if properties.child("ln").is_some_and(empty) {
                properties.remove("ln");
            }
            if empty(properties) {
                marker.remove("spPr");
            }
        }
    }
    if marker.children.is_empty() && marker.attrs.is_empty() {
        point.remove("marker");
    }
}

fn write_point_markers(series: &mut Element, points: &BTreeMap<u32, ChartPointMarker>) {
    let position = series.children.iter().position(|node| {
        matches!(node, Node::Element(e) if !matches!(e.local(), "idx" | "order" | "tx" | "spPr" | "marker" | "dPt"))
    }).unwrap_or(series.children.len());
    let nodes = points
        .iter()
        .map(|(index, marker)| {
            let mut point = Element::new(&qualified(series, "dPt"));
            point.push(Element::new(&qualified(series, "idx")).with("val", &index.to_string()));
            point.push(marker_element(
                &point,
                marker.symbol.as_deref(),
                marker.size,
                marker.fill,
                marker.stroke,
                &marker.outline,
            ));
            Node::Element(point)
        })
        .collect::<Vec<_>>();
    series.children.splice(position..position, nodes);
}

fn write_bar_points<'a>(
    series: &mut Element,
    styles: impl IntoIterator<Item = (u32, Option<Element>, Option<&'a ChartGridline>)>,
) {
    let at = series.children.iter().position(|node| {
        matches!(node, Node::Element(e) if matches!(e.local(), "dLbls" | "trendline" | "errBars" | "cat" | "val" | "xVal" | "yVal" | "bubbleSize" | "shape" | "extLst"))
    }).unwrap_or(series.children.len());
    let points = styles
        .into_iter()
        .map(|(index, fill, outline)| {
            let mut point = series.new_child("dPt");
            point.push(point.new_child("idx").with("val", &index.to_string()));
            let mut properties = point.new_child("spPr");
            if let Some(fill) = fill {
                properties.push(fill);
            }
            if let Some(outline) = outline {
                let mut line = new_drawingml_line();
                if let Some(color) = outline.color {
                    line.push(marker_paint(color));
                }
                update_line_outline(&mut line, &outline.outline, true, true);
                properties.push(line);
            }
            point.push(properties);
            Node::Element(point)
        })
        .collect::<Vec<_>>();
    series.children.splice(at..at, points);
}
fn bar_point_paint(series: &ChartSeries, index: u32) -> Option<Element> {
    series
        .point_gradients
        .get(&index)
        .map(|gradient| gradient.to_shape_xml())
        .or_else(|| series.point_fills.get(&index).copied().map(marker_paint))
}

fn bar_point_styles(
    series: &ChartSeries,
) -> impl Iterator<Item = (u32, Option<Element>, Option<&ChartGridline>)> + '_ {
    let indices: BTreeSet<_> = series
        .point_fills
        .keys()
        .chain(series.point_gradients.keys())
        .chain(series.point_outlines.keys())
        .copied()
        .collect();
    indices.into_iter().map(|index| {
        (
            index,
            bar_point_paint(series, index),
            series.point_outlines.get(&index),
        )
    })
}
fn update_marker(series: &mut Element, marker: &ChartMarker, edits: ChartSeriesEdits) {
    let Some(existing) = series.child_mut("marker") else {
        write_marker(series, marker);
        return;
    };
    if edits.marker {
        let symbol = Element::new(&qualified(existing, "symbol")).with("val", &marker.symbol);
        if let Some(old) = existing.child_mut("symbol") {
            old.set("val", &marker.symbol);
        } else {
            existing.children.insert(0, Node::Element(symbol));
        }
        if marker.symbol != "none" {
            let size = marker.size.clamp(2, 72).to_string();
            if let Some(old) = existing.child_mut("size") {
                old.set("val", &size);
            } else {
                let size = Element::new(&qualified(existing, "size")).with("val", &size);
                let at = existing
                    .children
                    .iter()
                    .position(|node| matches!(node, Node::Element(e) if e.local() == "symbol"))
                    .map_or(0, |i| i + 1);
                existing.children.insert(at, Node::Element(size));
            }
        }
    }
    patch_marker_paint(
        existing,
        marker.fill,
        marker.stroke,
        &marker.outline,
        [
            edits.marker_fill,
            edits.marker_stroke,
            edits.marker_width,
            edits.marker_dash,
        ],
    );
}

fn patch_marker_paint(
    existing: &mut Element,
    fill: Option<[u8; 4]>,
    stroke: Option<[u8; 4]>,
    outline: &ChartMarkerOutline,
    [fill_edited, stroke_edited, width_edited, dash_edited]: [bool; 4],
) {
    let outline_edited = stroke_edited || width_edited || dash_edited;
    if !fill_edited && !outline_edited {
        return;
    }
    if existing.child("spPr").is_none() {
        let style = Element::new(&qualified(existing, "spPr"));
        let at = existing
            .children
            .iter()
            .position(|node| matches!(node, Node::Element(e) if e.local() == "extLst"))
            .unwrap_or(existing.children.len());
        existing.children.insert(at, Node::Element(style));
    }
    let style = existing.child_mut("spPr").unwrap();
    if fill_edited {
        replace_paint(style, fill, true);
    }
    if outline_edited {
        if style.child("ln").is_none() {
            let at = style.children.iter().position(|node| {
                matches!(node, Node::Element(e) if matches!(e.local(), "effectLst" | "effectDag" | "scene3d" | "sp3d" | "extLst"))
            }).unwrap_or(style.children.len());
            style.children.insert(
                at,
                Node::Element(Element::new("a:ln").with(
                    "xmlns:a",
                    "http://schemas.openxmlformats.org/drawingml/2006/main",
                )),
            );
        }
        let line = style.child_mut("ln").unwrap();
        if stroke_edited {
            replace_paint(line, stroke, false);
        }
        update_line_outline(line, outline, width_edited, dash_edited);
    }
}
fn replace_paint(element: &mut Element, color: Option<[u8; 4]>, after_geometry: bool) {
    let fill = color.map(|color| {
        let mut fill = marker_paint(color);
        if let Some(rgb) = fill.child_mut("srgbClr")
            && let Some(alpha) = preserved_srgb_alpha(element, color[3])
        {
            rgb.remove("alpha");
            rgb.push(Element::new("a:alpha").with("val", alpha));
        }
        fill
    });
    replace_paint_element(element, fill, after_geometry);
}

// Chart color edits use 8-bit alpha. Keep the source precision when only RGB changes.
fn preserved_srgb_alpha(target: &Element, opacity: u8) -> Option<&str> {
    let rgb = target.child_ns("solidFill", A)?.child_ns("srgbClr", A)?;
    let alpha = rgb.child_ns("alpha", A)?;
    let raw = alpha.attr("val")?;
    let value = super::colors::drawing_percentage(raw)?;
    (rgb.elements().count() == 1
        && (0. ..=1.).contains(&value)
        && (value * 255.).round() as u8 == opacity)
        .then_some(raw)
}
fn replace_paint_element(element: &mut Element, fill: Option<Element>, after_geometry: bool) {
    for name in [
        "noFill",
        "solidFill",
        "gradFill",
        "blipFill",
        "pattFill",
        "grpFill",
    ] {
        element.remove_ns(name, A);
    }
    if let Some(fill) = fill {
        let at = if after_geometry {
            element.children.iter().position(|node| {
                    matches!(node, Node::Element(e) if !matches!(e.local(), "xfrm" | "prstGeom" | "custGeom"))
                }).unwrap_or(element.children.len())
        } else {
            0
        };
        element.children.insert(at, Node::Element(fill));
    }
}
fn update_line_outline(line: &mut Element, outline: &ChartMarkerOutline, width: bool, dash: bool) {
    if width {
        if let Some(width) = outline.width_emu {
            line.set("w", &width.to_string());
        } else {
            line.attrs.retain(|(name, _)| name != "w");
        }
    }
    if dash {
        line.remove_ns("custDash", A);
        line.remove_ns("prstDash", A);
        if let Some(dash) = marker_dash_element(outline) {
            let at = line.children.iter().position(|node| {
                matches!(node, Node::Element(e) if !matches!(e.local(), "noFill" | "solidFill" | "gradFill" | "pattFill"))
            }).unwrap_or(line.children.len());
            line.children.insert(at, Node::Element(dash));
        }
    }
}
pub fn read(p: &Package, sheet_part: &str, sheet: &Element, data: &Sheet) -> Vec<Chart> {
    let load = || -> Result<Vec<Chart>> {
        let theme = super::shapes::theme(p);
        let font_theme = chart_font_theme(p);
        let rid = sheet
            .child_in_vocabulary("drawing")
            .and_then(|e| e.attr("r:id"))
            .ok_or("no drawing")?;
        let drawing = drawing_target(p, sheet_part, rid, "drawing")?;
        let dr = p.get(&drawing)?;
        let drels = p.get(&relpath(&drawing))?;
        let mut charts = vec![];
        for (z_order, anchor_node) in dr.elements().enumerate() {
            let anchor = read_anchor(anchor_node, data);
            let mut nodes = vec![];
            if anchor_node.child("grpSp").is_none() {
                anchor_node.all("chart", &mut nodes);
            }
            for chart in nodes
                .into_iter()
                .filter(|chart| chart.namespace_uri() == Some(C))
            {
                if let Ok(Some(mut chart)) = read_chart(
                    chart,
                    (&drawing, &drels, p),
                    (&theme, font_theme.as_ref()),
                    data,
                    (
                        anchor.clone(),
                        z_order as u32,
                        drawing_skips_print(anchor_node),
                    ),
                    false,
                ) {
                    chart.hidden = anchor_node
                        .child("graphicFrame")
                        .is_some_and(chart_frame_hidden);
                    charts.push(chart);
                }
            }
        }
        Ok(charts)
    };
    load().unwrap_or_default()
}
pub(super) fn chart_frame_hidden(frame: &Element) -> bool {
    frame
        .child("nvGraphicFramePr")
        .and_then(|props| props.child("cNvPr"))
        .is_some_and(|props| matches!(props.attr("hidden").map(str::trim), Some("1" | "true")))
}
fn chart_part(
    chart: &Element,
    (drawing, drels, p): (&str, &Element, &Package),
) -> Result<Option<(String, Element)>> {
    let Some(id) = chart.attr("r:id") else {
        return Ok(None);
    };
    let Ok(part) = drawing_target_in(drels, drawing, id, "chart") else {
        return Ok(None);
    };
    Ok(Some((part.clone(), p.get(&part)?)))
}

fn update_bar_point_fill(series: &mut Element, index: u32, fill: Option<Element>) {
    if let Some(properties) = bar_point_properties(series, index, fill.is_some()) {
        replace_paint_element(properties, fill, true);
    }
}

fn bar_point_properties(series: &mut Element, index: u32, create: bool) -> Option<&mut Element> {
    let matches_index = |point: &Element| {
        point.local() == "dPt"
            && point
                .child("idx")
                .and_then(|idx| idx.attr("val"))
                .and_then(|value| value.parse::<u32>().ok())
                == Some(index)
    };
    if !series.elements().any(matches_index) {
        if !create {
            return None;
        }
        write_bar_points(series, [(index, None, None)]);
    }
    let point = series.elements_mut().find(|point| matches_index(point))?;
    if point.child("spPr").is_none() {
        if !create {
            return None;
        }
        let at = point.children.iter().position(|node| {
            matches!(node, Node::Element(e) if matches!(e.local(), "pictureOptions" | "extLst"))
        }).unwrap_or(point.children.len());
        point
            .children
            .insert(at, Node::Element(point.new_child("spPr")));
    }
    point.child_mut("spPr")
}

fn update_bar_point_outline(
    series: &mut Element,
    index: u32,
    style: Option<&ChartGridline>,
    [color, width, dash]: [bool; 3],
) {
    let Some(properties) = bar_point_properties(series, index, style.is_some()) else {
        return;
    };
    if properties.child("ln").is_none() && style.is_some() {
        let at = properties.children.iter().position(|node| {
            matches!(node, Node::Element(e) if matches!(e.local(), "effectLst" | "effectDag" | "scene3d" | "sp3d" | "extLst"))
        }).unwrap_or(properties.children.len());
        properties
            .children
            .insert(at, Node::Element(new_drawingml_line()));
    }
    if let Some(line) = properties.child_mut("ln") {
        if color {
            replace_paint(line, style.and_then(|style| style.color), false);
        }
        let default = ChartMarkerOutline::default();
        update_line_outline(
            line,
            style.map_or(&default, |style| &style.outline),
            width,
            dash,
        );
        if style.is_none()
            && line.children.is_empty()
            && line
                .attrs
                .iter()
                .all(|(name, _)| name == "xmlns" || name.starts_with("xmlns:"))
        {
            properties.remove("ln");
        }
    }
}

pub(super) fn grouped_chart_source(
    chart: &Element,
    relationships: (&str, &Element, &Package),
) -> Result<Option<String>> {
    let Some((_, xml)) = chart_part(chart, relationships)? else {
        return Ok(None);
    };
    let Some(plot) = xml.child("chart").and_then(|chart| chart.child("plotArea")) else {
        return Ok(None);
    };
    let mut source: Option<String> = None;
    for series in plot
        .elements()
        .filter(|group| {
            matches!(
                group.local(),
                "barChart"
                    | "lineChart"
                    | "areaChart"
                    | "radarChart"
                    | "pieChart"
                    | "doughnutChart"
            )
        })
        .flat_map(|group| group.elements().filter(|element| element.local() == "ser"))
    {
        for name in ["cat", "val"] {
            let formula = series
                .child(name)
                .and_then(|container| {
                    container
                        .child("strRef")
                        .or_else(|| container.child("numRef"))
                })
                .and_then(|reference| reference.child("f"));
            let Some((name, _)) = formula.and_then(|formula| qualified_chart_area(&formula.text()))
            else {
                return Ok(None);
            };
            if name.contains(['[', ']'])
                || source
                    .as_ref()
                    .is_some_and(|old| !sheet_names_match(old, &name))
            {
                return Ok(None);
            }
            source = Some(name);
        }
    }
    Ok(source)
}

pub(super) fn grouped_chart_series_sources(
    chart: &Element,
    relationships: (&str, &Element, &Package),
) -> Result<Vec<Option<GroupedChartSeriesSource>>> {
    let Some((_, xml)) = chart_part(chart, relationships)? else {
        return Ok(Vec::new());
    };
    Ok(chart_series_sources(&xml, Default::default(), false))
}

pub(crate) fn workbook_chart_series_sources(
    chart: &Chart,
    sheet: &Sheet,
) -> Vec<Option<GroupedChartSeriesSource>> {
    chart_workbook_series_sources(chart, sheet, false)
}

pub(crate) fn grouped_named_chart_series_sources(
    chart: &Chart,
    sheet: &Sheet,
) -> Vec<Option<GroupedChartSeriesSource>> {
    chart_workbook_series_sources(chart, sheet, true)
}

pub(crate) fn chart_series_range_pending(chart: &Chart, index: usize) -> bool {
    (index == 0 && chart.edits.range)
        || chart
            .edits
            .series
            .get(&index)
            .is_some_and(|edit| edit.range)
        || (matches!(chart.kind.as_str(), "円" | "ドーナツ")
            && (chart.edits.pie_ring_ranges.contains(&index)
                || chart.edits.pie_added_rings.contains(&index)))
}

fn chart_workbook_series_sources(
    chart: &Chart,
    sheet: &Sheet,
    keep_local: bool,
) -> Vec<Option<GroupedChartSeriesSource>> {
    let pie = matches!(chart.kind.as_str(), "円" | "ドーナツ");
    if !pie
        && !matches!(
            chart.kind.as_str(),
            "棒" | "横棒" | "折れ線" | "面" | "レーダー"
        )
    {
        return Vec::new();
    }
    let Some(xml) = rendering_xml(chart) else {
        return Vec::new();
    };
    let sources = chart_series_sources(&xml, sheet.date_system, chart.prefer_cached_points);
    let count = if pie {
        1 + chart.pie.doughnut_rings.len()
    } else {
        chart.series.len()
    };
    (0..count)
        .map(|index| {
            let edits = chart.edits.series.get(&index);
            let original = match &chart.edits.series_order {
                Some(order) => order.get(index)?.or_else(|| edits?.source_template)?,
                None => index,
            };
            if chart_series_range_pending(chart, index) {
                return None;
            }
            let mut source = sources.get(original)?.clone()?;
            if chart.prefer_cached_points {
                if source
                    .literal_values
                    .as_ref()
                    .is_some_and(|cache| cache.points.values().any(|value| !value.is_empty()))
                {
                    source.values = None;
                }
                if source
                    .literal_categories
                    .as_ref()
                    .is_some_and(|cache| cache.values().any(|label| !label.is_empty()))
                {
                    source.categories = None;
                }
            }
            if let Some([categories, values]) = edits.and_then(|edits| edits.source_ranges.as_ref())
            {
                let resolve = |formula| {
                    let (sheet, area) = match chart.resolved_reference(formula) {
                        Some(crate::chart_names::Value::Range { sheet, area }) => {
                            (sheet.clone(), *area)
                        }
                        _ => qualified_chart_area(formula)?,
                    };
                    Some(GroupedChartRange { sheet, area })
                };
                let category_points = chart
                    .resolved_reference(categories)
                    .and_then(crate::chart_names::Value::literal_points);
                let value_points = chart
                    .resolved_reference(values)
                    .and_then(crate::chart_names::Value::literal_points);
                let prefer_rows = chart
                    .resolved_reference(values)
                    .and_then(crate::chart_names::Value::points_by_row)
                    .unwrap_or(true);
                let categories = if categories.is_empty() || category_points.is_some() {
                    None
                } else {
                    Some(resolve(categories)?)
                };
                let values = if value_points.is_some() {
                    None
                } else {
                    Some(resolve(values)?)
                };
                if category_points.is_some() {
                    source.category_levels = None;
                    source.categories = None;
                } else if let Some(levels) = &mut source.category_levels {
                    let categories = categories?;
                    levels.points_by_row = category_level_orientation(
                        categories.area,
                        values.as_ref().map_or_else(
                            || {
                                value_points
                                    .as_ref()
                                    .map_or(1, |points| points.len() as u32)
                            },
                            |values| series_length(values.area),
                        ),
                        values
                            .as_ref()
                            .map_or(prefer_rows, |values| values.area.1 == values.area.3),
                    )?;
                    levels.range = categories;
                    levels.cached_levels.clear();
                } else {
                    source.categories = categories;
                }
                let literal_numbers = |points: &[crate::chart_names::Point]| ChartLiteralValues {
                    count: points.len() as u32,
                    points: points
                        .iter()
                        .enumerate()
                        .filter(|(_, point)| point.numeric || point.error)
                        .map(|(index, point)| (index as u32, point.value.clone()))
                        .collect(),
                    format: "General".into(),
                };
                source.values = values;
                source.literal_categories = category_points.as_ref().map(|points| {
                    points
                        .iter()
                        .enumerate()
                        .map(|(index, point)| (index as u32, point.value.clone()))
                        .collect()
                });
                source.literal_category_numbers = category_points
                    .as_ref()
                    .filter(|points| points.iter().all(|point| point.numeric))
                    .map(|points| literal_numbers(points));
                source.literal_values = value_points.as_ref().map(|points| literal_numbers(points));
            }
            if edits.is_some_and(|edits| edits.name)
                || (pie && chart.edits.pie_ring_names.contains(&index))
            {
                source.name = None;
            }
            let uses_another_sheet = source
                .values
                .iter()
                .chain(source.categories.as_ref())
                .chain(source.name.as_ref())
                .any(|reference| !sheet_names_match(&reference.sheet, &sheet.name));
            let has_local_range = if pie {
                if index == 0 {
                    range(&chart.range).is_some()
                } else {
                    chart.pie.doughnut_rings[index - 1].range.is_some()
                }
            } else {
                chart.series[index].range.is_some()
            };
            (keep_local
                || !has_local_range
                || uses_another_sheet
                || source.categories.is_none()
                || (pie
                    && source
                        .literal_category_numbers
                        .iter()
                        .chain(&source.literal_values)
                        .any(|cache| {
                            let format = cache.format.trim();
                            !format.is_empty() && !format.eq_ignore_ascii_case("General")
                        }))
                || (source.values.is_none() && source.literal_values.is_some()))
            .then_some(source)
        })
        .collect()
}

// Numeric series store their authoritative X/Y/size references in chart XML.
// Validate every dimension before changing any of them, so a partial window or
// a name on one axis cannot leave points paired with unrelated records.
fn resized_numeric_records(
    chart: &Chart,
    sheet: &Sheet,
    column: impl Fn(&str) -> Option<u32>,
    first: u32,
    last: u32,
) -> Option<Vec<u8>> {
    let (group, fields): (_, &[_]) = match chart.kind.as_str() {
        "散布図" => ("scatterChart", &["xVal", "yVal"]),
        "バブル" => ("bubbleChart", &["xVal", "yVal", "bubbleSize"]),
        _ => return None,
    };
    let mut xml = super::xml::parse(chart.source_xml.as_deref()?).ok()?;
    let group = xml.child_ns_mut("chart", C)?
        .child_ns_mut("plotArea", C)?
        .child_ns_mut(group, C)?;
    let mut changed = false;
    for series in group.elements_mut().filter(|e| e.local() == "ser" && e.namespace_uri() == Some(C)) {
        let columns = fields.iter().map(|&field| {
            let reference = scatter_value_reference(series.child_ns(field, C)?, field == "xVal")?;
            let formula = reference.child_ns("f", C)?;
            if formula.elements().next().is_some() {
                return None;
            }
            Some((reference.local().to_owned(), column(&formula.text())?))
        }).collect::<Option<Vec<_>>>();
        let Some(columns) = columns else { continue };
        for (&field, (kind, col)) in fields.iter().zip(columns) {
            let reference = series.child_ns_mut(field, C)?.child_ns_mut(&kind, C)?;
            let formula = reference.child_ns_mut("f", C)?;
            formula.children.retain(|n| !matches!(n, Node::Text(_)));
            let range = scatter_reference_formula(sheet, (first, col, last, col));
            formula.children.push(Node::Text(range));
            refresh_reference_cache(reference, sheet);
        }
        changed = true;
    }
    changed.then(|| xml.bytes())
}

// Primary series use the pending range edits below. Other plot groups store
// both an XML reference for saving and a parsed source for immediate rendering.
// Match by series ID, since legend order can differ from the group order.
fn resize_combination_records(
    chart: &Chart,
    data: &Sheet,
    column: impl Fn(&str) -> Option<u32>,
    hierarchy: impl Fn(&str, &str) -> Option<[String; 2]>,
    first: u32,
    last: u32,
) -> Option<Chart> {
    let mut xml = super::xml::parse(chart.source_xml.as_deref()?).ok()?;
    let plot = xml.child_ns_mut("chart", C)?.child_ns_mut("plotArea", C)?;
    let members = combination_data_members(plot).ok()??;
    if members.len() != chart.series.len() + chart.shared_axis_series.len() {
        return None;
    }
    let mut resized = chart.clone();
    let mut changed = false;
    for member in &mut resized.shared_axis_series {
        let id = member.source_id?;
        let group = plot.elements_mut().nth(member.plot_group)?;
        let series = group.elements_mut().find(|node| {
            node.namespace_uri() == Some(C) && node.local() == "ser"
                && chart_series_id(node) == Some(id)
        })?;
        let Some(source) = member.source.as_mut() else { continue };
        // A missing cat element requests ordinal labels. Never turn those
        // into a reference to a neighbouring column during table edits.
        if series.child_ns("cat", C).is_none() {
            let Some(values) = &mut source.values else { continue };
            let Some(reference) = series.child_ns_mut("val", C)
                .and_then(|v| v.child_ns_mut("numRef", C)) else { continue };
            let Some(formula) = reference.child_ns_mut("f", C) else { continue };
            if formula.elements().next().is_some() { continue; }
            let Some(col) = column(&formula.text()) else { continue };
            values.area = (first, col, last, col);
            formula.children.retain(|n| !matches!(n, Node::Text(_)));
            formula.children.push(Node::Text(scatter_reference_formula(data, values.area)));
            refresh_reference_cache(reference, data);
            changed = true;
            continue;
        }
        if let (Some(levels), Some(values)) = (&mut source.category_levels, &mut source.values) {
            let formula = |field: &str, kind: &str| {
                let node = series.child_ns(field, C)?.child_ns(kind, C)?.child_ns("f", C)?;
                node.elements().next().is_none().then(|| node.text())
            };
            let Some(ranges) = formula("cat", "multiLvlStrRef").zip(formula("val", "numRef"))
                .and_then(|(cat, val)| hierarchy(&cat, &val)) else { continue };
            if !levels.points_by_row { continue; }
            update_independent_series_references(series, &ranges).ok()?;
            refresh_reference_cache(series.child_ns_mut("val", C)?.child_ns_mut("numRef", C)?, data);
            refresh_category_levels(series, data, &[]);
            levels.range.area.2 = last;
            levels.cached_levels.clear();
            values.area.2 = last;
            changed = true;
            continue;
        }
        let (Some(categories), Some(values)) = (&mut source.categories, &mut source.values)
            else { continue };
        let reference = |field: &str| {
            let node = series.child_ns(field, C)?;
            let reference = node.child_ns("strRef", C).or_else(|| node.child_ns("numRef", C))?;
            let formula = reference.child_ns("f", C)?;
            if formula.elements().next().is_some() {
                return None;
            }
            Some((reference.local().to_owned(), column(&formula.text())?))
        };
        let (Some(cat), Some(val)) = (reference("cat"), reference("val")) else { continue };
        for (field, (kind, col), range) in [("cat", cat, categories), ("val", val, values)] {
            let node = series.child_ns_mut(field, C)?.child_ns_mut(&kind, C)?;
            let formula = node.child_ns_mut("f", C)?;
            range.area = (first, col, last, col);
            formula.children.retain(|n| !matches!(n, Node::Text(_)));
            formula.children.push(Node::Text(scatter_reference_formula(data, range.area)));
            refresh_reference_cache(node, data);
        }
        if let Some(area) = &mut member.series.range
            && let Some((top, left, _, right)) = crate::model::range(area)
        {
            *area = format!("{}:{}", address(top, left), address(last, right));
        }
        changed = true;
    }
    if changed {
        resized.source_xml = Some(xml.bytes().into());
        resized.edits.restore_source = true;
    }
    Some(resized)
}

/// Keep series that use exactly the table's detail rows aligned with record edits.
/// Titles, named formulas, and intentionally shorter windows stay independent.
pub(crate) fn resize_record_charts(
    sheets: &mut [Sheet],
    source: usize,
    (first, left, last, right): PrintArea,
    new_last: u32,
) {
    if new_last == last || new_last < first || new_last - first >= 10_000 {
        return;
    }
    let data = &sheets[source];
    let column = |formula: &str| {
        let (a, b, z, d) = local_formula_area(formula, data)?;
        (a == first && z == last && b == d && (left..=right).contains(&b)).then_some(b)
    };
    // Multi-level categories occupy a rectangle. Keep the full width and
    // resize only when both axes follow the entire detail row interval.
    let hierarchy = |categories: &str, values: &str| {
        let (a, b, z, d) = local_formula_area(categories, data)?;
        let val = column(values)?;
        (a == first && z == last && left <= b && d <= right && d - b < 32).then(|| [
            scatter_reference_formula(data, (first, b, new_last, d)),
            scatter_reference_formula(data, (first, val, new_last, val)),
        ])
    };
    let mut numeric = Vec::new();
    let mut combinations = Vec::new();
    let mut updates = Vec::new();
    for (owner, sheet) in sheets.iter().enumerate() {
        for (frame, chart) in sheet.charts.iter().enumerate() {
            if chart.prefer_cached_points {
                continue;
            }
            if !chart.shared_axis_series.is_empty() {
                if chart.source_part.as_deref().is_some_and(|part| !chart_part_is_unique(sheets, part)) {
                    continue;
                }
                let Some(resized) = resize_combination_records(chart, data, column, hierarchy, first, new_last)
                    else { continue };
                combinations.push((owner, frame, resized));
            }
            if let Some(xml) = resized_numeric_records(chart, data, column, first, new_last) {
                numeric.push((owner, frame, xml));
                continue;
            }
            let pie = matches!(chart.kind.as_str(), "円" | "ドーナツ");
            if !(pie || matches!(chart.kind.as_str(), "棒" | "横棒" | "折れ線" | "面" | "レーダー"))
            {
                continue;
            }
            let count = if pie { 1 + chart.pie.doughnut_rings.len() } else { chart.series.len().max(1) };
            for index in 0..count {
                let Some(([categories, values], hierarchical)) = referenced_series_ranges(chart, sheet, index)
                    else { continue };
                if categories.is_empty() {
                    if !pie && index < chart.series.len() && let Some(val) = column(&values) {
                        let formula = scatter_reference_formula(data, (first, val, new_last, val));
                        updates.push((owner, frame, index, false, false, String::new(),
                            [String::new(), formula]));
                    }
                    continue;
                }
                if hierarchical {
                    if !pie && index < chart.series.len()
                        && let Some(ranges) = hierarchy(&categories, &values)
                    {
                        updates.push((owner, frame, index, false, false, String::new(), ranges));
                    }
                    continue;
                }
                let (Some(cat), Some(val)) = (column(&categories), column(&values)) else {
                    continue;
                };
                let local = owner == source && cat <= val;
                if !local && (pie || index >= chart.series.len()) {
                    continue;
                }
                let formula = |c| scatter_reference_formula(data, (first, c, new_last, c));
                let area = format!("{}:{}", address(first, cat), address(new_last, val));
                updates.push((owner, frame, index, pie, local, area, [formula(cat), formula(val)]));
            }
        }
    }
    for (owner, frame, resized) in combinations {
        sheets[owner].charts[frame] = resized;
    }
    for (owner, frame, xml) in numeric {
        let chart = &mut sheets[owner].charts[frame];
        chart.source_xml = Some(xml.into());
        chart.edits.restore_source = true;
    }
    for (owner, frame, i, pie, local, area, formulas) in updates {
        let chart = &mut sheets[owner].charts[frame];
        if !local {
            let edit = chart.edits.series.entry(i).or_default();
            edit.source_ranges = Some(formulas);
            edit.range = false;
            chart.series[i].range = None;
            if i == 0 {
                chart.range.clear();
                chart.edits.range = false;
            }
            continue;
        }
        if let Some(edit) = chart.edits.series.get_mut(&i) {
            edit.source_ranges = None;
        }
        if i == 0 {
            chart.range.clone_from(&area);
            chart.edits.range = true;
        }
        if pie {
            if i > 0 {
                chart.pie.doughnut_rings[i - 1].range = Some(area);
                chart.edits.pie_ring_ranges.insert(i);
            }
        } else if let Some(series) = chart.series.get_mut(i) {
            series.range = Some(area);
            if i > 0 {
                chart.edits.series.entry(i).or_default().range = true;
            }
        }
    }
}

pub(crate) fn referenced_series_ranges(
    chart: &Chart,
    sheet: &Sheet,
    index: usize,
) -> Option<([String; 2], bool)> {
    if let Some(ranges) = chart
        .edits
        .series
        .get(&index)
        .and_then(|edit| edit.source_ranges.clone())
    {
        let hierarchical = workbook_chart_series_sources(chart, sheet)
            .get(index)
            .and_then(Option::as_ref)
            .is_some_and(|source| source.category_levels.is_some());
        return Some((ranges, hierarchical));
    }
    if let Some(xml) = chart
        .source_xml
        .as_deref()
        .and_then(|bytes| super::xml::parse(bytes).ok())
        && let Some(group) = xml
            .child_ns("chart", C)
            .and_then(|chart| chart.child_ns("plotArea", C))
            .and_then(primary_chart_group)
    {
        let original = chart
            .edits
            .series_order
            .as_ref()
            .and_then(|order| order.get(index))
            .copied()
            .flatten()
            .unwrap_or(index);
        if let Some(series) = group
            .elements()
            .filter(|node| node.local() == "ser" && node.namespace_uri() == Some(C))
            .nth(original)
        {
            let reference = |name| {
                series
                    .child_ns(name, C)
                    .and_then(|data| {
                        data.child_ns("strRef", C)
                            .or_else(|| data.child_ns("numRef", C))
                            .or_else(|| data.child_ns("multiLvlStrRef", C))
                    })
                    .and_then(|reference| reference.child_ns("f", C))
                    .map(Element::text)
            };
            if matches!(
                chart.kind.as_str(),
                "棒" | "横棒" | "折れ線" | "面" | "レーダー"
            ) && series.child_ns("cat", C).is_none()
                && let Some(values) = reference("val")
            {
                return Some(([String::new(), values], false));
            }
            if let (Some(categories), Some(values)) = (reference("cat"), reference("val"))
                && [&categories, &values]
                    .iter()
                    .any(|f| crate::chart_names::candidate(f).is_some())
            {
                let hierarchical = series
                    .child_ns("cat", C)
                    .and_then(|data| data.child_ns("multiLvlStrRef", C))
                    .is_some();
                return Some(([categories, values], hierarchical));
            }
        }
    }
    let formula = |range: GroupedChartRange| {
        let (a, b, z, d) = range.area;
        format!(
            "'{}'!{}:{}",
            range.sheet.replace('\'', "''"),
            address(a, b),
            address(z, d)
        )
    };
    if let Some(source) = workbook_chart_series_sources(chart, sheet)
        .into_iter()
        .nth(index)
        .flatten()
    {
        let hierarchical = source.category_levels.is_some();
        let categories = source
            .categories
            .or_else(|| source.category_levels.map(|levels| levels.range))?;
        return Some(([formula(categories), formula(source.values?)], hierarchical));
    }
    if !matches!(
        chart.kind.as_str(),
        "棒" | "横棒" | "折れ線" | "面" | "レーダー" | "円" | "ドーナツ"
    ) {
        return None;
    }
    let local = if index == 0 {
        chart.range.as_str()
    } else if matches!(chart.kind.as_str(), "円" | "ドーナツ") {
        chart
            .pie
            .doughnut_rings
            .get(index.checked_sub(1)?)?
            .range
            .as_deref()?
    } else {
        chart.series.get(index)?.range.as_deref()?
    };
    let (first_row, first_col, last_row, last_col) = range(local)?;
    let source = |col| {
        formula(GroupedChartRange {
            sheet: sheet.name.clone(),
            area: (first_row, col, last_row, col),
        })
    };
    Some(([source(first_col), source(last_col)], false))
}

pub(crate) fn chart_series_references(
    sheet: &Sheet,
    sheets: &[Sheet],
    input: [&str; 2],
    hierarchical: bool,
) -> Result<[String; 2]> {
    chart_series_references_with_names(sheet, sheets, input, hierarchical, &BTreeMap::new())
}

pub(crate) fn chart_input_reference<'a>(
    sheet: &'a Sheet,
    sheets: &'a [Sheet],
    input: &str,
    bindings: &BTreeMap<String, crate::chart_names::Value>,
) -> Result<(&'a Sheet, PrintArea, String)> {
    let text = crate::chart_names::body(input);
    if crate::chart_names::candidate(text).is_some() {
        return match bindings.get(text) {
            Some(crate::chart_names::Value::Range { sheet, area }) => {
                let source = sheets
                    .iter()
                    .find(|s| sheet_names_match(&s.name, sheet))
                    .ok_or("名前の参照先シートがありません")?;
                Ok((source, *area, text.to_string()))
            }
            Some(crate::chart_names::Value::Error(error)) => {
                Err(format!("名前「{text}」の参照を確認してください: {error}"))
            }
            Some(
                crate::chart_names::Value::Scalar { .. } | crate::chart_names::Value::Array { .. },
            ) => Err("系列にはセル範囲を返す名前を指定してください".into()),
            None => {
                Err("名前が見つからないか、未対応の式・範囲・外部ブックを参照しています".into())
            }
        };
    }
    let (source, area) = if text.contains('!') {
        let (name, area) =
            qualified_chart_area(text).ok_or("シート名とセル範囲を確認してください")?;
        let source = sheets
            .iter()
            .find(|sheet| sheet_names_match(&name, &sheet.name))
            .ok_or("参照先のシートがこのブックにありません")?;
        (source, area)
    } else {
        (
            sheet,
            range(text).ok_or("セル範囲を A1:A10 の形式で入力してください")?,
        )
    };
    Ok((source, area, scatter_reference_formula(source, area)))
}

pub(crate) fn chart_series_references_with_names(
    sheet: &Sheet,
    sheets: &[Sheet],
    input: [&str; 2],
    hierarchical: bool,
    bindings: &BTreeMap<String, crate::chart_names::Value>,
) -> Result<[String; 2]> {
    let data = |input: &str, numeric: bool| -> Result<(Option<PrintArea>, u32, String)> {
        let text = crate::chart_names::body(input);
        if crate::chart_names::candidate(text).is_some()
            && let Some(points) = bindings
                .get(text)
                .and_then(crate::chart_names::Value::literal_points)
        {
            if numeric
                && matches!(
                    bindings.get(text),
                    Some(crate::chart_names::Value::Scalar { numeric: false, .. })
                )
            {
                return Err("値には数値を返す名前を指定してください".into());
            }
            return Ok((None, points.len() as u32, text.to_owned()));
        }
        let (_, area, formula) = chart_input_reference(sheet, sheets, input, bindings)?;
        Ok((Some(area), series_length(area), formula))
    };
    let (categories, category_count, category_formula) = data(input[0], false)?;
    let (values, value_count, value_formula) = data(input[1], true)?;
    let linear =
        |(a, b, z, d): PrintArea| (a == z || b == d) && series_length((a, b, z, d)) <= 10_000;
    if values.is_some_and(|area| !linear(area)) {
        return Err("値の範囲は1行または1列、1万セル以内です".into());
    }
    if hierarchical && let Some(categories) = categories {
        category_level_orientation(
            categories,
            value_count,
            bindings
                .get(crate::chart_names::body(input[1]))
                .and_then(crate::chart_names::Value::points_by_row)
                .unwrap_or_else(|| values.is_none_or(|area| area.1 == area.3)),
        )
        .ok_or("階層付き項目は、値と同じ項目数で32階層以内にしてください")?;
    } else if categories.is_some_and(|area| !linear(area)) || category_count != value_count {
        return Err("項目と値のセル数をそろえてください".into());
    }
    Ok([category_formula, value_formula])
}

fn series_length((row, col, last_row, last_col): PrintArea) -> u32 {
    (last_row - row).max(last_col - col) + 1
}

fn chart_series_sources(
    xml: &Element,
    date_system: crate::date_format::DateSystem,
    prefer_cached_points: bool,
) -> Vec<Option<GroupedChartSeriesSource>> {
    let plot = xml.child("chart").and_then(|chart| chart.child("plotArea"));
    let group = plot.and_then(|plot| {
        plot.elements().find(|group| {
            matches!(
                group.local(),
                "barChart"
                    | "lineChart"
                    | "areaChart"
                    | "radarChart"
                    | "pieChart"
                    | "doughnutChart"
            )
        })
    });
    group.map_or_else(Vec::new, |group| {
        chart_group_series_sources(plot, group, date_system, prefer_cached_points)
    })
}

fn chart_group_series_sources(
    plot: Option<&Element>,
    group: &Element,
    date_system: crate::date_format::DateSystem,
    prefer_cached_points: bool,
) -> Vec<Option<GroupedChartSeriesSource>> {
    if !(matches!(group.local(), "pieChart" | "doughnutChart" | "radarChart")
        || matches!(
            (
                group.local(),
                group.child("grouping").and_then(|node| node.attr("val"))
            ),
            (
                "barChart",
                None | Some("clustered" | "stacked" | "percentStacked")
            ) | (
                "lineChart" | "areaChart",
                None | Some("standard" | "stacked" | "percentStacked")
            )
        ))
    {
        return Vec::new();
    }
    let reference = |series: &Element, name| {
        let formula = series
            .child(name)
            .and_then(|container| {
                container
                    .child("strRef")
                    .or_else(|| container.child("numRef"))
            })?
            .child("f")?;
        let (sheet, area @ (row, col, last_row, last_col)) = qualified_chart_area(&formula.text())?;
        (!sheet.contains(['[', ']'])
            && (row == last_row || col == last_col)
            && (last_row - row).max(last_col - col) < 10_000)
            .then_some(GroupedChartRange { sheet, area })
    };
    group
        .elements()
        .filter(|element| element.local() == "ser")
        .take(64)
        .map(|series| {
            let count = |(a, b, z, d): PrintArea| (z - a).max(d - b) + 1;
            let (values, literal_values, value_count) = if let Some(literal) = series
                .child("val")
                .and_then(|values| values.child("numLit"))
            {
                let values = chart_numeric_points(literal, None)?;
                let value_count = values.count;
                (None, Some(values), value_count)
            } else if let Some(values) = reference(series, "val") {
                let value_count = count(values.area);
                let cached = series
                    .child("val")
                    .and_then(|values| values.child("numRef"))
                    .and_then(|reference| reference.child("numCache"))
                    .and_then(|cache| chart_numeric_points(cache, Some(value_count)));
                (Some(values), cached, value_count)
            } else {
                let values = series
                    .child("val")?
                    .child("numRef")?
                    .child("numCache")
                    .and_then(|cache| chart_numeric_points(cache, None))?;
                let count = values.count;
                (None, Some(values), count)
            };
            let mut literal_category_numbers = None;
            let (categories, literal_categories) = if let Some(cat) = series.child("cat") {
                if let Some(literal) = cat.child("strLit").or_else(|| cat.child("numLit")) {
                    let (labels, numbers) =
                        chart_category_points(literal, value_count, date_system)?;
                    literal_category_numbers = numbers;
                    (None, Some(labels))
                } else if cat.child("multiLvlStrRef").is_some() {
                    (None, None)
                } else {
                    let categories = reference(series, "cat");
                    let cached = cat
                        .child("strRef")
                        .and_then(|node| node.child("strCache"))
                        .or_else(|| cat.child("numRef")?.child("numCache"))
                        .and_then(|cache| chart_category_points(cache, value_count, date_system));
                    let labels = cached.map(|(labels, numbers)| {
                        literal_category_numbers = numbers;
                        labels
                    });
                    (categories, labels)
                }
            } else {
                (None, None)
            };
            let category_levels = match series
                .child("cat")
                .and_then(|cat| cat.child("multiLvlStrRef"))
            {
                Some(reference) => {
                    let mut levels = chart_category_levels(
                        reference,
                        value_count,
                        values.as_ref(),
                        series.child("val").and_then(rendered_points_by_row),
                    )?;
                    levels.show_all_levels = !chart_axis(plot, group, false)
                        .and_then(|axis| axis.child_ns("noMultiLvlLbl", C))
                        .is_some_and(chart_boolean_enabled);
                    Some(levels)
                }
                None => None,
            };
            // Pie slices are indexed by the value series. Missing categories
            // leave unlabeled slices and extra categories have no slice.
            (matches!(group.local(), "pieChart" | "doughnutChart")
                || categories
                    .as_ref()
                    .is_none_or(|categories| count(categories.area) == value_count))
            .then(|| GroupedChartSeriesSource {
                categories,
                literal_categories,
                literal_category_numbers,
                category_levels,
                values,
                literal_values,
                name: reference(series, "tx").filter(|source| {
                    let (r, c, z, d) = source.area;
                    (r, c) == (z, d)
                        && series.child_ns("tx", C).is_some_and(|tx| {
                            chart_text_formula(tx, prefer_cached_points).is_some()
                        })
                }),
            })
        })
        .collect()
}

fn chart_cache_children<'a>(
    node: &'a Element,
    name: &'static str,
) -> impl Iterator<Item = &'a Element> {
    node.elements()
        .filter(move |child| child.local() == name && child.namespace_uri() == node.namespace_uri())
}

fn chart_category_points(
    node: &Element,
    count: u32,
    date_system: crate::date_format::DateSystem,
) -> Option<(BTreeMap<u32, String>, Option<ChartLiteralValues>)> {
    let mut numbers = matches!(node.local(), "numLit" | "numCache").then(|| ChartLiteralValues {
        count,
        points: BTreeMap::new(),
        format: chart_cache_children(node, "formatCode")
            .next()
            .map_or_else(|| "General".into(), chart_value),
    });
    let mut labels = BTreeMap::new();
    for point in chart_cache_children(node, "pt") {
        let index = point.attr("idx")?.trim_ascii().parse::<u32>().ok()?;
        if index >= count.min(10_000) {
            continue;
        }
        let raw = chart_cache_children(point, "v")
            .next()
            .map_or_else(String::new, chart_value);
        let label = if let Some(numbers) = &mut numbers {
            let raw = raw.trim_ascii();
            let label = crate::number_format::numeric_in(raw, &numbers.format, date_system);
            numbers.points.insert(index, raw.to_owned());
            label
        } else {
            raw
        };
        labels.insert(index, label);
    }
    Some((labels, numbers))
}

pub(super) fn has_cached_points(cache: &Element) -> bool {
    cache.elements().any(|child| {
        child.namespace_uri() == Some(C)
            && match child.local() {
                "pt" => child
                    .child_ns("v", C)
                    .is_some_and(|value| !value.text().is_empty()),
                "lvl" => has_cached_points(child),
                _ => false,
            }
    })
}

fn chart_numeric_points(
    node: &Element,
    reference_count: Option<u32>,
) -> Option<ChartLiteralValues> {
    let count = reference_count
        .or_else(|| {
            chart_cache_children(node, "ptCount")
                .next()?
                .attr("val")?
                .trim_ascii()
                .parse()
                .ok()
        })
        .map(|count| count.min(10_000));
    let mut points = BTreeMap::new();
    for point in chart_cache_children(node, "pt") {
        let index = point.attr("idx")?.trim_ascii().parse::<u32>().ok()?;
        if index < count.unwrap_or(10_000) {
            let value = chart_cache_children(point, "v")
                .next()
                .map_or_else(String::new, chart_value);
            points.insert(index, value.trim_ascii().to_owned());
        }
    }
    let count = count.unwrap_or_else(|| points.last_key_value().map_or(0, |(&index, _)| index + 1));
    let format = chart_cache_children(node, "formatCode")
        .next()
        .map_or_else(|| "General".into(), chart_value);
    Some(ChartLiteralValues {
        count,
        points,
        format,
    })
}

fn chart_category_levels(
    reference: &Element,
    value_count: u32,
    values: Option<&GroupedChartRange>,
    prefer_rows: Option<bool>,
) -> Option<ChartCategoryLevels> {
    let (sheet, area) = qualified_chart_area(&reference.child("f")?.text())?;
    if sheet.contains(['[', ']']) || value_count == 0 {
        return None;
    }
    let points_by_row = category_level_orientation(
        area,
        value_count,
        prefer_rows.unwrap_or_else(|| values.is_none_or(|values| values.area.1 == values.area.3)),
    )?;
    let cached_levels = chart_cache_children(reference, "multiLvlStrCache")
        .next()
        .map(|cache| {
            let mut levels: Vec<_> = chart_cache_children(cache, "lvl")
                .take(33)
                .map(|level| {
                    chart_cache_children(level, "pt")
                        .filter_map(|point| {
                            let index = point.attr("idx")?.trim_ascii().parse::<u32>().ok()?;
                            (index < value_count && index < 10_000).then(|| {
                                (
                                    index,
                                    chart_cache_children(point, "v")
                                        .next()
                                        .map_or_else(String::new, chart_value),
                                )
                            })
                        })
                        .collect()
                })
                .collect();
            if levels.len() > 32 {
                levels.clear();
            }
            levels.reverse();
            levels
        })
        .unwrap_or_default();
    Some(ChartCategoryLevels {
        range: GroupedChartRange { sheet, area },
        points_by_row,
        show_all_levels: true,
        cached_levels,
    })
}

fn category_level_orientation(
    (row, col, last_row, last_col): PrintArea,
    value_count: u32,
    prefer_rows: bool,
) -> Option<bool> {
    let rows = last_row - row + 1;
    let cols = last_col - col + 1;
    match (
        rows == value_count && cols <= 32,
        cols == value_count && rows <= 32,
    ) {
        (true, true) => Some(prefer_rows),
        (true, false) => Some(true),
        (false, true) => Some(false),
        (false, false) => None,
    }
}

type BubbleSizes = (Vec<Vec<Option<f64>>>, f64, bool);
type ScatterLabelSource = (Option<GroupedChartRange>, Option<String>);

pub(crate) struct ScatterData {
    pub bubbles: Option<BubbleSizes>,
    pub negative_bubbles: Vec<BTreeSet<usize>>,
    pub points: Vec<Vec<Option<[f64; 2]>>>,
    pub span: Vec<Vec<bool>>,
    pub hidden_series: Vec<bool>,
    pub names: Vec<Option<String>>,
    pub label_sources: Vec<[ScatterLabelSource; 3]>,
    pub x_scale: ChartScale,
    pub x_crossing: ChartCrossing,
    pub x_format: String,
    pub y_format: String,
    pub x_date_system: Option<DateSystem>,
    pub y_date_system: Option<DateSystem>,
    pub cached_date_system: Option<DateSystem>,
    pub x_major_unit: Option<f64>,
    pub x_display: Option<ChartAxisDisplay>,
    pub style: String,
}

pub(crate) fn scatter_series_ranges(chart: &Chart, index: usize) -> Option<[String; 2]> {
    numeric_series_ranges(chart, index, "scatterChart", ["xVal", "yVal"])
}

pub(crate) fn bubble_series_ranges(chart: &Chart, index: usize) -> Option<[String; 3]> {
    numeric_series_ranges(chart, index, "bubbleChart", ["xVal", "yVal", "bubbleSize"])
}

pub(crate) fn bubble_options(chart: &Chart) -> Option<(u16, bool, bool)> {
    let xml = rendering_xml(chart)?;
    Some(read_bubble_options(
        xml.child_ns("chart", C)?
            .child_ns("plotArea", C)?
            .child_ns("bubbleChart", C)?,
    ))
}

pub(super) fn read_bubble_options(group: &Element) -> (u16, bool, bool) {
    let option = |name| group.child_ns(name, C);
    let scale = option("bubbleScale")
        .and_then(|e| e.attr("val").map(str::trim))
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|value| *value <= 300)
        .unwrap_or(100);
    let by_area = option("sizeRepresents").and_then(|e| e.attr("val").map(str::trim)) != Some("w");
    let show_negative = option("showNegBubbles")
        .is_some_and(|e| matches!(e.attr("val").map(str::trim), None | Some("1" | "true")));
    (scale, by_area, show_negative)
}

pub(crate) fn edit_bubble_options(
    chart: &Chart,
    scale: u16,
    by_area: bool,
    show_negative: bool,
) -> Result<Option<Vec<u8>>> {
    if scale > 300 {
        return Err("バブルの倍率は 0〜300% です".into());
    }
    let mut xml = super::xml::parse(
        chart
            .source_xml
            .as_deref()
            .ok_or("グラフの元データがありません")?,
    )?;
    let group = xml
        .child_ns_mut("chart", C)
        .and_then(|root| root.child_ns_mut("plotArea", C))
        .and_then(|plot| plot.child_ns_mut("bubbleChart", C))
        .ok_or("バブルチャートがありません")?;
    let old = read_bubble_options(group);
    if old == (scale, by_area, show_negative) {
        return Ok(None);
    }
    if old.0 != scale {
        set_axis_value(
            group,
            "bubbleScale",
            &scale.to_string(),
            &["showNegBubbles", "sizeRepresents", "axId", "extLst"],
        );
    }
    if old.2 != show_negative {
        set_axis_value(
            group,
            "showNegBubbles",
            if show_negative { "1" } else { "0" },
            &["sizeRepresents", "axId", "extLst"],
        );
    }
    if old.1 != by_area {
        set_axis_value(
            group,
            "sizeRepresents",
            if by_area { "area" } else { "w" },
            &["axId", "extLst"],
        );
    }
    Ok(Some(xml.bytes()))
}

#[test]
fn bubble_options_read_and_edit_only_chart_elements() {
    let mut chart = Chart::new("", "バブル", "A1:C2");
    chart.source_xml = Some(format!(
        r#"<c:chartSpace xmlns:c="{C}" xmlns:o="urn:other"><o:chart/><c:chart><o:plotArea/><c:plotArea><o:bubbleChart/><c:bubbleChart><o:bubbleScale val="70"/><c:bubbleScale val=" 150 "/><o:sizeRepresents val="area"/><c:sizeRepresents val=" w "/><o:showNegBubbles val="0"/><c:showNegBubbles val=" true "/></c:bubbleChart></c:plotArea></c:chart></c:chartSpace>"#
    ).into_bytes().into());
    assert_eq!(bubble_options(&chart), Some((150, false, true)));
    assert!(
        edit_bubble_options(&chart, 150, false, true)
            .unwrap()
            .is_none()
    );
    chart.source_xml = edit_bubble_options(&chart, 125, true, false)
        .unwrap()
        .map(Into::into);
    assert_eq!(bubble_options(&chart), Some((125, true, false)));
    let xml = super::xml::parse(chart.source_xml.as_deref().unwrap()).unwrap();
    let group = xml
        .child_ns("chart", C)
        .unwrap()
        .child_ns("plotArea", C)
        .unwrap()
        .child_ns("bubbleChart", C)
        .unwrap();
    for (name, value) in [
        ("bubbleScale", "70"),
        ("sizeRepresents", "area"),
        ("showNegBubbles", "0"),
    ] {
        assert_eq!(
            group.child_ns(name, "urn:other").unwrap().attr("val"),
            Some(value)
        );
    }
}

fn numeric_series_ranges<const N: usize>(
    chart: &Chart,
    index: usize,
    group: &str,
    fields: [&str; N],
) -> Option<[String; N]> {
    let xml = super::xml::parse(chart.source_xml.as_deref()?).ok()?;
    let series = xml
        .child_ns("chart", C)?
        .child_ns("plotArea", C)?
        .child_ns(group, C)?
        .elements()
        .filter(|node| node.local() == "ser" && node.namespace_uri() == Some(C))
        .nth(index)?;
    Some(fields.map(|name| {
        series
            .child_ns(name, C)
            .and_then(|data| scatter_value_reference(data, name == "xVal"))
            .and_then(|reference| reference.child_ns("f", C))
            .map_or_else(String::new, Element::text)
    }))
}

fn scatter_value_reference(container: &Element, allow_strings: bool) -> Option<&Element> {
    container.child_ns("numRef", C).or_else(|| {
        allow_strings
            .then(|| container.child_ns("strRef", C))
            .flatten()
    })
}

fn scatter_reference_cache(reference: &Element) -> Option<&Element> {
    let cache_name = if reference.local() == "strRef" {
        "strCache"
    } else {
        "numCache"
    };
    reference.child_ns(cache_name, C)
}

fn read_scatter_style(group: &Element) -> &str {
    group
        .child_ns("scatterStyle", C)
        .and_then(|style| style.attr("val"))
        .map(str::trim)
        .unwrap_or("marker")
}

pub(crate) fn scatter_style_has_lines(style: &str) -> bool {
    matches!(style, "line" | "lineMarker" | "smooth" | "smoothMarker")
}

#[test]
fn scatter_line_style_ignores_same_named_extension_data() {
    let mut chart: Chart = serde_json::from_value(serde_json::json!({
        "kind": "散布図", "title": "", "range": "A1:B3"
    }))
    .unwrap();
    chart.source_xml = Some(r#"
        <c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:extra="urn:scatter-metadata">
          <c:chart><c:plotArea><c:scatterChart>
            <extra:scatterStyle val="marker"/>
            <c:scatterStyle val="line"/>
          </c:scatterChart></c:plotArea></c:chart>
        </c:chartSpace>"#.as_bytes().to_vec().into());
    assert!(
        scatter_style(&chart)
            .as_deref()
            .is_some_and(scatter_style_has_lines)
    );
    chart.source_xml = Some(
        edit_scatter_style(&chart, "smoothMarker")
            .unwrap()
            .unwrap()
            .into(),
    );
    assert_eq!(
        scatter_chart_data(&chart, &[]).unwrap().style,
        "smoothMarker"
    );
    let xml = super::xml::parse(chart.source_xml.as_deref().unwrap()).unwrap();
    let group = xml
        .child_ns("chart", C)
        .unwrap()
        .child_ns("plotArea", C)
        .unwrap()
        .child_ns("scatterChart", C)
        .unwrap();
    assert_eq!(
        group
            .child_ns("scatterStyle", "urn:scatter-metadata")
            .unwrap()
            .attr("val"),
        Some("marker")
    );
    assert!(!scatter_style_has_lines("none"));
}

pub(crate) fn scatter_style(chart: &Chart) -> Option<String> {
    let xml = rendering_xml(chart)?;
    let group = xml
        .child_ns("chart", C)?
        .child_ns("plotArea", C)?
        .child_ns("scatterChart", C)?;
    Some(read_scatter_style(group).into())
}

pub(crate) fn edit_scatter_style(chart: &Chart, style: &str) -> Result<Option<Vec<u8>>> {
    if !matches!(
        style,
        "marker" | "line" | "lineMarker" | "smooth" | "smoothMarker"
    ) {
        return Err("散布図の表示形式が不正です".into());
    }
    let mut xml = super::xml::parse(
        chart
            .source_xml
            .as_deref()
            .ok_or("散布図の元データがありません")?,
    )?;
    let group = xml
        .child_ns_mut("chart", C)
        .and_then(|chart| chart.child_ns_mut("plotArea", C))
        .and_then(|plot| plot.child_ns_mut("scatterChart", C))
        .ok_or("散布図の系列がありません")?;
    if read_scatter_style(group) == style {
        return Ok(None);
    }
    if let Some(node) = group.child_ns_mut("scatterStyle", C) {
        node.set("val", style);
    } else {
        let node = group.new_child("scatterStyle").with("val", style);
        group.children.insert(0, Node::Element(node));
    }
    Ok(Some(xml.bytes()))
}

fn axis_number(parent: Option<&Element>, name: &str) -> Option<f64> {
    parent?
        .child_ns(name, C)?
        .attr("val")?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

#[test]
fn axis_numbers_allow_whitespace_and_preserve_other_namespaces_when_edited() {
    let mut axis = super::xml::parse(
        format!(r#"<c:valAx xmlns:c="{C}" xmlns:other="urn:other"><c:scaling><c:min val=" 0 "/><c:max val=" 20 "/></c:scaling><other:majorUnit val="3"/><c:majorUnit val=" 5 "/><other:minorUnit val="7"/><c:minorUnit val=" 2.5 "/></c:valAx>"#).as_bytes(),
    ).unwrap();
    let numeric = read_scatter_x_axis(Some(&axis));
    assert_eq!(
        (numeric.scale.minimum, numeric.scale.maximum),
        (Some(0.), Some(20.))
    );
    assert_eq!(
        (numeric.major_unit, numeric.minor_unit),
        (Some(5.), Some(2.5))
    );
    assert_eq!(
        read_numeric_axis_display(&axis, &Default::default())
            .minor_unit
            .as_deref(),
        Some("2.5")
    );
    let mut display = read_numeric_axis_display(&axis, &Default::default());
    display.minor_unit = Some("1".into());
    update_axis_display(&mut axis, &display, false).unwrap();
    write_major_unit(&mut axis, Some(4.));
    assert_eq!(axis_number(Some(&axis), "minorUnit"), Some(1.));
    assert_eq!(axis_number(Some(&axis), "majorUnit"), Some(4.));
    display.minor_unit = None;
    update_axis_display(&mut axis, &display, false).unwrap();
    write_major_unit(&mut axis, None);
    let saved = super::xml::parse(&axis.bytes()).unwrap();
    for (element, value) in [("majorUnit", "3"), ("minorUnit", "7")] {
        assert!(saved.child_ns(element, C).is_none());
        assert_eq!(
            saved.child_ns(element, "urn:other").unwrap().attr("val"),
            Some(value)
        );
    }
}

fn read_value_axis_scale(axis: Option<&Element>) -> ChartScale {
    let scaling = axis.and_then(|axis| axis.child_ns("scaling", C));
    ChartScale {
        minimum: axis_number(scaling, "min"),
        maximum: axis_number(scaling, "max"),
        log_base: axis_number(scaling, "logBase"),
    }
}

fn read_axis_reversed(axis: Option<&Element>) -> bool {
    axis.and_then(|axis| axis.child_ns("scaling", C))
        .and_then(|scaling| scaling.child_ns("orientation", C))
        .and_then(|orientation| orientation.attr("val"))
        .map(str::trim)
        == Some("maxMin")
}

#[derive(Debug, PartialEq)]
pub(crate) struct ScatterXAxis {
    pub scale: ChartScale,
    pub crossing: ChartCrossing,
    pub major_unit: Option<f64>,
    pub minor_unit: Option<f64>,
    pub gridlines: [bool; 2],
    pub labels: (bool, AxisLabelPosition),
    pub tick_marks: [Option<AxisTickMark>; 2],
    pub number_format: String,
    pub source_linked: bool,
}

fn read_scatter_x_axis(axis: Option<&Element>) -> ScatterXAxis {
    ScatterXAxis {
        scale: read_value_axis_scale(axis),
        crossing: axis.map(read_axis_crossing).unwrap_or_default(),
        major_unit: axis_number(axis, "majorUnit"),
        minor_unit: axis_number(axis, "minorUnit"),
        gridlines: ["majorGridlines", "minorGridlines"]
            .map(|name| axis.is_some_and(|axis| axis.child_ns(name, C).is_some())),
        labels: axis
            .map(read_axis_label_settings)
            .unwrap_or((true, AxisLabelPosition::NextTo)),
        tick_marks: read_numeric_tick_marks(axis),
        source_linked: axis_format_linked(axis),
        number_format: axis
            .and_then(axis_number_format)
            .unwrap_or_else(|| "General".into()),
    }
}

pub(crate) fn scatter_x_axis(chart: &Chart) -> Option<ScatterXAxis> {
    let xml = rendering_xml(chart)?;
    let plot = xml.child_ns("chart", C)?.child_ns("plotArea", C)?;
    let group = plot.child_ns(
        if chart.kind == "バブル" {
            "bubbleChart"
        } else {
            "scatterChart"
        },
        C,
    )?;
    let axis = chart_axis(Some(plot), group, false)?;
    Some(read_scatter_x_axis(Some(axis)))
}

#[test]
fn bubble_x_axis_edits_target_the_declared_numeric_axis() {
    let mut chart: Chart = serde_json::from_value(serde_json::json!({
        "kind": "バブル", "title": "", "range": "A1:C3"
    }))
    .unwrap();
    chart.source_xml = Some(r#"
        <c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:extra="urn:axis-metadata">
          <c:chart><c:plotArea>
            <c:bubbleChart><extra:axId val="30"/><c:axId val=" 010 "/><c:axId val="20"/></c:bubbleChart>
            <extra:valAx><c:axId val="10"/><c:axPos val="b"/></extra:valAx>
            <c:valAx><c:axId val="20"/><c:axPos val="l"/><c:scaling><c:min val="1"/></c:scaling></c:valAx>
            <c:valAx><c:axId val="10"/><c:axPos val=" b "/><extra:scaling marker="keep"/>
              <c:scaling><extra:max val="100"/><c:max val=" 12 "/><c:min val=" 2 "/></c:scaling>
            </c:valAx>
          </c:plotArea></c:chart>
        </c:chartSpace>"#.as_bytes().to_vec().into());
    let mut x = scatter_x_axis(&chart).unwrap();
    assert_eq!(x.scale.minimum, Some(2.));
    assert_eq!(x.scale.maximum, Some(12.));
    x.scale.maximum = Some(18.);
    chart.source_xml = Some(edit_scatter_x_axis(&chart, &x).unwrap().unwrap().into());
    assert_eq!(scatter_x_axis(&chart).unwrap().scale, x.scale);
    let xml = super::xml::parse(chart.source_xml.as_deref().unwrap()).unwrap();
    let plot = xml
        .child_ns("chart", C)
        .unwrap()
        .child_ns("plotArea", C)
        .unwrap();
    let group = plot.child_ns("bubbleChart", C).unwrap();
    assert_eq!(
        read_value_axis_scale(chart_axis(Some(plot), group, true)).minimum,
        Some(1.)
    );
    let axis = chart_axis(Some(plot), group, false).unwrap();
    assert_eq!(
        axis.child_ns("scaling", "urn:axis-metadata")
            .unwrap()
            .attr("marker"),
        Some("keep")
    );
    assert_eq!(
        axis.child_ns("scaling", C)
            .unwrap()
            .child_ns("max", "urn:axis-metadata")
            .unwrap()
            .attr("val"),
        Some("100")
    );
}

pub(crate) fn edit_scatter_x_axis(
    chart: &Chart,
    settings: &ScatterXAxis,
) -> Result<Option<Vec<u8>>> {
    settings.scale.validate()?;
    validate_chart_major_unit(settings.major_unit)?;
    validate_chart_major_unit(settings.minor_unit)
        .map_err(|_| "X軸の補助単位は有限の正数か空欄で指定してください")?;
    if settings.number_format.chars().any(char::is_control) {
        return Err("X軸の表示形式に制御文字は使用できません".into());
    }
    let mut xml = super::xml::parse(
        chart
            .source_xml
            .as_deref()
            .ok_or("散布図の元データがありません")?,
    )?;
    let plot = xml
        .child_ns_mut("chart", C)
        .and_then(|chart| chart.child_ns_mut("plotArea", C))
        .ok_or("散布図のプロット領域がありません")?;
    let axis = plot
        .child_ns(
            if chart.kind == "バブル" {
                "bubbleChart"
            } else {
                "scatterChart"
            },
            C,
        )
        .and_then(|group| chart_axis(Some(plot), group, false))
        .ok_or("散布図のX軸がありません")?;
    let original = read_scatter_x_axis(Some(axis));
    if original == *settings {
        return Ok(None);
    }
    if original.scale != settings.scale || original.crossing != settings.crossing {
        settings
            .crossing
            .validate(settings.scale.log_base.is_some())?;
    }
    let index = plot
        .elements()
        .position(|node| std::ptr::eq(node, axis))
        .unwrap();
    let axis = plot.elements_mut().nth(index).unwrap();
    if original.scale != settings.scale {
        write_axis_scale(ensure_axis_child(axis, "scaling"), &settings.scale);
    }
    if original.crossing != settings.crossing {
        write_axis_crossing(axis, settings.crossing);
    }
    if original.major_unit != settings.major_unit {
        write_major_unit(axis, settings.major_unit);
    }
    if original.minor_unit != settings.minor_unit {
        if let Some(unit) = settings.minor_unit {
            ensure_axis_child(axis, "minorUnit").set("val", &unit.to_string());
        } else {
            axis.remove_ns("minorUnit", C);
        }
    }
    if original.gridlines != settings.gridlines {
        update_numeric_gridlines(axis, settings.gridlines, &[None, None]);
    }
    for (index, name) in NUMERIC_TICK_MARKS.into_iter().enumerate() {
        if original.tick_marks[index] != settings.tick_marks[index] {
            if let Some(mark) = settings.tick_marks[index] {
                ensure_axis_child(axis, name).set("val", mark.xml());
            } else {
                axis.remove_ns(name, C);
            }
        }
    }
    if original.labels != settings.labels {
        write_axis_label_settings(axis, settings.labels);
    }
    if original.number_format != settings.number_format
        || original.source_linked != settings.source_linked
    {
        write_axis_number_format(axis, &settings.number_format, settings.source_linked);
    }
    Ok(Some(xml.bytes()))
}

pub(crate) fn edit_chart_series_order(
    chart: &Chart,
    sheet: &Sheet,
    order: &[Option<usize>],
    scatter_template: Option<usize>,
) -> Result<Vec<u8>> {
    let mut xml = super::xml::parse(
        chart
            .source_xml
            .as_deref()
            .ok_or("グラフの元データがありません")?,
    )?;
    let plot = xml
        .child_mut("chart")
        .and_then(|chart| chart.child_mut("plotArea"))
        .ok_or("グラフのプロット領域がありません")?;
    if plot
        .elements()
        .filter(|node| node.local().ends_with("Chart"))
        .count()
        != 1
    {
        return Err("組み合わせグラフの系列構成は未対応です".into());
    }
    let kind = match chart.kind.as_str() {
        "バブル" => "bubbleChart",
        "散布図" => "scatterChart",
        "折れ線" => "lineChart",
        "面" => "areaChart",
        "レーダー" => "radarChart",
        "棒" | "横棒" => "barChart",
        _ => return Err("編集するグラフ系列がありません".into()),
    };
    let group = plot
        .child_mut(kind)
        .ok_or("編集するグラフ系列がありません")?;
    let active = rebuild_series(group, sheet, chart, order, scatter_template)?;
    prune_chart_legend_entries(&mut xml, &active);
    Ok(xml.bytes())
}

pub(crate) fn edit_scatter_series_ranges(
    chart: &Chart,
    sheet: &Sheet,
    sheets: &[Sheet],
    index: usize,
    ranges: [&str; 2],
) -> Result<Option<Vec<u8>>> {
    edit_numeric_series_ranges(
        chart,
        sheet,
        sheets,
        index,
        "scatterChart",
        ["xVal", "yVal"],
        ranges,
    )
}

pub(crate) fn edit_bubble_series_ranges(
    chart: &Chart,
    sheet: &Sheet,
    sheets: &[Sheet],
    index: usize,
    ranges: [&str; 3],
) -> Result<Option<Vec<u8>>> {
    edit_numeric_series_ranges(
        chart,
        sheet,
        sheets,
        index,
        "bubbleChart",
        ["xVal", "yVal", "bubbleSize"],
        ranges,
    )
}

fn edit_numeric_series_ranges<const N: usize>(
    chart: &Chart,
    sheet: &Sheet,
    sheets: &[Sheet],
    index: usize,
    group: &str,
    fields: [&str; N],
    ranges: [&str; N],
) -> Result<Option<Vec<u8>>> {
    type NumericSeriesSource<'a> = (Option<(&'a Sheet, PrintArea)>, u32, String);
    let resolve = |text: &str| -> Result<NumericSeriesSource<'_>> {
        let formula = crate::chart_names::body(text);
        if crate::chart_names::candidate(formula).is_some()
            && let Some(points) = chart
                .named_references
                .get(formula)
                .and_then(crate::chart_names::Value::literal_points)
        {
            if matches!(
                chart.named_references.get(formula),
                Some(crate::chart_names::Value::Scalar { numeric: false, .. })
            ) {
                return Err("X・Y・サイズには数値を返す名前を指定してください".into());
            }
            return Ok((None, points.len() as u32, formula.to_owned()));
        }
        let (source, area, formula) =
            chart_input_reference(sheet, sheets, text, &chart.named_references)?;
        let (a, b, z, d) = area;
        if (a != z && b != d) || (z - a).max(d - b) >= 10_000 {
            return Err("X・Y範囲はそれぞれ1行または1列、1万セル以内です".into());
        }
        Ok((Some((source, area)), series_length(area), formula))
    };
    let sources = ranges
        .into_iter()
        .map(resolve)
        .collect::<Result<Vec<_>>>()?;
    if sources.windows(2).any(|pair| pair[0].1 != pair[1].1) {
        return Err("系列の参照範囲のセル数をそろえてください".into());
    }
    let mut xml = super::xml::parse(
        chart
            .source_xml
            .as_deref()
            .ok_or("散布図の元データがありません")?,
    )?;
    let series = xml
        .child_ns_mut("chart", C)
        .and_then(|chart| chart.child_ns_mut("plotArea", C))
        .and_then(|plot| plot.child_ns_mut(group, C))
        .and_then(|group| {
            group
                .elements_mut()
                .filter(|node| node.local() == "ser" && node.namespace_uri() == Some(C))
                .nth(index)
        })
        .ok_or("編集する散布図の系列がありません")?;
    let mut changed = false;
    for (field, (source, _, input_formula)) in sources.into_iter().enumerate() {
        let name = fields[field];
        let prior = series
            .child_ns(name, C)
            .and_then(|data| scatter_value_reference(data, name == "xVal"))
            .and_then(|reference| reference.child_ns("f", C))
            .map(Element::text);
        let same = prior.as_ref().is_some_and(|prior| {
            if crate::chart_names::candidate(prior).is_some()
                || crate::chart_names::candidate(&input_formula).is_some()
            {
                crate::chart_names::body(prior) == input_formula
            } else {
                source.is_some_and(|(source, area)| {
                    qualified_chart_area(prior).is_some_and(|(name, old)| {
                        sheet_names_match(&name, &source.name) && old == area
                    })
                })
            }
        });
        if same {
            continue;
        }
        if series.child_ns(name, C).is_none() {
            let at = series.children.iter().position(|node| {
                matches!(node, Node::Element(e) if matches!(e.local(), "smooth" | "bubble3D" | "extLst") || fields[field + 1..].contains(&e.local()))
            }).unwrap_or(series.children.len());
            series
                .children
                .insert(at, Node::Element(series.new_child(name)));
        }
        let data = series.child_ns_mut(name, C).unwrap();
        let reference_name = if name == "xVal"
            && (data.child_ns("strRef", C).is_some() || data.child_ns("strLit", C).is_some())
        {
            "strRef"
        } else {
            "numRef"
        };
        data.remove_ns("numLit", C);
        data.remove_ns("strLit", C);
        data.remove_ns("multiLvlStrRef", C);
        data.remove_ns(
            if reference_name == "strRef" {
                "numRef"
            } else {
                "strRef"
            },
            C,
        );
        if data.child_ns(reference_name, C).is_none() {
            data.children
                .insert(0, Node::Element(data.new_child(reference_name)));
        }
        let reference = data.child_ns_mut(reference_name, C).unwrap();
        if let Some(old) = reference.child_ns_mut("f", C) {
            if old.elements().next().is_some() {
                return Err("参照式内の未知要素を保持するため編集を中止しました".into());
            }
            old.children.retain(|node| !matches!(node, Node::Text(_)));
            old.children.push(Node::Text(input_formula));
        } else {
            let mut formula = reference.new_child("f");
            formula.children.push(Node::Text(input_formula));
            reference.children.insert(0, Node::Element(formula));
        }
        if let Some((source, _)) = source {
            refresh_reference_cache(reference, source);
        }
        refresh_named_references(reference, &chart.named_references, sheets, false);
        changed = true;
    }
    Ok(changed.then(|| xml.bytes()))
}

fn scatter_reference_formula(sheet: &Sheet, (a, b, z, d): PrintArea) -> String {
    let absolute = |row, column| {
        let letters = address(1, column);
        format!(
            "{dollar}{letters}{dollar}{row}",
            dollar = '$',
            letters = letters.trim_end_matches('1')
        )
    };
    format!(
        "'{}'!{}:{}",
        sheet.name.replace('\'', "''"),
        absolute(a, b),
        absolute(z, d)
    )
}

#[derive(Clone, Copy)]
enum ScatterValue {
    Number(f64),
    Blank,
    Gap,
    Hidden,
}

impl ScatterValue {
    fn number(self, zero_blanks: bool) -> Option<f64> {
        match self {
            Self::Number(value) => Some(value),
            Self::Blank if zero_blanks => Some(0.),
            _ => None,
        }
    }
}

#[test]
fn scatter_axis_calendar_comes_from_the_first_plottable_series() {
    let mut chart: Chart = serde_json::from_value(serde_json::json!({
        "kind": "散布図", "title": "日付", "range": "A1:B1"
    }))
    .unwrap();
    chart.axis_display.number_format = "yyyy-mm-dd".into();
    chart.source_xml = Some(
        format!(r#"<c:chartSpace xmlns:c="{C}"><c:date1904 val="1"/>
          <c:chart><c:plotArea><c:scatterChart>
            <c:ser>
              <c:xVal><c:numLit><c:pt idx="0"><c:v>-1</c:v></c:pt></c:numLit></c:xVal>
              <c:yVal><c:numLit><c:pt idx="0"><c:v>61</c:v></c:pt></c:numLit></c:yVal>
            </c:ser>
            <c:ser>
              <c:xVal><c:numRef><c:f>Data!$A$1</c:f></c:numRef></c:xVal>
              <c:yVal><c:numRef><c:f>Data!$B$1</c:f></c:numRef></c:yVal>
            </c:ser>
            <c:axId val="10"/><c:axId val="20"/>
          </c:scatterChart>
          <c:valAx><c:axId val="10"/><c:scaling><c:logBase val="10"/></c:scaling><c:axPos val="b"/></c:valAx>
          <c:valAx><c:axId val="20"/><c:axPos val="l"/></c:valAx>
          </c:plotArea></c:chart></c:chartSpace>"#)
            .into_bytes()
            .into(),
    );
    let mut sheet = Sheet::new("Data");
    sheet.date_system = DateSystem::Excel1900;
    for (column, value) in [(1, "10"), (2, "61")] {
        let cell = sheet.ensure_cell(1, column);
        cell.value_type = 1;
        cell.value = value.into();
    }
    let data = scatter_chart_data(&chart, &[sheet]).unwrap();
    assert_eq!(data.x_scale.log_base, Some(10.));
    assert_eq!(data.points, [vec![None], vec![Some([10., 61.])]]);
    assert_eq!(data.y_format, "yyyy-mm-dd");
    assert_eq!(data.y_date_system, Some(DateSystem::Excel1900));
}

#[test]
fn scatter_cache_keeps_declared_blanks_without_plotting_extra_points() {
    let mut chart: Chart = serde_json::from_value(serde_json::json!({
        "kind": "散布図", "title": "", "range": "#REF!"
    }))
    .unwrap();
    chart.source_xml = Some(
        format!(
            r#"<c:chartSpace xmlns:c="{C}"><c:chart><c:plotArea><c:scatterChart>
              <c:ser><c:yVal><c:numLit><c:ptCount val=" 3 "/>
                <c:pt idx="0"><c:v>10</c:v></c:pt>
                <c:pt idx="3"><c:v>900</c:v></c:pt>
              </c:numLit></c:yVal></c:ser>
              <c:ser><c:yVal><c:numLit><c:pt idx="2"><c:v>25</c:v></c:pt>
              </c:numLit></c:yVal></c:ser>
            </c:scatterChart></c:plotArea></c:chart></c:chartSpace>"#
        )
        .into_bytes()
        .into(),
    );
    let data = scatter_chart_data(&chart, &[]).unwrap();
    assert_eq!(
        data.points,
        [vec![Some([1., 10.]), None, None], vec![None, None, Some([3., 25.])]]
    );
}

#[test]
fn cached_scatter_points_follow_the_unavailable_reference_extent() {
    for (kind, tag, multi_level) in [
        ("散布図", "scatterChart", false),
        ("散布図", "scatterChart", true),
        ("バブル", "bubbleChart", true),
    ] {
        let mut chart: Chart = serde_json::from_value(serde_json::json!({
            "kind": kind, "title": "", "range": "#REF!"
        }))
        .unwrap();
        chart.blank_mode = ChartBlankMode::Zero;
        let x_reference = if multi_level {
            r#"<c:multiLvlStrRef><c:f>'参照先'!$A$1:$B$3</c:f>
                <c:multiLvlStrCache><c:lvl>
                  <c:pt idx="0"><c:v>1</c:v></c:pt>
                  <c:pt idx="1"><c:v>2</c:v></c:pt>
                  <c:pt idx="2"><c:v>3</c:v></c:pt>
                </c:lvl><c:lvl><c:pt idx="0"><c:v>部門</c:v></c:pt></c:lvl>
                </c:multiLvlStrCache></c:multiLvlStrRef>"#
        } else {
            r#"<c:strRef><c:f>'参照先'!$A$1:$A$3</c:f><c:strCache>
                  <c:pt idx="0"><c:v>1</c:v></c:pt>
                  <c:pt idx="1"><c:v>2</c:v></c:pt>
                  <c:pt idx="2"><c:v>3</c:v></c:pt>
                </c:strCache></c:strRef>"#
        };
        chart.source_xml = Some(
            format!(
                r#"
            <c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:extra="urn:scatter-metadata">
              <c:date1904 val="1"/>
              <c:chart><c:plotArea><c:{tag}><extra:ser/><c:ser>
                <extra:xVal><extra:numLit><extra:pt idx="0"><extra:v>999</extra:v></extra:pt></extra:numLit></extra:xVal>
                <c:xVal>{x_reference}</c:xVal>
                <c:yVal><c:numRef><c:f>'参照先'!$D$1:$D$3</c:f><c:numCache>
                  <c:formatCode>0.00%</c:formatCode>
                  <c:ptCount val="1"/><c:pt idx=" 0 "><extra:v>999</extra:v><c:v>4</c:v></c:pt>
                  <extra:pt idx="0"><c:v>999</c:v></extra:pt>
                  <c:pt idx="4"><c:v>999</c:v></c:pt>
                </c:numCache></c:numRef></c:yVal>
                <c:bubbleSize><c:numRef><c:f>'参照先'!$C$1:$C$3</c:f><c:numCache>
                  <c:pt idx="0"><c:v>1</c:v></c:pt>
                  <c:pt idx="1"><c:v>2</c:v></c:pt>
                  <c:pt idx="2"><c:v>3</c:v></c:pt>
                </c:numCache></c:numRef></c:bubbleSize>
                <c:dLbls><c:showCatName val="1"/></c:dLbls>
              </c:ser><c:axId val="10"/><c:axId val="20"/></c:{tag}>
              <c:valAx><c:axId val="10"/><c:axPos val="b"/><c:numFmt formatCode="0.0" sourceLinked="1"/></c:valAx>
              <c:valAx><c:axId val="20"/><c:axPos val="l"/></c:valAx>
              </c:plotArea></c:chart>
            </c:chartSpace>
        "#
            )
            .into_bytes()
            .into(),
        );
        let data = scatter_chart_data(&chart, &[]).unwrap();
        let xml = super::xml::parse(chart.source_xml.as_deref().unwrap()).unwrap();
        let plot = xml
            .child_ns("chart", C)
            .unwrap()
            .child_ns("plotArea", C)
            .unwrap();
        let group = primary_chart_group(plot).unwrap();
        chart.series = read_series(group, &Sheet::new("参照先"), &BTreeMap::new(), None, false);
        assert_eq!(chart.series.len(), 1);
        assert_eq!(
            data.points,
            [vec![Some([1., 4.]), Some([2., 0.]), Some([3., 0.])]]
        );
        let mut hidden = Sheet::new("参照先");
        hidden.hidden_rows.insert(2);
        let live = hidden.ensure_cell(1, 4);
        live.value_type = 1;
        live.value = "41".into();
        live.style.number_format = "0.000".into();
        chart.prefer_cached_points = true;
        chart.pie.visible_only = true;
        chart.axis_display.source_linked = true;
        let cached_data = scatter_chart_data(&chart, std::slice::from_ref(&hidden)).unwrap();
        assert_eq!(
            cached_data.points,
            [vec![Some([1., 4.]), None, Some([3., 0.])]]
        );
        assert_eq!(cached_data.y_format, "0.00%");
        assert_eq!(cached_data.y_date_system, Some(DateSystem::Excel1904));
        hidden.widths.insert(4, 0.);
        assert_eq!(
            scatter_chart_data(&chart, std::slice::from_ref(&hidden))
                .unwrap()
                .points,
            [vec![None, None, None]]
        );
        hidden.widths.remove(&4);
        chart.axis_display.source_linked = false;
        chart.axis_display.number_format = "0.0".into();
        assert_eq!(
            scatter_chart_data(&chart, std::slice::from_ref(&hidden))
                .unwrap()
                .y_format,
            "0.0"
        );
        chart.pie.visible_only = false;
        assert_eq!(
            scatter_chart_data(&chart, std::slice::from_ref(&hidden))
                .unwrap()
                .points,
            data.points
        );
        chart.prefer_cached_points = false;
        chart.pie.visible_only = true;
        if let Some((sizes, _, _)) = data.bubbles {
            assert_eq!(sizes, [vec![Some(1.), Some(2.), Some(3.)]]);
        } else {
            assert_eq!(kind, "散布図");
            let mut live = Sheet::new("参照先");
            for (row, text) in [(1, "10"), (2, "営業"), (3, "30")] {
                let cell = live.ensure_cell(row, if multi_level { 2 } else { 1 });
                cell.value_type = 2;
                cell.value = text.into();
            }
            let data = scatter_chart_data(&chart, std::slice::from_ref(&live)).unwrap();
            assert_eq!(data.points, [vec![Some([10., 0.]), None, Some([30., 0.])]]);
            let column = if multi_level { 2 } else { 1 };
            live.ensure_cell(1, 4).value = "4".into();
            live.ensure_cell(2, 4).value = "5".into();
            live.ensure_cell(3, 4).value = "6".into();
            chart.blank_mode = ChartBlankMode::Span;
            chart.na_as_blank = true;
            live.ensure_cell(2, column).value = "#N/A".into();
            let data = scatter_chart_data(&chart, std::slice::from_ref(&live)).unwrap();
            assert_eq!(data.points, [vec![Some([10., 4.]), None, Some([30., 6.])]]);
            assert!(!data.span[0][1], "text is not an error value");
            live.ensure_cell(2, column).value_type = 16;
            let data = scatter_chart_data(&chart, std::slice::from_ref(&live)).unwrap();
            assert!(data.span[0][1], "the error is treated as a blank");
            chart.blank_mode = ChartBlankMode::Zero;
            chart.na_as_blank = false;
            live.ensure_cell(2, column).value = "営業".into();
            live.ensure_cell(2, column).value_type = 2;
            let cell = live.ensure_cell(1, column);
            cell.value_type = 1;
            cell.style.number_format = "0\"km\"".into();
            let data = scatter_chart_data(&chart, std::slice::from_ref(&live)).unwrap();
            assert_eq!(data.x_format, "0\"km\"");
            assert_eq!(data.x_date_system, Some(DateSystem::Excel1900));
            assert_eq!(
                data.label_sources[0][0].0.as_ref().unwrap().area,
                (1, column, 3, column)
            );
            for row in 1..=3 {
                live.ensure_cell(row, 4).value = (row + 40).to_string();
            }
            let mut xml = xml;
            xml.child_ns_mut("chart", C)
                .unwrap()
                .child_ns_mut("plotArea", C)
                .unwrap()
                .child_ns_mut(tag, C)
                .unwrap()
                .child_ns_mut("ser", C)
                .unwrap()
                .child_ns_mut("yVal", C)
                .unwrap()
                .child_ns_mut("numRef", C)
                .unwrap()
                .remove_ns("numCache", C);
            chart.source_xml = Some(xml.bytes().into());
            chart.prefer_cached_points = true;
            let data = scatter_chart_data(&chart, &[live]).unwrap();
            assert_eq!(data.x_format, "0.0");
            assert_eq!(data.x_date_system, Some(DateSystem::Excel1904));
            assert_eq!(data.y_date_system, Some(DateSystem::Excel1900));
            assert!(data.label_sources[0][0].0.is_none());
            assert_eq!(
                data.points,
                [vec![Some([1., 41.]), Some([2., 42.]), Some([3., 43.])]]
            );
        }
    }
}

fn chart_space_date_system(xml: &Element) -> Option<DateSystem> {
    match xml.child_ns("date1904", C)?.attr("val").map(str::trim) {
        None | Some("1" | "true") => Some(DateSystem::Excel1904),
        Some("0" | "false") => Some(DateSystem::Excel1900),
        _ => None,
    }
}

pub(crate) fn cached_category_date_system(chart: &Chart, workbook: DateSystem) -> DateSystem {
    if chart.category_labels.date_axis {
        cached_chart_date_system(chart).unwrap_or(workbook)
    } else {
        workbook
    }
}

pub(crate) fn cached_chart_date_system(chart: &Chart) -> Option<DateSystem> {
    chart
        .prefer_cached_points
        .then(|| literal_chart_date_system(chart))
        .flatten()
}

pub(crate) fn literal_chart_date_system(chart: &Chart) -> Option<DateSystem> {
    rendering_xml(chart)
        .as_ref()
        .and_then(chart_space_date_system)
}

pub(crate) fn scatter_chart_data(chart: &Chart, sheets: &[Sheet]) -> Option<ScatterData> {
    let xml = rendering_xml(chart)?;
    let cached_date_system = chart_space_date_system(&xml);
    let plot = xml.child_ns("chart", C)?.child_ns("plotArea", C)?;
    let bubble = chart.kind == "バブル";
    let group = plot.child_ns(
        if bubble {
            "bubbleChart"
        } else {
            "scatterChart"
        },
        C,
    )?;
    let parse_value = |value: &str, na_as_blank: bool| match value.trim() {
        "" => ScatterValue::Blank,
        "#N/A" if na_as_blank => ScatterValue::Blank,
        value => value
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .map_or(ScatterValue::Gap, ScatterValue::Number),
    };
    let cache_value = |value: &str| parse_value(value, chart.na_as_blank);
    let reference_range = |reference: &Element| {
        let (name, (a, b, z, d)) = qualified_chart_area(&reference.child_ns("f", C)?.text())?;
        if (a != z && b != d) || (z - a).max(d - b) >= 10_000 {
            return None;
        }
        Some((name, (a, b, z, d)))
    };
    let source_range = |reference: &Element| {
        let (name, area) = reference_range(reference)?;
        let sheet = sheets
            .iter()
            .find(|sheet| sheet_names_match(&sheet.name, &name))?;
        Some((sheet, area))
    };
    let coordinates = |(a, b, z, d): PrintArea| {
        (0..=(z - a).max(d - b)).map(move |index| {
            (
                if a == z { a } else { a + index },
                if b == d { b } else { b + index },
            )
        })
    };
    let hidden_cell = |sheet: &Sheet, row, column| {
        chart.pie.visible_only && (sheet.row_hidden(row) || sheet.column_hidden(column))
    };
    let read_cell = |sheet: &Sheet, row, column, string_reference| {
        if hidden_cell(sheet, row, column) {
            return ScatterValue::Hidden;
        }
        let Some(cell) = sheet.cell(row, column) else {
            return ScatterValue::Blank;
        };
        if cell.input.is_empty() && cell.value.is_empty()
            || chart.na_as_blank && cell.value_type == 16 && cell.value == "#N/A"
        {
            return ScatterValue::Blank;
        }
        if let Some(value) = cell.number() {
            ScatterValue::Number(value)
        } else if string_reference && cell.value_type == 2 {
            parse_value(&cell.value, false)
        } else {
            ScatterValue::Gap
        }
    };
    let read_values = |container: &Element, allow_strings| {
        let reference = scatter_value_reference(container, allow_strings);
        let string_reference = reference.is_some_and(|node| node.local() == "strRef");
        let cache = reference.and_then(scatter_reference_cache);
        let source = reference.and_then(source_range);
        if !(chart.prefer_cached_points && cache.is_some_and(has_cached_points))
            && let Some((sheet, area)) = source
        {
            return coordinates(area)
                .map(|(row, column)| read_cell(sheet, row, column, string_reference))
                .collect::<Vec<_>>();
        }
        let Some(cache) = container
            .child_ns("numLit", C)
            .or_else(|| {
                allow_strings
                    .then(|| container.child_ns("strLit", C))
                    .flatten()
            })
            .or(cache)
        else {
            return Vec::new();
        };
        let count = reference
            .and_then(reference_range)
            .map(|(_, (a, b, z, d))| ((z - a).max(d - b) + 1) as usize)
            .or_else(|| {
                cache
                    .child_ns("ptCount", C)
                    .and_then(|node| node.attr("val"))
                    .and_then(|value| value.trim().parse::<usize>().ok())
            })
            .map(|count| count.min(10_000));
        let mut values = vec![ScatterValue::Blank; count.unwrap_or(0)];
        for point in cache
            .elements()
            .filter(|point| point.local() == "pt" && point.namespace_uri() == Some(C))
        {
            if let Some(index) = point
                .attr("idx")
                .and_then(|value| value.trim().parse::<usize>().ok())
                .filter(|&index| index < count.unwrap_or(10_000))
            {
                if index >= values.len() {
                    values.resize(index + 1, ScatterValue::Blank);
                }
                values[index] = point
                    .child_ns("v", C)
                    .map_or(ScatterValue::Blank, |v| cache_value(&chart_value(v)));
            }
        }
        if let Some((sheet, area)) = source {
            for ((row, column), value) in coordinates(area).zip(&mut values) {
                if hidden_cell(sheet, row, column) {
                    *value = ScatterValue::Hidden;
                }
            }
        }
        values
    };
    let series = || {
        group
            .elements()
            .filter(|series| series.local() == "ser" && series.namespace_uri() == Some(C))
            .take(64)
    };
    let names = series()
        .map(|series| {
            let formula =
                chart_text_formula(series.child_ns("tx", C)?, chart.prefer_cached_points)?;
            chart_linked_cell_text(&formula, sheets).map(str::to_owned)
        })
        .collect();
    let axis = chart_axis(Some(plot), group, false);
    let x_axis = read_scatter_x_axis(axis);
    let zero_blanks = chart.blank_mode == ChartBlankMode::Zero;
    let x_levels = |series: &Element, count: usize| {
        let reference = series.child_ns("xVal", C)?.child_ns("multiLvlStrRef", C)?;
        let y = series.child_ns("yVal", C);
        let y_range = y
            .and_then(|node| node.child_ns("numRef", C))
            .and_then(reference_range)
            .map(|(sheet, area)| GroupedChartRange { sheet, area });
        chart_category_levels(
            reference,
            count as u32,
            y_range.as_ref(),
            y.and_then(rendered_points_by_row),
        )
    };
    let x_leaf_range = |series: &Element, count: usize| {
        let mut levels = x_levels(series, count)?;
        levels.workbook_source(sheets, chart.prefer_cached_points)?;
        if levels.points_by_row {
            levels.range.area.1 = levels.range.area.3;
        } else {
            levels.range.area.0 = levels.range.area.2;
        }
        Some(levels.range)
    };
    let (series_points, hidden_series): (Vec<_>, Vec<_>) = series()
        .map(|series| {
            let y = series
                .child_ns("yVal", C)
                .map(|node| read_values(node, false))
                .unwrap_or_default();
            let x = series.child_ns("xVal", C).map(|node| {
                if node.child_ns("multiLvlStrRef", C).is_none() {
                    return read_values(node, true);
                }
                let Some(levels) = x_levels(series, y.len()) else {
                    return Vec::new();
                };
                if let Some(sheet) = levels.workbook_source(sheets, chart.prefer_cached_points) {
                    return (0..y.len() as u32)
                        .map(|index| {
                            levels
                                .positions(index)
                                .next_back()
                                .map_or(ScatterValue::Gap, |(row, col)| {
                                    read_cell(sheet, row, col, true)
                                })
                        })
                        .collect();
                }
                let source = levels.range.source(sheets);
                levels
                    .labels_for_workbook(sheets, chart.prefer_cached_points)
                    .into_iter()
                    .enumerate()
                    .map(|(index, labels)| {
                        if let Some(sheet) = source
                            && let Some((row, column)) = levels.positions(index as u32).next_back()
                            && hidden_cell(sheet, row, column)
                        {
                            ScatterValue::Hidden
                        } else {
                            cache_value(labels.last().copied().unwrap_or(""))
                        }
                    })
                    .collect()
            });
            let sizes = bubble.then(|| {
                series
                    .child_ns("bubbleSize", C)
                    .map(|node| read_values(node, false))
                    .unwrap_or_default()
            });
            let x_at = |index| {
                x.as_ref()
                    .map_or(ScatterValue::Number((index + 1) as f64), |values| {
                        values.get(index).copied().unwrap_or(ScatterValue::Gap)
                    })
            };
            let point_hidden = |index, x, y| {
                matches!(x, ScatterValue::Hidden)
                    || matches!(y, ScatterValue::Hidden)
                    || sizes
                        .as_ref()
                        .is_some_and(|sizes| matches!(sizes.get(index), Some(ScatterValue::Hidden)))
            };
            let hidden = !y.is_empty()
                && y.iter()
                    .enumerate()
                    .all(|(index, &y)| point_hidden(index, x_at(index), y));
            let points = y
                .into_iter()
                .enumerate()
                .map(|(index, y)| {
                    let x = x_at(index);
                    let point = x
                        .number(zero_blanks)
                        .zip(y.number(zero_blanks))
                        .map(|(x, y)| [x, y]);
                    // Hidden positions are skipped without renumbering point styles.
                    let span = point_hidden(index, x, y)
                        || chart.blank_mode == ChartBlankMode::Span
                            && point.is_none()
                            && !matches!(x, ScatterValue::Gap)
                            && !matches!(y, ScatterValue::Gap);
                    let point = point.filter(|&point| {
                        crate::chart_scale::valid_scatter_coordinates(
                            point,
                            [&x_axis.scale, &chart.scale],
                        )
                    });
                    (point, span)
                })
                .unzip();
            ((points, sizes), hidden)
        })
        .unzip();
    let (series_points, raw_sizes): (Vec<_>, Vec<_>) = series_points.into_iter().unzip();
    let (mut points, span): (Vec<Vec<Option<[f64; 2]>>>, Vec<_>) =
        series_points.into_iter().unzip();
    let mut negative_bubbles = Vec::new();
    let bubbles = bubble.then(|| {
        let (scale, area, show_negative) = read_bubble_options(group);
        let sizes = raw_sizes
            .into_iter()
            .map(|sizes| {
                let mut negative = BTreeSet::new();
                let sizes = sizes
                    .unwrap_or_default()
                    .into_iter()
                    .enumerate()
                    .map(|(index, size)| {
                        let value = size
                            .number(false)
                            .filter(|value| *value > 0. || show_negative && *value < 0.)?;
                        if value < 0. {
                            negative.insert(index);
                        }
                        Some(value.abs())
                    })
                    .collect::<Vec<_>>();
                negative_bubbles.push(negative);
                sizes
            })
            .collect::<Vec<_>>();
        (sizes, f64::from(scale) / 100., area)
    });
    if let Some((sizes, _, _)) = &bubbles {
        for (points, sizes) in points.iter_mut().zip(sizes) {
            for (index, point) in points.iter_mut().enumerate() {
                if sizes.get(index).is_none_or(Option::is_none) {
                    *point = None;
                }
            }
        }
    }
    let linked_format = |field| {
        let explicit = |code: &str| {
            let code = code.trim();
            !code.is_empty() && !code.eq_ignore_ascii_case("General")
        };
        series().enumerate().find_map(|(index, series)| {
            if hidden_series[index] || !points[index].iter().any(Option::is_some) {
                return None;
            }
            let container = series.child_ns(field, C)?;
            let reference = scatter_value_reference(container, field == "xVal");
            let cache = reference.and_then(scatter_reference_cache);
            let leaf = (field == "xVal")
                .then(|| x_leaf_range(series, points[index].len()))
                .flatten();
            if !(chart.prefer_cached_points && cache.is_some_and(has_cached_points))
                && let Some((sheet, area)) = reference.and_then(source_range).or_else(|| {
                    leaf.as_ref()
                        .and_then(|range| Some((range.source(sheets)?, range.area)))
                })
            {
                return coordinates(area)
                    .zip(&points[index])
                    .filter(|(_, point)| point.is_some())
                    .filter_map(|((row, column), _)| sheet.cell(row, column))
                    .find(|cell| {
                        cell.number().is_some_and(f64::is_finite)
                            && explicit(&cell.style.number_format)
                    })
                    .map(|cell| (cell.style.number_format.clone(), Some(sheet.date_system)));
            }
            let cache = container.child_ns("numLit", C).or(cache)?;
            cache
                .child_ns("formatCode", C)
                .map(chart_value)
                .filter(|code| explicit(code))
                .map(|code| (code, cached_date_system))
        })
    };
    let (x_format, x_date_system) = if x_axis.source_linked {
        linked_format("xVal")
    } else {
        None
    }
    .unwrap_or((x_axis.number_format, None));
    let (y_format, y_date_system) = if chart.axis_display.source_linked {
        linked_format("yVal")
    } else {
        None
    }
    .unwrap_or_else(|| (chart.axis_display.number_format.clone(), None));
    let axis_date_system = |field| {
        series().enumerate().find_map(|(index, series)| {
            if hidden_series[index] || !points[index].iter().any(Option::is_some) {
                return None;
            }
            let container = series.child_ns(field, C)?;
            if field == "xVal" && container.child_ns("multiLvlStrRef", C).is_some() {
                return x_leaf_range(series, points[index].len())
                    .and_then(|range| range.source(sheets).map(|sheet| sheet.date_system))
                    .or(cached_date_system);
            }
            let reference = scatter_value_reference(container, field == "xVal");
            let cache = reference.and_then(scatter_reference_cache);
            if !(chart.prefer_cached_points && cache.is_some_and(has_cached_points))
                && let Some((sheet, _)) = reference.and_then(source_range)
            {
                return Some(sheet.date_system);
            }
            cached_date_system
        })
    };
    let x_date_system = x_date_system.or_else(|| axis_date_system("xVal"));
    let y_date_system = y_date_system.or_else(|| axis_date_system("yVal"));
    let label_sources = series()
        .zip(&chart.series)
        .enumerate()
        .map(|(index, (series, style))| {
            ["xVal", "yVal", "bubbleSize"].map(|name| {
                let Some(container) = series
                    .child_ns(name, C)
                    .filter(|_| style.data_labels.is_some())
                else {
                    return (None, None);
                };
                let reference = scatter_value_reference(container, name == "xVal");
                let cache = reference.and_then(scatter_reference_cache);
                let range = reference
                    .filter(|_| {
                        !(chart.prefer_cached_points && cache.is_some_and(has_cached_points))
                    })
                    .and_then(reference_range)
                    .map(|(sheet, area)| GroupedChartRange { sheet, area })
                    .or_else(|| {
                        if name == "xVal" {
                            x_leaf_range(series, points[index].len())
                        } else {
                            None
                        }
                    });
                let format = container
                    .child_ns("numLit", C)
                    .or(cache)
                    .and_then(|node| node.child_ns("formatCode", C))
                    .map(chart_value);
                (range, format)
            })
        })
        .collect();
    Some(ScatterData {
        bubbles,
        negative_bubbles,
        points,
        span,
        hidden_series,
        names,
        label_sources,
        x_scale: x_axis.scale,
        x_crossing: x_axis.crossing,
        x_format,
        y_format,
        x_date_system,
        y_date_system,
        cached_date_system,
        x_major_unit: x_axis.major_unit,
        x_display: axis.map(|axis| {
            let mut display = chart
                .scatter_x_display
                .clone()
                .unwrap_or_else(|| read_numeric_axis_display(axis, &BTreeMap::new()));
            [display.gridlines, display.minor_gridlines] = x_axis.gridlines;
            display.minor_unit = x_axis.minor_unit.map(|unit| unit.to_string());
            display.tick_marks = x_axis.tick_marks;
            (display.labels, display.position) = x_axis.labels;
            display
        }),
        style: if bubble {
            "marker"
        } else {
            read_scatter_style(group)
        }
        .into(),
    })
}

pub(super) fn read_doughnut_hole_size(group: &Element) -> u8 {
    group
        .child("holeSize")
        .and_then(|element| element.attr("val"))
        .and_then(parse_doughnut_hole_size)
        .unwrap_or(10)
}

fn parse_doughnut_hole_size(value: &str) -> Option<u8> {
    let value = value.trim();
    value
        .strip_suffix('%')
        .unwrap_or(value)
        .parse::<u8>()
        .ok()
        .filter(|value| (1..=90).contains(value))
}

pub(super) fn read_chart(
    chart: &Element,
    (drawing, drels, p): (&str, &Element, &Package),
    (theme, font_theme): (&BTreeMap<String, [u8; 3]>, Option<&Element>),
    data: &Sheet,
    (anchor, z_order, skip_print): (Option<DrawingAnchor>, u32, bool),
    prefer_cached_points: bool,
) -> Result<Option<Chart>> {
    let Some((part, xml)) = chart_part(chart, (drawing, drels, p))? else {
        return Ok(None);
    };
    let plot = xml
        .child_ns("chart", C)
        .and_then(|c| c.child_ns("plotArea", C));
    let Some(group) = plot.and_then(primary_chart_group) else {
        return Ok(None);
    };
    let kind = match group.local() {
        "barChart" if group.child("barDir").and_then(|e| e.attr("val")) == Some("bar") => "横棒",
        "lineChart" => "折れ線",
        "areaChart" => "面",
        "radarChart" => "レーダー",
        "scatterChart" => "散布図",
        "bubbleChart" => "バブル",
        "pieChart" => "円",
        "doughnutChart" => "ドーナツ",
        _ => "棒",
    };
    let (series_name, primary_name_cell) = if matches!(kind, "円" | "ドーナツ") {
        group.child("ser").map_or_else(Default::default, |series| {
            (
                Some(read_series_name(series, data, 0)),
                series_name_cell(series, data, prefer_cached_points),
            )
        })
    } else {
        (None, None)
    };
    let read_labels =
        |series| read_styled_pie_labels(group, series, xml.child_ns("txPr", C), font_theme, theme);
    let pie = PieOptions {
        series_name,
        series_name_cell: primary_name_cell,
        outlines: if matches!(kind, "円" | "ドーナツ") {
            read_pie_slice_outlines(group.child("ser"), theme)
        } else {
            Default::default()
        },
        gradients: if matches!(kind, "円" | "ドーナツ") {
            read_pie_slice_gradients(group.child("ser"), font_theme)
        } else {
            Default::default()
        },
        series_color: group
            .child("ser")
            .and_then(|series| series.child("spPr"))
            .and_then(|properties| pie_fill(properties, theme)),
        doughnut_rings: if kind == "ドーナツ" {
            group
                .elements()
                .filter(|e| e.local() == "ser")
                .skip(1)
                .take(63)
                .enumerate()
                .map(|(index, series)| DoughnutRing {
                    range: series_range(series, data),
                    name: read_series_name(series, data, index + 1),
                    name_cell: series_name_cell(series, data, prefer_cached_points),
                    labels: read_labels(Some(series)),
                    color: series
                        .child("spPr")
                        .and_then(|props| pie_fill(props, theme)),
                    point_colors: pie_point_colors(series, theme),
                    outlines: read_pie_slice_outlines(Some(series), theme),
                    gradients: read_pie_slice_gradients(Some(series), font_theme),
                    explosion: pie_explosion(series).unwrap_or(0),
                    point_explosions: pie_point_explosions(series),
                })
                .collect()
        } else {
            Vec::new()
        },
        labels: if matches!(kind, "円" | "ドーナツ") {
            read_labels(group.child("ser"))
        } else {
            PieLabels::default()
        },
        visible_only: xml
            .child_ns("chart", C)
            .and_then(|c| c.child_ns("plotVisOnly", C))
            .and_then(|e| e.attr("val"))
            .is_none_or(|v| !matches!(v.trim(), "0" | "false")),
        explosion: group.child("ser").and_then(pie_explosion).unwrap_or(0),
        point_explosions: group
            .child("ser")
            .map(pie_point_explosions)
            .unwrap_or_default(),
        point_colors: group
            .child("ser")
            .map(|series| pie_point_colors(series, theme))
            .unwrap_or_default(),
        first_angle: group
            .child("firstSliceAng")
            .and_then(|e| e.attr("val"))
            .and_then(|v| v.parse::<u16>().ok())
            .filter(|v| *v <= 360)
            .unwrap_or(0),
        hole_size: read_doughnut_hole_size(group),
    };
    let (title, title_style, title_runs) =
        read_chart_title(xml.child("chart"), font_theme, theme, 12., true);
    let (category_title, category_title_style, category_title_runs) = read_chart_title(
        chart_axis(plot, group, false),
        font_theme,
        theme,
        10.,
        false,
    );
    let (value_title, value_title_style, value_title_runs) =
        read_chart_title(chart_axis(plot, group, true), font_theme, theme, 10., false);
    Ok(Some(Chart {
        prefer_cached_points,
        shared_axis_series: read_shared_axis_series(
            &xml,
            plot,
            group,
            data,
            theme,
            font_theme,
            prefer_cached_points,
        ),
        na_as_blank: read_na_as_blank(&xml),
        up_down_bars: group.child("upDownBars").map(|bars| {
            let style = |name| {
                let bar = bars.child(name);
                let fill = bar
                    .and_then(|bar| bar.child("spPr"))
                    .and_then(|properties| {
                        if properties.child("noFill").is_some() {
                            Some([0; 4])
                        } else {
                            properties
                                .child("solidFill")
                                .and_then(|fill| super::shapes::color(fill, theme))
                        }
                    });
                ChartUpDownBar {
                    fill,
                    line: bar.and_then(|bar| read_axis_line(bar, theme)),
                }
            };
            ChartUpDownBars {
                gap_width: bars
                    .child("gapWidth")
                    .and_then(|gap| gap.attr("val"))
                    .and_then(|value| value.trim_end_matches('%').parse::<u16>().ok())
                    .unwrap_or(150)
                    .min(500),
                up: style("upBars"),
                down: style("downBars"),
            }
        }),
        high_low_lines: group.child("hiLowLines").map(|node| {
            read_axis_line(node, theme).unwrap_or(ChartGridline {
                color: None,
                outline: ChartMarkerOutline::default(),
            })
        }),
        drop_lines: group
            .child("dropLines")
            .filter(|_| matches!(group.local(), "lineChart" | "areaChart"))
            .map(|node| {
                read_axis_line(node, theme).unwrap_or(ChartGridline {
                    color: None,
                    outline: Default::default(),
                })
            }),
        blank_mode: match xml
            .child_ns("chart", C)
            .and_then(|c| c.child_ns("dispBlanksAs", C))
            .map(|e| e.attr("val").unwrap_or("zero").trim())
        {
            Some("zero") => ChartBlankMode::Zero,
            Some("span") => ChartBlankMode::Span,
            _ => ChartBlankMode::Gap,
        },
        id: xml
            .child("extLst")
            .and_then(|list| {
                list.elements()
                    .find(|e| e.attr("uri") == Some("urn:wxele:chart-identity:1"))
            })
            .and_then(|e| e.child("identity"))
            .and_then(|e| e.attr("val"))
            .filter(|id| !id.is_empty() && id.len() <= 256)
            .unwrap_or(&part)
            .into(),
        source_xml: p.parts.get(&part).cloned().map(std::sync::Arc::new),
        named_references: Default::default(),
        resolved_source_xml: None,
        resolved_source_origin: None,
        edits: Default::default(),
        bar_vary_colors: read_bar_vary_colors(group),
        bar_palette: bar_palette_from_theme(theme),
        bar_layout: read_bar_layout(group),
        grouping: chart_grouping(group),
        radar_style: match group.child("radarStyle").and_then(|node| node.attr("val")) {
            Some("marker") => RadarStyle::Marker,
            Some("filled") => RadarStyle::Filled,
            _ => RadarStyle::Standard,
        },
        series_legend: xml
            .child_ns("chart", C)
            .and_then(|c| c.child_ns("legend", C))
            .is_some(),
        legend_text: read_legend_text(font_theme, &xml, kind, theme),
        legend_fill: legend_node(&xml).and_then(|legend| pie_fill(legend.child("spPr")?, theme)),
        legend_gradient: legend_node(&xml)
            .and_then(|legend| legend.child("spPr")?.child("gradFill"))
            .and_then(|gradient| super::pptx::sheet_shape_gradient(gradient, font_theme)),
        legend_shadow: legend_node(&xml).and_then(|legend| read_chart_box_shadow(legend, theme)),
        legend_line: legend_node(&xml).and_then(|legend| read_axis_line(legend, theme)),
        plot_paint: plot.map_or_else(ChartPlotPaint::default, |plot| {
            let mut paint = read_chart_box_paint(plot, theme, font_theme);
            paint.shadow = read_chart_box_shadow(plot, theme);
            paint
        }),
        chart_paint: ChartPlotPaint {
            shadow: read_chart_box_shadow(&xml, theme),
            ..read_chart_box_paint(&xml, theme, font_theme)
        },
        legend_position: legend_node(&xml)
            .map(|l| {
                match l
                    .child_ns("legendPos", C)
                    .and_then(|p| p.attr("val"))
                    .map(str::trim)
                {
                    Some("b") => LegendPosition::Bottom,
                    Some("t") => LegendPosition::Top,
                    Some("l") => LegendPosition::Left,
                    Some("tr") => LegendPosition::TopRight,
                    _ => LegendPosition::Right,
                }
            })
            .unwrap_or_default(),
        legend_overlay: legend_node(&xml)
            .and_then(|l| l.child_ns("overlay", C))
            .is_some_and(|e| matches!(e.attr("val").map(str::trim), None | Some("1" | "true"))),
        series: if matches!(
            kind,
            "棒" | "横棒" | "折れ線" | "面" | "散布図" | "バブル" | "レーダー"
        ) {
            read_series(group, data, theme, font_theme, prefer_cached_points)
        } else {
            vec![]
        },
        category_labels: chart_axis(plot, group, false)
            .map(|axis| {
                let (visible, position) = read_axis_label_settings(axis);
                let [major_tick, minor_tick] = read_numeric_tick_marks(Some(axis));
                CategoryLabels {
                    label_style: read_axis_label_style(&xml, axis, font_theme, theme),
                    label_rotation: read_axis_label_rotation(axis),
                    label_offset: read_category_label_offset(axis),
                    alignment: (axis.local() == "catAx")
                        .then(|| {
                            ChartCategoryAlignment::from_xml(
                                axis.child_ns("lblAlgn", C)?.attr("val")?.trim(),
                            )
                        })
                        .flatten(),
                    show_all_levels: (axis.local() == "catAx")
                        .then(|| {
                            if let Some(setting) = axis.child_ns("noMultiLvlLbl", C) {
                                Some(!chart_boolean_enabled(setting))
                            } else {
                                group
                                    .elements()
                                    .any(|series| {
                                        series.local() == "ser"
                                            && series
                                                .child("cat")
                                                .and_then(|cat| cat.child("multiLvlStrRef"))
                                                .is_some()
                                    })
                                    .then_some(true)
                            }
                        })
                        .flatten(),
                    title: category_title,
                    title_style: category_title_style,
                    title_runs: category_title_runs,
                    title_position: title_position(axis),
                    title_overlay: title_overlay(axis),
                    title_reference: title_reference(axis, prefer_cached_points),
                    axis_line: read_axis_line(axis, theme),
                    axis_hidden: chart_axis_hidden(axis),
                    value_axis_crossing: read_category_crossing(axis),
                    interval: (axis.local() == "catAx")
                        .then(|| read_category_skip(axis, "tickLblSkip"))
                        .flatten(),
                    date_axis: axis.local() == "dateAx",
                    date_base_unit: match axis
                        .child_ns("baseTimeUnit", C)
                        .and_then(|node| node.attr("val"))
                        .map(str::trim)
                    {
                        Some("days") => DateAxisBaseUnit::Days,
                        Some("months") => DateAxisBaseUnit::Months,
                        Some("years") => DateAxisBaseUnit::Years,
                        _ => DateAxisBaseUnit::Automatic,
                    },
                    date_number_format: (axis.local() == "dateAx")
                        .then(|| axis_number_format(axis))
                        .flatten(),
                    date_format_linked: axis.local() == "dateAx" && axis_format_linked(Some(axis)),
                    date_bounds: ["min", "max"].map(|name| {
                        (axis.local() == "dateAx").then_some(())?;
                        axis.child_ns("scaling", C)?
                            .child_ns(name, C)?
                            .attr("val")
                            .map(str::trim)
                            .map(str::to_owned)
                    }),
                    date_intervals: [
                        ("majorUnit", "majorTimeUnit"),
                        ("minorUnit", "minorTimeUnit"),
                    ]
                    .map(|(amount, unit)| {
                        (axis.local() == "dateAx").then_some(())?;
                        let amount = axis.child_ns(amount, C)?.attr("val")?.trim();
                        let unit = axis
                            .child_ns(unit, C)
                            .or_else(|| axis.child_ns("baseTimeUnit", C))
                            .and_then(|node| node.attr("val"))
                            .map(str::trim)
                            .unwrap_or("days");
                        Some((amount.to_owned(), unit.to_owned()))
                    }),
                    major_tick,
                    minor_tick,
                    gridlines: ["majorGridlines", "minorGridlines"]
                        .map(|name| axis.child_ns(name, C).is_some()),
                    gridline_styles: read_gridline_styles(axis, theme),
                    tick_interval: read_category_skip(axis, "tickMarkSkip"),
                    ticks_between: chart_axis(plot, group, true)
                        .and_then(|axis| axis.child_ns("crossBetween", C))
                        .and_then(|n| match n.attr("val").map(str::trim) {
                            Some("between") => Some(true),
                            Some("midCat") => Some(false),
                            _ => None,
                        }),
                    visible,
                    position,
                }
            })
            .unwrap_or_default(),
        category_crossing: chart_axis(plot, group, true)
            .map(read_axis_crossing)
            .unwrap_or_default(),
        major_unit: axis_number(chart_axis(plot, group, true), "majorUnit"),
        scatter_x_display: if matches!(kind, "散布図" | "バブル") {
            chart_axis(plot, group, false).map(|axis| ChartAxisDisplay {
                label_style: read_axis_label_style(&xml, axis, font_theme, theme),
                label_rotation: read_axis_label_rotation(axis),
                display_unit_label: read_display_unit_label(
                    axis,
                    font_theme,
                    theme,
                    prefer_cached_points,
                ),
                ..read_numeric_axis_display(axis, theme)
            })
        } else {
            None
        },
        axis_display: chart_axis(plot, group, true)
            .map(|axis| ChartAxisDisplay {
                label_style: read_axis_label_style(&xml, axis, font_theme, theme),
                label_rotation: read_axis_label_rotation(axis),
                title: value_title,
                title_style: value_title_style,
                title_runs: value_title_runs,
                title_position: title_position(axis),
                title_overlay: title_overlay(axis),
                title_reference: title_reference(axis, prefer_cached_points),
                display_unit_label: read_display_unit_label(
                    axis,
                    font_theme,
                    theme,
                    prefer_cached_points,
                ),
                ..read_numeric_axis_display(axis, theme)
            })
            .unwrap_or_default(),
        scale: read_value_axis_scale(chart_axis(plot, group, true)),
        axes: ChartAxes {
            category_reversed: read_axis_reversed(chart_axis(plot, group, false)),
            value_reversed: read_axis_reversed(chart_axis(plot, group, true)),
        },
        pie,
        z_order,
        skip_print,
        hidden: false,
        anchor,
        source_part: Some(part.clone()),
        xls_header_pictures: Vec::new(),
        title,
        title_reference: xml
            .child("chart")
            .and_then(|chart| title_reference(chart, prefer_cached_points)),
        title_style,
        title_runs,
        title_position: xml.child_ns("chart", C).map_or([None; 2], title_position),
        title_overlay: xml.child("chart").is_some_and(title_overlay),
        range: if group.child("ser").is_some_and(|ser| {
            ["cat", "val"].iter().any(|name| {
                ser.child(name)
                    .and_then(|s| s.child("strRef").or_else(|| s.child("numRef")))
                    .and_then(|r| r.child("f"))
                    .is_some_and(|f| broken_chart_reference(&f.text()))
            })
        }) {
            "#REF!".into()
        } else {
            group
                .child("ser")
                .and_then(|ser| series_range(ser, data))
                .unwrap_or_default()
        },
        kind: kind.into(),
    }))
}

fn bar_palette_from_theme(theme: &BTreeMap<String, [u8; 3]>) -> [[u8; 3]; 6] {
    std::array::from_fn(|index| {
        theme
            .get(&format!("accent{}", index + 1))
            .copied()
            .unwrap_or(CHART_COLORS[index])
    })
}

pub(crate) fn workbook_bar_palette(package: Option<&Package>) -> [[u8; 3]; 6] {
    package.map_or(CHART_COLORS, |package| {
        bar_palette_from_theme(&super::shapes::theme(package))
    })
}

const EMU_PER_POINT: f32 = 12700.;
pub(super) fn chart_axis<'a>(
    plot: Option<&'a Element>,
    group: &Element,
    value: bool,
) -> Option<&'a Element> {
    let ids = group
        .elements()
        .filter(|e| e.local() == "axId" && e.namespace_uri() == Some(C))
        .filter_map(|e| e.attr("val")?.trim().parse::<u32>().ok())
        .collect::<Vec<_>>();
    let plot = plot?;
    let axis_id = |axis: &Element| {
        axis.child_ns("axId", C)?
            .attr("val")?
            .trim()
            .parse::<u32>()
            .ok()
    };
    if matches!(group.local(), "scatterChart" | "bubbleChart") {
        let axes = || {
            plot.elements().filter(|axis| {
                axis.local() == "valAx"
                    && axis.namespace_uri() == Some(C)
                    && axis_id(axis).is_some_and(|id| ids.contains(&id))
            })
        };
        return axes()
            .find(|axis| {
                match axis
                    .child_ns("axPos", C)
                    .and_then(|node| node.attr("val"))
                    .map(str::trim)
                {
                    Some("l" | "r") => value,
                    Some("b" | "t") => !value,
                    _ => false,
                }
            })
            .or_else(|| {
                let id = ids.get(usize::from(value))?;
                axes().find(|axis| axis_id(axis) == Some(*id))
            });
    }
    plot.elements().find(|axis| {
        axis.namespace_uri() == Some(C)
            && (if value {
                axis.local() == "valAx"
            } else {
                matches!(axis.local(), "catAx" | "dateAx")
            })
            && (ids.is_empty() || axis_id(axis).is_some_and(|id| ids.contains(&id)))
    })
}
fn update_crossing(xml: &mut Element, chart: &Chart) -> Result<()> {
    if matches!(chart.kind.as_str(), "円" | "ドーナツ") {
        return Ok(());
    }
    chart
        .category_crossing
        .validate(chart.scale.log_base.is_some())?;
    let plot = xml
        .child_mut("chart")
        .and_then(|c| c.child_mut("plotArea"))
        .ok_or("グラフ領域がありません")?;
    let group = plot
        .child(match chart.kind.as_str() {
            "折れ線" => "lineChart",
            "面" => "areaChart",
            "レーダー" => "radarChart",
            "散布図" => "scatterChart",
            "バブル" => "bubbleChart",
            _ => "barChart",
        })
        .ok_or("グラフ系列がありません")?;
    let axis = chart_axis(Some(plot), group, true).ok_or("数値軸がありません")?;
    let i = plot.elements().position(|e| std::ptr::eq(e, axis)).unwrap();
    let axis = plot.elements_mut().nth(i).unwrap();
    write_axis_crossing(axis, chart.category_crossing);
    Ok(())
}

fn write_axis_crossing(axis: &mut Element, crossing: ChartCrossing) {
    let (name, other, value) = match crossing {
        ChartCrossing::Value(v) => ("crossesAt", "crosses", v.to_string()),
        mode => (
            "crosses",
            "crossesAt",
            match mode {
                ChartCrossing::Minimum => "min",
                ChartCrossing::Maximum => "max",
                _ => "autoZero",
            }
            .into(),
        ),
    };
    axis.remove_ns(other, C);
    ensure_axis_child(axis, name).set("val", &value);
}

fn update_major_unit(xml: &mut Element, chart: &Chart) -> Result<()> {
    if matches!(chart.kind.as_str(), "円" | "ドーナツ") {
        return Ok(());
    }
    validate_chart_major_unit(chart.major_unit)?;
    let plot = xml
        .child_mut("chart")
        .and_then(|c| c.child_mut("plotArea"))
        .ok_or("グラフ領域がありません")?;
    let group = plot
        .child(match chart.kind.as_str() {
            "折れ線" => "lineChart",
            "面" => "areaChart",
            "レーダー" => "radarChart",
            "散布図" => "scatterChart",
            "バブル" => "bubbleChart",
            _ => "barChart",
        })
        .ok_or("グラフ系列がありません")?;
    let axis = chart_axis(Some(plot), group, true).ok_or("数値軸がありません")?;
    let index = plot.elements().position(|e| std::ptr::eq(e, axis)).unwrap();
    let axis = plot.elements_mut().nth(index).unwrap();
    write_major_unit(axis, chart.major_unit);
    Ok(())
}

fn write_major_unit(axis: &mut Element, unit: Option<f64>) {
    if let Some(unit) = unit {
        ensure_axis_child(axis, "majorUnit").set("val", &unit.to_string());
    } else {
        axis.remove_ns("majorUnit", C);
    }
}

fn category_axis_settings_changed(chart: &Chart) -> bool {
    chart.edits.category_labels
        || chart.edits.value_axis_crossing
        || (chart.category_labels.date_axis && chart.edits.range)
        || chart.edits.date_bounds
        || chart.edits.date_base_unit
        || chart.edits.date_number_format
        || chart.edits.date_intervals.contains(&true)
}

#[test]
fn axis_line_only_edit_preserves_other_axis_xml() {
    let mut xml = super::xml::parse(
        format!(
            r#"<c:chartSpace xmlns:c="{C}"><c:chart><c:plotArea>
              <c:barChart><c:axId val="1"/><c:axId val="2"/></c:barChart>
              <c:catAx><c:axId val="1"/><c:scaling/><c:axPos val="b"/>
                <c:tickLblSkip val="2"/><c:tickMarkSkip val="3"/>
              </c:catAx>
              <c:valAx><c:axId val="2"/><c:scaling><c:min val="15"/></c:scaling>
                <c:axPos val="l"/><c:minorUnit val="7"/>
              </c:valAx>
            </c:plotArea></c:chart></c:chartSpace>"#
        )
        .as_bytes(),
    )
    .unwrap();
    let plot = |xml: &Element| {
        xml.child("chart")
            .unwrap()
            .child("plotArea")
            .unwrap()
            .clone()
    };
    let original = plot(&xml);
    let mut chart: Chart = serde_json::from_value(serde_json::json!({
        "title": "Sales", "kind": "棒", "range": "A1:B2"
    }))
    .unwrap();
    let line = ChartGridline {
        color: Some([30, 60, 90, 255]),
        outline: Default::default(),
    };
    chart.category_labels.axis_line = Some(line.clone());
    chart.axis_display.axis_line = Some(line.clone());
    chart.edits.scatter_x_line[0] = true;
    chart.edits.scatter_y_line[0] = true;
    let sheet = Sheet::new("Sheet1");
    patch_chart_xml(
        &mut xml,
        &sheet,
        std::slice::from_ref(&sheet),
        &chart,
        false,
    )
    .unwrap();
    for name in ["catAx", "valAx"] {
        let mut axis = plot(&xml).child(name).unwrap().clone();
        assert_eq!(read_axis_line(&axis, &BTreeMap::new()), Some(line.clone()));
        axis.remove("spPr");
        assert_eq!(axis.bytes(), original.child(name).unwrap().bytes());
    }
}

fn update_category_labels(
    xml: &mut Element,
    chart: &Chart,
    sheet: &Sheet,
    sheets: &[Sheet],
    fresh: bool,
    write_settings: bool,
) -> Result<()> {
    if matches!(chart.kind.as_str(), "円" | "ドーナツ") {
        return Ok(());
    }
    let plot = xml
        .child_mut("chart")
        .and_then(|c| c.child_mut("plotArea"))
        .ok_or("グラフ領域がありません")?;
    let group_name = match chart.kind.as_str() {
        "折れ線" => "lineChart",
        "面" => "areaChart",
        "レーダー" => "radarChart",
        "散布図" => "scatterChart",
        "バブル" => "bubbleChart",
        _ => "barChart",
    };
    let group = plot.child(group_name).ok_or("グラフ系列がありません")?;
    let axis = chart_axis(Some(plot), group, false).ok_or("項目軸がありません")?;
    let index = plot.elements().position(|e| std::ptr::eq(e, axis)).unwrap();
    let axis = plot.elements_mut().nth(index).unwrap();
    write_axis_line(
        axis,
        chart.category_labels.axis_line.as_ref(),
        if fresh {
            [true; 3]
        } else {
            chart.edits.scatter_x_line
        },
    );
    if !write_settings {
        return Ok(());
    }
    if matches!(chart.kind.as_str(), "散布図" | "バブル") {
        write_axis_visibility(axis, chart.category_labels.axis_hidden);
        return Ok(());
    }
    if chart.edits.value_axis_crossing || chart.category_labels.value_axis_crossing.is_some() {
        let crossing = match chart.category_labels.value_axis_crossing.as_deref() {
            Some("min") => ChartCrossing::Minimum,
            Some("max") => ChartCrossing::Maximum,
            value => value
                .and_then(|value| value.parse::<f64>().ok())
                .filter(|value| value.is_finite())
                .map_or(ChartCrossing::AutoZero, ChartCrossing::Value),
        };
        if read_axis_crossing(axis) != crossing {
            write_axis_crossing(axis, crossing);
        }
    }
    let date_axis = chart.category_labels.date_axis;
    let converted = date_axis != (axis.local() == "dateAx");
    if converted {
        axis.name = qualified(axis, if date_axis { "dateAx" } else { "catAx" });
        if let Some(automatic) = axis.child_ns_mut("auto", C) {
            automatic.set("val", "0");
        }
        if date_axis {
            for name in ["lblAlgn", "tickLblSkip", "tickMarkSkip", "noMultiLvlLbl"] {
                axis.remove_ns(name, C);
            }
        } else {
            for name in [
                "baseTimeUnit",
                "majorUnit",
                "majorTimeUnit",
                "minorUnit",
                "minorTimeUnit",
            ] {
                axis.remove_ns(name, C);
            }
            if let Some(scaling) = axis.child_ns_mut("scaling", C) {
                scaling.remove_ns("min", C);
                scaling.remove_ns("max", C);
            }
        }
    }
    update_axis_display(
        axis,
        &ChartAxisDisplay {
            labels: chart.category_labels.visible,
            axis_hidden: chart.category_labels.axis_hidden,
            position: chart.category_labels.position,
            tick_marks: [
                chart.category_labels.major_tick,
                chart.category_labels.minor_tick,
            ],
            ..Default::default()
        },
        true,
    )?;
    update_numeric_gridlines(
        axis,
        chart.category_labels.gridlines,
        &chart.category_labels.gridline_styles,
    );
    if let Some(offset) = chart.category_labels.label_offset
        && read_category_label_offset(axis) != Some(offset)
    {
        set_axis_value(
            axis,
            "lblOffset",
            &offset.min(1000).to_string(),
            &[
                "baseTimeUnit",
                "majorUnit",
                "majorTimeUnit",
                "minorUnit",
                "minorTimeUnit",
                "tickLblSkip",
                "tickMarkSkip",
                "noMultiLvlLbl",
                "extLst",
            ],
        );
    } else if chart.category_labels.label_offset.is_none()
        && chart.edits.category_labels
        && read_category_label_offset(axis).is_some()
    {
        axis.remove_ns("lblOffset", C);
    }
    if date_axis && (chart.edits.date_bounds || converted) {
        let scaling = ensure_axis_child(axis, "scaling");
        for (index, name, followers) in [
            (1, "max", &["min", "extLst"][..]),
            (0, "min", &["extLst"][..]),
        ] {
            if let Some(value) = &chart.category_labels.date_bounds[index] {
                set_axis_value(scaling, name, value, followers);
            } else {
                scaling.remove_ns(name, C);
            }
        }
    }
    if date_axis && (converted || chart.edits.date_number_format) {
        write_axis_number_format(
            axis,
            chart
                .category_labels
                .date_number_format
                .as_deref()
                .unwrap_or("yyyy-mm-dd"),
            chart.category_labels.date_format_linked,
        );
    }
    if date_axis {
        if converted || chart.edits.date_base_unit {
            if let Some(unit) = chart.category_labels.date_base_unit.xml() {
                set_axis_value(
                    axis,
                    "baseTimeUnit",
                    unit,
                    &[
                        "majorUnit",
                        "majorTimeUnit",
                        "minorUnit",
                        "minorTimeUnit",
                        "extLst",
                    ],
                );
            } else {
                axis.remove_ns("baseTimeUnit", C);
            }
        }
        for (index, interval) in chart.category_labels.date_intervals.iter().enumerate() {
            let (amount_name, unit_name, followers) = if index == 0 {
                (
                    "majorUnit",
                    "majorTimeUnit",
                    &["minorUnit", "minorTimeUnit", "extLst"][..],
                )
            } else {
                ("minorUnit", "minorTimeUnit", &["extLst"][..])
            };
            if !converted && !chart.edits.date_intervals[index] {
                // An existing interval without a unit inherited the old base.
                if chart.edits.date_base_unit
                    && axis.child_ns(amount_name, C).is_some()
                    && axis.child_ns(unit_name, C).is_none()
                    && let Some((_, unit)) = interval
                {
                    set_axis_value(axis, unit_name, unit, followers);
                }
                continue;
            }
            if let Some((amount, unit)) = interval {
                set_axis_value(
                    axis,
                    amount_name,
                    amount,
                    &[unit_name, "minorUnit", "minorTimeUnit", "extLst"],
                );
                set_axis_value(axis, unit_name, unit, followers);
            } else {
                axis.remove_ns(amount_name, C);
                axis.remove_ns(unit_name, C);
            }
        }
    }
    if axis.local() == "catAx" {
        if let Some(show_all) = chart.category_labels.show_all_levels
            && axis
                .child_ns("noMultiLvlLbl", C)
                .is_some_and(chart_boolean_enabled)
                == show_all
        {
            set_axis_value(
                axis,
                "noMultiLvlLbl",
                if show_all { "0" } else { "1" },
                &["extLst"],
            );
        }
        if let Some(alignment) = chart.category_labels.alignment {
            set_axis_value(
                axis,
                "lblAlgn",
                alignment.xml(),
                &[
                    "lblOffset",
                    "tickLblSkip",
                    "tickMarkSkip",
                    "noMultiLvlLbl",
                    "extLst",
                ],
            );
        } else if chart.edits.category_labels
            && axis
                .child_ns("lblAlgn", C)
                .and_then(|node| node.attr("val"))
                .map(str::trim)
                .and_then(ChartCategoryAlignment::from_xml)
                .is_some()
        {
            axis.remove_ns("lblAlgn", C);
        }
        if let Some(interval) = chart.category_labels.interval {
            set_axis_value(
                axis,
                "tickLblSkip",
                &interval.to_string(),
                &["tickMarkSkip", "noMultiLvlLbl", "extLst"],
            );
        } else {
            axis.remove_ns("tickLblSkip", C);
        }
        if let Some(interval) = chart.category_labels.tick_interval {
            set_axis_value(
                axis,
                "tickMarkSkip",
                &interval.to_string(),
                &["noMultiLvlLbl", "extLst"],
            );
        } else {
            axis.remove_ns("tickMarkSkip", C);
        }
    }
    if let Some(between) = chart.category_labels.ticks_between {
        let group = plot
            .child(match chart.kind.as_str() {
                "折れ線" => "lineChart",
                "面" => "areaChart",
                "レーダー" => "radarChart",
                "散布図" => "scatterChart",
                _ => "barChart",
            })
            .unwrap();
        let axis = chart_axis(Some(plot), group, true).ok_or("数値軸がありません")?;
        let index = plot.elements().position(|e| std::ptr::eq(e, axis)).unwrap();
        set_axis_value(
            plot.elements_mut().nth(index).unwrap(),
            "crossBetween",
            if between { "between" } else { "midCat" },
            &["majorUnit", "minorUnit", "dispUnits", "extLst"],
        );
    }
    if date_axis && let Some(group) = plot.child_ns_mut(group_name, C) {
        numeric_date_categories(group, sheet, sheets);
    }
    Ok(())
}

fn numeric_date_categories(group: &mut Element, sheet: &Sheet, sheets: &[Sheet]) {
    for series in group
        .elements_mut()
        .filter(|node| node.local() == "ser" && node.namespace_uri() == Some(C))
    {
        let Some(reference) = series
            .child_ns_mut("cat", C)
            .and_then(|cat| cat.child_ns_mut("strRef", C))
        else {
            continue;
        };
        let Some((name, (top, left, bottom, right))) = reference
            .child_ns("f", C)
            .and_then(|formula| qualified_chart_area(&formula.text()))
        else {
            continue;
        };
        let source = if sheet_names_match(&name, &sheet.name) {
            Some(sheet)
        } else {
            sheets
                .iter()
                .find(|source| sheet_names_match(&source.name, &name))
        };
        let Some(source) = source else { continue };
        let count = (bottom - top).max(right - left) + 1;
        if (top != bottom && left != right) || count > 10_000 {
            continue;
        }
        let positions = (0..count).map(|index| {
            if left == right {
                (top + index, left)
            } else {
                (top, left + index)
            }
        });
        let mut has_date = false;
        let all_dates_or_blank =
            positions
                .map(|(row, column)| source.cell(row, column))
                .all(|cell| {
                    let Some(cell) = cell else { return true };
                    if cell.number().is_some() {
                        has_date = true;
                        true
                    } else {
                        cell.input.is_empty()
                            || (cell.input.starts_with('=') && cell.value.is_empty())
                    }
                });
        if !has_date || !all_dates_or_blank {
            continue;
        }
        reference.name = qualified(reference, "numRef");
        if let Some(cache) = reference.child_ns_mut("strCache", C) {
            cache.name = qualified(cache, "numCache");
        }
        refresh_reference_cache(reference, source);
        refresh_date_category_format(reference, source);
    }
}

#[test]
fn date_axis_edits_preserve_foreign_bounds_and_intervals() {
    let mut xml = super::xml::parse(
        format!(
            r#"
        <c:chartSpace xmlns:c="{C}" xmlns:other="urn:other"><c:chart><c:plotArea>
          <c:lineChart><c:axId val="1"/><c:axId val="2"/></c:lineChart>
          <c:dateAx><c:axId val="1"/><c:scaling><other:min val="9"/><c:min val="45000"/></c:scaling>
           <other:numFmt formatCode="0.00" sourceLinked="0"/><c:numFmt formatCode="yyyy-mm-dd" sourceLinked=" true "/>
           <other:majorUnit val="9"/><c:majorUnit val="1"/><c:majorTimeUnit val="days"/>
           <other:tickLblSkip val="4"/><other:tickMarkSkip val="3"/><other:lblAlgn val="ctr"/></c:dateAx>
          <c:valAx><c:axId val="2"/></c:valAx>
        </c:plotArea></c:chart></c:chartSpace>"#
        )
        .as_bytes(),
    )
    .unwrap();
    let mut chart: Chart =
        serde_json::from_value(serde_json::json!({"kind":"折れ線","title":"日付","range":"A1:B3"}))
            .unwrap();
    chart.category_labels.date_axis = true;
    chart.category_labels.date_intervals[0] = Some(("2".into(), "months".into()));
    chart.edits.date_intervals[0] = true;
    chart.edits.date_bounds = true;
    chart.category_labels.date_number_format = Some("m/d".into());
    chart.category_labels.date_format_linked = false;
    chart.edits.date_number_format = true;
    let sheet = Sheet::new("Sheet1");
    update_category_labels(
        &mut xml,
        &chart,
        &sheet,
        std::slice::from_ref(&sheet),
        false,
        true,
    )
    .unwrap();
    let saved = super::xml::parse(&xml.bytes()).unwrap();
    let axis = saved
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child_ns("dateAx", C)
        .unwrap();
    assert_eq!(axis_number(Some(axis), "majorUnit"), Some(2.));
    assert_eq!(axis_number_format(axis).as_deref(), Some("m/d"));
    assert!(!axis_format_linked(Some(axis)));
    assert_eq!(
        axis.child_ns("numFmt", "urn:other")
            .unwrap()
            .attr("formatCode"),
        Some("0.00")
    );
    assert_eq!(
        axis.child_ns("majorTimeUnit", C).unwrap().attr("val"),
        Some("months")
    );
    assert_eq!(
        axis.child_ns("majorUnit", "urn:other").unwrap().attr("val"),
        Some("9")
    );
    let scaling = axis.child_ns("scaling", C).unwrap();
    assert!(scaling.child_ns("min", C).is_none());
    assert_eq!(
        scaling.child_ns("min", "urn:other").unwrap().attr("val"),
        Some("9")
    );
    chart.category_labels.date_axis = false;
    chart.edits.category_labels = true;
    update_category_labels(
        &mut xml,
        &chart,
        &sheet,
        std::slice::from_ref(&sheet),
        false,
        true,
    )
    .unwrap();
    let saved = super::xml::parse(&xml.bytes()).unwrap();
    let axis = saved
        .child_ns("chart", C)
        .unwrap()
        .child_ns("plotArea", C)
        .unwrap()
        .child_ns("catAx", C)
        .unwrap();
    for (name, value) in [
        ("tickLblSkip", "4"),
        ("tickMarkSkip", "3"),
        ("lblAlgn", "ctr"),
    ] {
        assert_eq!(
            axis.child_ns(name, "urn:other").unwrap().attr("val"),
            Some(value)
        );
        assert!(axis.child_ns(name, C).is_none());
    }
    assert!(axis.child_ns("majorTimeUnit", C).is_none());
}

fn set_axis_value(axis: &mut Element, name: &str, value: &str, before: &[&str]) {
    if let Some(node) = axis.child_ns_mut(name, C) {
        node.set("val", value);
        return;
    }
    let index = axis
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(e) if e.namespace_uri() == Some(C) && before.contains(&e.local())))
        .unwrap_or(axis.children.len());
    axis.children.insert(
        index,
        Node::Element(axis.new_child(name).with("val", value)),
    );
}
const HIDDEN_GRIDLINES_URI: &str = "urn:wxele:hidden-gridlines:1";

fn read_axis_crossing(axis: &Element) -> ChartCrossing {
    axis_number(Some(axis), "crossesAt")
        .map(ChartCrossing::Value)
        .unwrap_or_else(|| {
            match axis
                .child_ns("crosses", C)
                .and_then(|n| n.attr("val"))
                .map(str::trim)
            {
                Some("min") => ChartCrossing::Minimum,
                Some("max") => ChartCrossing::Maximum,
                _ => ChartCrossing::AutoZero,
            }
        })
}

fn read_category_crossing(axis: &Element) -> Option<String> {
    axis.child_ns("crossesAt", C)
        .and_then(|node| node.attr("val"))
        .map(str::trim)
        .or_else(|| {
            axis.child_ns("crosses", C)
                .and_then(|node| node.attr("val"))
                .map(str::trim)
                .filter(|value| matches!(*value, "min" | "max"))
        })
        .map(str::to_owned)
}

fn chart_axis_hidden(axis: &Element) -> bool {
    axis.child_ns("delete", C)
        .is_some_and(|node| matches!(node.attr("val").map(str::trim), None | Some("1" | "true")))
}

const NUMERIC_TICK_MARKS: [&str; 2] = ["majorTickMark", "minorTickMark"];

fn read_numeric_tick_marks(axis: Option<&Element>) -> [Option<AxisTickMark>; 2] {
    NUMERIC_TICK_MARKS.map(|name| AxisTickMark::from_xml(axis?.child_ns(name, C)?.attr("val")?))
}

pub(super) fn chart_boolean_enabled(setting: &Element) -> bool {
    matches!(
        setting.attr("val").map(str::trim),
        None | Some("1" | "true")
    )
}

fn read_category_label_offset(axis: &Element) -> Option<u16> {
    let value = axis.child_ns("lblOffset", C)?.attr("val")?.trim();
    let offset = value.strip_suffix('%').unwrap_or(value).parse().ok()?;
    (offset <= 1000).then_some(offset)
}

fn read_category_skip(axis: &Element, name: &str) -> Option<std::num::NonZeroU32> {
    axis.child_ns(name, C)?.attr("val")?.trim().parse().ok()
}

#[test]
fn category_tick_intervals_accept_xml_whitespace_and_ignore_extensions() {
    let axis = super::xml::parse(format!(
        r#"<c:catAx xmlns:c="{C}" xmlns:e="urn:test"><e:tickLblSkip val="99"/><c:tickLblSkip val=" 2 "/><c:tickMarkSkip val=" 3 "/></c:catAx>"#
    ).as_bytes()).unwrap();
    assert_eq!(
        read_category_skip(&axis, "tickLblSkip").map(std::num::NonZeroU32::get),
        Some(2)
    );
    assert_eq!(
        read_category_skip(&axis, "tickMarkSkip").map(std::num::NonZeroU32::get),
        Some(3)
    );
}

#[test]
fn category_label_offset_accepts_both_ooxml_percentage_spellings() {
    for (value, expected) in [
        ("0", Some(0)),
        ("200%", Some(200)),
        ("1000", Some(1000)),
        ("1001%", None),
    ] {
        let axis = super::xml::parse(format!(
            r#"<c:catAx xmlns:c="{C}" xmlns:e="urn:test"><e:lblOffset val="7"/><c:lblOffset val="{value}"/></c:catAx>"#
        ).as_bytes()).unwrap();
        assert_eq!(read_category_label_offset(&axis), expected);
    }
}

#[test]
fn foreign_delete_cannot_hide_or_override_chart_axis_visibility() {
    let mut axis = super::xml::parse(
        format!(r#"<c:valAx xmlns:c="{C}" xmlns:e="urn:test"><e:delete val="1"/></c:valAx>"#)
            .as_bytes(),
    )
    .unwrap();
    assert!(!chart_axis_hidden(&axis));
    write_axis_visibility(&mut axis, true);
    assert!(chart_axis_hidden(&axis));
    write_axis_visibility(&mut axis, false);
    let saved = super::xml::parse(&axis.bytes()).unwrap();
    assert!(!chart_axis_hidden(&saved));
    assert_eq!(
        saved.child_ns("delete", "urn:test").unwrap().attr("val"),
        Some("1")
    );
}

fn read_axis_label_settings(axis: &Element) -> (bool, AxisLabelPosition) {
    let label = axis
        .child_ns("tickLblPos", C)
        .and_then(|n| n.attr("val"))
        .map(str::trim);
    let position = match label.filter(|p| *p != "none").or_else(|| {
        axis.child_ns("extLst", C)
            .and_then(|list| {
                list.elements().find(|e| {
                    e.local() == "ext"
                        && e.namespace_uri() == Some(C)
                        && e.attr("uri") == Some(AXIS_LABEL_POSITION_URI)
                })
            })
            .and_then(|e| e.child_ns("labelPosition", "urn:wxele:chart:1"))
            .and_then(|e| e.attr("val"))
    }) {
        Some("low") => AxisLabelPosition::Low,
        Some("high") => AxisLabelPosition::High,
        _ => AxisLabelPosition::NextTo,
    };
    (label != Some("none"), position)
}

#[test]
fn crossing_and_hidden_label_position_roundtrip_with_foreign_elements() {
    let mut axis = super::xml::parse(format!(r#"<c:valAx xmlns:c="{C}" xmlns:other="urn:other"><other:crossesAt val="8"/><c:crossesAt val=" 2 "/><other:tickLblPos val="low"/><c:tickLblPos val=" high "/><other:extLst marker="keep"/></c:valAx>"#).as_bytes()).unwrap();
    assert_eq!(read_axis_crossing(&axis), ChartCrossing::Value(2.));
    assert_eq!(
        read_axis_label_settings(&axis),
        (true, AxisLabelPosition::High)
    );
    write_axis_crossing(&mut axis, ChartCrossing::Maximum);
    write_axis_label_settings(&mut axis, (false, AxisLabelPosition::High));
    let saved = super::xml::parse(&axis.bytes()).unwrap();
    assert_eq!(read_axis_crossing(&saved), ChartCrossing::Maximum);
    assert_eq!(
        read_axis_label_settings(&saved),
        (false, AxisLabelPosition::High)
    );
    assert_eq!(
        saved
            .child_ns("crossesAt", "urn:other")
            .unwrap()
            .attr("val"),
        Some("8")
    );
    assert_eq!(
        saved
            .child_ns("tickLblPos", "urn:other")
            .unwrap()
            .attr("val"),
        Some("low")
    );
    assert_eq!(
        saved
            .child_ns("extLst", "urn:other")
            .unwrap()
            .attr("marker"),
        Some("keep")
    );
}

pub(super) fn axis_format_linked(axis: Option<&Element>) -> bool {
    axis.and_then(|axis| axis.child_ns("numFmt", C))
        .is_some_and(|node| {
            !matches!(
                node.attr("sourceLinked").map(str::trim),
                Some("0" | "false")
            )
        })
}

pub(super) fn axis_number_format(axis: &Element) -> Option<String> {
    axis.child_ns("numFmt", C)?
        .attr("formatCode")
        .map(decode_xstring)
}

fn read_numeric_axis_display(
    axis: &Element,
    theme: &BTreeMap<String, [u8; 3]>,
) -> ChartAxisDisplay {
    let (labels, position) = read_axis_label_settings(axis);
    ChartAxisDisplay {
        axis_hidden: chart_axis_hidden(axis),
        position,
        labels,
        gridlines: axis.child_ns("majorGridlines", C).is_some(),
        minor_gridlines: axis.child_ns("minorGridlines", C).is_some(),
        axis_line: read_axis_line(axis, theme),
        gridline_styles: read_gridline_styles(axis, theme),
        minor_unit: axis
            .child_ns("minorUnit", C)
            .and_then(|node| node.attr("val"))
            .map(str::trim)
            .map(str::to_owned),
        display_unit: axis.child_ns("dispUnits", C).and_then(|units| {
            units
                .child_ns("custUnit", C)
                .or_else(|| units.child_ns("builtInUnit", C))
                .and_then(|unit| unit.attr("val"))
                .map(str::trim)
                .map(str::to_owned)
        }),
        display_unit_label_hidden: axis.child_ns("dispUnits", C).is_some_and(|units| {
            units.child_ns("dispUnitsLbl", C).is_none()
                && hidden_display_unit_label(units).is_some()
        }),
        tick_marks: read_numeric_tick_marks(Some(axis)),
        number_format: axis_number_format(axis).unwrap_or_else(|| "General".into()),
        source_linked: axis_format_linked(Some(axis)),
        ..Default::default()
    }
}

fn read_gridline_styles(
    axis: &Element,
    theme: &BTreeMap<String, [u8; 3]>,
) -> [Option<ChartGridline>; 2] {
    ["majorGridlines", "minorGridlines"].map(|name| {
        let line = axis
            .child_ns(name, C)
            .cloned()
            .or_else(|| saved_gridline(axis, name))?;
        read_axis_line(&line, theme)
    })
}

fn read_axis_line(node: &Element, theme: &BTreeMap<String, [u8; 3]>) -> Option<ChartGridline> {
    let line = node.child("spPr")?.child("ln")?;
    Some(read_chart_outline(line, theme, |name| line.child(name)))
}

fn read_chart_outline<'a>(
    line: &Element,
    theme: &BTreeMap<String, [u8; 3]>,
    child: impl Fn(&str) -> Option<&'a Element>,
) -> ChartGridline {
    let color = if child("noFill").is_some() {
        Some([0; 4])
    } else {
        child("solidFill").and_then(|fill| super::shapes::color(fill, theme))
    };
    ChartGridline {
        color,
        outline: read_chart_line_style(Some(line)),
    }
}

fn read_pie_slice_outlines(
    series: Option<&Element>,
    theme: &BTreeMap<String, [u8; 3]>,
) -> PieSliceOutlines {
    let Some(series) = series else {
        return PieSliceOutlines::default();
    };
    PieSliceOutlines {
        series: read_axis_line(series, theme),
        points: pie_points(series)
            .filter_map(|(index, point)| Some((index, read_axis_line(point, theme)?)))
            .collect(),
    }
}

fn read_pie_slice_gradients(
    series: Option<&Element>,
    theme: Option<&Element>,
) -> PieSliceGradients {
    let Some(series) = series else {
        return PieSliceGradients::default();
    };
    let gradient = |node: &Element| {
        super::pptx::sheet_shape_gradient(node.child("spPr")?.child("gradFill")?, theme)
    };
    PieSliceGradients {
        series: gradient(series),
        points: pie_points(series)
            .filter_map(|(index, point)| Some((index, gradient(point)?)))
            .collect(),
    }
}

fn read_series_error_bars(
    series: &Element,
    theme: &BTreeMap<String, [u8; 3]>,
    axis: &str,
    default_axis: &str,
    prefer_cached_points: bool,
) -> Option<ChartErrorBars> {
    series
        .elements()
        .filter(|node| node.local() == "errBars")
        .find_map(|bars| {
            let setting = |name| {
                bars.child(name)
                    .and_then(|child| child.attr("val"))
                    .map(str::trim)
            };
            if setting("errDir").unwrap_or(default_axis) != axis {
                return None;
            }
            let value_type = setting("errValType")?;
            let percentage = match value_type {
                "fixedVal" | "cust" | "stdDev" | "stdErr" => false,
                "percentage" => true,
                _ => return None,
            };
            let (plus, minus) = match setting("errBarType")? {
                "both" => (true, true),
                "plus" => (true, false),
                "minus" => (false, true),
                _ => return None,
            };
            let custom = (value_type == "cust").then(|| {
                ["minus", "plus"].map(|side| {
                    let Some(container) = bars.child(side) else {
                        return ChartErrorValues::default();
                    };
                    let source = container.child("numRef");
                    let reference = source.and_then(|node| {
                        let (sheet, area @ (row, col, last_row, last_col)) =
                            qualified_chart_area(&node.child("f")?.text())?;
                        (row == last_row || col == last_col)
                            .then_some(GroupedChartRange { sheet, area })
                    });
                    let literal = container.child("numLit");
                    let points = literal
                        .or_else(|| source?.child("numCache"))
                        .and_then(|node| chart_numeric_points(node, None));
                    let literal_count =
                        literal.and_then(|_| points.as_ref().map(|values| values.count));
                    let cached = points.map_or_else(Default::default, |values| values.points);
                    let reference = reference.filter(|_| {
                        !prefer_cached_points || !cached.values().any(|point| !point.is_empty())
                    });
                    ChartErrorValues {
                        reference,
                        cached,
                        literal_count,
                    }
                })
            });
            let statistic = match value_type {
                "stdDev" => Some(ChartErrorStatistic::Deviation),
                "stdErr" => Some(ChartErrorStatistic::Error),
                _ => None,
            };
            let amount = if custom.is_some() || statistic == Some(ChartErrorStatistic::Error) {
                ""
            } else {
                let amount = if statistic.is_some() {
                    setting("val").unwrap_or("1")
                } else {
                    setting("val")?
                };
                if !amount
                    .parse::<f64>()
                    .is_ok_and(|value| value.is_finite() && value >= 0.)
                {
                    return None;
                }
                amount
            };
            Some(ChartErrorBars {
                amount: amount.into(),
                percentage,
                plus,
                minus,
                end_caps: !bars.child("noEndCap").is_some_and(chart_boolean_enabled),
                line: read_axis_line(bars, theme),
                custom,
                statistic,
            })
        })
}

#[test]
fn custom_error_bars_keep_populated_slide_caches_per_side() {
    let series = super::xml::parse(
        br#"
        <c:ser xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart">
          <c:errBars><c:errBarType val="both"/><c:errValType val="cust"/>
            <c:minus><c:numRef><c:f>Sheet1!$A$1:$A$2</c:f>
              <c:numCache><c:ptCount val="2"/><c:pt idx="0"><c:v>2</c:v></c:pt></c:numCache>
            </c:numRef></c:minus>
            <c:plus><c:numRef><c:f>Sheet1!$B$1:$B$2</c:f>
              <c:numCache><c:ptCount val="0"/></c:numCache>
            </c:numRef></c:plus>
          </c:errBars>
        </c:ser>
    "#,
    )
    .unwrap();
    let theme = BTreeMap::new();
    let mut sheet = Sheet::new("Sheet1");
    for row in 1..=2 {
        sheet.ensure_cell(row, 1).value = "4".into();
        sheet.ensure_cell(row, 2).value = "3".into();
    }
    let sheets = [sheet];
    let slide = read_series_error_bars(&series, &theme, "y", "y", true).unwrap();
    assert_eq!(slide.endpoints(10., 0, &sheets, None), Some([8., 13.]));
    assert_eq!(slide.endpoints(10., 1, &sheets, None), Some([10., 13.]));
    let workbook = read_series_error_bars(&series, &theme, "y", "y", false).unwrap();
    assert_eq!(workbook.endpoints(10., 0, &sheets, None), Some([6., 13.]));
}

fn read_chart_box_paint(
    node: &Element,
    theme: &BTreeMap<String, [u8; 3]>,
    drawing_theme: Option<&Element>,
) -> ChartPlotPaint {
    let properties = node.child("spPr");
    ChartPlotPaint {
        fill: properties.and_then(|properties| pie_fill(properties, theme)),
        gradient: properties
            .and_then(|properties| properties.child("gradFill"))
            .and_then(|gradient| super::pptx::sheet_shape_gradient(gradient, drawing_theme)),
        line: read_axis_line(node, theme),
        shadow: None,
    }
}

fn read_chart_box_shadow(node: &Element, theme: &BTreeMap<String, [u8; 3]>) -> Option<ShapeShadow> {
    let effects = node.child("spPr")?.child("effectLst")?;
    super::shapes::outer_shadow(Some((effects, None)), theme)
}

fn saved_gridline(axis: &Element, name: &str) -> Option<Element> {
    let styles = axis
        .child_ns("extLst", C)?
        .elements()
        .find(|ext| {
            ext.local() == "ext"
                && ext.namespace_uri() == Some(C)
                && ext.attr("uri") == Some(HIDDEN_GRIDLINES_URI)
        })?
        .child_ns("gridlines", HIDDEN_GRIDLINES_URI)?;
    let xml = styles.child_ns(name, HIDDEN_GRIDLINES_URI)?.text();
    let saved = super::xml::parse(xml.as_bytes()).ok()?;
    (saved.local() == name && saved.namespace_uri() == Some(C)).then_some(saved)
}

fn ensure_axis_child<'a>(axis: &'a mut Element, name: &str) -> &'a mut Element {
    let order = [
        "axId",
        "scaling",
        "delete",
        "axPos",
        "majorGridlines",
        "minorGridlines",
        "title",
        "numFmt",
        "majorTickMark",
        "minorTickMark",
        "tickLblPos",
        "spPr",
        "txPr",
        "crossAx",
        "crosses",
        "crossesAt",
        "crossBetween",
        "majorUnit",
        "minorUnit",
        "dispUnits",
        "extLst",
    ];
    if axis.child_ns(name, C).is_none() {
        let rank = order.iter().position(|n| *n == name).unwrap();
        let index = axis
            .children
            .iter()
            .position(|node| {
                let Node::Element(element) = node else {
                    return false;
                };
                element.namespace_uri() == Some(C)
                    && order
                        .iter()
                        .position(|n| *n == element.local())
                        .is_some_and(|r| r > rank)
            })
            .unwrap_or(axis.children.len());
        axis.children
            .insert(index, Node::Element(axis.new_child(name)));
    }
    axis.child_ns_mut(name, C).unwrap()
}

fn write_axis_label_settings(axis: &mut Element, (visible, position): (bool, AxisLabelPosition)) {
    if let Some(list) = axis.child_ns_mut("extLst", C) {
        list.children.retain(|n| !matches!(n, Node::Element(e) if e.local() == "ext" && e.namespace_uri() == Some(C) && e.attr("uri") == Some(AXIS_LABEL_POSITION_URI)));
    }
    if !visible && position != AxisLabelPosition::NextTo {
        let list = ensure_axis_child(axis, "extLst");
        let mut ext = list.new_child("ext").with("uri", AXIS_LABEL_POSITION_URI);
        ext.push(
            Element::new("wxele:labelPosition")
                .with("xmlns:wxele", "urn:wxele:chart:1")
                .with("val", position.xml()),
        );
        list.push(ext);
    }
    let label = ensure_axis_child(axis, "tickLblPos");
    if !visible {
        label.set("val", "none");
    } else {
        label.set("val", position.xml());
    }
}

fn write_axis_line(axis: &mut Element, style: Option<&ChartGridline>, edits: [bool; 3]) {
    let [color, width, dash] = edits;
    if (color || width || dash)
        && let Some(style) = style
    {
        let properties = ensure_axis_child(axis, "spPr");
        if properties.child("ln").is_none() {
            let index = properties.children.iter().position(|node| matches!(node, Node::Element(e)
                    if matches!(e.local(), "effectLst" | "effectDag" | "scene3d" | "sp3d" | "extLst")
                )).unwrap_or(properties.children.len());
            properties
                .children
                .insert(index, Node::Element(new_drawingml_line()));
        }
        let line = properties.child_mut("ln").unwrap();
        if color {
            replace_paint(line, style.color, false);
        }
        update_line_outline(line, &style.outline, width, dash);
    }
}

fn write_axis_visibility(axis: &mut Element, hidden: bool) {
    if hidden != chart_axis_hidden(axis) {
        ensure_axis_child(axis, "delete").set("val", if hidden { "1" } else { "0" });
    }
}

fn update_axis_display(
    axis: &mut Element,
    display: &ChartAxisDisplay,
    labels_only: bool,
) -> Result<()> {
    write_axis_visibility(axis, display.axis_hidden);
    write_axis_label_settings(axis, (display.labels, display.position));
    for (name, mark) in ["majorTickMark", "minorTickMark"]
        .into_iter()
        .zip(display.tick_marks)
    {
        if let Some(mark) = mark {
            ensure_axis_child(axis, name).set("val", mark.xml());
        }
    }
    if labels_only {
        return Ok(());
    }
    update_numeric_gridlines(
        axis,
        [display.gridlines, display.minor_gridlines],
        &display.gridline_styles,
    );
    if let Some(unit) = &display.minor_unit {
        ensure_axis_child(axis, "minorUnit").set("val", unit);
    } else {
        axis.remove_ns("minorUnit", C);
    }
    write_axis_number_format(axis, &display.number_format, display.source_linked);
    Ok(())
}

fn write_axis_number_format(axis: &mut Element, code: &str, linked: bool) {
    let format = ensure_axis_child(axis, "numFmt");
    format.set("formatCode", &encode_xstring_attribute(code));
    format.set("sourceLinked", if linked { "1" } else { "0" });
}

fn write_axis_display_unit(
    axis: &mut Element,
    display: &ChartAxisDisplay,
    edited: bool,
    text_edited: bool,
) {
    if axis.local() != "valAx" || (!edited && axis.child_ns("dispUnits", C).is_some()) {
        return;
    }
    if let Some(unit) = &display.display_unit
        && (display.display_divisor() != 1. || unit.parse::<f64>() == Ok(1.))
    {
        let name = if unit.parse::<f64>().is_ok() {
            "custUnit"
        } else {
            "builtInUnit"
        };
        let units = ensure_axis_child(axis, "dispUnits");
        units.remove_ns("custUnit", C);
        units.remove_ns("builtInUnit", C);
        units
            .children
            .insert(0, Node::Element(units.new_child(name).with("val", unit)));
        if let Some(source) = &display.display_unit_label {
            let existing = units
                .child_ns("dispUnitsLbl", C)
                .cloned()
                .or_else(|| hidden_display_unit_label(units));
            let fresh = existing.is_none();
            let mut label = existing.unwrap_or_else(|| {
                let mut label = units.new_child("dispUnitsLbl");
                write_chart_text_position(&mut label, source.position, &[]);
                write_new_chart_title_style(&mut label, source.style.as_ref());
                label
            });
            if text_edited {
                if let Some(reference) = &source.reference {
                    replace_linked_title(&mut label, reference, &source.text);
                    if let Some(layout) = label.children.iter().position(|node| {
                        matches!(
                            node, Node::Element(element) if element.local() == "layout"
                        )
                    }) {
                        let tx = label.children.remove(0);
                        label.children.insert(layout, tx);
                    }
                } else if source.text.is_empty() {
                    label.remove("tx");
                } else if fresh
                    && let Some(tx) = new_chart_rich_text(&label, &source.text, &source.runs)
                {
                    insert_pie_point_text(&mut label, tx);
                } else if !replace_title_runs(&mut label, &source.text, &source.runs) {
                    if label.child("tx").is_none() {
                        let index = label
                            .children
                            .iter()
                            .position(|node| {
                                matches!(node,
                            Node::Element(element) if element.local() == "layout")
                            })
                            .map_or(0, |index| index + 1);
                        label
                            .children
                            .insert(index, Node::Element(label.new_child("tx")));
                    }
                    let prefix = chart_title_prefix(&label);
                    replace_chart_title_text(&mut label, &source.text, prefix);
                }
            }
            units.remove_ns("dispUnitsLbl", C);
            if let Some(list) = units.child_ns_mut("extLst", C) {
                list.children.retain(|node| {
                    !matches!(node, Node::Element(ext)
                    if ext.local() == "ext" && ext.namespace_uri() == Some(C)
                        && ext.attr("uri") == Some(HIDDEN_DISPLAY_UNIT_LABEL_URI))
                });
                if list.children.is_empty() {
                    units.remove_ns("extLst", C);
                }
            }
            if display.display_unit_label_hidden {
                if units.child_ns("extLst", C).is_none() {
                    units.push(units.new_child("extLst"));
                }
                let list = units.child_ns_mut("extLst", C).unwrap();
                let mut extension = list
                    .new_child("ext")
                    .with("uri", HIDDEN_DISPLAY_UNIT_LABEL_URI);
                let mut stored = Element::new("wxunit:label")
                    .with("xmlns:wxunit", HIDDEN_DISPLAY_UNIT_LABEL_URI);
                stored.children.push(Node::Text(
                    String::from_utf8(label.bytes()).expect("XML serializer emits UTF-8"),
                ));
                extension.push(stored);
                list.push(extension);
            } else {
                units.children.insert(1, Node::Element(label));
            }
        }
    } else if edited {
        axis.remove_ns("dispUnits", C);
    }
}

fn hidden_display_unit_label(units: &Element) -> Option<Element> {
    let stored = units
        .child_ns("extLst", C)?
        .elements()
        .find(|extension| {
            extension.local() == "ext"
                && extension.namespace_uri() == Some(C)
                && extension.attr("uri") == Some(HIDDEN_DISPLAY_UNIT_LABEL_URI)
        })?
        .child_ns("label", HIDDEN_DISPLAY_UNIT_LABEL_URI)?;
    decode_hidden_display_unit_label(stored)
}

fn decode_hidden_display_unit_label(stored: &Element) -> Option<Element> {
    let label = super::xml::parse(stored.text().as_bytes()).ok()?;
    (label.local() == "dispUnitsLbl" && label.namespace_uri() == Some(C)).then_some(label)
}

pub(super) fn edit_hidden_display_unit_label(
    stored: &mut Element,
    edit: impl FnOnce(&mut Element) -> Result<()>,
) -> Result<()> {
    if stored.local() != "label" || stored.namespace_uri() != Some(HIDDEN_DISPLAY_UNIT_LABEL_URI) {
        return Ok(());
    }
    if let Some(mut label) = decode_hidden_display_unit_label(stored) {
        edit(&mut label)?;
        let xml = String::from_utf8(label.bytes()).expect("XML serializer emits UTF-8");
        if stored.text() != xml {
            stored.children = vec![Node::Text(xml)];
        }
    }
    Ok(())
}

#[test]
fn display_unit_label_reads_rich_text_and_position() {
    let mut axis = super::xml::parse(br#"
        <c:valAx xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"
                 xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:other="urn:other">
          <other:dispUnits marker="axis"/>
          <c:dispUnits><other:custUnit val="3"/><other:dispUnitsLbl marker="label"/><other:extLst marker="ext"/>
            <c:builtInUnit val="millions"/><c:dispUnitsLbl>
            <c:layout><c:manualLayout><c:xMode val="edge"/><c:x val="0.2"/></c:manualLayout></c:layout>
            <c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr b="1"/><a:t>USD</a:t></a:r></a:p></c:rich></c:tx>
          </c:dispUnitsLbl></c:dispUnits>
        </c:valAx>"#).unwrap();
    let label = read_display_unit_label(&axis, None, &BTreeMap::new(), false).unwrap();
    assert_eq!(label.text, "USD");
    assert_eq!(label.runs[0].style.bold, Some(true));
    assert_eq!(
        label.position[0],
        Some(ChartTitleCoordinate {
            edge: true,
            millionths: 200_000
        })
    );
    let original = axis
        .child_ns("dispUnits", C)
        .unwrap()
        .child_ns("dispUnitsLbl", C)
        .unwrap()
        .bytes();
    let mut display = read_numeric_axis_display(&axis, &BTreeMap::new());
    assert_eq!(display.display_unit.as_deref(), Some("millions"));
    display.display_unit_label = Some(label);
    display.display_unit_label_hidden = true;
    write_axis_display_unit(&mut axis, &display, true, false);
    let mut axis = super::xml::parse(&axis.bytes()).unwrap();
    assert!(
        axis.child_ns("dispUnits", C)
            .unwrap()
            .child_ns("dispUnitsLbl", C)
            .is_none()
    );
    let mut reloaded = read_numeric_axis_display(&axis, &BTreeMap::new());
    assert!(reloaded.display_unit_label_hidden);
    reloaded.display_unit_label = read_display_unit_label(&axis, None, &BTreeMap::new(), false);
    assert_eq!(reloaded.display_unit_label, display.display_unit_label);
    reloaded.display_unit_label_hidden = false;
    reloaded.display_unit = Some("thousands".into());
    write_axis_display_unit(&mut axis, &reloaded, true, false);
    let units = axis.child_ns("dispUnits", C).unwrap();
    assert_eq!(units.child_ns("dispUnitsLbl", C).unwrap().bytes(), original);
    assert_eq!(
        units.child_ns("builtInUnit", C).unwrap().attr("val"),
        Some("thousands")
    );
    assert_eq!(
        units.child_ns("custUnit", "urn:other").unwrap().attr("val"),
        Some("3")
    );
    for (name, marker) in [("dispUnitsLbl", "label"), ("extLst", "ext")] {
        assert_eq!(
            units.child_ns(name, "urn:other").unwrap().attr("marker"),
            Some(marker)
        );
    }
    assert_eq!(
        axis.child_ns("dispUnits", "urn:other")
            .unwrap()
            .attr("marker"),
        Some("axis")
    );
    assert!(hidden_display_unit_label(units).is_none());
}

#[test]
fn display_units_roundtrip_and_keep_the_original_label() {
    let theme = BTreeMap::new();
    for (element, value, divisor) in [
        ("builtInUnit", "millions", 1e6),
        ("builtInUnit", "trillions", 1e12),
        ("custUnit", "2.5e2", 250.),
    ] {
        let mut axis = super::xml::parse(
            format!(
                r#"<c:valAx xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart">
                <c:dispUnits><c:{element} val="{value}"/><c:dispUnitsLbl/></c:dispUnits>
            </c:valAx>"#
            )
            .as_bytes(),
        )
        .unwrap();
        let display = read_numeric_axis_display(&axis, &theme);
        assert_eq!(display.display_divisor(), divisor);
        write_axis_display_unit(&mut axis, &display, false, false);
        assert!(
            axis.child("dispUnits")
                .unwrap()
                .child("dispUnitsLbl")
                .is_some()
        );
        axis.remove("dispUnits");
        write_axis_display_unit(&mut axis, &display, false, false);
        assert_eq!(
            axis.child("dispUnits")
                .unwrap()
                .child(element)
                .unwrap()
                .attr("val"),
            Some(value),
        );
    }
}

#[test]
fn gridline_visibility_preserves_styles_and_extension_elements() {
    let mut axis = super::xml::parse(
        format!(r#"<c:valAx xmlns:c="{C}" xmlns:other="urn:other"><other:majorGridlines marker="keep"/><c:majorGridlines marker="style"/><other:minorGridlines marker="keep"/><other:extLst marker="keep"/></c:valAx>"#).as_bytes(),
    ).unwrap();
    assert_eq!(read_scatter_x_axis(Some(&axis)).gridlines, [true, false]);
    update_numeric_gridlines(&mut axis, [false, true], &[None, None]);
    let mut axis = super::xml::parse(&axis.bytes()).unwrap();
    assert_eq!(read_scatter_x_axis(Some(&axis)).gridlines, [false, true]);
    update_numeric_gridlines(&mut axis, [true, false], &[None, None]);
    let axis = super::xml::parse(&axis.bytes()).unwrap();
    assert_eq!(read_scatter_x_axis(Some(&axis)).gridlines, [true, false]);
    assert_eq!(
        axis.child_ns("majorGridlines", C).unwrap().attr("marker"),
        Some("style")
    );
    for name in ["majorGridlines", "minorGridlines", "extLst"] {
        assert_eq!(
            axis.child_ns(name, "urn:other").unwrap().attr("marker"),
            Some("keep")
        );
    }
}

fn update_numeric_gridlines(
    axis: &mut Element,
    visibility: [bool; 2],
    styles: &[Option<ChartGridline>; 2],
) {
    let mut hidden = Vec::new();
    for ((name, visible), style) in ["majorGridlines", "minorGridlines"]
        .into_iter()
        .zip(visibility)
        .zip(styles)
    {
        let saved = saved_gridline(axis, name);
        if !visible {
            if let Some(gridline) = axis
                .child_ns(name, C)
                .filter(|node| !node.children.is_empty() || !node.attrs.is_empty())
                .cloned()
                .or(saved)
            {
                hidden.push(gridline);
            }
            axis.remove_ns(name, C);
            continue;
        }
        let restore = axis.child_ns(name, C).is_none();
        let gridlines = ensure_axis_child(axis, name);
        if restore && let Some(saved) = saved {
            *gridlines = saved;
        }
        if let Some(style) = style
            && gridlines.child("spPr").is_none()
        {
            let mut properties = gridlines.new_child("spPr");
            let mut line = Element::new("a:ln").with(
                "xmlns:a",
                "http://schemas.openxmlformats.org/drawingml/2006/main",
            );
            if let Some(width) = style.outline.width_emu {
                line.set("w", &width.to_string());
            }
            if let Some(color) = style.color {
                line.push(marker_paint(color));
            }
            if let Some(dash) = marker_dash_element(&style.outline) {
                line.push(dash);
            }
            properties.push(line);
            gridlines.push(properties);
        }
    }
    if !hidden.is_empty() {
        ensure_axis_child(axis, "extLst");
    }
    if let Some(list) = axis.child_ns_mut("extLst", C) {
        list.children.retain(|node| {
            !matches!(node,
            Node::Element(ext) if ext.local() == "ext" && ext.namespace_uri() == Some(C)
                && ext.attr("uri") == Some(HIDDEN_GRIDLINES_URI))
        });
        if !hidden.is_empty() {
            let mut ext = list.new_child("ext").with("uri", HIDDEN_GRIDLINES_URI);
            let mut styles =
                Element::new("wxgrid:gridlines").with("xmlns:wxgrid", HIDDEN_GRIDLINES_URI);
            for gridline in hidden {
                let xml = String::from_utf8(gridline.bytes()).expect("XML serializer emits UTF-8");
                styles.push(styles.value_child(gridline.local(), &xml));
            }
            ext.push(styles);
            list.push(ext);
        }
    }
}
fn update_axes(
    xml: &mut Element,
    chart: &Chart,
    write_scale: bool,
    write_display: bool,
    fresh: bool,
) -> Result<()> {
    if matches!(chart.kind.as_str(), "円" | "ドーナツ") {
        return Ok(());
    }
    if write_scale {
        chart.scale.validate()?;
        chart
            .category_crossing
            .validate(chart.scale.log_base.is_some())?;
    }
    let plot = xml
        .child_mut("chart")
        .and_then(|c| c.child_mut("plotArea"))
        .ok_or("グラフの軸領域がありません")?;
    let group_name = match chart.kind.as_str() {
        "折れ線" => "lineChart",
        "面" => "areaChart",
        "散布図" => "scatterChart",
        "バブル" => "bubbleChart",
        "レーダー" => "radarChart",
        _ => "barChart",
    };
    let group = plot.child(group_name).ok_or("グラフの系列がありません")?;
    let mut selected = vec![];
    for (value, reversed) in [
        (false, chart.axes.category_reversed),
        (true, chart.axes.value_reversed),
    ] {
        let axis = chart_axis(Some(plot), group, value).ok_or("編集するグラフ軸がありません")?;
        let index = plot.elements().position(|e| std::ptr::eq(e, axis)).unwrap();
        selected.push((index, reversed, value));
    }
    for (index, reversed, value) in selected {
        let axis = plot.elements_mut().nth(index).unwrap();
        if let Some(display) = if value {
            Some(&chart.axis_display)
        } else {
            chart.scatter_x_display.as_ref()
        } {
            write_axis_display_unit(
                axis,
                display,
                chart.edits.axis_display_units[usize::from(value)],
                fresh || chart.edits.axis_display_unit_text[usize::from(value)],
            );
        }
        if value && write_display {
            update_axis_display(axis, &chart.axis_display, false)?;
        } else if value && chart.edits.axis_number_format {
            write_axis_number_format(
                axis,
                &chart.axis_display.number_format,
                chart.axis_display.source_linked,
            );
        }
        if value {
            write_axis_line(
                axis,
                chart.axis_display.axis_line.as_ref(),
                if fresh {
                    [true; 3]
                } else {
                    chart.edits.scatter_y_line
                },
            );
        }
        if !fresh && !chart.edits.axes && !write_scale {
            continue;
        }
        let scaling = ensure_axis_child(axis, "scaling");
        if value && write_scale {
            write_axis_scale(scaling, &chart.scale);
        }
        write_axis_orientation(scaling, reversed);
    }
    Ok(())
}
#[test]
fn editing_numeric_axis_scale_preserves_foreign_scaling_and_orientation() {
    let mut xml = super::xml::parse(
        format!(
            r#"
        <c:chartSpace xmlns:c="{C}" xmlns:other="urn:other"><c:chart><c:plotArea>
          <c:barChart><c:axId val="1"/><c:axId val="2"/></c:barChart>
          <c:catAx><c:axId val="1"/></c:catAx>
          <c:valAx><c:axId val="2"/><other:scaling marker="keep"/>
            <c:scaling><other:orientation val="minMax"/><c:min val=" 1 "/></c:scaling>
          </c:valAx>
        </c:plotArea></c:chart></c:chartSpace>"#
        )
        .as_bytes(),
    )
    .unwrap();
    let mut chart: Chart =
        serde_json::from_value(serde_json::json!({"kind":"棒","title":"軸","range":"A1:B3"}))
            .unwrap();
    chart.scale = ChartScale {
        minimum: Some(1.),
        maximum: Some(100.),
        log_base: Some(10.),
    };
    chart.axes.value_reversed = true;
    update_axes(&mut xml, &chart, true, false, false).unwrap();
    let saved = super::xml::parse(&xml.bytes()).unwrap();
    let axis = saved
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child_ns("valAx", C)
        .unwrap();
    assert_eq!(read_value_axis_scale(Some(axis)), chart.scale);
    assert!(read_axis_reversed(Some(axis)));
    assert_eq!(
        axis.child_ns("scaling", "urn:other")
            .unwrap()
            .attr("marker"),
        Some("keep")
    );
    let scaling = axis.child_ns("scaling", C).unwrap();
    assert_eq!(
        scaling
            .child_ns("orientation", "urn:other")
            .unwrap()
            .attr("val"),
        Some("minMax")
    );
}

fn write_axis_orientation(scaling: &mut Element, reversed: bool) {
    let value = if reversed { "maxMin" } else { "minMax" };
    if let Some(node) = scaling.child_ns_mut("orientation", C) {
        node.set("val", value);
    } else {
        let index = scaling.children.iter().position(|node| matches!(node, Node::Element(element) if element.local() == "logBase" && element.namespace_uri() == Some(C))).map_or(0, |index| index + 1);
        scaling.children.insert(
            index,
            Node::Element(scaling.new_child("orientation").with("val", value)),
        );
    }
}

fn write_axis_scale(scaling: &mut Element, scale: &ChartScale) {
    if let Some(base) = scale.log_base {
        if let Some(node) = scaling.child_ns_mut("logBase", C) {
            node.set("val", &base.to_string());
        } else {
            scaling.children.insert(
                0,
                Node::Element(scaling.new_child("logBase").with("val", &base.to_string())),
            );
        }
    } else {
        scaling.remove_ns("logBase", C);
    }
    for (name, number) in [("max", scale.maximum), ("min", scale.minimum)] {
        if let Some(number) = number {
            if let Some(node) = scaling.child_ns_mut(name, C) {
                node.set("val", &number.to_string());
            } else {
                let index = scaling.children.iter().position(|n| matches!(n,Node::Element(e) if e.local()=="extLst" || (name=="max" && e.local()=="min"))).unwrap_or(scaling.children.len());
                scaling.children.insert(
                    index,
                    Node::Element(scaling.new_child(name).with("val", &number.to_string())),
                );
            }
        } else {
            scaling.remove_ns(name, C);
        }
    }
}

pub(super) fn read_anchor(e: &Element, sheet: &Sheet) -> Option<DrawingAnchor> {
    const XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
    if e.namespace_uri() != Some(XDR) {
        return None;
    }
    let points = |value: &str| {
        let value = (value.trim().parse::<f64>().ok()? / f64::from(EMU_PER_POINT)) as f32;
        value.is_finite().then_some(value)
    };
    let marker = |name: &str| -> Option<AnchorPoint> {
        let m = e.child_ns(name, XDR)?;
        Some(AnchorPoint {
            row: m
                .child_ns("row", XDR)?
                .text()
                .trim()
                .parse::<u32>()
                .ok()?
                .checked_add(1)?,
            column: m
                .child_ns("col", XDR)?
                .text()
                .trim()
                .parse::<u32>()
                .ok()?
                .checked_add(1)?,
            x_offset: points(&m.child_ns("colOff", XDR)?.text())?,
            y_offset: points(&m.child_ns("rowOff", XDR)?.text())?,
        })
    };
    let size = || -> Option<(f32, f32)> {
        let ext = e.child_ns("ext", XDR)?;
        Some((points(ext.attr("cx")?)?, points(ext.attr("cy")?)?))
    };
    match e.local() {
        "twoCellAnchor" => {
            let from = marker("from")?;
            let anchor = DrawingAnchor::TwoCell {
                from,
                to: marker("to")?,
            };
            match e.attr("editAs").map(str::trim).unwrap_or("twoCell") {
                "twoCell" => Some(anchor),
                "oneCell" => {
                    let [_, _, width, height] = anchor.bounds(sheet)?;
                    Some(DrawingAnchor::OneCell {
                        from,
                        width,
                        height,
                    })
                }
                "absolute" => {
                    let [x, y, width, height] = anchor.bounds(sheet)?;
                    Some(DrawingAnchor::Absolute {
                        x,
                        y,
                        width,
                        height,
                    })
                }
                _ => None,
            }
        }
        "oneCellAnchor" => {
            let (width, height) = size()?;
            Some(DrawingAnchor::OneCell {
                from: marker("from")?,
                width,
                height,
            })
        }
        "absoluteAnchor" => {
            let p = e.child_ns("pos", XDR)?;
            let (width, height) = size()?;
            Some(DrawingAnchor::Absolute {
                x: points(p.attr("x")?)?,
                y: points(p.attr("y")?)?,
                width,
                height,
            })
        }
        _ => None,
    }
}
#[test]
fn drawing_anchor_converts_large_emu_coordinates_before_rounding() {
    let anchor = super::xml::parse(
        br#"<xdr:absoluteAnchor xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"><xdr:pos x="16777221" y="-16777221"/><xdr:ext cx="16777221" cy="635000"/></xdr:absoluteAnchor>"#,
    )
    .unwrap();
    let points = (16_777_221_f64 / 12_700.) as f32;
    assert_eq!(
        read_anchor(&anchor, &Sheet::new("データ")),
        Some(DrawingAnchor::Absolute {
            x: points,
            y: -points,
            width: points,
            height: 50.,
        })
    );
}

#[test]
fn drawing_anchor_ignores_foreign_position_and_size_elements() {
    let mut anchor = crate::formats::xml_for_structural_edit(r#"<d:oneCellAnchor xmlns:d="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:x="urn:wxele:test">
      <x:from/><d:from><x:row>9</x:row><d:row>1</d:row><d:col>2</d:col><d:colOff>12700</d:colOff><d:rowOff>25400</d:rowOff></d:from>
      <x:ext cx="12700" cy="12700"/><d:ext cx="1270000" cy="635000"/>
    </d:oneCellAnchor>"#).unwrap();
    assert_eq!(
        read_anchor(&anchor, &Sheet::new("データ")),
        Some(DrawingAnchor::OneCell {
            from: AnchorPoint {
                row: 2,
                column: 3,
                x_offset: 1.,
                y_offset: 2.
            },
            width: 100.,
            height: 50.,
        })
    );
    let updated = DrawingAnchor::Absolute {
        x: 10.,
        y: 20.,
        width: 80.,
        height: 40.,
    };
    replace_drawing_anchor_geometry(&mut anchor, &updated);
    let saved = super::xml::parse(&anchor.bytes()).unwrap();
    assert_eq!(saved.name, "d:absoluteAnchor");
    assert!(saved.child_ns("from", "urn:wxele:test").is_some());
    assert!(saved.child_ns("ext", "urn:wxele:test").is_some());
    assert_eq!(read_anchor(&saved, &Sheet::new("データ")), Some(updated));
}

pub(super) fn drawing_skips_print(anchor: &Element) -> bool {
    let client_data = if anchor.namespace_uri().is_some() {
        anchor.child_in_vocabulary("clientData")
    } else {
        anchor.child("clientData")
    };
    matches!(
        client_data
            .and_then(|data| data.attr("fPrintsWithSheet"))
            .map(str::trim),
        Some("0" | "false")
    )
}

pub(super) fn set_drawing_skip_print(anchor: &mut Element, skip_print: bool) {
    if drawing_skips_print(anchor) == skip_print {
        return;
    }
    let data = if anchor.namespace_uri().is_some() {
        anchor.child_in_vocabulary_mut("clientData")
    } else {
        anchor.child_mut("clientData")
    };
    let value = if skip_print { "0" } else { "1" };
    if let Some(data) = data {
        data.set("fPrintsWithSheet", value);
    } else {
        anchor.push(
            anchor
                .new_child("clientData")
                .with("fPrintsWithSheet", value),
        );
    }
}

fn emu(points: f32) -> String {
    ((f64::from(points) * f64::from(EMU_PER_POINT)).round() as i64).to_string()
}

pub(super) fn anchor_xml(anchor: &DrawingAnchor, object: Element) -> Element {
    fn marker(name: &str, p: &AnchorPoint) -> Element {
        let mut e = Element::new(name);
        for (k, v) in [
            ("xdr:col", p.column.saturating_sub(1).to_string()),
            ("xdr:colOff", emu(p.x_offset)),
            ("xdr:row", p.row.saturating_sub(1).to_string()),
            ("xdr:rowOff", emu(p.y_offset)),
        ] {
            e.push(Element::value(k, &v));
        }
        e
    }
    let mut e = match anchor {
        DrawingAnchor::TwoCell { from, to } => {
            let mut e = Element::new("xdr:twoCellAnchor");
            e.push(marker("xdr:from", from));
            e.push(marker("xdr:to", to));
            e
        }
        DrawingAnchor::OneCell {
            from,
            width,
            height,
        } => {
            let mut e = Element::new("xdr:oneCellAnchor");
            e.push(marker("xdr:from", from));
            e.push(
                Element::new("xdr:ext")
                    .with("cx", &emu(*width))
                    .with("cy", &emu(*height)),
            );
            e
        }
        DrawingAnchor::Absolute {
            x,
            y,
            width,
            height,
        } => {
            let mut e = Element::new("xdr:absoluteAnchor");
            e.push(
                Element::new("xdr:pos")
                    .with("x", &emu(*x))
                    .with("y", &emu(*y)),
            );
            e.push(
                Element::new("xdr:ext")
                    .with("cx", &emu(*width))
                    .with("cy", &emu(*height)),
            );
            e
        }
    };
    e.push(object);
    e.push(Element::new("xdr:clientData"));
    e
}
pub(super) fn replace_drawing_anchor_geometry(node: &mut Element, placement: &DrawingAnchor) {
    const GEOMETRY: [&str; 4] = ["from", "to", "pos", "ext"];
    let positions = anchor_xml(placement, Element::new("placeholder"));
    if let Some(namespace) = node.namespace_uri().map(str::to_owned) {
        for name in GEOMETRY {
            node.remove_ns(name, &namespace);
        }
    }
    node.name = node.new_child(positions.local()).name;
    node.remove_attribute("editAs");
    for position in positions
        .children
        .into_iter()
        .rev()
        .filter_map(|child| match child {
            Node::Element(element) if GEOMETRY.contains(&element.local()) => Some(element),
            _ => None,
        })
    {
        let mut updated = node.new_child(position.local());
        updated.attrs.clone_from(&position.attrs);
        for marker in position.elements() {
            updated.push(updated.value_child(marker.local(), &marker.text()));
        }
        node.children.insert(0, Node::Element(updated));
    }
}

pub(crate) fn relpath(part: &str) -> String {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    format!("{dir}/_rels/{file}.rels")
}
fn relationships() -> Element {
    Element::new("Relationships").with(
        "xmlns",
        "http://schemas.openxmlformats.org/package/2006/relationships",
    )
}

fn inherit_namespace_declarations(element: &mut Element, ancestor: &Element) {
    for (name, uri) in &ancestor.attrs {
        if (name == "xmlns" || name.starts_with("xmlns:")) && element.attr(name).is_none() {
            element.set(name, uri);
        }
    }
}

fn copy_frame_relationships(
    frame: &mut Element,
    source_part: &str,
    source_rels: &Element,
    destination_rels: &mut Element,
) -> Result<()> {
    fn copy(
        element: &mut Element,
        source_part: &str,
        source_rels: &Element,
        destination_rels: &mut Element,
        copied: &mut BTreeMap<String, String>,
    ) -> Result<()> {
        for reference in element.attribute_values_mut(R) {
            if let Some(id) = copied.get(reference) {
                reference.clone_from(id);
                continue;
            }
            let mut matches = source_rels.elements().filter(|rel| {
                rel.local() == "Relationship" && rel.attr("Id") == Some(reference.as_str())
            });
            let mut rel = matches
                .next()
                .ok_or("描画のリンク参照がありません")?
                .clone();
            if matches.next().is_some() {
                return Err("描画のリンク参照が重複しています".into());
            }
            inherit_namespace_declarations(&mut rel, source_rels);
            let target = rel.attr("Target").ok_or("描画のリンク先がありません")?;
            if rel.attr("TargetMode") != Some("External") {
                rel.set(
                    "Target",
                    &format!("/{}", resolve_part(source_part, target)?),
                );
            }
            let available = |id: &str| {
                !destination_rels
                    .elements()
                    .any(|rel| rel.attr("Id") == Some(id))
            };
            let id = if available(reference) {
                reference.clone()
            } else {
                (1..)
                    .map(|index| format!("rId{index}"))
                    .find(|id| available(id))
                    .unwrap()
            };
            rel.set("Id", &id);
            destination_rels.push(rel);
            copied.insert(std::mem::replace(reference, id.clone()), id);
        }
        for child in element.elements_mut() {
            copy(child, source_part, source_rels, destination_rels, copied)?;
        }
        Ok(())
    }
    copy(
        frame,
        source_part,
        source_rels,
        destination_rels,
        &mut BTreeMap::new(),
    )
}

fn take_chart_frame(parent: &mut Element, id: &str) -> Option<Element> {
    let index = parent.children.iter().position(|node| {
        let Node::Element(child) = node else {
            return false;
        };
        if !matches!(child.local(), "graphicFrame" | "grpSp") {
            return false;
        }
        let mut refs = Vec::new();
        child.all("chart", &mut refs);
        refs.iter().any(|chart| chart.attr("r:id") == Some(id))
    })?;
    let Node::Element(child) = &mut parent.children[index] else {
        unreachable!()
    };
    let mut frame = if child.local() == "graphicFrame" {
        let Node::Element(frame) = parent.children.remove(index) else {
            unreachable!()
        };
        frame
    } else {
        let frame = take_chart_frame(child, id)?;
        if child
            .elements()
            .all(|e| matches!(e.local(), "nvGrpSpPr" | "grpSpPr"))
        {
            parent.children.remove(index);
        }
        frame
    };
    inherit_namespace_declarations(&mut frame, parent);
    Some(frame)
}

pub(crate) fn move_chart_to_sheet(
    doc: &Document,
    sheet_index: usize,
    chart_target: (usize, bool),
) -> Result<Document> {
    let staged = super::materialize_sheet_edit(doc)?;
    let Content::Sheets(sheets) = &staged.content else {
        return Err("表計算のグラフを選択してください".into());
    };
    let sheet = sheets.get(sheet_index).ok_or("シートがありません")?;
    let chart = sheet
        .chart_for_print(chart_target)
        .ok_or("グラフがありません")?;
    if sheet.chart_sheet_print.is_some() {
        return Err("すでに専用グラフシートにあります".into());
    }
    let worksheet = sheet
        .source_part
        .as_deref()
        .ok_or("シートの保存先がありません")?;
    let chart_part = chart
        .source_part
        .as_deref()
        .ok_or("グラフの保存先がありません")?;
    let (chart_index, grouped) = chart_target;
    if chart.hidden {
        return Err("非表示のグラフは専用グラフシートへ移動できません".into());
    }
    let [_, _, width, height] = if grouped {
        let member = &sheet.grouped_charts[chart_index];
        member
            .bounds(sheet)
            .map(|bounds| crate::layout::grouped_chart_frame_bounds(member, bounds))
    } else {
        chart.placement(sheet, chart_index).bounds(sheet)
    }
    .filter(|[_, _, width, height]| {
        width.is_finite() && height.is_finite() && *width > 0. && *height > 0.
    })
    .ok_or("グラフの配置が不正です")?;
    let mut package = staged
        .package
        .as_deref()
        .ok_or("ブックのパッケージがありません")?
        .clone();
    let mut book = package.get("xl/workbook.xml")?;
    if super::xlsx::workbook_structure_locked(&book) {
        return Err("ブックの構成が保護されています".into());
    }
    let worksheet_xml = package.get(worksheet)?;
    let drawing_id = worksheet_xml
        .child_in_vocabulary("drawing")
        .and_then(|e| e.attr("r:id"))
        .ok_or("描画の参照がありません")?;
    let drawing_part = drawing_target(&package, worksheet, drawing_id, "drawing")?;
    let mut drawing = package.get(&drawing_part)?;
    let mut drawing_rels = package.get(&relpath(&drawing_part))?;
    let ids = drawing_rels
        .elements()
        .filter(|rel| {
            rel.attr("Type")
                .is_some_and(|kind| kind.ends_with("/chart"))
                && matches!(rel.attr("TargetMode"), None | Some("Internal"))
                && rel
                    .attr("Target")
                    .and_then(|target| resolve_part(&drawing_part, target).ok())
                    .as_deref()
                    == Some(chart_part)
        })
        .filter_map(|rel| rel.attr("Id"))
        .collect::<BTreeSet<_>>();
    let anchors = drawing
        .children
        .iter()
        .enumerate()
        .flat_map(|(index, node)| {
            let mut refs = Vec::new();
            if let Node::Element(anchor) = node {
                anchor.all("chart", &mut refs);
            }
            refs.into_iter()
                .filter_map(move |e| e.attr("r:id").map(|id| (index, id)))
        })
        .filter(|(_, id)| ids.contains(id))
        .collect::<Vec<_>>();
    let [(index, id)] = anchors.as_slice() else {
        return Err("移動するグラフの描画位置を一意に決められません".into());
    };
    let (index, id) = (*index, (*id).to_owned());
    let Node::Element(anchor) = &mut drawing.children[index] else {
        unreachable!()
    };
    let client = anchor
        .child_in_vocabulary("clientData")
        .cloned()
        .map(|mut client| {
            inherit_namespace_declarations(&mut client, anchor);
            client
        });
    let mut frame = take_chart_frame(anchor, &id).ok_or("グラフの枠がありません")?;
    if grouped {
        let transform = frame.child_mut("xfrm").ok_or("グラフの変換がありません")?;
        for attr in ["rot", "flipH", "flipV"] {
            transform.remove_attribute(attr);
        }
        let offset = transform
            .child_mut("off")
            .ok_or("グラフの位置がありません")?;
        offset.set("x", "0");
        offset.set("y", "0");
        let extent = transform
            .child_mut("ext")
            .ok_or("グラフの寸法がありません")?;
        extent.set("cx", &emu(width));
        extent.set("cy", &emu(height));
    }
    if anchor.child("grpSp").is_none() {
        drawing.children.remove(index);
    }
    let mut chart_relation = relationships();
    copy_frame_relationships(
        &mut frame,
        &drawing_part,
        &drawing_rels,
        &mut chart_relation,
    )?;
    let mut new_anchor = anchor_xml(
        &DrawingAnchor::Absolute {
            x: 0.,
            y: 0.,
            width,
            height,
        },
        frame,
    );
    new_anchor.ensure_namespace(
        "xdr",
        "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing",
    );
    if let Some(client) = client {
        new_anchor.remove("clientData");
        new_anchor.push(client);
    }
    drawing_rels.children.retain(|node| {
        !matches!(node, Node::Element(e)
        if e.attr("Id") == Some(&id))
    });
    let mut new_drawing = drawing.clone();
    new_drawing.children.clear();
    new_drawing.ensure_namespace(
        "xdr",
        "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing",
    );
    new_drawing.push(new_anchor);
    let new_drawing_part =
        super::xlsx_header_images::unique_part(&package, "xl/drawings/wxele-chart-sheet", "xml");
    package.put(&drawing_part, &drawing);
    package.put(&relpath(&drawing_part), &drawing_rels);
    package.put(&new_drawing_part, &new_drawing);
    package.put(&relpath(&new_drawing_part), &chart_relation);
    let empty_drawing = |root: &Element| {
        root.children
            .iter()
            .all(|node| matches!(node, Node::Text(text) if text.trim().is_empty()))
            && root
                .attrs
                .iter()
                .all(|(name, _)| name == "xmlns" || name.starts_with("xmlns:"))
    };
    let simple_reference = worksheet_xml
        .child_ns("drawing", super::xlsx::NS)
        .is_some_and(|node| {
            node.children.is_empty()
                && node.attrs.iter().all(|(name, _)| {
                    matches!(name.as_str(), "r:id" | "xmlns") || name.starts_with("xmlns:")
                })
        });
    if simple_reference && empty_drawing(&drawing) && empty_drawing(&drawing_rels) {
        let mut worksheet_xml = worksheet_xml.clone();
        worksheet_xml.remove_ns("drawing", super::xlsx::NS);
        package.put(worksheet, &worksheet_xml);
        let relations_path = relpath(worksheet);
        let mut worksheet_rels = package.get(&relations_path)?;
        worksheet_rels.children.retain(|node| {
            !matches!(node, Node::Element(relation)
                if relation.attr("Id") == Some(drawing_id))
        });
        if empty_drawing(&worksheet_rels) {
            package.parts.remove(&relations_path);
        } else {
            package.put(&relations_path, &worksheet_rels);
        }
        crate::sheet_delete::prune_parts(&mut package, [drawing_part.clone()], None)?;
    }
    add_type(
        &mut package,
        &format!("/{new_drawing_part}"),
        "application/vnd.openxmlformats-officedocument.drawing+xml",
    )?;

    let part =
        super::xlsx_header_images::unique_part(&package, "xl/chartsheets/wxele-sheet", "xml");
    let mut chart_sheet = Element::new("chartsheet").with(
        "xmlns",
        "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
    );
    chart_sheet.ensure_namespace("r", R);
    let drawing = super::xlsx_header_images::add_relationship(
        &mut package,
        &part,
        &new_drawing_part,
        "drawing",
    )?;
    chart_sheet.push(chart_sheet.new_child("drawing").with("r:id", &drawing));
    copy_chart_print_to_sheet(
        &mut package,
        &part,
        &mut chart_sheet,
        sheet,
        chart,
        &worksheet_xml,
    )?;
    package.put(&part, &chart_sheet);
    add_type(
        &mut package,
        &format!("/{part}"),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.chartsheet+xml",
    )?;
    let id = super::xlsx_header_images::add_relationship(
        &mut package,
        "xl/workbook.xml",
        &part,
        "chartsheet",
    )?;
    let list = book.child_mut("sheets").ok_or("シートの一覧がありません")?;
    let sheet_id = list
        .elements()
        .filter_map(|e| e.attr("sheetId")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or("シート番号の上限を超えています")?;
    let name = (1..)
        .map(|index| format!("グラフ{index}"))
        .find(|name| {
            !sheets
                .iter()
                .any(|sheet| sheet_names_match(&sheet.name, name))
        })
        .unwrap();
    list.push(
        list.new_child("sheet")
            .with("name", &name)
            .with("sheetId", &sheet_id.to_string())
            .with("r:id", &id),
    );
    package.put("xl/workbook.xml", &book);
    let mut updated = super::reload_sheet_edit(&staged, package)?;
    if !matches!(&updated.content, Content::Sheets(sheets) if sheets.last().is_some_and(|sheet|
        sheet.name == name && sheet.chart_sheet_print.is_some() && sheet.charts.len() == 1
            && sheet.charts[0].source_part.as_deref() == Some(chart_part)))
    {
        return Err("移動後のグラフシートを読み込めません".into());
    }
    updated.active_sheet_name = Some(name);
    updated.dirty = true;
    Ok(updated)
}

pub(crate) fn move_chart_to_worksheet(
    doc: &Document,
    from: usize,
    destination: &str,
) -> Result<(Document, usize, usize)> {
    let staged = super::materialize_sheet_edit(doc)?;
    let Content::Sheets(sheets) = &staged.content else {
        return Err("表計算ではありません".into());
    };
    let source = sheets
        .get(from)
        .filter(|sheet| sheet.chart_sheet_print.is_some())
        .ok_or("専用グラフシートを選んでください")?;
    let [chart] = source.charts.as_slice() else {
        return Err("移動するグラフがありません".into());
    };
    let target = sheets
        .iter()
        .find(|sheet| {
            sheet.name == destination
                && sheet.visibility.visible()
                && sheet.chart_sheet_print.is_none()
        })
        .ok_or("表示されているワークシートを選んでください")?;
    let source_part = source
        .source_part
        .as_deref()
        .ok_or("元のシートの参照がありません")?;
    let target_part = target
        .source_part
        .as_deref()
        .ok_or("移動先のシートの参照がありません")?;
    let chart_part = chart
        .source_part
        .as_deref()
        .ok_or("グラフの参照がありません")?;
    if sheets
        .iter()
        .flat_map(|sheet| {
            sheet
                .charts
                .iter()
                .chain(sheet.grouped_charts.iter().map(|member| &member.chart))
        })
        .filter(|other| other.source_part.as_deref() == Some(chart_part))
        .take(2)
        .count()
        != 1
    {
        return Err("複数の描画で共有されているグラフは移動できません".into());
    }
    let [_, _, width, height] = chart
        .placement(source, 0)
        .bounds(source)
        .ok_or("グラフの配置が不正です")?;
    let mut package = staged
        .package
        .as_deref()
        .ok_or("ブックのパッケージがありません")?
        .clone();
    let source_root = package.get(source_part)?;
    let source_drawing_id = source_root
        .child_in_vocabulary("drawing")
        .and_then(|e| e.attr("r:id"))
        .ok_or("元の描画の参照がありません")?;
    let source_drawing_part = drawing_target(&package, source_part, source_drawing_id, "drawing")?;
    let source_drawing = package.get(&source_drawing_part)?;
    let frames = source_drawing
        .elements()
        .filter_map(|anchor| anchor.child("graphicFrame").map(|frame| (anchor, frame)))
        .collect::<Vec<_>>();
    let [(source_anchor, frame)] = frames.as_slice() else {
        return Err("移動する描画を一意に決められません".into());
    };
    let mut frame = (*frame).clone();
    for ancestor in [*source_anchor, &source_drawing] {
        inherit_namespace_declarations(&mut frame, ancestor);
    }
    let chart_ref = frame
        .child_mut("graphic")
        .and_then(|e| e.child_mut("graphicData"))
        .and_then(|e| e.child_mut("chart"))
        .ok_or("グラフの描画参照がありません")?;
    let id = chart_ref.attr("r:id").ok_or("グラフの描画IDがありません")?;
    if drawing_target(&package, &source_drawing_part, id, "chart")? != chart_part {
        return Err("グラフの描画参照が一致しません".into());
    }

    let mut root = package.get(target_part)?;
    let drawing_part = if let Some(id) = root
        .child_in_vocabulary("drawing")
        .and_then(|e| e.attr("r:id"))
    {
        drawing_target(&package, target_part, id, "drawing")?
    } else {
        let part =
            super::xlsx_header_images::unique_part(&package, "xl/drawings/wxele-chart-move", "xml");
        let id = super::xlsx_header_images::add_relationship(
            &mut package,
            target_part,
            &part,
            "drawing",
        )?;
        let prefix = root.ensure_namespace("r", R);
        let drawing = root.new_child("drawing").with(&format!("{prefix}:id"), &id);
        super::xlsx::replace_ordered(&mut root, drawing);
        package.put(target_part, &root);
        add_type(
            &mut package,
            &format!("/{part}"),
            "application/vnd.openxmlformats-officedocument.drawing+xml",
        )?;
        package.put(
            &part,
            &Element::new("xdr:wsDr").with(
                "xmlns:xdr",
                "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing",
            ),
        );
        part
    };
    let source_rels = package.get(&relpath(&source_drawing_part))?;
    let destination_rel_path = relpath(&drawing_part);
    let mut destination_rels = if package.parts.contains_key(&destination_rel_path) {
        package.get(&destination_rel_path)?
    } else {
        relationships()
    };
    copy_frame_relationships(
        &mut frame,
        &source_drawing_part,
        &source_rels,
        &mut destination_rels,
    )?;
    package.put(&destination_rel_path, &destination_rels);
    let mut drawing = package.get(&drawing_part)?;
    let mut ids = Vec::new();
    drawing.all("cNvPr", &mut ids);
    let id = (1u32..)
        .find(|id| {
            !ids.iter()
                .any(|e| e.attr("id").and_then(|s| s.parse::<u32>().ok()) == Some(*id))
        })
        .ok_or("グラフIDを割り当てできません")?;
    frame
        .child_mut("nvGraphicFramePr")
        .and_then(|e| e.child_mut("cNvPr"))
        .ok_or("グラフの枠IDがありません")?
        .set("id", &id.to_string());
    let mut anchor = anchor_xml(
        &DrawingAnchor::OneCell {
            from: AnchorPoint {
                row: target.extent().0.saturating_add(3).min(1_048_576),
                column: 1,
                x_offset: 0.,
                y_offset: 0.,
            },
            width,
            height,
        },
        frame,
    );
    anchor.ensure_namespace(
        "xdr",
        "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing",
    );
    if let Some(mut client) = source_anchor.child_in_vocabulary("clientData").cloned() {
        for ancestor in [*source_anchor, &source_drawing] {
            inherit_namespace_declarations(&mut client, ancestor);
        }
        anchor.remove("clientData");
        anchor.push(client);
    }
    let index = drawing
        .children
        .iter()
        .position(|node| {
            matches!(node, Node::Element(e)
            if e.namespace_uri() == drawing.namespace_uri() && e.local() == "extLst")
        })
        .unwrap_or(drawing.children.len());
    drawing.children.insert(index, Node::Element(anchor));
    package.put(&drawing_part, &drawing);
    copy_sheet_print_to_chart(&mut package, source, &source_root, source_part, chart_part)?;
    let names = sheets
        .iter()
        .map(|sheet| sheet.name.clone())
        .collect::<Vec<_>>();
    crate::sheet_delete::remove_sheet_part(&mut package, &names, from, source_part)?;
    let mut updated = super::reload_sheet_edit(&staged, package)?;
    let Content::Sheets(sheets) = &updated.content else {
        return Err("シートがありません".into());
    };
    let (sheet_index, target) = sheets
        .iter()
        .enumerate()
        .find(|(_, sheet)| sheet.name == destination)
        .ok_or("移動後のワークシートを読み込めません")?;
    let chart_index = target
        .charts
        .iter()
        .position(|chart| chart.source_part.as_deref() == Some(chart_part))
        .ok_or("移動後のグラフを読み込めません")?;
    updated.active_sheet_name = Some(destination.into());
    updated.dirty = true;
    Ok((updated, sheet_index, chart_index))
}

pub(super) fn drawing_target(
    package: &Package,
    owner: &str,
    id: &str,
    kind: &str,
) -> Result<String> {
    let rels = package.get(&relpath(owner))?;
    drawing_target_in(&rels, owner, id, kind)
}

pub(super) fn drawing_target_in(
    rels: &Element,
    owner: &str,
    id: &str,
    kind: &str,
) -> Result<String> {
    if rels.local() != "Relationships" || rels.namespace_uri() != Some(PACKAGE_REL) {
        return Err("描画の参照先がありません".into());
    }
    let mut links = rels.elements().filter(|element| {
        element.local() == "Relationship"
            && element.namespace_uri() == Some(PACKAGE_REL)
            && element.attr("Id") == Some(id)
    });
    let rel = links.next().ok_or("描画の参照先がありません")?;
    if links.next().is_some() {
        return Err("描画の参照先が不正です".into());
    }
    resolve_drawing_link(rel, owner, kind)
}

fn resolve_drawing_link(rel: &Element, owner: &str, kind: &str) -> Result<String> {
    if !matches!(rel.attr("TargetMode"), None | Some("Internal"))
        || rel.attr("Type").and_then(|kind| kind.rsplit('/').next()) != Some(kind)
    {
        return Err("描画の参照先が不正です".into());
    }
    resolve_part(owner, rel.attr("Target").ok_or("描画の保存先がありません")?)
}

pub(super) fn write_chart_page_setup(
    setup: &mut Element,
    print: &PrintSettings,
    inherit_paper: bool,
) -> Result<()> {
    if setup.namespace_uri() == Some(C)
        && print
            .print_dpi
            .into_iter()
            .flatten()
            .any(|dpi| dpi > i32::MAX as u32)
    {
        return Err("ワークシート内のグラフに保存できる印刷解像度を超えています".into());
    }
    let paper = if inherit_paper {
        0
    } else {
        crate::paper::code(&print.paper)
            .filter(|code| *code > 0)
            .or_else(|| print.custom_paper.map(|_| 1))
            .ok_or("グラフの用紙サイズが不明です")?
    };
    super::xlsx::write_custom_paper(
        setup,
        if inherit_paper {
            None
        } else {
            print.custom_paper
        },
    )?;
    let flag = |value| if value { "1" } else { "0" };
    for (name, value) in [
        ("paperSize", paper.to_string()),
        (
            "orientation",
            if print.landscape {
                "landscape"
            } else {
                "portrait"
            }
            .into(),
        ),
        ("blackAndWhite", flag(print.black_and_white).into()),
        ("draft", flag(print.draft).into()),
        ("horizontalDpi", print.print_dpi[0].unwrap_or(0).to_string()),
        ("verticalDpi", print.print_dpi[1].unwrap_or(0).to_string()),
        ("copies", print.copies.to_string()),
        (
            "useFirstPageNumber",
            flag(print.first_page_number.is_some()).into(),
        ),
    ] {
        setup.set(name, &value);
    }
    if let Some(number) = print.first_page_number {
        setup.set("firstPageNumber", &number.to_string());
    } else {
        setup.remove_attribute("firstPageNumber");
    }
    Ok(())
}

pub(super) fn ensure_chart_print_settings(chart: &mut Element) {
    if chart.child_ns("printSettings", C).is_some() {
        return;
    }
    let index = chart
        .children
        .iter()
        .position(|node| {
            matches!(node, Node::Element(element)
                if element.namespace_uri() == Some(C)
                    && matches!(element.local(), "userShapes" | "extLst"))
        })
        .unwrap_or(chart.children.len());
    chart
        .children
        .insert(index, Node::Element(chart.new_child("printSettings")));
}

fn copy_sheet_print_to_chart(
    package: &mut Package,
    sheet: &Sheet,
    source: &Element,
    source_part: &str,
    chart_part: &str,
) -> Result<()> {
    let converted = source
        .child_in_vocabulary("drawingHF")
        .map(|reference| {
            super::xlsx_header_images::drawing_as_vml(
                package,
                source_part,
                reference,
                &sheet.print,
                &BTreeSet::new(),
            )
        })
        .transpose()?;
    let print = converted
        .as_ref()
        .map_or(&sheet.print, |sheet| &sheet.print);
    let mut chart = package.get(chart_part)?;
    let mut previous_header_ids = chart_header_drawing_ids(&chart);
    ensure_chart_print_settings(&mut chart);
    let settings = chart.child_ns_mut("printSettings", C).unwrap();
    let mut header = super::xlsx::header_footer_element(settings, print);
    header.remove_attribute("scaleWithDoc");
    let mut margins = settings
        .child_ns("pageMargins", C)
        .cloned()
        .unwrap_or_else(|| settings.new_child("pageMargins"));
    let m = print.page_margins();
    for (name, value) in [
        ("l", m.left),
        ("r", m.right),
        ("t", m.top),
        ("b", m.bottom),
        ("header", m.header),
        ("footer", m.footer),
    ] {
        super::xlsx::set_margin_points(&mut margins, name, value)?;
    }
    let mut setup = settings
        .child_ns("pageSetup", C)
        .cloned()
        .unwrap_or_else(|| settings.new_child("pageSetup"));
    write_chart_page_setup(&mut setup, print, false)?;
    for name in [
        "headerFooter",
        "pageMargins",
        "pageSetup",
        "legacyDrawingHF",
        "drawingHF",
    ] {
        settings.remove_ns(name, C);
    }
    for element in [setup, margins, header] {
        settings.children.insert(0, Node::Element(element));
    }
    if let Some(reference) = source.child_in_vocabulary("legacyDrawingHF") {
        let id = reference
            .attr("r:id")
            .ok_or("ヘッダー画像の参照がありません")?;
        let target = drawing_target(package, source_part, id, "vmlDrawing")?;
        let id = super::xlsx_header_images::add_relationship(
            package,
            chart_part,
            &target,
            "vmlDrawing",
        )?;
        let mut reference = reference.clone_in_vocabulary(settings);
        reference.set("r:id", &id);
        settings.children.insert(3, Node::Element(reference));
    }
    if let Some(converted) = converted.as_ref() {
        previous_header_ids.extend(super::xlsx_header_images::write(
            package, chart_part, settings, converted,
        )?);
    }
    write_chart_print_feed(&mut chart, print);
    super::xlsx::write_chart_print_size(&mut chart, C, sheet.xls_chart_print_size);
    super::xlsx::write_chart_print_centering(&mut chart, C, sheet.chart_print_centering);
    prune_chart_header_drawings(package, chart_part, &chart, &previous_header_ids)?;
    package.put(chart_part, &chart);
    Ok(())
}

fn chart_header_drawing_ids(chart: &Element) -> BTreeSet<String> {
    ["legacyDrawingHF", "drawingHF"]
        .into_iter()
        .filter_map(|name| {
            chart
                .child_ns("printSettings", C)?
                .child_ns(name, C)?
                .attr("r:id")
        })
        .map(str::to_owned)
        .collect()
}

fn prune_chart_header_drawings(
    package: &mut Package,
    part: &str,
    chart: &Element,
    previous_ids: &BTreeSet<String>,
) -> Result<()> {
    remove_unused_drawing_assets(
        package,
        part,
        &previous_ids.iter().map(String::as_str).collect(),
        chart,
        &["vmlDrawing", "drawing"],
    )
}

fn is_chart_print_feed_extension(ext: &Element) -> bool {
    ext.local() == "ext"
        && ext.namespace_uri() == Some(C)
        && ext.attr("uri") == Some(CHART_PRINT_FEED_URI)
}

fn chart_print_feed(chart: &Element) -> Option<&Element> {
    chart
        .child_ns("extLst", C)?
        .elements()
        .filter(|ext| is_chart_print_feed_extension(ext))
        .find_map(|ext| ext.child_ns("feed", CHART_PRINT_FEED_URI))
}

fn remove_chart_print_feed(chart: &mut Element) -> bool {
    let Some(list) = chart.child_ns_mut("extLst", C) else {
        return false;
    };
    let before = list.children.len();
    list.children
        .retain(|node| !matches!(node, Node::Element(ext) if is_chart_print_feed_extension(ext)));
    list.children.len() != before
}

fn chart_print_sides(duplex: PrintDuplex) -> &'static str {
    match duplex {
        PrintDuplex::SingleSided => "one-sided",
        PrintDuplex::LongEdge => "two-sided-long-edge",
        PrintDuplex::ShortEdge => "two-sided-short-edge",
    }
}

fn new_chart_print_feed() -> Element {
    Element::new("wxfeed:feed").with("xmlns:wxfeed", CHART_PRINT_FEED_URI)
}

fn write_chart_print_feed(chart: &mut Element, print: &PrintSettings) {
    write_chart_print_feed_with_inheritance(chart, print, [false; 2]);
}

pub(super) fn write_imported_chart_print_feed(chart: &mut Element, print: &PrintSettings) {
    write_chart_print_feed_with_inheritance(
        chart,
        print,
        [print.paper_source.is_none(), print.duplex.is_none()],
    );
}

fn write_chart_print_feed_with_inheritance(
    chart: &mut Element,
    print: &PrintSettings,
    [inherit_tray, inherit_sides]: [bool; 2],
) {
    let mut feed = new_chart_print_feed();
    if inherit_tray {
        feed.set("inheritTray", "1");
    }
    if inherit_sides {
        feed.set("inheritSides", "1");
    }
    if let Some(tray) = print.paper_source {
        feed.set("tray", &tray.to_string());
    }
    if let Some(duplex) = print.duplex {
        feed.set("sides", chart_print_sides(duplex));
    }
    put_chart_print_feed(chart, feed);
}

fn put_chart_print_feed(chart: &mut Element, feed: Element) {
    remove_chart_print_feed(chart);
    if chart.child_ns("extLst", C).is_none() {
        chart.push(chart.new_child("extLst"));
    }
    let list = chart.child_ns_mut("extLst", C).unwrap();
    let mut extension = list.new_child("ext").with("uri", CHART_PRINT_FEED_URI);
    extension.push(feed);
    list.push(extension);
}

#[test]
fn chart_sheet_transfers_rebind_aliased_header_image_relationships() {
    const CHART: &str = "xl/charts/chart1.xml";
    const CHART_SHEET: &str = "xl/chartsheets/sheet1.xml";
    const RETURNED: &str = "xl/charts/chart2.xml";
    const VML: &str = "xl/drawings/header.vml";
    const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let mut package = Package::default();
    let original_id =
        super::xlsx_header_images::add_relationship(&mut package, CHART, VML, "vmlDrawing")
            .unwrap();
    let relations_part = relpath(CHART);
    let mut relations = package.get(&relations_part).unwrap();
    relations.children.insert(
        0,
        Node::Element(
            Element::new("x:Relationship")
                .with("xmlns:x", "urn:wxele:test")
                .with("Id", &original_id)
                .with("Type", &format!("{R}/vmlDrawing"))
                .with("Target", "/xl/drawings/foreign.vml"),
        ),
    );
    package.put(&relations_part, &relations);
    let xml = format!(
        r#"<c:chartSpace xmlns:c="{C}" xmlns:relx="{R}">
             <c:printSettings><c:headerFooter><c:oddHeader>&amp;L&amp;G</c:oddHeader></c:headerFooter>
               <c:legacyDrawingHF relx:id="{original_id}"/>
             </c:printSettings>
           </c:chartSpace>"#
    );
    package.parts.insert(CHART.into(), xml.into_bytes());
    let mut chart: Chart = serde_json::from_value(
        serde_json::json!({ "kind": "棒", "range": "A1:B3", "title": "比較" }),
    )
    .unwrap();
    chart.source_part = Some(CHART.into());
    chart.source_xml = Some(std::sync::Arc::new(package.parts[CHART].clone()));
    let sheet = Sheet::new("データ");
    let worksheet = Element::new("worksheet").with("xmlns", NS);
    let mut destination = Element::new("chartsheet").with("xmlns", NS);
    super::xlsx_header_images::add_relationship(
        &mut package,
        CHART_SHEET,
        "xl/drawings/sheet.xml",
        "drawing",
    )
    .unwrap();
    copy_chart_print_to_sheet(
        &mut package,
        CHART_SHEET,
        &mut destination,
        &sheet,
        &chart,
        &worksheet,
    )
    .unwrap();
    package.put(CHART_SHEET, &destination);
    let destination = package.get(CHART_SHEET).unwrap();
    let header = destination.child_ns("legacyDrawingHF", NS).unwrap();
    assert_eq!(header.attr("r:id"), Some("rId2"));
    assert_eq!(header.attr("relx:id"), Some("rId2"));
    assert_eq!(
        drawing_target(&package, CHART_SHEET, "rId2", "vmlDrawing").unwrap(),
        VML
    );
    package.parts.insert(
        RETURNED.into(),
        format!(r#"<c:chartSpace xmlns:c="{C}" xmlns:x="urn:wxele:test"><x:extLst/><c:chart/><c:extLst/></c:chartSpace>"#).into_bytes(),
    );
    copy_sheet_print_to_chart(&mut package, &sheet, &destination, CHART_SHEET, RETURNED).unwrap();
    let returned = package.get(RETURNED).unwrap();
    assert_eq!(
        returned
            .elements()
            .filter(|element| element.namespace_uri() == Some(C))
            .map(Element::local)
            .collect::<Vec<_>>(),
        ["chart", "printSettings", "extLst"]
    );
    assert!(returned.child_ns("extLst", "urn:wxele:test").is_some());
    let header = returned
        .child_ns("printSettings", C)
        .unwrap()
        .child_ns("legacyDrawingHF", C)
        .unwrap();
    assert_eq!(header.attr("relx:id"), Some("rId1"));
    assert_eq!(
        drawing_target(&package, RETURNED, "rId1", "vmlDrawing").unwrap(),
        VML
    );
}

#[test]
fn chart_move_keeps_linked_printer_settings_with_automatic_and_explicit_paper() {
    const SOURCE: &str = "xl/worksheets/sheet1.xml";
    const DESTINATION: &str = "xl/chartsheets/sheet1.xml";
    const PRINTER: &str = "xl/printerSettings/printer1.bin";
    const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let mut package = Package::default();
    package.put(
        "[Content_Types].xml",
        &Element::new("Types").with(
            "xmlns",
            "http://schemas.openxmlformats.org/package/2006/content-types",
        ),
    );
    let mut device = vec![0; 220];
    for (offset, value) in [
        (64, 0x0401u16),
        (68, 220),
        (72, 0x1202),
        (78, 9),
        (88, 4),
        (94, 3),
    ] {
        device[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }
    package.parts.insert(PRINTER.into(), device);
    let id = super::xlsx_header_images::add_relationship(
        &mut package,
        SOURCE,
        PRINTER,
        "printerSettings",
    )
    .unwrap();
    let mut worksheet = Element::new("worksheet")
        .with("xmlns", NS)
        .with("xmlns:r", R);
    worksheet.push(Element::new("x:pageSetup").with("xmlns:x", "urn:wxele:test"));
    worksheet.push(
        worksheet
            .new_child("pageSetup")
            .with("r:id", &id)
            .with("paperSize", "0"),
    );
    package.put(SOURCE, &worksheet);
    let mut sheet = Sheet::new("データ");
    sheet.source_part = Some(SOURCE.into());
    sheet.print.automatic_paper = true;
    sheet.print.print_dpi = [None, Some(1200)];
    let chart: Chart = serde_json::from_value(
        serde_json::json!({ "kind": "棒", "range": "A1:B3", "title": "比較" }),
    )
    .unwrap();
    for (automatic, paper, expected, printer_defaults) in [
        (true, "A4", "0", None),
        (false, "Letter", "1", Some("true")),
        (true, "A4", "0", Some("false")),
    ] {
        if let Some(value) = printer_defaults {
            worksheet
                .child_ns_mut("pageSetup", NS)
                .unwrap()
                .set("usePrinterDefaults", value);
        }
        package.put(SOURCE, &worksheet);
        sheet.print.automatic_paper = automatic;
        sheet.print.paper = paper.into();
        let inherits_feed = printer_defaults != Some("false");
        sheet.print.paper_source = inherits_feed.then_some(4);
        sheet.print.duplex = inherits_feed.then_some(crate::model::PrintDuplex::ShortEdge);
        let mut destination = Element::new("chartsheet")
            .with("xmlns", NS)
            .with("xmlns:r", R);
        copy_chart_print_to_sheet(
            &mut package,
            DESTINATION,
            &mut destination,
            &sheet,
            &chart,
            &worksheet,
        )
        .unwrap();
        let setup = destination.child("pageSetup").unwrap();
        assert_eq!(setup.attr("paperSize"), Some(expected));
        assert_eq!(setup.attr("usePrinterDefaults"), printer_defaults);
        assert_eq!(setup.attr("horizontalDpi"), Some("0"));
        assert_eq!(setup.attr("verticalDpi"), Some("1200"));
        assert_eq!(
            super::xlsx::printer_settings_part(&package, DESTINATION, setup).as_deref(),
            Some(PRINTER)
        );
        let device = &package.parts[PRINTER];
        let mode = super::printer_settings::DeviceMode::read(device, device.len()).unwrap();
        assert_eq!(mode.paper_source(), Some(4));
        assert_eq!(mode.duplex(), Some(crate::model::PrintDuplex::ShortEdge));
    }
    worksheet
        .child_ns_mut("pageSetup", NS)
        .unwrap()
        .set("usePrinterDefaults", "1");
    package.put(SOURCE, &worksheet);
    sheet.print.paper_source = Some(4);
    sheet.print.duplex = Some(PrintDuplex::ShortEdge);
    let mut embedded = chart.clone();
    let mut xml = Element::new("chartSpace").with("xmlns", C);
    xml.push(xml.new_child("printSettings"));
    put_chart_print_feed(&mut xml, new_chart_print_feed().with("inheritSides", "1"));
    embedded.source_xml = Some(std::sync::Arc::new(xml.bytes()));
    let mut destination = Element::new("chartsheet")
        .with("xmlns", NS)
        .with("xmlns:r", R);
    copy_chart_print_to_sheet(
        &mut package,
        DESTINATION,
        &mut destination,
        &sheet,
        &embedded,
        &worksheet,
    )
    .unwrap();
    let setup = destination.child("pageSetup").unwrap();
    assert_eq!(setup.attr("paperSize"), Some("0"));
    let linked = super::xlsx::printer_settings_part(&package, DESTINATION, setup).unwrap();
    assert_ne!(linked, PRINTER);
    let mode = super::xlsx::printer_mode(&package, DESTINATION, setup).unwrap();
    assert_eq!(mode.paper_source(), None);
    assert_eq!(mode.duplex(), Some(PrintDuplex::ShortEdge));
    let device = package.parts.get_mut(PRINTER).unwrap();
    let mode = super::printer_settings::DeviceMode::read(device, device.len()).unwrap();
    assert_eq!(mode.paper_source(), Some(4));
    device[72..76].copy_from_slice(&2u32.to_le_bytes());
    let expected_device = device.clone();
    sheet.print.automatic_paper = false;
    sheet.print.paper = "A4".into();
    sheet.print.paper_source = None;
    sheet.print.duplex = None;
    let mut destination = Element::new("chartsheet")
        .with("xmlns", NS)
        .with("xmlns:r", R);
    copy_chart_print_to_sheet(
        &mut package,
        DESTINATION,
        &mut destination,
        &sheet,
        &embedded,
        &worksheet,
    )
    .unwrap();
    let setup = destination.child("pageSetup").unwrap();
    assert_eq!(setup.attr("paperSize"), Some("9"));
    assert_eq!(
        super::xlsx::printer_settings_part(&package, DESTINATION, setup).as_deref(),
        Some(PRINTER)
    );
    assert_eq!(package.parts[PRINTER], expected_device);
}

pub(super) fn copy_chart_print_to_sheet(
    package: &mut Package,
    part: &str,
    root: &mut Element,
    sheet: &Sheet,
    chart: &Chart,
    worksheet_xml: &Element,
) -> Result<()> {
    let chart_print = chart_print_settings(sheet, chart);
    let print = chart_print
        .as_ref()
        .map_or(&sheet.print, |settings| &settings.print);
    let mut defaults = PrintSettings::default();
    let mut settings = defaults.clone();
    settings.paper.clone_from(&print.paper);
    // Embedded charts use automatic_paper to mean "follow the worksheet".
    // After moving to an independent sheet, automatic means printer defaults.
    settings.automatic_paper = print.automatic_paper && sheet.print.automatic_paper;
    settings.custom_paper = print.custom_paper;
    settings.landscape = print.landscape;
    settings.margins = print.margins;
    settings.margin = print.margin;
    settings.black_and_white = print.black_and_white;
    settings.draft = print.draft;
    settings.copies = print.copies;
    settings.print_dpi = print.print_dpi;
    settings.paper_source = print.paper_source;
    settings.duplex = print.duplex;
    settings.first_page_number = print.first_page_number;
    settings.header.clone_from(&print.header);
    settings.footer.clone_from(&print.footer);
    settings
        .header_footer_variants
        .clone_from(&print.header_footer_variants);
    settings.header_align_with_margins = print.header_align_with_margins;
    settings.header_scale_with_doc = print.header_scale_with_doc;
    if let Some(owner) = sheet.source_part.as_deref()
        && let Some(setup) = worksheet_xml.child_in_vocabulary("pageSetup")
        && let Some(target) = super::xlsx::printer_settings_part(package, owner, setup)
        && (print.paper_source.is_some()
            || print.duplex.is_some()
            || super::xlsx::printer_mode(package, owner, setup).is_some_and(|mode| {
                let dimensions = mode.dimensions();
                let stock = mode
                    .paper_code()
                    .map(u32::from)
                    .filter(|&code| crate::paper::dimensions_for_code(code).is_some())
                    .or(settings.automatic_paper.then_some(1));
                let matching_paper = dimensions == settings.custom_paper
                    && (dimensions.is_some() || stock == crate::paper::code(&settings.paper));
                matching_paper
                    && (settings.automatic_paper
                        || mode.paper_source().is_none() && mode.duplex().is_none())
            }))
    {
        let id =
            super::xlsx_header_images::add_relationship(package, part, &target, "printerSettings")?;
        let mut destination_setup = root.new_child("pageSetup").with("r:id", &id);
        if let Some(value) = setup.attr("usePrinterDefaults") {
            destination_setup.set("usePrinterDefaults", value);
        }
        // Pin options that can differ between the chart and its source printer.
        write_chart_page_setup(&mut destination_setup, &settings, false)?;
        // Compare against the linked printer's effective feed settings. A chart
        // can clear a source tray or duplex setting while keeping the same paper.
        if super::xlsx::uses_printer_defaults(setup)
            && let Some(mode) = super::xlsx::printer_mode(package, owner, setup)
        {
            defaults.paper_source = mode.paper_source();
            defaults.duplex = mode.duplex();
        }
        super::xlsx::replace_ordered(root, destination_setup);
    }
    super::xlsx::patch_chart_sheet_print(package, part, root, &defaults, &settings)?;

    let own_header = chart_print
        .as_ref()
        .is_some_and(|settings| settings.own_header);
    let owner = if own_header {
        chart.source_part.as_deref()
    } else {
        sheet.source_part.as_deref()
    };
    if let Some(owner) = owner {
        let chart_xml = own_header.then(|| package.get(owner)).transpose()?;
        let source = chart_xml
            .as_ref()
            .and_then(|xml| xml.child_ns("printSettings", C))
            .unwrap_or(worksheet_xml);
        for (name, kind) in [("legacyDrawingHF", "vmlDrawing"), ("drawingHF", "drawing")] {
            if let Some(reference) = source.child_in_vocabulary(name) {
                let id = reference
                    .attr("r:id")
                    .ok_or("ヘッダー画像の参照がありません")?;
                let target = drawing_target(package, owner, id, kind)?;
                let id = super::xlsx_header_images::add_relationship(package, part, &target, kind)?;
                let mut new_reference = reference.clone_in_vocabulary(root);
                new_reference.set("r:id", &id);
                super::xlsx::replace_ordered(root, new_reference);
            }
        }
    }
    if let Some(settings) = &chart_print {
        super::xlsx::write_chart_print_size(root, super::xlsx::NS, settings.print_size);
        super::xlsx::write_chart_print_centering(root, super::xlsx::NS, settings.centering);
    }
    Ok(())
}
fn write_group_placements(
    p: &mut Package,
    sheet_part: &str,
    root: &Element,
    sheet: &Sheet,
) -> Result<()> {
    let mut placements = sheet.group_placements().collect::<BTreeMap<_, _>>();
    if placements.is_empty() {
        return Ok(());
    }
    let id = root
        .child_in_vocabulary("drawing")
        .and_then(|node| node.attr("r:id"))
        .ok_or("図形グループの描画参照がありません")?;
    let part = drawing_target(p, sheet_part, id, "drawing")?;
    let mut drawing = p.get(&part)?;
    let previous_asset_ids = if sheet.group_fill_edits.is_empty() {
        Vec::new()
    } else if p.parts.contains_key(&relpath(&part)) {
        drawing_asset_ids(&drawing, &p.get(&relpath(&part))?)
    } else {
        Vec::new()
    };
    let mut changed = false;
    for (index, anchor) in drawing.elements_mut().enumerate() {
        if let Some((placement, print)) = placements.remove(&(index as u32)) {
            if anchor.child_in_vocabulary("grpSp").is_none() {
                return Err("図形グループの元アンカーが一致しません".into());
            }
            if read_anchor(anchor, sheet).as_ref() != Some(placement) {
                let [x, y, w, h] = placement
                    .bounds(sheet)
                    .ok_or("図形グループの位置が不正です")?;
                let transform = anchor
                    .child_in_vocabulary_mut("grpSp")
                    .and_then(|group| group.child_in_vocabulary_mut("grpSpPr"))
                    .and_then(|props| props.child_ns_mut("xfrm", A))
                    .ok_or("図形グループの変換がありません")?;
                super::shapes::set_transform_bounds(transform, [x, y, w, h]);
                replace_drawing_anchor_geometry(anchor, placement);
                changed = true;
            }
            if let Some(orientation) = sheet.group_orientation_edits.get(&(index as u32)) {
                let transform = anchor
                    .child_in_vocabulary_mut("grpSp")
                    .and_then(|group| group.child_in_vocabulary_mut("grpSpPr"))
                    .and_then(|props| props.child_ns_mut("xfrm", A))
                    .ok_or("図形グループの変換がありません")?;
                let original = super::shapes::read_group_orientation(transform)?;
                if original.rotation != orientation.rotation {
                    transform.set("rot", &orientation.rotation.to_string());
                    changed = true;
                }
                for (i, key) in ["flipH", "flipV"].into_iter().enumerate() {
                    if original.flips[i] != orientation.flips[i] {
                        transform.set(key, if orientation.flips[i] { "1" } else { "0" });
                        changed = true;
                    }
                }
            }
            let fills = sheet.group_fill_edits.get(&(index as u32));
            let lines = sheet.group_line_color_edits.get(&(index as u32));
            let widths = sheet.group_line_width_edits.get(&(index as u32));
            let dashes = sheet.group_line_dash_edits.get(&(index as u32));
            let ends = sheet.group_line_end_edits.get(&(index as u32));
            let styles = sheet.group_stroke_style_edits.get(&(index as u32));
            if fills.is_some()
                || lines.is_some()
                || widths.is_some()
                || dashes.is_some()
                || ends.is_some()
                || styles.is_some()
            {
                let group = anchor
                    .child_in_vocabulary_mut("grpSp")
                    .ok_or("図形グループがありません")?;
                super::shapes::patch_group_paint(
                    group, fills, lines, widths, dashes, ends, styles,
                )?;
                changed = true;
            }
            let alpha = sheet.group_picture_alpha_edits.get(&(index as u32));
            let grayscale = sheet.group_picture_grayscale_edits.get(&(index as u32));
            let luminance = sheet.group_picture_luminance_edits.get(&(index as u32));
            if alpha.is_some() || grayscale.is_some() || luminance.is_some() {
                let group = anchor
                    .child_in_vocabulary_mut("grpSp")
                    .ok_or("図形グループがありません")?;
                super::pictures::patch_group_picture_effects(group, alpha, grayscale, luminance)?;
                changed = true;
            }
            if let Some(text) = sheet.group_shape_text_edits.get(&(index as u32)) {
                let group = anchor
                    .child_in_vocabulary_mut("grpSp")
                    .ok_or("図形グループがありません")?;
                super::shapes::patch_group_text(group, text)?;
                changed = true;
            }
            if let Some(alignment) = sheet.group_text_alignment_edits.get(&(index as u32)) {
                let group = anchor
                    .child_in_vocabulary_mut("grpSp")
                    .ok_or("図形グループがありません")?;
                super::shapes::patch_group_text_alignment(group, alignment)?;
                changed = true;
            }
            if let Some(styles) = sheet.group_text_run_style_edits.get(&(index as u32)) {
                let group = anchor
                    .child_in_vocabulary_mut("grpSp")
                    .ok_or("図形グループがありません")?;
                super::shapes::patch_group_text_run_styles(group, styles)?;
                changed = true;
            }
            if drawing_skips_print(anchor) == print {
                set_drawing_skip_print(anchor, !print);
                changed = true;
            }
        }
    }
    if !placements.is_empty() {
        return Err("図形グループの元アンカーがありません".into());
    }
    if changed {
        p.put(&part, &drawing);
        remove_unused_drawing_assets(
            p,
            &part,
            &previous_asset_ids.iter().map(String::as_str).collect(),
            &drawing,
            &["image", "chart"],
        )?;
    }
    Ok(())
}

fn refresh_grouped_chart_parts(p: &mut Package, sheet: &Sheet, sheets: &[Sheet]) -> Result<()> {
    let parts = sheet
        .grouped_charts
        .iter()
        .filter_map(|member| member.chart.source_part.as_deref())
        .collect::<BTreeSet<_>>();
    for part in parts {
        let source_edit = sheet
            .grouped_charts
            .iter()
            .map(|member| &member.chart)
            .find(|chart| chart.source_part.as_deref() == Some(part) && chart.edits.restore_source)
            .and_then(|chart| chart.source_xml.as_deref());
        if source_edit.is_some() && !chart_part_is_unique(sheets, part) {
            return Err("共有グラフの書式は編集できません".into());
        }
        let mut xml = match source_edit {
            Some(source) => super::xml::parse(source)?,
            None => p.get(part)?,
        };
        if xml.child("chart").is_none() {
            continue;
        }
        let mut changed = source_edit.is_some();
        if let Some(member) = sheet.grouped_charts.iter().find(|member| {
            let chart = &member.chart;
            chart.source_part.as_deref() == Some(part)
                && (chart.edits.radar_style
                    || chart.edits.chart_shadow
                    || chart.edits.title
                    || chart.edits.visible_only
                    || chart.edits.blank_mode
                    || chart.edits.grouping
                    || line_overlay_changed(&chart.edits, false)
                    || line_overlay_changed(&chart.edits, true)
                    || up_down_bars_changed(&chart.edits)
                    || chart.edits.bar_layout
                    || chart.edits.bar_vary_colors
                    || chart.edits.na_as_blank
                    || chart.edits.title_position
                    || chart.edits.title_overlay
                    || axis_titles_changed(&chart.edits)
                    || chart.edits.axes
                    || chart.edits.scale
                    || chart.edits.crossing
                    || chart.edits.axis_number_format
                    || chart.edits.axis_display_units.contains(&true)
                    || chart.edits.scatter_x_line.contains(&true)
                    || chart.edits.scatter_y_line.contains(&true)
                    || axis_label_format_changed(&chart.edits)
                    || chart.edits.major_unit
                    || chart.edits.axis_display
                    || chart.edits.category_labels
                    || chart.edits.value_axis_crossing
                    || chart.edits.date_number_format
                    || chart.edits.date_bounds
                    || chart.edits.date_intervals.contains(&true)
                    || chart.edits.plot_layout.is_some()
                    || chart.edits.pie_geometry
                    || pie_explosion_changed(&chart.edits)
                    || pie_labels_changed(&chart.edits)
                    || pie_custom_labels_changed(&chart.edits)
                    || pie_leaders_changed(&chart.edits)
                    || !chart.edits.pie_ring_names.is_empty()
                    || !chart.edits.pie_ring_ranges.is_empty()
                    || !chart.edits.pie_added_rings.is_empty()
                    || chart.edits.plot_shadow
                    || chart.edits.chart_paint.contains(&true)
                    || chart.edits.plot_paint.contains(&true)
                    || legend_changed(&chart.edits))
        }) {
            let chart = &member.chart;
            if !chart_part_is_unique(sheets, part) {
                return Err("共有グラフの書式は編集できません".into());
            }
            changed |= update_chart_area_paint(&mut xml, chart, false)?;
            if chart.edits.pie_geometry
                || pie_explosion_changed(&chart.edits)
                || pie_labels_changed(&chart.edits)
                || pie_custom_labels_changed(&chart.edits)
                || pie_leaders_changed(&chart.edits)
                || !chart.edits.pie_ring_names.is_empty()
                || !chart.edits.pie_ring_ranges.is_empty()
                || !chart.edits.pie_added_rings.is_empty()
            {
                let kind = if chart.kind == "ドーナツ" {
                    "doughnutChart"
                } else {
                    "pieChart"
                };
                let group = xml
                    .child_mut("chart")
                    .and_then(|chart| chart.child_mut("plotArea"))
                    .and_then(|plot| plot.child_mut(kind))
                    .ok_or("円グラフの元データがありません")?;
                if chart.edits.pie_geometry {
                    changed |= pie_option(group, "firstSliceAng", chart.pie.first_angle, 0);
                    if chart.kind == "ドーナツ" {
                        changed |=
                            pie_option(group, "holeSize", u16::from(chart.pie.hole_size), 10);
                    }
                }
                changed |= append_doughnut_rings(group, sheet, chart)?;
                changed |= write_pie_explosion(group, chart);
                changed |= write_all_pie_labels(group, chart);
                changed |= write_pie_custom_labels(group, chart);
                changed |= write_all_pie_leaders(group, chart);
                changed |= write_pie_ring_names(group, sheet, chart)?;
                changed |= write_pie_ring_ranges(
                    group,
                    sheet,
                    chart,
                    Some((&member.series_sources, sheets)),
                )?;
            }
            changed |= update_chart_data_visibility(&mut xml, chart, false)?;
            changed |= update_radar_style(&mut xml, chart, false)?;
            changed |= update_chart_grouping(&mut xml, chart, false)?;
            changed |= update_chart_line_overlays(&mut xml, chart, false)?;
            if up_down_bars_changed(&chart.edits) {
                update_up_down_bars(&mut xml, chart)?;
                changed = true;
            }
            if chart.edits.title {
                update_title(&mut xml, chart)?;
                changed = true;
            }
            changed |= update_chart_title_layout(
                &mut xml,
                chart,
                chart.edits.title_position,
                chart.edits.title_overlay,
            );
            if axis_titles_changed(&chart.edits) {
                update_axis_titles(&mut xml, chart, false)?;
                changed = true;
            }
            if chart.edits.axes
                || chart.edits.axis_display
                || chart.edits.scale
                || chart.edits.axis_number_format
                || chart.edits.axis_display_units.contains(&true)
                || chart.edits.scatter_y_line.contains(&true)
            {
                update_axes(
                    &mut xml,
                    chart,
                    chart.edits.scale,
                    chart.edits.axis_display,
                    false,
                )?;
                changed = true;
            }
            if chart.edits.crossing {
                update_crossing(&mut xml, chart)?;
                changed = true;
            }
            if axis_label_format_changed(&chart.edits) {
                update_axis_label_format(&mut xml, chart, false)?;
                changed = true;
            }
            if chart.edits.major_unit {
                update_major_unit(&mut xml, chart)?;
                changed = true;
            }
            let write_category = category_axis_settings_changed(chart);
            if write_category || chart.edits.scatter_x_line.contains(&true) {
                update_category_labels(&mut xml, chart, sheet, sheets, false, write_category)?;
                changed = true;
            }
            changed |= update_plot_manual_layout(&mut xml, chart, false)?;
            changed |= update_plot_paint(&mut xml, chart, false)?;
            if legend_changed(&chart.edits) {
                update_legend(&mut xml, chart, false)?;
                changed = true;
            }
        }
        if let Some(chart) = sheet
            .grouped_charts
            .iter()
            .map(|member| &member.chart)
            .find(|chart| {
                matches!(
                    chart.kind.as_str(),
                    "散布図" | "バブル" | "折れ線" | "面" | "棒" | "横棒" | "レーダー"
                ) && chart.source_part.as_deref() == Some(part)
                    && !chart.edits.series.is_empty()
            })
        {
            if !chart_part_is_unique(sheets, part) {
                return Err("共有グラフの書式は編集できません".into());
            }
            let kind = match chart.kind.as_str() {
                "散布図" => "scatterChart",
                "バブル" => "bubbleChart",
                "折れ線" => "lineChart",
                "面" => "areaChart",
                "レーダー" => "radarChart",
                _ => "barChart",
            };
            let group = xml
                .child_mut("chart")
                .and_then(|chart| chart.child_mut("plotArea"))
                .and_then(|plot| plot.child_mut(kind))
                .ok_or("編集するグラフ系列がありません")?;
            changed |= update_chart_series_edits(group, chart, sheet, false)?;
        }
        let root = xml.child_mut("chart").unwrap();
        changed |= refresh_chart_text_caches(root, sheets);
        if let Some(plot) = root.child_mut("plotArea") {
            changed |= refresh_plot_caches(plot, sheet, sheets, false);
        }
        if changed {
            p.put(part, &xml);
        }
    }
    Ok(())
}

pub(crate) fn chart_part_is_unique(sheets: &[Sheet], part: &str) -> bool {
    sheets
        .iter()
        .flat_map(|sheet| {
            sheet
                .charts
                .iter()
                .chain(sheet.grouped_charts.iter().map(|member| &member.chart))
        })
        .filter(|chart| chart.source_part.as_deref() == Some(part))
        .take(2)
        .count()
        == 1
}

fn drawing_object_ids(drawing: &Element) -> std::collections::BTreeSet<u32> {
    let mut objects = Vec::new();
    drawing.all("cNvPr", &mut objects);
    objects
        .into_iter()
        .filter_map(|element| element.attr("id")?.parse().ok())
        .collect()
}

pub(crate) fn remove_chart_frame(
    doc: &Document,
    sheet_index: usize,
    selection: (usize, bool),
) -> Result<Document> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    if !selection.1
        && doc.package.is_none()
        && doc
            .path
            .as_deref()
            .and_then(std::path::Path::extension)
            .is_some_and(|extension| extension.eq_ignore_ascii_case("xls"))
    {
        // The BIFF writer builds embedded chart records from the model. Keep
        // native XLS edits in that model so saving does not require validating
        // an intermediate XLSX package.
        let mut next = doc.clone();
        let Content::Sheets(sheets) = &mut next.content else {
            return Err("表計算のグラフを選択してください".into());
        };
        let sheet = sheets.get_mut(sheet_index).ok_or("シートがありません")?;
        if sheet.chart_sheet_print.is_some() {
            return Err("専用グラフシートはシートごと削除してください".into());
        }
        if selection.0 >= sheet.charts.len() {
            return Err("削除するグラフがありません".into());
        }
        sheet.charts.remove(selection.0);
        next.dirty = true;
        return Ok(next);
    }
    let staged = super::materialize_sheet_edit(doc)?;
    let Content::Sheets(sheets) = &staged.content else {
        return Err("表計算のグラフを選択してください".into());
    };
    let sheet = sheets.get(sheet_index).ok_or("シートがありません")?;
    if sheet.chart_sheet_print.is_some() {
        return Err("専用グラフシートはシートごと削除してください".into());
    }
    let chart = sheet
        .chart_for_print(selection)
        .ok_or("削除するグラフがありません")?;
    let source = chart
        .source_part
        .as_deref()
        .ok_or("グラフの参照元がありません")?;
    if !chart_part_is_unique(sheets, source) {
        return Err("グラフの配置を独立させられません".into());
    }
    let owner = sheet
        .source_part
        .as_deref()
        .ok_or("シートの参照元がありません")?;
    let mut package = staged
        .package
        .as_deref()
        .ok_or("元パッケージがありません")?
        .clone();
    let root = package.get(owner)?;
    let drawing_id = root
        .child_in_vocabulary("drawing")
        .and_then(|node| node.attr("r:id"))
        .ok_or("描画の参照がありません")?;
    let part = drawing_target(&package, owner, drawing_id, "drawing")?;
    let relationships = package.get(&relpath(&part))?;
    let ids = relationships
        .elements()
        .filter(|entry| {
            entry.attr("Type") == Some(&format!("{R}/chart"))
                && entry.attr("TargetMode") != Some("External")
                && entry
                    .attr("Target")
                    .and_then(|target| resolve_part(&part, target).ok())
                    .as_deref()
                    == Some(source)
        })
        .filter_map(|entry| entry.attr("Id").map(str::to_owned))
        .collect::<BTreeSet<_>>();
    let mut drawing = package.get(&part)?;
    const XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
    fn selected_frame(node: &Element, ids: &BTreeSet<String>) -> bool {
        node.namespace_uri() == Some(XDR)
            && node.local() == "graphicFrame"
            && node
                .child("graphic")
                .and_then(|node| node.child("graphicData"))
                .and_then(|node| node.child_ns("chart", C))
                .and_then(|node| node.attr("r:id"))
                .is_some_and(|id| ids.contains(id))
    }
    fn remove_group_frame(
        node: &mut Element,
        ids: &BTreeSet<String>,
        removed: &mut Vec<Element>,
        depth: usize,
    ) -> Result<()> {
        if depth > 64 {
            return Err("描画の入れ子が深すぎます".into());
        }
        let mut index = 0;
        while index < node.children.len() {
            if matches!(&node.children[index], Node::Element(child) if selected_frame(child, ids)) {
                if let Node::Element(child) = node.children.remove(index) {
                    removed.push(child);
                }
            } else {
                if let Node::Element(child) = &mut node.children[index] {
                    remove_group_frame(child, ids, removed, depth + 1)?;
                }
                index += 1;
            }
        }
        Ok(())
    }
    let mut removed = Vec::new();
    if selection.1 {
        for anchor in drawing.elements_mut() {
            if let Some(group) = anchor.child_mut("grpSp") {
                remove_group_frame(group, &ids, &mut removed, 0)?;
            }
        }
    } else {
        let mut index = 0;
        while index < drawing.children.len() {
            let selected = matches!(&drawing.children[index], Node::Element(anchor)
                if anchor.child("grpSp").is_none() && anchor.elements().any(|child| selected_frame(child, &ids)));
            if selected {
                if let Node::Element(anchor) = drawing.children.remove(index) {
                    removed.push(anchor);
                }
            } else {
                index += 1;
            }
        }
    }
    let [removed] = removed.as_slice() else {
        return Err("削除するグラフの配置を一意に特定できません".into());
    };
    let object_ids = drawing_object_ids(removed);
    super::shapes::detach_removed_connections(&mut drawing, &object_ids);
    let mut previous_ids = BTreeSet::new();
    drawing_attribute_values(removed, &mut previous_ids);
    remove_unused_drawing_assets(
        &mut package,
        &part,
        &previous_ids,
        &drawing,
        &["chart", "image"],
    )?;
    package.put(&part, &drawing);
    let mut next = super::reload_sheet_edit(&staged, package)?;
    next.dirty = true;
    Ok(next)
}

pub(crate) fn remove_drawing_group(
    doc: &Document,
    sheet_index: usize,
    order: u32,
) -> Result<Document> {
    let drawing_part = |doc: &Document| -> Result<String> {
        let Content::Sheets(sheets) = &doc.content else {
            return Err("表計算の図形グループを選択してください".into());
        };
        let owner = sheets
            .get(sheet_index)
            .and_then(|sheet| sheet.source_part.as_deref())
            .ok_or("シートの保存先がありません")?;
        let package = doc
            .package
            .as_deref()
            .ok_or("図形グループの元データがありません")?;
        let root = package.get(owner)?;
        let relation = root
            .child_in_vocabulary("drawing")
            .and_then(|element| element.attr("r:id"))
            .ok_or("図形グループの描画参照がありません")?;
        drawing_target(package, owner, relation, "drawing")
    };
    fn group_id(anchor: &Element) -> Option<&str> {
        anchor
            .child("grpSp")?
            .child("nvGrpSpPr")?
            .child("cNvPr")?
            .attr("id")
    }
    let source = drawing_part(doc)?;
    let original = doc.package.as_deref().unwrap().get(&source)?;
    let id = original
        .elements()
        .nth(order as usize)
        .and_then(group_id)
        .ok_or("図形グループがありません")?;
    let staged = super::materialize_sheet_edit(doc)?;
    let part = drawing_part(&staged)?;
    let mut package = staged.package.as_deref().unwrap().clone();
    let mut drawing = package.get(&part)?;
    let index = drawing
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(anchor) if group_id(anchor) == Some(id)))
        .ok_or("図形グループが見つかりません")?;
    let Node::Element(removed) = drawing.children.remove(index) else {
        unreachable!()
    };
    let ids = drawing_object_ids(&removed);
    super::shapes::detach_removed_connections(&mut drawing, &ids);
    let mut removed_values = BTreeSet::new();
    drawing_attribute_values(&removed, &mut removed_values);
    remove_unused_drawing_assets(
        &mut package,
        &part,
        &removed_values,
        &drawing,
        &["image", "chart"],
    )?;
    package.put(&part, &drawing);
    let mut next = super::reload_sheet_edit(&staged, package)?;
    next.dirty = true;
    Ok(next)
}

fn drawing_attribute_values<'a>(element: &'a Element, values: &mut BTreeSet<&'a str>) {
    values.extend(element.attrs.iter().map(|(_, value)| value.as_str()));
    for child in element.elements() {
        drawing_attribute_values(child, values);
    }
}

fn drawing_asset_ids(drawing: &Element, relationships: &Element) -> Vec<String> {
    let mut values = BTreeSet::new();
    drawing_attribute_values(drawing, &mut values);
    relationships
        .elements()
        .filter_map(|relation| relation.attr("Id"))
        .filter(|id| values.contains(id))
        .map(str::to_owned)
        .collect()
}

pub(super) fn remove_unused_drawing_assets(
    package: &mut Package,
    part: &str,
    previous_ids: &BTreeSet<&str>,
    remaining: &Element,
    kinds: &[&str],
) -> Result<()> {
    if previous_ids.is_empty() {
        return Ok(());
    }
    let path = relpath(part);
    if !package.parts.contains_key(&path) {
        return Ok(());
    }
    let mut relationships = package.get(&path)?;
    let mut retained_values = BTreeSet::new();
    drawing_attribute_values(remaining, &mut retained_values);
    let mut ids = BTreeSet::new();
    let mut targets = Vec::new();
    let namespace = relationships.namespace_uri().map(str::to_owned);
    let is_relationship =
        |e: &Element| e.local() == "Relationship" && e.namespace_uri() == namespace.as_deref();
    for relation in relationships.elements().filter(|e| is_relationship(e)) {
        let Some(id) = relation.attr("Id") else {
            continue;
        };
        if !previous_ids.contains(id)
            || retained_values.contains(id)
            || !relation
                .attr("Type")
                .and_then(|kind| kind.rsplit('/').next())
                .is_some_and(|kind| kinds.contains(&kind))
        {
            continue;
        }
        if relation.attr("TargetMode") != Some("External") {
            let target = relation
                .attr("Target")
                .ok_or("削除する描画の参照先がありません")?;
            targets.push(resolve_part(part, target)?);
        }
        ids.insert(id.to_owned());
    }
    if ids.is_empty() {
        return Ok(());
    }
    relationships.children.retain(|node| {
        !matches!(node, Node::Element(relation)
        if is_relationship(relation) && relation.attr("Id").is_some_and(|id| ids.contains(id)))
    });
    if relationships.namespace_uri()
        == Some("http://schemas.openxmlformats.org/package/2006/relationships")
        && relationships.local() == "Relationships"
        && relationships
            .attrs
            .iter()
            .all(|(key, _)| key == "xmlns" || key.starts_with("xmlns:"))
        && relationships
            .children
            .iter()
            .all(|node| matches!(node, Node::Text(text) if text.trim().is_empty()))
    {
        package.parts.remove(&path);
    } else {
        package.put(&path, &relationships);
    }
    crate::sheet_delete::prune_parts(package, targets, None)
}

pub(super) struct ChartPartNames {
    root_relationship_namespace: bool,
    drawing_id: String,
    drawing_target: String,
    drawing: String,
    charts: Vec<ChartPartLink>,
}

struct ChartPartLink {
    id: String,
    target: String,
    part: String,
    frame_id: Option<u32>,
    frame_number: Option<u32>,
}

impl ChartPartNames {
    pub(super) fn read(source: &Package, part: &str, charts: &[Chart]) -> Option<Self> {
        if charts.is_empty() {
            return None;
        }
        let root = source.get(part).ok()?;
        let drawing_id = root.child_in_vocabulary("drawing")?.attr("r:id")?;
        let relations = source.get(&relpath(part)).ok()?;
        let drawing = drawing_target_in(&relations, part, drawing_id, "drawing").ok()?;
        let drawing_target = relations
            .elements()
            .find(|relation| relation.attr("Id") == Some(drawing_id))?
            .attr("Target")?;
        let relations = source.get(&relpath(&drawing)).ok()?;
        let drawing_root = source.get(&drawing).ok()?;
        if drawing == part
            || relations.local() != "Relationships"
            || relations.namespace_uri() != Some(PACKAGE_REL)
        {
            return None;
        }
        let mut ids = BTreeSet::new();
        let mut targets = std::collections::BTreeMap::new();
        for rel in relations
            .elements()
            .filter(|rel| rel.local() == "Relationship" && rel.namespace_uri() == Some(PACKAGE_REL))
        {
            let Some(id) = rel.attr("Id") else { continue };
            if !ids.insert(id) {
                return None;
            }
            if let Ok(target) = resolve_drawing_link(rel, &drawing, "chart") {
                targets
                    .entry(target)
                    .and_modify(|value| *value = None)
                    .or_insert(Some((id, rel.attr("Target")?)));
            }
        }
        let mut frames = std::collections::BTreeMap::new();
        for frame in drawing_root
            .elements()
            .filter_map(|anchor| anchor.child("graphicFrame"))
        {
            let id = frame
                .child("graphic")
                .and_then(|graphic| graphic.child("graphicData"))
                .and_then(|data| data.child_ns("chart", C))
                .and_then(|chart| chart.attr("r:id"));
            if let Some(id) = id {
                frames
                    .entry(id)
                    .and_modify(|value| *value = None)
                    .or_insert(Some(frame));
            }
        }
        let mut seen = BTreeSet::new();
        let charts = charts
            .iter()
            .map(|chart| {
                let chart_part = chart.source_part.as_deref()?;
                if chart_part == drawing || chart_part == part || !seen.insert(chart_part) {
                    return None;
                }
                let (id, target) = targets.get(chart_part).copied().flatten()?;
                let frame = frames.get(id).copied().flatten();
                let props = frame.and_then(|frame| frame.child("nvGraphicFramePr")?.child("cNvPr"));
                let frame_id = props
                    .and_then(|props| props.attr("id")?.parse().ok())
                    .filter(|&id| id > 0);
                // Only the generated name pattern can be regenerated by XLS.
                let frame_number = props
                    .and_then(|props| {
                        props
                            .attr("name")?
                            .strip_prefix("Wxele Chart ")?
                            .parse()
                            .ok()
                    })
                    .filter(|&number| number > 0);
                Some(ChartPartLink {
                    id: id.into(),
                    target: target.into(),
                    part: chart_part.into(),
                    frame_id,
                    frame_number,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            root_relationship_namespace: root.attr("xmlns:r") == Some(R),
            drawing_id: drawing_id.into(),
            drawing_target: drawing_target.into(),
            drawing,
            charts,
        })
    }
}

pub(super) fn write_with_part_names(
    p: &mut Package,
    root: &mut Element,
    (sheet, sheets): (&Sheet, &[Sheet]),
    part: &str,
    sheet_index: usize,
    names: Option<&ChartPartNames>,
    xls_header_picture_groups: &[Vec<u8>],
) -> Result<()> {
    if names.is_some_and(|names| names.root_relationship_namespace) {
        root.ensure_namespace("r", R);
    }
    write_group_placements(p, part, root, sheet)?;
    refresh_grouped_chart_parts(p, sheet, sheets)?;
    let originals = read(p, part, root, sheet);
    let original_pictures = super::pictures::read(p, part, root, sheet).0;
    let mut removed_picture_ids = original_pictures
        .iter()
        .filter_map(|pic| pic.source_id.as_ref())
        .filter(|id| {
            !sheet
                .pictures
                .iter()
                .any(|pic| pic.source_id.as_ref() == Some(id))
        })
        .cloned()
        .collect::<Vec<_>>();
    let mut removed_shape_ids = super::shapes::read(p, part, root, sheet)
        .0
        .into_iter()
        .filter_map(|s| s.source_id)
        .filter(|id| {
            !sheet
                .shapes
                .iter()
                .any(|s| s.source_id.as_ref() == Some(id))
        })
        .collect::<Vec<_>>();
    if sheet.charts.is_empty()
        && sheet.pictures.is_empty()
        && sheet.shapes.is_empty()
        && removed_picture_ids.is_empty()
        && removed_shape_ids.is_empty()
        && originals.is_empty()
        && (!sheet.source_drawings_supported || sheet.source_drawing_count == 0)
    {
        return Ok(());
    }
    let mut rels = p.get(&relpath(part)).unwrap_or_else(|_| relationships());
    let drawing = if let Some(reference) = root.child_in_vocabulary("drawing") {
        let rid = reference.attr("r:id").ok_or("描画の参照IDがありません")?;
        drawing_target_in(&rels, part, rid, "drawing")?
    } else {
        let rid = names
            .map(|names| names.drawing_id.clone())
            .unwrap_or_else(|| {
                std::iter::once("wxeleDrawing".to_owned())
                    .chain((1..).map(|index| format!("wxeleDrawing{index}")))
                    .find(|id| {
                        !rels
                            .elements()
                            .any(|element| element.attr("Id") == Some(id))
                    })
                    .unwrap()
            });
        let drawing = names.map(|names| names.drawing.clone()).unwrap_or_else(|| {
            (0..)
                .map(|n| {
                    if n == 0 {
                        format!("xl/drawings/wxele-drawing{sheet_index}.xml")
                    } else {
                        format!("xl/drawings/wxele-drawing{sheet_index}-{n}.xml")
                    }
                })
                .find(|part| !p.parts.contains_key(part))
                .unwrap()
        });
        if p.parts.contains_key(&drawing)
            || rels
                .elements()
                .any(|relation| relation.attr("Id") == Some(&rid))
        {
            return Err("グラフの描画先が重複しています".into());
        }
        let target = names.map_or_else(
            || format!("/{drawing}"),
            |names| names.drawing_target.clone(),
        );
        rels.push(
            rels.new_child("Relationship")
                .with("Id", &rid)
                .with("Type", &format!("{R}/drawing"))
                .with("Target", &target),
        );
        let reference = root.new_child("drawing").with("r:id", &rid);
        super::xlsx::replace_ordered(root, reference);
        drawing
    };
    let mut draw = p.get(&drawing).unwrap_or_else(|_| {
        Element::new("xdr:wsDr")
            .with(
                "xmlns:xdr",
                "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing",
            )
            .with(
                "xmlns:a",
                "http://schemas.openxmlformats.org/drawingml/2006/main",
            )
    });
    let mut dr = p
        .get(&relpath(&drawing))
        .unwrap_or_else(|_| relationships());
    let previous_asset_ids = drawing_asset_ids(&draw, &dr);
    if sheet.source_drawings_supported {
        // Geometry is already edited. Re-parsing a source anchor against the new
        // dimensions can collapse it, so identify deleted supported objects by
        // their original XML IDs rather than by whether they still render.
        for node in draw.elements() {
            if let Some(id) = node
                .child("pic")
                .and_then(|p| p.child("nvPicPr"))
                .and_then(|p| p.child("cNvPr"))
                .and_then(|p| p.attr("id"))
                && !sheet
                    .pictures
                    .iter()
                    .any(|p| p.source_id.as_deref() == Some(id))
            {
                removed_picture_ids.push(id.to_string());
            }
            if let Some(id) = node
                .child("sp")
                .or_else(|| node.child("cxnSp"))
                .and_then(|p| p.child("nvSpPr").or_else(|| p.child("nvCxnSpPr")))
                .and_then(|p| p.child("cNvPr"))
                .and_then(|p| p.attr("id"))
                && !sheet
                    .shapes
                    .iter()
                    .any(|p| p.source_id.as_deref() == Some(id))
            {
                removed_shape_ids.push(id.to_string());
            }
        }
    }
    // Keep the source stacking position even when earlier anchors are removed.
    let mut ordering = draw
        .elements()
        .enumerate()
        .filter_map(|(index, anchor)| {
            let id = anchor
                .child("grpSp")?
                .child("nvGrpSpPr")?
                .child("cNvPr")?
                .attr("id")?;
            Some((id.to_string(), index as u32))
        })
        .collect::<BTreeMap<_, _>>();
    let existing_parts = originals
        .iter()
        .filter_map(|c| c.source_part.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let unbound = |c: &Chart| {
        c.source_part
            .as_ref()
            .is_none_or(|part| !existing_parts.contains(part))
    };
    let removed = originals
        .iter()
        .filter(|old| {
            !sheet.charts.iter().any(|c| {
                c.source_part == old.source_part
                    || (unbound(c) && !c.id.is_empty() && c.id == old.id)
            })
        })
        .filter_map(|c| c.source_part.as_ref())
        .collect::<Vec<_>>();
    let removed_ids = dr
        .elements()
        .filter(|r| {
            r.attr("Target")
                .and_then(|t| resolve_part(&drawing, t).ok())
                .as_ref()
                .is_some_and(|part| removed.contains(&part))
        })
        .filter_map(|r| r.attr("Id").map(String::from))
        .collect::<Vec<_>>();
    let original_object_ids = drawing_object_ids(&draw);
    draw.children.retain(|node| {
        let Node::Element(e) = node else {
            return true;
        };
        let mut charts = vec![];
        if e.child("grpSp").is_none() {
            e.all("chart", &mut charts);
        }
        !charts.iter().any(|c| {
            c.attr("r:id")
                .is_some_and(|id| removed_ids.iter().any(|r| r == id))
        })
    });
    let retained_chart_ids = draw
        .elements()
        .filter_map(|node| node.child("grpSp"))
        .flat_map(|group| {
            let mut charts = Vec::new();
            group.all("chart", &mut charts);
            charts
        })
        .filter_map(|chart| chart.attr("r:id"))
        .collect::<std::collections::BTreeSet<_>>();
    dr.children.retain(|node|!matches!(node,Node::Element(e)if e.attr("Id").is_some_and(|id|removed_ids.iter().any(|r|r==id) && !retained_chart_ids.contains(id))));
    draw.children.retain(|node| !matches!(node, Node::Element(e)
        if e.child("pic").and_then(|p| p.child("nvPicPr")).and_then(|p| p.child("cNvPr"))
            .and_then(|p| p.attr("id")).is_some_and(|id| removed_picture_ids.iter().any(|removed| removed == id))));
    draw.children.retain(|node| {
        !matches!(node, Node::Element(e)
        if e.child("sp").or_else(||e.child("cxnSp"))
            .and_then(|s|s.child("nvSpPr").or_else(||s.child("nvCxnSpPr")))
            .and_then(|s|s.child("cNvPr")).and_then(|p|p.attr("id"))
            .is_some_and(|id| removed_shape_ids.iter().any(|removed| removed == id)))
    });
    let remaining_object_ids = drawing_object_ids(&draw);
    let removed_objects = original_object_ids
        .difference(&remaining_object_ids)
        .copied()
        .collect();
    super::shapes::detach_removed_connections(&mut draw, &removed_objects);
    draw.ensure_namespace(
        "xdr",
        "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing",
    );
    draw.ensure_namespace("a", "http://schemas.openxmlformats.org/drawingml/2006/main");
    // Existing imported chart anchors remain untouched. Newly added charts get stable wxele part names.
    for (i, chart) in sheet.charts.iter().enumerate() {
        if matches!(chart.kind.as_str(), "円" | "ドーナツ")
            && (chart.pie.first_angle > 360 || !(1..=90).contains(&chart.pie.hole_size))
        {
            return Err("円グラフの角度または穴の大きさが不正です".into());
        }
        let rebound = if unbound(chart) {
            originals
                .iter()
                .find(|old| !chart.id.is_empty() && old.id == chart.id)
                .and_then(|c| c.source_part.as_ref())
        } else {
            None
        };
        if let Some(source) = chart
            .source_part
            .as_ref()
            .filter(|part| existing_parts.contains(*part))
            .or(rebound)
        {
            {
                let restore = chart.source_xml.as_ref().filter(|_| {
                    chart.edits.restore_source
                        && (rebound.is_none() || matches!(chart.kind.as_str(), "散布図" | "バブル"))
                });
                let mut xml = if let Some(bytes) = restore {
                    super::xml::parse(bytes)?
                } else {
                    p.get(source)?
                };
                let mut changed =
                    restore.is_some_and(|bytes| p.parts.get(source) != Some(bytes.as_ref()));
                changed |= patch_chart_xml(&mut xml, sheet, sheets, chart, rebound.is_some())?;
                if changed {
                    p.put(source, &xml);
                }
            }
            {
                if chart
                    .anchor
                    .as_ref()
                    .is_some_and(|placement| placement.bounds(sheet).is_none())
                {
                    return Err("グラフの配置またはサイズが不正です".into());
                }
                let rid = dr
                    .elements()
                    .find(|e| {
                        e.attr("Target")
                            .and_then(|t| resolve_part(&drawing, t).ok())
                            .as_ref()
                            == Some(source)
                    })
                    .and_then(|e| e.attr("Id"))
                    .map(String::from);
                if let Some(rid) = rid {
                    for node in draw.elements_mut() {
                        let mut charts = vec![];
                        node.all("chart", &mut charts);
                        if !charts.iter().any(|c| c.attr("r:id") == Some(&rid)) {
                            continue;
                        }
                        let mut ids = vec![];
                        node.all("cNvPr", &mut ids);
                        if let Some(id) = ids.first().and_then(|e| e.attr("id")) {
                            ordering.insert(id.to_string(), chart.z_order);
                        }
                        if let Some(placement) = &chart.anchor
                            && read_anchor(node, sheet).as_ref() != Some(placement)
                        {
                            replace_drawing_anchor_geometry(node, placement);
                        }
                        set_drawing_skip_print(node, chart.skip_print);
                    }
                }
            }
            continue;
        }
        let placement = chart.placement(sheet, i);
        if placement.bounds(sheet).is_none() {
            return Err("グラフの配置またはサイズが不正です".into());
        }
        let link = names.and_then(|names| names.charts.get(i));
        let chart_part = link.map(|link| link.part.clone()).unwrap_or_else(|| {
            (0..)
                .map(|n| format!("xl/charts/wxele-chart{sheet_index}-{n}.xml"))
                .find(|n| !p.parts.contains_key(n))
                .unwrap()
        });
        let chart_rid = link.map(|link| link.id.clone()).unwrap_or_else(|| {
            (0..)
                .map(|n| format!("wxeleChart{n}"))
                .find(|id| !dr.elements().any(|e| e.attr("Id") == Some(id)))
                .unwrap()
        });
        if p.parts.contains_key(&chart_part)
            || dr
                .elements()
                .any(|relation| relation.attr("Id") == Some(&chart_rid))
        {
            return Err("グラフの保存先が重複しています".into());
        }
        let target = link.map_or_else(|| format!("/{chart_part}"), |link| link.target.clone());
        let mut xml = if let Some(bytes) = &chart.source_xml {
            let mut xml = super::xml::parse(bytes)?;
            patch_chart_xml(&mut xml, sheet, sheets, chart, false)?;
            if link.is_none() {
                set_chart_identity(&mut xml, &chart.id);
            }
            xml
        } else {
            chart_xml(sheet, sheets, chart)?
        };
        if !chart.xls_header_pictures.is_empty() {
            let mut images = Sheet::new(&sheet.name);
            images.header_images = super::xls_print::header_pictures::convert(
                xls_header_picture_groups,
                &chart.xls_header_pictures,
            )
            .ok_or(
                "XLS グラフのヘッダー／フッター画像の書式を保持するには XLS 形式で保存してください",
            )?
            .into_iter()
            .collect();
            xml.set("xmlns:r", R);
            let settings = xml
                .child_ns_mut("printSettings", C)
                .ok_or("グラフのヘッダー／フッター画像に印刷設定がありません")?;
            super::xlsx_header_images::write(p, &chart_part, settings, &images)?;
        }
        p.put(&chart_part, &xml);
        add_type(
            p,
            &format!("/{chart_part}"),
            "application/vnd.openxmlformats-officedocument.drawingml.chart+xml",
        )?;
        dr.push(
            Element::new("Relationship")
                .with("Id", &chart_rid)
                .with("Type", &format!("{R}/chart"))
                .with("Target", &target),
        );
        let mut existing_ids = vec![];
        draw.all("cNvPr", &mut existing_ids);
        let frame_id = link
            .and_then(|link| link.frame_id)
            .into_iter()
            .chain(1u32..)
            .find(|id| {
                !existing_ids
                    .iter()
                    .any(|e| e.attr("id").and_then(|s| s.parse::<u32>().ok()) == Some(*id))
            })
            .ok_or("グラフIDを割り当てできません")?;
        let anchor = format!(
            "<xdr:twoCellAnchor xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>8</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:graphicFrame macro=\"\"><xdr:nvGraphicFramePr><xdr:cNvPr id=\"{}\" name=\"Wxele Chart {}\"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></xdr:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:r=\"{R}\" r:id=\"{chart_rid}\"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor>",
            sheet.extent().0 + 3 + i as u32 * 16,
            sheet.extent().0 + 18 + i as u32 * 16,
            frame_id,
            link.and_then(|link| link.frame_number)
                .map_or(i + 1, |number| number as usize)
        );
        let mut frame = super::xml::parse(anchor.as_bytes())?
            .child("graphicFrame")
            .cloned()
            .ok_or("グラフの枠を作成できません")?;
        if chart.hidden
            && let Some(props) = frame
                .child_mut("nvGraphicFramePr")
                .and_then(|props| props.child_mut("cNvPr"))
        {
            props.set("hidden", "1");
        }
        let mut anchor = anchor_xml(&placement, frame);
        set_drawing_skip_print(&mut anchor, chart.skip_print);
        draw.push(anchor);
        ordering.insert(frame_id.to_string(), chart.z_order);
    }
    ordering.extend(super::shapes::append(p, &mut draw, &dr, &drawing, sheet)?);
    ordering.extend(super::pictures::append(
        p, &mut draw, &mut dr, sheet, &drawing,
    )?);
    let mut index = 0u32;
    let mut ordered = std::mem::take(&mut draw.children)
        .into_iter()
        .map(|node| {
            let mut key = index;
            if let Node::Element(e) = &node {
                let mut ids = vec![];
                e.all("cNvPr", &mut ids);
                key = ids
                    .first()
                    .and_then(|e| e.attr("id"))
                    .and_then(|id| ordering.get(id))
                    .copied()
                    .unwrap_or(index);
                index += 1;
            }
            (key, node)
        })
        .collect::<Vec<_>>();
    ordered.sort_by_key(|(key, _)| *key);
    draw.children = ordered.into_iter().map(|(_, node)| node).collect();
    p.put(&relpath(part), &rels);
    p.put(&drawing, &draw);
    p.put(&relpath(&drawing), &dr);
    remove_unused_drawing_assets(
        p,
        &drawing,
        &previous_asset_ids.iter().map(String::as_str).collect(),
        &draw,
        &["image", "chart"],
    )?;
    if !removed.is_empty() {
        crate::sheet_delete::prune_parts(p, removed.into_iter().cloned(), None)?;
    }
    add_type(
        p,
        &format!("/{drawing}"),
        "application/vnd.openxmlformats-officedocument.drawing+xml",
    )?;
    Ok(())
}
pub(super) fn write_chart_sheet_chart(
    package: &mut Package,
    part: &str,
    root: &Element,
    sheet: &Sheet,
    sheets: &[Sheet],
) -> Result<()> {
    let originals = read(package, part, root, sheet);
    let serialize = |charts: &[Chart]| serde_json::to_vec(charts).map_err(|e| e.to_string());
    let identical = serialize(&sheet.charts)? == serialize(&originals)?;
    if identical && !sheet.charts.iter().any(|chart| chart.kind == "バブル") {
        return Ok(());
    }
    let ([chart], [original]) = (sheet.charts.as_slice(), originals.as_slice()) else {
        return Err("専用グラフシートではグラフの追加・削除はできません".into());
    };
    let source = original
        .source_part
        .as_deref()
        .ok_or("グラフの参照元がありません")?;
    if chart.source_part.as_deref() != Some(source)
        || chart.id != original.id
        || chart.anchor != original.anchor
        || chart.z_order != original.z_order
        || chart.skip_print != original.skip_print
    {
        return Err("専用グラフシートのグラフの配置や参照先は変更できません".into());
    }
    if sheets
        .iter()
        .filter(|other| !std::ptr::eq(*other, sheet))
        .any(|other| {
            other
                .charts
                .iter()
                .chain(other.grouped_charts.iter().map(|member| &member.chart))
                .any(|other| other.source_part.as_deref() == Some(source))
        })
    {
        if identical {
            return Ok(());
        }
        return Err("複数のシートで共有されているグラフは変更できません".into());
    }
    let restore = chart
        .source_xml
        .as_ref()
        .filter(|_| chart.edits.restore_source);
    let mut xml = if let Some(bytes) = restore {
        super::xml::parse(bytes)?
    } else {
        package.get(source)?
    };
    let mut changed =
        restore.is_some_and(|bytes| package.parts.get(source) != Some(bytes.as_ref()));
    changed |= patch_chart_xml(&mut xml, sheet, sheets, chart, false)?;
    if !changed && restore.is_none() && !identical {
        return Err("専用グラフシートの変更を保存できません".into());
    }
    if changed {
        package.put(source, &xml);
    }
    Ok(())
}

pub(super) fn patch_chart_xml(
    xml: &mut Element,
    sheet: &Sheet,
    sheets: &[Sheet],
    chart: &Chart,
    rebound: bool,
) -> Result<bool> {
    let mut changed = update_plot_manual_layout(xml, chart, rebound)?;
    changed |= update_plot_paint(xml, chart, rebound)?;
    changed |= update_chart_area_paint(xml, chart, rebound)?;
    changed |= update_chart_data_visibility(xml, chart, rebound)?;
    changed |= update_radar_style(xml, chart, rebound)?;
    if chart.kind == "バブル" {
        let labels_changed = axis_label_format_changed(&chart.edits);
        if labels_changed {
            update_axis_label_format(xml, chart, false)?;
        }
        let titles_changed = axis_titles_changed(&chart.edits);
        if titles_changed {
            update_axis_titles(xml, chart, false)?;
        }
        let axes_changed = chart.edits.axes
            || chart.edits.scale
            || chart.edits.axis_display
            || chart.edits.axis_number_format
            || chart.edits.axis_display_units.contains(&true)
            || chart.edits.scatter_y_line.contains(&true);
        if axes_changed {
            update_axes(
                xml,
                chart,
                chart.edits.scale,
                chart.edits.axis_display,
                false,
            )?;
        }
        let x_axis_changed =
            chart.edits.category_labels || chart.edits.scatter_x_line.contains(&true);
        if x_axis_changed {
            update_category_labels(
                xml,
                chart,
                sheet,
                sheets,
                false,
                chart.edits.category_labels,
            )?;
        }
        if chart.edits.major_unit {
            update_major_unit(xml, chart)?;
        }
        if chart.edits.crossing {
            update_crossing(xml, chart)?;
        }
        if chart.edits.title || rebound {
            update_title(xml, chart)?;
        }
        let layout_changed = update_chart_title_layout(
            xml,
            chart,
            chart.edits.title_position,
            chart.edits.title_overlay,
        );
        if !chart.edits.series.is_empty() {
            let group = xml
                .child_mut("chart")
                .and_then(|root| root.child_mut("plotArea"))
                .and_then(|plot| plot.child_mut("bubbleChart"))
                .ok_or("グラフ系列がありません")?;
            changed |= update_chart_series_edits(group, chart, sheet, false)?;
        }
        let cache_changed = xml.child_mut("chart").is_some_and(|root| {
            let text_changed = refresh_chart_text_caches(root, sheets);
            let series_changed = root
                .child_mut("plotArea")
                .is_some_and(|plot| refresh_plot_caches(plot, sheet, sheets, false));
            text_changed || series_changed
        });
        let legend_changed = legend_changed(&chart.edits) || rebound;
        if legend_changed {
            update_legend(xml, chart, rebound)?;
        }
        return Ok(changed
            || labels_changed
            || titles_changed
            || axes_changed
            || x_axis_changed
            || chart.edits.major_unit
            || chart.edits.crossing
            || chart.edits.title
            || rebound
            || layout_changed
            || cache_changed
            || legend_changed);
    }
    changed |= update_chart_line_overlays(xml, chart, rebound)?;
    if up_down_bars_changed(&chart.edits) || rebound && chart.up_down_bars.is_some() {
        update_up_down_bars(xml, chart)?;
        changed = true;
    }
    if chart.edits.title || rebound {
        update_title(xml, chart)?;
        changed = true;
    }
    changed |= update_chart_title_layout(
        xml,
        chart,
        chart.edits.title_position,
        chart.edits.title_overlay,
    );
    changed |= update_chart_grouping(xml, chart, rebound)?;
    let regenerate_series =
        rebound && chart.kind != "散布図" && chart.pie.doughnut_rings.is_empty();
    let regenerated = if regenerate_series {
        Some(chart_xml(sheet, sheets, chart)?)
    } else {
        None
    };
    let mut active_series = None;
    if chart.edits.series_order.is_some()
        && !rebound
        && xml
            .child("chart")
            .and_then(|c| c.child("plotArea"))
            .is_some_and(|p| {
                p.elements()
                    .filter(|e| e.local().ends_with("Chart"))
                    .count()
                    != 1
            })
    {
        return Err("組み合わせグラフの系列構成は未対応です".into());
    }
    if let Some(group) = xml
        .child_mut("chart")
        .and_then(|c| c.child_mut("plotArea"))
        .and_then(|p| {
            p.child_mut(match chart.kind.as_str() {
                "円" => "pieChart",
                "ドーナツ" => "doughnutChart",
                "折れ線" => "lineChart",
                "面" => "areaChart",
                "レーダー" => "radarChart",
                "散布図" => "scatterChart",
                _ => "barChart",
            })
        })
    {
        if let Some(generated) = regenerated
            .as_ref()
            .and_then(|xml| xml.child("chart"))
            .and_then(|c| c.child("plotArea"))
            .and_then(|p| p.child(group.local()))
        {
            let pos = group
                .children
                .iter()
                .position(|n| matches!(n,Node::Element(e) if e.local()=="ser"))
                .unwrap_or(0);
            group.remove("ser");
            group.children.splice(
                pos..pos,
                generated
                    .elements()
                    .filter(|e| e.local() == "ser")
                    .cloned()
                    .map(Node::Element),
            );
            changed = true;
        } else if let Some(order) = &chart.edits.series_order {
            active_series = Some(rebuild_series(group, sheet, chart, order, None)?);
            changed = true;
        }
        changed |= append_doughnut_rings(group, sheet, chart)?;
        if chart.edits.range || regenerate_series {
            update_range(group, sheet, &chart.range)?;
            changed = true;
        }
        changed |= write_pie_ring_ranges(group, sheet, chart, None)?;
        changed |= write_pie_ring_names(group, sheet, chart)?;
        changed |= update_chart_series_edits(group, chart, sheet, regenerate_series)?;
        if matches!(chart.kind.as_str(), "円" | "ドーナツ") {
            changed |= pie_option(group, "firstSliceAng", chart.pie.first_angle, 0);
            changed |= write_all_pie_labels(group, chart);
            changed |= write_pie_custom_labels(group, chart);
            changed |= write_pie_explosion(group, chart);
            changed |= write_all_pie_leaders(group, chart);
        }
        if chart.kind == "ドーナツ" {
            changed |= pie_option(group, "holeSize", chart.pie.hole_size as u16, 10);
        }
    } else if chart.edits.range {
        return Err("編集するグラフ系列がありません".into());
    }
    if let Some(active) = active_series {
        prune_chart_legend_entries(xml, &active);
    }
    if chart.edits.axes
        || chart.edits.scale
        || chart.edits.axis_display
        || chart.edits.axis_number_format
        || chart.edits.axis_display_units.contains(&true)
        || chart.edits.scatter_y_line.into_iter().any(|edited| edited)
        || rebound
    {
        update_axes(
            xml,
            chart,
            chart.edits.scale || rebound,
            chart.edits.axis_display || rebound,
            false,
        )?;
        changed = true;
    }
    if chart.edits.major_unit || rebound {
        update_major_unit(xml, chart)?;
        changed = true;
    }
    if axis_label_format_changed(&chart.edits) || rebound {
        update_axis_label_format(xml, chart, rebound)?;
        changed = true;
    }
    if chart.edits.crossing || rebound {
        update_crossing(xml, chart)?;
        changed = true;
    }
    let write_category = category_axis_settings_changed(chart) || rebound;
    if write_category || chart.edits.scatter_x_line.contains(&true) {
        update_category_labels(xml, chart, sheet, sheets, false, write_category)?;
        changed = true;
    }
    if axis_titles_changed(&chart.edits) || rebound {
        update_axis_titles(xml, chart, rebound)?;
        changed = true;
    }
    if let Some(root) = xml.child_mut("chart") {
        changed |= refresh_chart_text_caches(root, sheets);
        if let Some(plot) = root.child_mut("plotArea") {
            changed |= refresh_plot_caches(plot, sheet, sheets, false);
        }
    }
    if legend_changed(&chart.edits) || rebound {
        update_legend(xml, chart, rebound)?;
        changed = true;
    }
    Ok(changed)
}
fn append_doughnut_rings(group: &mut Element, sheet: &Sheet, chart: &Chart) -> Result<bool> {
    for &index in &chart.edits.pie_added_rings {
        let ring = index
            .checked_sub(1)
            .and_then(|index| chart.pie.doughnut_rings.get(index))
            .ok_or("追加するドーナツ系列がありません")?;
        if group
            .elements()
            .filter(|element| element.local() == "ser")
            .count()
            != index
        {
            return Err("ドーナツ系列の構成が変更されました".into());
        }
        let next = |tag| {
            group
                .elements()
                .filter(|element| element.local() == "ser")
                .filter_map(|series| series.child(tag)?.attr("val")?.parse::<u32>().ok())
                .max()
                .unwrap_or(0)
                .checked_add(1)
                .ok_or("ドーナツ系列番号が上限に達しました")
        };
        let series = doughnut_series(group, sheet, ring, [next("idx")?, next("order")?])?;
        insert_doughnut_series(group, series);
    }
    Ok(!chart.edits.pie_added_rings.is_empty())
}

fn doughnut_series(
    group: &Element,
    sheet: &Sheet,
    ring: &DoughnutRing,
    indices: [u32; 2],
) -> Result<Element> {
    let mut series = group.new_child("ser");

    for (tag, number) in [("idx", indices[0]), ("order", indices[1])] {
        series.push(series.new_child(tag).with("val", &number.to_string()));
    }
    write_chart_series_name(&mut series, sheet, &ring.name, ring.name_cell.as_deref())?;
    if let Some(fill) = ring
        .gradients
        .series
        .as_ref()
        .map(ChartFillGradient::to_shape_xml)
        .or_else(|| ring.color.map(marker_paint))
    {
        let mut paint = series.new_child("spPr");
        paint.push(fill);
        series.push(paint);
    }
    if let Some(outline) = &ring.outlines.series {
        write_filled_series_outline(&mut series, outline);
    }
    if ring.explosion != 0 {
        set_pie_explosion(&mut series, Some(ring.explosion));
    }
    for point in ring
        .point_colors
        .keys()
        .chain(ring.point_explosions.keys())
        .chain(ring.outlines.points.keys())
        .chain(ring.gradients.points.keys())
        .copied()
        .collect::<BTreeSet<_>>()
    {
        let mut element = series.new_child("dPt");
        element.push(element.new_child("idx").with("val", &point.to_string()));
        set_pie_explosion(&mut element, ring.point_explosions.get(&point).copied());
        if let Some(fill) = ring
            .gradients
            .points
            .get(&point)
            .map(ChartFillGradient::to_shape_xml)
            .or_else(|| ring.point_colors.get(&point).copied().map(marker_paint))
        {
            let mut paint = element.new_child("spPr");
            paint.push(fill);
            element.push(paint);
        }
        if let Some(outline) = ring.outlines.points.get(&point) {
            if element.child("spPr").is_none() {
                element.push(element.new_child("spPr"));
            }
            write_filled_series_outline(&mut element, outline);
        }
        series.push(element);
    }
    update_series_range(
        &mut series,
        sheet,
        ring.range
            .as_deref()
            .ok_or("ドーナツ系列の範囲がありません")?,
    )?;
    Ok(series)
}

pub(super) fn axis_label_format_changed(edits: &ChartEdits) -> bool {
    edits.axis_label_rotation.contains(&true)
        || edits.axis_label_size.contains(&true)
        || edits.axis_label_text.into_iter().any(LegendTextEdits::any)
}

fn axis_titles_changed(edits: &ChartEdits) -> bool {
    edits
        .axis_titles
        .into_iter()
        .chain(edits.axis_title_positions)
        .chain(edits.axis_title_overlays)
        .any(|edited| edited)
}

fn legend_changed(edits: &ChartEdits) -> bool {
    edits.legend_text.any()
        || !edits.legend_points_hidden.is_empty()
        || edits
            .series
            .values()
            .any(|series| series.legend_hidden.is_some())
        || edits.legend
        || edits.legend_position
        || edits.legend_layout.is_some()
        || edits.legend_relative_offsets.is_some()
        || edits.legend_paint.contains(&true)
        || edits.legend_shadow
        || edits.legend_line_dash
        || edits.legend_overlay
}

fn insert_doughnut_series(group: &mut Element, series: Element) {
    let index = group
        .children
        .iter()
        .rposition(|node| matches!(node, Node::Element(element) if element.local() == "ser"))
        .map_or(group.children.len(), |index| index + 1);
    group.children.insert(index, Node::Element(series));
}

pub(crate) fn new_doughnut_ring(
    chart: &Chart,
    range: String,
    package: Option<&Package>,
) -> Result<DoughnutRing> {
    let labels = if let Some(bytes) = &chart.source_xml {
        let root = super::xml::parse(bytes)?;
        let group = root
            .child("chart")
            .and_then(|chart| chart.child("plotArea"))
            .and_then(|plot| plot.child("doughnutChart"))
            .ok_or("ドーナツグラフがありません")?;
        let font_theme = package.and_then(chart_font_theme);
        let theme = package.map(super::shapes::theme).unwrap_or_default();
        read_styled_pie_labels(group, None, root.child_ns("txPr", C), font_theme.as_ref(), &theme)
    } else {
        PieLabels::default()
    };
    Ok(DoughnutRing {
        range: Some(range),
        name: format!("系列{}", chart.pie.doughnut_rings.len() + 2),
        labels,
        ..Default::default()
    })
}

/// Replace column references while retaining existing ring markup. Pie legend
/// indices address slices, so changing rings must not prune them as series IDs.
pub(crate) fn edit_pie_data_columns(
    chart: &Chart,
    sheet: &Sheet,
    sheets: &[Sheet],
    columns: &[String],
    package: Option<&Package>,
) -> Result<Vec<u8>> {
    let count = columns.len().checked_sub(1).ok_or("項目列がありません")?;
    let kind = match chart.kind.as_str() {
        "円" if count == 1 => "pieChart",
        "ドーナツ" if (1..=64).contains(&count) => "doughnutChart",
        _ => return Err("円は値列一つ、ドーナツは値列1〜64個を指定してください".into()),
    };
    let mut references = Vec::new();
    for column in &columns[1..] {
        references.push(chart_series_references_with_names(
            sheet,
            sheets,
            [&columns[0], column],
            false,
            &chart.named_references,
        )?);
    }
    let mut xml = super::xml::parse(
        chart
            .source_xml
            .as_deref()
            .ok_or("グラフの元データがありません")?,
    )?;
    let plot = xml
        .child_ns_mut("chart", C)
        .and_then(|chart| chart.child_ns_mut("plotArea", C))
        .ok_or("グラフのプロット領域がありません")?;
    if plot
        .elements()
        .filter(|node| node.namespace_uri() == Some(C) && node.local().ends_with("Chart"))
        .count()
        != 1
    {
        return Err("組み合わせグラフの全体範囲指定は未対応です".into());
    }
    let group = plot
        .child_ns_mut(kind, C)
        .ok_or("円・ドーナツグラフがありません")?;
    let originals: Vec<_> = group
        .elements()
        .filter(|node| node.namespace_uri() == Some(C) && node.local() == "ser")
        .cloned()
        .collect();
    if originals.is_empty() || originals.len() > 64 || kind == "pieChart" && originals.len() != 1 {
        return Err("元の円・ドーナツの系列構成が未対応です".into());
    }
    let mut used = BTreeSet::new();
    for member in &originals {
        let id = member
            .child_ns("idx", C)
            .and_then(|node| node.attr("val"))
            .and_then(|value| value.parse::<u32>().ok())
            .ok_or("系列番号が不正です")?;
        if !used.insert(id) {
            return Err("系列番号が重複しています".into());
        }
    }
    let mut members = Vec::new();
    for index in 0..count {
        let mut member = if let Some(original) = originals.get(index) {
            original.clone()
        } else {
            let id = (0..=u32::MAX)
                .find(|id| !used.contains(id))
                .ok_or("系列番号が不足しています")?;
            used.insert(id);
            let mut ring = new_doughnut_ring(chart, "A1:B1".into(), package)?;
            ring.name = format!("系列{}", index + 1);
            doughnut_series(group, sheet, &ring, [id, index as u32])?
        };
        if let Some(order) = member.child_ns_mut("order", C) {
            order.set("val", &index.to_string());
        } else {
            member.children.insert(
                1.min(member.children.len()),
                Node::Element(member.new_child("order").with("val", &index.to_string())),
            );
        }
        members.push(Node::Element(member));
    }
    let start = group
        .children
        .iter()
        .position(|node| {
            matches!(node, Node::Element(node)
        if node.namespace_uri() == Some(C) && node.local() == "ser")
        })
        .unwrap();
    group.children.retain(|node| {
        !matches!(node, Node::Element(node)
        if node.namespace_uri() == Some(C) && node.local() == "ser")
    });
    group.children.splice(start..start, members);
    let mut next = chart.clone();
    next.source_xml = Some(std::sync::Arc::new(xml.bytes()));
    for (index, references) in references.iter().enumerate() {
        // Keep the common namespace and formula-child validation.
        next.source_xml = Some(std::sync::Arc::new(edit_chart_series_references(
            &next, index, references,
        )?));
    }
    Ok(next.source_xml.unwrap().as_ref().clone())
}

pub(crate) fn rearrange_doughnut_ring(
    doc: &Document,
    sheet: usize,
    selection: (usize, bool),
    from: usize,
    to: Option<usize>,
) -> Result<Document> {
    let staged = super::materialize_sheet_edit(doc)?;
    let Content::Sheets(sheets) = &staged.content else {
        return Err("シートがありません".into());
    };
    let chart = sheets
        .get(sheet)
        .and_then(|sheet| sheet.chart_for_print(selection))
        .filter(|chart| chart.kind == "ドーナツ")
        .ok_or("ドーナツグラフがありません")?;
    let part = chart
        .source_part
        .as_deref()
        .ok_or("ドーナツグラフの参照元がありません")?;
    if selection.1 && !chart_part_is_unique(sheets, part) {
        return Err("共有グラフの系列は編集できません".into());
    }
    let mut package = staged
        .package
        .as_deref()
        .ok_or("グラフの参照元パッケージがありません")?
        .clone();
    let mut xml = package.get(part)?;
    let group = xml
        .child_mut("chart")
        .and_then(|chart| chart.child_mut("plotArea"))
        .and_then(|plot| plot.child_mut("doughnutChart"))
        .ok_or("ドーナツグラフがありません")?;
    let slots = group
        .children
        .iter()
        .enumerate()
        .filter_map(|(index, node)| {
            matches!(node, Node::Element(element) if element.local() == "ser").then_some(index)
        })
        .collect::<Vec<_>>();
    if slots.len() < 2 || slots.len() != chart.pie.doughnut_rings.len() + 1 {
        return Err("変更できるドーナツ系列がありません".into());
    }
    let first = *slots.get(from).ok_or("リングがありません")?;
    if let Some(to) = to {
        let second = *slots.get(to).ok_or("移動先のリングがありません")?;
        group.children.swap(first, second);
    } else {
        group.children.remove(first);
    }
    for (index, series) in group
        .elements_mut()
        .filter(|e| e.local() == "ser")
        .enumerate()
    {
        if let Some(order) = series.child_mut("order") {
            order.set("val", &index.to_string());
        }
    }
    package.put(part, &xml);
    super::reload_sheet_edit(&staged, package)
}

pub(crate) fn scatter_chart_xml(sheet: &Sheet, sheets: &[Sheet], chart: &Chart) -> Result<Element> {
    let bubble = chart.kind == "バブル";
    let mut xml = super::xml::parse(br#"
        <c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"
                      xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
          <c:chart><c:plotArea><c:layout/>
            <c:scatterChart><c:scatterStyle val="marker"/><c:axId val="10"/><c:axId val="20"/></c:scatterChart>
            <c:valAx><c:axId val="10"/><c:scaling><c:orientation val="minMax"/></c:scaling>
              <c:axPos val="b"/><c:crossAx val="20"/><c:crosses val="autoZero"/></c:valAx>
            <c:valAx><c:axId val="20"/><c:scaling><c:orientation val="minMax"/></c:scaling>
              <c:axPos val="l"/><c:crossAx val="10"/><c:crosses val="autoZero"/></c:valAx>
          </c:plotArea><c:plotVisOnly val="1"/></c:chart>
        </c:chartSpace>"#)?;
    let group = xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("scatterChart")
        .unwrap();
    if bubble {
        group.name = qualified(group, "bubbleChart");
        group.remove("scatterStyle");
    }
    if !(1..=64).contains(&chart.series.len()) {
        return Err("散布図は1〜64系列を指定してください".into());
    }
    let mut nodes = Vec::with_capacity(chart.series.len());
    for (index, meta) in chart.series.iter().enumerate() {
        let source = if index == 0 {
            Some(chart.range.as_str())
        } else {
            meta.range.as_deref()
        };
        let (first, x, last, y) = source
            .and_then(range)
            .filter(|(first, x, last, y)| x < y && last - first < 10_000)
            .ok_or("散布図の範囲にはX列とY列を含めてください")?;
        let mut series = group.new_child("ser");
        series.push(series.new_child("idx").with("val", &index.to_string()));
        series.push(series.new_child("order").with("val", &index.to_string()));
        let fields = if bubble {
            if y - x != 2 {
                return Err("バブルチャートには X・Y・サイズの3列を指定してください".into());
            }
            &[("xVal", x), ("yVal", x + 1), ("bubbleSize", y)][..]
        } else {
            &[("xVal", x), ("yVal", y)][..]
        };
        for &(name, column) in fields {
            let mut data = series.new_child(name);
            let mut reference = data.new_child("numRef");
            let mut formula = reference.new_child("f");
            formula.children.push(Node::Text(scatter_reference_formula(
                sheet,
                (first, column, last, column),
            )));
            reference.push(formula);
            refresh_reference_cache(&mut reference, sheet);
            data.push(reference);
            series.push(data);
        }
        update_series_details(
            &mut series,
            sheet,
            meta,
            !bubble,
            ChartSeriesEdits {
                name: true,
                color: true,
                line_width: !bubble,
                line_dash: !bubble,
                ..Default::default()
            },
        )?;
        if bubble {
            if let Some(outline) = &meta.fill_outline {
                write_filled_series_outline(&mut series, outline);
            }
            write_bar_points(&mut series, bar_point_styles(meta));
        } else {
            if let Some(marker) = &meta.marker {
                write_marker(&mut series, marker);
            }
            write_point_markers(&mut series, &meta.point_markers);
            for trendline in &meta.trendlines {
                append_series_trendline(&mut series, trendline)?;
            }
        }
        write_series_error_bars(&mut series, meta.x_error_bars.as_ref(), Some("x"), true);
        write_series_error_bars(&mut series, meta.error_bars.as_ref(), Some("y"), true);
        if !bubble {
            write_series_smoothing(&mut series, meta.smooth);
        }
        nodes.push(Node::Element(series));
    }
    let at = group
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(e) if e.local() == "axId"))
        .unwrap_or(group.children.len());
    group.children.splice(at..at, nodes);
    refresh_chart_caches(group, sheet, sheets);
    update_title(&mut xml, chart)?;
    update_chart_title_layout(
        &mut xml,
        chart,
        chart.title_position.iter().any(Option::is_some),
        chart.title_overlay,
    );
    update_plot_visibility(&mut xml, chart.pie.visible_only)?;
    update_axes(&mut xml, chart, true, true, true)?;
    update_major_unit(&mut xml, chart)?;
    update_crossing(&mut xml, chart)?;
    if chart.blank_mode != ChartBlankMode::Gap {
        update_blank_mode(&mut xml, chart.blank_mode)?;
    }
    if chart.na_as_blank {
        update_na_as_blank(&mut xml, true)?;
    }
    update_category_labels(
        &mut xml,
        chart,
        sheet,
        std::slice::from_ref(sheet),
        true,
        true,
    )?;
    update_axis_label_format(&mut xml, chart, true)?;
    update_plot_manual_layout(&mut xml, chart, false)?;
    update_plot_paint(&mut xml, chart, true)?;
    update_chart_area_paint(&mut xml, chart, true)?;
    update_axis_titles(&mut xml, chart, true)?;
    refresh_chart_text_caches(xml.child_mut("chart").unwrap(), sheets);
    update_legend(&mut xml, chart, true)?;
    set_chart_identity(&mut xml, &chart.id);
    Ok(xml)
}

pub(super) fn chart_xml(sheet: &Sheet, sheets: &[Sheet], chart: &Chart) -> Result<Element> {
    if matches!(chart.kind.as_str(), "散布図" | "バブル") {
        return scatter_chart_xml(sheet, sheets, chart);
    }
    if chart.pie.doughnut_rings.len() >= 64 {
        return Err("ドーナツグラフは64系列以内です".into());
    }
    let (a, b, z, d) = range(&chart.range).ok_or("グラフ範囲が不正です")?;
    if z - a >= 10000 {
        return Err("グラフは10000行以内です".into());
    }
    let name = sheet.name.replace('\'', "''");
    let cat = format!(
        "'{name}'!${}${}:${}${}",
        address(1, b).trim_end_matches('1'),
        a,
        address(1, b).trim_end_matches('1'),
        z
    );
    let val = format!(
        "'{name}'!${}${}:${}${}",
        address(1, d).trim_end_matches('1'),
        a,
        address(1, d).trim_end_matches('1'),
        z
    );
    let cats = (a..=z)
        .enumerate()
        .map(|(i, r)| {
            format!(
                "<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>",
                super::xml::escape(&encode_xstring(
                    &sheet
                        .cell(r, b)
                        .map(|c| c.display.clone())
                        .unwrap_or_default()
                ))
            )
        })
        .collect::<String>();
    let vals = (a..=z)
        .enumerate()
        .filter_map(|(i, r)| {
            let value = sheet
                .cell(r, d)
                .and_then(|c| c.number())
                .or_else(|| (!matches!(chart.kind.as_str(), "折れ線" | "面")).then_some(0.))?;
            Some(format!("<c:pt idx=\"{i}\"><c:v>{value}</c:v></c:pt>"))
        })
        .collect::<String>();
    let (typ, extra) = if chart.kind == "円" {
        ("pieChart", "<c:varyColors val=\"1\"/>")
    } else if chart.kind == "ドーナツ" {
        ("doughnutChart", "<c:varyColors val=\"1\"/>")
    } else if chart.kind == "折れ線" {
        ("lineChart", "<c:grouping val=\"standard\"/>")
    } else if chart.kind == "面" {
        ("areaChart", "<c:grouping val=\"standard\"/>")
    } else if chart.kind == "レーダー" {
        (
            "radarChart",
            match chart.radar_style {
                RadarStyle::Standard => "<c:radarStyle val=\"standard\"/>",
                RadarStyle::Marker => "<c:radarStyle val=\"marker\"/>",
                RadarStyle::Filled => "<c:radarStyle val=\"filled\"/>",
            },
        )
    } else if chart.kind == "横棒" {
        (
            "barChart",
            "<c:barDir val=\"bar\"/><c:grouping val=\"clustered\"/>",
        )
    } else {
        (
            "barChart",
            "<c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>",
        )
    };
    let mut xml=super::xml::parse(format!("<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><c:lang val=\"ja-JP\"/><c:chart><c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>{}</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea><c:layout/><c:{typ}>{extra}<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:cat><c:strRef><c:f>{}</c:f><c:strCache><c:ptCount val=\"{}\"/>{cats}</c:strCache></c:strRef></c:cat><c:val><c:numRef><c:f>{}</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"{}\"/>{vals}</c:numCache></c:numRef></c:val></c:ser><c:axId val=\"10\"/><c:axId val=\"20\"/></c:{typ}><c:catAx><c:axId val=\"10\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:axPos val=\"b\"/><c:crossAx val=\"20\"/><c:crosses val=\"autoZero\"/></c:catAx><c:valAx><c:axId val=\"20\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:axPos val=\"l\"/><c:crossAx val=\"10\"/><c:crosses val=\"autoZero\"/></c:valAx></c:plotArea><c:plotVisOnly val=\"1\"/></c:chart></c:chartSpace>",super::xml::escape(&chart.title),super::xml::escape(&cat),z-a+1,super::xml::escape(&val),z-a+1).as_bytes())?;
    if chart.kind == "横棒" {
        let plot = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap();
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
    }
    if matches!(chart.kind.as_str(), "円" | "ドーナツ") {
        let root = xml.child_mut("chart").unwrap();
        let plot = root.child_mut("plotArea").unwrap();
        plot.remove("catAx");
        plot.remove("valAx");
        let group = plot.child_mut(typ).unwrap();
        group.remove("axId");
        let series = group.child_mut("ser").unwrap();
        let mut points = vec![];
        if chart.pie.explosion != 0 {
            points.push(Node::Element(
                series
                    .new_child("explosion")
                    .with("val", &chart.pie.explosion.to_string()),
            ));
        }
        for i in 0..(z - a + 1) as usize {
            let [r, g, b, alpha] = chart
                .pie
                .point_colors
                .get(&(i as u32))
                .copied()
                .unwrap_or_else(|| {
                    let [r, g, b] = CHART_COLORS[i % CHART_COLORS.len()];
                    [r, g, b, 255]
                });
            let mut point = Element::new("c:dPt");
            point.push(Element::new("c:idx").with("val", &i.to_string()));
            if let Some(explosion) = chart.pie.point_explosions.get(&(i as u32)) {
                point.push(
                    point
                        .new_child("explosion")
                        .with("val", &explosion.to_string()),
                );
            }
            let mut sp = Element::new("c:spPr");
            if let Some(gradient) = chart.pie.gradients.points.get(&(i as u32)) {
                sp.push(gradient.to_shape_xml());
            } else if (chart.pie.gradients.series.is_none() && chart.pie.series_color.is_none())
                || chart.pie.point_colors.contains_key(&(i as u32))
            {
                let mut color =
                    Element::new("a:srgbClr").with("val", &format!("{r:02X}{g:02X}{b:02X}"));
                if alpha != 255 {
                    color.push(Element::new("a:alpha").with(
                        "val",
                        &((u32::from(alpha) * 100000 + 127) / 255).to_string(),
                    ));
                }
                let mut fill = Element::new("a:solidFill");
                fill.push(color);
                sp.push(fill);
            }
            let outline = chart.pie.outlines.points.get(&(i as u32));
            if !sp.children.is_empty() || outline.is_some() {
                point.push(sp);
            }
            if let Some(outline) = outline {
                write_filled_series_outline(&mut point, outline);
            }
            if point.children.len() > 1 {
                points.push(Node::Element(point));
            }
        }
        series.children.splice(2..2, points);
        if let Some(name) = chart.pie.series_name.as_deref() {
            write_chart_series_name(series, sheet, name, chart.pie.series_name_cell.as_deref())?;
        }
        if let Some(fill) = chart
            .pie
            .gradients
            .series
            .as_ref()
            .map(ChartFillGradient::to_shape_xml)
            .or_else(|| chart.pie.series_color.map(marker_paint))
        {
            let mut paint = series.new_child("spPr");
            paint.push(fill);
            let at = series.children.iter().position(|node| {
                matches!(node, Node::Element(e) if !matches!(e.local(), "idx" | "order" | "tx"))
            }).unwrap_or(series.children.len());
            series.children.insert(at, Node::Element(paint));
        }
        if let Some(outline) = &chart.pie.outlines.series {
            write_filled_series_outline(series, outline);
        }
        for (index, ring) in chart.pie.doughnut_rings.iter().enumerate() {
            let number = (index + 1) as u32;
            let series = doughnut_series(group, sheet, ring, [number; 2])?;
            group.push(series);
        }
        write_all_pie_labels(group, chart);
        write_pie_custom_labels(group, chart);
        refresh_chart_caches(group, sheet, sheets);
        write_all_pie_leaders(group, chart);
        pie_option(group, "firstSliceAng", chart.pie.first_angle, 0);
        if chart.kind == "ドーナツ" {
            pie_option(group, "holeSize", chart.pie.hole_size as u16, 10);
        }
        root.remove("plotVisOnly");
        let mut legend = root.new_child("legend");
        legend.push(legend.new_child("legendPos").with("val", "r"));
        legend.push(legend.new_child("layout"));
        root.push(legend);
        root.push(
            Element::new("c:plotVisOnly")
                .with("val", if chart.pie.visible_only { "1" } else { "0" }),
        );
    }
    xml.child_mut("chart")
        .unwrap()
        .child_mut("plotVisOnly")
        .unwrap()
        .set("val", if chart.pie.visible_only { "1" } else { "0" });
    if matches!(chart.kind.as_str(), "折れ線" | "面" | "レーダー")
        && chart.blank_mode != ChartBlankMode::Gap
    {
        update_blank_mode(&mut xml, chart.blank_mode)?;
    }
    if chart.high_low_lines.is_some() {
        update_line_overlay(
            &mut xml,
            "lineChart",
            "hiLowLines",
            chart.high_low_lines.as_ref(),
            false,
            false,
            false,
            false,
        )?;
    }
    if chart.drop_lines.is_some() {
        update_line_overlay(
            &mut xml,
            typ,
            "dropLines",
            chart.drop_lines.as_ref(),
            false,
            false,
            false,
            false,
        )?;
    }
    if chart.up_down_bars.is_some() {
        update_up_down_bars(&mut xml, chart)?;
    }
    if chart.na_as_blank {
        update_na_as_blank(&mut xml, true)?;
    }
    update_axes(&mut xml, chart, true, true, true)?;
    update_grouping(&mut xml, chart)?;
    update_bar_layout(&mut xml, chart, true)?;
    if chart.bar_vary_colors {
        update_bar_vary_colors(&mut xml, chart)?;
    }
    update_major_unit(&mut xml, chart)?;
    update_crossing(&mut xml, chart)?;
    update_category_labels(&mut xml, chart, sheet, sheets, true, true)?;
    update_axis_label_format(&mut xml, chart, true)?;
    update_plot_manual_layout(&mut xml, chart, false)?;
    update_plot_paint(&mut xml, chart, true)?;
    update_chart_area_paint(&mut xml, chart, true)?;
    update_axis_titles(&mut xml, chart, true)?;
    if !chart.series.is_empty()
        && matches!(
            chart.kind.as_str(),
            "棒" | "横棒" | "折れ線" | "面" | "レーダー"
        )
    {
        if chart.series.len() > 64 {
            return Err("系列は64個以内です".into());
        }
        let group = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut(typ)
            .unwrap();
        let template = group.child("ser").unwrap().clone();
        let index = group
            .children
            .iter()
            .position(|n| matches!(n,Node::Element(e) if e.local()=="ser"))
            .unwrap();
        group.remove("ser");
        let mut nodes = vec![];
        for (i, series) in chart.series.iter().enumerate() {
            if series.range.is_none() && !(i == 0 && chart.edits.range) {
                return Err("再作成する系列の参照・配置は未対応です".into());
            }
            let range = if i == 0 {
                &chart.range
            } else {
                series
                    .range
                    .as_ref()
                    .ok_or("再作成する系列の参照形式は未対応です")?
            };
            let mut ser = template.clone();
            ser.child_mut("idx").unwrap().set("val", &i.to_string());
            ser.child_mut("order").unwrap().set("val", &i.to_string());
            update_series_range(&mut ser, sheet, range)?;
            update_series_details(
                &mut ser,
                sheet,
                series,
                chart.kind == "折れ線"
                    || (chart.kind == "レーダー" && chart.radar_style != RadarStyle::Filled),
                ChartSeriesEdits {
                    name: true,
                    range: true,
                    color: true,
                    ..Default::default()
                },
            )?;
            if matches!(chart.kind.as_str(), "折れ線" | "棒" | "横棒" | "面")
                && series.error_bars.is_some()
            {
                write_series_error_bars(
                    &mut ser,
                    series.error_bars.as_ref(),
                    (chart.kind == "折れ線").then_some("y"),
                    false,
                );
            }
            if chart.kind == "折れ線" {
                write_series_line_style(&mut ser, &series.line_style);
                write_series_smoothing(&mut ser, series.smooth);
                if let Some(marker) = &series.marker {
                    write_marker(&mut ser, marker);
                }
                write_point_markers(&mut ser, &series.point_markers);
            } else if chart.kind == "レーダー" {
                if chart.radar_style == RadarStyle::Filled {
                    if let Some(outline) = &series.fill_outline {
                        write_filled_series_outline(&mut ser, outline);
                    }
                } else if series.line_style != ChartMarkerOutline::default() {
                    write_series_line_style(&mut ser, &series.line_style);
                }
                if let Some(marker) = &series.marker {
                    write_marker(&mut ser, marker);
                }
                write_point_markers(&mut ser, &series.point_markers);
            } else if matches!(chart.kind.as_str(), "面" | "棒" | "横棒")
                && let Some(outline) = &series.fill_outline
            {
                write_filled_series_outline(&mut ser, outline);
            }
            if matches!(chart.kind.as_str(), "棒" | "横棒") {
                write_bar_points(&mut ser, bar_point_styles(series));
                if let Some(color) = series.negative_fill {
                    update_negative_bar_fill(&mut ser, Some(color));
                }
            }
            if matches!(chart.kind.as_str(), "折れ線" | "棒" | "横棒" | "面") {
                for trendline in &series.trendlines {
                    append_series_trendline(&mut ser, trendline)?;
                }
            }
            nodes.push(Node::Element(ser));
        }
        group.children.splice(index..index, nodes);
        if chart.series.len() > 1 && chart.series_legend {
            let root = xml.child_mut("chart").unwrap();
            let mut legend = root.new_child("legend");
            legend.push(legend.new_child("legendPos").with("val", "b"));
            legend.push(legend.new_child("layout"));
            let index = root
                .children
                .iter()
                .position(|n| matches!(n,Node::Element(e) if e.local()=="plotVisOnly"))
                .unwrap_or(root.children.len());
            root.children.insert(index, Node::Element(legend));
        }
    }
    if let Some(group) = xml
        .child_mut("chart")
        .and_then(|c| c.child_mut("plotArea"))
        .and_then(|p| p.child_mut(typ))
    {
        refresh_chart_caches(group, sheet, sheets);
    }
    update_title(&mut xml, chart)?;
    update_chart_title_layout(
        &mut xml,
        chart,
        chart.title_position.iter().any(Option::is_some),
        chart.title_overlay,
    );
    refresh_chart_text_caches(xml.child_mut("chart").unwrap(), sheets);
    set_chart_identity(&mut xml, &chart.id);
    update_legend(&mut xml, chart, true)?;
    Ok(xml)
}

pub(super) fn set_chart_identity(xml: &mut Element, id: &str) {
    if id.is_empty() {
        return;
    }
    if xml.child_ns("extLst", C).is_none() {
        xml.push(xml.new_child("extLst"));
    }
    let extensions = xml.child_ns_mut("extLst", C).unwrap();
    let is_identity = |element: &Element| {
        element.local() == "ext"
            && element.namespace_uri() == Some(C)
            && element.attr("uri") == Some("urn:wxele:chart-identity:1")
    };
    {
        let mut existing = extensions
            .elements_mut()
            .filter(|element| is_identity(element));
        if let Some(extension) = existing.next()
            && existing.next().is_none()
            && let Some(identity) = extension.child_ns_mut("identity", "urn:wxele:chart:1")
        {
            if identity.attr("val") != Some(id) {
                identity.set("val", id);
            }
            return;
        }
    }
    extensions
        .children
        .retain(|n| !matches!(n, Node::Element(e) if is_identity(e)));
    let mut ext = extensions
        .new_child("ext")
        .with("uri", "urn:wxele:chart-identity:1");
    ext.push(
        Element::new("wxele:identity")
            .with("xmlns:wxele", "urn:wxele:chart:1")
            .with("val", id),
    );
    extensions.push(ext);
}

const HIDDEN_LEGEND: &str = "urn:wxele:hidden-legend:1";
fn is_hidden_legend_extension(element: &Element) -> bool {
    element.local() == "ext"
        && element.namespace_uri() == Some(C)
        && element.attr("uri") == Some(HIDDEN_LEGEND)
}

fn prune_chart_legend_entries(xml: &mut Element, active: &BTreeSet<u32>) {
    if let Some(legend) = xml
        .child_ns_mut("chart", C)
        .and_then(|c| c.child_ns_mut("legend", C))
    {
        prune_legend_entries(legend, active);
    }
    if let Some(legend) = xml
        .child_ns_mut("extLst", C)
        .and_then(|l| l.elements_mut().find(|e| is_hidden_legend_extension(e)))
        .and_then(|e| e.child_ns_mut("hiddenLegend", "urn:wxele:chart:1"))
        .and_then(|e| e.child_ns_mut("legend", C))
    {
        prune_legend_entries(legend, active);
    }
}

fn prune_legend_entries(legend: &mut Element, active: &std::collections::BTreeSet<u32>) {
    legend.children.retain(|node| {
        !matches!(node, Node::Element(entry)
            if entry.local() == "legendEntry" && entry.namespace_uri() == Some(C)
                && legend_entry_index(entry).is_some_and(|id| !active.contains(&id)))
    });
}

fn legend_entry_index(entry: &Element) -> Option<u32> {
    entry.child_ns("idx", C)?.attr("val")?.trim().parse().ok()
}
pub(super) fn chart_font_theme(p: &Package) -> Option<Element> {
    let part = p
        .get("xl/_rels/workbook.xml.rels")
        .ok()
        .and_then(|r| {
            r.elements()
                .find(|e| {
                    e.attr("Type").is_some_and(|t| t.ends_with("/theme"))
                        && e.attr("TargetMode") != Some("External")
                })
                .and_then(|e| e.attr("Target"))
                .and_then(|t| resolve_part("xl/workbook.xml", t).ok())
        })
        .unwrap_or_else(|| "xl/theme/theme1.xml".into());
    p.get(&part).ok()
}

fn chart_text_runs(body: &Element) -> impl Iterator<Item = &Element> + Clone {
    chart_text_runs_in(body, chart_text_child(body, "p"))
}

fn chart_drawingml(element: &Element) -> bool {
    element.namespace_uri() == Some(A)
        || (element.namespace_uri().is_none() && element.name.starts_with("a:"))
}

fn chart_text_child<'a>(element: &'a Element, name: &str) -> Option<&'a Element> {
    element.elements().find(|child| chart_drawingml(child) && child.local() == name)
}

fn chart_text_runs_in<'a>(
    body: &'a Element,
    paragraph: Option<&'a Element>,
) -> impl Iterator<Item = &'a Element> + Clone {
    let level = paragraph
        .and_then(|p| chart_text_child(p, "pPr"))
        .and_then(|p| p.attr("lvl"))
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|v| *v < 9)
        .unwrap_or(0);
    let list = chart_text_child(body, "lstStyle");
    let direct = paragraph
        .and_then(|p| chart_text_child(p, "pPr"))
        .and_then(|p| chart_text_child(p, "defRPr"))
        .or_else(|| paragraph.and_then(|p| chart_text_child(p, "endParaRPr")));
    [
        list.and_then(|l| chart_text_child(l, "defPPr"))
            .and_then(|p| chart_text_child(p, "defRPr")),
        list.and_then(|l| chart_text_child(l, &format!("lvl{}pPr", level + 1)))
            .and_then(|p| chart_text_child(p, "defRPr")),
        direct,
    ]
    .into_iter()
    .flatten()
}

pub(super) fn apply_chart_text_style(
    body: &Element,
    style: &mut Style,
    theme: Option<&Element>,
    colors: &BTreeMap<String, [u8; 3]>,
) {
    let mut properties = PieLabelRunStyle {
        text_language: style.text_language.clone(),
        ..Default::default()
    };
    for run in chart_text_runs(body) {
        read_chart_run(run, &mut properties, theme, colors);
    }
    properties.apply(style);
}

fn update_axis_label_format(xml: &mut Element, chart: &Chart, full: bool) -> Result<()> {
    let group_name = match chart.kind.as_str() {
        "棒" | "横棒" => "barChart",
        "折れ線" => "lineChart",
        "面" => "areaChart",
        "散布図" => "scatterChart",
        "バブル" => "bubbleChart",
        "レーダー" => "radarChart",
        _ => return Ok(()),
    };
    let plot = xml
        .child_mut("chart")
        .and_then(|chart| chart.child_mut("plotArea"))
        .ok_or("グラフ領域がありません")?;
    for (index, (rotation, style)) in [
        (
            chart.category_labels.label_rotation,
            chart.category_labels.label_style.as_ref(),
        ),
        (
            chart.axis_display.label_rotation,
            chart.axis_display.label_style.as_ref(),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut text_edits = chart.edits.axis_label_text[index];
        text_edits.size |= chart.edits.axis_label_size[index];
        let write_rotation = full || chart.edits.axis_label_rotation[index];
        if !write_rotation && !text_edits.any() {
            continue;
        }
        let group = plot.child(group_name).ok_or("グラフ系列がありません")?;
        let Some(axis) = chart_axis(Some(plot), group, index == 1) else {
            continue;
        };
        let write_rotation = write_rotation && read_axis_label_rotation(axis) != rotation;
        if !write_rotation && !text_edits.any() {
            continue;
        }
        let axis_index = plot
            .elements()
            .position(|node| std::ptr::eq(node, axis))
            .unwrap();
        let axis = plot.elements_mut().nth(axis_index).unwrap();
        let tx = ensure_axis_child(axis, "txPr");
        if text_edits.any()
            && let Some(style) = style
        {
            write_chart_text_properties(tx, &style.style(), text_edits);
        }
        if !write_rotation {
            continue;
        }
        write_axis_label_rotation(tx, rotation);
    }
    Ok(())
}

pub(super) fn write_axis_label_rotation(tx: &mut Element, rotation: i32) {
    let body = ensure_chart_text_child(tx, "bodyPr", |_| true);
    let (direction, angle) = if let Some(angle) = east_asian_axis_rotation_angle(rotation) {
        ("eaVert", angle)
    } else {
        match rotation {
            STACKED_AXIS_LABEL_ROTATION => ("wordArtVert", 0),
            5_400_001.. => ("vert", rotation - MAX_AXIS_BODY_ROTATION),
            ..=-5_400_001 => ("vert270", rotation + MAX_AXIS_BODY_ROTATION),
            _ => ("horz", rotation),
        }
    };
    if direction != "horz"
        || matches!(body.attr("vert").map(str::trim), Some("vert" | "vert270" | "wordArtVert" | "eaVert"))
    {
        body.set("vert", direction);
    }
    body.set("rot", &angle.to_string());
    ensure_chart_text_child(tx, "p", |_| false);
}

fn read_axis_label_rotation(axis: &Element) -> i32 {
    let Some(body) = axis
        .child_ns("txPr", C)
        .and_then(|text| text.child_ns("bodyPr", A))
    else {
        return 0;
    };
    let rotation = body
        .attr("rot")
        .and_then(|value| value.trim().parse::<i32>().ok())
        .filter(|value| (-MAX_AXIS_BODY_ROTATION..=MAX_AXIS_BODY_ROTATION).contains(value))
        .unwrap_or_default();
    match body.attr("vert").map(str::trim) {
        Some("wordArtVert") => STACKED_AXIS_LABEL_ROTATION,
        Some("eaVert") => encode_east_asian_axis_rotation(rotation),
        Some("vert") => MAX_AXIS_BODY_ROTATION + rotation,
        Some("vert270") => -MAX_AXIS_BODY_ROTATION + rotation,
        _ => rotation,
    }
}

#[test]
fn axis_rotation_edit_creates_a_paragraph_without_reusing_extension_elements() {
    let extension = "urn:chart-extension";
    let xml = format!(
        r#"<c:catAx xmlns:c="{C}" xmlns:d="{A}" xmlns:a="{extension}">
          <c:txPr><a:p marker="keep"/><a:bodyPr rot="17"/><d:lstStyle/></c:txPr>
        </c:catAx>"#
    );
    let mut axis = super::xml::parse(xml.as_bytes()).unwrap();
    let text = axis.child_ns_mut("txPr", C).unwrap();
    write_axis_label_rotation(text, STACKED_AXIS_LABEL_ROTATION);
    assert_eq!(read_axis_label_rotation(&axis), STACKED_AXIS_LABEL_ROTATION);
    let reopened = super::xml::parse(&axis.bytes()).unwrap();
    let text = reopened.child_ns("txPr", C).unwrap();
    assert_eq!(
        text.elements()
            .filter(|child| child.namespace_uri() == Some(A))
            .map(Element::local)
            .collect::<Vec<_>>(),
        ["bodyPr", "lstStyle", "p"]
    );
    assert_eq!(text.child_ns("p", extension).unwrap().attr("marker"), Some("keep"));
    assert_eq!(text.child_ns("bodyPr", extension).unwrap().attr("rot"), Some("17"));
}

#[test]
fn axis_label_rotation_combines_writing_direction_and_angle() {
    let axis = super::xml::parse(format!(
        r#"<c:catAx xmlns:c="{C}" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:txPr><a:bodyPr vert="vert270" rot="-1800000"/><a:p/></c:txPr></c:catAx>"#
    ).as_bytes()).unwrap();
    assert_eq!(read_axis_label_rotation(&axis), -7_200_000);
    for rotation in [
        STACKED_AXIS_LABEL_ROTATION,
        EAST_ASIAN_AXIS_LABEL_ROTATION,
        encode_east_asian_axis_rotation(-1_350_000),
        encode_east_asian_axis_rotation(1_800_000),
        8_100_000,
        -10_800_000,
        0,
        5_400_000,
    ] {
        let mut axis = axis.clone();
        write_axis_label_rotation(axis.child_mut("txPr").unwrap(), rotation);
        let reopened = super::xml::parse(&axis.bytes()).unwrap();
        assert_eq!(read_axis_label_rotation(&reopened), rotation);
        write_axis_label_rotation(axis.child_mut("txPr").unwrap(), 0);
        assert_eq!(read_axis_label_rotation(&axis), 0);
    }
}

pub(super) fn read_axis_label_style(
    chart: &Element,
    axis: &Element,
    theme: Option<&Element>,
    colors: &BTreeMap<String, [u8; 3]>,
) -> Option<PieLabelTextStyle> {
    let defaults = chart.child_ns("txPr", C);
    let local = axis.child_ns("txPr", C);
    if defaults.is_none() && local.is_none() {
        return None;
    }
    let mut style = Style {
        size: 8.,
        color: if matches!(axis.local(), "catAx" | "dateAx") {
            [55, 65, 80]
        } else {
            [70, 80, 95]
        },
        ..Default::default()
    };
    apply_chart_text_cascade(&[defaults, local], &mut style, theme, colors);
    if style.east_asian_font.as_deref() == Some(style.font.as_str()) {
        style.east_asian_font = None;
    }
    Some(PieLabelTextStyle::from_style(style))
}

fn apply_chart_text_cascade(
    layers: &[Option<&Element>],
    style: &mut Style,
    theme: Option<&Element>,
    colors: &BTreeMap<String, [u8; 3]>,
) {
    let language = layers.iter().rev().flatten().find_map(|body| {
        chart_paragraph_language(body)
            .or_else(|| chart_text_runs(body).filter_map(chart_run_language).last())
    });
    let mut properties = PieLabelRunStyle::default();
    for run in layers.iter().flatten().copied().flat_map(chart_text_runs) {
        read_chart_run_with_language(run, &mut properties, theme, colors, language);
    }
    properties.text_language = language.map(str::to_owned);
    properties.apply(style);
}

#[test]
fn axis_ticks_use_the_axis_text_language() {
    let xml = format!(
        r#"<c:chartSpace xmlns:c="{C}" xmlns:a="{A}">
      <c:valAx><c:txPr><a:bodyPr/><a:p><a:pPr><a:defRPr lang="ko-KR"/></a:pPr></a:p></c:txPr></c:valAx>
      <c:valAx><c:txPr><a:bodyPr/><a:p><a:pPr><a:defRPr sz="1000"/></a:pPr></a:p></c:txPr></c:valAx>
      <c:catAx><c:txPr><a:bodyPr/><a:lstStyle><a:lvl1pPr><a:defRPr lang="zh-TW"/></a:lvl1pPr></a:lstStyle><a:p/></c:txPr></c:catAx>
      <c:dateAx/>
      <c:txPr><a:bodyPr/><a:p><a:pPr><a:defRPr lang="ja-JP"/></a:pPr></a:p></c:txPr>
    </c:chartSpace>"#
    );
    let root = super::xml::parse(xml.as_bytes()).unwrap();
    let colors = BTreeMap::new();
    let styles: Vec<_> = root
        .elements()
        .filter(|axis| matches!(axis.local(), "valAx" | "catAx" | "dateAx"))
        .map(|axis| read_axis_label_style(&root, axis, None, &colors).unwrap())
        .collect();
    assert_eq!(
        styles
            .iter()
            .map(|style| (style.text_language.as_deref(), style.size_hundredths))
            .collect::<Vec<_>>(),
        [
            (Some("ko-KR"), 800),
            (Some("ja-JP"), 1000),
            (Some("zh-TW"), 800),
            (Some("ja-JP"), 800),
        ]
    );
}

pub(super) fn title_reference(parent: &Element, prefer_cached_points: bool) -> Option<String> {
    chart_text_formula(
        parent.child_ns("title", C)?.child_ns("tx", C)?,
        prefer_cached_points,
    )
}

pub(super) fn title_overlay(axis: &Element) -> bool {
    axis.child_ns("title", C)
        .and_then(|title| title.child_ns("overlay", C))
        .is_some_and(|overlay| {
            matches!(
                overlay.attr("val").map(str::trim),
                None | Some("1" | "true")
            )
        })
}

pub(super) fn title_position(axis: &Element) -> [Option<ChartTitleCoordinate>; 2] {
    axis.child_ns("title", C)
        .map_or([None; 2], chart_text_position)
}

fn chart_text_position(node: &Element) -> [Option<ChartTitleCoordinate>; 2] {
    node.child_ns("layout", C)
        .map_or([None; 2], manual_chart_text_position)
}

pub(super) fn manual_chart_text_position(node: &Element) -> [Option<ChartTitleCoordinate>; 2] {
    let Some(layout) = node.child_ns("manualLayout", C) else {
        return [None; 2];
    };
    let mut position = [None; 2];
    for (index, (name, mode)) in [("x", "xMode"), ("y", "yMode")].into_iter().enumerate() {
        let Some(coordinate) = layout.child_ns(name, C) else {
            continue;
        };
        let edge = match layout
            .child_ns(mode, C)
            .and_then(|node| node.attr("val"))
            .map(str::trim)
        {
            Some("edge") => true,
            None | Some("factor") => false,
            _ => return [None; 2],
        };
        let minimum = if edge { 0. } else { -1. };
        let Some(value) = coordinate
            .attr("val")
            .and_then(|value| value.trim().parse::<f64>().ok())
            .filter(|value| (minimum..=1.).contains(value))
        else {
            return [None; 2];
        };
        position[index] = Some(ChartTitleCoordinate {
            edge,
            millionths: (value * 1_000_000.).round() as i32,
        });
    }
    position
}

pub(super) fn read_chart_title(
    parent: Option<&Element>,
    font_theme: Option<&Element>,
    colors: &BTreeMap<String, [u8; 3]>,
    size: f32,
    bold: bool,
) -> (String, Option<PieLabelTextStyle>, Vec<PieLabelRun>) {
    let Some(title) = parent.and_then(|parent| parent.child_ns("title", C)) else {
        return Default::default();
    };
    read_chart_text_node(title, font_theme, colors, size, bold)
}

fn read_chart_text_node(
    title: &Element,
    font_theme: Option<&Element>,
    colors: &BTreeMap<String, [u8; 3]>,
    size: f32,
    bold: bool,
) -> (String, Option<PieLabelTextStyle>, Vec<PieLabelRun>) {
    let defaults = title.child_ns("txPr", C);
    let rich = title.child("tx").and_then(|tx| tx.child_ns("rich", C));
    let mut style = Style {
        size,
        bold,
        ..Default::default()
    };
    apply_chart_text_cascade(&[defaults, rich], &mut style, font_theme, colors);
    let style = PieLabelTextStyle::from_style(style);
    let (text, runs) = title.child("tx").map_or_else(Default::default, |tx| {
        read_chart_rich_text(tx, &[defaults], Some(&style), font_theme, colors)
    });
    (
        text.unwrap_or_else(|| read_title_node(title)),
        Some(style),
        runs,
    )
}

fn read_chart_rich_text(
    text: &Element,
    layers: &[Option<&Element>],
    base: Option<&PieLabelTextStyle>,
    font_theme: Option<&Element>,
    colors: &BTreeMap<String, [u8; 3]>,
) -> (Option<String>, Vec<PieLabelRun>) {
    let rich = text.child_ns("rich", C);
    pie_custom_text(text, &|paragraph, local| {
        let paragraph = rich
            .into_iter()
            .flat_map(|body| chart_text_runs_in(body, Some(paragraph)));
        let runs = paragraph.chain(local);
        let default_language = base.and_then(|style| style.text_language.as_deref());
        let language = runs
            .clone()
            .filter_map(chart_run_language)
            .last()
            .or(default_language);
        let mut properties = PieLabelRunStyle::default();
        for run in runs {
            read_chart_run_with_language(run, &mut properties, font_theme, colors, language);
        }
        if language != default_language {
            let mut inherited = PieLabelRunStyle::default();
            for run in layers.iter().flatten().copied().flat_map(chart_text_runs) {
                read_chart_run_with_language(run, &mut inherited, font_theme, colors, language);
            }
            properties.font = properties.font.or(inherited
                .font
                .filter(|font| base.is_none_or(|style| font != &style.font)));
            properties.east_asian_font = properties.east_asian_font.or(
                inherited
                    .east_asian_font
                    .filter(|font| base.is_none_or(|style| Some(font) != style.east_asian_font.as_ref())),
            );
        }
        properties
    })
}

#[test]
fn chart_title_text_keeps_the_language_of_each_run() {
    let theme = format!(
        r#"<a:theme xmlns:a="{A}"><a:themeElements><a:fontScheme>
          <a:minorFont><a:ea typeface=""/>
            <a:font script="Hans" typeface="Noto Sans CJK SC"/>
            <a:font script="Jpan" typeface="Noto Sans CJK JP"/>
            <a:font script="Hang" typeface="Noto Sans CJK KR"/>
          </a:minorFont>
        </a:fontScheme></a:themeElements></a:theme>"#
    );
    let theme = super::xml::parse(theme.as_bytes()).unwrap();
    let xml = format!(
        r#"<c:title xmlns:c="{C}" xmlns:a="{A}">
      <c:tx><c:rich><a:bodyPr/><a:p>
        <a:pPr><a:defRPr lang="ja-JP"/></a:pPr>
        <a:r><a:rPr lang="zh-Hans-CN"/><a:t>骨</a:t></a:r>
        <a:r><a:t>直</a:t></a:r>
      </a:p></c:rich></c:tx>
      <c:txPr><a:bodyPr/><a:p><a:pPr><a:defRPr lang="ko-KR"><a:ea typeface="+mn-ea"/></a:defRPr></a:pPr></a:p></c:txPr>
    </c:title>"#
    );
    let node = super::xml::parse(xml.as_bytes()).unwrap();
    let (title, defaults, runs) =
        read_chart_text_node(&node, Some(&theme), &BTreeMap::new(), 12., true);
    assert_eq!(title, "骨直");
    let defaults = defaults.unwrap();
    assert_eq!(defaults.text_language.as_deref(), Some("ja-JP"));
    assert_eq!(defaults.east_asian_font.as_deref(), Some("Noto Sans CJK JP"));
    assert_eq!(runs[0].range, 0..3);
    assert_eq!(runs[0].style.text_language.as_deref(), Some("zh-Hans-CN"));
    assert_eq!(runs[0].style.east_asian_font.as_deref(), Some("Noto Sans CJK SC"));
    assert_eq!(runs[1].range, 3..6);
    assert_eq!(runs[1].style.text_language.as_deref(), Some("ja-JP"));
    assert_eq!(runs[1].style.east_asian_font, None);
}

fn read_display_unit_label(
    axis: &Element,
    font_theme: Option<&Element>,
    colors: &BTreeMap<String, [u8; 3]>,
    prefer_cached_points: bool,
) -> Option<ChartDisplayUnitLabel> {
    let units = axis.child_ns("dispUnits", C)?;
    let stored;
    let label = if let Some(label) = units.child_ns("dispUnitsLbl", C) {
        label
    } else {
        stored = hidden_display_unit_label(units)?;
        &stored
    };
    let (text, style, runs) = read_chart_text_node(label, font_theme, colors, 9., false);
    Some(ChartDisplayUnitLabel {
        text,
        style,
        runs,
        position: chart_text_position(label),
        reference: label
            .child("tx")
            .and_then(|tx| chart_text_formula(tx, prefer_cached_points)),
    })
}

fn read_chart_run(
    r: &Element,
    style: &mut PieLabelRunStyle,
    theme: Option<&Element>,
    colors: &BTreeMap<String, [u8; 3]>,
) {
    read_chart_run_with_language(r, style, theme, colors, None);
}

fn chart_run_language(run: &Element) -> Option<&str> {
    run.attr("lang").map(str::trim).filter(|tag| !tag.is_empty())
}

fn read_chart_run_with_language(
    r: &Element,
    style: &mut PieLabelRunStyle,
    theme: Option<&Element>,
    colors: &BTreeMap<String, [u8; 3]>,
    language: Option<&str>,
) {
    if let Some(language) = chart_run_language(r) {
        style.text_language = Some(language.to_owned());
    }
    if let Some(size) = r
        .attr("sz")
        .and_then(|n| n.parse::<f32>().ok())
        .filter(|n| n.is_finite() && *n >= 100. && *n <= 400000.)
    {
        style.size_hundredths = Some(size.round() as u32);
    }
    if let Some(b) = r.attr("b") {
        style.bold = Some(matches!(b, "1" | "true"));
    }
    if let Some(i) = r.attr("i") {
        style.italic = Some(matches!(i, "1" | "true"));
    }
    if let Some(fill) = chart_text_child(r, "solidFill")
        .and_then(|c| super::shapes::color(c, colors))
    {
        style.color = Some([fill[0], fill[1], fill[2]]);
    }
    let scheme = theme
        .and_then(|theme| theme.child_ns("themeElements", A))
        .and_then(|elements| elements.child_ns("fontScheme", A));
    let script = language
        .or(style.text_language.as_deref())
        .and_then(super::docx_theme::language_script);
    let resolve = |element| {
        let font = chart_text_child(r, element)?.attr("typeface")?.trim();
        super::pptx::drawing_theme_font(scheme, font, script).map(str::to_owned)
    };
    if let Some(font) = resolve("latin") {
        style.font = Some(font);
    }
    if let Some(font) = resolve("ea") {
        style.east_asian_font = Some(font);
    }
}

#[test]
fn chart_text_keeps_distinct_latin_and_east_asian_faces() {
    let xml = format!(
        r#"<a:rPr xmlns:a="{A}"><a:latin typeface="Carlito"/><a:ea typeface="Noto Sans CJK JP"/></a:rPr>"#
    );
    let node = super::xml::parse(xml.as_bytes()).unwrap();
    let mut style = PieLabelRunStyle::default();
    read_chart_run(&node, &mut style, None, &BTreeMap::new());
    assert_eq!(style.font.as_deref(), Some("Carlito"));
    let mut effective = Style::default();
    style.apply(&mut effective);
    let stored = PieLabelTextStyle::from_style(effective);
    assert_eq!(
        stored.style().east_asian_font.as_deref(),
        Some("Noto Sans CJK JP")
    );
}

#[test]
fn chart_theme_font_uses_the_language_specific_face() {
    let xml = format!(
        r#"<a:theme xmlns:a="{A}"><a:themeElements><a:fontScheme>
      <a:minorFont><a:latin typeface="Carlito"/><a:ea typeface=""/>
        <a:font script="Hans" typeface="Noto Sans CJK SC"/>
        <a:font script="Hant" typeface="Noto Sans CJK TC"/>
      </a:minorFont>
    </a:fontScheme></a:themeElements></a:theme>"#
    );
    let theme = super::xml::parse(xml.as_bytes()).unwrap();
    let xml = format!(
        r#"<c:rich xmlns:c="{C}" xmlns:a="{A}"><a:p><a:pPr>
      <a:defRPr><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/></a:defRPr>
    </a:pPr></a:p></c:rich>"#
    );
    let body = super::xml::parse(xml.as_bytes()).unwrap();
    let mut style = Style {
        text_language: Some("zh-Hant-TW".into()),
        ..Default::default()
    };
    apply_chart_text_style(&body, &mut style, Some(&theme), &BTreeMap::new());
    assert_eq!(style.font, "Carlito");
    assert_eq!(style.east_asian_font.as_deref(), Some("Noto Sans CJK TC"));
    let xml =
        format!(r#"<a:rPr xmlns:a="{A}" lang="zh-Hans-CN"><a:ea typeface="+mn-ea"/></a:rPr>"#);
    let run = super::xml::parse(xml.as_bytes()).unwrap();
    let mut properties = PieLabelRunStyle::default();
    read_chart_run(&run, &mut properties, Some(&theme), &BTreeMap::new());
    assert_eq!(
        properties.east_asian_font.as_deref(),
        Some("Noto Sans CJK SC")
    );
    let xml = format!(
        r#"<c:chartSpace xmlns:c="{C}" xmlns:a="{A}">
          <c:txPr><a:p><a:pPr><a:defRPr lang="zh-Hans-CN">
            <a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/>
          </a:defRPr></a:pPr></a:p></c:txPr>
          <c:catAx><c:txPr><a:p><a:pPr><a:defRPr lang="zh-Hant-TW" sz="1000"/>
          </a:pPr></a:p></c:txPr></c:catAx>
          <c:valAx><c:txPr><a:p><a:pPr><a:defRPr lang="zh-Hant-TW">
            <a:ea typeface="Noto Sans CJK JP"/>
          </a:defRPr></a:pPr></a:p></c:txPr></c:valAx>
          <c:dateAx/>
          <c:chart><c:legend><c:txPr><a:lstStyle><a:lvl1pPr>
            <a:defRPr lang="zh-Hant-TW"/>
          </a:lvl1pPr></a:lstStyle><a:p><a:pPr><a:defRPr sz="1100"/>
          </a:pPr></a:p></c:txPr></c:legend></c:chart>
        </c:chartSpace>"#,
    );
    let chart = super::xml::parse(xml.as_bytes()).unwrap();
    for (axis, language, font, size) in [
        ("catAx", "zh-Hant-TW", "Noto Sans CJK TC", 1000),
        ("valAx", "zh-Hant-TW", "Noto Sans CJK JP", 800),
        ("dateAx", "zh-Hans-CN", "Noto Sans CJK SC", 800),
    ] {
        let axis = chart.child_ns(axis, C).unwrap();
        let style = read_axis_label_style(&chart, axis, Some(&theme), &BTreeMap::new()).unwrap();
        assert_eq!(style.text_language.as_deref(), Some(language));
        assert_eq!(style.east_asian_font.as_deref(), Some(font));
        assert_eq!(style.font, "Carlito");
        assert_eq!(style.size_hundredths, size);
    }
    let legend = read_legend_text(Some(&theme), &chart, "棒", &BTreeMap::new()).unwrap();
    assert_eq!(legend.text_language.as_deref(), Some("zh-Hant-TW"));
    assert_eq!(legend.east_asian_font.as_deref(), Some("Noto Sans CJK TC"));
    assert_eq!(legend.font, "Carlito");
    assert_eq!(legend.size, 11.);
}

pub(super) fn read_legend_text(
    theme: Option<&Element>,
    xml: &Element,
    kind: &str,
    colors: &BTreeMap<String, [u8; 3]>,
) -> Option<Style> {
    let root = xml.child_ns("txPr", C);
    let local = legend_node(xml).and_then(|l| l.child_ns("txPr", C));
    if root.is_none() && local.is_none() {
        return None;
    }
    let mut style = Style {
        size: if matches!(kind, "円" | "ドーナツ") {
            9.
        } else {
            8.
        },
        wrap: false,
        ..Default::default()
    };
    apply_chart_text_cascade(&[root, local], &mut style, theme, colors);
    Some(style)
}
fn update_legend_text(
    legend: &mut Element,
    style: Option<&Style>,
    edits: LegendTextEdits,
    full: bool,
) -> Result<()> {
    let Some(style) = style else {
        if full {
            legend.remove_ns("txPr", C);
        }
        return Ok(());
    };
    if !style.size.is_finite()
        || !(1. ..=4000.).contains(&style.size)
        || style.font.trim().is_empty()
        || style.font.chars().any(char::is_control)
    {
        return Err("凡例の文字書式が不正です".into());
    }
    if legend.child_ns("txPr", C).is_none() {
        let pos = legend
            .children
            .iter()
            .position(|n| matches!(n,Node::Element(e) if e.local()=="extLst" && e.namespace_uri() == Some(C)))
            .unwrap_or(legend.children.len());
        legend
            .children
            .insert(pos, Node::Element(legend.new_child("txPr")));
    }
    let tx = legend.child_ns_mut("txPr", C).unwrap();
    write_chart_text_properties(tx, style, if full { LegendTextEdits::all() } else { edits });
    Ok(())
}

#[test]
fn updating_or_resetting_legend_style_preserves_extension_text_properties() {
    let extension = "urn:chart-extension";
    let xml = format!(
        r#"<c:chartSpace xmlns:c="{C}" xmlns:o="{extension}" xmlns:d="{A}">
          <o:txPr><d:p><d:pPr><d:defRPr lang="ko-KR"/></d:pPr></d:p></o:txPr>
          <c:chart><c:legend>
            <o:txPr marker="keep"/>
            <c:extLst/>
          </c:legend></c:chart>
        </c:chartSpace>"#
    );
    let mut xml = super::xml::parse(xml.as_bytes()).unwrap();
    let colors = BTreeMap::new();
    assert!(read_legend_text(None, &xml, "棒", &colors).is_none());
    let mut chart: Chart = serde_json::from_value(
        serde_json::json!({"kind":"棒","title":"凡例","range":"A1:B3"}),
    )
    .unwrap();
    chart.series_legend = true;
    chart.legend_text = Some(Style {
        size: 14.,
        ..Default::default()
    });
    chart.edits.legend_text.size = true;
    update_legend(&mut xml, &chart, false).unwrap();
    let mut reopened = super::xml::parse(&xml.bytes()).unwrap();
    let style = read_legend_text(None, &reopened, "棒", &colors).unwrap();
    assert_eq!(style.size, 14.);
    assert_eq!(style.text_language, None);
    let legend = reopened
        .child_ns_mut("chart", C)
        .unwrap()
        .child_ns_mut("legend", C)
        .unwrap();
    assert!(legend.child_ns("txPr", C).is_some());
    update_legend_text(legend, None, LegendTextEdits::default(), true).unwrap();
    assert!(legend.child_ns("txPr", C).is_none());
    assert_eq!(
        legend.child_ns("txPr", extension).unwrap().attr("marker"),
        Some("keep")
    );
}

fn ensure_chart_text_child<'a>(
    parent: &'a mut Element,
    name: &str,
    before: impl Fn(&Element) -> bool,
) -> &'a mut Element {
    let position = parent.children.iter().position(
            |node| matches!(node, Node::Element(e) if chart_drawingml(e) && e.local() == name),
        ).unwrap_or_else(|| {
        let position = parent.children.iter().position(
            |node| matches!(node, Node::Element(e) if chart_drawingml(e) && before(e)),
        ).unwrap_or(parent.children.len());
        let prefix = parent.ensure_namespace("a", A);
        let mut child = Element::new(&format!("{prefix}:{name}"))
            .with(&format!("xmlns:{prefix}"), A);
        child.resolve_created_namespaces();
        parent.children.insert(position, Node::Element(child));
        position
    });
    let Node::Element(element) = &mut parent.children[position] else { unreachable!() };
    element
}

pub(super) fn write_chart_text_properties(tx: &mut Element, style: &Style, edits: LegendTextEdits) {
    ensure_chart_text_child(tx, "bodyPr", |_| true);
    ensure_chart_text_child(tx, "lstStyle", |e| e.local() == "p");
    let p = ensure_chart_text_child(tx, "p", |_| false);
    let ppr = ensure_chart_text_child(p, "pPr", |_| true);
    ensure_chart_text_child(ppr, "defRPr", |e| e.local() == "extLst");
    fn apply(e: &mut Element, s: &Style, m: LegendTextEdits) {
        if matches!(e.local(), "defRPr" | "rPr" | "endParaRPr") {
            if m.size {
                e.set("sz", &((s.size * 100.).round() as u32).to_string());
            }
            if m.bold {
                e.set("b", if s.bold { "1" } else { "0" });
            }
            if m.italic {
                e.set("i", if s.italic { "1" } else { "0" });
            }
            if m.font {
                for name in ["latin", "ea", "cs"] {
                    let family = match name {
                        "ea" => s.east_asian_font.as_deref().unwrap_or(&s.font),
                        _ => &s.font,
                    };
                    let rank = |name: &str| match name {
                        "latin" => 0,
                        "ea" => 1,
                        "cs" => 2,
                        "sym" => 3,
                        "hlinkClick" => 4,
                        "hlinkMouseOver" => 5,
                        "rtl" => 6,
                        "extLst" => 7,
                        _ => -1,
                    };
                    ensure_chart_text_child(e, name, |c| rank(c.local()) > rank(name))
                        .set("typeface", family);
                }
            }
            if m.color {
                for name in [
                    "solidFill",
                    "noFill",
                    "gradFill",
                    "blipFill",
                    "pattFill",
                    "grpFill",
                ] {
                    e.children.retain(
                        |node| !matches!(node, Node::Element(c) if chart_drawingml(c) && c.local() == name),
                    );
                }
                let [r, g, b] = s.color;
                let fill = ensure_chart_text_child(e, "solidFill", |c| c.local() != "ln");
                ensure_chart_text_child(fill, "srgbClr", |_| false)
                    .set("val", &format!("{r:02X}{g:02X}{b:02X}"));
            }
        }
        for child in e.elements_mut().filter(|e| chart_drawingml(e) && e.local() != "extLst") {
            apply(child, s, m);
        }
    }
    apply(tx, style, edits);
}

#[test]
fn chart_text_edits_keep_drawingml_separate_from_extension_prefixes() {
    let xml = format!(
        r#"<c:txPr xmlns:c="{C}" xmlns:d="{A}" xmlns:a="urn:chart-extension">
          <a:bodyPr marker="keep"/>
          <d:p><d:pPr><d:defRPr lang="zh-TW">
            <a:ea typeface="Extension Face"/><a:solidFill marker="keep"/>
            <d:latin typeface="Before"/><d:noFill/>
          </d:defRPr></d:pPr></d:p>
          <a:rPr sz="13"/>
        </c:txPr>"#
    );
    let mut text = super::xml::parse(xml.as_bytes()).unwrap();
    let style = Style {
        font: "Carlito".into(),
        east_asian_font: Some("Noto Sans CJK TC".into()),
        color: [0x12, 0x34, 0x56],
        ..Style::default()
    };
    write_chart_text_properties(
        &mut text,
        &style,
        LegendTextEdits {
            font: true,
            color: true,
            ..Default::default()
        },
    );
    let text = super::xml::parse(&text.bytes()).unwrap();
    let extension = "urn:chart-extension";
    assert!(text.child_ns("bodyPr", A).is_some());
    assert_eq!(
        text.child_ns("bodyPr", extension).unwrap().attr("marker"),
        Some("keep")
    );
    assert_eq!(text.child_ns("rPr", extension).unwrap().attr("sz"), Some("13"));
    let properties = chart_text_runs(&text).last().unwrap();
    assert_eq!(properties.attr("lang"), Some("zh-TW"));
    assert_eq!(properties.child_ns("ea", A).unwrap().attr("typeface"), Some("Noto Sans CJK TC"));
    assert_eq!(
        properties.child_ns("ea", extension).unwrap().attr("typeface"),
        Some("Extension Face")
    );
    assert_eq!(
        properties.child_ns("solidFill", extension).unwrap().attr("marker"),
        Some("keep")
    );
    assert!(properties.child_ns("noFill", A).is_none());
    assert_eq!(
        properties
            .child_ns("solidFill", A)
            .and_then(|fill| fill.child_ns("srgbClr", A))
            .and_then(|color| color.attr("val")),
        Some("123456")
    );
    let mut read = Style::default();
    apply_chart_text_style(&text, &mut read, None, &BTreeMap::new());
    assert_eq!(read.east_asian_font, style.east_asian_font);
    assert_eq!(read.color, style.color);
}

fn legend_node(xml: &Element) -> Option<&Element> {
    xml.child_ns("chart", C)
        .and_then(|c| c.child_ns("legend", C))
        .or_else(|| {
            xml.child_ns("extLst", C)
                .and_then(|l| l.elements().find(|e| is_hidden_legend_extension(e)))
                .and_then(|e| e.child_ns("hiddenLegend", "urn:wxele:chart:1"))
                .and_then(|e| e.child_ns("legend", C))
        })
}

pub(crate) fn primary_chart_group(plot: &Element) -> Option<&Element> {
    plot.elements()
        .filter(|group| group.namespace_uri() == plot.namespace_uri())
        .find(|group| {
            matches!(
                group.local(),
                "barChart"
                    | "lineChart"
                    | "areaChart"
                    | "radarChart"
                    | "pieChart"
                    | "doughnutChart"
                    | "scatterChart"
            )
        })
        .or_else(|| {
            plot.elements().find(|group| {
                group.local() == "bubbleChart" && group.namespace_uri() == plot.namespace_uri()
            })
        })
}

pub(super) fn read_bar_layout(group: &Element) -> BarLayout {
    BarLayout {
        gap_width: group
            .child("gapWidth")
            .and_then(|e| e.attr("val"))
            .and_then(|v| v.trim_end_matches('%').parse::<u16>().ok())
            .filter(|v| *v <= 500)
            .unwrap_or(150),
        overlap: Some(
            group
                .child("overlap")
                .and_then(|e| e.attr("val"))
                .and_then(|v| v.trim_end_matches('%').parse::<i16>().ok())
                .filter(|v| (-100..=100).contains(v))
                .unwrap_or(0),
        ),
    }
}

fn read_bar_vary_colors(group: &Element) -> bool {
    group.local() == "barChart"
        && group
            .child_ns("varyColors", C)
            .is_some_and(chart_boolean_enabled)
}

fn chart_grouping(group: &Element) -> BarGrouping {
    match (
        group.local(),
        group.child("grouping").and_then(|node| node.attr("val")),
    ) {
        ("barChart" | "lineChart" | "areaChart", Some("stacked")) => BarGrouping::Stacked,
        ("barChart" | "lineChart" | "areaChart", Some("percentStacked")) => {
            BarGrouping::PercentStacked
        }
        _ => BarGrouping::Clustered,
    }
}

fn read_shared_axis_series(
    root: &Element,
    plot: Option<&Element>,
    primary: &Element,
    sheet: &Sheet,
    theme: &BTreeMap<String, [u8; 3]>,
    font_theme: Option<&Element>,
    prefer_cached_points: bool,
) -> Vec<SharedAxisChartSeries> {
    let kind = |group: &Element| match (
        group.local(),
        group.child("grouping").and_then(|node| node.attr("val")),
    ) {
        ("lineChart", None | Some("standard" | "stacked" | "percentStacked")) => Some("折れ線"),
        ("areaChart", None | Some("standard" | "stacked" | "percentStacked")) => Some("面"),
        ("barChart", None | Some("clustered" | "stacked" | "percentStacked"))
            if group.child("barDir").and_then(|node| node.attr("val")) == Some("col") =>
        {
            Some("棒")
        }
        _ => None,
    };
    let axis_ids = |group: &Element| {
        group
            .elements()
            .filter_map(|node| {
                if node.local() != "axId" || node.namespace_uri() != Some(C) {
                    return None;
                }
                node.attr("val")?.trim().parse::<u32>().ok()
            })
            .collect::<BTreeSet<_>>()
    };
    let ids = axis_ids(primary);
    let Some(plot) = plot.filter(|_| kind(primary).is_some() && ids.len() == 2) else {
        return Vec::new();
    };
    let Some(primary_category_axis) = chart_axis(Some(plot), primary, false) else {
        return Vec::new();
    };
    let primary_value_axis = chart_axis(Some(plot), primary, true);
    let mut secondary_value_axis = None;
    let primary_count = primary
        .elements()
        .filter(|node| node.local() == "ser" && node.namespace_uri() == Some(C))
        .count();
    let hidden_legend = deleted_legend_indices(root);
    let mut combined = Vec::new();
    for (group_index, group) in plot
        .elements()
        .enumerate()
        .filter(|(_, group)| group.namespace_uri() == Some(C) && !std::ptr::eq(*group, primary))
    {
        let Some(kind) = kind(group) else {
            continue;
        };
        let secondary_axis = if axis_ids(group) == ids {
            None
        } else {
            let (Some(category), Some(axis)) = (
                chart_axis(Some(plot), group, false),
                chart_axis(Some(plot), group, true),
            ) else {
                continue;
            };
            if category.local() != primary_category_axis.local()
                || axis_ids(group).len() != 2
                || !matches!(
                    axis.child("axPos").and_then(|node| node.attr("val")),
                    Some("l" | "r")
                )
                || primary_value_axis.is_some_and(|primary| std::ptr::eq(primary, axis))
                || secondary_value_axis.is_some_and(|secondary| !std::ptr::eq(secondary, axis))
            {
                continue;
            }
            secondary_value_axis = Some(axis);
            let (title, title_style, title_runs) =
                read_chart_title(Some(axis), font_theme, theme, 10., false);
            let category_title = (!std::ptr::eq(category, primary_category_axis)
                && category.child_ns("title", C).is_some())
            .then(|| {
                let (title, title_style, title_runs) =
                    read_chart_title(Some(category), font_theme, theme, 10., false);
                CategoryLabels {
                    title,
                    title_style,
                    title_runs,
                    title_position: title_position(category),
                    title_overlay: title_overlay(category),
                    title_reference: title_reference(category, prefer_cached_points),
                    axis_hidden: chart_axis_hidden(category),
                    ..Default::default()
                }
            });
            Some(SecondaryChartAxis {
                category_title,
                source_id: axis
                    .child_ns("axId", C)
                    .and_then(|node| node.attr("val"))
                    .and_then(|value| value.trim().parse().ok()),
                right: axis.child("axPos").and_then(|node| node.attr("val")) == Some("r"),
                category_source_id: (!std::ptr::eq(category, primary_category_axis))
                    .then(|| {
                        category
                            .child_ns("axId", C)?
                            .attr("val")?
                            .trim()
                            .parse()
                            .ok()
                    })
                    .flatten(),
                category_crossing: read_category_crossing(category),
                value_crossing: read_axis_crossing(axis),
                scale: read_value_axis_scale(Some(axis)),
                display: ChartAxisDisplay {
                    label_style: read_axis_label_style(root, axis, font_theme, theme),
                    label_rotation: read_axis_label_rotation(axis),
                    title,
                    title_style,
                    title_runs,
                    title_position: title_position(axis),
                    title_overlay: title_overlay(axis),
                    title_reference: title_reference(axis, prefer_cached_points),
                    display_unit_label: read_display_unit_label(
                        axis,
                        font_theme,
                        theme,
                        prefer_cached_points,
                    ),
                    ..read_numeric_axis_display(axis, theme)
                },
                major_unit: axis_number(Some(axis), "majorUnit"),
                reversed: read_axis_reversed(Some(axis)),
            })
        };
        let sources =
            chart_group_series_sources(Some(plot), group, sheet.date_system, prefer_cached_points);
        let members = group
            .elements()
            .filter(|node| node.local() == "ser" && node.namespace_uri() == Some(C));
        let vary_colors = read_bar_vary_colors(group) && sources.len() == 1;
        for ((mut series, source), member) in
            read_series(group, sheet, theme, font_theme, prefer_cached_points)
                .into_iter()
                .zip(sources)
                .zip(members)
        {
            if primary_count + combined.len() >= 64 {
                return combined;
            }
            if source.is_none()
                && !crate::chart_names::has_named_formula(member)
                && !has_error_chart_formula(member)
            {
                continue;
            }
            if member.child("spPr").is_none() {
                let [r, g, b] = CHART_COLORS[(primary_count + combined.len()) % CHART_COLORS.len()];
                series.color = [r, g, b, 255];
            }
            combined.push(SharedAxisChartSeries {
                kind: kind.into(),
                plot_group: group_index,
                grouping: chart_grouping(group),
                series,
                source,
                source_id: chart_series_id(member),
                bar_layout: (kind == "棒").then(|| read_bar_layout(group)),
                bar_vary_colors: vary_colors,
                legend_hidden: member
                    .child_ns("idx", C)
                    .and_then(|id| id.attr("val"))
                    .and_then(|id| id.trim().parse().ok())
                    .is_some_and(|id| hidden_legend.contains(&id)),
                secondary_axis: secondary_axis.clone(),
            });
        }
    }
    combined
}

/// Model slots stay grouped by chart type for rendering. Legend order instead
/// follows c:order, including series on the secondary axis.
pub(crate) fn chart_series_legend_ranks(chart: &Chart) -> Vec<u32> {
    let natural = || {
        (0..chart.series.len() + chart.shared_axis_series.len())
            .map(|index| index as u32)
            .collect()
    };
    if chart.edits.series_order.is_some() {
        return natural();
    }
    let Some(source) = &chart.source_xml else {
        return natural();
    };
    thread_local! {
        static CACHE: std::cell::RefCell<Vec<LegendSeriesOrderSource>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }
    CACHE.with_borrow_mut(|cache| {
        let key = std::sync::Arc::downgrade(source);
        let entry = if let Some(index) = cache.iter().position(|entry| entry.xml.ptr_eq(&key)) {
            cache.remove(index)
        } else {
            LegendSeriesOrderSource {
                xml: key,
                orders: read_legend_series_orders(source),
            }
        };
        let ranks = entry
            .orders
            .as_ref()
            .and_then(|(primary, additional)| {
                if primary.len() != chart.series.len() {
                    return None;
                }
                let mut ranks = primary.clone();
                for member in &chart.shared_axis_series {
                    ranks.push(*additional.get(&(member.plot_group, member.source_id?))?);
                }
                Some(ranks)
            })
            .unwrap_or_else(natural);
        if cache.len() == 32 {
            cache.remove(0);
        }
        cache.push(entry);
        ranks
    })
}

type LegendSeriesOrders = (Vec<u32>, BTreeMap<(usize, u32), u32>);
struct LegendSeriesOrderSource {
    xml: std::sync::Weak<Vec<u8>>,
    orders: Option<LegendSeriesOrders>,
}
fn read_legend_series_orders(source: &[u8]) -> Option<LegendSeriesOrders> {
    let xml = super::xml::parse(source).ok()?;
    let plot = xml.child_ns("chart", C)?.child_ns("plotArea", C)?;
    let primary_group = primary_chart_group(plot)?;
    let mut primary = Vec::new();
    let mut additional = BTreeMap::new();
    let mut orders = BTreeSet::new();
    for (group_index, group) in plot
        .elements()
        .enumerate()
        .filter(|(_, group)| group.namespace_uri() == Some(C) && group.local().ends_with("Chart"))
    {
        for member in group
            .elements()
            .filter(|member| member.namespace_uri() == Some(C) && member.local() == "ser")
        {
            let order = member
                .child_ns("order", C)?
                .attr("val")?
                .trim()
                .parse::<u32>()
                .ok()?;
            let id = chart_series_id(member)?;
            if orders.len() >= 64 || !orders.insert(order) {
                return None;
            }
            if std::ptr::eq(group, primary_group) {
                primary.push(order);
            } else if additional.insert((group_index, id), order).is_some() {
                return None;
            }
        }
    }
    Some((primary, additional))
}

pub(crate) fn hidden_legend_entries(chart: &Chart, points: bool) -> BTreeSet<u32> {
    let mut hidden = source_hidden_legend_entries(chart, points);
    if chart.series_legend && points {
        for (&index, &hide) in &chart.edits.legend_points_hidden {
            if hide {
                hidden.insert(index);
            } else {
                hidden.remove(&index);
            }
        }
    }
    if chart.series_legend && !points {
        for (&index, edit) in &chart.edits.series {
            match edit.legend_hidden {
                Some(true) => {
                    hidden.insert(index as u32);
                }
                Some(false) => {
                    hidden.remove(&(index as u32));
                }
                None => {}
            }
        }
    }
    hidden
}

fn source_hidden_legend_entries(chart: &Chart, points: bool) -> BTreeSet<u32> {
    let Some(source_xml) = chart.source_xml.as_ref().filter(|_| chart.series_legend) else {
        return BTreeSet::new();
    };
    thread_local! {
        static CACHE: std::cell::RefCell<Vec<LegendVisibilitySource>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }
    CACHE.with_borrow_mut(|cache| {
        let key = std::sync::Arc::downgrade(source_xml);
        let index = cache.iter().position(|entry| entry.xml.ptr_eq(&key));
        let entry = if let Some(index) = index {
            cache.remove(index)
        } else {
            let (hidden, ids) = read_legend_visibility(source_xml);
            LegendVisibilitySource {
                xml: key,
                hidden,
                ids,
            }
        };
        let result = if points || entry.hidden.is_empty() {
            entry.hidden.clone()
        } else {
            (0..chart.series.len())
                .filter_map(|index| {
                    let source = match &chart.edits.series_order {
                        Some(order) => (*order.get(index)?)?,
                        None => index,
                    };
                    entry
                        .hidden
                        .contains(&(*entry.ids.get(source)?)?)
                        .then_some(index as u32)
                })
                .collect()
        };
        if cache.len() == 32 {
            cache.remove(0);
        }
        cache.push(entry);
        result
    })
}

struct LegendVisibilitySource {
    xml: std::sync::Weak<Vec<u8>>,
    hidden: BTreeSet<u32>,
    ids: Vec<Option<u32>>,
}

fn read_legend_visibility(source: &[u8]) -> (BTreeSet<u32>, Vec<Option<u32>>) {
    let Ok(xml) = super::xml::parse(source) else {
        return Default::default();
    };
    let hidden = deleted_legend_indices(&xml);
    if hidden.is_empty() {
        return (hidden, Vec::new());
    }
    let ids: Vec<_> = xml
        .child("chart")
        .and_then(|chart| chart.child("plotArea"))
        .and_then(primary_chart_group)
        .into_iter()
        .flat_map(Element::elements)
        .filter(|node| node.local() == "ser")
        .map(|node| {
            node.child("idx")
                .and_then(|id| id.attr("val"))
                .and_then(|id| id.trim().parse().ok())
        })
        .collect();
    (hidden, ids)
}

fn chart_series_id(series: &Element) -> Option<u32> {
    series.child_ns("idx", C)?.attr("val")?.trim().parse().ok()
}

fn deleted_legend_indices(xml: &Element) -> BTreeSet<u32> {
    legend_node(xml)
        .into_iter()
        .flat_map(Element::elements)
        .filter(|entry| {
            entry.local() == "legendEntry"
                && entry.namespace_uri() == Some(C)
                && entry.child_ns("delete", C).is_some_and(|delete| {
                    matches!(delete.attr("val").map(str::trim), None | Some("1" | "true"))
                })
        })
        .filter_map(legend_entry_index)
        .collect()
}

pub(crate) fn legend_manual_layout(chart: &Chart) -> Option<[Option<(bool, f32)>; 4]> {
    if let Some(values) = legend_layout_edit(chart) {
        return Some(
            values.map(|value| value.map(|(edge, value)| (edge, value as f32 / 1_000_000.))),
        );
    }
    if chart.edits.legend_position {
        return None;
    }
    let xml = rendering_xml(chart)?;
    let layout = legend_node(&xml)?
        .child_ns("layout", C)?
        .child_ns("manualLayout", C)?;
    read_manual_chart_layout(layout)
}

fn legend_layout_edit(chart: &Chart) -> Option<[Option<(bool, i64)>; 4]> {
    let offsets = chart.edits.legend_relative_offsets.unwrap_or_default();
    let absolute = chart.edits.legend_layout.unwrap_or_default();
    (chart.edits.legend_layout.is_some() || chart.edits.legend_relative_offsets.is_some()).then(
        || {
            std::array::from_fn(|axis| {
                offsets
                    .get(axis)
                    .copied()
                    .flatten()
                    .map(|value| (false, i64::from(value)))
                    .or_else(|| absolute[axis].map(|value| (axis < 2, i64::from(value))))
            })
        },
    )
}

pub(crate) type ChartLayoutCoordinates = [Option<(bool, f32)>; 4];

pub(crate) fn plot_manual_layout(chart: &Chart) -> Option<(bool, ChartLayoutCoordinates)> {
    if let Some(edit) = chart.edits.plot_layout {
        return match edit {
            ChartPlotLayoutEdit::Automatic => None,
            ChartPlotLayoutEdit::Manual { inner, coordinates } => Some((
                inner,
                std::array::from_fn(|index| {
                    Some((index < 2, coordinates[index] as f32 / 1_000_000.))
                }),
            )),
        };
    }
    let xml = rendering_xml(chart)?;
    let layout = xml
        .child_ns("chart", C)?
        .child_ns("plotArea", C)?
        .child_ns("layout", C)?
        .child_ns("manualLayout", C)?;
    let inner = match layout
        .child_ns("layoutTarget", C)
        .and_then(|node| node.attr("val"))
        .map(str::trim)
    {
        Some("inner") => true,
        Some("outer") | None => false,
        _ => return None,
    };
    Some((inner, read_manual_chart_layout(layout)?))
}

#[test]
fn plot_layout_edits_and_reset_preserve_foreign_layouts() {
    let mut xml = super::xml::parse(format!(r#"<c:chartSpace xmlns:c="{C}" xmlns:o="urn:other"><c:chart><c:plotArea><o:layout marker="keep"/><c:layout><o:manualLayout marker="keep"/><c:manualLayout><o:x val="1"/><c:layoutTarget val=" inner "/><c:xMode val=" edge "/><c:x val=" 0.2 "/></c:manualLayout></c:layout></c:plotArea></c:chart></c:chartSpace>"#).as_bytes()).unwrap();
    let mut chart: Chart =
        serde_json::from_value(serde_json::json!({"kind":"棒","title":"配置","range":"A1:B3"}))
            .unwrap();
    chart.source_xml = Some(xml.bytes().into());
    assert_eq!(
        plot_manual_layout(&chart),
        Some((true, [Some((true, 0.2)), None, None, None]))
    );
    chart.edits.plot_layout = Some(ChartPlotLayoutEdit::Manual {
        inner: false,
        coordinates: [100_000, 200_000, 500_000, 600_000],
    });
    assert!(update_plot_manual_layout(&mut xml, &chart, false).unwrap());
    chart.source_xml = Some(xml.bytes().into());
    chart.edits.plot_layout = None;
    assert_eq!(
        plot_manual_layout(&chart),
        Some((
            false,
            [
                Some((true, 0.1)),
                Some((true, 0.2)),
                Some((false, 0.5)),
                Some((false, 0.6))
            ]
        ))
    );
    chart.edits.plot_layout = Some(ChartPlotLayoutEdit::Automatic);
    assert!(update_plot_manual_layout(&mut xml, &chart, false).unwrap());
    let saved = super::xml::parse(&xml.bytes()).unwrap();
    let plot = saved
        .child_ns("chart", C)
        .unwrap()
        .child_ns("plotArea", C)
        .unwrap();
    assert_eq!(
        plot.child_ns("layout", "urn:other").unwrap().attr("marker"),
        Some("keep")
    );
    let layout = plot.child_ns("layout", C).unwrap();
    assert!(layout.child_ns("manualLayout", C).is_none());
    assert_eq!(
        layout
            .child_ns("manualLayout", "urn:other")
            .unwrap()
            .attr("marker"),
        Some("keep")
    );
}

fn update_plot_manual_layout(xml: &mut Element, chart: &Chart, rebound: bool) -> Result<bool> {
    let edit = chart.edits.plot_layout.or_else(|| {
        (rebound && chart.source_xml.is_none()).then_some(ChartPlotLayoutEdit::Automatic)
    });
    let Some(edit) = edit else { return Ok(false) };
    let plot = xml
        .child_ns_mut("chart", C)
        .and_then(|chart| chart.child_ns_mut("plotArea", C))
        .ok_or("グラフ領域がありません")?;
    let ChartPlotLayoutEdit::Manual {
        inner,
        coordinates: [x, y, w, h],
    } = edit
    else {
        let Some(layout) = plot.child_ns_mut("layout", C) else {
            return Ok(false);
        };
        let present = layout.child_ns("manualLayout", C).is_some();
        if present {
            layout.remove_ns("manualLayout", C);
        }
        return Ok(present);
    };
    if w == 0
        || h == 0
        || u64::from(x) + u64::from(w) > 1_000_000
        || u64::from(y) + u64::from(h) > 1_000_000
    {
        return Err("プロット領域の配置がグラフの範囲外です".into());
    }
    if plot.child_ns("layout", C).is_none() {
        plot.children
            .insert(0, Node::Element(plot.new_child("layout")));
    }
    let layout = plot.child_ns_mut("layout", C).unwrap();
    if layout.child_ns("manualLayout", C).is_none() {
        layout
            .children
            .insert(0, Node::Element(layout.new_child("manualLayout")));
    }
    let manual = layout.child_ns_mut("manualLayout", C).unwrap();
    let order = [
        "layoutTarget",
        "xMode",
        "yMode",
        "wMode",
        "hMode",
        "x",
        "y",
        "w",
        "h",
        "extLst",
    ];
    for (index, value) in [
        if inner { "inner" } else { "outer" },
        "edge",
        "edge",
        "factor",
        "factor",
    ]
    .into_iter()
    .enumerate()
    {
        set_axis_value(manual, order[index], value, &order[index + 1..]);
    }
    for (index, value) in [x, y, w, h].into_iter().enumerate() {
        let index = index + 5;
        set_axis_value(
            manual,
            order[index],
            &(f64::from(value) / 1_000_000.).to_string(),
            &order[index + 1..],
        );
    }
    Ok(true)
}

fn read_manual_chart_layout(layout: &Element) -> Option<ChartLayoutCoordinates> {
    let mut coordinates = [None; 4];
    for (index, (name, mode)) in [
        ("x", "xMode"),
        ("y", "yMode"),
        ("w", "wMode"),
        ("h", "hMode"),
    ]
    .into_iter()
    .enumerate()
    {
        let Some(value) = layout.child_ns(name, C) else {
            continue;
        };
        let edge = match layout
            .child_ns(mode, C)
            .and_then(|node| node.attr("val"))
            .map(str::trim)
        {
            Some("edge") => true,
            Some("factor") | None => false,
            _ => return None,
        };
        let minimum = if !edge && index < 2 { -1. } else { 0. };
        let value = value.attr("val")?.trim().parse::<f32>().ok()?;
        if !(minimum..=1.).contains(&value) {
            return None;
        }
        coordinates[index] = Some((edge, value));
    }
    coordinates
        .iter()
        .any(Option::is_some)
        .then_some(coordinates)
}
fn update_chart_area_paint(xml: &mut Element, chart: &Chart, full: bool) -> Result<bool> {
    let edited = chart.edits.chart_paint.contains(&true) || chart.edits.chart_shadow;
    if !edited
        && !(full
            && (chart.chart_paint.fill.is_some()
                || chart.chart_paint.gradient.is_some()
                || chart.chart_paint.line.is_some()
                || chart.chart_paint.shadow.is_some()))
    {
        return Ok(false);
    }
    let followers = &[
        "txPr",
        "externalData",
        "printSettings",
        "userShapes",
        "extLst",
    ];
    update_chart_box_paint(
        xml,
        chart.chart_paint.fill,
        chart.chart_paint.gradient.as_ref(),
        chart.chart_paint.line.as_ref(),
        chart.edits.chart_paint,
        full,
        followers,
    );
    update_chart_box_shadow(
        xml,
        followers,
        chart.chart_paint.shadow.as_ref(),
        chart.edits.chart_shadow,
        full,
    )?;
    Ok(true)
}

fn update_plot_paint(xml: &mut Element, chart: &Chart, full: bool) -> Result<bool> {
    let edited = chart.edits.plot_paint.contains(&true) || chart.edits.plot_shadow;
    if !edited
        && !(full
            && (chart.plot_paint.fill.is_some()
                || chart.plot_paint.gradient.is_some()
                || chart.plot_paint.line.is_some()
                || chart.plot_paint.shadow.is_some()))
    {
        return Ok(false);
    }
    let plot = xml
        .child_mut("chart")
        .and_then(|chart| chart.child_mut("plotArea"))
        .ok_or("グラフ領域がありません")?;
    update_chart_box_paint(
        plot,
        chart.plot_paint.fill,
        chart.plot_paint.gradient.as_ref(),
        chart.plot_paint.line.as_ref(),
        chart.edits.plot_paint,
        full,
        &["extLst"],
    );
    update_chart_box_shadow(
        plot,
        &["extLst"],
        chart.plot_paint.shadow.as_ref(),
        chart.edits.plot_shadow,
        full,
    )?;
    Ok(true)
}

fn update_chart_box_shadow(
    node: &mut Element,
    followers: &[&str],
    shadow: Option<&ShapeShadow>,
    edited: bool,
    full: bool,
) -> Result<()> {
    let existing = node.child("spPr");
    let effects = existing.and_then(|props| props.child("effectLst"));
    if !(edited || full && shadow.is_some() && effects.is_none()) {
        return Ok(());
    }
    if existing.is_some_and(|props| props.child("effectDag").is_some()) {
        if edited {
            return Err("複合効果を持つ影は編集できません".into());
        }
        return Ok(());
    }
    if shadow.is_none() && effects.is_none() {
        return Ok(());
    }
    let properties = chart_box_properties(node, followers);
    let shadow = shadow.map(super::shapes::shadow_xml).transpose()?;
    super::shapes::patch_effects(properties, vec![("outerShdw", shadow)], None);
    Ok(())
}

pub(crate) fn chart_box_shadow_locked(chart: &Chart, area: &str) -> bool {
    let Some(xml) = chart
        .source_xml
        .as_deref()
        .and_then(|xml| super::xml::parse(xml).ok())
    else {
        return false;
    };
    let node = match area {
        "plotArea" => xml.child("chart").and_then(|chart| chart.child("plotArea")),
        "legend" => legend_node(&xml),
        _ => Some(&xml),
    };
    node.and_then(|node| node.child("spPr"))
        .is_some_and(|props| props.child("effectDag").is_some())
}

fn chart_box_properties<'a>(parent: &'a mut Element, followers: &[&str]) -> &'a mut Element {
    if parent.child("spPr").is_none() {
        let properties = parent.new_child("spPr");
        let at = parent.children.iter().position(|node| {
            matches!(node, Node::Element(element) if followers.contains(&element.local()))
        }).unwrap_or(parent.children.len());
        parent.children.insert(at, Node::Element(properties));
    }
    parent.child_mut("spPr").unwrap()
}

fn update_chart_box_paint(
    parent: &mut Element,
    background: Option<[u8; 4]>,
    gradient: Option<&ChartFillGradient>,
    outline: Option<&ChartGridline>,
    [fill, line_color, line_width, line_dash]: [bool; 4],
    full: bool,
    followers: &[&str],
) {
    let reconstruct_paint = full
        && parent.child("spPr").is_none()
        && (background.is_some() || gradient.is_some() || outline.is_some());
    if reconstruct_paint || fill || line_color || line_width || line_dash {
        let properties = chart_box_properties(parent, followers);
        if reconstruct_paint || fill {
            if let Some(gradient) = gradient {
                replace_paint_element(properties, Some(gradient.to_shape_xml()), true);
            } else {
                replace_paint(properties, background, true);
            }
        }
        if let Some(outline) = outline
            && (reconstruct_paint || line_color || line_width || line_dash)
        {
            if properties.child("ln").is_none() {
                let at = properties.children.iter().position(|node| {
                    matches!(node, Node::Element(element) if matches!(element.local(), "effectLst" | "effectDag" | "scene3d" | "sp3d" | "extLst"))
                }).unwrap_or(properties.children.len());
                properties
                    .children
                    .insert(at, Node::Element(Element::new("a:ln")));
            }
            let line = properties.child_mut("ln").unwrap();
            if reconstruct_paint || line_color {
                replace_paint(line, outline.color, false);
            }
            update_line_outline(
                line,
                &outline.outline,
                reconstruct_paint || line_width,
                reconstruct_paint || line_dash,
            );
        }
    }
}

#[test]
fn hiding_and_restoring_a_legend_preserves_foreign_elements() {
    let mut xml = super::xml::parse(format!(r#"<c:chartSpace xmlns:c="{C}" xmlns:o="urn:other"><o:extLst marker="keep"/><c:chart><o:legend marker="keep"/><c:legend><o:legendEntry><o:idx val="1"/></o:legendEntry><c:legendEntry><c:idx val="1"/></c:legendEntry></c:legend></c:chart></c:chartSpace>"#).as_bytes()).unwrap();
    let mut chart: Chart =
        serde_json::from_value(serde_json::json!({"kind":"棒","title":"凡例","range":"A1:B3"}))
            .unwrap();
    chart.series_legend = false;
    chart.edits.legend_points_hidden.insert(1, true);
    update_legend(&mut xml, &chart, false).unwrap();
    let mut saved = super::xml::parse(&xml.bytes()).unwrap();
    assert!(
        saved
            .child_ns("chart", C)
            .unwrap()
            .child_ns("legend", C)
            .is_none()
    );
    assert_eq!(deleted_legend_indices(&saved), BTreeSet::from([1]));
    chart.series_legend = true;
    update_legend(&mut saved, &chart, false).unwrap();
    let saved = super::xml::parse(&saved.bytes()).unwrap();
    let root = saved.child_ns("chart", C).unwrap();
    assert_eq!(
        root.child_ns("legend", "urn:other").unwrap().attr("marker"),
        Some("keep")
    );
    assert_eq!(
        saved
            .child_ns("extLst", "urn:other")
            .unwrap()
            .attr("marker"),
        Some("keep")
    );
    let legend = root.child_ns("legend", C).unwrap();
    assert!(
        legend
            .child_ns("legendEntry", "urn:other")
            .unwrap()
            .child("delete")
            .is_none()
    );
    assert_eq!(deleted_legend_indices(&saved), BTreeSet::from([1]));
}

fn update_legend(xml: &mut Element, chart: &Chart, full: bool) -> Result<()> {
    let mut legend = legend_node(xml).cloned().unwrap_or_else(|| {
        let mut node = xml.new_child("legend");
        node.push(
            node.new_child("legendPos")
                .with("val", chart.legend_side().xml()),
        );
        node.push(node.new_child("layout"));
        node
    });
    let mut entries = chart.edits.legend_points_hidden.clone();
    if chart
        .edits
        .series
        .values()
        .any(|series| series.legend_hidden.is_some())
    {
        let group = xml
            .child("chart")
            .and_then(|chart| chart.child("plotArea"))
            .and_then(primary_chart_group)
            .ok_or("グラフの系列がありません")?;
        for (index, series) in group
            .elements()
            .filter(|node| node.local() == "ser")
            .enumerate()
        {
            let Some(hidden) = chart
                .edits
                .series
                .get(&index)
                .and_then(|edit| edit.legend_hidden)
            else {
                continue;
            };
            let id = legend_entry_index(series).ok_or("グラフの系列番号が不正です")?;
            entries.insert(id, hidden);
        }
    }
    for (id, hidden) in entries {
        let mut found = false;
        for entry in legend.elements_mut().filter(|entry| {
            entry.local() == "legendEntry"
                && entry.namespace_uri() == Some(C)
                && legend_entry_index(entry) == Some(id)
        }) {
            set_axis_value(entry, "delete", if hidden { "1" } else { "0" }, &["txPr"]);
            found = true;
        }
        if hidden && !found {
            let mut entry = legend.new_child("legendEntry");
            entry.push(entry.new_child("idx").with("val", &id.to_string()));
            entry.push(entry.new_child("delete").with("val", "1"));
            let at = legend.children.iter().position(|node| {
                    matches!(node, Node::Element(e) if matches!(e.local(), "layout" | "overlay" | "spPr" | "txPr" | "extLst"))
                }).unwrap_or(legend.children.len());
            legend.children.insert(at, Node::Element(entry));
        }
    }
    if full || chart.edits.legend_position {
        if chart.edits.legend_position
            && chart.edits.legend_layout.is_none()
            && chart.edits.legend_relative_offsets.is_none()
            && let Some(layout) = legend.child_ns_mut("layout", C)
        {
            layout.remove_ns("manualLayout", C);
        }
        if let Some(pos) = legend.child_ns_mut("legendPos", C) {
            pos.set("val", chart.legend_side().xml());
        } else {
            legend.children.insert(
                0,
                Node::Element(
                    Element::new(&qualified(&legend, "legendPos"))
                        .with("val", chart.legend_side().xml()),
                ),
            );
        }
    }
    if let Some(coordinates) = legend_layout_edit(chart) {
        let [x, y, w, h] = coordinates;
        let valid_extent = |position: Option<(bool, i64)>, size: Option<(bool, i64)>| {
            let length = size.map_or(0, |(_, length)| length);
            size.is_none_or(|_| length > 0 && length <= 1_000_000)
                && position.is_none_or(|(edge, offset)| {
                    if edge {
                        offset >= 0 && offset + length <= 1_000_000
                    } else {
                        (-1_000_000..=1_000_000).contains(&offset)
                    }
                })
        };
        if coordinates.iter().all(Option::is_none) || !valid_extent(x, w) || !valid_extent(y, h) {
            return Err("凡例の配置がグラフの範囲外です".into());
        }
        if legend.child_ns("layout", C).is_none() {
            let layout = legend.new_child("layout");
            let at = legend.children.iter().position(|node| {
                matches!(node, Node::Element(e) if matches!(e.local(), "overlay" | "spPr" | "txPr" | "extLst"))
            }).unwrap_or(legend.children.len());
            legend.children.insert(at, Node::Element(layout));
        }
        let layout = legend.child_ns_mut("layout", C).unwrap();
        if layout.child_ns("manualLayout", C).is_none() {
            layout
                .children
                .insert(0, Node::Element(layout.new_child("manualLayout")));
        }
        let manual = layout.child_ns_mut("manualLayout", C).unwrap();
        let fields = [
            "xMode", "yMode", "wMode", "hMode", "x", "y", "w", "h", "extLst",
        ];
        for (index, value) in coordinates.into_iter().enumerate() {
            let mode = fields[index];
            let name = fields[index + 4];
            if let Some((edge, value)) = value {
                set_axis_value(
                    manual,
                    mode,
                    if edge { "edge" } else { "factor" },
                    &fields[index + 1..],
                );
                set_axis_value(
                    manual,
                    name,
                    &(value as f64 / 1_000_000.).to_string(),
                    &fields[index + 5..],
                );
            } else {
                manual.remove_ns(mode, C);
                manual.remove_ns(name, C);
            }
        }
    }
    if full || chart.edits.legend_overlay {
        let value = if chart.legend_overlay { "1" } else { "0" };
        if let Some(overlay) = legend.child_ns_mut("overlay", C) {
            overlay.set("val", value);
        } else {
            let pos = legend
                .children
                .iter()
                .position(
                    |n| matches!(n,Node::Element(e) if matches!(e.local(),"spPr"|"txPr"|"extLst")),
                )
                .unwrap_or(legend.children.len());
            legend.children.insert(
                pos,
                Node::Element(Element::new(&qualified(&legend, "overlay")).with("val", value)),
            );
        }
    }
    if full || chart.edits.legend_text.any() {
        update_legend_text(
            &mut legend,
            chart.legend_text.as_ref(),
            chart.edits.legend_text,
            full,
        )?;
    }
    let [fill, line_color, line_width] = chart.edits.legend_paint;
    update_chart_box_paint(
        &mut legend,
        chart.legend_fill,
        chart.legend_gradient.as_ref(),
        chart.legend_line.as_ref(),
        [fill, line_color, line_width, chart.edits.legend_line_dash],
        full,
        &["txPr", "extLst"],
    );
    update_chart_box_shadow(
        &mut legend,
        &["txPr", "extLst"],
        chart.legend_shadow.as_ref(),
        chart.edits.legend_shadow,
        full,
    )?;
    if let Some(list) = xml.child_ns_mut("extLst", C) {
        list.children
            .retain(|n| !matches!(n,Node::Element(e) if is_hidden_legend_extension(e)));
    }
    let root = xml.child_ns_mut("chart", C).ok_or("グラフがありません")?;
    root.remove_ns("legend", C);
    if chart.series_legend {
        let pos=root.children.iter().position(|n|matches!(n,Node::Element(e) if matches!(e.local(),"plotVisOnly"|"dispBlanksAs"|"showDLblsOverMax"|"extLst"))).unwrap_or(root.children.len());
        root.children.insert(pos, Node::Element(legend));
    } else {
        let mut ext = xml.new_child("ext").with("uri", HIDDEN_LEGEND);
        let mut wrapper =
            Element::new("wxele:hiddenLegend").with("xmlns:wxele", "urn:wxele:chart:1");
        wrapper.push(legend);
        ext.push(wrapper);
        if xml.child_ns("extLst", C).is_none() {
            xml.push(xml.new_child("extLst"));
        }
        xml.child_ns_mut("extLst", C).unwrap().push(ext);
    }
    Ok(())
}
fn pie_explosion(element: &Element) -> Option<u32> {
    element.child("explosion")?.attr("val")?.parse().ok()
}

fn pie_point_explosions(series: &Element) -> BTreeMap<u32, u32> {
    pie_points(series)
        .filter_map(|(index, point)| Some((index, pie_explosion(point)?)))
        .collect()
}

fn pie_point_colors(series: &Element, theme: &BTreeMap<String, [u8; 3]>) -> BTreeMap<u32, [u8; 4]> {
    pie_points(series)
        .filter_map(|(index, point)| Some((index, pie_fill(point.child("spPr")?, theme)?)))
        .collect()
}

fn pie_fill(properties: &Element, theme: &BTreeMap<String, [u8; 3]>) -> Option<[u8; 4]> {
    if properties.child("noFill").is_some() {
        Some([0; 4])
    } else {
        super::shapes::color(properties.child("solidFill")?, theme)
    }
}

fn pie_points(series: &Element) -> impl Iterator<Item = (u32, &Element)> {
    series
        .elements()
        .filter(|e| e.local() == "dPt")
        .filter_map(|point| Some((point.child("idx")?.attr("val")?.parse().ok()?, point)))
}

pub(crate) fn edit_pie_explosion(
    chart: &mut Chart,
    ring: usize,
    point: Option<u32>,
    value: Option<u32>,
    point_count: Option<u32>,
) -> Result<bool> {
    let (source, explosion, points) = if ring == 0 {
        (
            Some(chart.range.as_str()),
            &mut chart.pie.explosion,
            &mut chart.pie.point_explosions,
        )
    } else {
        let ring = chart
            .pie
            .doughnut_rings
            .get_mut(ring - 1)
            .ok_or("リングがありません")?;
        (
            ring.range.as_deref(),
            &mut ring.explosion,
            &mut ring.point_explosions,
        )
    };
    if let Some(index) = point {
        if index >= 10_000
            || point_count
                .or_else(|| {
                    source
                        .and_then(range)
                        .map(|(first, _, last, _)| last - first + 1)
                })
                .is_none_or(|count| index >= count)
        {
            return Err("系列内のデータ点番号を指定してください".into());
        }
        if points.get(&index).copied() == value {
            return Ok(false);
        }
        if let Some(value) = value {
            points.insert(index, value);
        } else {
            points.remove(&index);
        }
        if ring == 0 {
            chart.edits.pie_point_explosions.insert(index);
        } else {
            chart
                .edits
                .pie_ring_explosions
                .entry(ring)
                .or_default()
                .points
                .insert(index);
        }
    } else {
        let value = value.ok_or("切り離し率を指定してください")?;
        if *explosion == value {
            return Ok(false);
        }
        *explosion = value;
        if ring == 0 {
            chart.edits.pie_explosion = true;
        } else {
            chart
                .edits
                .pie_ring_explosions
                .entry(ring)
                .or_default()
                .series = true;
        }
    }
    Ok(true)
}

fn pie_explosion_changed(edits: &ChartEdits) -> bool {
    edits.pie_explosion
        || !edits.pie_point_explosions.is_empty()
        || !edits.pie_ring_explosions.is_empty()
}

fn write_pie_explosion(group: &mut Element, chart: &Chart) -> bool {
    let mut changed = false;
    for (index, series) in group
        .elements_mut()
        .filter(|e| e.local() == "ser")
        .enumerate()
    {
        let (default, points, edits) = if index == 0 {
            (
                chart.edits.pie_explosion.then_some(chart.pie.explosion),
                &chart.pie.point_explosions,
                &chart.edits.pie_point_explosions,
            )
        } else if let (Some(ring), Some(edits)) = (
            chart.pie.doughnut_rings.get(index - 1),
            chart.edits.pie_ring_explosions.get(&index),
        ) {
            (
                edits.series.then_some(ring.explosion),
                &ring.point_explosions,
                &edits.points,
            )
        } else {
            continue;
        };
        if default.is_some() {
            set_pie_explosion(series, default);
        }
        for index in edits {
            write_point_explosion(series, *index, points.get(index).copied());
        }
        changed |= default.is_some() || !edits.is_empty();
    }
    changed
}

fn write_point_explosion(series: &mut Element, index: u32, value: Option<u32>) {
    let existing = series.elements_mut().find(|point| {
        point.local() == "dPt"
            && point
                .child("idx")
                .and_then(|idx| idx.attr("val"))
                .and_then(|value| value.parse().ok())
                == Some(index)
    });
    if let Some(point) = existing {
        set_pie_explosion(point, value);
    } else if value.is_some() {
        let mut point = series.new_child("dPt");
        point.push(point.new_child("idx").with("val", &index.to_string()));
        set_pie_explosion(&mut point, value);
        let at = series.children.iter().position(|node| {
                matches!(node, Node::Element(e) if matches!(e.local(), "dLbls" | "cat" | "val" | "extLst"))
            }).unwrap_or(series.children.len());
        series.children.insert(at, Node::Element(point));
    }
}

fn set_pie_explosion(parent: &mut Element, value: Option<u32>) {
    let Some(value) = value else {
        parent.remove("explosion");
        return;
    };
    let value = value.to_string();
    if let Some(element) = parent.child_mut("explosion") {
        element.set("val", &value);
        return;
    }
    let predecessors: &[&str] = if parent.local() == "ser" {
        &["idx", "order", "tx", "spPr"]
    } else {
        &["idx", "invertIfNegative", "marker", "bubble3D"]
    };
    let at = parent
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(e) if !predecessors.contains(&e.local())))
        .unwrap_or(parent.children.len());
    let element = parent.new_child("explosion").with("val", &value);
    parent.children.insert(at, Node::Element(element));
}

fn pie_option(group: &mut Element, name: &str, value: u16, default: u16) -> bool {
    let previous = group.child(name).and_then(|element| element.attr("val"));
    let old = if name == "holeSize" {
        previous.and_then(parse_doughnut_hole_size).map(u16::from)
    } else {
        previous.and_then(|value| value.parse::<u16>().ok())
    }
    .unwrap_or(default);
    if old == value {
        return false;
    }
    let value = if name == "holeSize" && previous.is_some_and(|value| value.trim().ends_with('%')) {
        format!("{value}%")
    } else {
        value.to_string()
    };
    if let Some(option) = group.child_mut(name) {
        option.set("val", &value);
        return true;
    }
    let prefix = group
        .name
        .rsplit_once(':')
        .map(|(p, _)| format!("{p}:"))
        .unwrap_or_default();
    let option = Element::new(&format!("{prefix}{name}")).with("val", &value);
    let index=group.children.iter().position(|n|matches!(n,Node::Element(e) if e.local()=="extLst" || (name=="firstSliceAng" && e.local()=="holeSize"))).unwrap_or(group.children.len());
    group.children.insert(index, Node::Element(option));
    true
}

pub(super) fn refresh_plot_caches(
    plot: &mut Element,
    sheet: &Sheet,
    sheets: &[Sheet],
    structural_edit: bool,
) -> bool {
    let date_groups: Vec<_> = plot
        .elements()
        .map(|group| {
            chart_axis(Some(plot), group, false).is_some_and(|axis| axis.local() == "dateAx")
        })
        .collect();
    let mut changed = false;
    for (group, date_axis) in plot.elements_mut().zip(date_groups) {
        if group.namespace_uri() != Some(C) {
            continue;
        }
        if matches!(
            group.local(),
            "barChart"
                | "lineChart"
                | "areaChart"
                | "pieChart"
                | "doughnutChart"
                | "scatterChart"
                | "bubbleChart"
                | "radarChart"
        ) || (structural_edit && group.child("ser").is_some())
        {
            changed |= refresh_chart_caches_with_date_axis(group, sheet, sheets, date_axis);
        }
    }
    changed
}

fn refresh_chart_caches(group: &mut Element, sheet: &Sheet, sheets: &[Sheet]) -> bool {
    refresh_chart_caches_with_date_axis(group, sheet, sheets, false)
}

fn refresh_chart_caches_with_date_axis(
    group: &mut Element,
    sheet: &Sheet,
    sheets: &[Sheet],
    date_axis: bool,
) -> bool {
    let mut changed = refresh_chart_label_text_caches(group, sheets);
    for series in group
        .elements_mut()
        .filter(|e| e.local() == "ser" && e.namespace_uri() == Some(C))
    {
        changed |= refresh_chart_label_text_caches(series, sheets);
        changed |= refresh_data_label_range_cache(series, sheet, sheets);
        changed |= refresh_category_levels(series, sheet, sheets);
        let mut refresh = |container: &mut Element| {
            let date_category = date_axis && container.local() == "cat";
            for reference in container.elements_mut().filter(|e| {
                e.namespace_uri() == Some(C) && matches!(e.local(), "strRef" | "numRef")
            }) {
                let source = reference.child_ns("f", C).and_then(|formula| {
                    let (name, _) = qualified_chart_area(&formula.text())?;
                    if name.contains(['[', ']']) {
                        return None;
                    }
                    if sheet_names_match(&name, &sheet.name) {
                        Some(sheet)
                    } else {
                        sheets
                            .iter()
                            .find(|source| sheet_names_match(&name, &source.name))
                    }
                });
                if let Some(source) = source {
                    changed |= refresh_reference_cache(reference, source);
                    if date_category && reference.local() == "numRef" {
                        changed |= refresh_date_category_format(reference, source);
                    }
                }
            }
        };
        for element in series
            .elements_mut()
            .filter(|e| e.namespace_uri() == Some(C))
        {
            match element.local() {
                "cat" | "val" | "xVal" | "yVal" | "bubbleSize" | "tx" => refresh(element),
                "errBars" => {
                    for side in element.elements_mut().filter(|side| {
                        side.namespace_uri() == Some(C) && matches!(side.local(), "plus" | "minus")
                    }) {
                        refresh(side);
                    }
                }
                _ => {}
            }
        }
    }
    changed
}

fn refresh_date_category_format(reference: &mut Element, sheet: &Sheet) -> bool {
    let Some((top, left, bottom, right)) = local_area(reference, sheet) else {
        return false;
    };
    if (top != bottom && left != right) || (bottom - top).max(right - left) >= 10_000 {
        return false;
    }
    let positions = (0..=(bottom - top).max(right - left)).map(|index| {
        if left == right {
            (top + index, left)
        } else {
            (top, left + index)
        }
    });
    let Some(cell) = positions
        .filter_map(|(row, col)| sheet.cell(row, col))
        .find(|cell| cell.number().is_some())
    else {
        return false;
    };
    let Some(cache) = reference.child_ns_mut("numCache", C) else {
        return false;
    };
    let format = &cell.style.number_format;
    if let Some(code) = cache.child_ns_mut("formatCode", C) {
        if chart_value(code) == *format {
            return false;
        }
        code.children = vec![Node::Text(encode_xstring(format))];
    } else {
        cache.children.insert(
            0,
            Node::Element(cache.value_child("formatCode", &encode_xstring(format))),
        );
    }
    true
}

fn refresh_category_levels(series: &mut Element, sheet: &Sheet, sheets: &[Sheet]) -> bool {
    refresh_category_levels_with_values(series, sheet, sheets, None)
}

fn rendered_points_by_row(value: &Element) -> Option<bool> {
    match value.child_ns("numLit", C)?.attr(RENDER_POINTS_BY_ROW)? {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

fn refresh_category_levels_with_values(
    series: &mut Element,
    sheet: &Sheet,
    sheets: &[Sheet],
    literal: Option<(u32, bool)>,
) -> bool {
    let Some(value) = series.child("val") else {
        return false;
    };
    let value_range = value.child("numRef").and_then(|reference| {
        let (sheet, area) = qualified_chart_area(&reference.child("f")?.text())?;
        Some(GroupedChartRange { sheet, area })
    });
    let Some(count) = literal
        .map(|(count, _)| count)
        .or_else(|| {
            value_range.as_ref().map(|source| {
                let (r, c, z, d) = source.area;
                (z - r).max(d - c) + 1
            })
        })
        .or_else(|| {
            value
                .child("numLit")?
                .child("ptCount")?
                .attr("val")?
                .parse()
                .ok()
        })
        .filter(|count| (1..=10_000).contains(count))
    else {
        return false;
    };
    let prefer_rows = literal
        .map(|(_, direction)| direction)
        .or_else(|| rendered_points_by_row(value));
    let Some(reference) = series
        .child_mut("cat")
        .and_then(|cat| cat.child_mut("multiLvlStrRef"))
    else {
        return false;
    };
    let Some(levels) = chart_category_levels(reference, count, value_range.as_ref(), prefer_rows)
    else {
        return false;
    };
    let source = if sheet_names_match(&levels.range.sheet, &sheet.name) {
        Some(sheet)
    } else {
        levels.range.source(sheets)
    };
    let Some(source) = source else { return false };
    let mut cache = reference
        .child("multiLvlStrCache")
        .cloned()
        .unwrap_or_else(|| reference.new_child("multiLvlStrCache"));
    let mut nodes = levels
        .positions(0)
        .map(|_| cache.new_child("lvl"))
        .collect::<Vec<_>>();
    for index in 0..count {
        for (node, (row, col)) in nodes.iter_mut().zip(levels.positions(index)) {
            if let Some(cell) = source
                .cell(row, col)
                .filter(|cell| !cell.display.is_empty())
            {
                let mut point = node.new_child("pt").with("idx", &index.to_string());
                point.push(point.value_child("v", &encode_xstring(&cell.display)));
                node.push(point);
            }
        }
    }
    cache.remove("lvl");
    cache.remove("ptCount");
    let children = std::iter::once(cache.new_child("ptCount").with("val", &count.to_string()))
        // OOXML lists the innermost level first.
        .chain(nodes.into_iter().rev())
        .map(Node::Element);
    cache.children.splice(0..0, children);
    if reference
        .child("multiLvlStrCache")
        .is_some_and(|old| old.bytes() == cache.bytes())
    {
        return false;
    }
    reference.remove("multiLvlStrCache");
    let index = reference
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(e) if e.local() == "extLst"))
        .unwrap_or(reference.children.len());
    reference.children.insert(index, Node::Element(cache));
    true
}

pub(super) fn refresh_chart_text_caches(root: &mut Element, sheets: &[Sheet]) -> bool {
    fn refresh(tx: Option<&mut Element>, sheets: &[Sheet]) -> bool {
        if let Some(reference) = tx.and_then(|tx| tx.child_ns_mut("strRef", C))
            && let Some((sheet, _, _)) = reference
                .child_ns("f", C)
                .and_then(|formula| label_formula_cell(&formula.text(), sheets))
        {
            return refresh_reference_cache(reference, sheet);
        }
        false
    }
    let mut changed = refresh(
        root.child_ns_mut("title", C)
            .and_then(|title| title.child_ns_mut("tx", C)),
        sheets,
    );
    if let Some(plot) = root.child_ns_mut("plotArea", C) {
        for axis in plot.elements_mut().filter(|e| {
            e.namespace_uri() == Some(C) && matches!(e.local(), "catAx" | "dateAx" | "valAx")
        }) {
            changed |= refresh(
                axis.child_ns_mut("title", C)
                    .and_then(|title| title.child_ns_mut("tx", C)),
                sheets,
            );
            if let Some(units) = axis.child_ns_mut("dispUnits", C) {
                if let Some(label) = units.child_ns_mut("dispUnitsLbl", C) {
                    changed |= refresh(label.child_ns_mut("tx", C), sheets);
                } else if let Some(mut label) = hidden_display_unit_label(units)
                    && refresh(label.child_ns_mut("tx", C), sheets)
                    && let Some(stored) = units
                        .child_mut("extLst")
                        .and_then(|list| {
                            list.elements_mut()
                                .find(|ext| ext.attr("uri") == Some(HIDDEN_DISPLAY_UNIT_LABEL_URI))
                        })
                        .and_then(|ext| ext.child_ns_mut("label", HIDDEN_DISPLAY_UNIT_LABEL_URI))
                {
                    stored.children = vec![Node::Text(
                        String::from_utf8(label.bytes()).expect("XML serializer emits UTF-8"),
                    )];
                    changed = true;
                }
            }
        }
        if let Some(scatter) = plot.child_ns_mut("scatterChart", C) {
            for series in scatter
                .elements_mut()
                .filter(|node| node.local() == "ser" && node.namespace_uri() == Some(C))
            {
                changed |= refresh(series.child_ns_mut("tx", C), sheets);
            }
        }
    }
    changed
}

fn refresh_chart_label_text_caches(parent: &mut Element, sheets: &[Sheet]) -> bool {
    let Some(labels) = parent.child_ns_mut("dLbls", C) else {
        return false;
    };
    let mut changed = false;
    for label in labels
        .elements_mut()
        .filter(|node| node.local() == "dLbl" && node.namespace_uri() == Some(C))
    {
        let Some(reference) = label
            .child_ns_mut("tx", C)
            .and_then(|tx| tx.child_ns_mut("strRef", C))
        else {
            continue;
        };
        let Some(formula) = reference.child_ns("f", C).map(Element::text) else {
            continue;
        };
        if broken_chart_reference(&formula) {
            if reference.child_ns("strCache", C).is_some() {
                reference.remove_ns("strCache", C);
                changed = true;
            }
        } else if let Some((sheet, _, _)) = label_formula_cell(&formula, sheets) {
            changed |= refresh_reference_cache(reference, sheet);
        }
    }
    changed
}

#[test]
fn linked_chart_text_refresh_uses_the_standard_vocabulary() {
    let foreign = "urn:vendor-chart-text";
    let mut chart = super::xml::parse(
        format!(
            r#"
        <c:chart xmlns:c="{C}" xmlns:x="{foreign}">
          <x:title><x:tx>vendor title</x:tx></x:title>
          <c:title><c:tx>
            <x:strRef><x:f>Other!$A$1</x:f></x:strRef>
            <c:strRef><x:f>Other!$A$1</x:f><c:f>Data!$A$1</c:f></c:strRef>
          </c:tx></c:title>
          <c:plotArea><c:barChart><c:ser>
            <x:dLbls><x:dLbl>vendor label</x:dLbl></x:dLbls>
            <c:dLbls><c:dLbl><c:idx val="0"/><c:tx><c:strRef>
              <x:f>Other!$B$1</x:f><c:f>Data!$B$1</c:f>
            </c:strRef></c:tx></c:dLbl></c:dLbls>
          </c:ser></c:barChart></c:plotArea>
        </c:chart>"#
        )
        .as_bytes(),
    )
    .unwrap();
    let mut sheet = Sheet::new("Data");
    sheet.ensure_cell(1, 1).display = "新しい題".into();
    sheet.ensure_cell(1, 2).display = "新しいラベル".into();
    assert!(refresh_chart_text_caches(
        &mut chart,
        std::slice::from_ref(&sheet)
    ));
    assert!(refresh_plot_caches(
        chart.child_ns_mut("plotArea", C).unwrap(),
        &sheet,
        std::slice::from_ref(&sheet),
        false
    ));
    let group = chart
        .child_ns("plotArea", C)
        .unwrap()
        .child_ns("barChart", C)
        .unwrap();
    let labels = read_styled_pie_labels(
        group,
        group.child_ns("ser", C),
        None,
        None,
        &BTreeMap::new(),
    );
    let label = &labels.points[&0];
    assert_eq!(label.custom_text.as_deref(), Some("新しいラベル"));
    assert_eq!(label.custom_text_reference.as_deref(), Some("Data!$B$1"));
    let xml = String::from_utf8(chart.bytes()).unwrap();
    for value in ["新しい題", "新しいラベル", "vendor title", "vendor label"] {
        assert!(xml.contains(value), "{value}");
    }
    assert!(!refresh_chart_text_caches(&mut chart, &[sheet]));
}

#[test]
fn cross_sheet_point_label_caches_refresh_for_each_bar_series() {
    let mut plot = super::xml::parse(
        br#"
        <c:plotArea xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart">
          <c:barChart>
            <c:ser><c:dLbls><c:dLbl><c:idx val="0"/>
              <c:tx><c:strRef><c:f>'Data'!$A$1</c:f>
                <c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>Old</c:v></c:pt></c:strCache>
              </c:strRef></c:tx>
            </c:dLbl></c:dLbls></c:ser>
            <c:ser><c:dLbls><c:dLbl><c:idx val="0"/>
              <c:tx><c:strRef><c:f>'Data'!$B$1</c:f></c:strRef></c:tx>
            </c:dLbl></c:dLbls></c:ser>
          </c:barChart>
        </c:plotArea>
    "#,
    )
    .unwrap();
    let sheet = Sheet::new("Chart");
    let mut data = Sheet::new("Data");
    data.ensure_cell(1, 1).display = "変更後の見出し".into();
    data.ensure_cell(1, 2).display = "もう一つの系列".into();
    let sources = [data];
    assert!(refresh_plot_caches(&mut plot, &sheet, &sources, false));
    let values: Vec<_> = plot
        .child("barChart")
        .unwrap()
        .elements()
        .map(|series| {
            series
                .child_ns("dLbls", C)
                .unwrap()
                .child("dLbl")
                .unwrap()
                .child("tx")
                .unwrap()
                .child("strRef")
                .unwrap()
                .child("strCache")
                .unwrap()
                .child("pt")
                .unwrap()
                .child("v")
                .unwrap()
                .text()
        })
        .collect();
    assert_eq!(values, ["変更後の見出し", "もう一つの系列"]);
    assert!(!refresh_plot_caches(&mut plot, &sheet, &sources, false));
    fn reference(plot: &mut Element) -> &mut Element {
        plot.child_mut("barChart")
            .unwrap()
            .child_mut("ser")
            .unwrap()
            .child_ns_mut("dLbls", C)
            .unwrap()
            .child_mut("dLbl")
            .unwrap()
            .child_mut("tx")
            .unwrap()
            .child_mut("strRef")
            .unwrap()
    }
    reference(&mut plot).child_mut("f").unwrap().children = vec![Node::Text("'Data'!#REF!".into())];
    assert!(refresh_plot_caches(&mut plot, &sheet, &sources, false));
    assert!(reference(&mut plot).child("strCache").is_none());
}

#[test]
fn chart_cache_refresh_preserves_foreign_elements_with_chart_names() {
    let foreign = "urn:other-chart-metadata";
    let mut plot = super::xml::parse(
        format!(
            r#"
        <c:plotArea xmlns:c="{C}" xmlns:x="{foreign}">
          <c:scatterChart><c:ser><c:xVal><c:numRef>
            <x:f>Wrong!$A$1:$A$2</x:f><c:f>Source!$A$1:$A$2</c:f>
            <x:numCache><x:pt idx="0"><x:v>foreign-cache</x:v></x:pt></x:numCache>
            <c:numCache>
              <x:ptCount val="7"/><c:ptCount val="2"/>
              <c:pt idx="0"><x:v>metadata</x:v><c:v>100</c:v></c:pt>
              <x:pt idx="0"><x:v>foreign-point</x:v></x:pt>
              <c:pt idx="1"><c:v>200</c:v></c:pt>
            </c:numCache>
          </c:numRef></c:xVal></c:ser></c:scatterChart>
        </c:plotArea>"#
        )
        .as_bytes(),
    )
    .unwrap();
    let mut sheet = Sheet::new("Source");
    sheet.ensure_cell(1, 1).value = "3".into();
    assert!(refresh_plot_caches(&mut plot, &sheet, &[], false));
    let reopened = super::xml::parse(&plot.bytes()).unwrap();
    let reference = reopened
        .child_ns("scatterChart", C)
        .unwrap()
        .child_ns("ser", C)
        .unwrap()
        .child_ns("xVal", C)
        .unwrap()
        .child_ns("numRef", C)
        .unwrap();
    let cache = reference.child_ns("numCache", C).unwrap();
    let point = cache.child_ns("pt", C).unwrap();
    assert_eq!(point.child_ns("v", C).unwrap().text(), "3");
    assert_eq!(point.child_ns("v", foreign).unwrap().text(), "metadata");
    assert_eq!(
        cache.child_ns("ptCount", foreign).unwrap().attr("val"),
        Some("7")
    );
    assert_eq!(
        cache
            .child_ns("pt", foreign)
            .unwrap()
            .child_ns("v", foreign)
            .unwrap()
            .text(),
        "foreign-point"
    );
    assert_eq!(
        reference
            .child_ns("numCache", foreign)
            .unwrap()
            .child_ns("pt", foreign)
            .unwrap()
            .child_ns("v", foreign)
            .unwrap()
            .text(),
        "foreign-cache"
    );
    assert_eq!(
        cache
            .elements()
            .filter(|node| node.local() == "pt" && node.namespace_uri() == Some(C))
            .count(),
        1
    );
    assert!(!refresh_plot_caches(&mut plot, &sheet, &[], false));
}

#[test]
fn numeric_chart_caches_distinguish_cross_sheet_errors_from_empty_cells() {
    let formula = "'集計 DONNÉES D''ÉTÉ!'!$A$1:$A$3";
    let mut plot = super::xml::parse(
        format!(
            r#"
        <c:plotArea xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart">
          <c:lineChart><c:ser><c:val><c:numRef>
            <c:f>{formula}</c:f>
            <c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="3"/>
              <c:pt idx="0"><c:v>99</c:v></c:pt>
              <c:pt idx="1"><c:v>99</c:v></c:pt>
              <c:pt idx="2"><c:v>99</c:v></c:pt>
            </c:numCache>
          </c:numRef></c:val></c:ser></c:lineChart>
        </c:plotArea>
    "#
        )
        .as_bytes(),
    )
    .unwrap();
    let chart_sheet = Sheet::new("Chart");
    let mut sources = [Sheet::new("集計 Données d'été!")];
    let number = sources[0].ensure_cell(1, 1);
    number.value_type = 1;
    number.value = "12".into();
    number.display = "12".into();
    let error = sources[0].ensure_cell(2, 1);
    error.value_type = 16;
    error.value = "#N/A".into();
    let (sheet, area) = qualified_chart_area(formula).unwrap();
    assert!(GroupedChartRange { sheet, area }.source(&sources).is_some());
    assert_eq!(
        chart_linked_cell_text("'集計 DONNÉES D''ÉTÉ!'!$A$1", &sources),
        Some("12")
    );
    let points = |plot: &Element| {
        let cache = plot
            .child("lineChart")
            .unwrap()
            .child("ser")
            .unwrap()
            .child("val")
            .unwrap()
            .child("numRef")
            .unwrap()
            .child("numCache")
            .unwrap();
        chart_numeric_points(cache, None).unwrap()
    };
    assert!(refresh_plot_caches(
        &mut plot,
        &chart_sheet,
        &sources,
        false
    ));
    let cached = points(&plot);
    assert_eq!(cached.count, 3);
    assert_eq!(
        cached.points,
        BTreeMap::from([(0, "12".into()), (1, "#N/A".into())])
    );
    assert!(!refresh_plot_caches(
        &mut plot,
        &chart_sheet,
        &sources,
        false
    ));
    sources[0].ensure_cell(2, 1).value = "#DIV/0!".into();
    assert!(refresh_plot_caches(
        &mut plot,
        &chart_sheet,
        &sources,
        false
    ));
    assert_eq!(points(&plot).points[&1], "#DIV/0!");
}

#[test]
fn broken_point_label_references_do_not_use_stale_cached_text() {
    let mut label = PieLabel {
        custom_text_reference: Some("'Data'!#REF!".into()),
        custom_text: Some("古い値".into()),
        ..Default::default()
    };
    let mut source = Sheet::new("Data");
    source.ensure_cell(1, 1).display = "新しい値".into();
    let sheets = [source];
    for cached in [false, true] {
        assert_eq!(
            pie_label_display_text(&label, &sheets, cached, None),
            Some("#REF!")
        );
    }
    label.custom_text_reference = Some("'Data'!$A$1".into());
    assert_eq!(
        pie_label_display_text(&label, &sheets, false, None),
        Some("新しい値")
    );
    assert_eq!(
        pie_label_display_text(&label, &sheets, true, None),
        Some("古い値")
    );
}

fn refresh_reference_cache(reference: &mut Element, sheet: &Sheet) -> bool {
    let Some((a, b, z, d)) = reference
        .child_ns("f", C)
        .and_then(|formula| local_formula_area(&formula.text(), sheet))
    else {
        return false;
    };
    if (b != d && a != z) || (z - a).max(d - b) >= 10000 {
        return false;
    }
    let numeric = reference.local() == "numRef";
    let positions = if b == d {
        (a..=z).map(|r| (r, b)).collect::<Vec<_>>()
    } else {
        (b..=d).map(|c| (a, c)).collect::<Vec<_>>()
    };
    let values = positions
        .into_iter()
        .map(|(r, c)| {
            if numeric {
                let cell = sheet.cell(r, c)?;
                if cell.value_type == 16 && !cell.value.is_empty() {
                    Some(cell.value.clone())
                } else {
                    cell.number().map(|number| number.to_string())
                }
            } else {
                Some(
                    sheet
                        .cell(r, c)
                        .map(|c| c.display.clone())
                        .unwrap_or_default(),
                )
            }
        })
        .collect::<Vec<_>>();
    let cache_name = if numeric { "numCache" } else { "strCache" };
    let mut cache = reference
        .child_ns(cache_name, C)
        .cloned()
        .unwrap_or_else(|| reference.new_child(cache_name));
    if !rewrite_chart_cache(&mut cache, values, numeric, |name| {
        reference.new_child(name)
    }) {
        return false;
    }
    install_reference_cache(reference, cache_name, C, cache);
    true
}

fn new_default_chart_node(name: &str) -> Element {
    let mut child = Element::new(name).with("xmlns", C);
    child.resolve_created_namespaces();
    child
}

fn rewrite_chart_cache(
    cache: &mut Element,
    values: Vec<Option<String>>,
    numeric: bool,
    make_child: impl Fn(&str) -> Element,
) -> bool {
    let points = cache
        .elements()
        .filter(|e| e.local() == "pt" && e.namespace_uri() == Some(C))
        .filter_map(|e| Some((e.attr("idx")?.parse::<usize>().ok()?, e.clone())))
        .collect::<BTreeMap<_, _>>();
    let same = cache
        .child_ns("ptCount", C)
        .and_then(|e| e.attr("val"))
        .and_then(|v| v.parse::<usize>().ok())
        == Some(values.len())
        && points.len() == values.iter().filter(|v| v.is_some()).count()
        && values.iter().enumerate().all(|(i, v)| {
            let Some(v) = v else {
                return !points.contains_key(&i);
            };
            points
                .get(&i)
                .and_then(|p| p.child_ns("v", C))
                .is_some_and(|e| {
                    let previous = chart_value(e);
                    if numeric {
                        match (previous.parse::<f64>(), v.parse::<f64>()) {
                            (Ok(old), Ok(new)) => old == new,
                            _ => previous == *v,
                        }
                    } else {
                        previous == *v
                    }
                })
        });
    if same {
        return false;
    }
    let mut count = cache
        .child_ns("ptCount", C)
        .cloned()
        .unwrap_or_else(|| make_child("ptCount"));
    count.set("val", &values.len().to_string());
    cache
        .children
        .retain(|n| !matches!(n,Node::Element(e)if matches!(e.local(),"pt"|"ptCount") && e.namespace_uri()==Some(C)));
    let mut nodes = vec![Node::Element(count)];
    for (i, value) in values.into_iter().enumerate() {
        let Some(value) = value else {
            continue;
        };
        let mut point = points
            .get(&i)
            .cloned()
            .unwrap_or_else(|| make_child("pt").with("idx", &i.to_string()));
        let value = encode_xstring(&value);
        if let Some(v) = point.child_ns_mut("v", C) {
            v.children = vec![Node::Text(value)];
        } else {
            let mut v = make_child("v");
            v.children.push(Node::Text(value));
            point.children.insert(0, Node::Element(v));
        }
        nodes.push(Node::Element(point));
    }
    let index = cache
        .children
        .iter()
        .position(
            |n| matches!(n,Node::Element(e)if e.local()=="extLst" && e.namespace_uri()==Some(C)),
        )
        .unwrap_or(cache.children.len());
    cache.children.splice(index..index, nodes);
    true
}

fn refresh_data_label_range_cache(series: &mut Element, sheet: &Sheet, sheets: &[Sheet]) -> bool {
    let Some(range) = series.child_ns_mut("extLst", C).and_then(|list| {
        list.elements_mut().find_map(|extension| {
            if extension.local() == "ext"
                && extension.namespace_uri() == Some(C)
                && extension
                    .attr("uri")
                    .is_some_and(|uri| uri.eq_ignore_ascii_case(DATA_LABEL_RANGE_URI))
            {
                return extension.child_ns_mut("datalabelsRange", C15);
            }
            None
        })
    }) else {
        return false;
    };
    let Some((name, (a, b, z, d))) = range
        .child_ns("f", C15)
        .and_then(|formula| qualified_chart_area(&formula.text()))
        .filter(|(name, (a, b, z, d))| {
            !name.contains(['[', ']']) && (a == z || b == d) && (z - a).max(d - b) < 10_000
        })
    else {
        return false;
    };
    let Some(source) = std::iter::once(sheet)
        .chain(sheets)
        .find(|sheet| sheet_names_match(&name, &sheet.name))
    else {
        return false;
    };
    let values = (0..=(z - a).max(d - b))
        .map(|index| {
            let (row, col) = if a == z {
                (a, b + index)
            } else {
                (a + index, b)
            };
            Some(
                source
                    .cell(row, col)
                    .map(|cell| cell.display.clone())
                    .unwrap_or_default(),
            )
        })
        .collect();
    let mut cache = range
        .child_ns("dlblRangeCache", C15)
        .cloned()
        .unwrap_or_else(|| range.new_child("dlblRangeCache"));
    if !rewrite_chart_cache(&mut cache, values, false, new_default_chart_node) {
        return false;
    }
    install_reference_cache(range, "dlblRangeCache", C15, cache);
    true
}

fn is_data_display_ext(element: &Element) -> bool {
    element.local() == "ext"
        && element
            .attr("uri")
            .is_some_and(|uri| uri.eq_ignore_ascii_case(DATA_DISPLAY_EXT))
}

fn read_na_as_blank(xml: &Element) -> bool {
    xml.child("chart")
        .and_then(|chart| chart.child("extLst"))
        .and_then(|list| list.elements().find(|e| is_data_display_ext(e)))
        .and_then(|ext| {
            ext.child_ns("dispNaAsBlank", CHART_2017).or_else(|| {
                ext.child_ns("dataDisplayOptions16", CHART_2017)?
                    .child_ns("dispNaAsBlank", CHART_2017)
            })
        })
        .is_some_and(|e| {
            matches!(
                e.attr("val").or_else(|| e.attr("c16r3:val")).map(str::trim),
                Some("1" | "true")
            )
        })
}

#[test]
fn chart_na_as_blank_preserves_a_qualified_value_when_edited() {
    let setting = r#"<options:dispNaAsBlank options:val=" true "/>"#;
    let wrapped = format!("<options:dataDisplayOptions16>{setting}</options:dataDisplayOptions16>");
    for options in [setting, wrapped.as_str()] {
        let mut chart = super::xml::parse(
            format!(
                r#"<c:chartSpace xmlns:c="{C}" xmlns:options="{CHART_2017}">
<c:chart><c:extLst><c:ext uri="{DATA_DISPLAY_EXT}">{options}</c:ext></c:extLst></c:chart></c:chartSpace>"#
            )
            .as_bytes(),
        )
        .unwrap();
        assert!(read_na_as_blank(&chart));
        update_na_as_blank(&mut chart, false).unwrap();
        let bytes = chart.bytes();
        assert!(!read_na_as_blank(&super::xml::parse(&bytes).unwrap()));
        let saved = String::from_utf8(bytes).unwrap();
        assert!(saved.contains(r#"options:dispNaAsBlank options:val="0""#));
        assert!(!saved.contains(r#" val="0""#));
        assert_eq!(
            saved.contains("options:dataDisplayOptions16"),
            options == wrapped
        );
    }
}

fn update_na_as_blank(xml: &mut Element, enabled: bool) -> Result<()> {
    let chart = xml.child_mut("chart").ok_or("グラフがありません")?;
    if chart.child("extLst").is_none() {
        chart.push(Element::new(&qualified(chart, "extLst")));
    }
    let list = chart.child_mut("extLst").unwrap();
    if !list.elements().any(is_data_display_ext) {
        list.push(Element::new(&qualified(list, "ext")).with("uri", DATA_DISPLAY_EXT));
    }
    let ext = list
        .elements_mut()
        .find(|e| is_data_display_ext(e))
        .unwrap();
    let options = if ext.child_ns("dispNaAsBlank", CHART_2017).is_some() {
        ext
    } else {
        if ext.child_ns("dataDisplayOptions16", CHART_2017).is_none() {
            let mut node =
                Element::new("c16r3:dataDisplayOptions16").with("xmlns:c16r3", CHART_2017);
            node.resolve_created_namespaces();
            ext.push(node);
        }
        ext.child_ns_mut("dataDisplayOptions16", CHART_2017)
            .unwrap()
    };
    let value = if enabled { "1" } else { "0" };
    if let Some(existing) = options.child_ns_mut("dispNaAsBlank", CHART_2017) {
        if existing.attr("c16r3:val").is_some() {
            existing.set("c16r3:val", value);
            if existing.attr("val").is_none() {
                return Ok(());
            }
        }
        existing.set("val", value);
        return Ok(());
    }
    let mut node = Element::new("c16r3:dispNaAsBlank")
        .with("xmlns:c16r3", CHART_2017)
        .with("val", value);
    node.resolve_created_namespaces();
    options.push(node);
    Ok(())
}

const PIE_CATEGORY: u32 = 1;
const PIE_VALUE: u32 = 2;
const PIE_PERCENT: u32 = 4;
const PIE_POSITION: u32 = 8;
const PIE_HIDDEN: u32 = 16;
const PIE_LEADERS: u32 = 32;
const PIE_SERIES_NAME: u32 = 64;
const PIE_SEPARATOR: u32 = 128;
const PIE_NUMBER_FORMAT: u32 = 256;
const PIE_BOLD: u32 = 512;
const PIE_ITALIC: u32 = 1024;
const PIE_FONT: u32 = 2048;
const PIE_SIZE: u32 = 4096;
const PIE_COLOR: u32 = 8192;
const PIE_LEGEND_KEY: u32 = 16384;
const PIE_FILL: u32 = 32768;
const PIE_OUTLINE_COLOR: u32 = 65_536;
const PIE_OUTLINE_WIDTH: u32 = 131_072;
const PIE_OUTLINE_DASH: u32 = 262_144;
const PIE_OUTLINE_FIELDS: u32 = PIE_OUTLINE_COLOR | PIE_OUTLINE_WIDTH | PIE_OUTLINE_DASH;

fn pie_outline_override(line: &Element, field: u32) -> bool {
    match field {
        PIE_OUTLINE_COLOR => super::shapes::drawing_fill(line).is_some(),
        PIE_OUTLINE_WIDTH => line.attr("w").is_some(),
        PIE_OUTLINE_DASH => {
            line.child_ns("prstDash", A).is_some() || line.child_ns("custDash", A).is_some()
        }
        _ => false,
    }
}
const PIE_TEXT_FIELDS: u32 = PIE_BOLD | PIE_ITALIC | PIE_FONT | PIE_SIZE | PIE_COLOR;

fn pie_point_text_fields(group: &Element, series: Option<&Element>) -> BTreeMap<u32, u32> {
    let mut fields = BTreeMap::new();
    for labels in [group.child_ns("dLbls", C), series.and_then(|s| s.child_ns("dLbls", C))]
        .into_iter()
        .flatten()
    {
        for point in labels.elements().filter(|e| e.local() == "dLbl") {
            let Some(index) = point
                .child("idx")
                .and_then(|idx| idx.attr("val"))
                .and_then(|n| n.parse().ok())
            else {
                continue;
            };
            let Some(body) = point.child("txPr") else {
                continue;
            };
            let mask = fields.entry(index).or_default();
            for run in chart_text_runs(body) {
                if run.attr("b").is_some() {
                    *mask |= PIE_BOLD;
                }
                if run.attr("i").is_some() {
                    *mask |= PIE_ITALIC;
                }
                if run
                    .attr("sz")
                    .and_then(|n| n.parse::<f32>().ok())
                    .is_some_and(|n| (100. ..=400000.).contains(&n))
                {
                    *mask |= PIE_SIZE;
                }
                if run
                    .child("latin")
                    .or_else(|| run.child("ea"))
                    .and_then(|font| font.attr("typeface"))
                    .is_some_and(|name| !name.is_empty())
                {
                    *mask |= PIE_FONT;
                }
                if run.child("solidFill").is_some() {
                    *mask |= PIE_COLOR;
                }
            }
        }
    }
    fields
}

pub(crate) fn edit_pie_labels(
    chart: &mut Chart,
    ring: usize,
    edit: PieLabelChange,
) -> Result<bool> {
    let previous = if ring == 0 {
        &chart.pie.labels
    } else {
        &chart
            .pie
            .doughnut_rings
            .get(ring - 1)
            .ok_or("リングがありません")?
            .labels
    };
    let mut defaults = previous.default.clone();
    let mut field = match edit {
        PieLabelChange::LegendKey(value) => {
            defaults.legend_key = value;
            PIE_LEGEND_KEY
        }
        PieLabelChange::Fill(value) => {
            defaults.fill = Some(value);
            PIE_FILL
        }
        PieLabelChange::OutlineColor(_)
        | PieLabelChange::OutlineWidth(_)
        | PieLabelChange::OutlineDash(_) => {
            let line = defaults.outline.get_or_insert_with(|| ChartGridline {
                color: None,
                outline: ChartMarkerOutline::default(),
            });
            match edit {
                PieLabelChange::OutlineColor(value) => {
                    line.color = Some(value);
                    PIE_OUTLINE_COLOR
                }
                PieLabelChange::OutlineWidth(value) => {
                    line.outline.width_emu = Some(value);
                    PIE_OUTLINE_WIDTH
                }
                PieLabelChange::OutlineDash(value) => {
                    line.outline.preset_dash = Some(value.into());
                    line.outline.custom_dash = None;
                    PIE_OUTLINE_DASH
                }
                _ => unreachable!(),
            }
        }
        PieLabelChange::Category(value) => {
            defaults.category = value;
            PIE_CATEGORY
        }
        PieLabelChange::SeriesName(value) => {
            defaults.series_name = value;
            PIE_SERIES_NAME
        }
        PieLabelChange::Value(value) => {
            defaults.value = value;
            PIE_VALUE
        }
        PieLabelChange::Percent(value) => {
            defaults.percent = value;
            PIE_PERCENT
        }
        PieLabelChange::Position(value) => {
            defaults.position = value;
            PIE_POSITION
        }
        PieLabelChange::LeaderLines(value) => {
            defaults.leader_lines = value;
            PIE_LEADERS
        }
        PieLabelChange::Separator(value) => {
            defaults.separator = value.map(str::to_owned);
            PIE_SEPARATOR
        }
        PieLabelChange::NumberFormat(code, linked) => {
            defaults.number_format = code.map(str::to_owned);
            defaults.number_format_source_linked = linked;
            PIE_NUMBER_FORMAT
        }
        PieLabelChange::Bold(value) => {
            if defaults.text_style.as_ref().is_some_and(|style| style.bold) == value {
                return Ok(false);
            }
            defaults
                .text_style
                .get_or_insert_with(Default::default)
                .bold = value;
            PIE_BOLD
        }
        PieLabelChange::Italic(value) => {
            if defaults
                .text_style
                .as_ref()
                .is_some_and(|style| style.italic)
                == value
            {
                return Ok(false);
            }
            defaults
                .text_style
                .get_or_insert_with(Default::default)
                .italic = value;
            PIE_ITALIC
        }
        PieLabelChange::Font(ref value) => {
            if value.trim().is_empty() || value.chars().any(char::is_control) {
                return Err("フォント名を入力してください".into());
            }
            defaults
                .text_style
                .get_or_insert_with(Default::default)
                .font = value.trim().into();
            PIE_FONT
        }
        PieLabelChange::Size(value) => {
            if !(100..=400000).contains(&value) {
                return Err("文字サイズは 1〜4000 pt で指定してください".into());
            }
            defaults
                .text_style
                .get_or_insert_with(Default::default)
                .size_hundredths = value;
            PIE_SIZE
        }
        PieLabelChange::Color(value) => {
            defaults
                .text_style
                .get_or_insert_with(Default::default)
                .color = value;
            PIE_COLOR
        }
    };
    if matches!(
        edit,
        PieLabelChange::Category(true)
            | PieLabelChange::SeriesName(true)
            | PieLabelChange::Value(true)
            | PieLabelChange::Percent(true)
    ) && defaults.hidden
    {
        defaults.hidden = false;
        field |= PIE_HIDDEN;
    }
    if defaults == previous.default {
        return Ok(false);
    }
    let fields = if ring == 0 {
        chart.edits.pie_label_fields
    } else {
        chart
            .edits
            .pie_ring_label_fields
            .get(&ring)
            .copied()
            .unwrap_or(0)
    } | field;
    let mut labels = if let Some(bytes) = &chart.source_xml {
        let mut source = super::xml::parse(bytes)?;
        let group = source
            .child_mut("chart")
            .and_then(|chart| chart.child_mut("plotArea"))
            .and_then(|plot| {
                plot.child_mut(if chart.kind == "円" {
                    "pieChart"
                } else {
                    "doughnutChart"
                })
            })
            .ok_or("データラベルを変更する円グラフが見つかりません")?;
        for _ in &chart.edits.pie_added_rings {
            let series = group.new_child("ser");
            insert_doughnut_series(group, series);
        }
        write_all_pie_labels(group, chart);
        write_pie_labels(
            group,
            &defaults,
            fields,
            (!chart.pie.doughnut_rings.is_empty()).then_some(ring),
        );
        write_pie_custom_labels(group, chart);
        let series = group.elements().filter(|e| e.local() == "ser").nth(ring);
        let mut labels = read_pie_labels(group, series, None, None, |_, _| {}, |text, _, _| {
            pie_custom_text(text, &|_, _| PieLabelRunStyle::default())
        });
        labels.default.fill = defaults.fill;
        labels.default.outline.clone_from(&defaults.outline);
        let overrides = if field & PIE_TEXT_FIELDS != 0 {
            pie_point_text_fields(group, series)
        } else {
            BTreeMap::new()
        };
        let point_paint = if field & (PIE_FILL | PIE_OUTLINE_FIELDS) != 0 {
            [
                group.child_ns("dLbls", C),
                series.and_then(|series| series.child_ns("dLbls", C)),
            ]
            .into_iter()
            .flatten()
            .flat_map(Element::elements)
            .filter(|point| {
                point.local() == "dLbl"
                    && point.namespace_uri() == Some(C)
                    && point.child_ns("spPr", C).is_some_and(|props| {
                        if field == PIE_FILL {
                            super::shapes::drawing_fill(props).is_some()
                        } else {
                            props
                                .child_ns("ln", A)
                                .is_some_and(|line| pie_outline_override(line, field))
                        }
                    })
            })
            .filter_map(|point| point.child_ns("idx", C)?.attr("val")?.parse::<u32>().ok())
            .collect::<std::collections::BTreeSet<_>>()
        } else {
            Default::default()
        };
        for (index, label) in &mut labels.points {
            if let Some(old) = previous.points.get(index) {
                label.fill = old.fill;
                label.outline.clone_from(&old.outline);
                label.text_style.clone_from(&old.text_style);
                label.custom_text.clone_from(&old.custom_text);
                label
                    .custom_text_reference
                    .clone_from(&old.custom_text_reference);
                label.custom_text_runs.clone_from(&old.custom_text_runs);
            }
            if !point_paint.contains(index) {
                if field == PIE_FILL {
                    label.fill = defaults.fill;
                } else if field & PIE_OUTLINE_FIELDS != 0
                    && let Some(default) = &defaults.outline
                {
                    let line = label.outline.get_or_insert_with(|| default.clone());
                    match field {
                        PIE_OUTLINE_COLOR => line.color = default.color,
                        PIE_OUTLINE_WIDTH => line.outline.width_emu = default.outline.width_emu,
                        PIE_OUTLINE_DASH => {
                            line.outline
                                .preset_dash
                                .clone_from(&default.outline.preset_dash);
                            line.outline
                                .custom_dash
                                .clone_from(&default.outline.custom_dash);
                        }
                        _ => unreachable!(),
                    }
                }
            }
            if field & PIE_TEXT_FIELDS != 0
                && overrides.get(index).copied().unwrap_or_default() & field == 0
                && let Some(default) = &defaults.text_style
            {
                let style = label.text_style.get_or_insert_with(Default::default);
                match field {
                    PIE_BOLD => style.bold = default.bold,
                    PIE_ITALIC => style.italic = default.italic,
                    PIE_FONT => style.font.clone_from(&default.font),
                    PIE_SIZE => style.size_hundredths = default.size_hundredths,
                    PIE_COLOR => style.color = default.color,
                    _ => unreachable!(),
                }
            }
        }
        labels.default.text_style = defaults.text_style;
        labels
    } else {
        let mut points = previous.points.clone();
        let edits = if ring == 0 {
            Some(&chart.edits.pie_custom_labels)
        } else {
            chart.edits.pie_ring_custom_labels.get(&ring)
        };
        for (&index, point) in &mut points {
            let visibility = chart.edits.pie_label_visibility.contains(&(ring, index));
            if edits.is_some_and(|edits| edits.contains(&index))
                || chart.edits.pie_label_positions.contains(&(ring, index))
                || visibility
            {
                let text = point.custom_text.take();
                let reference = point.custom_text_reference.take();
                let position = point.manual_position;
                let hidden = point.hidden;
                *point = defaults.clone();
                point.custom_text = text;
                point.custom_text_reference = reference;
                point.manual_position = position;
                if visibility {
                    point.hidden = hidden;
                }
            }
        }
        PieLabels {
            default: defaults,
            points,
            ..Default::default()
        }
    };
    labels.leader_style = previous.leader_style.clone();
    labels.cell_range.clone_from(&previous.cell_range);
    labels.cell_cache.clone_from(&previous.cell_cache);
    if ring == 0 {
        chart.pie.labels = labels;
        chart.edits.pie_label_fields = fields;
    } else {
        chart.pie.doughnut_rings[ring - 1].labels = labels;
        chart.edits.pie_ring_label_fields.insert(ring, fields);
    }
    Ok(true)
}

fn ensure_pie_labels(group: &mut Element) {
    if group.child_ns("dLbls", C).is_none() {
        let index = group
            .children
            .iter()
            .position(|node| {
                matches!(node,
                    Node::Element(e) if matches!(e.local(), "firstSliceAng" | "holeSize" | "extLst")
                )
            })
            .unwrap_or(group.children.len());
        let element = group.new_child("dLbls");
        group.children.insert(index, Node::Element(element));
    }
}

fn pie_point_labels_mut(
    chart: &mut Chart,
    ring: usize,
    index: u32,
    point_count: Option<u32>,
) -> Result<&mut PieLabels> {
    let (source, labels) = if ring == 0 {
        (Some(chart.range.as_str()), &mut chart.pie.labels)
    } else {
        let ring = chart
            .pie
            .doughnut_rings
            .get_mut(ring - 1)
            .ok_or("リングがありません")?;
        (ring.range.as_deref(), &mut ring.labels)
    };
    let Some(count) = point_count.or_else(|| {
        source
            .and_then(range)
            .map(|(first, _, last, _)| last - first + 1)
    }) else {
        return Err("データラベルの参照範囲がありません".into());
    };
    if index >= count || index >= 10_000 {
        return Err("系列内のデータ点番号を指定してください".into());
    }
    Ok(labels)
}

pub(crate) fn edit_pie_label_position(
    chart: &mut Chart,
    ring: usize,
    index: u32,
    position: [Option<ChartTitleCoordinate>; 2],
    point_count: Option<u32>,
) -> Result<bool> {
    let labels = pie_point_labels_mut(chart, ring, index, point_count)?;
    if labels
        .points
        .get(&index)
        .map_or([None; 2], |point| point.manual_position)
        == position
    {
        return Ok(false);
    }
    labels
        .points
        .entry(index)
        .or_insert_with(|| labels.default.clone())
        .manual_position = position;
    chart.edits.pie_label_positions.insert((ring, index));
    Ok(true)
}

pub(crate) fn edit_pie_label_visibility(
    chart: &mut Chart,
    ring: usize,
    index: u32,
    hidden: bool,
    point_count: Option<u32>,
) -> Result<bool> {
    let labels = pie_point_labels_mut(chart, ring, index, point_count)?;
    if labels.points.get(&index).unwrap_or(&labels.default).hidden == hidden {
        return Ok(false);
    }
    labels
        .points
        .entry(index)
        .or_insert_with(|| labels.default.clone())
        .hidden = hidden;
    chart.edits.pie_label_visibility.insert((ring, index));
    Ok(true)
}

pub(crate) fn edit_pie_custom_label(
    chart: &mut Chart,
    ring: usize,
    index: u32,
    text: Option<&str>,
    reference: Option<String>,
    point_count: Option<u32>,
) -> Result<bool> {
    let labels = pie_point_labels_mut(chart, ring, index, point_count)?;
    let text = text.filter(|text| reference.is_some() || !text.is_empty());
    if reference.is_none()
        && text.is_some_and(|text| {
            text.chars()
                .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\t'))
        })
    {
        return Err("ラベルに使用できない制御文字が含まれています".into());
    }
    let previous = labels.points.get(&index);
    if previous.and_then(|point| point.custom_text_reference.as_deref()) == reference.as_deref()
        && (reference.is_some() || previous.and_then(|point| point.custom_text.as_deref()) == text)
    {
        return Ok(false);
    }
    let label = labels
        .points
        .entry(index)
        .or_insert_with(|| labels.default.clone());
    label.custom_text = text.map(str::to_owned);
    label.custom_text_reference = reference;
    label.custom_text_runs.clear();
    if ring == 0 {
        chart.edits.pie_custom_labels.insert(index);
    } else {
        chart
            .edits
            .pie_ring_custom_labels
            .entry(ring)
            .or_default()
            .insert(index);
    }
    Ok(true)
}

fn pie_custom_labels_changed(edits: &ChartEdits) -> bool {
    !edits.pie_custom_labels.is_empty()
        || !edits.pie_ring_custom_labels.is_empty()
        || !edits.pie_label_positions.is_empty()
        || !edits.pie_label_visibility.is_empty()
}

fn write_pie_point_layout(group: &mut Element, chart: &Chart) -> bool {
    let mut changed = false;
    for &(ring, index) in chart
        .edits
        .pie_label_positions
        .union(&chart.edits.pie_label_visibility)
    {
        let labels = if ring == 0 {
            &chart.pie.labels
        } else if let Some(ring) = chart.pie.doughnut_rings.get(ring - 1) {
            &ring.labels
        } else {
            continue;
        };
        let Some(label) = labels.points.get(&index) else {
            continue;
        };
        let Some(series) = group
            .elements_mut()
            .filter(|element| element.local() == "ser")
            .nth(ring)
        else {
            continue;
        };
        let point = ensure_series_label_point(series, index);
        if chart.edits.pie_label_visibility.contains(&(ring, index)) {
            set_pie_label_option(point, "delete", if label.hidden { "1" } else { "0" });
        }
        changed = true;
        if !chart.edits.pie_label_positions.contains(&(ring, index)) {
            continue;
        }
        let layout = pie_label_option(point, "layout");
        layout.remove("manualLayout");
        if label.manual_position.iter().any(Option::is_some) {
            let mut manual = layout.new_child("manualLayout");
            for (mode, coordinate) in ["xMode", "yMode"].into_iter().zip(label.manual_position) {
                if let Some(coordinate) = coordinate {
                    manual.push(
                        manual
                            .new_child(mode)
                            .with("val", if coordinate.edge { "edge" } else { "factor" }),
                    );
                }
            }
            for (axis, coordinate) in ["x", "y"].into_iter().zip(label.manual_position) {
                if let Some(coordinate) = coordinate {
                    manual.push(manual.new_child(axis).with(
                        "val",
                        &(f64::from(coordinate.millionths) / 1_000_000.).to_string(),
                    ));
                }
            }
            layout.children.insert(0, Node::Element(manual));
        }
    }
    changed
}

fn write_pie_custom_labels(group: &mut Element, chart: &Chart) -> bool {
    let positions_changed = write_pie_point_layout(group, chart);
    if !chart.pie.doughnut_rings.is_empty() {
        let mut changed = positions_changed;
        for (ring, labels, indices) in
            std::iter::once((0, &chart.pie.labels, &chart.edits.pie_custom_labels)).chain(
                chart
                    .edits
                    .pie_ring_custom_labels
                    .iter()
                    .filter_map(|(&ring, indices)| {
                        Some((
                            ring,
                            &chart.pie.doughnut_rings.get(ring.checked_sub(1)?)?.labels,
                            indices,
                        ))
                    }),
            )
        {
            for &index in indices {
                if let Some(label) = labels.points.get(&index) {
                    write_ring_custom_label(group, ring, index, label);
                    changed = true;
                }
            }
        }
        return changed;
    }
    for &index in &chart.edits.pie_custom_labels {
        let label = chart.pie.labels.points.get(&index);
        let text = label.and_then(|point| point.custom_text.as_deref());
        let reference = label.and_then(|point| point.custom_text_reference.as_deref());
        let matches_point = |point: &Element| {
            point.local() == "dLbl"
                && point
                    .child("idx")
                    .and_then(|idx| idx.attr("val"))
                    .and_then(|value| value.parse::<u32>().ok())
                    == Some(index)
        };
        let mut found = false;
        if let Some(labels) = group.child_ns_mut("dLbls", C) {
            for point in labels.elements_mut().filter(|point| matches_point(point)) {
                write_pie_point_text(point, text, reference);
                found = true;
            }
        }
        if let Some(labels) = group
            .child_mut("ser")
            .and_then(|series| series.child_ns_mut("dLbls", C))
        {
            for point in labels.elements_mut().filter(|point| matches_point(point)) {
                write_pie_point_text(point, text, reference);
                found = true;
            }
        }
        if !found && (text.is_some() || reference.is_some()) {
            ensure_pie_labels(group);
            let labels = group.child_ns_mut("dLbls", C).unwrap();
            let mut point = labels.new_child("dLbl");
            point.push(point.new_child("idx").with("val", &index.to_string()));
            write_pie_point_text(&mut point, text, reference);
            labels.children.insert(0, Node::Element(point));
        }
    }
    positions_changed || !chart.edits.pie_custom_labels.is_empty()
}

fn pie_label_has_index(point: &Element, index: u32) -> bool {
    point.local() == "dLbl"
        && point.namespace_uri() == Some(C)
        && point
            .child_ns("idx", C)
            .and_then(|idx| idx.attr("val"))
            .and_then(|value| value.parse::<u32>().ok())
            == Some(index)
}

fn ensure_series_labels(series: &mut Element) -> &mut Element {
    if series.child_ns("dLbls", C).is_none() {
        let at = series
            .children
            .iter()
            .position(|node| {
                matches!(node, Node::Element(e) if e.namespace_uri() == Some(C)
                    && matches!(e.local(), "trendline" | "errBars" | "cat" | "val"
                        | "xVal" | "yVal" | "bubbleSize" | "smooth" | "extLst"))
            })
            .unwrap_or(series.children.len());
        let labels = series.new_child("dLbls");
        series.children.insert(at, Node::Element(labels));
    }
    series.child_ns_mut("dLbls", C).unwrap()
}

fn ensure_series_label_point(series: &mut Element, index: u32) -> &mut Element {
    let labels = ensure_series_labels(series);
    let at = labels
        .children
        .iter()
        .rposition(|node| matches!(node, Node::Element(point) if pie_label_has_index(point, index)))
        .unwrap_or_else(|| {
            let mut point = labels.new_child("dLbl");
            point.push(point.new_child("idx").with("val", &index.to_string()));
            labels.children.insert(0, Node::Element(point));
            0
        });
    let Node::Element(point) = &mut labels.children[at] else {
        unreachable!()
    };
    point
}

fn write_ring_custom_label(group: &mut Element, ring: usize, index: u32, label: &PieLabel) {
    let text = label.custom_text.as_deref();
    let reference = label.custom_text_reference.as_deref();
    if text.is_some() || reference.is_some() {
        if let Some(series) = group
            .elements_mut()
            .filter(|element| element.local() == "ser")
            .nth(ring)
        {
            write_pie_point_text(ensure_series_label_point(series, index), text, reference);
        }
        return;
    }
    // An absent series text inherits chart-level text. Move that text to the
    // other rings before resetting this one to its automatic label.
    let mut inherited = None;
    if let Some(labels) = group.child_ns_mut("dLbls", C) {
        for point in labels
            .elements_mut()
            .filter(|point| pie_label_has_index(point, index))
        {
            inherited = point.child("tx").cloned().or(inherited);
            point.remove("tx");
        }
    }
    for (current, series) in group
        .elements_mut()
        .filter(|element| element.local() == "ser")
        .enumerate()
    {
        if current == ring {
            if let Some(labels) = series.child_ns_mut("dLbls", C) {
                for point in labels
                    .elements_mut()
                    .filter(|point| pie_label_has_index(point, index))
                {
                    point.remove("tx");
                }
            }
        } else if let Some(text) = &inherited {
            let point = ensure_series_label_point(series, index);
            if point.child("tx").is_none() {
                insert_pie_point_text(point, text.clone());
            }
        }
    }
}

pub(super) fn write_pie_point_text(
    point: &mut Element,
    text: Option<&str>,
    reference: Option<&str>,
) {
    if text.is_none() && reference.is_none() {
        point.remove("tx");
        return;
    }
    let mut tx = point.new_child("tx");
    if let Some(formula) = reference {
        let mut link = tx.new_child("strRef");
        link.push(link.value_child("f", formula));
        let mut cache = link.new_child("strCache");
        cache.push(cache.new_child("ptCount").with("val", "1"));
        let mut value = cache.new_child("pt").with("idx", "0");
        value.push(value.value_child("v", &encode_xstring(text.unwrap_or_default())));
        cache.push(value);
        link.push(cache);
        tx.push(link);
    } else if let Some(text) = text {
        let mut rich = tx.new_child("rich");
        let drawing =
            rich.ensure_namespace("a", "http://schemas.openxmlformats.org/drawingml/2006/main");
        let name = |local| format!("{drawing}:{local}");
        rich.push(Element::new(&name("bodyPr")));
        for line in text.split('\n') {
            let mut paragraph = Element::new(&name("p"));
            if !line.is_empty() {
                let mut run = Element::new(&name("r"));
                run.push(Element::value(&name("t"), line));
                paragraph.push(run);
            }
            rich.push(paragraph);
        }
        tx.push(rich);
    }
    insert_pie_point_text(point, tx);
}

fn insert_pie_point_text(point: &mut Element, tx: Element) {
    if let Some(old) = point.child_mut("tx") {
        old.children = tx.children;
    } else {
        let at = point.children.iter().position(|node| {
            matches!(node, Node::Element(e) if !matches!(e.local(), "idx" | "delete" | "layout"))
        }).unwrap_or(point.children.len());
        point.children.insert(at, Node::Element(tx));
    }
}

fn pie_labels_changed(edits: &ChartEdits) -> bool {
    edits.pie_label_fields != 0 || !edits.pie_ring_label_fields.is_empty()
}

fn write_all_pie_labels(group: &mut Element, chart: &Chart) -> bool {
    let mut changed = write_pie_labels(
        group,
        &chart.pie.labels.default,
        chart.edits.pie_label_fields,
        (!chart.pie.doughnut_rings.is_empty()).then_some(0),
    );
    for (&index, &fields) in &chart.edits.pie_ring_label_fields {
        if let Some(ring) = index
            .checked_sub(1)
            .and_then(|index| chart.pie.doughnut_rings.get(index))
        {
            changed |= write_pie_labels(group, &ring.labels.default, fields, Some(index));
        }
    }
    changed
}

fn write_pie_labels(
    group: &mut Element,
    label: &PieLabel,
    fields: u32,
    ring: Option<usize>,
) -> bool {
    if fields == 0 {
        return false;
    }
    if let Some(ring) = ring {
        for (bit, name, reset) in [
            (PIE_SEPARATOR, "separator", label.separator.is_none()),
            (PIE_NUMBER_FORMAT, "numFmt", label.number_format.is_none()),
        ] {
            if fields & bit != 0 && reset {
                move_pie_label_default(group, ring, name);
            }
        }
        let Some(series) = group
            .elements_mut()
            .filter(|e| e.local() == "ser")
            .nth(ring)
        else {
            return false;
        };
        write_pie_label_options(ensure_series_labels(series), label, fields, false);
    } else {
        ensure_pie_labels(group);
        write_pie_label_options(group.child_ns_mut("dLbls", C).unwrap(), label, fields, false);
        for series in group.elements_mut().filter(|e| e.local() == "ser") {
            if let Some(labels) = series.child_ns_mut("dLbls", C) {
                write_pie_label_options(labels, label, fields, true);
            }
        }
    }
    true
}

fn move_pie_label_default(group: &mut Element, ring: usize, name: &str) {
    let Some(labels) = group.child_ns_mut("dLbls", C) else {
        return;
    };
    let Some(inherited) = labels.child_ns(name, C).cloned() else {
        return;
    };
    labels.remove_ns(name, C);
    for (index, series) in group
        .elements_mut()
        .filter(|e| e.local() == "ser")
        .enumerate()
    {
        if index != ring {
            let labels = ensure_series_labels(series);
            if labels.child_ns(name, C).is_none() {
                *pie_label_option(labels, name) = inherited.clone();
            }
        }
    }
}

fn write_pie_label_options(
    labels: &mut Element,
    label: &PieLabel,
    fields: u32,
    existing_only: bool,
) {
    let flag = |value| if value { "1" } else { "0" };
    let position = match label.position {
        PieLabelPosition::Auto => "bestFit",
        PieLabelPosition::Center => "ctr",
        PieLabelPosition::Inside => "inEnd",
        PieLabelPosition::Outside => "outEnd",
    };
    let apply = |labels: &Element, bit, name| {
        fields & bit != 0 && (!existing_only || labels.child_ns(name, C).is_some())
    };
    for (bit, name, value) in [
        (PIE_CATEGORY, "showCatName", flag(label.category)),
        (PIE_SERIES_NAME, "showSerName", flag(label.series_name)),
        (PIE_VALUE, "showVal", flag(label.value)),
        (PIE_PERCENT, "showPercent", flag(label.percent)),
        (PIE_LEGEND_KEY, "showLegendKey", flag(label.legend_key)),
        (PIE_POSITION, "dLblPos", position),
        (PIE_HIDDEN, "delete", flag(label.hidden)),
        (PIE_LEADERS, "showLeaderLines", flag(label.leader_lines)),
    ] {
        if apply(labels, bit, name) {
            set_pie_label_option(labels, name, value);
        }
    }
    if apply(labels, PIE_SEPARATOR, "separator") {
        if let Some(text) = label.separator.as_deref() {
            pie_label_option(labels, "separator").children = vec![Node::Text(text.into())];
        } else {
            labels.remove_ns("separator", C);
        }
    }
    if apply(labels, PIE_NUMBER_FORMAT, "numFmt") {
        if let Some(code) = label.number_format.as_deref() {
            let node = pie_label_option(labels, "numFmt");
            node.set("formatCode", &encode_xstring_attribute(code));
            node.set("sourceLinked", flag(label.number_format_source_linked));
        } else {
            labels.remove_ns("numFmt", C);
        }
    }
    if fields & PIE_FILL != 0
        && (!existing_only
            || labels
                .child_ns("spPr", C)
                .and_then(super::shapes::drawing_fill)
                .is_some())
    {
        replace_paint(pie_label_option(labels, "spPr"), label.fill, false);
    }
    let applies_outline = |field| {
        fields & field != 0
            && (!existing_only
                || labels
                    .child_ns("spPr", C)
                    .and_then(|props| props.child_ns("ln", A))
                    .is_some_and(|line| pie_outline_override(line, field)))
    };
    let (color, width, dash) = (
        applies_outline(PIE_OUTLINE_COLOR),
        applies_outline(PIE_OUTLINE_WIDTH),
        applies_outline(PIE_OUTLINE_DASH),
    );
    if (color || width || dash)
        && let Some(outline) = &label.outline
    {
        let props = pie_label_option(labels, "spPr");
        if props.child_ns("ln", A).is_none() {
            props.push(Element::new("a:ln").with(
                "xmlns:a",
                "http://schemas.openxmlformats.org/drawingml/2006/main",
            ));
        }
        let line = props.child_ns_mut("ln", A).unwrap();
        if color {
            replace_paint(line, outline.color, false);
        }
        update_line_outline(line, &outline.outline, width, dash);
    }
    if apply(labels, PIE_TEXT_FIELDS, "txPr")
        && let Some(style) = label.text_style.as_ref()
    {
        let edits = LegendTextEdits {
            bold: fields & PIE_BOLD != 0,
            italic: fields & PIE_ITALIC != 0,
            font: fields & PIE_FONT != 0,
            size: fields & PIE_SIZE != 0,
            color: fields & PIE_COLOR != 0,
        };
        write_chart_text_properties(pie_label_option(labels, "txPr"), &style.style(), edits);
    }
}

const PIE_LEADER_COLOR: u8 = 1;
const PIE_LEADER_WIDTH: u8 = 2;
const PIE_LEADER_DASH: u8 = 4;

pub(crate) fn edit_pie_leader(chart: &mut Chart, ring: usize, edit: PieLeaderChange) -> bool {
    let style = if ring == 0 {
        &mut chart.pie.labels.leader_style
    } else if let Some(ring) = chart.pie.doughnut_rings.get_mut(ring - 1) {
        &mut ring.labels.leader_style
    } else {
        return false;
    };
    let field = match edit {
        PieLeaderChange::Color(value) if style.color != Some(value) => {
            style.color = Some(value);
            PIE_LEADER_COLOR
        }
        PieLeaderChange::Width(value) if style.outline.width_emu != Some(value) => {
            style.outline.width_emu = Some(value);
            PIE_LEADER_WIDTH
        }
        PieLeaderChange::Dash(value)
            if style.outline.preset_dash.as_deref() != Some(value)
                || style.outline.custom_dash.is_some() =>
        {
            style.outline.preset_dash = Some(value.into());
            style.outline.custom_dash = None;
            PIE_LEADER_DASH
        }
        PieLeaderChange::CustomDash(pairs)
            if style.outline.custom_dash.as_ref() != Some(&pairs) =>
        {
            style.outline.preset_dash = None;
            style.outline.custom_dash = Some(pairs);
            PIE_LEADER_DASH
        }
        _ => return false,
    };
    if ring == 0 {
        chart.edits.pie_leader_fields |= field;
    } else {
        *chart.edits.pie_ring_leader_fields.entry(ring).or_default() |= field;
    }
    true
}

fn pie_leaders_changed(edits: &ChartEdits) -> bool {
    edits.pie_leader_fields != 0 || !edits.pie_ring_leader_fields.is_empty()
}

fn write_all_pie_leaders(group: &mut Element, chart: &Chart) -> bool {
    let mut changed = write_pie_leader(
        group,
        &chart.pie.labels.leader_style,
        chart.edits.pie_leader_fields,
        (!chart.pie.doughnut_rings.is_empty()).then_some(0),
    );
    for (&index, &fields) in &chart.edits.pie_ring_leader_fields {
        if let Some(ring) = index
            .checked_sub(1)
            .and_then(|i| chart.pie.doughnut_rings.get(i))
        {
            changed |= write_pie_leader(group, &ring.labels.leader_style, fields, Some(index));
        }
    }
    changed
}

fn write_pie_leader(
    group: &mut Element,
    style: &PieLeaderStyle,
    fields: u8,
    ring: Option<usize>,
) -> bool {
    if fields == 0 {
        return false;
    }
    if let Some(ring) = ring {
        let Some(series) = group
            .elements_mut()
            .filter(|e| e.local() == "ser")
            .nth(ring)
        else {
            return false;
        };
        write_pie_leader_options(ensure_series_labels(series), style, fields);
        return true;
    }
    ensure_pie_labels(group);
    write_pie_leader_options(group.child_ns_mut("dLbls", C).unwrap(), style, fields);
    for series in group
        .elements_mut()
        .filter(|element| element.local() == "ser")
    {
        if let Some(line) = series
            .child_ns_mut("dLbls", C)
            .and_then(|node| node.child_mut("leaderLines"))
            .and_then(|node| node.child_mut("spPr"))
            .and_then(|node| node.child_mut("ln"))
        {
            patch_pie_leader_line(line, style, fields);
        }
    }
    true
}

fn write_pie_leader_options(labels: &mut Element, style: &PieLeaderStyle, fields: u8) {
    if labels.child("leaderLines").is_none() {
        let index = labels
            .children
            .iter()
            .position(|node| {
                matches!(node,
                    Node::Element(element) if element.local() == "extLst"
                )
            })
            .unwrap_or(labels.children.len());
        let element = labels.new_child("leaderLines");
        labels.children.insert(index, Node::Element(element));
    }
    let leaders = labels.child_mut("leaderLines").unwrap();
    if leaders.child("spPr").is_none() {
        leaders.push(leaders.new_child("spPr"));
    }
    let props = leaders.child_mut("spPr").unwrap();
    if props.child("ln").is_none() {
        let at = props.children.iter().position(|node| {
            matches!(node, Node::Element(element)
                if matches!(element.local(), "effectLst" | "effectDag" | "scene3d" | "sp3d" | "extLst"))
        }).unwrap_or(props.children.len());
        let line = Element::new("a:ln").with(
            "xmlns:a",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
        );
        props.children.insert(at, Node::Element(line));
    }
    patch_pie_leader_line(props.child_mut("ln").unwrap(), style, fields);
}

fn patch_pie_leader_line(line: &mut Element, style: &PieLeaderStyle, fields: u8) {
    if fields & PIE_LEADER_COLOR != 0
        && let Some(color) = style.color
    {
        for name in ["noFill", "solidFill", "gradFill", "pattFill"] {
            line.remove(name);
        }
        line.children.insert(0, Node::Element(marker_paint(color)));
    }
    update_line_outline(
        line,
        &style.outline,
        fields & PIE_LEADER_WIDTH != 0,
        fields & PIE_LEADER_DASH != 0,
    );
}

fn set_pie_label_option(labels: &mut Element, name: &str, value: &str) {
    pie_label_option(labels, name).set("val", value);
}

fn pie_label_option<'a>(labels: &'a mut Element, name: &str) -> &'a mut Element {
    let order = [
        "idx",
        "dLbl",
        "delete",
        "layout",
        "tx",
        "numFmt",
        "spPr",
        "txPr",
        "dLblPos",
        "showLegendKey",
        "showVal",
        "showCatName",
        "showSerName",
        "showPercent",
        "showBubbleSize",
        "separator",
        "showLeaderLines",
        "leaderLines",
        "extLst",
    ];
    let rank = |key: &str| {
        order
            .iter()
            .position(|item| *item == key)
            .unwrap_or(order.len())
    };
    let existing = labels
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(child) if child.local() == name && child.namespace_uri() == Some(C)));
    let index = existing.unwrap_or_else(|| {
        labels
            .children
            .iter()
            .position(|node| {
                matches!(node,
                    Node::Element(child) if child.namespace_uri() == Some(C) && rank(child.local()) > rank(name)
                )
            })
            .unwrap_or(labels.children.len())
    });
    if existing.is_none() {
        let child = labels.new_child(name);
        labels.children.insert(index, Node::Element(child));
    }
    let Node::Element(child) = &mut labels.children[index] else {
        unreachable!("label option is an XML element");
    };
    child
}

#[test]
fn chart_data_label_theme_fonts_follow_the_effective_point_language() {
    let theme = format!(
        r#"<a:theme xmlns:a="{A}"><a:themeElements><a:fontScheme>
          <a:minorFont><a:latin typeface="Carlito"/><a:ea typeface=""/>
            <a:font script="Hans" typeface="Noto Sans CJK SC"/>
            <a:font script="Hant" typeface="Noto Sans CJK TC"/>
            <a:font script="Jpan" typeface="Noto Sans CJK JP"/>
          </a:minorFont>
        </a:fontScheme></a:themeElements></a:theme>"#
    );
    let theme = super::xml::parse(theme.as_bytes()).unwrap();
    let xml = format!(
        r#"<c:chartSpace xmlns:c="{C}" xmlns:a="{A}">
          <c:txPr><a:p><a:pPr><a:defRPr lang="zh-Hans-CN">
            <a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/>
          </a:defRPr></a:pPr></a:p></c:txPr>
          <c:pieChart>
            <c:ser><c:dLbls>
              <c:dLbl><c:idx val="0"/><c:txPr><a:p><a:pPr><a:defRPr sz="1100"/></a:pPr></a:p></c:txPr></c:dLbl>
              <c:dLbl><c:idx val="1"/><c:showVal val="1"/></c:dLbl>
              <c:txPr><a:p><a:pPr><a:defRPr lang="ja-JP"/></a:pPr></a:p></c:txPr>
            </c:dLbls></c:ser>
            <c:dLbls>
              <c:dLbl><c:idx val="0"/>
                <c:tx><c:rich><a:bodyPr/><a:p>
                  <a:r><a:rPr lang="zh-Hans-CN"/><a:t>骨</a:t></a:r>
                  <a:r><a:t>直</a:t></a:r>
                </a:p></c:rich></c:tx>
                <c:txPr><a:p><a:pPr><a:defRPr lang="zh-TW"/></a:pPr></a:p></c:txPr>
              </c:dLbl>
              <c:txPr><a:p><a:pPr><a:defRPr sz="1000"/></a:pPr></a:p></c:txPr>
            </c:dLbls>
          </c:pieChart>
        </c:chartSpace>"#
    );
    let xml = super::xml::parse(xml.as_bytes()).unwrap();
    let group = xml.child_ns("pieChart", C).unwrap();
    let labels = read_styled_pie_labels(
        group,
        group.child_ns("ser", C),
        xml.child_ns("txPr", C),
        Some(&theme),
        &BTreeMap::new(),
    );
    for (label, lang, font, size) in [
        (&labels.default, "ja-JP", "Noto Sans CJK JP", 1000),
        (&labels.points[&0], "zh-TW", "Noto Sans CJK TC", 1100),
        (&labels.points[&1], "ja-JP", "Noto Sans CJK JP", 1000),
    ] {
        let style = label.text_style.as_ref().unwrap();
        assert_eq!(style.text_language.as_deref(), Some(lang));
        assert_eq!(style.east_asian_font.as_deref(), Some(font));
        assert_eq!(style.font, "Carlito");
        assert_eq!(style.size_hundredths, size);
    }
    let point = &labels.points[&0];
    assert_eq!(point.custom_text.as_deref(), Some("骨直"));
    let [simplified, traditional] = point.custom_text_runs.as_slice() else {
        panic!("expected two text runs");
    };
    assert_eq!(
        simplified.style.east_asian_font.as_deref(),
        Some("Noto Sans CJK SC")
    );
    assert_eq!(traditional.style, PieLabelRunStyle::default());
}

fn read_styled_pie_labels(
    group: &Element,
    series: Option<&Element>,
    chart_text: Option<&Element>,
    font_theme: Option<&Element>,
    colors: &BTreeMap<String, [u8; 3]>,
) -> PieLabels {
    let mut labels = read_pie_labels(
        group,
        series,
        chart_text,
        Some(colors),
        |label, layers| {
            if layers.iter().any(Option::is_some) {
                let mut style = Style {
                    size: 9.,
                    ..Default::default()
                };
                apply_chart_text_cascade(layers, &mut style, font_theme, colors);
                label.text_style = Some(PieLabelTextStyle::from_style(style));
            }
        },
        |text, layers, base| read_chart_rich_text(text, layers, base, font_theme, colors),
    );
    labels.leader_style = read_pie_leader_style(group, series, colors);
    if let Some(range) =
        series.and_then(|series| chart_extension(series, DATA_LABEL_RANGE_URI, "datalabelsRange"))
    {
        let formula = range.child_ns("f", C15).map(Element::text);
        labels.cell_range = formula.as_deref().and_then(|formula| {
            let (sheet, area @ (a, b, z, d)) = qualified_chart_area(formula)?;
            (!sheet.contains(['[', ']']) && (a == z || b == d) && (z - a).max(d - b) < 10_000)
                .then_some(GroupedChartRange { sheet, area })
        });
        if !formula.as_deref().is_some_and(broken_chart_reference)
            && let Some(cache) = range.child_ns("dlblRangeCache", C15)
        {
            let count = labels.cell_range.as_ref().map_or_else(
                || {
                    cache
                        .child_ns("ptCount", C)
                        .and_then(|count| count.attr("val"))
                        .and_then(|value| value.parse::<u32>().ok())
                        .unwrap_or(10_000)
                        .min(10_000)
                },
                |reference| series_length(reference.area),
            );
            labels
                .cell_cache
                .extend(cache.elements().filter_map(|point| {
                    if point.local() != "pt" || point.namespace_uri() != Some(C) {
                        return None;
                    }
                    let index = point.attr("idx")?.parse::<u32>().ok()?;
                    if index >= count {
                        return None;
                    }
                    Some((index, chart_value(point.child_ns("v", C)?)))
                }));
        }
    }
    labels
}

#[test]
fn chart_label_options_ignore_and_preserve_foreign_elements() {
    const VENDOR: &str = "urn:test:chart-extension";
    let xml = format!(
        r#"<c:barChart xmlns:c="{C}" xmlns:v="{VENDOR}">
          <c:ser><v:dLbls><v:showVal val="1"/></v:dLbls></c:ser>
          <c:dLbls>
            <v:showVal val="1"/><c:showVal val="0"/>
            <v:separator>foreign</v:separator><c:separator> · </c:separator>
            <c:showCatName val="1"/>
          </c:dLbls>
        </c:barChart>"#
    );
    let mut group = super::xml::parse(xml.as_bytes()).unwrap();
    let mut label = read_styled_pie_labels(
        &group,
        group.child_ns("ser", C),
        None,
        None,
        &BTreeMap::new(),
    )
    .default;
    assert!(label.category && !label.value);
    assert_eq!(label.separator.as_deref(), Some(" · "));
    label.value = true;
    label.separator = None;
    let labels = group.child_ns_mut("dLbls", C).unwrap();
    write_pie_label_options(labels, &label, PIE_VALUE | PIE_SEPARATOR, false);
    assert_eq!(labels.child_ns("showVal", C).unwrap().attr("val"), Some("1"));
    assert_eq!(
        labels.child_ns("showVal", VENDOR).unwrap().attr("val"),
        Some("1")
    );
    assert!(labels.child_ns("separator", C).is_none());
    assert_eq!(
        labels.child_ns("separator", VENDOR).unwrap().text(),
        "foreign"
    );
    let series = group.child_ns_mut("ser", C).unwrap();
    set_pie_label_option(ensure_series_labels(series), "showVal", "0");
    assert_eq!(
        series
            .child_ns("dLbls", VENDOR)
            .unwrap()
            .child_ns("showVal", VENDOR)
            .unwrap()
            .attr("val"),
        Some("1")
    );
    let labels = read_styled_pie_labels(
        &group,
        group.child_ns("ser", C),
        None,
        None,
        &BTreeMap::new(),
    );
    assert!(!labels.default.value);
}

#[test]
fn chart_label_box_uses_standard_fill_and_outline_elements() {
    let xml = format!(
        r#"<c:barChart xmlns:c="{C}" xmlns:a="{A}" xmlns:v="urn:test:chart-extension">
          <c:dLbls>
            <v:spPr><a:noFill/><a:ln w="9"/></v:spPr>
            <c:spPr>
              <v:noFill/>
              <a:solidFill><a:srgbClr val="FFEEDD"/></a:solidFill>
              <v:ln w="99"/>
              <a:ln w="12700">
                <v:noFill/>
                <a:solidFill><a:srgbClr val="225588"/></a:solidFill>
              </a:ln>
            </c:spPr>
            <c:dLbl><c:idx val="0"/><v:spPr><a:noFill/></v:spPr></c:dLbl>
            <c:showVal val="1"/>
          </c:dLbls>
        </c:barChart>"#
    );
    let group = super::xml::parse(xml.as_bytes()).unwrap();
    let labels = read_styled_pie_labels(&group, None, None, None, &BTreeMap::new());
    for label in [&labels.default, &labels.points[&0]] {
        assert_eq!(label.fill, Some([255, 238, 221, 255]));
        let outline = label.outline.as_ref().unwrap();
        assert_eq!(outline.color, Some([34, 85, 136, 255]));
        assert_eq!(outline.outline.width_emu, Some(12_700));
    }
}

#[test]
fn chart_label_box_edits_preserve_extension_fill_and_outline() {
    const V: &str = "urn:test:chart-extension";
    let xml = format!(
        r#"<c:dLbls xmlns:c="{C}" xmlns:a="{A}" xmlns:v="{V}">
          <v:spPr><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill></v:spPr>
          <c:spPr>
            <v:solidFill val="fill-extension"/><a:noFill/>
            <v:ln w="9"/>
            <a:ln w="12700"><v:solidFill val="line-extension"/><a:noFill/>
              <v:prstDash val="dash-extension"/><a:prstDash val="dot"/>
            </a:ln>
          </c:spPr>
        </c:dLbls>"#
    );
    let mut labels = super::xml::parse(xml.as_bytes()).unwrap();
    let style = PieLabel {
        fill: Some([255, 238, 221, 255]),
        outline: Some(ChartGridline {
            color: Some([34, 85, 136, 255]),
            outline: ChartMarkerOutline {
                width_emu: Some(25_400),
                preset_dash: Some("dash".into()),
                ..Default::default()
            },
        }),
        ..Default::default()
    };
    write_pie_label_options(&mut labels, &style, PIE_FILL | PIE_OUTLINE_FIELDS, true);
    let labels = super::xml::parse(&labels.bytes()).unwrap();
    let mut read = PieLabel::default();
    apply_pie_label(&mut read, &labels, Some(&BTreeMap::new()));
    assert_eq!(read.fill, style.fill);
    assert_eq!(read.outline, style.outline);
    assert!(
        labels
            .child_ns("spPr", V)
            .unwrap()
            .child_ns("solidFill", A)
            .is_some()
    );
    let shape = labels.child_ns("spPr", C).unwrap();
    assert_eq!(
        shape.child_ns("solidFill", V).unwrap().attr("val"),
        Some("fill-extension")
    );
    assert_eq!(shape.child_ns("ln", V).unwrap().attr("w"), Some("9"));
    let line = shape.child_ns("ln", A).unwrap();
    assert_eq!(
        line.child_ns("solidFill", V).unwrap().attr("val"),
        Some("line-extension")
    );
    assert_eq!(
        line.child_ns("prstDash", V).unwrap().attr("val"),
        Some("dash-extension")
    );
}

#[test]
fn chart_format_booleans_ignore_surrounding_whitespace() {
    let xml = format!(
        r#"<c:lineChart xmlns:c="{C}">
          <c:ser><c:invertIfNegative val=" false "/></c:ser>
          <c:dLbls>
            <c:dLbl><c:idx val="0"/><c:showVal val=" 0 "/></c:dLbl>
            <c:numFmt formatCode="0.0" sourceLinked=" true "/>
            <c:showLegendKey val=" false "/><c:showVal val="1"/>
            <c:showCatName val=" true "/><c:showLeaderLines val=" 0 "/>
          </c:dLbls>
          <c:marker val=" false "/>
        </c:lineChart>"#
    );
    let group = super::xml::parse(xml.as_bytes()).unwrap();
    let series = group.child_ns("ser", C).unwrap();
    let theme = BTreeMap::new();
    let labels = read_styled_pie_labels(&group, Some(series), None, None, &theme);
    assert!(labels.default.category && labels.default.value);
    assert!(labels.default.number_format_source_linked);
    assert!(!labels.default.legend_key && !labels.default.leader_lines);
    assert!(!labels.points[&0].value);
    assert!(read_negative_bar_fill(series, &theme).is_none());
    assert!(read_marker(series, &group, &theme).is_none());
}

#[test]
fn data_label_languages_follow_series_point_and_run_properties() {
    let xml = format!(
        r#"<c:pieChart xmlns:c="{C}" xmlns:a="{A}">
        <c:dLbls><c:txPr><a:p><a:pPr><a:defRPr lang="ja-JP"/></a:pPr></a:p></c:txPr></c:dLbls>
        <c:ser><c:dLbls>
            <c:dLbl><c:idx val="0"/><c:tx><c:rich><a:p><a:r><a:rPr lang="zh-Hans-CN"/><a:t>骨</a:t></a:r><a:r><a:t>直</a:t></a:r></a:p></c:rich></c:tx>
                <c:txPr><a:p><a:pPr><a:defRPr lang="zh-Hant-TW"/></a:pPr></a:p></c:txPr></c:dLbl>
            <c:dLbl><c:idx val="1"/><c:txPr><a:p><a:pPr><a:defRPr b="1"/></a:pPr></a:p></c:txPr></c:dLbl>
            <c:txPr><a:p><a:pPr><a:defRPr lang="ko-KR"/></a:pPr></a:p></c:txPr>
        </c:dLbls></c:ser>
    </c:pieChart>"#
    );
    let group = super::xml::parse(xml.as_bytes()).unwrap();
    let labels = read_styled_pie_labels(
        &group,
        group.child_ns("ser", C),
        None,
        None,
        &BTreeMap::new(),
    );
    let language = |label: &PieLabel| label.text_style.as_ref().unwrap().text_language.clone();
    assert_eq!(language(&labels.default).as_deref(), Some("ko-KR"));
    let point = &labels.points[&0];
    assert_eq!(language(point).as_deref(), Some("zh-Hant-TW"));
    assert_eq!(point.custom_text.as_deref(), Some("骨直"));
    let mut styled = point.text_style.as_ref().unwrap().style();
    point.custom_text_runs[0].style.apply(&mut styled);
    assert_eq!(styled.text_language.as_deref(), Some("zh-Hans-CN"));
    assert_eq!(language(&labels.points[&1]).as_deref(), Some("ko-KR"));
}

#[test]
fn pie_label_cache_excludes_points_outside_its_reference() {
    let mut group = super::xml::parse(
        br#"
        <c:pieChart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"
                    xmlns:c15="http://schemas.microsoft.com/office/drawing/2012/chart">
          <c:ser><c:extLst><c:ext uri="{02D57815-91ED-43cb-92C2-25804820EDAC}">
            <c15:datalabelsRange><c15:f>Sheet1!$A$1:$B$1</c15:f>
              <c15:dlblRangeCache>
                <c:ptCount val="4"/>
                <c:pt idx="1"><c:v>Current</c:v></c:pt>
                <c:pt idx="2"><c:v>Stale</c:v></c:pt>
              </c15:dlblRangeCache>
            </c15:datalabelsRange>
          </c:ext></c:extLst></c:ser>
        </c:pieChart>
    "#,
    )
    .unwrap();
    let labels = read_styled_pie_labels(&group, group.child("ser"), None, None, &BTreeMap::new());
    assert_eq!(labels.cell_range.unwrap().area, (1, 1, 1, 2));
    assert_eq!(
        labels.cell_cache,
        [(1, "Current".into())].into_iter().collect()
    );
    let formula = group
        .child_mut("ser")
        .unwrap()
        .child_mut("extLst")
        .unwrap()
        .child_mut("ext")
        .unwrap()
        .child_ns_mut("datalabelsRange", C15)
        .unwrap()
        .child_ns_mut("f", C15)
        .unwrap();
    formula.children = vec![Node::Text("Sheet1!#REF!".into())];
    let labels = read_styled_pie_labels(&group, group.child("ser"), None, None, &BTreeMap::new());
    assert!(labels.cell_cache.is_empty());
}

fn read_pie_leader_style(
    group: &Element,
    series: Option<&Element>,
    theme: &BTreeMap<String, [u8; 3]>,
) -> PieLeaderStyle {
    let mut style = PieLeaderStyle::default();
    for line in [Some(group), series]
        .into_iter()
        .flatten()
        .filter_map(|parent| parent.child_ns("dLbls", C))
        .flat_map(|labels| {
            [
                labels.child("leaderLines"),
                data_label_extension(labels, "leaderLines"),
            ]
        })
        .flatten()
        .filter_map(|leader| leader.child("spPr")?.child("ln"))
    {
        if line.child("noFill").is_some() {
            style.color = Some([0; 4]);
        } else if let Some(color) = line
            .child("solidFill")
            .and_then(|fill| super::shapes::color(fill, theme))
        {
            style.color = Some(color);
        }
        let outline = read_chart_line_style(Some(line));
        if outline.width_emu.is_some() {
            style.outline.width_emu = outline.width_emu;
        }
        if outline.preset_dash.is_some() || outline.custom_dash.is_some() {
            style.outline.preset_dash = outline.preset_dash;
            style.outline.custom_dash = outline.custom_dash;
        }
    }
    style
}

pub(crate) const C15: &str = "http://schemas.microsoft.com/office/drawing/2012/chart";
const DATA_LABEL_RANGE_URI: &str = "{02D57815-91ED-43CB-92C2-25804820EDAC}";
const DATA_LABEL_OPTIONS_URI: &str = "{CE6537A1-D6FC-4F65-9D91-7224C49458BB}";

pub(crate) fn edit_chart_label_range(
    doc: &Document,
    sheet_index: usize,
    selection: (usize, bool),
    (index, additional_id): (usize, Option<u32>),
    input: &str,
) -> Result<Option<Document>> {
    edit_chart_series_labels(
        doc,
        sheet_index,
        selection,
        (index, additional_id),
        SeriesLabelEdit::Range(input),
    )
}

pub(crate) fn edit_series_label(
    doc: &Document,
    sheet_index: usize,
    selection: (usize, bool),
    series: (usize, Option<u32>),
    change: SeriesLabelChange,
) -> Result<Option<Document>> {
    edit_chart_series_labels(
        doc,
        sheet_index,
        selection,
        series,
        SeriesLabelEdit::Display(change),
    )
}

enum SeriesLabelEdit<'a> {
    Range(&'a str),
    Display(SeriesLabelChange),
}

fn edit_chart_series_labels(
    doc: &Document,
    sheet_index: usize,
    selection: (usize, bool),
    (index, additional_id): (usize, Option<u32>),
    edit: SeriesLabelEdit<'_>,
) -> Result<Option<Document>> {
    let staged = super::materialize_sheet_edit(doc)?;
    let Content::Sheets(sheets) = &staged.content else {
        return Err("表計算ではありません".into());
    };
    let sheet = sheets.get(sheet_index).ok_or("編集するシートがありません")?;
    let chart = sheet
        .chart_for_print(selection)
        .ok_or("編集するグラフがありません")?;
    let part = chart
        .source_part
        .as_deref()
        .ok_or("グラフの参照元がありません")?;
    if !chart_part_is_unique(sheets, part) {
        return Err("共有グラフの参照範囲は編集できません".into());
    }
    let mut package = staged
        .package
        .as_deref()
        .ok_or("参照元パッケージがありません")?
        .clone();
    let mut xml = package.get(part)?;
    let plot = xml
        .child_ns_mut("chart", C)
        .and_then(|chart| chart.child_ns_mut("plotArea", C))
        .ok_or("グラフ領域がありません")?;
    let is_series = |node: &Element| node.namespace_uri() == Some(C) && node.local() == "ser";
    let (group_index, index) = if let Some(id) = additional_id {
        if !chart
            .shared_axis_series
            .iter()
            .any(|member| member.source_id == Some(id))
        {
            return Err("編集する追加系列がありません".into());
        }
        let mut matches = plot
            .elements()
            .enumerate()
            .flat_map(|(group_index, group)| {
                group
                    .elements()
                    .filter(|node| is_series(node))
                    .enumerate()
                    .filter(move |(_, series)| chart_series_id(series) == Some(id))
                    .map(move |(index, _)| (group_index, index))
            });
        let target = matches.next().ok_or("編集する追加系列がありません")?;
        if matches.next().is_some() {
            return Err("系列の識別子が重複しています".into());
        }
        target
    } else {
        let primary = primary_chart_group(plot).ok_or("グラフ系列がありません")?;
        (
            plot.elements()
                .position(|group| std::ptr::eq(group, primary))
                .unwrap(),
            index,
        )
    };
    let group = plot.elements_mut().nth(group_index).unwrap();
    let bubble = group.local() == "bubbleChart";
    if matches!(edit, SeriesLabelEdit::Display(_))
        && !matches!(
            group.local(),
            "barChart" | "lineChart" | "areaChart" | "radarChart" | "scatterChart" | "bubbleChart"
        )
    {
        return Ok(None);
    }
    let inherited_hidden = group
        .child_ns("dLbls", C)
        .and_then(|labels| labels.child_ns("delete", C))
        .is_some_and(chart_boolean_enabled);
    let series = group
        .elements_mut()
        .filter(|node| is_series(node))
        .nth(index)
        .ok_or("編集する系列がありません")?;
    let original = series.bytes();
    match edit {
        SeriesLabelEdit::Range(input) => {
            let input = input.trim();
            let formula = if input.is_empty() {
                None
            } else {
                Some(chart_series_references(sheet, sheets, [input, input], false)?[0].clone())
            };
            patch_series_label_range(series, formula.as_deref(), sheet, sheets)?;
        }
        SeriesLabelEdit::Display(change) => {
            let (field, show) = match change {
                SeriesLabelChange::Value(show) => ("showVal", show),
                SeriesLabelChange::Category(show) => ("showCatName", show),
                SeriesLabelChange::SeriesName(show) => ("showSerName", show),
                SeriesLabelChange::BubbleSize(show) if bubble => ("showBubbleSize", show),
                SeriesLabelChange::BubbleSize(_) => return Ok(None),
            };
            let labels = ensure_series_labels(series);
            let hidden = labels
                .child_ns("delete", C)
                .map_or(inherited_hidden, chart_boolean_enabled);
            if show && hidden {
                set_pie_label_option(labels, "delete", "0");
            }
            set_pie_label_option(labels, field, if show { "1" } else { "0" });
        }
    }
    if series.bytes() == original {
        return Ok(None);
    }
    package.put(part, &xml);
    let mut edited = super::reload_sheet_edit(&staged, package)?;
    edited.dirty = true;
    Ok(Some(edited))
}

fn patch_series_label_range(
    series: &mut Element,
    formula: Option<&str>,
    sheet: &Sheet,
    sheets: &[Sheet],
) -> Result<()> {
    if formula.is_none()
        && chart_extension(series, DATA_LABEL_RANGE_URI, "datalabelsRange").is_none()
        && series
            .child_ns("dLbls", C)
            .and_then(|labels| {
                chart_extension(labels, DATA_LABEL_OPTIONS_URI, "showDataLabelsRange")
            })
            .is_none()
    {
        return Ok(());
    }
    if let Some(formula) = formula {
        let range = super::xml::parse(br#"<c15:datalabelsRange xmlns:c15="http://schemas.microsoft.com/office/drawing/2012/chart"><c15:f/></c15:datalabelsRange>"#)?;
        let extension = label_extension_mut(series, DATA_LABEL_RANGE_URI);
        if extension.child_ns("datalabelsRange", C15).is_none() {
            extension.push(range);
        }
        let range = extension.child_ns_mut("datalabelsRange", C15).unwrap();
        if range.child_ns("f", C15).is_none() {
            range
                .children
                .insert(0, Node::Element(range.new_child("f")));
        }
        let stored = range.child_ns_mut("f", C15).unwrap();
        let same_reference = qualified_chart_area(&stored.text())
            .zip(qualified_chart_area(formula))
            .is_some_and(|((old_sheet, old_area), (new_sheet, new_area))| {
                sheet_names_match(&old_sheet, &new_sheet) && old_area == new_area
            });
        if !same_reference {
            stored.children = vec![Node::Text(formula.into())];
        }
        refresh_data_label_range_cache(series, sheet, sheets);
    } else if let Some(extension) = series.child_ns_mut("extLst", C).and_then(|list| {
        list.elements_mut().find(|ext| {
            ext.attr("uri")
                .is_some_and(|uri| uri.eq_ignore_ascii_case(DATA_LABEL_RANGE_URI))
        })
    }) {
        extension.remove_ns("datalabelsRange", C15);
    }
    if series.child_ns("dLbls", C).is_none() {
        let index = series.children.iter().position(|node| matches!(node, Node::Element(e) if matches!(e.local(), "trendline" | "errBars" | "cat" | "val" | "xVal" | "yVal" | "bubbleSize" | "shape" | "smooth" | "bubble3D" | "extLst"))).unwrap_or(series.children.len());
        series
            .children
            .insert(index, Node::Element(series.new_child("dLbls")));
    }
    let labels = series.child_ns_mut("dLbls", C).unwrap();
    let extension = label_extension_mut(labels, DATA_LABEL_OPTIONS_URI);
    if extension.child_ns("showDataLabelsRange", C15).is_none() {
        extension.push(super::xml::parse(br#"<c15:showDataLabelsRange xmlns:c15="http://schemas.microsoft.com/office/drawing/2012/chart"/>"#)?);
    }
    extension
        .child_ns_mut("showDataLabelsRange", C15)
        .unwrap()
        .set("val", if formula.is_some() { "1" } else { "0" });
    Ok(())
}

pub(crate) struct SecondaryChartAxisEdit<'a> {
    pub scale: &'a ChartScale,
    pub crossing: ChartCrossing,
    pub category_crossing: Option<ChartCrossing>,
    pub units: [Option<f64>; 2],
    pub number_format: &'a str,
    pub linked: bool,
    pub title: &'a str,
    pub title_reference: Option<&'a str>,
    pub gridlines: [bool; 2],
    pub labels: (bool, AxisLabelPosition),
    pub label_rotation: i32,
    pub label_size: Option<u32>,
    pub label_color: Option<[u8; 3]>,
    pub label_font: Option<&'a str>,
    pub label_emphasis: [bool; 2],
    pub ticks: [AxisTickMark; 2],
    pub reversed: bool,
    pub right: bool,
    pub visible: bool,
    pub display_unit: Option<&'a str>,
    pub display_unit_label: bool,
}

pub(crate) fn edit_secondary_chart_scale(
    doc: &Document,
    sheet_index: usize,
    selection: (usize, bool),
    edit: SecondaryChartAxisEdit<'_>,
) -> Result<Option<Document>> {
    let SecondaryChartAxisEdit {
        scale,
        crossing,
        category_crossing,
        units,
        number_format,
        linked,
        title,
        title_reference,
        gridlines,
        labels,
        label_rotation,
        label_size,
        label_color,
        label_font,
        label_emphasis,
        ticks,
        reversed,
        right,
        visible,
        display_unit,
        display_unit_label,
    } = edit;
    scale.validate()?;
    if units
        .iter()
        .flatten()
        .any(|unit| !unit.is_finite() || *unit <= 0.)
    {
        return Err("目盛り間隔は正数か空欄で指定してください".into());
    }
    let staged = super::materialize_sheet_edit(doc)?;
    let Content::Sheets(sheets) = &staged.content else {
        return Err("表計算ではありません".into());
    };
    let chart = sheets
        .get(sheet_index)
        .and_then(|sheet| sheet.chart_for_print(selection))
        .ok_or("編集するグラフがありません")?;
    let axis = chart
        .shared_axis_series
        .iter()
        .find_map(|member| member.secondary_axis.as_ref())
        .ok_or("第2数値軸がありません")?;
    crossing.validate(scale.log_base.is_some())?;
    let crossing_changed = axis.value_crossing != crossing;
    let category_change = category_crossing
        .map(|value| {
            let id = chart
                .secondary_category_axis()
                .and_then(|axis| axis.category_source_id)
                .ok_or("第2項目軸を特定できません")?;
            Ok::<_, String>((id, value))
        })
        .transpose()?;
    let scale_changed = axis.scale != *scale;
    let original_units = [
        axis.major_unit,
        axis.display
            .minor_unit
            .as_deref()
            .and_then(|unit| unit.parse().ok()),
    ];
    let format_changed =
        axis.display.number_format != number_format || axis.display.source_linked != linked;
    let gridlines_changed = [axis.display.gridlines, axis.display.minor_gridlines] != gridlines;
    let labels_changed = (axis.display.labels, axis.display.position) != labels;
    let rotation_changed = axis.display.label_rotation != label_rotation;
    let [old_bold, old_italic] = axis
        .display
        .label_style
        .as_ref()
        .map_or([false; 2], |style| [style.bold, style.italic]);
    let [bold, italic] = label_emphasis;
    let bold_changed = old_bold != bold;
    let italic_changed = old_italic != italic;
    let label_font = label_font.filter(|font| {
        axis.display
            .label_style
            .as_ref()
            .is_none_or(|style| style.font != *font)
    });
    let label_color = label_color.filter(|color| {
        axis.display
            .label_style
            .as_ref()
            .map_or([70, 80, 95], |style| style.color)
            != *color
    });
    let label_size = label_size.filter(|size| {
        axis.display
            .label_style
            .as_ref()
            .map_or(800, |style| style.size_hundredths)
            != *size
    });
    let original_ticks = axis.display.tick_marks.map(Option::unwrap_or_default);
    let orientation_changed = axis.reversed != reversed;
    let side_changed = axis.right != right;
    let visibility_changed = axis.display.axis_hidden == visible;
    let unit_changed = axis.display.display_unit.as_deref() != display_unit
        || display_unit.is_some()
            && display_unit_label
                != (axis.display.display_unit_label.is_some()
                    && !axis.display.display_unit_label_hidden);
    let unit_display = unit_changed.then(|| {
        let mut display = axis.display.clone();
        display.display_unit = display_unit.map(str::to_owned);
        if display_unit.is_some() {
            display
                .display_unit_label
                .get_or_insert_with(Default::default);
        }
        display.display_unit_label_hidden = !display_unit_label;
        display
    });
    let title_changed = axis.display.title_reference.as_deref() != title_reference
        || title_reference.is_none() && axis.display.title != title;
    let title_runs = if title_changed && title_reference.is_none() {
        let mut runs = axis.display.title_runs.clone();
        remap_chart_title_runs(&mut runs, &axis.display.title, title);
        runs
    } else {
        Vec::new()
    };
    let gridline_styles = axis.display.gridline_styles.clone();
    if !scale_changed
        && !crossing_changed
        && category_change.is_none()
        && original_units == units
        && !format_changed
        && !gridlines_changed
        && !labels_changed
        && !rotation_changed
        && label_size.is_none()
        && label_color.is_none()
        && label_font.is_none()
        && !bold_changed
        && !italic_changed
        && !orientation_changed
        && original_ticks == ticks
        && !title_changed
        && !side_changed
        && !visibility_changed
        && !unit_changed
    {
        return Ok(None);
    }
    let axis_id = axis.source_id.ok_or("第2数値軸の識別子がありません")?;
    let part = chart
        .source_part
        .as_deref()
        .ok_or("グラフの参照元がありません")?;
    if !chart_part_is_unique(sheets, part) {
        return Err("共有グラフの軸は編集できません".into());
    }
    let mut package = staged
        .package
        .as_deref()
        .ok_or("参照元パッケージがありません")?
        .clone();
    let mut xml = package.get(part)?;
    let prefix = chart_title_prefix(&xml);
    let plot = xml
        .child_ns_mut("chart", C)
        .and_then(|chart| chart.child_ns_mut("plotArea", C))
        .ok_or("グラフ領域がありません")?;
    if let Some((id, crossing)) = category_change {
        let is_category = |node: &Element| {
            node.namespace_uri() == Some(C)
                && matches!(node.local(), "catAx" | "dateAx")
                && node
                    .child_ns("axId", C)
                    .and_then(|id| id.attr("val"))
                    .and_then(|value| value.trim().parse::<u32>().ok())
                    == Some(id)
        };
        if plot.elements().filter(|node| is_category(node)).count() != 1 {
            return Err("第2項目軸を特定できません".into());
        }
        write_axis_crossing(
            plot.elements_mut().find(|node| is_category(node)).unwrap(),
            crossing,
        );
    }
    let axis = secondary_value_axis_element(plot, axis_id)?;
    if (scale_changed || orientation_changed) && axis.child_ns("scaling", C).is_none() {
        let index = axis.children.iter().position(|node| matches!(node, Node::Element(element) if element.local() == "axId" && element.namespace_uri() == Some(C))).unwrap() + 1;
        axis.children
            .insert(index, Node::Element(axis.new_child("scaling")));
    }
    if scale_changed {
        write_axis_scale(axis.child_ns_mut("scaling", C).unwrap(), scale);
    }
    if crossing_changed {
        write_axis_crossing(axis, crossing);
    }
    if orientation_changed {
        write_axis_orientation(axis.child_ns_mut("scaling", C).unwrap(), reversed);
    }
    for ((name, original), unit) in ["majorUnit", "minorUnit"]
        .into_iter()
        .zip(original_units)
        .zip(units)
    {
        if original == unit {
            continue;
        }
        if let Some(unit) = unit {
            ensure_axis_child(axis, name).set("val", &unit.to_string());
        } else {
            axis.remove_ns(name, C);
        }
    }
    if format_changed {
        write_axis_number_format(axis, number_format, linked);
    }
    if gridlines_changed {
        update_numeric_gridlines(axis, gridlines, &gridline_styles);
    }
    if labels_changed {
        write_axis_label_settings(axis, labels);
    }
    if rotation_changed {
        write_axis_label_rotation(ensure_axis_child(axis, "txPr"), label_rotation);
    }
    if label_size.is_some()
        || label_color.is_some()
        || label_font.is_some()
        || bold_changed
        || italic_changed
    {
        write_chart_text_properties(
            ensure_axis_child(axis, "txPr"),
            &Style {
                size: label_size.unwrap_or(800) as f32 / 100.,
                color: label_color.unwrap_or([70, 80, 95]),
                font: label_font.unwrap_or_default().into(),
                bold,
                italic,
                ..Default::default()
            },
            LegendTextEdits {
                size: label_size.is_some(),
                color: label_color.is_some(),
                font: label_font.is_some(),
                bold: bold_changed,
                italic: italic_changed,
            },
        );
    }
    if side_changed {
        ensure_axis_child(axis, "axPos").set("val", if right { "r" } else { "l" });
    }
    if visibility_changed {
        ensure_axis_child(axis, "delete").set("val", if visible { "0" } else { "1" });
    }
    if let Some(display) = unit_display {
        write_axis_display_unit(axis, &display, true, false);
    }
    if title_changed {
        write_axis_title(axis, title, &title_runs, title_reference, &prefix)?;
    }
    for ((name, original), tick) in NUMERIC_TICK_MARKS
        .into_iter()
        .zip(original_ticks)
        .zip(ticks)
    {
        if original != tick {
            ensure_axis_child(axis, name).set("val", tick.xml());
        }
    }
    package.put(part, &xml);
    let mut edited = super::reload_sheet_edit(&staged, package)?;
    edited.dirty = true;
    Ok(Some(edited))
}

pub(crate) fn edit_secondary_category_title(
    doc: &Document,
    sheet_index: usize,
    selection: (usize, bool),
    title: &str,
    reference: Option<&str>,
) -> Result<Option<Document>> {
    edit_secondary_title_axis(doc, sheet_index, selection, true, |element, axis, prefix| {
        let previous = axis.category_title.as_ref();
        let previous_reference = previous.and_then(|labels| labels.title_reference.as_deref());
        let previous_title = previous.map_or("", |labels| labels.title.as_str());
        if reference == previous_reference && (reference.is_some() || title == previous_title) {
            return Ok(false);
        }
        let mut runs = Vec::new();
        if reference.is_none()
            && let Some(previous) = previous
        {
            runs = previous.title_runs.clone();
            remap_chart_title_runs(&mut runs, previous_title, title);
        }
        write_axis_title(element, title, &runs, reference, prefix)?;
        Ok(true)
    })
}

pub(crate) fn edit_secondary_title_layout(
    doc: &Document,
    sheet_index: usize,
    selection: (usize, bool),
    category: bool,
    position: Option<[Option<ChartTitleCoordinate>; 2]>,
    overlay: Option<bool>,
) -> Result<Option<Document>> {
    edit_secondary_title_axis(doc, sheet_index, selection, category, |element, _, _| {
        Ok(update_title_layout(element, position, overlay))
    })
}

fn edit_secondary_title_axis(
    doc: &Document,
    sheet_index: usize,
    selection: (usize, bool),
    category: bool,
    edit: impl FnOnce(&mut Element, &SecondaryChartAxis, &str) -> Result<bool>,
) -> Result<Option<Document>> {
    let staged = super::materialize_sheet_edit(doc)?;
    let Content::Sheets(sheets) = &staged.content else {
        return Err("表計算ではありません".into());
    };
    let chart = sheets
        .get(sheet_index)
        .and_then(|sheet| sheet.chart_for_print(selection))
        .ok_or("編集するグラフがありません")?;
    let axis = if category {
        chart.secondary_category_axis()
    } else {
        chart
            .shared_axis_series
            .iter()
            .find_map(|series| series.secondary_axis.as_ref())
    }
    .ok_or("第2軸を特定できません")?;
    let part = chart
        .source_part
        .as_deref()
        .ok_or("グラフの参照元がありません")?;
    if !chart_part_is_unique(sheets, part) {
        return Err("共有グラフの軸は編集できません".into());
    }
    let mut package = staged
        .package
        .as_deref()
        .ok_or("参照元パッケージがありません")?
        .clone();
    let mut xml = package.get(part)?;
    let prefix = chart_title_prefix(&xml);
    let plot = xml
        .child_ns_mut("chart", C)
        .and_then(|chart| chart.child_ns_mut("plotArea", C))
        .ok_or("グラフ領域がありません")?;
    let element = if category {
        let id = axis.category_source_id.ok_or("第2項目軸を特定できません")?;
        let matches_axis = |node: &Element| {
            matches!(node.local(), "catAx" | "dateAx")
                && node.namespace_uri() == Some(C)
                && node
                    .child_ns("axId", C)
                    .and_then(|node| node.attr("val"))
                    .and_then(|value| value.trim().parse::<u32>().ok())
                    == Some(id)
        };
        if plot.elements().filter(|node| matches_axis(node)).count() != 1 {
            return Err("第2項目軸を特定できません".into());
        }
        plot.elements_mut().find(|node| matches_axis(node)).unwrap()
    } else {
        secondary_value_axis_element(plot, axis.source_id.ok_or("第2数値軸を特定できません")?)?
    };
    if !edit(element, axis, &prefix)? {
        return Ok(None);
    }
    package.put(part, &xml);
    let mut edited = super::reload_sheet_edit(&staged, package)?;
    edited.dirty = true;
    Ok(Some(edited))
}

pub(crate) fn reset_secondary_chart_label_format(
    doc: &Document,
    sheet_index: usize,
    selection: (usize, bool),
) -> Result<Option<Document>> {
    let staged = super::materialize_sheet_edit(doc)?;
    let Content::Sheets(sheets) = &staged.content else {
        return Err("表計算ではありません".into());
    };
    let chart = sheets
        .get(sheet_index)
        .and_then(|sheet| sheet.chart_for_print(selection))
        .ok_or("編集するグラフがありません")?;
    let axis_id = chart
        .shared_axis_series
        .iter()
        .find_map(|series| series.secondary_axis.as_ref())
        .and_then(|axis| axis.source_id)
        .ok_or("第2数値軸を特定できません")?;
    let part = chart
        .source_part
        .as_deref()
        .ok_or("グラフの参照元がありません")?;
    if !chart_part_is_unique(sheets, part) {
        return Err("共有グラフの軸は編集できません".into());
    }
    let mut package = staged
        .package
        .as_deref()
        .ok_or("参照元パッケージがありません")?
        .clone();
    let mut xml = package.get(part)?;
    let plot = xml
        .child_ns_mut("chart", C)
        .and_then(|chart| chart.child_ns_mut("plotArea", C))
        .ok_or("グラフ領域がありません")?;
    let axis = secondary_value_axis_element(plot, axis_id)?;
    if axis.child_ns("txPr", C).is_none() {
        return Ok(None);
    }
    axis.remove_ns("txPr", C);
    package.put(part, &xml);
    let mut edited = super::reload_sheet_edit(&staged, package)?;
    edited.dirty = true;
    Ok(Some(edited))
}

fn secondary_value_axis_element(plot: &mut Element, axis_id: u32) -> Result<&mut Element> {
    let is_axis = |node: &Element| {
        node.local() == "valAx"
            && node.namespace_uri() == Some(C)
            && node
                .child_ns("axId", C)
                .and_then(|id| id.attr("val"))
                .and_then(|value| value.trim().parse::<u32>().ok())
                == Some(axis_id)
    };
    if plot.elements().filter(|node| is_axis(node)).count() != 1 {
        return Err("第2数値軸を特定できません".into());
    }
    Ok(plot.elements_mut().find(|node| is_axis(node)).unwrap())
}
fn label_extension_mut<'a>(parent: &'a mut Element, uri: &str) -> &'a mut Element {
    if parent.child_ns("extLst", C).is_none() {
        parent.push(parent.new_child("extLst"));
    }
    let list = parent.child_ns_mut("extLst", C).unwrap();
    let matches = |ext: &Element| {
        ext.local() == "ext"
            && ext.namespace_uri() == Some(C)
            && ext
                .attr("uri")
                .is_some_and(|value| value.eq_ignore_ascii_case(uri))
    };
    if !list.elements().any(matches) {
        list.push(list.new_child("ext").with("uri", uri));
    }
    list.elements_mut().find(|ext| matches(ext)).unwrap()
}

fn data_label_extension<'a>(labels: &'a Element, name: &str) -> Option<&'a Element> {
    chart_extension(labels, DATA_LABEL_OPTIONS_URI, name)
}

fn chart_extension<'a>(labels: &'a Element, uri: &str, name: &str) -> Option<&'a Element> {
    labels.child_ns("extLst", C)?.elements().find_map(|ext| {
        (ext.local() == "ext"
            && ext.namespace_uri() == Some(C)
            && ext
                .attr("uri")
                .is_some_and(|value| value.eq_ignore_ascii_case(uri)))
        .then(|| ext.child_ns(name, C15))
        .flatten()
    })
}

fn read_pie_labels(
    group: &Element,
    series: Option<&Element>,
    chart_text: Option<&Element>,
    theme: Option<&BTreeMap<String, [u8; 3]>>,
    apply_text: impl Fn(&mut PieLabel, &[Option<&Element>]),
    read_text: impl Fn(&Element, &[Option<&Element>], Option<&PieLabelTextStyle>) -> (Option<String>, Vec<PieLabelRun>),
) -> PieLabels {
    let layers = [
        group.child_ns("dLbls", C),
        series.and_then(|series| series.child_ns("dLbls", C)),
    ];
    let [group_text, series_text] =
        layers.map(|layer| layer.and_then(|node| node.child_ns("txPr", C)));
    let mut labels = PieLabels::default();
    apply_text(&mut labels.default, &[chart_text, group_text, series_text]);
    for layer in layers.into_iter().flatten() {
        apply_pie_label(&mut labels.default, layer, theme);
    }
    let mut point_text = BTreeMap::new();
    for (layer_index, layer) in layers.into_iter().enumerate() {
        let Some(layer) = layer else { continue };
        for point in layer
            .elements()
            .filter(|child| child.local() == "dLbl" && child.namespace_uri() == Some(C))
        {
            let Some(index) = point
                .child_ns("idx", C)
                .and_then(|idx| idx.attr("val"))
                .and_then(|v| v.parse().ok())
            else {
                continue;
            };
            let label = labels
                .points
                .entry(index)
                .or_insert_with(|| labels.default.clone());
            apply_pie_label(label, point, theme);
            let body = point.child_ns("txPr", C);
            let text = point.child_ns("tx", C);
            if body.is_some() || text.is_some() {
                let (styles, final_text) = point_text.entry(index).or_insert(([None; 2], None));
                if body.is_some() {
                    styles[layer_index] = body;
                }
                if text.is_some() {
                    *final_text = text;
                }
            }
        }
    }
    for (index, ([group_point, series_point], text)) in point_text {
        let label = labels.points.get_mut(&index).expect("the data label was read");
        let layers = [chart_text, group_text, series_text, group_point, series_point];
        apply_text(label, &layers);
        if let Some(text) = text {
            (label.custom_text, label.custom_text_runs) =
                read_text(text, &layers, label.text_style.as_ref());
            label.custom_text_reference = text
                .child_ns("strRef", C)
                .and_then(|reference| reference.child_ns("f", C))
                .map(Element::text);
        }
    }
    labels
}

fn apply_pie_label(
    label: &mut PieLabel,
    node: &Element,
    theme: Option<&BTreeMap<String, [u8; 3]>>,
) {
    if let Some(theme) = theme
        && let Some(props) = node.child_ns("spPr", C)
    {
        if props.child_ns("noFill", A).is_some() {
            label.fill = Some([0; 4]);
        } else if let Some(fill) = props
            .child_ns("solidFill", A)
            .and_then(|fill| super::shapes::color(fill, theme))
        {
            label.fill = Some(fill);
        }
        if let Some(line) = props.child_ns("ln", A) {
            let outline = read_chart_outline(line, theme, |name| line.child_ns(name, A));
            let current = label.outline.get_or_insert_with(|| outline.clone());
            if outline.color.is_some() {
                current.color = outline.color;
            }
            if outline.outline.width_emu.is_some() {
                current.outline.width_emu = outline.outline.width_emu;
            }
            if outline.outline.preset_dash.is_some() || outline.outline.custom_dash.is_some() {
                current.outline.preset_dash = outline.outline.preset_dash;
                current.outline.custom_dash = outline.outline.custom_dash;
            }
        }
    }
    for (key, setting) in [
        ("delete", &mut label.hidden),
        ("showCatName", &mut label.category),
        ("showSerName", &mut label.series_name),
        ("showVal", &mut label.value),
        ("showPercent", &mut label.percent),
        ("showBubbleSize", &mut label.bubble_size),
        ("showLegendKey", &mut label.legend_key),
        ("showLeaderLines", &mut label.leader_lines),
    ] {
        if let Some(child) = node.child_ns(key, C) {
            *setting = !matches!(child.attr("val").map(str::trim), Some("0" | "false"));
        }
    }
    if let Some(position) = node.child_ns("dLblPos", C).and_then(|child| child.attr("val")) {
        label.line_position = match position {
            "ctr" => Some([0, 0]),
            "l" => Some([-1, 0]),
            "r" => Some([1, 0]),
            "t" => Some([0, -1]),
            "b" => Some([0, 1]),
            _ => None,
        };
        label.bar_inside_base = position == "inBase";
        label.position = match position {
            "ctr" => PieLabelPosition::Center,
            "inEnd" => PieLabelPosition::Inside,
            "outEnd" => PieLabelPosition::Outside,
            _ => PieLabelPosition::Auto,
        };
    }
    if let Some(format) = node.child_ns("numFmt", C) {
        label.number_format = format.attr("formatCode").map(decode_xstring);
        label.number_format_source_linked = matches!(
            format.attr("sourceLinked").map(str::trim),
            Some("1" | "true")
        );
    }
    if let Some(separator) = node.child_ns("separator", C) {
        label.separator = Some(separator.text());
    }
    if let Some(show) = data_label_extension(node, "showLeaderLines") {
        label.leader_lines = !matches!(show.attr("val").map(str::trim), Some("0" | "false"));
    }
    if let Some(show) = data_label_extension(node, "showDataLabelsRange") {
        label.show_cell_range = !matches!(show.attr("val").map(str::trim), Some("0" | "false"));
    }
    if let Some(layout) = node.child_ns("layout", C) {
        label.manual_position = manual_chart_text_position(layout);
    }
    if let Some(layout) = data_label_extension(node, "layout") {
        if node.local() == "dLbls" {
            let position = manual_chart_text_position(layout);
            if position.iter().any(Option::is_some) {
                label.manual_position = position;
            }
        }
        if let Some(manual) = layout.child("manualLayout") {
            for (axis, name) in ["w", "h"].into_iter().enumerate() {
                if let Some(value) = manual
                    .child(name)
                    .and_then(|node| node.attr("val"))
                    .and_then(|value| value.parse::<f64>().ok())
                    .filter(|value| *value > 0. && *value <= 1.)
                {
                    label.manual_size[axis] = Some((value * 1_000_000.).round().max(1.) as u32);
                }
            }
        }
    }
}

fn pie_custom_text(
    text: &Element,
    run_style: &impl Fn(&Element, Option<&Element>) -> PieLabelRunStyle,
) -> (Option<String>, Vec<PieLabelRun>) {
    const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
    if let Some(rich) = text.child_ns("rich", C) {
        let paragraphs = rich
            .elements()
            .filter(|p| p.local() == "p" && p.namespace_uri() == Some(DRAWING));
        let mut value = None;
        let mut runs = Vec::new();
        for p in paragraphs {
            if let Some(value) = &mut value {
                let base = run_style(p, None);
                push_pie_text_run(value, &mut runs, "\n", &base);
            }
            let value = value.get_or_insert_with(String::new);
            for run in p.elements().filter(|e| e.namespace_uri() == Some(DRAWING)) {
                match run.local() {
                    "br" => push_pie_text_run(
                        value, &mut runs, "\n", &run_style(p, run.child_ns("rPr", DRAWING)),
                    ),
                    "r" | "fld" => {
                        if let Some(t) = run.child_ns("t", DRAWING) {
                            let style = run_style(p, run.child_ns("rPr", DRAWING));
                            push_pie_text_run(value, &mut runs, &t.text(), &style);
                        }
                    }
                    _ => {}
                }
            }
        }
        if runs
            .iter()
            .all(|run| run.style == PieLabelRunStyle::default())
        {
            runs.clear();
        }
        return (value, runs);
    }
    let cached = || {
        text.child_ns("strRef", C)?
            .child_ns("strCache", C)?
            .elements()
            .find(|point| {
                point.local() == "pt"
                    && point.namespace_uri() == Some(C)
                    && point.attr("idx") == Some("0")
            })?
            .child_ns("v", C)
            .map(chart_value)
    };
    (cached(), Vec::new())
}

fn push_pie_text_run(
    value: &mut String,
    runs: &mut Vec<PieLabelRun>,
    text: &str,
    style: &PieLabelRunStyle,
) {
    if !text.is_empty() {
        let start = value.len();
        value.push_str(text);
        runs.push(PieLabelRun {
            range: start..value.len(),
            style: style.clone(),
        });
    }
}

#[test]
fn radar_style_switch_inherits_missing_color_and_preserves_explicit_paint() {
    let source = format!(
        r#"<c:chartSpace xmlns:c="{C}" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:plotArea><c:radarChart>
        <c:radarStyle val="standard"/>
        <c:ser><c:spPr><a:ln w="25400"><a:solidFill><a:schemeClr val="accent2"/></a:solidFill></a:ln></c:spPr></c:ser>
        <c:ser><c:spPr><a:noFill/><a:ln><a:solidFill><a:srgbClr val="112233"/></a:solidFill></a:ln></c:spPr></c:ser>
        </c:radarChart></c:plotArea></c:chart></c:chartSpace>"#
    );
    let mut xml = super::xml::parse(source.as_bytes()).unwrap();
    let mut chart = Chart::new(String::new(), "レーダー", "A1:B4");
    chart.edits.radar_style = true;
    chart.radar_style = RadarStyle::Filled;
    assert!(update_radar_style(&mut xml, &chart, false).unwrap());
    let group = xml
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("radarChart")
        .unwrap();
    let mut series = group.elements().filter(|node| node.local() == "ser");
    let first = series.next().unwrap().child("spPr").unwrap();
    assert_eq!(
        first
            .child("solidFill")
            .unwrap()
            .child("schemeClr")
            .unwrap()
            .attr("val"),
        Some("accent2")
    );
    assert_eq!(first.child("ln").unwrap().attr("w"), Some("25400"));
    assert!(
        series
            .next()
            .unwrap()
            .child("spPr")
            .unwrap()
            .child("noFill")
            .is_some()
    );
    drop(series);
    assert!(!update_radar_style(&mut xml, &chart, false).unwrap());
}

fn update_radar_style(xml: &mut Element, chart: &Chart, rebound: bool) -> Result<bool> {
    if chart.kind != "レーダー" || !(chart.edits.radar_style || rebound) {
        return Ok(false);
    }
    let group = xml
        .child_ns_mut("chart", C)
        .and_then(|chart| chart.child_ns_mut("plotArea", C))
        .and_then(|plot| plot.child_ns_mut("radarChart", C))
        .ok_or("レーダーチャートの系列がありません")?;
    let style = chart.radar_style.xml();
    let was_filled = group
        .child_ns("radarStyle", C)
        .is_some_and(|node| node.attr("val") == Some("filled"));
    if let Some(node) = group.child_ns_mut("radarStyle", C) {
        if node.attr("val") == Some(style) {
            return Ok(false);
        }
        node.set("val", style);
    } else {
        let node = group.new_child("radarStyle").with("val", style);
        group.children.insert(0, Node::Element(node));
    }
    let filled = chart.radar_style == RadarStyle::Filled;
    if filled != was_filled {
        for props in group
            .elements_mut()
            .filter(|node| node.local() == "ser" && node.namespace_uri() == Some(C))
            .filter_map(|series| series.child_ns_mut("spPr", C))
        {
            if filled {
                if super::shapes::drawing_fill(props).is_none()
                    && let Some(fill) = props
                        .child("ln")
                        .and_then(|line| line.child("solidFill"))
                        .cloned()
                {
                    replace_paint_element(props, Some(fill), true);
                }
            } else if props
                .child("ln")
                .and_then(super::shapes::drawing_fill)
                .is_none()
                && let Some(fill) = props.child("solidFill").cloned()
            {
                if props.child("ln").is_none() {
                    let line = new_drawingml_line();
                    let index = props.children.iter().position(|node|
                        matches!(node, Node::Element(element) if matches!(element.local(), "effectLst" | "effectDag" | "scene3d" | "sp3d" | "extLst"))
                    ).unwrap_or(props.children.len());
                    props.children.insert(index, Node::Element(line));
                }
                replace_paint_element(props.child_mut("ln").unwrap(), Some(fill), false);
            }
        }
    }
    Ok(true)
}

fn update_chart_data_visibility(xml: &mut Element, chart: &Chart, rebound: bool) -> Result<bool> {
    let mut changed = false;
    if chart.edits.na_as_blank || rebound && chart.na_as_blank {
        update_na_as_blank(xml, chart.na_as_blank)?;
        changed = true;
    }
    if chart.edits.visible_only || rebound {
        update_plot_visibility(xml, chart.pie.visible_only)?;
        changed = true;
    }
    if chart.edits.blank_mode
        || rebound && matches!(chart.kind.as_str(), "折れ線" | "面" | "散布図" | "バブル" | "レーダー")
    {
        update_blank_mode(xml, chart.blank_mode)?;
        changed = true;
    }
    Ok(changed)
}

fn update_blank_mode(xml: &mut Element, mode: ChartBlankMode) -> Result<()> {
    let chart = xml.child_ns_mut("chart", C).ok_or("グラフがありません")?;
    let value = match mode {
        ChartBlankMode::Gap => "gap",
        ChartBlankMode::Zero => "zero",
        ChartBlankMode::Span => "span",
    };
    if let Some(existing) = chart.child_ns_mut("dispBlanksAs", C) {
        existing.set("val", value);
    } else {
        let node = chart.new_child("dispBlanksAs").with("val", value);
        let at = chart.children.iter().position(|node| {
            matches!(node, Node::Element(e) if matches!(e.local(), "showDLblsOverMax" | "extLst"))
        }).unwrap_or(chart.children.len());
        chart.children.insert(at, Node::Element(node));
    }
    Ok(())
}

fn update_plot_visibility(xml: &mut Element, visible_only: bool) -> Result<()> {
    let chart = xml.child_ns_mut("chart", C).ok_or("グラフがありません")?;
    let value = if visible_only { "1" } else { "0" };
    if let Some(existing) = chart.child_ns_mut("plotVisOnly", C) {
        existing.set("val", value);
    } else {
        let node = chart.new_child("plotVisOnly").with("val", value);
        let at = chart.children.iter().position(|node| {
            matches!(node, Node::Element(e) if matches!(e.local(), "dispBlanksAs" | "showDLblsOverMax" | "extLst"))
        }).unwrap_or(chart.children.len());
        chart.children.insert(at, Node::Element(node));
    }
    Ok(())
}

fn qualified(parent: &Element, name: &str) -> String {
    parent
        .name
        .rsplit_once(':')
        .map(|(p, _)| format!("{p}:{name}"))
        .unwrap_or_else(|| name.into())
}
fn read_title_node(title: &Element) -> String {
    if let Some(rich) = title.child("tx").and_then(|e| e.child("rich")) {
        return rich
            .elements()
            .filter(|e| e.local() == "p")
            .map(|p| {
                let mut texts = vec![];
                p.all("t", &mut texts);
                texts.into_iter().map(|t| t.text()).collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    title
        .child("tx")
        .and_then(|t| t.child("strRef"))
        .and_then(|t| t.child("strCache"))
        .and_then(|t| t.elements().find(|e| e.local() == "pt"))
        .and_then(|t| t.child("v"))
        .map(chart_value)
        .unwrap_or_default()
}
fn chart_title_prefix(xml: &Element) -> String {
    fn uses_prefix(e: &Element, p: &str) -> bool {
        e.name.starts_with(&format!("{p}:"))
            || e.attrs.iter().any(|(name, _)| {
                name == &format!("xmlns:{p}") || name.starts_with(&format!("{p}:"))
            })
            || e.elements().any(|e| uses_prefix(e, p))
    }
    let mut fresh = "wxelea".to_string();
    let mut n = 0;
    while uses_prefix(xml, &fresh) {
        n += 1;
        fresh = format!("wxelea{n}");
    }
    fresh
}

fn update_title(xml: &mut Element, chart: &Chart) -> Result<()> {
    let text = &chart.title;
    let fresh = chart_title_prefix(xml);
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err("グラフタイトルに制御文字は使えません".into());
    }
    let root = xml
        .child_ns_mut("chart", C)
        .ok_or("グラフ本体がありません")?;
    root.remove_ns("autoTitleDeleted", C);
    if text.is_empty() && chart.title_reference.is_none() {
        root.remove_ns("title", C);
        let option = root.new_child("autoTitleDeleted").with("val", "1");
        root.children.insert(0, Node::Element(option));
        return Ok(());
    }
    let mut title = root
        .child_ns("title", C)
        .cloned()
        .unwrap_or_else(|| root.new_child("title"));
    if let Some(reference) = &chart.title_reference {
        if title
            .child("tx")
            .and_then(|tx| tx.child("strRef"))
            .and_then(|link| link.child("f"))
            .is_none_or(|formula| formula.text() != *reference)
        {
            replace_linked_title(&mut title, reference, text);
        }
    } else if !write_new_title_runs(&mut title, text, &chart.title_runs)
        && !replace_multiline_title(&mut title, text)
        && !replace_title_runs(&mut title, text, &chart.title_runs)
    {
        replace_chart_title_text(&mut title, text, fresh);
    }
    if let Some(old) = root.child_ns_mut("title", C) {
        *old = title;
    } else {
        write_new_chart_title_style(&mut title, chart.title_style.as_ref());
        root.children.insert(0, Node::Element(title));
    }
    let option = root.new_child("autoTitleDeleted").with("val", "0");
    let index = root
        .children
        .iter()
        .position(
            |n| matches!(n,Node::Element(e)if e.local()=="title" && e.namespace_uri() == Some(C)),
        )
        .map(|i| i + 1)
        .unwrap_or(0);
    root.children.insert(index, Node::Element(option));
    Ok(())
}

fn update_chart_title_layout(
    xml: &mut Element,
    chart: &Chart,
    position: bool,
    overlay: bool,
) -> bool {
    if !position && !overlay {
        return false;
    }
    let Some(root) = xml.child_ns_mut("chart", C) else {
        return false;
    };
    update_title_layout(
        root,
        position.then_some(chart.title_position),
        overlay.then_some(chart.title_overlay),
    )
}

#[test]
fn title_position_edits_preserve_foreign_title_and_coordinates() {
    let mut xml = super::xml::parse(format!(r#"<c:chartSpace xmlns:c="{C}" xmlns:o="urn:other"><c:chart><o:title marker="keep"/><c:title><c:layout><c:manualLayout><o:x val="1"/><c:xMode val=" edge "/><c:x val=" 0.2 "/></c:manualLayout></c:layout></c:title></c:chart></c:chartSpace>"#).as_bytes()).unwrap();
    let root = xml.child_ns_mut("chart", C).unwrap();
    assert_eq!(
        title_position(root),
        [
            Some(ChartTitleCoordinate {
                edge: true,
                millionths: 200_000
            }),
            None
        ]
    );
    assert!(update_title_layout(root, Some([None; 2]), Some(true)));
    let saved = super::xml::parse(&xml.bytes()).unwrap();
    let root = saved.child_ns("chart", C).unwrap();
    assert_eq!(title_position(root), [None; 2]);
    assert!(title_overlay(root));
    assert_eq!(
        root.child_ns("title", "urn:other").unwrap().attr("marker"),
        Some("keep")
    );
    let manual = root
        .child_ns("title", C)
        .unwrap()
        .child_ns("layout", C)
        .unwrap()
        .child_ns("manualLayout", C)
        .unwrap();
    assert_eq!(
        manual.child_ns("x", "urn:other").unwrap().attr("val"),
        Some("1")
    );
}

fn update_title_layout(
    parent: &mut Element,
    position: Option<[Option<ChartTitleCoordinate>; 2]>,
    overlay: Option<bool>,
) -> bool {
    let Some(title) = parent.child_ns_mut("title", C) else {
        return false;
    };
    if let Some(overlay) = overlay {
        set_axis_value(
            title,
            "overlay",
            if overlay { "1" } else { "0" },
            &["spPr", "txPr", "extLst"],
        );
    }
    if let Some(position) = position {
        super::xls_charts::remove_axis_title_offset(title);
        write_chart_text_position(title, position, &["overlay", "spPr", "txPr", "extLst"]);
    }
    position.is_some() || overlay.is_some()
}

fn write_chart_text_position(
    text: &mut Element,
    position: [Option<ChartTitleCoordinate>; 2],
    before: &[&str],
) {
    if position.iter().any(Option::is_some) {
        if text.child_ns("layout", C).is_none() {
            let layout = text.new_child("layout");
            let at = text.children.iter().position(|node| {
                matches!(node, Node::Element(e) if before.contains(&e.local()))
            }).unwrap_or(text.children.len());
            text.children.insert(at, Node::Element(layout));
        }
        let layout = text.child_ns_mut("layout", C).unwrap();
        if layout.child_ns("manualLayout", C).is_none() {
            layout
                .children
                .insert(0, Node::Element(layout.new_child("manualLayout")));
        }
    }
    if let Some(manual) = text
        .child_ns_mut("layout", C)
        .and_then(|e| e.child_ns_mut("manualLayout", C))
    {
        for (index, (mode, coordinate, before_mode, before_coordinate)) in [
            (
                "xMode",
                "x",
                &["yMode", "wMode", "hMode", "x", "y", "w", "h", "extLst"][..],
                &["y", "w", "h", "extLst"][..],
            ),
            (
                "yMode",
                "y",
                &["wMode", "hMode", "x", "y", "w", "h", "extLst"][..],
                &["w", "h", "extLst"][..],
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(value) = position[index] {
                set_axis_value(
                    manual,
                    mode,
                    if value.edge { "edge" } else { "factor" },
                    before_mode,
                );
                set_axis_value(
                    manual,
                    coordinate,
                    &(f64::from(value.millionths) / 1_000_000.).to_string(),
                    before_coordinate,
                );
            } else {
                manual.remove_ns(mode, C);
                manual.remove_ns(coordinate, C);
            }
        }
    }
}

pub(super) fn replace_linked_title(title: &mut Element, formula: &str, text: &str) {
    let mut tx = title.new_child("tx");
    let mut link = tx.new_child("strRef");
    link.push(link.value_child("f", formula));
    let mut cache = link.new_child("strCache");
    cache.push(cache.new_child("ptCount").with("val", "1"));
    let mut point = cache.new_child("pt").with("idx", "0");
    point.push(point.value_child("v", &encode_xstring(text)));
    cache.push(point);
    link.push(cache);
    tx.push(link);
    title.remove("tx");
    title.children.insert(0, Node::Element(tx));
}

fn replace_chart_title_text(title: &mut Element, text: &str, fresh: String) {
    let mut tx = title
        .child("tx")
        .cloned()
        .unwrap_or_else(|| Element::new(&qualified(title, "tx")));
    let mut rich = tx
        .child("rich")
        .cloned()
        .unwrap_or_else(|| Element::new(&qualified(&tx, "rich")));
    let prefix = rich
        .child("bodyPr")
        .and_then(|e| e.name.rsplit_once(':'))
        .or_else(|| rich.child("p").and_then(|e| e.name.rsplit_once(':')))
        .map(|(p, _)| p.to_string())
        .unwrap_or_else(|| {
            rich.set(
                &format!("xmlns:{fresh}"),
                "http://schemas.openxmlformats.org/drawingml/2006/main",
            );
            fresh
        });
    let paragraph = rich
        .child("p")
        .cloned()
        .unwrap_or_else(|| Element::new(&format!("{prefix}:p")));
    let run = paragraph
        .child("r")
        .cloned()
        .unwrap_or_else(|| Element::new(&format!("{prefix}:r")));
    rich.remove("p");
    if rich.child("bodyPr").is_none() {
        rich.children
            .insert(0, Node::Element(Element::new(&format!("{prefix}:bodyPr"))));
    }
    if rich.child("lstStyle").is_none() {
        rich.children.insert(
            1,
            Node::Element(Element::new(&format!("{prefix}:lstStyle"))),
        );
    }
    for line in text.split('\n') {
        let mut p = paragraph.clone();
        p.children
            .retain(|n| !matches!(n,Node::Element(e)if matches!(e.local(),"r"|"fld"|"br")));
        let mut r = run.clone();
        let mut t = r
            .child("t")
            .cloned()
            .unwrap_or_else(|| Element::new(&format!("{prefix}:t")));
        t.children = vec![Node::Text(line.trim_end_matches('\r').into())];
        r.remove("t");
        r.push(t);
        let index = p
            .children
            .iter()
            .position(|n| matches!(n,Node::Element(e)if e.local()=="endParaRPr"))
            .unwrap_or(p.children.len());
        p.children.insert(index, Node::Element(r));
        rich.push(p);
    }
    tx.remove("rich");
    tx.remove("strRef");
    tx.children.insert(0, Node::Element(rich));
    if let Some(old) = title.child_mut("tx") {
        *old = tx;
    } else {
        title.children.insert(0, Node::Element(tx));
    }
}

fn write_new_chart_title_style(title: &mut Element, style: Option<&PieLabelTextStyle>) {
    if let Some(style) = style {
        let mut properties = title.new_child("txPr");
        write_chart_text_properties(&mut properties, &style.style(), LegendTextEdits::all());
        title.push(properties);
    }
}

fn update_axis_titles(xml: &mut Element, chart: &Chart, all: bool) -> Result<()> {
    let group_name = match chart.kind.as_str() {
        "棒" | "横棒" => "barChart",
        "折れ線" => "lineChart",
        "面" => "areaChart",
        "散布図" => "scatterChart",
        "バブル" => "bubbleChart",
        "レーダー" => "radarChart",
        _ => return Ok(()),
    };
    let prefix = chart_title_prefix(xml);
    let plot = xml
        .child_mut("chart")
        .and_then(|chart| chart.child_mut("plotArea"))
        .ok_or("グラフの軸領域がありません")?;
    for (index, (text, runs, reference, position, overlay, style)) in [
        (
            &chart.category_labels.title,
            &chart.category_labels.title_runs,
            &chart.category_labels.title_reference,
            chart.category_labels.title_position,
            chart.category_labels.title_overlay,
            chart.category_labels.title_style.as_ref(),
        ),
        (
            &chart.axis_display.title,
            &chart.axis_display.title_runs,
            &chart.axis_display.title_reference,
            chart.axis_display.title_position,
            chart.axis_display.title_overlay,
            chart.axis_display.title_style.as_ref(),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let write_text = all || chart.edits.axis_titles[index];
        let position = (chart.edits.axis_title_positions[index]
            || all && chart.source_part.is_none() && position.iter().any(Option::is_some))
        .then_some(position);
        let overlay = (chart.edits.axis_title_overlays[index]
            || all && chart.source_part.is_none() && overlay)
            .then_some(overlay);
        if !write_text && position.is_none() && overlay.is_none() {
            continue;
        }
        let group = plot.child(group_name).ok_or("グラフ系列がありません")?;
        let axis = chart_axis(Some(plot), group, index == 1).ok_or("グラフ軸がありません")?;
        let same_text = title_reference(axis, false) == *reference
            && (reference.is_some()
                || axis
                    .child("title")
                    .map_or_else(String::new, read_title_node)
                    == *text);
        let axis_index = plot.elements().position(|e| std::ptr::eq(e, axis)).unwrap();
        let axis = plot.elements_mut().nth(axis_index).unwrap();
        if !write_text || same_text {
            update_title_layout(axis, position, overlay);
            continue;
        }
        let new_title = axis.child_ns("title", C).is_none();
        write_axis_title(axis, text, runs, reference.as_deref(), &prefix)?;
        if new_title && let Some(title) = axis.child_ns_mut("title", C) {
            write_new_chart_title_style(title, style);
        }
        update_title_layout(axis, position, overlay);
    }
    Ok(())
}

fn write_axis_title(
    axis: &mut Element,
    text: &str,
    runs: &[PieLabelRun],
    reference: Option<&str>,
    prefix: &str,
) -> Result<()> {
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err("軸タイトルに制御文字は使えません".into());
    }
    if text.is_empty() && reference.is_none() {
        axis.remove("title");
    } else {
        if axis.child("title").is_none() {
            let title = axis.new_child("title");
            let index = axis.children.iter().position(|node| matches!(node, Node::Element(e)
                if !matches!(e.local(), "axId" | "scaling" | "delete" | "axPos" | "majorGridlines" | "minorGridlines")
            )).unwrap_or(axis.children.len());
            axis.children.insert(index, Node::Element(title));
        }
        let title = axis.child_mut("title").unwrap();
        if let Some(reference) = reference {
            replace_linked_title(title, reference, text);
        } else if !write_new_title_runs(title, text, runs) && !replace_title_runs(title, text, runs) {
            replace_chart_title_text(title, text, prefix.to_owned());
        }
    }
    Ok(())
}

fn replace_multiline_title(title: &mut Element, text: &str) -> bool {
    let Some(rich) = title.child_mut("tx").and_then(|tx| tx.child_mut("rich")) else {
        return false;
    };
    let lines = text.split('\n').collect::<Vec<_>>();
    let paragraphs = || rich.elements().filter(|e| e.local() == "p");
    let existing = paragraphs()
        .map(|p| 1 + p.elements().filter(|e| e.local() == "br").count())
        .sum::<usize>();
    if existing == 0
        || (existing == 1 && lines.len() == 1)
        || paragraphs().any(|p| p.child("fld").is_some())
    {
        return false;
    }
    let last = (lines.len() > existing).then(|| {
        let mut paragraph = paragraphs().last().unwrap().clone();
        if let Some(index) = paragraph
            .children
            .iter()
            .rposition(|node| matches!(node, Node::Element(e) if e.local() == "br"))
        {
            let mut earlier = paragraph.children.drain(..=index);
            let properties =
                earlier.find(|node| matches!(node, Node::Element(e) if e.local() == "pPr"));
            drop(earlier);
            if let Some(properties) = properties {
                paragraph.children.insert(0, properties);
            }
        }
        paragraph
    });
    let mut remaining = lines.into_iter();
    rich.children.retain_mut(|node| {
        if let Node::Element(paragraph) = node
            && paragraph.local() == "p"
        {
            let Some(line) = remaining.next() else {
                return false;
            };
            replace_title_paragraph(paragraph, line, &mut remaining);
        }
        true
    });
    if let Some(last) = last {
        let index = rich
            .children
            .iter()
            .rposition(|node| matches!(node, Node::Element(e) if e.local() == "p"))
            .unwrap()
            + 1;
        rich.children.splice(
            index..index,
            remaining.map(|line| {
                let mut paragraph = last.clone();
                replace_title_line(&mut paragraph, line);
                Node::Element(paragraph)
            }),
        );
    }
    true
}

fn replace_title_paragraph<'a>(
    paragraph: &mut Element,
    first: &'a str,
    remaining: &mut impl Iterator<Item = &'a str>,
) {
    if paragraph.child("br").is_none() {
        replace_title_line(paragraph, first);
        return;
    }
    let mut segment = paragraph.new_child("p");
    let mut line = Some(first);
    for node in std::mem::take(&mut paragraph.children) {
        match &node {
            Node::Element(e) if e.local() == "br" => {
                if let Some(text) = line {
                    replace_title_line(&mut segment, text);
                    paragraph.children.append(&mut segment.children);
                }
                line = remaining.next();
                if line.is_some() {
                    paragraph.children.push(node);
                }
            }
            _ if line.is_some() => segment.children.push(node),
            Node::Element(e) if e.local() == "endParaRPr" => paragraph.children.push(node),
            _ => {}
        }
    }
    if let Some(text) = line {
        replace_title_line(&mut segment, text);
        paragraph.children.append(&mut segment.children);
    }
}

fn replace_title_line(paragraph: &mut Element, line: &str) {
    use unicode_segmentation::UnicodeSegmentation;

    let line = line.trim_end_matches('\r');
    let boundaries = line
        .grapheme_indices(true)
        .map(|(index, _)| index)
        .chain(std::iter::once(line.len()))
        .collect::<Vec<_>>();
    let mut templates = paragraph
        .elements()
        .filter(|e| e.local() == "r" && e.child("t").is_some_and(|t| !t.text().is_empty()))
        .cloned()
        .collect::<Vec<_>>();
    if templates.is_empty() {
        templates.push(
            paragraph
                .child("r")
                .cloned()
                .unwrap_or_else(|| paragraph.new_child("r")),
        );
    }
    let run_count = templates.len();
    let mut replacements = Vec::new();
    let mut start = 0;
    for (index, mut run) in templates.into_iter().enumerate() {
        let count = run
            .child("t")
            .map_or(0, |text| text.text().graphemes(true).count());
        let end = if index + 1 == run_count {
            boundaries.len() - 1
        } else {
            (start + count).min(boundaries.len() - 1)
        };
        let segment = &line[boundaries[start]..boundaries[end]];
        if !segment.is_empty() || index == 0 {
            if let Some(text) = run.child_mut("t") {
                text.children = vec![Node::Text(segment.into())];
            } else {
                run.push(run.value_child("t", segment));
            }
            replacements.push(Node::Element(run));
        }
        start = end;
    }
    let start = paragraph
        .children
        .iter()
        .position(
            |node| matches!(node, Node::Element(e) if matches!(e.local(), "r" | "endParaRPr")),
        )
        .unwrap_or(paragraph.children.len());
    paragraph.remove("r");
    paragraph.children.splice(start..start, replacements);
}

fn write_new_title_runs(title: &mut Element, text: &str, runs: &[PieLabelRun]) -> bool {
    if title.child_ns("tx", C).is_some() {
        return false;
    }
    let Some(tx) = new_chart_rich_text(title, text, runs) else {
        return false;
    };
    title.children.insert(0, Node::Element(tx));
    true
}

fn new_chart_rich_text(parent: &Element, text: &str, runs: &[PieLabelRun]) -> Option<Element> {
    let mut end = 0;
    if runs.is_empty()
        || runs.iter().any(|run| {
            let invalid = run.range.start < end
                || text.get(run.range.clone()).is_none_or(str::is_empty);
            end = run.range.end;
            invalid
        })
    {
        return None;
    }

    let mut tx = parent.new_child("tx");
    let mut rich = tx.new_child("rich");
    let prefix = rich.ensure_namespace("a", A);
    let drawing_name = |name: &str| format!("{prefix}:{name}");
    rich.push(Element::new(&drawing_name("bodyPr")));
    rich.push(Element::new(&drawing_name("lstStyle")));
    let mut start = 0;
    for raw in text.split('\n') {
        let line_end = start + raw.trim_end_matches('\r').len();
        let mut paragraph = Element::new(&drawing_name("p"));
        let mut push = |segment: &str, style: Option<&PieLabelRunStyle>| {
            if segment.is_empty() {
                return;
            }
            let mut run = Element::new(&drawing_name("r"));
            if let Some(style) = style {
                let mut props = Element::new(&drawing_name("rPr"));
                for (name, value) in [
                    ("sz", style.size_hundredths.map(|v| v.to_string())),
                    ("b", style.bold.map(|v| u8::from(v).to_string())),
                    ("i", style.italic.map(|v| u8::from(v).to_string())),
                    ("lang", style.text_language.clone()),
                ] {
                    if let Some(value) = value {
                        props.set(name, &value);
                    }
                }
                if let Some([r, g, b]) = style.color {
                    let mut fill = Element::new(&drawing_name("solidFill"));
                    fill.push(Element::new(&drawing_name("srgbClr")).with("val", &format!("{r:02X}{g:02X}{b:02X}")));
                    props.push(fill);
                }
                for (tag, family) in [("latin", &style.font), ("ea", &style.east_asian_font)] {
                    if let Some(family) = family {
                        props.push(Element::new(&drawing_name(tag)).with("typeface", family));
                    }
                }
                run.push(props);
            }
            run.push(Element::value(&drawing_name("t"), segment));
            paragraph.push(run);
        };
        let mut cursor = start;
        for run in runs.iter().filter(|run| run.range.start < line_end && run.range.end > start) {
            let from = run.range.start.max(start);
            let to = run.range.end.min(line_end);
            push(&text[cursor..from], None);
            push(&text[from..to], Some(&run.style));
            cursor = to;
        }
        push(&text[cursor..line_end], None);
        rich.push(paragraph);
        start += raw.len() + 1;
    }
    tx.push(rich);
    Some(tx)
}

fn replace_title_runs(title: &mut Element, text: &str, runs: &[PieLabelRun]) -> bool {
    if runs.len() < 2 || text.contains(['\r', '\n']) {
        return false;
    }
    let Some(rich) = title.child_mut("tx").and_then(|tx| tx.child_mut("rich")) else {
        return false;
    };
    if rich
        .elements()
        .filter(|element| element.local() == "p")
        .count()
        != 1
    {
        return false;
    }
    let Some(paragraph) = rich.child_mut("p") else {
        return false;
    };
    let templates: Vec<_> = paragraph
        .elements()
        .filter(|element| {
            element.local() == "r" && element.child("t").is_some_and(|t| !t.text().is_empty())
        })
        .cloned()
        .collect();
    if templates.len() < runs.len()
        || paragraph
            .elements()
            .any(|e| matches!(e.local(), "fld" | "br"))
    {
        return false;
    }
    let mut end = 0;
    let mut replacements = Vec::with_capacity(runs.len());
    for (run, mut template) in runs.iter().zip(templates) {
        let Some(segment) = text
            .get(run.range.clone())
            .filter(|segment| !segment.is_empty())
        else {
            return false;
        };
        if run.range.start != end {
            return false;
        }
        end = run.range.end;
        template.child_mut("t").unwrap().children = vec![Node::Text(segment.into())];
        replacements.push(Node::Element(template));
    }
    if end != text.len() {
        return false;
    }
    let start = paragraph
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(e) if e.local() == "r"))
        .unwrap();
    paragraph.remove("r");
    paragraph.children.splice(start..start, replacements);
    true
}
fn update_range(group: &mut Element, sheet: &Sheet, value: &str) -> Result<()> {
    let series = group.child_mut("ser").ok_or("編集する系列がありません")?;
    update_series_range(series, sheet, value)
}
#[allow(clippy::too_many_arguments)]
fn update_line_overlay(
    xml: &mut Element,
    group_name: &str,
    name: &str,
    style: Option<&ChartGridline>,
    reset: bool,
    color_edited: bool,
    width_edited: bool,
    dash_edited: bool,
) -> Result<()> {
    let group = xml
        .child_mut("chart")
        .and_then(|chart| chart.child_mut("plotArea"))
        .and_then(|plot| plot.child_mut(group_name))
        .ok_or("補助線のグラフ系列がありません")?;
    let Some(style) = style else {
        group.remove(name);
        return Ok(());
    };
    // Enabling after a local deletion must not reuse the deleted source style.
    if reset {
        group.remove(name);
    }
    if let Some(lines) = group.child_mut(name) {
        if !color_edited && !width_edited && !dash_edited {
            return Ok(());
        }
        if lines.child("spPr").is_none() {
            let properties = lines.new_child("spPr");
            lines.children.insert(0, Node::Element(properties));
        }
        let properties = lines.child_mut("spPr").unwrap();
        if properties.child("ln").is_none() {
            let at = properties.children.iter().position(|node| {
                matches!(node, Node::Element(e) if matches!(e.local(), "effectLst" | "effectDag" | "scene3d" | "sp3d" | "extLst"))
            }).unwrap_or(properties.children.len());
            properties
                .children
                .insert(at, Node::Element(new_drawingml_line()));
        }
        let stroke = properties.child_mut("ln").unwrap();
        if color_edited {
            replace_paint(stroke, style.color, false);
        }
        update_line_outline(stroke, &style.outline, width_edited, dash_edited);
        return Ok(());
    }
    let mut lines = group.new_child(name);
    if style.color.is_some() || style.outline != ChartMarkerOutline::default() {
        let mut properties = lines.new_child("spPr");
        let mut stroke = new_drawingml_line();
        if let Some(width) = style.outline.width_emu {
            stroke.set("w", &width.to_string());
        }
        if let Some(color) = style.color {
            stroke.push(marker_paint(color));
        }
        if let Some(dash) = marker_dash_element(&style.outline) {
            stroke.push(dash);
        }
        properties.push(stroke);
        lines.push(properties);
    }
    let index = group.children.iter().position(|node| {
        matches!(node, Node::Element(e) if matches!(e.local(), "upDownBars" | "marker" | "smooth" | "axId" | "extLst") || name == "dropLines" && e.local() == "hiLowLines")
    }).unwrap_or(group.children.len());
    group.children.insert(index, Node::Element(lines));
    Ok(())
}

fn new_drawingml_line() -> Element {
    Element::new("a:ln").with(
        "xmlns:a",
        "http://schemas.openxmlformats.org/drawingml/2006/main",
    )
}

fn update_up_down_bars(xml: &mut Element, chart: &Chart) -> Result<()> {
    let group = xml
        .child_mut("chart")
        .and_then(|chart| chart.child_mut("plotArea"))
        .and_then(|plot| plot.child_mut("lineChart"))
        .ok_or("上下バーには折れ線グラフが必要です")?;
    if chart.edits.up_down_bars || chart.up_down_bars.is_none() {
        group.remove("upDownBars");
    }
    let Some(style) = &chart.up_down_bars else {
        return Ok(());
    };
    if let Some(bars) = group.child_mut("upDownBars") {
        if chart.edits.up_down_gap {
            let width = style.gap_width.to_string();
            if let Some(gap) = bars.child_mut("gapWidth") {
                let value = if gap.attr("val").is_some_and(|value| value.ends_with('%')) {
                    format!("{width}%")
                } else {
                    width
                };
                gap.set("val", &value);
            } else {
                let gap = bars.new_child("gapWidth").with("val", &width);
                bars.children.insert(0, Node::Element(gap));
            }
        }
        for (index, (name, style)) in [("upBars", &style.up), ("downBars", &style.down)]
            .into_iter()
            .enumerate()
        {
            let fill = chart.edits.up_down_fill[index];
            let width = chart.edits.up_down_width[index];
            let color = chart.edits.up_down_line_color[index];
            let dash = chart.edits.up_down_dash[index];
            if fill || width || color || dash {
                update_up_down_bar_style(bars, name, style, fill, width, color, dash);
            }
        }
        return Ok(());
    }
    let mut bars = group.new_child("upDownBars");
    bars.push(
        bars.new_child("gapWidth")
            .with("val", &style.gap_width.to_string()),
    );
    for (name, style) in [("upBars", &style.up), ("downBars", &style.down)] {
        let mut bar = bars.new_child(name);
        if style.fill.is_some() || style.line.is_some() {
            let mut properties = bar.new_child("spPr");
            if let Some(fill) = style.fill {
                properties.push(marker_paint(fill));
            }
            if let Some(line) = &style.line {
                let mut stroke = new_drawingml_line();
                if let Some(color) = line.color {
                    stroke.push(marker_paint(color));
                }
                update_line_outline(&mut stroke, &line.outline, true, true);
                properties.push(stroke);
            }
            bar.push(properties);
        }
        bars.push(bar);
    }
    let index = group.children.iter().position(|node| {
        matches!(node, Node::Element(e) if matches!(e.local(), "marker" | "smooth" | "axId" | "extLst"))
    }).unwrap_or(group.children.len());
    group.children.insert(index, Node::Element(bars));
    Ok(())
}

fn update_up_down_bar_style(
    bars: &mut Element,
    name: &str,
    style: &ChartUpDownBar,
    fill_edited: bool,
    width_edited: bool,
    color_edited: bool,
    dash_edited: bool,
) {
    let width = style.line.as_ref().and_then(|line| line.outline.width_emu);
    let color = style.line.as_ref().and_then(|line| line.color);
    let needs_line = width_edited && width.is_some()
        || color_edited && color.is_some()
        || dash_edited && style.line.is_some();
    let needs_properties = fill_edited && style.fill.is_some() || needs_line;
    if bars.child(name).is_none() {
        if !needs_properties {
            return;
        }
        let at = bars.children.iter().position(|node| {
            matches!(node, Node::Element(e) if e.local() == "extLst" || name == "upBars" && e.local() == "downBars")
        }).unwrap_or(bars.children.len());
        let bar = bars.new_child(name);
        bars.children.insert(at, Node::Element(bar));
    }
    let bar = bars.child_mut(name).unwrap();
    if bar.child("spPr").is_none() {
        if !needs_properties {
            return;
        }
        let properties = bar.new_child("spPr");
        bar.children.insert(0, Node::Element(properties));
    }
    let properties = bar.child_mut("spPr").unwrap();
    if fill_edited {
        replace_paint(properties, style.fill, true);
    }
    if width_edited || color_edited || dash_edited {
        if properties.child("ln").is_none() && needs_line {
            let at = properties.children.iter().position(|node| {
                matches!(node, Node::Element(e) if matches!(e.local(), "effectLst" | "effectDag" | "scene3d" | "sp3d" | "extLst"))
            }).unwrap_or(properties.children.len());
            properties
                .children
                .insert(at, Node::Element(new_drawingml_line()));
        }
        if let Some(line) = properties.child_mut("ln") {
            if color_edited {
                replace_paint(line, color, false);
            }
            if let Some(style) = &style.line {
                update_line_outline(line, &style.outline, width_edited, dash_edited);
            }
        }
    }
}

fn up_down_bars_changed(edits: &ChartEdits) -> bool {
    edits.up_down_bars
        || edits.up_down_gap
        || edits.up_down_fill.contains(&true)
        || edits.up_down_width.contains(&true)
        || edits.up_down_line_color.contains(&true)
        || edits.up_down_dash.contains(&true)
}

fn line_overlay_changed(edits: &ChartEdits, drop: bool) -> bool {
    if drop {
        edits.drop_lines || edits.drop_line_color || edits.drop_line_width || edits.drop_line_dash
    } else {
        edits.high_low_lines || edits.high_low_color || edits.high_low_width || edits.high_low_dash
    }
}

fn update_chart_line_overlays(xml: &mut Element, chart: &Chart, rebound: bool) -> Result<bool> {
    let mut changed = false;
    if line_overlay_changed(&chart.edits, false) || rebound && chart.high_low_lines.is_some() {
        update_line_overlay(
            xml,
            "lineChart",
            "hiLowLines",
            chart.high_low_lines.as_ref(),
            chart.edits.high_low_lines,
            chart.edits.high_low_color,
            chart.edits.high_low_width,
            chart.edits.high_low_dash,
        )?;
        changed = true;
    }
    if line_overlay_changed(&chart.edits, true) || rebound && chart.drop_lines.is_some() {
        update_line_overlay(
            xml,
            if chart.kind == "面" {
                "areaChart"
            } else {
                "lineChart"
            },
            "dropLines",
            chart.drop_lines.as_ref(),
            chart.edits.drop_lines,
            chart.edits.drop_line_color,
            chart.edits.drop_line_width,
            chart.edits.drop_line_dash,
        )?;
        changed = true;
    }
    Ok(changed)
}

fn update_chart_grouping(xml: &mut Element, chart: &Chart, rebound: bool) -> Result<bool> {
    let mut changed = false;
    if chart.edits.grouping || rebound {
        update_grouping(xml, chart)?;
        changed = true;
    }
    if chart.edits.bar_vary_colors || rebound && chart.bar_vary_colors {
        update_bar_vary_colors(xml, chart)?;
        changed = true;
    }
    if chart.edits.bar_layout || chart.edits.grouping || rebound {
        update_bar_layout(xml, chart, chart.edits.bar_layout || rebound)?;
        changed = true;
    }
    Ok(changed)
}

fn update_grouping(xml: &mut Element, chart: &Chart) -> Result<()> {
    let (group_name, value) = match (chart.kind.as_str(), chart.grouping) {
        ("折れ線", BarGrouping::Clustered) => ("lineChart", "standard"),
        ("折れ線", grouping) => ("lineChart", grouping.xml()),
        ("面", BarGrouping::Clustered) => ("areaChart", "standard"),
        ("面", grouping) => ("areaChart", grouping.xml()),
        ("棒" | "横棒", grouping) => ("barChart", grouping.xml()),
        _ => return Ok(()),
    };
    let group = xml
        .child_mut("chart")
        .and_then(|c| c.child_mut("plotArea"))
        .and_then(|p| p.child_mut(group_name))
        .ok_or("グラフの系列がありません")?;
    if let Some(old) = group.child_mut("grouping") {
        old.set("val", value);
    } else {
        let index = group
            .children
            .iter()
            .position(|n| matches!(n, Node::Element(e) if e.local() != "barDir"))
            .unwrap_or(group.children.len());
        group.children.insert(
            index,
            Node::Element(Element::new(&qualified(group, "grouping")).with("val", value)),
        );
    }
    Ok(())
}
fn update_bar_vary_colors(xml: &mut Element, chart: &Chart) -> Result<()> {
    let group = xml
        .child_mut("chart")
        .and_then(|chart| chart.child_mut("plotArea"))
        .and_then(|plot| plot.child_mut("barChart"))
        .ok_or("棒グラフの系列がありません")?;
    let value = if chart.bar_vary_colors { "1" } else { "0" };
    if let Some(node) = group.child_mut("varyColors") {
        node.set("val", value);
    } else {
        let at = group.children.iter().position(|node| {
            matches!(node, Node::Element(e) if !matches!(e.local(), "barDir" | "grouping"))
        }).unwrap_or(group.children.len());
        group.children.insert(
            at,
            Node::Element(group.new_child("varyColors").with("val", value)),
        );
    }
    Ok(())
}

fn update_bar_layout(xml: &mut Element, chart: &Chart, include_gap: bool) -> Result<()> {
    if !matches!(chart.kind.as_str(), "棒" | "横棒") {
        return Ok(());
    }
    chart.bar_layout.validate()?;
    let group = xml
        .child_mut("chart")
        .and_then(|c| c.child_mut("plotArea"))
        .and_then(|p| p.child_mut("barChart"))
        .ok_or("棒グラフがありません")?;
    for (name, value) in [
        ("gapWidth", chart.bar_layout.gap_width.to_string()),
        ("overlap", chart.bar_overlap().to_string()),
    ] {
        if name == "gapWidth" && !include_gap {
            continue;
        }
        if let Some(old) = group.child_mut(name) {
            old.set("val", &value);
        } else {
            let pos=group.children.iter().position(|n|matches!(n,Node::Element(e) if matches!(e.local(),"serLines"|"axId"|"extLst") || (name=="gapWidth" && e.local()=="overlap"))).unwrap_or(group.children.len());
            group.children.insert(
                pos,
                Node::Element(Element::new(&qualified(group, name)).with("val", &value)),
            );
        }
    }
    Ok(())
}
fn update_series_range(series: &mut Element, sheet: &Sheet, value: &str) -> Result<()> {
    let (a, b, z, d) = range(value).ok_or("グラフ範囲が不正です")?;
    if z - a >= 10000 {
        return Err("グラフは10000行以内です".into());
    }
    replace_series_references(
        series,
        [
            scatter_reference_formula(sheet, (a, b, z, b)),
            scatter_reference_formula(sheet, (a, d, z, d)),
        ],
    );
    Ok(())
}

fn has_error_chart_formula(node: &Element) -> bool {
    (node.namespace_uri() == Some(C) && node.local() == "f" && broken_chart_reference(&node.text()))
        || node.elements().any(has_error_chart_formula)
}

fn additional_source_location(chart: &Chart, plot: &Element, id: u32) -> Result<(usize, usize)> {
    if chart
        .shared_axis_series
        .iter()
        .filter(|member| member.source_id == Some(id))
        .count()
        != 1
    {
        return Err("編集する追加系列を一意に特定できません".into());
    }
    let mut locations = plot
        .elements()
        .enumerate()
        .filter(|(_, group)| group.namespace_uri() == Some(C))
        .flat_map(|(group_index, group)| {
            group
                .elements()
                .filter(|node| node.namespace_uri() == Some(C) && node.local() == "ser")
                .enumerate()
                .filter(move |(_, member)| chart_series_id(member) == Some(id))
                .map(move |(index, _)| (group_index, index))
        });
    let location = locations.next().ok_or("追加系列の元データがありません")?;
    if locations.next().is_some() {
        return Err("系列の識別子が重複しています".into());
    }
    let group = plot.elements().nth(location.0).unwrap();
    if primary_chart_group(plot).is_some_and(|primary| std::ptr::eq(primary, group))
        || !matches!(group.local(), "barChart" | "lineChart" | "areaChart")
    {
        return Err("この追加系列の参照編集には対応していません".into());
    }
    Ok(location)
}

pub(crate) fn additional_chart_series_references(
    chart: &Chart,
    id: u32,
) -> Result<([String; 2], bool)> {
    let xml = super::xml::parse(
        chart
            .source_xml
            .as_deref()
            .ok_or("グラフの元データがありません")?,
    )?;
    let plot = xml
        .child_ns("chart", C)
        .and_then(|root| root.child_ns("plotArea", C))
        .ok_or("グラフ領域がありません")?;
    let (group, index) = additional_source_location(chart, plot, id)?;
    let member = plot
        .elements()
        .nth(group)
        .unwrap()
        .elements()
        .filter(|node| node.namespace_uri() == Some(C) && node.local() == "ser")
        .nth(index)
        .unwrap();
    let formula = |field| {
        member
            .child_ns(field, C)
            .and_then(|data| {
                data.elements().find(|node| {
                    node.namespace_uri() == Some(C)
                        && matches!(node.local(), "numRef" | "strRef" | "multiLvlStrRef")
                })
            })
            .and_then(|reference| reference.child_ns("f", C))
            .map_or_else(String::new, Element::text)
    };
    let hierarchical = member
        .child_ns("cat", C)
        .and_then(|data| data.child_ns("multiLvlStrRef", C))
        .is_some();
    Ok(([formula("cat"), formula("val")], hierarchical))
}

pub(crate) fn edit_additional_chart_series_references(
    doc: &Document,
    sheet: usize,
    selection: (usize, bool),
    id: u32,
    ranges: &[String; 2],
) -> Result<Document> {
    let staged = super::materialize_sheet_edit(doc)?;
    let Content::Sheets(sheets) = &staged.content else {
        return Err("シートがありません".into());
    };
    let chart = sheets
        .get(sheet)
        .and_then(|sheet| sheet.chart_for_print(selection))
        .ok_or("グラフがありません")?;
    let part = chart
        .source_part
        .as_deref()
        .ok_or("グラフの参照元がありません")?;
    if !chart_part_is_unique(sheets, part) {
        return Err("共有されたグラフの参照は編集できません".into());
    }
    let mut package = staged
        .package
        .as_deref()
        .ok_or("グラフの参照元パッケージがありません")?
        .clone();
    let mut xml = package.get(part)?;
    let plot = xml
        .child_ns("chart", C)
        .and_then(|root| root.child_ns("plotArea", C))
        .ok_or("グラフ領域がありません")?;
    let (group, index) = additional_source_location(chart, plot, id)?;
    let plot = xml
        .child_ns_mut("chart", C)
        .unwrap()
        .child_ns_mut("plotArea", C)
        .unwrap();
    let member = plot
        .elements_mut()
        .nth(group)
        .unwrap()
        .elements_mut()
        .filter(|node| node.namespace_uri() == Some(C) && node.local() == "ser")
        .nth(index)
        .unwrap();
    for field in ["cat", "val"] {
        if let Some(data) = member.child_ns(field, C) {
            for reference in data
                .elements()
                .filter(|node| node.namespace_uri() == Some(C))
            {
                if reference
                    .child_ns("f", C)
                    .is_some_and(|formula| formula.elements().next().is_some())
                {
                    return Err("参照式内の未知要素を保持するため編集を中止しました".into());
                }
            }
        }
    }
    if member
        .child_ns("cat", C)
        .and_then(|data| data.child_ns("multiLvlStrRef", C))
        .is_some()
    {
        update_independent_series_references(member, ranges)?;
    } else {
        replace_series_references(member, ranges.clone());
    }
    package.put(part, &xml);
    let mut next = super::reload_sheet_edit(&staged, package)?;
    let Content::Sheets(sheets) = &next.content else {
        return Err("変更後のシートがありません".into());
    };
    let chart = sheets
        .get(sheet)
        .and_then(|sheet| sheet.chart_for_print(selection))
        .ok_or("変更後のグラフがありません")?;
    additional_chart_series_references(chart, id)?;
    next.dirty = true;
    Ok(next)
}

/// Combination charts store series in separate type groups. Matrix columns
/// follow global c:order rather than the order of those XML groups.
fn combination_data_members(plot: &Element) -> Result<Option<Vec<(usize, usize, u32)>>> {
    let groups: Vec<_> = plot
        .elements()
        .enumerate()
        .filter(|(_, group)| group.namespace_uri() == Some(C) && group.local().ends_with("Chart"))
        .collect();
    if groups.len() < 2 {
        return Ok(None);
    }
    let mut members = Vec::new();
    let mut ids = BTreeSet::new();
    let mut orders = BTreeSet::new();
    for (group_index, group) in groups {
        if !matches!(group.local(), "barChart" | "lineChart" | "areaChart")
            || (group.local() == "barChart"
                && group
                    .child_ns("barDir", C)
                    .and_then(|node| node.attr("val"))
                    != Some("col"))
        {
            return Err("この複合グラフの全体範囲指定は未対応です".into());
        }
        for (index, member) in group
            .elements()
            .filter(|member| member.namespace_uri() == Some(C) && member.local() == "ser")
            .enumerate()
        {
            let id = chart_series_id(member).ok_or("系列の識別子がありません")?;
            let order = member
                .child_ns("order", C)
                .and_then(|node| node.attr("val"))
                .and_then(|value| value.trim().parse::<u32>().ok())
                .ok_or("系列の順序がありません")?;
            if members.len() >= 64 || !ids.insert(id) || !orders.insert(order) {
                return Err("系列の識別子または順序が重複しているため編集できません".into());
            }
            members.push((group_index, index, order));
        }
    }
    members.sort_by_key(|member| member.2);
    if members.is_empty() {
        return Err("元の系列がありません".into());
    }
    Ok(Some(members))
}

pub(crate) fn combination_data_references(chart: &Chart) -> Result<Option<Vec<[String; 2]>>> {
    let Some(source) = &chart.source_xml else {
        return Ok(None);
    };
    let xml = super::xml::parse(source)?;
    let plot = xml
        .child_ns("chart", C)
        .and_then(|chart| chart.child_ns("plotArea", C))
        .ok_or("グラフ領域がありません")?;
    let Some(members) = combination_data_members(plot)? else {
        return Ok(None);
    };
    if members.len() != chart.series.len() + chart.shared_axis_series.len() {
        return Err("読み込めない系列を保持するため編集を中止しました".into());
    }
    let mut result = Vec::new();
    for (group, index, _) in members {
        let member = plot
            .elements()
            .nth(group)
            .unwrap()
            .elements()
            .filter(|node| node.namespace_uri() == Some(C) && node.local() == "ser")
            .nth(index)
            .unwrap();
        let mut references = Vec::new();
        for field in ["cat", "val"] {
            let data = member
                .child_ns(field, C)
                .ok_or("系列の参照元がありません")?;
            if data.child_ns("multiLvlStrRef", C).is_some() {
                return Err("階層項目の全体範囲指定は未対応です".into());
            }
            let reference = data
                .elements()
                .find(|node| {
                    node.namespace_uri() == Some(C) && matches!(node.local(), "numRef" | "strRef")
                })
                .ok_or("系列の参照元がありません")?;
            let formula = reference
                .child_ns("f", C)
                .ok_or("系列の参照式がありません")?;
            if formula.elements().next().is_some() {
                return Err("参照式内の未知要素を保持するため編集を中止しました".into());
            }
            references.push(formula.text());
        }
        result.push([references.remove(0), references.remove(0)]);
    }
    Ok(Some(result))
}

pub(crate) fn edit_combination_data_columns(
    chart: &Chart,
    sheet: &Sheet,
    columns: &[String],
) -> Result<Option<Vec<u8>>> {
    let Some(references) = combination_data_references(chart)? else {
        return Ok(None);
    };
    if !(2..=65).contains(&columns.len()) {
        return Err("項目列一つと値列1〜64個を含む範囲を指定してください".into());
    }
    let mut xml = super::xml::parse(chart.source_xml.as_deref().unwrap())?;
    let plot = xml
        .child_ns_mut("chart", C)
        .unwrap()
        .child_ns_mut("plotArea", C)
        .unwrap();
    let members = combination_data_members(plot)?.unwrap();
    let primary = primary_chart_group(plot).unwrap();
    let primary_index = plot
        .elements()
        .position(|group| std::ptr::eq(group, primary))
        .unwrap();
    let count = columns.len() - 1;
    let resized = count != references.len();
    let mut used = BTreeSet::new();
    let mut active = BTreeSet::new();
    let mut replacements: BTreeMap<usize, Vec<Node>> = BTreeMap::new();
    for (column, &(group, index, _)) in members.iter().enumerate() {
        let member = plot
            .elements()
            .nth(group)
            .unwrap()
            .elements()
            .filter(|node| node.namespace_uri() == Some(C) && node.local() == "ser")
            .nth(index)
            .unwrap();
        let id = chart_series_id(member).unwrap();
        used.insert(id);
        if column < count {
            let mut member = member.clone();
            let line = plot.elements().nth(group).unwrap().local() == "lineChart";
            let paint = member
                .child("spPr")
                .and_then(|paint| if line { paint.child("ln") } else { Some(paint) });
            let explicit_paint = paint.is_some_and(|paint| {
                [
                    "noFill",
                    "solidFill",
                    "gradFill",
                    "blipFill",
                    "pattFill",
                    "grpFill",
                ]
                .into_iter()
                .any(|name| paint.child(name).is_some())
            });
            if !explicit_paint {
                // The model's automatic palette depends on the number of
                // primary series. Keep an existing series' displayed color
                // when adding primary series ahead of another plot group.
                let meta = if group == primary_index {
                    chart.series.get(index)
                } else {
                    chart
                        .shared_axis_series
                        .iter()
                        .find(|series| series.plot_group == group && series.source_id == Some(id))
                        .map(|series| &series.series)
                }
                .ok_or("元系列の書式を保持できないため編集を中止しました")?;
                update_series_details(
                    &mut member,
                    sheet,
                    meta,
                    line,
                    ChartSeriesEdits {
                        color: true,
                        ..Default::default()
                    },
                )?;
            }
            if resized {
                member
                    .child_ns_mut("order", C)
                    .unwrap()
                    .set("val", &column.to_string());
            }
            replace_series_references(
                &mut member,
                [columns[0].clone(), columns[column + 1].clone()],
            );
            active.insert(id);
            replacements
                .entry(group)
                .or_default()
                .push(Node::Element(member));
        }
    }
    // New series belong to the primary type/axis. Generate a fresh series so
    // point formats, names, labels and trendlines from another series are not
    // accidentally copied. Reserve IDs across every original plot group.
    for column in references.len()..count {
        let id = (0..=u32::MAX)
            .find(|id| !used.contains(id))
            .ok_or("系列の識別子が不足しています")?;
        used.insert(id);
        active.insert(id);
        let [r, g, b] = CHART_COLORS[column % CHART_COLORS.len()];
        let mut generated = Chart::new("", chart.kind.clone(), "A1:B1");
        generated.series.push(ChartSeries {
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
            point_fills: Default::default(),
            point_gradients: Default::default(),
            point_outlines: Default::default(),
            negative_fill: None,
            name_cell: None,
            name: format!("系列{}", column + 1),
            range: Some("A1:B1".into()),
            color: [r, g, b, 255],
        });
        let mut scratch = primary.clone();
        rebuild_series(&mut scratch, sheet, &generated, &[None], None)?;
        let mut member = scratch.child_ns("ser", C).unwrap().clone();
        member
            .child_ns_mut("idx", C)
            .unwrap()
            .set("val", &id.to_string());
        member
            .child_ns_mut("order", C)
            .unwrap()
            .set("val", &column.to_string());
        replace_series_references(
            &mut member,
            [columns[0].clone(), columns[column + 1].clone()],
        );
        replacements
            .entry(primary_index)
            .or_default()
            .push(Node::Element(member));
    }
    for (group_index, group) in plot
        .elements_mut()
        .enumerate()
        .filter(|(_, group)| group.namespace_uri() == Some(C) && group.local().ends_with("Chart"))
    {
        // Empty groups and their axes remain valid configuration: later
        // expansion can reuse the primary type even when it has no series.
        let position = group
            .children
            .iter()
            .position(|node| {
                matches!(node,
            Node::Element(node) if node.namespace_uri() == Some(C)
                && !matches!(node.local(), "barDir" | "grouping" | "varyColors"))
            })
            .unwrap_or(group.children.len());
        group.remove_ns("ser", C);
        group.children.splice(
            position..position,
            replacements.remove(&group_index).unwrap_or_default(),
        );
    }
    if resized {
        prune_chart_legend_entries(&mut xml, &active);
    }
    Ok(Some(xml.bytes()))
}

pub(crate) fn edit_chart_series_references(
    chart: &Chart,
    index: usize,
    ranges: &[String; 2],
) -> Result<Vec<u8>> {
    let mut xml = super::xml::parse(
        chart
            .source_xml
            .as_deref()
            .ok_or("グラフの元データがありません")?,
    )?;
    let plot = xml
        .child_ns_mut("chart", C)
        .and_then(|chart| chart.child_ns_mut("plotArea", C))
        .ok_or("グラフ領域がありません")?;
    let group_index = {
        let primary = primary_chart_group(plot).ok_or("グラフ系列がありません")?;
        plot.elements()
            .position(|group| std::ptr::eq(group, primary))
            .unwrap()
    };
    let series = plot
        .elements_mut()
        .nth(group_index)
        .unwrap()
        .elements_mut()
        .filter(|node| node.local() == "ser" && node.namespace_uri() == Some(C))
        .nth(index)
        .ok_or("編集する系列がありません")?;
    for field in ["cat", "val"] {
        if let Some(data) = series.child_ns(field, C) {
            for reference in data
                .elements()
                .filter(|node| node.namespace_uri() == Some(C))
            {
                if let Some(formula) = reference.child_ns("f", C)
                    && formula.elements().next().is_some()
                {
                    return Err("参照式内の未知要素を保持するため編集を中止しました".into());
                }
            }
        }
    }
    replace_series_references(series, ranges.clone());
    Ok(xml.bytes())
}

fn replace_series_references(series: &mut Element, ranges: [String; 2]) {
    for (name, formula) in ["cat", "val"].into_iter().zip(ranges) {
        if series.child_ns(name, C).is_none() {
            let e = series.new_child(name);
            let index=series.children.iter().position(|n|matches!(n,Node::Element(e)if matches!(e.local(),"cat"|"val"|"smooth"|"extLst") && (name=="cat" || e.local()!="cat"))).unwrap_or(series.children.len());
            series.children.insert(index, Node::Element(e));
        }
        let source = series.child_ns_mut(name, C).unwrap();
        let typ = if name == "val" || source.child_ns("numRef", C).is_some() {
            "numRef"
        } else {
            "strRef"
        };
        let mut reference = source
            .child_ns(typ, C)
            .cloned()
            .unwrap_or_else(|| source.new_child(typ));
        if let Some(f) = reference.child_ns_mut("f", C) {
            f.children.retain(|node| !matches!(node, Node::Text(_)));
            f.children.push(Node::Text(formula));
        } else {
            let mut f = reference.new_child("f");
            f.children.push(Node::Text(formula));
            reference.children.insert(0, Node::Element(f));
        }
        for choice in ["numRef", "strRef", "numLit", "strLit", "multiLvlStrRef"] {
            source.remove_ns(choice, C);
        }
        source.children.insert(0, Node::Element(reference));
    }
}

pub(crate) fn can_use_automatic_categories(chart: &Chart, index: usize) -> bool {
    if chart.category_labels.date_axis {
        return false;
    }
    let Some(bytes) = chart.source_xml.as_deref() else {
        return chart
            .series
            .get(index)
            .is_some_and(|series| series.range.is_some());
    };
    let original = chart
        .edits
        .series_order
        .as_ref()
        .and_then(|order| order.get(index))
        .copied()
        .flatten()
        .unwrap_or(index);
    super::xml::parse(bytes)
        .ok()
        .and_then(|xml| {
            let group = primary_chart_group(xml.child_ns("chart", C)?.child_ns("plotArea", C)?)?;
            let series = group
                .elements()
                .filter(|node| node.local() == "ser" && node.namespace_uri() == Some(C))
                .nth(original)?;
            Some(
                series
                    .child_ns("cat", C)
                    .is_none_or(simple_category_reference),
            )
        })
        .unwrap_or(false)
}

fn simple_category_reference(category: &Element) -> bool {
    fn known(element: &Element) -> bool {
        let children: &[&str] = match element.local() {
            "cat" => &["strRef", "numRef"],
            "strRef" => &["f", "strCache"],
            "numRef" => &["f", "numCache"],
            "strCache" => &["ptCount", "pt"],
            "numCache" => &["formatCode", "ptCount", "pt"],
            "pt" => &["v"],
            _ => &[],
        };
        element.namespace_uri() == Some(C)
            && element.attrs.iter().all(|(name, _)| {
                name == "xmlns"
                    || name.starts_with("xmlns:")
                    || matches!(
                        (element.local(), name.as_str()),
                        ("pt", "idx") | ("ptCount", "val")
                    )
            })
            && element.children.iter().all(|node| match node {
                Node::Element(child) => children.contains(&child.local()) && known(child),
                Node::Text(text) => children.is_empty() || text.trim().is_empty(),
                Node::Raw(_) => false,
            })
    }
    known(category)
}

fn update_independent_series_references(series: &mut Element, ranges: &[String; 2]) -> Result<()> {
    for (kind, formula) in ["cat", "val"].into_iter().zip(ranges) {
        if kind == "cat" && formula.is_empty() {
            if series
                .child_ns(kind, C)
                .is_some_and(|category| !simple_category_reference(category))
            {
                return Err("項目の書式を保持するため自動連番に変更できません".into());
            }
            series.remove_ns(kind, C);
            continue;
        }
        if kind == "cat" && series.child_ns(kind, C).is_none() {
            let mut category = series.new_child("cat");
            let mut reference = category.new_child("strRef");
            reference.push(reference.value_child("f", formula));
            category.push(reference);
            let index = series
                .children
                .iter()
                .position(|node| {
                    matches!(node, Node::Element(element)
                    if element.local() == "val" && element.namespace_uri() == Some(C))
                })
                .ok_or("系列の値の参照元がありません")?;
            series.children.insert(index, Node::Element(category));
            continue;
        }
        let container = series
            .child_ns_mut(kind, C)
            .ok_or("系列の参照元がありません")?;
        let reference = container
            .elements_mut()
            .find(|node| {
                node.namespace_uri() == Some(C)
                    && matches!(node.local(), "numRef" | "strRef" | "multiLvlStrRef")
            })
            .ok_or("編集する系列の参照がありません")?;
        let f = reference
            .child_ns_mut("f", C)
            .ok_or("系列の参照式がありません")?;
        if f.elements().next().is_some() {
            return Err("参照式内の未知要素を保持するため編集を中止しました".into());
        }
        f.children.retain(|node| !matches!(node, Node::Text(_)));
        f.children.push(Node::Text(formula.clone()));
    }
    Ok(())
}

fn rebuild_series(
    group: &mut Element,
    sheet: &Sheet,
    chart: &Chart,
    order: &[Option<usize>],
    scatter_template: Option<usize>,
) -> Result<std::collections::BTreeSet<u32>> {
    use std::collections::BTreeSet;
    if !matches!(
        chart.kind.as_str(),
        "棒" | "横棒" | "折れ線" | "面" | "散布図" | "バブル" | "レーダー"
    ) || order.is_empty()
        || order.len() > 64
        || order.len() != chart.series.len()
    {
        return Err("系列構成が不正です（1〜64系列）".into());
    }
    if !matches!(chart.kind.as_str(), "散布図" | "バブル") {
        let sources = workbook_chart_series_sources(chart, sheet);
        if chart.series.iter().enumerate().any(|(index, series)| {
            series.range.is_none()
                && !(index == 0 && chart.edits.range)
                && sources.get(index).is_none_or(Option::is_none)
        }) {
            return Err("未対応参照の系列構成は変更できません".into());
        }
    }
    let originals = group
        .elements()
        .filter(|e| e.local() == "ser")
        .cloned()
        .collect::<Vec<_>>();
    let mut used = BTreeSet::new();
    for ser in &originals {
        let id = ser
            .child("idx")
            .and_then(|e| e.attr("val"))
            .and_then(|v| v.parse::<u32>().ok())
            .ok_or("元系列の識別子が不正です")?;
        if !used.insert(id) {
            return Err("元系列の識別子が重複しています".into());
        }
    }
    let mut seen = BTreeSet::new();
    let mut active = BTreeSet::new();
    let mut nodes = Vec::new();
    for (index, origin) in order.iter().enumerate() {
        let mut ser = if let Some(origin) = origin {
            if !seen.insert(*origin) {
                return Err("系列の元参照が重複しています".into());
            }
            originals
                .get(*origin)
                .cloned()
                .ok_or("元の系列がありません")?
        } else {
            let id = (0..=u32::MAX)
                .find(|id| !used.contains(id))
                .ok_or("系列の識別子が不足しています")?;
            used.insert(id);
            let mut ser = group.new_child("ser");
            ser.push(ser.new_child("idx").with("val", &id.to_string()));
            ser.push(ser.new_child("order").with("val", &index.to_string()));
            let meta = &chart.series[index];
            if chart.kind == "散布図" {
                let template = scatter_template
                    .and_then(|index| originals.get(index))
                    .ok_or("散布図の参照元系列がありません")?;
                if let Some(x) = template.child("xVal") {
                    ser.push(x.clone());
                }
                ser.push(
                    template
                        .child("yVal")
                        .ok_or("散布図のY範囲がありません")?
                        .clone(),
                );
            } else if chart.kind == "バブル" {
                // The caller supplies all three references before committing the XML.
            } else if meta.range.is_none()
                && let Some(template) = chart
                    .edits
                    .series
                    .get(&index)
                    .and_then(|edit| edit.source_template)
            {
                let template = originals
                    .get(template)
                    .ok_or("追加する系列の参照元がありません")?;
                if let Some(categories) = template.child("cat") {
                    ser.push(categories.clone());
                }
                ser.push(
                    template
                        .child("val")
                        .ok_or("追加する系列の値範囲がありません")?
                        .clone(),
                );
            } else {
                let data = if index == 0 {
                    &chart.range
                } else {
                    meta.range
                        .as_ref()
                        .ok_or("追加する系列の範囲がありません")?
                };
                update_series_range(&mut ser, sheet, data)?;
            }
            update_series_details(
                &mut ser,
                sheet,
                meta,
                matches!(chart.kind.as_str(), "折れ線" | "散布図")
                    || chart.kind == "レーダー" && chart.radar_style != RadarStyle::Filled,
                ChartSeriesEdits {
                    name: true,
                    range: true,
                    color: true,
                    ..Default::default()
                },
            )?;
            if matches!(chart.kind.as_str(), "折れ線" | "棒" | "横棒" | "面")
                && meta.error_bars.is_some()
            {
                write_series_error_bars(
                    &mut ser,
                    meta.error_bars.as_ref(),
                    (chart.kind == "折れ線").then_some("y"),
                    false,
                );
            }
            if chart.kind == "折れ線" {
                write_series_line_style(&mut ser, &meta.line_style);
                write_series_smoothing(&mut ser, meta.smooth);
                if let Some(marker) = &meta.marker {
                    write_marker(&mut ser, marker);
                }
                write_point_markers(&mut ser, &meta.point_markers);
            } else if chart.kind == "レーダー" {
                if chart.radar_style == RadarStyle::Filled {
                    if let Some(outline) = &meta.fill_outline {
                        write_filled_series_outline(&mut ser, outline);
                    }
                } else if meta.line_style != ChartMarkerOutline::default() {
                    write_series_line_style(&mut ser, &meta.line_style);
                }
                if let Some(marker) = &meta.marker {
                    write_marker(&mut ser, marker);
                }
                write_point_markers(&mut ser, &meta.point_markers);
            } else if matches!(chart.kind.as_str(), "面" | "棒" | "横棒")
                && let Some(outline) = &meta.fill_outline
            {
                write_filled_series_outline(&mut ser, outline);
            }
            if matches!(chart.kind.as_str(), "棒" | "横棒") {
                write_bar_points(&mut ser, bar_point_styles(meta));
                if let Some(color) = meta.negative_fill {
                    update_negative_bar_fill(&mut ser, Some(color));
                }
            }
            if matches!(
                chart.kind.as_str(),
                "折れ線" | "棒" | "横棒" | "面" | "散布図"
            ) {
                for trendline in &meta.trendlines {
                    append_series_trendline(&mut ser, trendline)?;
                }
            }
            ser
        };
        if let Some(order) = ser.child_mut("order") {
            order.set("val", &index.to_string());
        } else {
            ser.children.insert(
                1.min(ser.children.len()),
                Node::Element(
                    Element::new(&qualified(&ser, "order")).with("val", &index.to_string()),
                ),
            );
        }
        active.insert(
            ser.child("idx")
                .unwrap()
                .attr("val")
                .unwrap()
                .parse::<u32>()
                .map_err(|e| e.to_string())?,
        );
        nodes.push(Node::Element(ser));
    }
    let pos = group
        .children
        .iter()
        .position(|n| matches!(n,Node::Element(e) if e.local()=="ser"))
        .unwrap_or_else(|| {
            group
                .children
                .iter()
                .position(|n| matches!(n,Node::Element(e) if e.local()=="axId"))
                .unwrap_or(group.children.len())
        });
    group.remove("ser");
    group.children.splice(pos..pos, nodes);
    Ok(active)
}

fn write_pie_ring_ranges(
    group: &mut Element,
    sheet: &Sheet,
    chart: &Chart,
    grouped: Option<(&[Option<GroupedChartSeriesSource>], &[Sheet])>,
) -> Result<bool> {
    for &index in &chart.edits.pie_ring_ranges {
        let series = group
            .elements_mut()
            .filter(|e| e.local() == "ser")
            .nth(index)
            .ok_or("編集するドーナツ系列がありません")?;
        if let Some((sources, sheets)) = grouped {
            let source = sources
                .get(index)
                .and_then(Option::as_ref)
                .ok_or("円グラフの参照範囲がありません")?;
            let formula = |source: Option<&GroupedChartRange>| {
                let source = source.ok_or("円グラフの参照範囲がありません")?;
                let sheet = source
                    .source(sheets)
                    .ok_or("円グラフの参照元シートがありません")?;
                Ok::<_, &str>(scatter_reference_formula(sheet, source.area))
            };
            replace_series_references(
                series,
                [
                    formula(source.categories.as_ref())?,
                    formula(source.values.as_ref())?,
                ],
            );
            continue;
        }
        let source = if index == 0 {
            chart.range.as_str()
        } else {
            chart
                .pie
                .doughnut_rings
                .get(index - 1)
                .and_then(|ring| ring.range.as_deref())
                .ok_or("ドーナツ系列の範囲がありません")?
        };
        update_series_range(series, sheet, source)?;
    }
    Ok(!chart.edits.pie_ring_ranges.is_empty())
}

fn write_pie_ring_names(group: &mut Element, sheet: &Sheet, chart: &Chart) -> Result<bool> {
    for &index in &chart.edits.pie_ring_names {
        let (name, cell) = if index == 0 {
            (
                chart.pie.series_name.as_deref().unwrap_or("系列1"),
                chart.pie.series_name_cell.as_deref(),
            )
        } else {
            let ring = chart
                .pie
                .doughnut_rings
                .get(index - 1)
                .ok_or("編集するドーナツ系列がありません")?;
            (ring.name.as_str(), ring.name_cell.as_deref())
        };
        let series = group
            .elements_mut()
            .filter(|e| e.local() == "ser")
            .nth(index)
            .ok_or("編集するグラフ系列がありません")?;
        write_chart_series_name(series, sheet, name, cell)?;
    }
    Ok(!chart.edits.pie_ring_names.is_empty())
}

fn write_chart_series_name(
    ser: &mut Element,
    sheet: &Sheet,
    name: &str,
    name_cell: Option<&str>,
) -> Result<()> {
    if name
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err("系列名に制御文字は使えません".into());
    }
    let mut tx = ser
        .child("tx")
        .cloned()
        .unwrap_or_else(|| ser.new_child("tx"));
    tx.remove("strRef");
    tx.remove("v");
    let text = encode_xstring(name);
    let child = if let Some(cell) = name_cell {
        let (name, (a, b, z, d)) = if cell.contains('!') {
            qualified_chart_area(cell).filter(|(name, _)| !name.contains(['[', ']']))
        } else {
            range(cell).map(|area| (sheet.name.clone(), area))
        }
        .ok_or("系列名のセル参照が不正です")?;
        if (a, b) != (z, d) {
            return Err("系列名は1セルで指定してください".into());
        }
        let col = address(1, b).trim_end_matches('1').to_string();
        let mut reference = tx.new_child("strRef");
        reference.push(reference.value_child(
            "f",
            &format!("'{}'!${col}${a}", name.replace("'", "''")),
        ));
        let mut cache = reference.new_child("strCache");
        cache.push(cache.new_child("ptCount").with("val", "1"));
        let mut point = cache.new_child("pt").with("idx", "0");
        point.push(point.value_child("v", &text));
        cache.push(point);
        reference.push(cache);
        reference
    } else {
        tx.value_child("v", &text)
    };
    tx.children.insert(0, Node::Element(child));
    if let Some(old) = ser.child_mut("tx") {
        *old = tx;
    } else {
        let pos = ser
            .children
            .iter()
            .position(|n| matches!(n, Node::Element(e) if !matches!(e.local(),"idx"|"order")))
            .unwrap_or(ser.children.len());
        ser.children.insert(pos, Node::Element(tx));
    }
    Ok(())
}

fn update_filled_series_outline(ser: &mut Element, style: &ChartGridline, edits: ChartSeriesEdits) {
    if ser.child("spPr").is_none() {
        let at = ser.children.iter().position(|node| {
            matches!(node, Node::Element(e) if !matches!(e.local(), "idx" | "order" | "tx"))
        }).unwrap_or(ser.children.len());
        ser.children
            .insert(at, Node::Element(ser.new_child("spPr")));
    }
    let properties = ser.child_mut("spPr").unwrap();
    if properties.child("ln").is_none() {
        let at = properties.children.iter().position(|node| {
            matches!(node, Node::Element(e) if matches!(e.local(), "effectLst" | "effectDag" | "scene3d" | "sp3d" | "extLst"))
        }).unwrap_or(properties.children.len());
        properties
            .children
            .insert(at, Node::Element(new_drawingml_line()));
    }
    let line = properties.child_mut("ln").unwrap();
    if edits.fill_outline_color {
        replace_paint(line, style.color, false);
    }
    update_line_outline(line, &style.outline, edits.line_width, edits.line_dash);
}

fn update_chart_series_edits(
    group: &mut Element,
    chart: &Chart,
    sheet: &Sheet,
    regenerated: bool,
) -> Result<bool> {
    let supports_trendlines = chart.grouping == BarGrouping::Clustered
        && matches!(
            group.local(),
            "lineChart" | "barChart" | "areaChart" | "scatterChart"
        );
    for (index, edits) in &chart.edits.series {
        let meta = chart.series.get(*index).ok_or("編集する系列がありません")?;
        let ser = group
            .elements_mut()
            .filter(|e| e.local() == "ser")
            .nth(*index)
            .ok_or("元の系列がありません")?;
        let new_series = chart
            .edits
            .series_order
            .as_ref()
            .and_then(|order| order.get(*index))
            == Some(&None);
        if !edits.trendlines.is_empty() && !regenerated && !new_series {
            if !supports_trendlines {
                return Err("このグラフの近似曲線は編集できません".into());
            }
            apply_trendline_edits(ser, &edits.trendlines)?;
        }
        if let Some(ranges) = &edits.source_ranges {
            update_independent_series_references(ser, ranges)?;
        }
        if edits.range {
            let data = if *index == 0 {
                &chart.range
            } else {
                meta.range.as_ref().ok_or("系列範囲がありません")?
            };
            update_series_range(ser, sheet, data)?;
        }
        if chart.kind == "散布図" {
            let points: BTreeSet<_> = edits
                .scatter_point_markers
                .keys()
                .chain(edits.scatter_point_paint.keys())
                .chain(edits.scatter_point_outline.keys())
                .copied()
                .collect();
            for point in points {
                let [fill, stroke] = edits
                    .scatter_point_paint
                    .get(&point)
                    .copied()
                    .unwrap_or_default();
                let [width, dash] = edits
                    .scatter_point_outline
                    .get(&point)
                    .copied()
                    .unwrap_or_default();
                patch_scatter_point_marker(
                    ser,
                    point,
                    meta.point_markers.get(&point),
                    edits
                        .scatter_point_markers
                        .get(&point)
                        .copied()
                        .unwrap_or_default(),
                    [fill, stroke, width, dash],
                );
            }
        }
        let line_series = matches!(chart.kind.as_str(), "折れ線" | "散布図")
            || chart.kind == "レーダー" && chart.radar_style != RadarStyle::Filled;
        update_series_details(ser, sheet, meta, line_series, edits.clone())?;
        if matches!(chart.kind.as_str(), "棒" | "横棒") && edits.negative_fill {
            update_negative_bar_fill(ser, meta.negative_fill);
        }
        if matches!(chart.kind.as_str(), "棒" | "横棒" | "バブル") {
            for &point in &edits.point_fills {
                update_bar_point_fill(ser, point, bar_point_paint(meta, point));
            }
            for (&point, &flags) in &edits.point_outline_edits {
                update_bar_point_outline(ser, point, meta.point_outlines.get(&point), flags);
            }
        }
        if (matches!(chart.kind.as_str(), "面" | "棒" | "横棒" | "バブル")
            || chart.kind == "レーダー" && chart.radar_style == RadarStyle::Filled)
            && (edits.fill_outline_color || edits.line_width || edits.line_dash)
            && let Some(style) = &meta.fill_outline
        {
            update_filled_series_outline(ser, style, edits.clone());
        }
        if edits.smooth && matches!(chart.kind.as_str(), "折れ線" | "散布図") {
            write_series_smoothing(ser, meta.smooth);
        }
        let paired = matches!(chart.kind.as_str(), "散布図" | "バブル");
        if edits.error_bars
            && (paired || matches!(chart.kind.as_str(), "折れ線" | "棒" | "横棒" | "面"))
        {
            let direction = (paired || chart.kind == "折れ線").then_some("y");
            write_series_error_bars(ser, meta.error_bars.as_ref(), direction, paired);
        }
        if edits.x_error_bars && paired {
            write_series_error_bars(ser, meta.x_error_bars.as_ref(), Some("x"), true);
        }
        if (edits.marker
            || edits.marker_fill
            || edits.marker_stroke
            || edits.marker_width
            || edits.marker_dash)
            && line_series
            && let Some(marker) = &meta.marker
        {
            update_marker(ser, marker, edits.clone());
        }
    }
    Ok(!chart.edits.series.is_empty())
}

fn update_series_details(
    ser: &mut Element,
    sheet: &Sheet,
    meta: &ChartSeries,
    line: bool,
    edits: ChartSeriesEdits,
) -> Result<()> {
    if edits.name {
        write_chart_series_name(ser, sheet, &meta.name, meta.name_cell.as_deref())?;
    }
    if edits.color || (line && (edits.line_width || edits.line_dash)) {
        if ser.child("spPr").is_none() {
            let pos = ser
                .children
                .iter()
                .position(
                    |n| matches!(n,Node::Element(e) if !matches!(e.local(),"idx"|"order"|"tx")),
                )
                .unwrap_or(ser.children.len());
            ser.children
                .insert(pos, Node::Element(Element::new(&qualified(ser, "spPr"))));
        }
        let sp = ser.child_mut("spPr").unwrap();
        if line && sp.child("ln").is_none() {
            let pos = sp.children.iter().position(|n| matches!(n,Node::Element(e) if !matches!(e.local(),"xfrm"|"prstGeom"|"custGeom"|"noFill"|"solidFill"|"gradFill"|"blipFill"|"pattFill"|"grpFill"))).unwrap_or(sp.children.len());
            sp.children.insert(
                pos,
                Node::Element(Element::new("a:ln").with(
                    "xmlns:a",
                    "http://schemas.openxmlformats.org/drawingml/2006/main",
                )),
            );
        }
        let target = if line {
            sp.child_mut("ln").unwrap()
        } else {
            sp
        };
        if line {
            update_line_outline(target, &meta.line_style, edits.line_width, edits.line_dash);
        }
        if !edits.color {
            return Ok(());
        }
        let [r, g, b, a] = meta.color;
        let mut color = Element::new("a:srgbClr").with("val", &format!("{r:02X}{g:02X}{b:02X}"));
        if let Some(alpha) = preserved_srgb_alpha(target, a) {
            color.push(Element::new("a:alpha").with("val", alpha));
        } else if a != 255 {
            color.push(
                Element::new("a:alpha").with("val", &((a as u32 * 100000 + 127) / 255).to_string()),
            );
        }
        let mut fill = Element::new("a:solidFill").with(
            "xmlns:a",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
        );
        fill.push(color);
        let fill = meta
            .fill_gradient
            .as_ref()
            .filter(|_| !line)
            .map_or(fill, |gradient| gradient.to_shape_xml());
        for name in [
            "noFill",
            "solidFill",
            "gradFill",
            "blipFill",
            "pattFill",
            "grpFill",
        ] {
            target.remove(name);
        }
        let pos = target.children.iter().position(|n| matches!(n,Node::Element(e) if !matches!(e.local(),"xfrm"|"prstGeom"|"custGeom"))).unwrap_or(target.children.len());
        target.children.insert(pos, Node::Element(fill));
    }
    Ok(())
}

#[test]
fn resized_record_series_preserve_partial_windows_and_other_sheets() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/凡例上-棒.xlsx");
    let mut doc = crate::formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else { panic!() };
    let mut other = Sheet::new("別表");
    let mut remote = sheets[0].charts[0].clone();
    let edits = remote.edits.series.entry(0).or_default();
    edits.source_ranges = Some(["'複数系列'!$A$2:$A$5".into(), "'複数系列'!$B$2:$B$5".into()]);
    other.charts.push(remote);
    sheets.push(other);
    let chart = &mut sheets[0].charts[0];
    chart.series[1].range = Some("A2:C3".into());
    chart.edits.series.entry(1).or_default().range = true;
    for (old, new) in [(5, 7), (7, 4)] {
        resize_record_charts(sheets, 0, (2, 1, old, 4), new);
        let chart = &sheets[0].charts[0];
        assert_eq!(chart.range, format!("A2:B{new}"));
        assert_eq!(chart.series[1].range.as_deref(), Some("A2:C3"));
        assert_eq!(chart.series[2].range, Some(format!("A2:D{new}")));
        let remote = &sheets.last().unwrap().charts[0];
        assert_eq!(remote.edits.series[&0].source_ranges.as_ref().unwrap()[1],
            format!("'複数系列'!$B$2:$B${new}"));
    }
}

#[test]
fn numeric_record_series_follow_complete_columns_as_a_unit() {
    for (kind, group) in [("散布図", "scatterChart"), ("バブル", "bubbleChart")] {
        let mut data = Sheet::new("売'上");
        for row in 2..=5 {
            for col in 1..=3 {
                let cell = data.ensure_cell(row, col);
                cell.value_type = 1;
                cell.value = (row * 10 + col).to_string();
            }
        }
        let mut chart: Chart = serde_json::from_value(serde_json::json!({
            "kind": kind, "title": "売上", "range": ""
        })).unwrap();
        let series = |partial| {
            let mut xml = String::from("<c:ser>");
            for (field, col) in [("xVal", "A"), ("yVal", "B"), ("bubbleSize", "C")] {
                if field == "bubbleSize" && kind == "散布図" {
                    break;
                }
                let end = if partial && col == if kind == "散布図" { "B" } else { "C" } { 2 } else { 3 };
                xml.push_str(&format!(
                    "<c:{field}><c:numRef><c:f>'売''上'!${col}$2:${col}${end}</c:f></c:numRef></c:{field}>"
                ));
            }
            xml + "<c:extLst/></c:ser>"
        };
        chart.source_xml = Some(format!(
            r#"<c:chartSpace xmlns:c="{C}"><c:chart><c:plotArea><c:{group}>{}{}</c:{group}></c:plotArea></c:chart></c:chartSpace>"#,
            series(false), series(true)
        ).into_bytes().into());
        let mut report = Sheet::new("報告");
        report.charts.push(chart);
        let mut sheets = [data, report];
        for (old, end) in [(3, 5), (5, 2)] {
            resize_record_charts(&mut sheets, 0, (2, 1, old, 3), end);
            let chart = &sheets[1].charts[0];
            assert!(chart.edits.restore_source);
            let source = std::str::from_utf8(chart.source_xml.as_ref().unwrap()).unwrap();
            assert_eq!(source.matches("extLst").count(), 2);
            let expected = |col| format!("'売''上'!${col}$2:${col}${end}");
            if kind == "散布図" {
                assert_eq!(scatter_series_ranges(chart, 0).unwrap(), [expected("A"), expected("B")]);
                assert_eq!(scatter_series_ranges(chart, 1).unwrap()[0], "'売''上'!$A$2:$A$3");
            } else {
                assert_eq!(bubble_series_ranges(chart, 0).unwrap(), [expected("A"), expected("B"), expected("C")]);
                assert_eq!(bubble_series_ranges(chart, 1).unwrap()[0], "'売''上'!$A$2:$A$3");
            }
            let values = scatter_chart_data(chart, &sheets).unwrap();
            assert_eq!(values.points[0].len(), (end - 1) as usize);
            let n = f64::from(end * 10);
            assert_eq!(values.points[0].last(), Some(&Some([n + 1., n + 2.])));
        }
    }
}
