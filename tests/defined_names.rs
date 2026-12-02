use wxele::{
    defined_names::{self, Entry, Key},
    formats,
    model::*,
};

fn entry(name: &str, scope: Option<usize>, formula: &str) -> Entry {
    Entry {
        key: Key {
            name: name.into(),
            scope,
        },
        formula: Some(formula.into()),
        hidden: false,
    }
}
fn sheets(doc: &Document) -> &[Sheet] {
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    sheets
}
fn put(doc: &mut Document, sheet: usize, address: &str, input: &str) {
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[sheet].cells.insert(
        address.into(),
        Cell {
            input: input.into(),
            ..Default::default()
        },
    );
    doc.recalculate();
}
fn value<'a>(doc: &'a Document, sheet: usize, address: &str) -> &'a str {
    &sheets(doc)[sheet].cells[address].value
}
fn book() -> Document {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let mut second = sheets[0].clone();
    second.name = "東京'支店".into();
    sheets.push(second);
    doc
}

#[test]
fn names_create_edit_rename_alias_and_delete_with_scope_bindings() {
    let mut doc = book();
    let global = entry("税率", None, "=0.1");
    let local = entry("税率", Some(1), "=0.2");
    defined_names::apply(&mut doc, None, global.clone()).unwrap();
    defined_names::apply(&mut doc, None, local.clone()).unwrap();
    defined_names::apply(&mut doc, None, entry("割引率", None, "=税率/2")).unwrap();
    put(&mut doc, 0, "A1", "=税率");
    put(&mut doc, 1, "A1", "=税率");
    put(&mut doc, 0, "B1", "='東京''支店'!税率");
    put(&mut doc, 0, "C1", "=割引率");
    put(&mut doc, 0, "D1", "=\"税率\"");
    assert_eq!(value(&doc, 0, "A1"), "0.1");
    assert_eq!(value(&doc, 1, "A1"), "0.2");
    let renamed = entry("消費税率", None, "=0.15");
    defined_names::apply(&mut doc, Some(&global.key), renamed.clone()).unwrap();
    assert_eq!(value(&doc, 0, "A1"), "0.15");
    assert_eq!(value(&doc, 1, "A1"), "0.2");
    assert_eq!(value(&doc, 0, "B1"), "0.2");
    assert_eq!(value(&doc, 0, "C1"), "0.075");
    assert_eq!(value(&doc, 0, "D1"), "税率");
    defined_names::remove(&mut doc, &local.key).unwrap();
    assert_eq!(value(&doc, 1, "A1"), "#NAME?");
    assert_eq!(value(&doc, 0, "B1"), "#NAME?");
    assert_eq!(value(&doc, 0, "A1"), "0.15");
    assert!(
        defined_names::list(&doc)
            .unwrap()
            .iter()
            .any(|e| e.key == renamed.key)
    );
}

#[test]
fn deleting_local_name_never_falls_back_to_global_name() {
    let mut doc = book();
    defined_names::apply(&mut doc, None, entry("料金", None, "=50")).unwrap();
    let local = entry("料金", Some(1), "=100");
    defined_names::apply(&mut doc, None, local.clone()).unwrap();
    put(&mut doc, 0, "A1", "=料金");
    put(&mut doc, 1, "A1", "=料金+1");
    defined_names::remove(&mut doc, &local.key).unwrap();
    assert_eq!(value(&doc, 0, "A1"), "50");
    assert_eq!(value(&doc, 1, "A1"), "#NAME?");
}

#[test]
fn rename_cannot_silently_switch_to_another_local_binding() {
    let mut doc = book();
    let old = entry("税率", None, "=10");
    defined_names::apply(&mut doc, None, old.clone()).unwrap();
    defined_names::apply(&mut doc, None, entry("新税率", Some(1), "=100")).unwrap();
    put(&mut doc, 1, "A1", "=税率");
    let before = doc.package.as_ref().unwrap().parts.clone();
    assert!(defined_names::apply(&mut doc, Some(&old.key), entry("新税率", None, "=10")).is_err());
    assert_eq!(doc.package.as_ref().unwrap().parts, before);
    assert_eq!(value(&doc, 1, "A1"), "10");
}

#[test]
fn lexical_let_and_lambda_variables_are_not_workbook_references() {
    let mut doc = book();
    let old = entry("rate", None, "=10");
    defined_names::apply(&mut doc, None, old.clone()).unwrap();
    put(&mut doc, 0, "A1", "=LET(rate,2,rate+1)");
    put(&mut doc, 0, "A2", "=LAMBDA(rate,rate+1)(2)");
    put(&mut doc, 0, "A3", "=LET(local,rate,local+1)");
    put(&mut doc, 0, "A4", "=LET(rate,rate+1,rate)");
    put(&mut doc, 0, "A5", "=LAMBDA(rate,rate+1)(rate)");
    put(&mut doc, 0, "A6", "=rate+LAMBDA(Rate,rAtE+1)(2)+rate");
    put(&mut doc, 0, "A7", "=LET(rate,2,LET(rate,rate+1,rate))");
    put(&mut doc, 0, "A8", "=rate+LET(rate,2,rate)+rate");
    defined_names::apply(&mut doc, Some(&old.key), entry("renamed_rate", None, "=20")).unwrap();
    assert_eq!(sheets(&doc)[0].cells["A1"].input, "=LET(rate,2,rate+1)");
    assert_eq!(sheets(&doc)[0].cells["A2"].input, "=LAMBDA(rate,rate+1)(2)");
    assert_eq!(value(&doc, 0, "A1"), "3");
    assert_eq!(value(&doc, 0, "A2"), "3");
    assert_eq!(value(&doc, 0, "A3"), "21");
    assert_eq!(value(&doc, 0, "A4"), "21");
    assert_eq!(value(&doc, 0, "A5"), "21");
    assert_eq!(value(&doc, 0, "A6"), "43");
    assert_eq!(value(&doc, 0, "A7"), "3");
    assert_eq!(value(&doc, 0, "A8"), "42");
}

#[test]
fn invalid_duplicate_protected_and_read_only_edits_are_transactional() {
    let mut doc = book();
    let old = entry("合計", None, "=1");
    defined_names::apply(&mut doc, None, old.clone()).unwrap();
    let before = doc.package.as_ref().unwrap().parts.clone();
    for new in [
        entry("A1", None, "=1"),
        entry("a name", None, "=1"),
        entry("合計", None, "=2"),
        entry("別名", None, "=Sheet1!A1"),
        entry("別名", Some(9), "=1"),
    ] {
        assert!(defined_names::apply(&mut doc, None, new).is_err());
        assert_eq!(doc.package.as_ref().unwrap().parts, before);
    }
    assert!(!defined_names::apply(&mut doc, Some(&old.key), old.clone()).unwrap());
    assert!(defined_names::apply(&mut doc, Some(&old.key), entry("合計", Some(1), "=1")).is_err());
    doc.read_only = true;
    assert!(defined_names::remove(&mut doc, &old.key).is_err());
    assert_eq!(doc.package.as_ref().unwrap().parts, before);
    doc.read_only = false;
    let package = std::sync::Arc::make_mut(doc.package.as_mut().unwrap());
    let mut xml = package.get("xl/workbook.xml").unwrap();
    let mut protection = xml.new_child("workbookProtection");
    protection.set("lockStructure", "1");
    xml.push(protection);
    package.put("xl/workbook.xml", &xml);
    assert!(defined_names::remove(&mut doc, &old.key).is_err());
    assert_eq!(defined_names::list(&doc).unwrap().len(), 1);
}

#[test]
fn hidden_names_and_absolute_ranges_survive_xls_and_xlsx_roundtrips() {
    let mut doc = book();
    put(&mut doc, 0, "A1", "3");
    put(&mut doc, 0, "A2", "4");
    let mut name = entry("集計範囲", None, "='Sheet1'!$A$1:$A$2");
    name.hidden = true;
    defined_names::apply(&mut doc, None, name.clone()).unwrap();
    put(&mut doc, 0, "B1", "=SUM(集計範囲)");
    let dir = std::env::temp_dir().join(format!("wxele-name-manager-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for extension in ["xlsx", "xls"] {
        let path = dir.join(format!("names.{extension}"));
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        assert_eq!(value(&doc, 0, "B1"), "7");
        let names = defined_names::list(&doc).unwrap();
        assert_eq!(names.len(), 1);
        assert_eq!(names[0].key, name.key);
        assert!(names[0].hidden);
        assert!(
            defined_names::apply(
                &mut doc,
                Some(&name.key),
                entry("集計範囲", None, "=Sheet1!$A$1")
            )
            .unwrap()
        );
        assert_eq!(value(&doc, 0, "B1"), "3");
        defined_names::apply(&mut doc, Some(&name.key), name.clone()).unwrap();
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn name_edits_keep_unknown_attributes_and_comments() {
    let mut doc = book();
    let original = entry("税率", None, "=0.1");
    defined_names::apply(&mut doc, None, original.clone()).unwrap();
    let package = std::sync::Arc::make_mut(doc.package.as_mut().unwrap());
    let mut xml = package.get("xl/workbook.xml").unwrap();
    let node = xml
        .child_mut("definedNames")
        .unwrap()
        .child_mut("definedName")
        .unwrap();
    node.set("customFlag", "keep");
    node.children
        .insert(0, formats::Node::Raw("<!--keep-comment-->".into()));
    package.put("xl/workbook.xml", &xml);
    let mut changed = original.clone();
    changed.hidden = true;
    defined_names::apply(&mut doc, Some(&original.key), changed).unwrap();
    let xml = doc
        .package
        .as_ref()
        .unwrap()
        .get("xl/workbook.xml")
        .unwrap();
    let node = xml
        .child("definedNames")
        .unwrap()
        .child("definedName")
        .unwrap();
    assert_eq!(node.attr("customFlag"), Some("keep"));
    assert!(
        String::from_utf8(node.bytes())
            .unwrap()
            .contains("<!--keep-comment-->")
    );
}

#[test]
fn internal_hyperlink_relationships_prevent_unsafe_name_removal() {
    let mut doc = book();
    let original = entry("税率", None, "=0.1");
    defined_names::apply(&mut doc, None, original.clone()).unwrap();
    let package = std::sync::Arc::make_mut(doc.package.as_mut().unwrap());
    package.parts.insert("xl/worksheets/_rels/sheet1.xml.rels".into(), r##"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId99" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="#税率"/></Relationships>"##.as_bytes().to_vec());
    let before = doc.package.as_ref().unwrap().parts.clone();
    assert!(defined_names::remove(&mut doc, &original.key).is_err());
    assert_eq!(doc.package.as_ref().unwrap().parts, before);
}

#[test]
fn name_rename_preserves_formula_comments_and_rejects_unknown_nested_nodes() {
    let mut doc = book();
    let original = entry("税率", None, "=0.1");
    defined_names::apply(&mut doc, None, original.clone()).unwrap();
    defined_names::apply(&mut doc, None, entry("割引", None, "=税率/2")).unwrap();
    put(&mut doc, 0, "A1", "=税率");
    defined_names::apply(&mut doc, Some(&original.key), entry("税率", None, "=0.2")).unwrap();
    let part = sheets(&doc)[0].source_part.clone().unwrap();
    let package = std::sync::Arc::make_mut(doc.package.as_mut().unwrap());
    let mut book = package.get("xl/workbook.xml").unwrap();
    let alias = book
        .child_mut("definedNames")
        .unwrap()
        .elements_mut()
        .find(|node| node.attr("name") == Some("割引"))
        .unwrap();
    alias
        .children
        .insert(0, formats::Node::Raw("<!--alias-comment-->".into()));
    package.put("xl/workbook.xml", &book);
    let mut xml = package.get(&part).unwrap();
    let cell = xml
        .child_mut("sheetData")
        .unwrap()
        .elements_mut()
        .next()
        .unwrap()
        .elements_mut()
        .find(|cell| cell.attr("r") == Some("A1"))
        .unwrap();
    cell.child_mut("f")
        .unwrap()
        .children
        .insert(0, formats::Node::Raw("<!--cell-comment-->".into()));
    package.put(&part, &xml);
    let renamed = entry("消費税率", None, "=0.2");
    let mut unsupported = doc.clone();
    let package = std::sync::Arc::make_mut(unsupported.package.as_mut().unwrap());
    let mut xml = package.get("xl/workbook.xml").unwrap();
    let alias = xml
        .child_mut("definedNames")
        .unwrap()
        .elements_mut()
        .find(|node| node.attr("name") == Some("割引"))
        .unwrap();
    alias.push(alias.new_child("unknown"));
    package.put("xl/workbook.xml", &xml);
    let before = unsupported.package.as_ref().unwrap().parts.clone();
    assert!(defined_names::apply(&mut unsupported, Some(&original.key), renamed.clone()).is_err());
    assert_eq!(unsupported.package.as_ref().unwrap().parts, before);
    defined_names::apply(&mut doc, Some(&original.key), renamed).unwrap();
    let package = doc.package.as_ref().unwrap();
    assert!(
        String::from_utf8_lossy(&package.parts["xl/workbook.xml"]).contains("<!--alias-comment-->")
    );
    assert!(String::from_utf8_lossy(&package.parts[&part]).contains("<!--cell-comment-->"));
    assert_eq!(value(&doc, 0, "A1"), "0.2");
    assert!(
        defined_names::list(&doc)
            .unwrap()
            .iter()
            .find(|e| e.key.name == "割引")
            .unwrap()
            .formula
            .as_ref()
            .unwrap()
            .contains("消費税率")
    );
}

#[test]
fn external_url_fragments_do_not_prevent_name_removal() {
    let mut doc = book();
    let original = entry("税率", None, "=0.1");
    defined_names::apply(&mut doc, None, original.clone()).unwrap();
    let package = std::sync::Arc::make_mut(doc.package.as_mut().unwrap());
    package.parts.insert("xl/worksheets/_rels/sheet1.xml.rels".into(), br##"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId99" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/#overview" TargetMode="External"/></Relationships>"##.to_vec());
    defined_names::remove(&mut doc, &original.key).unwrap();
    assert!(defined_names::list(&doc).unwrap().is_empty());
}

#[test]
fn name_comments_cannot_be_silently_dropped_by_xls_conversion() {
    let mut doc = book();
    let original = entry("税率", None, "=0.1");
    defined_names::apply(&mut doc, None, original).unwrap();
    let package = std::sync::Arc::make_mut(doc.package.as_mut().unwrap());
    let mut xml = package.get("xl/workbook.xml").unwrap();
    xml.child_mut("definedNames")
        .unwrap()
        .child_mut("definedName")
        .unwrap()
        .children
        .insert(0, formats::Node::Raw("<!--must-not-disappear-->".into()));
    package.put("xl/workbook.xml", &xml);
    let before = doc.package.as_ref().unwrap().parts.clone();
    let path = std::env::temp_dir().join(format!(
        "wxele-name-comment-loss-{}-{}.xls",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let error = formats::save(&mut doc, &path).unwrap_err();
    assert!(error.contains("追加の属性・要素"), "{error}");
    assert!(!path.exists());
    assert_eq!(doc.package.as_ref().unwrap().parts, before);
}

#[test]
fn renaming_a_global_name_preserves_each_member_of_print_area_unions() {
    let mut doc = book();
    let global = entry("Body", None, "Sheet1!$B$2:$B$3");
    let local = entry("Body", Some(0), "Sheet1!$D$8");
    defined_names::apply(&mut doc, None, global.clone()).unwrap();
    defined_names::apply(&mut doc, None, local.clone()).unwrap();
    put(&mut doc, 0, "B2", "GLOBAL_BODY");
    put(&mut doc, 0, "B5", "SECOND_AREA");
    put(&mut doc, 0, "D8", "LOCAL_BODY");
    let Content::Sheets(workbook_sheets) = &mut doc.content else {
        unreachable!()
    };
    workbook_sheets[0].print.range = "[0]!Body,Sheet1!$B$5:$B$6".into();

    let renamed = entry("NewBody", None, global.formula.as_deref().unwrap());
    assert!(defined_names::apply(&mut doc, Some(&global.key), renamed).unwrap());
    let path = std::env::temp_dir().join(format!(
        "wxele-renamed-print-area-union-{}.xlsx",
        std::process::id()
    ));
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(
        defined_names::list(&doc)
            .unwrap()
            .iter()
            .any(|definition| definition.key == local.key)
    );
    let range = &sheets(&doc)[0].print.range;
    assert!(range.starts_with("[0]!NewBody,"), "{range}");
    let pages = wxele::layout::pages_for(
        &doc,
        &mut wxele::layout::TextEngine::default(),
        wxele::layout::PrintScope::Sheet(0),
    )
    .unwrap();
    assert_eq!(pages.len(), 2);
    for (page, expected) in pages.iter().zip(["GLOBAL_BODY", "SECOND_AREA"]) {
        let text: String = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                wxele::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, expected);
    }
}

#[test]
fn deleting_names_used_by_print_settings_leaves_the_document_savable() {
    let mut doc = book();
    let area = entry("Body", None, "Sheet1!$B$2:$B$4");
    let title = entry("TitleRows", None, "Sheet1!$1:$1");
    defined_names::apply(&mut doc, None, area.clone()).unwrap();
    defined_names::apply(&mut doc, None, title.clone()).unwrap();
    // An alias makes removal invalidate a print range indirectly.
    defined_names::apply(&mut doc, None, entry("BodyAlias", None, "[0]!Body")).unwrap();
    let Content::Sheets(workbook_sheets) = &mut doc.content else {
        unreachable!()
    };
    workbook_sheets[0].print.range = "[0]!BodyAlias,Sheet1!$B$7:$B$8".into();
    workbook_sheets[0].print.print_title_formula = Some("[0]!TitleRows".into());
    workbook_sheets[0].print.repeat_rows = "1:1".into();

    for (key, setting) in [(&area.key, "印刷範囲"), (&title.key, "繰り返し見出し")] {
        let before = doc.package.clone().unwrap();
        let error = defined_names::remove(&mut doc, key).unwrap_err();
        assert!(error.contains(setting), "{error}");
        assert!(std::sync::Arc::ptr_eq(
            doc.package.as_ref().unwrap(),
            &before
        ));
        assert!(
            defined_names::list(&doc)
                .unwrap()
                .iter()
                .any(|entry| entry.key == *key)
        );
    }
    let path = std::env::temp_dir().join(format!(
        "wxele-kept-print-definitions-{}.xlsx",
        std::process::id()
    ));
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let Content::Sheets(workbook_sheets) = &mut doc.content else {
        unreachable!()
    };
    workbook_sheets[0].print.range = "B2:B4,B7:B8".into();
    workbook_sheets[0].print.print_title_formula = None;
    assert!(defined_names::remove(&mut doc, &area.key).unwrap());
    assert!(defined_names::remove(&mut doc, &title.key).unwrap());
}
