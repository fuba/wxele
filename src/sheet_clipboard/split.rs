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
        if !cell.rich_text_runs.is_empty() || !cell.phonetic_runs.is_empty() {
            return Err(format!(
                "{} に部分書式またはルビがあるため分割できません",
                address(row, left)
            ));
        }
        let end = left + fields.len() as u32 - 1;
        last = last.max(end);
        validate((top, left, bottom, last), doc.sheet_cell_limits())?;
        for col in left + 1..=end {
            if sheet.cell(row, col).is_some_and(|c| !c.input.is_empty()) {
                return Err(format!(
                    "{} にデータがあります。右側に空き列を用意してください",
                    address(row, col)
                ));
            }
        }
        changes.push((row, fields));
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
    for (row, fields) in changes {
        for (i, value) in fields.into_iter().enumerate() {
            let cell = ss[index].ensure_cell(row, left + i as u32);
            cell.set_input(if !value.is_empty() && Cell::needs_text_prefix(&value) {
                format!("'{value}")
            } else {
                value
            });
        }
    }
    doc.dirty = true;
    doc.recalculate();
    Ok(output)
}
