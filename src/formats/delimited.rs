//! Import a text table as a detached workbook. Export only the selected sheet.
use crate::model::{Content, Document, Kind, Sheet, parse_address};
use crate::sheet_clipboard::{MAX_CELLS, parse_delimited};
use crate::Result;
use std::io::Read;
use std::path::Path;

const MAX_BYTES: usize = 16 * 1024 * 1024;

fn separator(extension: &str) -> Result<char> {
    match extension.to_ascii_lowercase().as_str() {
        "csv" => Ok(','),
        "tsv" => Ok('\t'),
        _ => Err("CSV または TSV を指定してください".into()),
    }
}

fn decode(bytes: &[u8]) -> Result<String> {
    use encoding_rs::{SHIFT_JIS, UTF_8, UTF_16BE, UTF_16LE};
    let (encoding, data) = if let Some(data) = bytes.strip_prefix(b"\xef\xbb\xbf") {
        (UTF_8, data)
    } else if let Some(data) = bytes.strip_prefix(b"\xff\xfe") {
        (UTF_16LE, data)
    } else if let Some(data) = bytes.strip_prefix(b"\xfe\xff") {
        (UTF_16BE, data)
    } else if std::str::from_utf8(bytes).is_ok() {
        (UTF_8, bytes)
    } else {
        (SHIFT_JIS, bytes)
    };
    let text = encoding.decode_without_bom_handling_and_without_replacement(data)
        .ok_or("文字コードを判定できません。UTF-8 で保存し直してください")?;
    if text.chars().any(|c| c < ' ' && !matches!(c, '\r' | '\n' | '\t')) {
        return Err("テキストに使用できない制御文字が含まれています".into());
    }
    Ok(text.into_owned())
}

// Only plain decimal values that survive a round trip are numbers. Preserve
// identifiers, formula-like text and formatting-sensitive fields literally.
fn input(field: String) -> String {
    let digits = field.strip_prefix('-').unwrap_or(&field);
    if field.is_empty() || (digits.len() <= 16
        && digits.bytes().filter(u8::is_ascii_digit).count() <= 15
        && digits.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && field.parse::<f64>().is_ok_and(|n| n.to_string() == field))
    {
        field
    } else {
        format!("'{field}")
    }
}

pub(super) fn read(path: &Path, extension: &str) -> Result<Document> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_BYTES {
        return Err("CSV・TSV は16 MiB以内で指定してください".into());
    }
    let rows = parse_delimited(&decode(&bytes)?, separator(extension)?)
        .map_err(|e| e.replace("貼り付け", "テキストの取り込み"))?;
    let mut doc = Document::new(Kind::Spreadsheet);
    let limits = doc.sheet_cell_limits();
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let sheet = &mut sheets[0];
    if rows.len() > limits.0 as usize || rows.first().is_some_and(|r| r.len() > limits.1 as usize) {
        return Err("行数または列数がワークシートの上限を超えています".into());
    }
    for (r, row) in rows.into_iter().enumerate() {
        for (c, field) in row.into_iter().enumerate() {
            if field.encode_utf16().count() > 32767 {
                return Err(format!("{}行{}列の文字数がセルの上限を超えています", r + 1, c + 1));
            }
            sheet.ensure_cell(r as u32 + 1, c as u32 + 1).input = input(field);
        }
    }
    doc.title = format!("{}（取り込み）", path.file_name().unwrap_or_default().to_string_lossy());
    doc.dirty = true;
    doc.recalculate();
    if let Content::Sheets(sheets) = &mut doc.content {
        crate::cells::fit_imported_fields(&mut sheets[0])?;
    }
    Ok(doc)
}

pub fn encode(
    sheet: &Sheet,
    extension: &str,
    visible: Option<&std::collections::BTreeSet<u32>>,
) -> Result<Vec<u8>> {
    let delimiter = separator(extension)?;
    let (height, width) = sheet.cells.keys().filter_map(|key| parse_address(key))
        .fold((1, 1), |(h, w), (row, col)| (h.max(row), w.max(col)));
    let count = visible.map_or(height as u64, |rows| rows.len() as u64);
    if count == 0 {
        return Err("絞り込みに一致する行がありません".into());
    }
    if count * u64::from(width) > MAX_CELLS {
        return Err("テキスト出力は10万セル以内で指定してください".into());
    }
    let mut out = String::from("\u{feff}");
    let rows: Box<dyn Iterator<Item = u32> + '_> = match visible {
        Some(rows) => Box::new(rows.iter().copied()),
        None => Box::new(1..=height),
    };
    for r in rows {
        for c in 1..=width {
            if c > 1 {
                out.push(delimiter);
            }
            let value = sheet.display_cell(r, c).map_or("", |cell| cell.display.as_str());
            if value.contains([delimiter, '"', '\r', '\n']) {
                out.push('"');
                out.push_str(&value.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(value);
            }
            if out.len() > MAX_BYTES - 2 {
                return Err("出力が16 MiBを超えます".into());
            }
        }
        out.push_str("\r\n");
    }
    Ok(out.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats;
    use std::fs;

    #[test]
    fn import_fits_readings_and_bounds_long_notes() {
        let mut sheet = Sheet::new("名簿");
        sheet.ensure_cell(1, 1).display = "佐藤 一郎".into();
        sheet.ensure_cell(1, 2).display = "さとう　いちろう".into();
        sheet.ensure_cell(1, 3).display = "備考".repeat(200);
        sheet.ensure_cell(2, 4).display = "東京都千代田区".into();
        sheet.ensure_cell(2, 5).display = "東京都千代田区\n丸の内1丁目".into();
        crate::cells::fit_imported_fields(&mut sheet).unwrap();
        assert_eq!(sheet.column_width(1), sheet.default_column_width);
        assert!(sheet.column_width(2) > sheet.default_column_width);
        assert_eq!(sheet.column_width(3), 240.);
        assert!(sheet.column_width(5) >= sheet.column_width(4) + 10.);
        assert!(sheet.row_height(2) > sheet.default_row_height);
        assert!(sheet.cell(1, 3).unwrap().style.wrap);
        assert!(!sheet.cell(1, 2).unwrap().style.wrap);
        assert!(sheet.row_height(1) > sheet.default_row_height);
    }

    #[test]
    fn import_detaches_source_and_preserves_identifiers_and_multiline_fields() {
        let dir = std::env::temp_dir().join(crate::model::new_chart_id());
        fs::create_dir(&dir).unwrap();
        let path = dir.join("商品.CSV");
        let source = "\u{feff}品番,摘要,価格,備考\r\n00123,\"東京,大阪\n\"\"引用\"\"\",120,=2+2\r\n12345678901234567890,Việt🦀,30,\r\n";
        fs::write(&path, source).unwrap();
        let mut doc = formats::open(&path).unwrap();
        assert!(doc.dirty && doc.path.is_none());
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        let sheet = &mut sheets[0];
        assert_eq!(sheet.cell(2, 1).unwrap().display, "00123");
        assert_eq!(sheet.cell(2, 4).unwrap().display, "=2+2");
        assert_eq!(sheet.cell(3, 1).unwrap().display, "12345678901234567890");
        assert!(sheet.column_width(1) > sheet.default_column_width);
        assert_eq!(sheet.column_width(3), sheet.default_column_width);
        assert!(sheet.cell(2, 2).unwrap().style.wrap);
        assert!(sheet.row_height(2) > sheet.row_height(1));
        assert_eq!(encode(sheet, "csv", None).unwrap(), source.as_bytes());
        sheet.ensure_cell(4, 3).input = "=SUM(C2:C3)".into();
        let book = dir.join("商品.xlsx");
        formats::save(&mut doc, &book).unwrap();
        let Content::Sheets(sheets) = formats::open(&book).unwrap().content else { unreachable!() };
        let sheet = &sheets[0];
        assert_eq!(sheet.cell(4, 3).unwrap().display, "150");
        assert_eq!(sheet.cell(2, 1).unwrap().display, "00123");
        assert_eq!(sheet.cell(2, 4).unwrap().display, "=2+2");
        assert_eq!(sheet.cell(3, 1).unwrap().display, "12345678901234567890");
        assert!(sheet.column_width(1) > sheet.default_column_width);
        assert_eq!(sheet.column_width(3), sheet.default_column_width);
        assert!(sheet.cell(2, 2).unwrap().style.wrap);
        assert!(sheet.row_height(2) > sheet.row_height(1));
        let tsv = dir.join("商品.tsv");
        fs::write(&tsv, encode(sheet, "tsv", None).unwrap()).unwrap();
        let Content::Sheets(imported) = formats::open(&tsv).unwrap().content else { unreachable!() };
        assert!(imported[0].cell(2, 2).unwrap().style.wrap);
        assert!(imported[0].row_height(2) > imported[0].row_height(1));
        assert_eq!(imported[0].cell(4, 3).unwrap().input, "150");
        assert_eq!(imported[0].cell(2, 2).unwrap().display, "東京,大阪\n\"引用\"");
        assert_eq!(fs::read(&path).unwrap(), source.as_bytes());
        for file in [path, book, tsv] { fs::remove_file(file).unwrap(); }
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn text_encoding_and_malformed_input() {
        let (sjis, _, errors) = encoding_rs::SHIFT_JIS.encode("あいう,漢字");
        assert!(!errors);
        assert_eq!(decode(&sjis).unwrap(), "あいう,漢字");
        for little in [true, false] {
            let bytes: Vec<_> = "\u{feff}東京\t한국어".encode_utf16()
                .flat_map(|c| if little { c.to_le_bytes() } else { c.to_be_bytes() }).collect();
            assert_eq!(decode(&bytes).unwrap(), "東京\t한국어");
        }
        assert!(decode(b"\xef\xbb\xbf\x80").is_err());
        assert!(decode(b"A\0B").is_err());
        assert!(parse_delimited("a,\"unclosed", ',').is_err());
        assert_eq!(parse_delimited("a,\"b,c\",,\r\n", ',').unwrap()[0], ["a", "b,c", "", ""]);
    }
}
