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
pub(crate) fn source_guard(doc: &Document, sheet: &Sheet, area: PrintArea) -> Result<()> {
    if sheet.cells_protected() {
        return Err("保護されたシートでは並べ替えや重複削除はできません".into());
    }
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
    apply_keys(
        doc,
        index,
        selection,
        &[(options.column, options.ascending)],
        options.header,
        false,
        None,
    )
}

pub(crate) fn apply_keys(
    doc: &mut Document,
    index: usize,
    selection: PrintArea,
    keys: &[(u32, bool)],
    header: bool,
    reading: bool,
    visible: Option<&std::collections::BTreeSet<u32>>,
) -> Result<bool> {
    rearrange(doc, index, selection, keys, header, reading, false, visible).map(|n| n != 0)
}

pub(crate) fn remove_duplicates(
    doc: &mut Document,
    index: usize,
    selection: PrintArea,
    keys: &[(u32, bool)],
    header: bool,
) -> Result<usize> {
    rearrange(doc, index, selection, keys, header, false, true, None)
}

fn rearrange(
    doc: &mut Document,
    index: usize,
    selection: PrintArea,
    keys: &[(u32, bool)],
    header: bool,
    reading: bool,
    unique: bool,
    visible: Option<&std::collections::BTreeSet<u32>>,
) -> Result<usize> {
    validate(selection, doc.sheet_cell_limits())?;
    if keys.is_empty()
        || keys
            .iter()
            .any(|(c, _)| !(selection.1..=selection.3).contains(c))
    {
        return Err("並べ替えのキー列を選択範囲の中に指定してください".into());
    }
    let area = (
        selection.0 + u32::from(header),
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
    // Stable passes from the least significant key. Move cells only once,
    // after all comparisons have used the original calculated values.
    // Keep physical row numbers for relative references, notes and merge anchors.
    let eligible = |row: u32| {
        visible.is_none_or(|set| set.contains(&row))
            && !sheet.row_hidden(row)
            && !sheet.filtered_print_rows.contains(&row)
    };
    let destinations: Vec<_> = crate::cells::format_rows(area.0, area.2, visible)
        .filter(|&row| eligible(row))
        .collect();
    if destinations.len() < 2 {
        return Err("見出しを除いて表示行を2行以上選択してください".into());
    }
    let mut rows = destinations.clone();
    if unique {
        if destinations.len() as u32 != area.2 - area.0 + 1 {
            return Err("非表示行を再表示してから重複を削除してください".into());
        }
        let mut seen = std::collections::HashSet::new();
        rows.retain(|&r| {
            let key: Vec<_> = keys
                .iter()
                .map(|&(c, _)| {
                    let cell = effective(sheet, r, c);
                    match SortKey::for_cell(&cell, false) {
                        None => (0, String::new()),
                        Some(SortKey::Number(n)) => {
                            (1, if n == 0. { "0".into() } else { n.to_string() })
                        }
                        Some(SortKey::Text(s, _)) => (2, s),
                        Some(SortKey::Logical(s)) => (3, s),
                        Some(SortKey::Error(s)) => (4, s),
                    }
                })
                .collect();
            seen.insert(key)
        });
    } else {
        for &(column, ascending) in keys.iter().rev() {
            // Cache only the records taking part in this stable pass.
            let mut keyed: Vec<_> = rows.iter().map(|&row| {
                (row, SortKey::for_cell(&effective(sheet, row, column), reading))
            }).collect();
            keyed.sort_by(|(_, left), (_, right)| {
                match (left, right) {
                    // Empty cells stay last in either direction.
                    (None, None) => Ordering::Equal,
                    (None, Some(_)) => Ordering::Greater,
                    (Some(_), None) => Ordering::Less,
                    (Some(a), Some(b)) => {
                        let order = a.partial_cmp(b).unwrap_or(Ordering::Equal);
                        if ascending { order } else { order.reverse() }
                    }
                }
            });
            rows.clear();
            rows.extend(keyed.into_iter().map(|(row, _)| row));
        }
    }
    let removed = destinations.len() - rows.len();
    if rows == destinations {
        return Ok(0);
    }
    let mapping = rows
        .iter()
        .copied()
        .zip(destinations.iter().copied())
        .collect::<std::collections::BTreeMap<_, _>>();
    let bands = row_bands(&destinations, area.1, area.3);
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
    // A rule covering every sorted row compares the same population after
    // reordering. Splitting it per row would break ranks, scales and duplicates.
    let mut moving = Sheet::new(&sheet.name);
    let mut rules = Vec::new();
    for rule in &sheet.conditional_rules {
        let uniform = rule.range.split_whitespace().all(|token| {
            range(token).is_some_and(|bounds| {
                !overlaps(bounds, area) || (bounds.0 <= area.0 && bounds.2 >= area.2)
            })
        });
        if uniform {
            rules.push(rule.clone());
        } else {
            moving.conditional_rules.push(rule.clone());
        }
    }
    if !moving.conditional_rules.is_empty() {
        rules.extend(rules::replace(&moving, &bands, &mut parser)?);
        for (&from, &to) in &mapping {
            let band = (from, area.1, from, area.3);
            for rule in rules::copy(&moving, band, &names, doc.sheet_cell_limits())? {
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
        .filter_map(|m| {
            if contains(area, m) && eligible(m.0) {
                mapping.get(&m.0).map(|&r| (r, m.1, r, m.3))
            } else {
                Some(m)
            }
        })
        .map(rect_text)
        .collect();
    let mapped_row = |row, col| {
        if (area.1..=area.3).contains(&col) && (area.0..=area.2).contains(&row)
            && destinations.binary_search(&row).is_ok()
        {
            mapping.get(&row).copied()
        } else {
            Some(row)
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
            Ok(mapped_row(row, col).map(|r| (r, col)))
        })?;
    }
    if let Some(package) = next.package.as_mut()
        && let Some(part) = sorted_sheet.source_part.as_deref()
    {
        remap_sorted_hyperlinks(package, part, area, mapped_row)?;
    }
    let mut remaining = 1_000_000usize;
    for link in std::mem::take(&mut sorted_sheet.xls_hyperlinks) {
        if let Some((top, left, bottom, right)) = rules::intersect(link.area, area) {
            remaining = remaining.checked_sub((bottom - top + 1) as usize)
                .ok_or("並べ替え対象のリンク範囲が大きすぎます")?;
            let mut rows: Vec<_> = (top..=bottom).filter_map(|r| mapped_row(r, left)).collect();
            rows.sort_unstable();
            if !rows.iter().copied().eq(top..=bottom) {
                let mut pieces = rules::subtract(link.area, area);
                pieces.extend(row_bands(&rows, left, right));
                sorted_sheet.xls_hyperlinks.extend(pieces.into_iter().map(|area| {
                    XlsHyperlink { area, ..link.clone() }
                }));
                continue;
            }
        }
        sorted_sheet.xls_hyperlinks.push(link);
    }
    for (cell, mut note) in std::mem::take(&mut sorted_sheet.legacy_notes) {
        let (row, col) = parse_address(&cell).ok_or("XLS 注釈のセル番地が不正です")?;
        let Some(target) = mapped_row(row, col) else {
            continue;
        };
        translate_legacy_note(
            &mut note,
            (original_sheet, original_sheet),
            (row, col),
            (target, col),
            doc.sheet_cell_limits(),
        );
        sorted_sheet.legacy_notes.insert(address(target, col), note);
    }
    for &row in &destinations[rows.len()..] {
        for column in area.1..=area.3 {
            sorted_sheet.cells.remove(&address(row, column));
        }
    }
    sorted_sheet.merges = merges;
    sorted_sheet.conditional_rules = rules;
    let mut refit_rows = false;
    for (row, column, cell) in changed {
        if cell.style.wrap || cell.shows_current_phonetic() {
            sorted_sheet.track_cell_autofit_row(row, column);
            refit_rows = true;
        }
        sorted_sheet.cells.insert(address(row, column), cell);
    }
    next.dirty = true;
    next.recalculate();
    if refit_rows && let Content::Sheets(sheets) = &mut next.content {
        crate::layout::TextEngine::default()
            .with_document_language(next.package.as_deref(), |engine| {
                crate::cells::refresh_automatic_row_heights(&mut sheets[index], engine)
            })?;
    }
    *doc = next;
    Ok(if unique { removed } else { 1 })
}

// Only the link's placement changes. Its relationship, destination, tooltip
// and display text travel with the record, including across filtered gaps.
fn remap_sorted_hyperlinks(
    package: &mut Arc<formats::Package>,
    part: &str,
    area: PrintArea,
    mapped_row: impl Fn(u32, u32) -> Option<u32>,
) -> Result<()> {
    use formats::{Node, xlsx::NS};
    let mut root = package.get(part)?;
    let Some(links) = root.child_ns_mut("hyperlinks", NS) else { return Ok(()) };
    let mut children = Vec::new();
    let mut changed = false;
    let mut remaining = 1_000_000usize;
    for node in std::mem::take(&mut links.children) {
        if let Node::Element(link) = &node
            && link.local() == "hyperlink" && link.namespace_uri() == Some(NS)
        {
            let source = link.attr("ref").and_then(range).ok_or("リンク元の範囲が不正です")?;
            if let Some((top, left, bottom, right)) = rules::intersect(source, area) {
                remaining = remaining.checked_sub((bottom - top + 1) as usize)
                    .ok_or("並べ替え対象のリンク範囲が大きすぎます")?;
                let mut rows: Vec<_> = (top..=bottom).filter_map(|r| mapped_row(r, left)).collect();
                rows.sort_unstable();
                if !rows.iter().copied().eq(top..=bottom) {
                    changed = true;
                    let mut pieces = rules::subtract(source, area);
                    pieces.extend(row_bands(&rows, left, right));
                    for piece in pieces {
                        let mut updated = link.clone();
                        let reference = if piece.0 == piece.2 && piece.1 == piece.3 {
                            address(piece.0, piece.1)
                        } else {
                            rect_text(piece)
                        };
                        updated.set("ref", &reference);
                        children.push(Node::Element(updated));
                    }
                    continue;
                }
            }
        }
        children.push(node);
    }
    if changed {
        links.children = children;
        if links.elements().next().is_none() {
            root.remove_ns("hyperlinks", NS);
        }
        Arc::make_mut(package).put(part, &root);
    }
    Ok(())
}

// Called after decomposition of voiced kana and expansion of small kana.
fn kana_vowel(kana: char) -> Option<char> {
    match kana {
        'あ' | 'か' | 'さ' | 'た' | 'な' | 'は' | 'ま' | 'や' | 'ら' | 'わ' => Some('あ'),
        'い' | 'き' | 'し' | 'ち' | 'に' | 'ひ' | 'み' | 'り' | 'ゐ' => Some('い'),
        'う' | 'く' | 'す' | 'つ' | 'ぬ' | 'ふ' | 'む' | 'ゆ' | 'る' => Some('う'),
        'え' | 'け' | 'せ' | 'て' | 'ね' | 'へ' | 'め' | 'れ' | 'ゑ' => Some('え'),
        'お' | 'こ' | 'そ' | 'と' | 'の' | 'ほ' | 'も' | 'よ' | 'ろ' | 'を' => Some('お'),
        _ => None,
    }
}

// Keep unannotated parts of names. Spreadsheet phonetic offsets count UTF-16 units.
fn reading_key(cell: &Cell) -> (String, Vec<u8>) {
    let reading = cell.phonetic_value();
    let value = reading.as_deref().unwrap_or(&cell.value);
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
        // Compare the sound of a prolonged vowel, including after a digraph.
        // NFD represents a voiced iteration mark as ゝ followed by dakuten.
        let prior = primary.chars().next_back();
        let kana = match kana {
            'ー' => prior.and_then(kana_vowel).unwrap_or(kana),
            'ゝ' => prior.filter(|c| matches!(*c, 'あ'..='ん')).unwrap_or(kana),
            _ => kana,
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
    assert!(key("コート") < key("コマ"));
    assert_eq!(key("ｷｬｰ"), key("きゃあ"));
    assert_eq!(key("シール"), key("しいる"));
    assert_eq!(key("ヴーー"), key("ゔうう"));
    assert_eq!(key("ケーキ"), key("けえき"));
    assert_eq!(key("ポート"), key("ぽおと"));
    assert_eq!(key("すゞき"), key("スズキ"));
    assert_eq!(key("サヽキ"), key("ささき"));
    assert_eq!(key("ーAーんー🦀ー").0, "ーaーんー🦀ー");
    assert!(key("は") < key("ば") && key("ば") < key("ぱ"));
}

pub(crate) fn parse_keys(raw: &str, first: u32, ascending: bool) -> Result<Vec<(u32, bool)>> {
    if raw.trim().is_empty() {
        return Ok(vec![(first, ascending)]);
    }
    let input: String = raw.nfkc().collect();
    let mut keys = Vec::new();
    let mut used = std::collections::BTreeSet::new();
    for item in input.split([',', '、']) {
        let item = item.trim();
        let (name, direction) = if let Some(name) = item.strip_prefix(['-', '−']) {
            (name.trim(), false)
        } else if let Some(name) = item.strip_prefix('+') {
            (name.trim(), true)
        } else {
            (item, ascending)
        };
        let Some((_, column)) = name
            .bytes()
            .all(|b| b.is_ascii_alphabetic())
            .then(|| parse_address(&format!("{name}1")))
            .flatten()
        else {
            return Err("キー列は A,B や A,-C のように指定してください".into());
        };
        if !used.insert(column) {
            return Err(format!("キー列 {name} が重複しています"));
        }
        keys.push((column, direction));
    }
    Ok(keys)
}

#[test]
fn sort_sales_by_region_amount_and_reading() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else {
        unreachable!()
    };
    for (r, region, price, name, reading) in [
        (1, "地域", "金額", "名前", ""),
        (2, "B", "100", "山田", "やまだ"),
        (3, "A", "200", "山田", "やまだ"),
        (4, "A", "", "山田", "やまだ"),
        (5, "A", "200", "青木", "あおき"),
        (6, "A", "150", "佐藤", "さとう"),
    ] {
        let s = &mut ss[0];
        s.ensure_cell(r, 1).input = region.into();
        s.ensure_cell(r, 2).input = price.into();
        let cell = s.ensure_cell(r, 3);
        cell.input = name.into();
        if !reading.is_empty() {
            cell.original_input = Some(name.into());
            cell.phonetic_text = Some(reading.into());
            s.ensure_cell(r, 4).input = format!("=B{r}*2");
        }
    }
    for bad in ["A,A", "B,-b", "A,,C", "A1", "+"] {
        assert!(parse_keys(bad, 1, true).is_err());
    }
    let keys = parse_keys("Ａ，－Ｂ、c", 1, true).unwrap();
    assert_eq!(keys, [(1, true), (2, false), (3, true)]);
    assert_eq!(
        parse_keys("+AA,B", 1, false).unwrap(),
        [(27, true), (2, false)]
    );
    let area = (1, 1, 6, 4);
    assert!(apply_keys(&mut doc, 0, area, &[(1, true), (5, true)], true, true, None).is_err());
    assert!(apply_keys(&mut doc, 0, area, &keys, true, true, None).unwrap());
    let Content::Sheets(ss) = &doc.content else {
        unreachable!()
    };
    let cells = &ss[0].cells;
    assert_eq!(cells["A1"].input, "地域");
    assert_eq!(cells["C2"].input, "青木");
    assert_eq!(cells["C3"].input, "山田");
    assert_eq!(cells["D4"].input, "=B4*2");
    assert_eq!(cells["D4"].display, "300");
    assert_eq!(cells["B5"].input, "");
    assert_eq!(cells["A6"].input, "B");
    assert!(!apply_keys(&mut doc, 0, area, &keys, true, true, None).unwrap());
}

// Extend the rectangle across each occupied edge. Queue only newly included
// cells, so a long narrow table does not require repeatedly scanning its sides.
pub(crate) fn current_region(
    sheet: &Sheet,
    at: (u32, u32),
    limits: (u32, u32),
) -> Result<PrintArea> {
    let (mut top, mut left) = at;
    let (mut bottom, mut right) = at;
    validate((top, left, bottom, right), limits)?;
    let occupied = |r, c| sheet.cell(r, c).is_some_and(|cell| !cell.input.is_empty());
    if !occupied(top, left) {
        return Err("表の中の値があるセルを選択してください".into());
    }
    let mut queue = std::collections::VecDeque::from([at]);
    while let Some((r, c)) = queue.pop_front() {
        if r == top && top > 1 && occupied(top - 1, c) {
            top -= 1;
            validate((top, left, bottom, right), limits)?;
            queue.extend((left..=right).map(|x| (top, x)));
        }
        if r == bottom && bottom < limits.0 && occupied(bottom + 1, c) {
            bottom += 1;
            validate((top, left, bottom, right), limits)?;
            queue.extend((left..=right).map(|x| (bottom, x)));
        }
        if c == left && left > 1 && occupied(r, left - 1) {
            left -= 1;
            validate((top, left, bottom, right), limits)?;
            queue.extend((top..=bottom).map(|y| (y, left)));
        }
        if c == right && right < limits.1 && occupied(r, right + 1) {
            right += 1;
            validate((top, left, bottom, right), limits)?;
            queue.extend((top..=bottom).map(|y| (y, right)));
        }
    }
    Ok((top, left, bottom, right))
}

#[derive(Clone, Copy)]
pub(crate) struct SortTable {
    pub area: PrintArea,
    pub body: PrintArea,
}

/// Return the data rows of a structured table for automatic range selection.
/// Explicit subranges keep the user's choice of rows and columns.
pub(crate) fn table_sort_body(
    doc: &Document,
    sheet: &Sheet,
    selected: PrintArea,
) -> Result<Option<SortTable>> {
    let (Some(package), Some(part)) = (doc.package.as_deref(), sheet.source_part.as_deref()) else {
        return Ok(None);
    };
    let single = selected.0 == selected.2 && selected.1 == selected.3;
    let mut body = None;
    for (_, table) in crate::formats::pivot_cache::worksheet_tables(
        package, part, &doc.pivot_record_edits,
    )? {
        let area = table.attr("ref").and_then(range).ok_or("テーブル範囲が不正です")?;
        if !(selected == area || single && contains(area, selected)) {
            continue;
        }
        let count = |name: &str, default: u32| {
            table.attr(name).map_or(Ok(default), |value| {
                value.trim().parse::<u32>().map_err(|_| "テーブルの行数が不正です")
            })
        };
        let headers = count("headerRowCount", 1)?;
        let totals = count("totalsRowCount", 0)?;
        if headers.saturating_add(totals) >= area.2 - area.0 + 1 {
            return Err("テーブルに明細行がありません".into());
        }
        if single && selected.0 > area.2 - totals {
            return Err("合計行以外のセルを選択してください".into());
        }
        if body.is_some() {
            return Err("選択したセルに複数のテーブルが重なっています".into());
        }
        body = Some(SortTable {
            area,
            body: (area.0 + headers, area.1, area.2 - totals, area.3),
        });
    }
    Ok(body)
}

pub(crate) fn sort_region(sheet: &Sheet, at: (u32, u32), limits: (u32, u32)) -> Result<PrintArea> {
    let mut area = current_region(sheet, at, limits)?;
    if area.2 > area.0
        && sheet.cell(area.2, area.1).is_some_and(|cell| {
            matches!(
                cell.display.trim().to_ascii_lowercase().as_str(),
                "合計" | "総合計" | "小計" | "total" | "grand total" | "subtotal"
            )
        })
    {
        area.2 -= 1;
    }
    if at.0 > area.2 {
        return Err("合計行以外のセルを選択してください".into());
    }
    Ok(area)
}

#[test]
fn table_body_respects_current_metadata_including_headerless_resized_tables() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("research/compatibility-fixtures/apache-poi/ExcelPivotTableSample.xlsx");
    let mut doc = crate::formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else { unreachable!() };
    let sheet = sheets.iter().find(|s| {
        s.source_part.as_deref() == Some("xl/worksheets/sheet1.xml")
    }).unwrap();
    let body = |doc: &Document, area| {
        table_sort_body(doc, sheet, area).map(|table| table.map(|t| t.body))
    };
    assert_eq!(body(&doc, (2, 6, 2, 6)).unwrap(), Some((2, 5, 4, 7)));
    assert_eq!(body(&doc, (1, 5, 4, 7)).unwrap(), Some((2, 5, 4, 7)));
    assert_eq!(body(&doc, (2, 6, 3, 6)).unwrap(), None);
    assert_eq!(body(&doc, (3, 8, 3, 8)).unwrap(), None);
    let part = "xl/tables/table1.xml";
    let mut table = doc.package.as_deref().unwrap().get(part).unwrap();
    table.set("ref", "E1:G6");
    table.set("headerRowCount", "0");
    table.set("totalsRowCount", "1");
    doc.pivot_record_edits.insert(part.into(), String::from_utf8(table.bytes()).unwrap());
    assert_eq!(body(&doc, (5, 5, 5, 5)).unwrap(), Some((1, 5, 5, 7)));
    assert!(body(&doc, (6, 6, 6, 6)).is_err());
}
