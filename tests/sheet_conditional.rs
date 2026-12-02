use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats,
    layout::{self, TextEngine},
    model::*,
    sheet_edit::{self, Action, Axis},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-sheet-cf-{}-{}",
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
fn ss(d: &Document) -> &Vec<Sheet> {
    let Content::Sheets(s) = &d.content else {
        panic!()
    };
    s
}
fn ss_mut(d: &mut Document) -> &mut Vec<Sheet> {
    let Content::Sheets(s) = &mut d.content else {
        panic!()
    };
    s
}
fn book() -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    let s = &mut ss_mut(&mut d)[0];
    s.name = "O'Brien 日本語".into();
    s.print.range = "A1:F12".into();
    s.print.fit_width = false;
    for r in 1..=10 {
        for c in 1..=5 {
            s.cells.insert(
                address(r, c),
                Cell {
                    input: (r * c).to_string(),
                    ..Default::default()
                },
            );
        }
    }
    s.conditional_rules.push(ConditionalRule {
        range: "B2:D6".into(),
        kind: "expression".into(),
        formulas: vec!["AND(B2>0,$A2>0,B$1>0,$A$1>0)".into()],
        format: DifferentialStyle {
            fill: Some([180, 240, 200]),
            ..Default::default()
        },
        ..Default::default()
    });
    d.recalculate();
    d
}
fn compare_save(d: &mut Document, t: &Temp, name: &str) {
    let mut e = TextEngine::default();
    let pages = layout::pages(d, &mut e).unwrap();
    let raster: Vec<_> = pages.iter().map(|p| e.raster(p, 1.)).collect();
    let path = t.0.join(format!("{name}.xlsx"));
    formats::save(d, &path).unwrap();
    *d = formats::open(&path).unwrap();
    let pages = layout::pages(d, &mut e).unwrap();
    assert_eq!(pages.len(), raster.len());
    for (p, want) in pages.iter().zip(raster) {
        assert_eq!(e.raster(p, 1.), want);
    }
}
#[test]
fn named_threshold_follows_row_insertion_and_still_formats_cells() {
    use formats::Package;

    let t = Temp::new();
    let path = t.0.join("named-threshold.xlsx");
    let mut doc = book();
    let sheet = &mut ss_mut(&mut doc)[0];
    sheet.ensure_cell(1, 1).input = "5".into();
    sheet.conditional_rules[0].formulas = vec!["B2>Threshold".into()];
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut workbook = package.get("xl/workbook.xml").unwrap();
    let names = workbook.child_mut("definedNames").unwrap();
    names.push(
        names
            .value_child("definedName", "'O''Brien 日本語'!$A$1")
            .with("name", "Threshold")
            .with("localSheetId", "0"),
    );
    package.put("xl/workbook.xml", &workbook);
    package.write(&path).unwrap();

    let mut doc = formats::open(&path).unwrap();
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 1, 1).unwrap();
    compare_save(&mut doc, &t, "named-threshold-edited");
    let sheet = &ss(&doc)[0];
    assert_eq!(sheet.conditional_rules[0].formulas, ["B3>Threshold"]);
    assert_eq!(sheet.display_cell(3, 2).unwrap().style.fill, None);
    assert_eq!(
        sheet.display_cell(4, 2).unwrap().style.fill,
        Some([180, 240, 200])
    );
}

#[test]
fn mixed_references_survive_row_and_column_edits_and_print_roundtrips() {
    let t = Temp::new();
    let mut d = book();
    compare_save(&mut d, &t, "before");
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 2, 2).unwrap();
    let rule = &ss(&d)[0].conditional_rules[0];
    assert_eq!(rule.range, "B4:D8");
    assert_eq!(rule.formulas[0], "AND(B4>0,$A4>0,B$1>0,$A$1>0)");
    sheet_edit::apply(&mut d, 0, Axis::Column, Action::Insert, 2, 1).unwrap();
    let rule = &ss(&d)[0].conditional_rules[0];
    assert_eq!(rule.range, "C4:E8");
    assert_eq!(rule.formulas[0], "AND(C4>0,$A4>0,C$1>0,$A$1>0)");
    compare_save(&mut d, &t, "inserted");
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Delete, 4, 1).unwrap();
    let rule = &ss(&d)[0].conditional_rules[0];
    assert_eq!(rule.range, "C4:E7");
    assert_eq!(rule.formulas[0], "AND(C4>0,$A4>0,C$1>0,$A$1>0)");
    assert_eq!(
        ss(&d)[0].display_cell(4, 3).unwrap().style.fill,
        Some([180, 240, 200])
    );
    compare_save(&mut d, &t, "deleted-head");
    sheet_edit::apply(&mut d, 0, Axis::Column, Action::Delete, 3, 1).unwrap();
    assert_eq!(
        ss(&d)[0].conditional_rules[0].formulas[0],
        "AND(C4>0,$A4>0,C$1>0,$A$1>0)"
    );
    compare_save(&mut d, &t, "deleted-column-head");
}
#[test]
fn disjoint_ranges_reanchor_to_the_first_surviving_area_and_whole_deletion_removes_rule() {
    let t = Temp::new();
    let mut d = book();
    let rule = &mut ss_mut(&mut d)[0].conditional_rules[0];
    rule.range = "A2:A3 D7:D8".into();
    rule.formulas = vec!["A2>0".into()];
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Delete, 2, 2).unwrap();
    let rule = &ss(&d)[0].conditional_rules[0];
    assert_eq!(rule.range, "D5:D6");
    assert_eq!(rule.formulas[0], "D5>0");
    assert_eq!(
        ss(&d)[0].display_cell(5, 4).unwrap().style.fill,
        Some([180, 240, 200])
    );
    compare_save(&mut d, &t, "disjoint");
    sheet_edit::apply(&mut d, 0, Axis::Column, Action::Delete, 4, 1).unwrap();
    assert!(ss(&d)[0].conditional_rules.is_empty());
    compare_save(&mut d, &t, "removed");
    assert!(ss(&d)[0].conditional_rules.is_empty());
}
#[test]
fn cross_sheet_and_range_endpoint_references_update_without_moving_other_rules() {
    let t = Temp::new();
    let mut d = book();
    let mut other = Sheet::new("別シート");
    other.cells.insert(
        "A1".into(),
        Cell {
            input: "1".into(),
            ..Default::default()
        },
    );
    other.conditional_rules.push(ConditionalRule {
        range: "A1:A3".into(),
        kind: "expression".into(),
        formulas: vec!["SUM('O''Brien 日本語'!$B$2:$B$6)>0".into()],
        format: DifferentialStyle {
            fill: Some([200, 220, 250]),
            ..Default::default()
        },
        ..Default::default()
    });
    ss_mut(&mut d).push(other);
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Delete, 2, 1).unwrap();
    assert_eq!(ss(&d)[1].conditional_rules[0].range, "A1:A3");
    assert_eq!(
        ss(&d)[1].conditional_rules[0].formulas[0],
        "SUM('O''Brien 日本語'!$B$2:$B$5)>0"
    );
    compare_save(&mut d, &t, "cross-sheet");
}
#[test]
fn visual_formula_thresholds_and_unknown_source_attributes_follow_cells() {
    let t = Temp::new();
    let mut d = book();
    let mut rule = ConditionalRule {
        range: "B2:B6".into(),
        kind: "dataBar".into(),
        formulas: vec![],
        data_bar: Some(ConditionalDataBar {
            minimum: ConditionalThreshold {
                kind: "formula".into(),
                value: "$A$1".into(),
            },
            maximum: ConditionalThreshold {
                kind: "formula".into(),
                value: "$E$10".into(),
            },
            color: [20, 130, 120],
            min_length: 0,
            max_length: 100,
            show_value: true,
        }),
        source_group: Some("<conditionalFormatting preserved-group=\"original\"/>".into()),
        source_rule: Some("<cfRule preserved-rule=\"original\"/>".into()),
        ..Default::default()
    };
    rule.priority = 2;
    ss_mut(&mut d)[0].conditional_rules.push(rule);
    d.recalculate();
    compare_save(&mut d, &t, "visual-before");
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 1, 2).unwrap();
    sheet_edit::apply(&mut d, 0, Axis::Column, Action::Insert, 1, 1).unwrap();
    let rule = &ss(&d)[0].conditional_rules[1];
    assert_eq!(rule.range, "C4:C8");
    let bar = rule.data_bar.as_ref().unwrap();
    assert_eq!(bar.minimum.value, "$B$3");
    assert_eq!(bar.maximum.value, "$F$12");
    compare_save(&mut d, &t, "visual-after");
    let rule = &ss(&d)[0].conditional_rules[1];
    assert!(
        rule.source_group
            .as_ref()
            .unwrap()
            .contains("preserved-group")
    );
    assert!(
        rule.source_rule
            .as_ref()
            .unwrap()
            .contains("preserved-rule")
    );
}
#[test]
fn overflowing_ranges_invalid_formulas_and_extensions_fail_atomically() {
    for (area, formula, source) in [
        ("A1048576", "1", None),
        ("A1:A4", "SUM(", None),
        ("A1:A4", "1", Some("<cfRule><extLst/></cfRule>")),
    ] {
        let mut d = book();
        let rule = &mut ss_mut(&mut d)[0].conditional_rules[0];
        rule.range = area.into();
        rule.formulas = vec![formula.into()];
        rule.source_rule = source.map(String::from);
        let before = serde_json::to_vec(&d).unwrap();
        assert!(sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 1, 1).is_err());
        assert_eq!(serde_json::to_vec(&d).unwrap(), before);
    }
}
#[test]
fn color_scales_and_raw_icon_formula_thresholds_follow_references() {
    let t = Temp::new();
    let mut d = book();
    let s = &mut ss_mut(&mut d)[0];
    s.conditional_rules.push(ConditionalRule {
        range: "B2:B6".into(),
        kind: "colorScale".into(),
        priority: 2,
        formulas: vec![],
        color_scale: Some(ConditionalColorScale {
            thresholds: vec![
                ConditionalThreshold {
                    kind: "formula".into(),
                    value: "$A$1".into(),
                },
                ConditionalThreshold {
                    kind: "formula".into(),
                    value: "$E$10".into(),
                },
            ],
            colors: vec![[255, 0, 0], [0, 255, 0]],
        }),
        ..Default::default()
    });
    s.conditional_rules.push(ConditionalRule{range:"C2:C6".into(),kind:"iconSet".into(),priority:3,formulas:vec![],source_rule:Some("<cfRule type=\"iconSet\" priority=\"3\"><iconSet iconSet=\"3Arrows\"><cfvo type=\"formula\" val=\"$A$1\"/><cfvo type=\"percent\" val=\"33\"/><cfvo type=\"percent\" val=\"67\"/></iconSet></cfRule>".into()),..Default::default()});
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 1, 1).unwrap();
    let scale = ss(&d)[0].conditional_rules[1].color_scale.as_ref().unwrap();
    assert_eq!(scale.thresholds[0].value, "$A$2");
    assert_eq!(scale.thresholds[1].value, "$E$11");
    assert!(
        ss(&d)[0].conditional_rules[2]
            .source_rule
            .as_ref()
            .unwrap()
            .contains("$A$2")
    );
    compare_save(&mut d, &t, "scales-icons");
    assert!(
        ss(&d)[0].conditional_rules[2]
            .source_rule
            .as_ref()
            .unwrap()
            .contains("$A$2")
    );
}
#[test]
fn nested_bad_formulas_and_reference_overflow_do_not_create_invalid_formulas() {
    for formula in ["AND(1,SUM() + )", "SUM(A1048576)"] {
        let mut d = book();
        let r = &mut ss_mut(&mut d)[0].conditional_rules[0];
        r.range = "A1:A3".into();
        r.formulas = vec![formula.into()];
        let before = serde_json::to_vec(&d).unwrap();
        assert!(
            sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 1, 1).is_err(),
            "{formula}"
        );
        assert_eq!(serde_json::to_vec(&d).unwrap(), before);
    }
}
#[test]
fn reversed_sqrefs_use_the_original_first_cell_before_normalizing_ranges() {
    let t = Temp::new();
    for kind in ["expression", "cellIs"] {
        let mut d = book();
        let r = &mut ss_mut(&mut d)[0].conditional_rules[0];
        r.range = "B6:B2".into();
        r.kind = kind.into();
        r.formulas = vec![if kind == "expression" { "B6>0" } else { "0" }.into()];
        d.recalculate();
        assert_eq!(
            ss(&d)[0].display_cell(2, 2).unwrap().style.fill,
            Some([180, 240, 200])
        );
        sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 3, 1).unwrap();
        let rule = &ss(&d)[0].conditional_rules[0];
        assert_eq!(rule.range, "B2:B7");
        assert_eq!(
            rule.formulas[0],
            if kind == "expression" { "B2>0" } else { "0" }
        );
        compare_save(&mut d, &t, kind);
    }
}
