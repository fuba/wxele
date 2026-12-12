use super::*;
use std::cmp::Ordering;
use unicode_normalization::UnicodeNormalization;
#[derive(Clone, Copy)]
pub struct Options {
    pub column: u32,
    pub ascending: bool,
    pub header: bool,
}
#[derive(PartialEq, PartialOrd)]
enum SortKey {
    Number(f64),
    Text(String, Vec<u8>),
    Logical(String),
    Error(String),
}

impl SortKey {
    fn for_cell(cell: &Cell, reading: bool) -> Option<Self> {
        if cell.input.is_empty() {
            return None;
        }
        Some(match cell.value_type {
            4 => Self::Logical(cell.value.to_lowercase()),
            16 => Self::Error(cell.value.to_lowercase()),
            _ => cell.number().map_or_else(
                || {
                    if reading {
                        let (primary, secondary) = reading_key(cell);
                        return Self::Text(primary, secondary);
                    }
                    Self::Text(
                        cell.value
                            .nfc()
                            .collect::<String>()
                            .to_lowercase()
                            .nfc()
                            .collect(),
                        Vec::new(),
                    )
                },
                Self::Number,
            ),
        })
    }
}

#[test]
fn sorted_legacy_notes_move_their_anchor_within_the_selected_columns() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 1).input = "2".into();
    sheet.ensure_cell(2, 1).input = "1".into();
    let anchor = AnchorPoint {
        row: 1,
        column: 2,
        x_offset: 2.,
        y_offset: 3.,
    };
    let note = LegacyCellNote {
        author: String::new(),
        text: "注釈".into(),
        visible: true,
        anchor: Some(DrawingAnchor::TwoCell {
            from: anchor,
            to: AnchorPoint { row: 4, ..anchor },
        }),
        runs: Vec::new(),
        appearance: Default::default(),
        skip_print: false,
        alignment: Default::default(),
    };
    sheet.legacy_notes.insert("A1".into(), note.clone());
    sheet.legacy_notes.insert("C1".into(), note);
    assert!(
        apply(
            &mut doc,
            0,
            (1, 1, 2, 2),
            Options {
                column: 1,
                ascending: true,
                header: false,
            }
        )
        .unwrap()
    );
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let notes = &sheets[0].legacy_notes;
    assert!(!notes.contains_key("A1"));
    assert!(matches!(notes["A2"].anchor,
        Some(DrawingAnchor::TwoCell { from, to })
            if from == (AnchorPoint { row: 2, ..anchor }) && to.row == 5));
    assert!(
        matches!(notes["C1"].anchor, Some(DrawingAnchor::TwoCell { from, .. }) if from == anchor)
    );
}

#[test]
fn sorting_phonetics_refits_automatic_rows_and_preserves_fixed_rows() {
    for fixed in [false, true] {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let sheet = &mut sheets[0];
        let default_height = sheet.default_row_height;
        if fixed {
            sheet.heights.insert(2, 13.);
        }
        for (row, key) in [(1, "2"), (2, "1")] {
            sheet.ensure_cell(row, 1).input = key.into();
        }
        let cell = sheet.ensure_cell(1, 2);
        cell.input = "東京".into();
        cell.original_input = Some(cell.input.clone());
        cell.style.size = 24.;
        cell.phonetic_text = Some("とうきょう".into());
        cell.phonetic_runs.push(PhoneticRun {
            start: 0,
            end: 2,
            text: "とうきょう".into(),
        });
        cell.show_phonetic = true;
        assert!(
            apply(
                &mut doc,
                0,
                (1, 1, 2, 2),
                Options {
                    column: 1,
                    ascending: true,
                    header: false,
                },
            )
            .unwrap()
        );
        let reopened = formats::xlsx::read(formats::xlsx::write(&doc).unwrap()).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let height = sheets[0].row_height(2);
        if fixed {
            assert_eq!(height, 13.);
        } else {
            assert!(height > default_height);
        }
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert!(sheets[0].cell(2, 2).unwrap().shows_current_phonetic());
        assert!((sheets[0].row_height(2) - height).abs() < 0.01);
    }
}

#[test]
fn equivalent_unicode_keys_keep_input_order_and_original_text() {
    let input = ["A\u{306}\u{301}", "A", "ắ", "か\u{3099}", "が", ""];
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    for (index, value) in input.into_iter().enumerate() {
        let row = index as u32 + 1;
        sheets[0].ensure_cell(row, 1).input = value.into();
        sheets[0].ensure_cell(row, 2).input = row.to_string();
    }
    for (ascending, expected) in [(true, [2, 1, 3, 4, 5, 6]), (false, [4, 5, 1, 3, 2, 6])] {
        let mut sorted = doc.clone();
        assert!(
            apply(
                &mut sorted,
                0,
                (1, 1, 6, 2),
                Options {
                    column: 1,
                    ascending,
                    header: false
                }
            )
            .unwrap()
        );
        let Content::Sheets(sheets) = &sorted.content else {
            unreachable!()
        };
        for (index, original_row) in expected.into_iter().enumerate() {
            let row = index as u32 + 1;
            let key = sheets[0]
                .cell(row, 1)
                .map_or("", |cell| cell.input.as_str());
            assert_eq!(key, input[original_row - 1]);
            assert_eq!(
                sheets[0].cell(row, 2).unwrap().input,
                original_row.to_string()
            );
        }
    }
}
fn source_guard(doc: &Document, sheet: &Sheet, area: PrintArea) -> Result<()> {
    if let Some((package, part)) = doc.package.as_ref().zip(sheet.source_part.as_ref()) {
        let xml = package.get(part)?;
        if let Some(data) = xml.child("sheetData") {
            for row in data.elements() {
                for c in row.elements() {
                    if let Some(f) = c.child("f")
                        && matches!(f.attr("t"), Some("array" | "dataTable"))
                    {
                        let a = f
                            .attr("ref")
                            .and_then(range)
                            .or_else(|| {
                                c.attr("r")
                                    .and_then(parse_address)
                                    .map(|(r, c)| (r, c, r, c))
                            })
                            .ok_or("配列数式の範囲が不正です")?;
                        if overlaps(a, area) {
                            return Err(
                                "配列数式・データテーブルを含む範囲の並べ替えは対応中です".into()
                            );
                        }
                    }
                }
            }
        }
    }
    Ok(())
}
/// Stable rectangular row sort. Returns false for an already ordered range.
pub fn apply(
    doc: &mut Document,
    index: usize,
    selection: PrintArea,
    options: Options,
) -> Result<bool> {
    apply_with_reading(doc, index, selection, options, false)
}

pub(crate) fn apply_with_reading(
    doc: &mut Document,
    index: usize,
    selection: PrintArea,
    options: Options,
    reading: bool,
) -> Result<bool> {
    validate(selection, doc.sheet_cell_limits())?;
    if !(selection.1..=selection.3).contains(&options.column) {
        return Err("並べ替えのキー列を選択範囲の中に指定してください".into());
    }
    let area = (
        selection.0 + u32::from(options.header),
        selection.1,
        selection.2,
        selection.3,
    );
    if area.0 >= area.2 {
        return Err("見出しを除いて2行以上を選択してください".into());
    }
    let mut next = doc.clone();
    next.recalculate();
    let ss = sheets(&next)?;
    let sheet = ss.get(index).ok_or("シートがありません")?;
    source_guard(&next, sheet, area)?;
    let merges = merge_ranges(sheet)?;
    for &m in &merges {
        if overlaps(m, area) && (!contains(area, m) || m.0 != m.2) {
            return Err("縦方向の結合や範囲をまたぐ結合セルは並べ替えできません".into());
        }
    }
    let mut rows = (area.0..=area.2)
        .map(|r| {
            (
                r,
                SortKey::for_cell(&effective(sheet, r, options.column), reading),
            )
        })
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| match (&a.1, &b.1) {
        // Blank cells stay last in both directions. Formula empty strings have a text key.
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => {
            let order = a.partial_cmp(b).unwrap_or(Ordering::Equal);
            if options.ascending {
                order
            } else {
                order.reverse()
            }
        }
    });
    if rows
        .iter()
        .enumerate()
        .all(|(i, (r, _))| *r == area.0 + i as u32)
    {
        return Ok(false);
    }
    let mapping = rows
        .iter()
        .enumerate()
        .map(|(i, (r, _))| (*r, area.0 + i as u32))
        .collect::<std::collections::BTreeMap<_, _>>();
    let names = ss.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
    let mut parser = formulas::Parser::with_limits(names.clone(), doc.sheet_cell_limits());
    let mut changed = vec![];
    for (&from, &to) in &mapping {
        for c in area.1..=area.3 {
            let mut cell = effective(sheet, from, c);
            cell.input = parser.shift(
                &cell.input,
                (&sheet.name, from, c),
                (&sheet.name, to, c),
                true,
            )?;
            changed.push((to, c, cell));
        }
    }
    let mut rules = rules::replace(sheet, &[area], &mut parser)?;
    if !sheet.conditional_rules.is_empty() {
        for (&from, &to) in &mapping {
            let band = (from, area.1, from, area.3);
            for rule in rules::copy(sheet, band, &names, doc.sheet_cell_limits())? {
                rules.push(rules::shift(
                    &rule,
                    &sheet.name,
                    &sheet.name,
                    ((from, area.1), (to, area.1)),
                    &mut parser,
                    true,
                    true,
                )?);
                if rules.len() > 100_000 {
                    return Err("並べ替え後の条件付き書式が10万件を超えます".into());
                }
            }
        }
    }
    rules.sort_by_key(|r| r.priority);
    for (i, r) in rules.iter_mut().enumerate() {
        r.priority = i as u32 + 1;
    }
    let merges = merges
        .into_iter()
        .map(|m| {
            if contains(area, m) {
                let r = mapping[&m.0];
                (r, m.1, r, m.3)
            } else {
                m
            }
        })
        .map(rect_text)
        .collect();
    let mapped_row = |row, col| {
        if (area.1..=area.3).contains(&col) {
            mapping.get(&row).copied().unwrap_or(row)
        } else {
            row
        }
    };
    let original_sheets = sheets(doc)?;
    let original_sheet = &original_sheets[index];
    let Content::Sheets(ss) = &mut next.content else {
        unreachable!()
    };
    let sorted_sheet = &mut ss[index];
    if let Some(package) = next.package.as_deref() {
        formats::xlsx::remap_sheet_notes(package, sorted_sheet, original_sheets, |row, col| {
            Ok(Some((mapped_row(row, col), col)))
        })?;
    }
    for (cell, mut note) in std::mem::take(&mut sorted_sheet.legacy_notes) {
        let (row, col) = parse_address(&cell).ok_or("XLS 注釈のセル番地が不正です")?;
        let target = mapped_row(row, col);
        translate_legacy_note(
            &mut note,
            (original_sheet, original_sheet),
            (row, col),
            (target, col),
            doc.sheet_cell_limits(),
        );
        sorted_sheet.legacy_notes.insert(address(target, col), note);
    }
    sorted_sheet.merges = merges;
    sorted_sheet.conditional_rules = rules;
    let mut refit_phonetic_rows = false;
    for (row, column, cell) in changed {
        if cell.shows_current_phonetic() {
            sorted_sheet.track_cell_autofit_row(row, column);
            refit_phonetic_rows = true;
        }
        sorted_sheet.cells.insert(address(row, column), cell);
    }
    next.dirty = true;
    next.recalculate();
    if refit_phonetic_rows && let Content::Sheets(sheets) = &mut next.content {
        crate::layout::TextEngine::default()
            .with_document_language(next.package.as_deref(), |engine| {
                crate::cells::refresh_automatic_row_heights(&mut sheets[index], engine)
            })?;
    }
    *doc = next;
    Ok(true)
}

// Keep unannotated parts of names. Spreadsheet phonetic offsets count UTF-16 units.
fn reading_key(cell: &Cell) -> (String, Vec<u8>) {
    let mut value = cell.value.clone();
    if cell.has_current_phonetic() {
        let base = cell.input.strip_prefix('\'').unwrap_or(&cell.input);
        let runs = cell.effective_phonetic_runs(base);
        if !runs.is_empty() {
            let units: Vec<_> = base.encode_utf16().collect();
            let mut offset = 0;
            value.clear();
            for run in runs.iter() {
                value.push_str(&String::from_utf16_lossy(&units[offset..run.start]));
                value.push_str(&run.text);
                offset = run.end;
            }
            value.push_str(&String::from_utf16_lossy(&units[offset..]));
        }
    }
    let mut primary = String::new();
    let mut marks = Vec::new();
    for ch in value.nfkc().flat_map(char::to_lowercase).nfd() {
        if matches!(ch, '\u{3099}' | '\u{309a}')
            && let Some(last) = marks.last_mut()
        {
            *last = if ch == '\u{3099}' { 2 } else { 4 };
            continue;
        }
        let kana = match ch {
            'ァ'..='ヶ' | 'ヽ' | 'ヾ' => char::from_u32(ch as u32 - 0x60).unwrap(),
            _ => ch,
        };
        let large = match kana {
            'ぁ' => 'あ',
            'ぃ' => 'い',
            'ぅ' => 'う',
            'ぇ' => 'え',
            'ぉ' => 'お',
            'ゃ' => 'や',
            'ゅ' => 'ゆ',
            'ょ' => 'よ',
            'っ' => 'つ',
            'ゎ' => 'わ',
            'ゕ' => 'か',
            'ゖ' => 'け',
            _ => kana,
        };
        primary.push(large);
        marks.push(u8::from(large == kana));
    }
    (primary, marks)
}

#[test]
fn partial_reading_keys_keep_unannotated_text_and_normalize_kana() {
    let mut cell = Cell::default();
    cell.input = "🦀青木さん".into();
    cell.value = cell.input.clone();
    cell.original_input = Some(cell.input.clone());
    cell.phonetic_text = Some("アオキ".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 2,
        end: 4,
        text: "アオキ".into(),
    }];
    assert_eq!(reading_key(&cell).0, "🦀あおきさん");
    cell.input = "別人".into();
    cell.value = cell.input.clone();
    assert_eq!(reading_key(&cell).0, "別人");
    let key = |s: &str| {
        reading_key(&Cell {
            value: s.into(),
            ..Default::default()
        })
    };
    assert_eq!(key("ｶﾞ"), key("が"));
    assert!(key("は") < key("ば") && key("ば") < key("ぱ"));
}
