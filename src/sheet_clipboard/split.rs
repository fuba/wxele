use super::*;

/// Plan every change before touching a cell. Output fields remain literal text.
pub(crate) fn split_column(
    doc: &mut Document,
    index: usize,
    area: PrintArea,
    delimiter: char,
) -> Result<PrintArea> {
    validate(area, doc.sheet_cell_limits())?;
    let (top, left, bottom, right) = area;
    if left != right {
        return Err("分割する列を1列だけ選択してください".into());
    }
    let sheet = sheets(doc)?.get(index).ok_or("シートがありません")?;
    let mut changes = Vec::new();
    let mut last = left;
    let mut bytes = 0;
    for row in top..=bottom {
        if sheet.row_hidden(row) {
            return Err("非表示行を再表示してから分割してください".into());
        }
        let Some(cell) = sheet.cell(row, left) else {
            continue;
        };
        if cell.input.starts_with('=') {
            return Err(format!(
                "{} は数式です。値に変換してから分割してください",
                address(row, left)
            ));
        }
        let text = cell.input.strip_prefix('\'').unwrap_or(&cell.input);
        if !text.contains(delimiter) {
            continue;
        }
        bytes += text.len();
        if bytes > MAX_TEXT {
            return Err("分割する文字列は16 MiB以内にしてください".into());
        }
        let mut records = parse_record(text, delimiter, true)
            .map_err(|err| format!("{}: {err}", address(row, left)))?;
        let fields = records.pop().ok_or("文字列を分割できません")?;
        if fields.len() <= 1 {
            continue;
        }
        let annotations = split_annotations(cell, text, &fields, delimiter)
            .map_err(|err| format!("{}: {err}", address(row, left)))?;
        let end = left + fields.len() as u32 - 1;
        last = last.max(end);
        validate((top, left, bottom, last), doc.sheet_cell_limits())?;
        for col in left..=end {
            sheet.check_cell_write(row, col)?;
        }
        for col in left + 1..=end {
            if sheet.cell(row, col).is_some_and(|c| !c.input.is_empty()) {
                return Err(format!(
                    "{} にデータがあります。右側に空き列を用意してください",
                    address(row, col)
                ));
            }
        }
        changes.push((row, fields, annotations));
    }
    if changes.is_empty() {
        return Err("指定した区切り文字が見つかりません".into());
    }
    let output = (top, left, bottom, last);
    if (left..=last).any(|col| sheet.column_hidden(col))
        || merge_ranges(sheet)?.iter().any(|&m| overlaps(m, output))
    {
        return Err("非表示列や結合セルを含まない範囲を選択してください".into());
    }
    sorting::source_guard(doc, sheet, output)?;
    let Content::Sheets(ss) = &mut doc.content else {
        unreachable!()
    };
    for (row, fields, annotations) in changes {
        let source = annotations
            .as_ref()
            .map(|_| ss[index].cell(row, left).unwrap().clone());
        let mut annotations = annotations.unwrap_or_default().into_iter();
        for (i, value) in fields.into_iter().enumerate() {
            let cell = ss[index].ensure_cell(row, left + i as u32);
            if source.is_some() {
                cell.clear_phonetic();
                cell.rich_text_runs.clear();
                cell.rich_text_edited = true;
            }
            cell.set_input(if !value.is_empty() && Cell::needs_text_prefix(&value) {
                format!("'{value}")
            } else {
                value
            });
            if let (Some(source), Some((rich, runs))) = (&source, annotations.next()) {
                cell.original_input = Some(cell.input.clone());
                cell.rich_text_runs = rich;
                if !runs.is_empty() {
                    cell.phonetic_text = Some(runs.iter().map(|r| r.text.as_str()).collect());
                    cell.phonetic_runs = runs;
                    cell.phonetic_alignment = source.phonetic_alignment;
                    cell.phonetic_font = source.phonetic_font.clone();
                    cell.phonetic_type = source.phonetic_type;
                    cell.show_phonetic = source.show_phonetic;
                    cell.phonetic_visibility = source.phonetic_visibility;
                }
                if cell.shows_current_phonetic() {
                    ss[index].track_cell_autofit_row(row, left + i as u32);
                }
            }
        }
    }
    doc.dirty = true;
    doc.recalculate();
    Ok(output)
}

type Annotations = (Vec<CellTextRun>, Vec<PhoneticRun>);

fn split_annotations(
    cell: &Cell,
    text: &str,
    fields: &[String],
    delimiter: char,
) -> Result<Option<Vec<Annotations>>> {
    if cell.rich_text_runs.is_empty()
        && cell.phonetic_text.is_none()
        && cell.phonetic_runs.is_empty()
    {
        return Ok(None);
    }
    let invalid = "ルビまたは部分書式の範囲を確認してください";
    let ambiguous = "区切りをまたぐルビを分けてから分割してください";
    let rich = &cell.rich_text_runs;
    if cell.original_input.as_deref() != Some(cell.input.as_str())
        || (!rich.is_empty() && !valid_clipboard_text_runs(text, rich))
    {
        return Err(invalid.into());
    }
    let readings = cell.effective_phonetic_runs(text);
    if readings.is_empty() && (cell.phonetic_text.is_some() || !cell.phonetic_runs.is_empty()) {
        return Err(invalid.into());
    }
    // Some editors store a single reading for the entire name.
    let whole = if let [r] = readings.as_ref()
        && r.start == 0
        && r.end == text.encode_utf16().count()
    {
        let parts: Vec<_> = r.text.split(delimiter).collect();
        if parts.len() != fields.len() {
            return Err(ambiguous.into());
        }
        Some(parts)
    } else {
        None
    };
    let mut output = Vec::with_capacity(fields.len());
    let (mut byte, mut unit, mut next) = (0, 0, 0);
    for (i, field) in fields.iter().enumerate() {
        let quoted = text[byte..].starts_with('"');
        let quote = usize::from(quoted);
        byte += quote;
        unit += quote;
        // Each escaped quote consumes two source characters but produces one.
        let mut escaped_bytes = Vec::new();
        let mut escaped_units = Vec::new();
        let mut units = 0;
        for (offset, ch) in field.char_indices() {
            if quoted && ch == '"' {
                escaped_bytes.push(offset + escaped_bytes.len() + 1);
                escaped_units.push(units + escaped_units.len() + 1);
            }
            units += ch.len_utf16();
        }
        let end = byte + field.len() + escaped_bytes.len();
        let limit = unit + units + escaped_units.len();
        let mut styles = Vec::new();
        for mut run in cell_rich_text_slice(rich, byte..end) {
            for p in [&mut run.range.start, &mut run.range.end] {
                *p -= escaped_bytes.partition_point(|&b| b < *p);
            }
            if !run.range.is_empty() {
                styles.push(run);
            }
        }
        if !styles.is_empty() && !valid_clipboard_text_runs(field, &styles) {
            return Err(invalid.into());
        }
        let mut runs = Vec::new();
        if let Some(parts) = &whole {
            if parts[i].is_empty() != field.is_empty() {
                return Err(ambiguous.into());
            }
            if units > 0 {
                runs.push(PhoneticRun {
                    start: 0,
                    end: units,
                    text: parts[i].into(),
                });
            }
            next = 1;
        } else {
            while let Some(r) = readings.get(next).filter(|r| r.start < limit) {
                if r.start < unit || r.end > limit {
                    return Err(ambiguous.into());
                }
                let position =
                    |p: usize| p - unit - escaped_units.partition_point(|&u| u < p - unit);
                runs.push(PhoneticRun {
                    start: position(r.start),
                    end: position(r.end),
                    text: r.text.clone(),
                });
                next += 1;
            }
            let count = runs.len();
            retain_valid_phonetic_runs(field, &mut runs);
            if runs.len() != count {
                return Err(invalid.into());
            }
        }
        output.push((styles, runs));
        byte = end + quote + delimiter.len_utf8();
        unit = limit + quote + delimiter.len_utf16();
    }
    if next != readings.len() {
        return Err(ambiguous.into());
    }
    Ok(Some(output))
}

#[test]
fn splitting_styled_names_keeps_readings_in_both_formats() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else {
        unreachable!()
    };
    ss[0].cells.clear();
    let input = "山田　花子";
    let c = ss[0].ensure_cell(1, 1);
    c.input = input.into();
    c.original_input = Some(input.into());
    c.phonetic_text = Some("やまだ　はなこ".into());
    c.show_phonetic = true;
    c.phonetic_visibility = Some(true);
    c.rich_text_runs = vec![CellTextRun {
        range: 0..input.len(),
        bold: Some(true),
        ..Default::default()
    }];
    let c = ss[0].ensure_cell(2, 1);
    c.input = "👩‍💻　東京".into();
    c.original_input = Some(c.input.clone());
    c.phonetic_text = Some("とうきょう".into());
    c.phonetic_runs = vec![PhoneticRun {
        start: 6,
        end: 8,
        text: "とうきょう".into(),
    }];
    c.phonetic_visibility = Some(false);
    doc.recalculate();
    split_column(&mut doc, 0, (1, 1, 2, 1), '　').unwrap();
    for ext in ["xlsx", "xls"] {
        let mut copy = doc.clone();
        let path = std::env::temp_dir().join(format!("wxele-split-{}.{ext}", new_chart_id()));
        formats::save(&mut copy, &path).unwrap();
        let reopened = formats::open(&path);
        std::fs::remove_file(path).unwrap();
        let Content::Sheets(ss) = reopened.unwrap().content else {
            unreachable!()
        };
        for (r, c, reading) in [(1, 1, "やまだ"), (1, 2, "はなこ"), (2, 2, "とうきょう")]
        {
            let cell = ss[0].cell(r, c).unwrap();
            assert_eq!(
                cell.phonetic_text.as_deref(),
                Some(reading),
                "{ext} {r},{c}"
            );
            assert_eq!(cell.show_phonetic, r == 1);
            let runs = cell.effective_phonetic_runs(&cell.input);
            assert_eq!((runs[0].start, runs[0].end), (0, 2));
            if r == 1 {
                assert!(
                    cell.style.bold || cell.rich_text_runs.iter().any(|r| r.bold == Some(true)),
                    "{ext} {c}"
                );
            }
        }
    }
}

#[test]
fn quoted_fields_remap_styles_and_reject_ambiguous_readings() {
    let input = "\"a\"\"b\",大阪";
    let mut cell = Cell {
        input: input.into(),
        original_input: Some(input.into()),
        rich_text_runs: vec![CellTextRun {
            range: 4..5,
            italic: Some(true),
            ..Default::default()
        }],
        ..Default::default()
    };
    let fields = ["a\"b".into(), "大阪".into()];
    let result = split_annotations(&cell, input, &fields, ',')
        .unwrap()
        .unwrap();
    assert_eq!(result[0].0[0].range, 2..3);
    cell.phonetic_text = Some("不明".into());
    assert!(split_annotations(&cell, input, &fields, ',').is_err());
}
