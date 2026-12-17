use super::*;
use crate::date_format::DateSystem;
use calamine::{Reader, Xls, open_workbook};

// Word uses Windows-1252 to compress Unicode pieces in the binary format.
// Undefined Windows-1252 bytes keep their existing C1 code points on read.
const DOC_COMPRESSED_C1: [u16; 32] = [
    0x20ac, 0x0081, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x008d, 0x017d, 0x008f, 0x0090, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014,
    0x02dc, 0x2122, 0x0161, 0x203a, 0x0153, 0x009d, 0x017e, 0x0178,
];

fn compressed_text_unit(byte: u8) -> u16 {
    match byte {
        0x80..=0x9f => DOC_COMPRESSED_C1[usize::from(byte - 0x80)],
        _ => u16::from(byte),
    }
}

pub fn read_xls(path: &Path) -> Result<Document> {
    let mut book: Xls<_> = open_workbook(path).map_err(|e: calamine::XlsError| e.to_string())?;
    let mut sheets = vec![];
    for name in book.sheet_names() {
        let data = book.worksheet_range(&name).map_err(|e| e.to_string())?;
        let formulas = book.worksheet_formula(&name).ok();
        let mut s = Sheet::new(&name);
        s.visibility = match book
            .sheets_metadata()
            .iter()
            .find(|s| s.name == name)
            .map(|s| s.visible)
        {
            Some(calamine::SheetVisible::Hidden) => SheetVisibility::Hidden,
            Some(calamine::SheetVisible::VeryHidden) => SheetVisibility::VeryHidden,
            _ => SheetVisibility::Visible,
        };
        let start = data.start().unwrap_or((0, 0));
        for (r, c, v) in data.used_cells() {
            let r = r + start.0 as usize;
            let c = c + start.1 as usize;
            let value = v.to_string();
            let input = formulas
                .as_ref()
                .and_then(|f| f.get_value((r as u32, c as u32)))
                .filter(|f| !f.is_empty())
                .map(|f| format!("={}", f.trim_start_matches('=')))
                .unwrap_or_else(|| {
                    let mut text = value.clone();
                    if matches!(v, calamine::Data::String(_)) && Cell::needs_text_prefix(&text) {
                        text.insert(0, '\'');
                    }
                    text
                });
            let extension = book.phonetic_extension(&name, (r as u32, c as u32));
            let (phonetic_text, phonetic_runs) = extension
                .and_then(|raw| {
                    let base = input.strip_prefix('\'').unwrap_or(&input);
                    super::xls_strings::phonetic_content(raw, base)
                })
                .map_or((None, Vec::new()), |(reading, runs)| (Some(reading), runs));
            s.cells.insert(
                address(r as u32 + 1, c as u32 + 1),
                Cell {
                    display: value.clone(),
                    value,
                    original_input: phonetic_text.as_ref().map(|_| input.clone()),
                    xls_phonetic_extension: extension.filter(|_| phonetic_text.is_some()).cloned(),
                    phonetic_alignment: extension
                        .filter(|_| phonetic_text.is_some())
                        .and_then(|raw| super::xls_strings::phonetic_alignment(raw)),
                    phonetic_type: extension
                        .filter(|_| phonetic_text.is_some())
                        .and_then(|raw| super::xls_strings::phonetic_type(raw)),
                    phonetic_text,
                    phonetic_runs,
                    input,
                    ..Default::default()
                },
            );
        }
        sheets.push(s);
    }
    if !sheets.iter().any(|s| s.visibility.visible()) {
        return Err("表示シートがありません".into());
    }
    let mut compound = cfb::open(path).map_err(|error| error.to_string())?;
    let workbook = compound_stream(&mut compound, "/Workbook")
        .or_else(|_| compound_stream(&mut compound, "/Book"))?;
    let (
        indexed_colors,
        r1c1_headings,
        sheet_object_display,
        active_sheet_name,
        print_warnings,
        normal_font,
        first_sheet_name,
        header_picture_groups,
        fonts,
    ) = super::xls_print::read(&workbook, &mut sheets)?;
    for sheet in &mut sheets {
        for (address, cell) in &mut sheet.cells {
            let Some((row, col)) = parse_address(address) else {
                continue;
            };
            if let Some(raw) = book.rich_text_runs(&sheet.name, (row - 1, col - 1)) {
                let text = cell.input.strip_prefix('\'').unwrap_or(&cell.input);
                cell.rich_text_runs = super::xls_strings::rich_text_runs(text, raw, &fonts)?;
                cell.original_input = Some(cell.input.clone());
            }
        }
    }
    let mut d = Document::new(Kind::Spreadsheet);
    let protection = super::xls_protection::read(&workbook)?;
    d.xls_workbook_protection = (protection != Default::default()).then_some(protection);
    d.xls_header_picture_groups = header_picture_groups;
    d.xls_defined_names =
        super::xls_print_names::read_defined_names(&workbook, book.defined_names())?;
    if d.xls_defined_names
        .iter()
        .any(|name| name.formula.is_none())
    {
        d.warnings.push("未対応の式または属性を持つ XLS の名前定義があります。この定義を保持できない形式への保存は中止します。".into());
    }
    d.warnings.extend(print_warnings);
    if book.has_1904_epoch() {
        d.date_system = DateSystem::Excel1904;
    }
    d.warnings.extend(super::xls_charts::read(
        &workbook,
        &mut sheets,
        d.date_system,
    )?);
    if sheets.iter().any(|sheet| {
        !sheet.xls_header_pictures.is_empty()
            || sheet
                .charts
                .iter()
                .any(|chart| !chart.xls_header_pictures.is_empty())
    }) {
        d.warnings.push("XLS のヘッダー／フッター画像は再保存時に保持します。印刷表示は対応する埋め込み PNG・JPEG に限ります。".into());
    }
    d.warnings.extend(sheets.iter().filter_map(|sheet| {
        sheet
            .print
            .unsupported_legacy_print_range
            .as_ref()
            .map(|reason| format!("{}: XLS印刷範囲を解釈できません。{reason}", sheet.name))
    }));
    d.warnings.extend(sheets.iter()
        .filter(|sheet| !sheet.print.unsupported_print_titles.is_empty())
        .map(|sheet| {
            format!(
                "{}: 繰り返し見出しは、同じシートの行全体または列全体を指定すると印刷できます。",
                sheet.name
            )
        })
    );
    let name_map = super::xls_print_names::user_name_indexes(&workbook)?;
    for sheet in sheets.iter_mut().filter(|s| !s.xls_validation.is_empty()) {
        super::xls_validation::normalize_names(sheet, &name_map);
        if let Err(message) = super::xls_validation::rules_named(sheet, &super::Element::new("worksheet"), &d.xls_defined_names) {
            d.warnings.push(message);
        }
    }
    if sheets.iter().any(|sheet| !sheet.xls_hyperlinks.is_empty()) {
        d.warnings.push("旧 XLS のセルリンクは XLS で再保存すると保持されます。ブック内のリンクは Ctrl+[ で移動できます。外部リンクは開きません。XLSX への変換はブック内・Web・メール・ファイルのリンクに対応します。".into());
    }
    d.warnings.extend(sheets.iter().filter(|sheet| sheet.unsupported_xls_conditional).map(|sheet| {
            format!(
                "{}: 元の XLS の条件付き書式は読み込めません。XLS の再保存は停止します。XLSX に変換すると元の条件付き書式は含まれません。",
                sheet.name
            )
    }));
    if let Ok(metadata) = compound_stream(&mut compound, super::outline_hidden::XLS_STREAM) {
        super::outline_hidden::restore_book(&mut sheets, &metadata);
    }
    d.content = Content::Sheets(sheets);
    d.indexed_colors = indexed_colors;
    d.workbook_normal_font = normal_font;
    d.r1c1_headings = r1c1_headings;
    d.active_sheet_name = active_sheet_name.filter(|name| {
        matches!(&d.content, Content::Sheets(sheets) if sheets.iter().any(|s| s.visibility.visible() && &s.name == name))
    });
    d.sheet_object_display = sheet_object_display;
    d.first_sheet_name = first_sheet_name.filter(|name| {
        matches!(&d.content, Content::Sheets(sheets) if sheets.iter().any(|s| s.visibility.visible() && &s.name == name))
    });
    d.warnings.push("XLS はセル書式・ふりがな・印刷設定や対応するグラフを読み書きできます。一部の図形・書式・数式には形式固有の制約があります。元ファイルを残すには、別名で保存してください。".into());
    Ok(d)
}
const LEGACY_STREAM_LIMIT: u64 = 128 * 1024 * 1024;

#[cfg(test)]
fn stream(path: &Path, name: &str) -> Result<Vec<u8>> {
    let mut compound = cfb::open(path).map_err(|error| error.to_string())?;
    compound_stream(&mut compound, name)
}

fn compound_stream<F: Read + std::io::Seek>(
    c: &mut cfb::CompoundFile<F>,
    name: &str,
) -> Result<Vec<u8>> {
    let mut b = vec![];
    c.open_stream(name)
        .map_err(|e| e.to_string())?
        .take(LEGACY_STREAM_LIMIT)
        .read_to_end(&mut b)
        .map_err(|e| e.to_string())?;
    Ok(b)
}
fn u16at(b: &[u8], i: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        b.get(i..i + 2)
            .ok_or("旧形式のデータが切れています")?
            .try_into()
            .unwrap(),
    ))
}
fn u32at(b: &[u8], i: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(i..i + 4)
            .ok_or("旧形式のデータが切れています")?
            .try_into()
            .unwrap(),
    ))
}
fn utf16(b: &[u8]) -> String {
    String::from_utf16_lossy(
        &b.chunks_exact(2)
            .map(|s| u16::from_le_bytes([s[0], s[1]]))
            .collect::<Vec<_>>(),
    )
}

#[derive(Default)]
struct DocFields {
    // Each stack entry records whether the field has passed its separator.
    fields: Vec<bool>,
    instructions: usize,
    malformed: bool,
}

impl DocFields {
    // None marks field controls and instructions. Visible results are protected.
    fn visible(&mut self, unit: u32) -> Option<bool> {
        match unit {
            0x13 => {
                self.fields.push(false);
                self.instructions += 1;
            }
            0x14 => match self.fields.last_mut() {
                Some(result) if !*result => {
                    *result = true;
                    self.instructions -= 1;
                }
                _ => self.malformed = true,
            },
            0x15 => match self.fields.pop() {
                Some(false) => self.instructions -= 1,
                Some(true) => {}
                None => self.malformed = true,
            },
            _ => return (self.instructions == 0).then_some(!self.fields.is_empty()),
        }
        None
    }

    fn finish(self) -> Result<()> {
        if self.malformed || !self.fields.is_empty() {
            return Err("doc のフィールド区切りが不正です".into());
        }
        Ok(())
    }
}

fn retain_doc_field_results(text: &mut String) -> Result<()> {
    let mut fields = DocFields::default();
    text.retain(|ch| fields.visible(ch.into()).is_some());
    fields.finish()
}

#[derive(Debug, PartialEq)]
struct EqRuby<'a> {
    text: std::borrow::Cow<'a, str>,
    operand: &'a str,
    reading_region: &'a str,
    argument_region: &'a str,
    base_operand: &'a str,
    cached: &'a str,
    size: Option<u16>,
    size_region: Option<&'a str>,
    raise_half_points: u16,
    raise_region: &'a str,
    font: Option<&'a str>,
    alignment: &'static str,
    alignment_region: &'a str,
    justification_region: Option<&'a str>,
    overlay_region: &'a str,
}

fn doc_visible_character(ch: char) -> char {
    match ch {
        '\u{7}' => '\t',
        '\u{b}' => '\n',
        '\u{1e}' => '\u{2011}',
        '\u{1f}' => '\u{ad}',
        _ => ch,
    }
}

fn doc_visible_text(text: &str) -> String {
    text.chars().map(doc_visible_character).collect()
}

fn doc_ruby_fields(text: &str) -> Vec<(std::ops::Range<usize>, EqRuby<'_>)> {
    let mut fields = DocFields::default();
    let mut visible = 0;
    let mut instruction = None;
    let mut result = None;
    let mut rubies = Vec::new();
    for (index, ch) in text.char_indices() {
        match ch {
            '\u{13}' => {
                instruction = fields.fields.is_empty().then_some(index + 1);
                result = None;
            }
            '\u{14}' if fields.fields.len() == 1 => result = Some((index, visible)),
            '\u{15}' if fields.fields.len() == 1 => {
                if let (Some(start), Some((separator, offset))) =
                    (instruction.take(), result.take())
                    && let Some(reading) =
                        eq_ruby_reading(&text[start..separator], &text[separator + 1..index])
                {
                    rubies.push((offset..visible, reading));
                }
            }
            _ => {}
        }
        if fields.visible(ch.into()).is_some() {
            visible += doc_visible_character(ch).len_utf8();
        }
    }
    rubies
}

fn project_doc_rubies(
    story: &mut Element,
    rubies: Vec<(std::ops::Range<usize>, EqRuby<'_>)>,
    mut base_size: impl FnMut(usize, &Element, usize, usize) -> Result<Option<u16>>,
) -> Result<bool> {
    let mut fields = rubies.into_iter().peekable();
    let mut start = 0;
    let mut changed = false;
    for (index, paragraph) in story
        .elements_mut()
        .filter(|element| element.local() == "p")
        .enumerate()
    {
        let end = start + docx::paragraph_text(paragraph).len();
        while fields.peek().is_some_and(|(range, _)| range.start < end) {
            let (range, reading) = fields.next().unwrap();
            if range.start < start || range.end > end {
                continue;
            }
            let Some(size) = base_size(index, paragraph, range.start, range.start - start)? else {
                continue;
            };
            let mut cursor = start;
            changed |= super::word_selection::patch_ruby_reading(
                paragraph,
                &range,
                Some(super::word_selection::RubyReading {
                    text: &reading.text,
                    size: reading.size,
                    raise_half_points: reading.raise_half_points,
                    font: reading.font,
                    alignment: reading.alignment,
                    base_sizes: &[],
                    format_only: false,
                }),
                size,
                &mut cursor,
                None,
                None,
            )?
            .unwrap_or(false);
        }
        start = end + 1;
    }
    Ok(changed)
}

fn project_doc_body_rubies(package: &mut Package, root: &mut Element, units: &[u16]) -> Result<()> {
    if !units.contains(&0x13) {
        return Ok(());
    }
    let raw = String::from_utf16_lossy(units);
    let rubies = doc_ruby_fields(&raw);
    if rubies.is_empty() {
        return Ok(());
    }
    // The legacy text still has one paragraph for each table marker. Locate
    // fields before grouping cells and dropping the extra row paragraphs.
    package.put("word/document.xml", root);
    let flat = docx::read(package.clone())?;
    let starts = rubies.iter().map(|(range, _)| range.start);
    let sizes = super::word_selection::ruby_base_sizes(&flat, starts.clone())?;
    let sizes: BTreeMap<_, _> = starts.zip(sizes).collect();
    let body = root.child_mut("body").ok_or("文書本文がありません")?;
    project_doc_rubies(body, rubies, |_, _, start, _| {
        Ok(sizes.get(&start).copied().flatten())
    })?;
    Ok(())
}

fn doc_table_fields_are_inline_ruby(units: &[u16]) -> bool {
    let mut inside = false;
    let mut fields = 0;
    for &unit in units {
        match unit {
            0x13 if !inside => inside = true,
            0x15 if inside => {
                inside = false;
                fields += 1;
            }
            0x13 | 0x15 => return false,
            0x07 | 0x0c | 0x0d if inside => return false,
            _ => {}
        }
    }
    !inside && (fields == 0 || fields == doc_ruby_fields(&String::from_utf16_lossy(units)).len())
}

#[test]
fn doc_table_ruby_fields_must_stay_inside_a_single_cell_paragraph() {
    for (story, inline) in [
        ("\u{13} EQ \\o(\\s\\up 10(かわ),川)\u{14}川\u{15}\u{7}", true),
        ("\u{13} EQ \\o(\\s\\up 10(かわ),川)\u{14}川\u{7}\u{15}", false),
        ("\u{13} PAGE \u{14}1\u{15}\u{7}", false),
    ] {
        assert_eq!(doc_table_fields_are_inline_ruby(&story.encode_utf16().collect::<Vec<_>>()), inline);
    }
}

fn eq_ruby_reading<'a>(instruction: &'a str, cached: &'a str) -> Option<EqRuby<'a>> {
    let instruction = instruction.trim();
    let (name, switches) = instruction.split_once(char::is_whitespace)?;
    if !name.eq_ignore_ascii_case("EQ") || cached.trim().is_empty() {
        return None;
    }
    let mut quoted = false;
    let overlay = switches.char_indices().find_map(|(index, ch)| {
        if ch == '"' {
            quoted = !quoted;
        }
        (!quoted && ch == '\\' && switches[index..].starts_with(r"\o")).then_some(index)
    })?;
    let (options, operands) = switches.split_at(overlay);
    let operands = &operands[2..];
    if !options.trim().is_empty() && !options.trim_start().starts_with(r"\*") {
        return None;
    }
    let alignment_start = operands;
    let operands = operands.trim_start();
    let justification_region = options.split(r"\*").skip(1).find_map(|switch| {
        let number = switch.trim_start().strip_prefix("jc")?.trim();
        matches!(number, "0" | "1" | "2" | "3" | "4").then_some(number)
    });
    let (alignment, operands) = if let Some(rest) = operands.strip_prefix(r"\al") {
        ("left", rest)
    } else if let Some(rest) = operands.strip_prefix(r"\ar") {
        ("right", rest)
    } else if let Some(rest) = operands.strip_prefix(r"\ad") {
        (
            if justification_region == Some("2") {
                "distributeSpace"
            } else {
                "distributeLetter"
            },
            rest,
        )
    } else {
        ("center", operands.strip_prefix(r"\ac").unwrap_or(operands))
    };
    let operands = operands.trim_start();
    let alignment_region = &alignment_start[..alignment_start.len() - operands.len()];
    let overlay_region = alignment_start.strip_suffix(')')?;
    let operands = operands.strip_prefix('(')?.strip_suffix(')')?;
    let operands = operands.trim_start().strip_prefix(r"\s")?;
    let operands = operands.trim_start().strip_prefix(r"\up")?;
    let (raise_region, operands) = operands.split_once('(')?;
    let raise = raise_region.trim();
    let raise = if raise.is_empty() {
        2
    } else {
        raise.parse::<u16>().ok()?
    };
    let raise_half_points = raise.saturating_mul(2).min(i16::MAX as u16);
    let mut escaped = false;
    let close = operands.char_indices().find_map(|(index, ch)| {
        if std::mem::take(&mut escaped) {
            return None;
        }
        escaped = ch == '\\';
        (ch == ')').then_some(index)
    })?;
    let (reading, base) = operands.split_at(close);
    let base = &base[1..];
    let padding = base.len() - base.trim_start().len();
    let reading_region = &operands[..close + 1 + padding];
    let base = base.trim_start().strip_prefix([',', ';'])?;
    let operand = reading;
    let reading = eq_ruby_operand(operand)?;
    let base_operand = base.trim();
    let base = eq_ruby_operand(base_operand)?;
    let size_switch = options.split(r"\*").skip(1).find_map(|switch| {
        let region = switch.trim_start().strip_prefix("hps")?;
        let value = region.trim().parse::<u16>().ok()?;
        // Leave the separator before the next field switch intact.
        let end = region
            .char_indices()
            .next_back()
            .filter(|(_, character)| character.is_whitespace())
            .map_or(region.len(), |(index, _)| index);
        let region = &region[..end];
        (1..=200).contains(&value).then_some((value, region))
    });
    let font = options.split(r"\*").skip(1).find_map(|switch| {
        let font = switch.trim().strip_prefix("\"Font:")?.strip_suffix('"')?;
        (!font.trim().is_empty()
            && font.len() <= 128
            && !font.contains('"')
            && !font.chars().any(char::is_control))
        .then_some(font)
    });
    // The cached field result disambiguates spaces in the base from EQ syntax.
    (base == cached.trim()).then_some(EqRuby {
        text: reading,
        operand,
        reading_region,
        argument_region: operands,
        base_operand,
        cached,
        size: size_switch.map(|(size, _)| size),
        size_region: size_switch.map(|(_, region)| region),
        raise_half_points,
        raise_region,
        font,
        alignment,
        alignment_region,
        justification_region,
        overlay_region,
    })
}

const EQ_RUBY_PUNCTUATION: [char; 5] = ['(', ')', '\\', ',', ';'];

fn eq_ruby_operand(value: &str) -> Option<std::borrow::Cow<'_, str>> {
    use std::borrow::Cow;
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        return None;
    }
    if !value.contains(EQ_RUBY_PUNCTUATION) {
        return Some(Cow::Borrowed(value));
    }
    let mut decoded = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            decoded.push(
                chars
                    .next()
                    .filter(|next| EQ_RUBY_PUNCTUATION.contains(next))?,
            );
        } else if EQ_RUBY_PUNCTUATION.contains(&ch) {
            return None;
        } else {
            decoded.push(ch);
        }
    }
    Some(Cow::Owned(decoded))
}
#[test]
fn legacy_ruby_field_uses_visible_utf8_offsets() {
    let text = concat!(
        "🦀\r",
        "\u{13} IF \u{13} PAGE \u{14}1\u{15}\u{14}前\u{15}",
        "\u{13} EQ \\* hps16 \\* \"Font:Test\\o\" \\o \\ad ( \\s \\up 10 (とう きょう) , 東京 )\u{14}東京\u{15}",
        "\u{13} EQ \\o(\\s\\up 10(おおさか),大阪)\u{14}別\u{15}",
    );
    assert_eq!(
        doc_ruby_fields(text),
        [(
            "🦀\r前".len().."🦀\r前東京".len(),
            EqRuby {
                text: "とう きょう".into(),
                operand: "とう きょう",
                reading_region: "とう きょう) ",
                argument_region: "とう きょう) , 東京 ",
                base_operand: "東京",
                cached: "東京",
                size: Some(16),
                size_region: Some("16"),
                raise_half_points: 20,
                raise_region: " 10 ",
                font: Some(r"Test\o"),
                alignment: "distributeLetter",
                alignment_region: r" \ad ",
                justification_region: None,
                overlay_region: r" \ad ( \s \up 10 (とう きょう) , 東京 ",
            }
        )]
    );
    for (switch, alignment) in [
        (r"\al", "left"),
        (r"\ac", "center"),
        (r"\ar", "right"),
        (r"\ad", "distributeLetter"),
    ] {
        for separator in [',', ';'] {
            let instruction = format!(r"EQ \o{switch}(\s\up 10(とうきょう){separator}東京)");
            assert_eq!(
                eq_ruby_reading(&instruction, "東京").unwrap().alignment,
                alignment
            );
            assert!(eq_ruby_reading(&instruction, "京都").is_none());
        }
    }
    let default_raise = eq_ruby_reading(r"EQ \o(\s\up(とうきょう),東京)", "東京").unwrap();
    assert_eq!(default_raise.text, "とうきょう");
    assert_eq!(default_raise.raise_half_points, 4);
    assert!(eq_ruby_reading(r"EQ \o(\s\up foo(とうきょう),東京)", "東京").is_none());
    let ruby = eq_ruby_reading(r"EQ \o(\s\up(とう\,きょう\)\\),東京\(都\))", "東京(都)").unwrap();
    assert_eq!(ruby.text, "とう,きょう)\\");
    assert!(eq_ruby_reading(r"EQ \o(\s\up(とう\x),東京)", "東京").is_none());
}

const DOC_PAGE_BORDER_STYLES: &[(u8, &str)] = &[
    (1, "single"),
    (2, "thick"),
    (3, "double"),
    (6, "dotted"),
    (7, "dashed"),
    (8, "dotDash"),
    (9, "dotDotDash"),
    (10, "triple"),
    (11, "thinThickSmallGap"),
    (12, "thickThinSmallGap"),
    (13, "thinThickThinSmallGap"),
    (14, "thinThickMediumGap"),
    (15, "thickThinMediumGap"),
    (16, "thinThickThinMediumGap"),
    (17, "thinThickLargeGap"),
    (18, "thickThinLargeGap"),
    (19, "thinThickThinLargeGap"),
    (20, "wave"),
    (21, "doubleWave"),
    (22, "dashSmallGap"),
    (23, "dashDotStroked"),
    (24, "threeDEmboss"),
    (25, "threeDEngrave"),
    (26, "outset"),
    (27, "inset"),
];

const DOC_INDEXED_COLORS: [&str; 17] = [
    "auto", "000000", "0000FF", "00FFFF", "00FF00", "FF00FF", "FF0000", "FFFF00", "FFFFFF",
    "000080", "008080", "008000", "800080", "800080", "808000", "808080", "C0C0C0",
];

fn doc_border(
    borders: &mut Element,
    edge: &str,
    operand: &[u8],
    warnings: &mut Vec<String>,
) -> Result<()> {
    let (width, kind, flags, color) = match operand {
        [width, kind, color, flags] => (
            *width,
            *kind,
            *flags,
            DOC_INDEXED_COLORS
                .get(usize::from(*color))
                .unwrap_or(&"auto")
                .to_string(),
        ),
        [8, red, green, blue, automatic, width, kind, flags, _] => (
            *width,
            *kind,
            *flags,
            if *automatic == 0xFF {
                "auto".into()
            } else {
                format!("{red:02X}{green:02X}{blue:02X}")
            },
        ),
        _ => return Err("doc の罫線データが不正です".into()),
    };
    borders.remove_ns(
        edge,
        "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
    );
    if kind == 0 {
        return Ok(());
    }
    let kind_code = if kind == 5 { 1 } else { kind };
    let Some((_, style)) = DOC_PAGE_BORDER_STYLES
        .iter()
        .find(|(code, _)| *code == kind_code)
    else {
        warnings.push(format!(
            "旧 doc の罫線の種類 0x{kind:02X} は取り込み未対応です。"
        ));
        return Ok(());
    };
    let mut border = borders
        .new_child(edge)
        .with("w:val", style)
        .with("w:sz", &width.max(2).to_string())
        .with("w:space", &(flags & 31).to_string())
        .with("w:color", &color);
    if flags & 0x20 != 0 {
        border.set("w:shadow", "1");
    }
    if flags & 0x40 != 0 {
        border.set("w:frame", "1");
    }
    borders.push(border);
    Ok(())
}

fn doc_section_operand_length(opcode: u16, properties: &[u8]) -> Result<usize> {
    Ok(match opcode >> 13 {
        0 | 1 => 1,
        2 | 4 | 5 => 2,
        3 => 4,
        6 => {
            1 + usize::from(
                *properties
                    .get(2)
                    .ok_or("doc のセクション書式が切れています")?,
            )
        }
        _ => 3,
    })
}

fn doc_section_properties(
    word: &[u8],
    offset: u32,
    warnings: &mut Vec<String>,
) -> Result<(Element, &'static str)> {
    let mut section = Element::new("w:sectPr").with(
        "xmlns:w",
        "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
    );
    let mut size = section
        .new_child("pgSz")
        .with("w:w", "12240")
        .with("w:h", "15840");
    let mut margins = section.new_child("pgMar");
    let mut paper_sources = section.new_child("paperSrc");
    let mut borders = section.new_child("pgBorders");
    let mut columns = section.new_child("cols");
    let mut column_count = 1;
    let mut equal_width = true;
    let mut widths = [None; 44];
    let mut gaps = [0; 44];
    let mut right_to_left = false;
    let mut rtl_gutter = false;
    let mut line_numbers = section.new_child("lnNumType");
    let mut line_interval = 0;
    let mut page_numbers = section.new_child("pgNumType");
    let mut footnote_position = None;
    let mut note_formats = [None; 2];
    let mut note_restarts = [None; 2];
    let mut note_offsets = [None; 2];
    let mut page_restart = false;
    let mut page_start_97 = 0;
    let mut page_start = None;
    let mut grid_mode = 0;
    let mut grid_pitch = None;
    let mut grid_char_space = None;
    let mut text_flow = None;
    let mut end = "nextPage";
    if offset != u32::MAX {
        let offset = offset as usize;
        let length = u16at(word, offset)? as usize;
        let mut properties = word
            .get(offset + 2..)
            .and_then(|bytes| bytes.get(..length))
            .ok_or("doc のセクション書式が切れています")?;
        while !properties.is_empty() {
            let opcode = u16at(properties, 0)?;
            let length = doc_section_operand_length(opcode, properties)?;
            let operand = properties
                .get(2..2 + length)
                .ok_or("doc のセクション書式が切れています")?;
            properties = &properties[2 + length..];
            let name = match opcode {
                0xB017 => "w:header",
                0xB018 => "w:footer",
                0xB021 => "w:left",
                0xB022 => "w:right",
                0xB025 => "w:gutter",
                0x9023 => "w:top",
                0x9024 => "w:bottom",
                _ => "",
            };
            if !name.is_empty() {
                let value = u16at(operand, 0)?;
                let value = if matches!(opcode, 0x9023 | 0x9024) {
                    i32::from(value as i16)
                } else {
                    i32::from(value)
                };
                margins.set(name, &value.to_string());
            }
            match opcode {
                0x5007 | 0x5008 => {
                    let name = if opcode == 0x5007 { "w:first" } else { "w:other" };
                    let source = u16at(operand, 0)?;
                    if source == 0 {
                        paper_sources.remove_attribute(name);
                    } else {
                        paper_sources.set(name, &source.to_string());
                    }
                }
                0x303B => {
                    footnote_position = match operand[0] {
                        1 => Some("pageBottom"),
                        2 => Some("beneathText"),
                        _ => None,
                    };
                }
                0x3012 => docx::set_value_property(
                    &mut section,
                    "noEndnote",
                    if operand[0] == 0 { "1" } else { "0" },
                ),
                0x303C => note_restarts[0] = doc_footnote_restart(operand[0]),
                0x303E if operand[0] < 2 => note_restarts[1] = doc_footnote_restart(operand[0]),
                0x503F | 0x5041 => {
                    let value = u16at(operand, 0)?;
                    note_offsets[usize::from(opcode == 0x5041)] =
                        (value <= 16383 && value != 1).then(|| i32::from(value) - 1);
                }
                0x5040 | 0x5042 => {
                    let code = u16at(operand, 0)?;
                    let format = doc_footnote_number_format(code);
                    note_formats[usize::from(opcode == 0x5042)] = Some(format.unwrap_or("decimal"));
                    if format.is_none() {
                        warnings.push(format!(
                            "旧 doc の脚注番号書式 0x{code:02X} は十進数で表示します。"
                        ));
                    }
                }
                0x5032 => grid_mode = u16at(operand, 0)?,
                0x5033 => text_flow = Some(u16at(operand, 0)?),
                0x9031 => grid_pitch = Some(u16at(operand, 0)?),
                0x7030 => grid_char_space = Some(u32at(operand, 0)? as i32),
                0x702B..=0x702E | 0xD234..=0xD237 => {
                    let index = if opcode < 0x8000 {
                        opcode - 0x702B
                    } else {
                        opcode - 0xD234
                    };
                    doc_border(
                        &mut borders,
                        ["top", "left", "bottom", "right"][usize::from(index)],
                        operand,
                        warnings,
                    )?;
                }
                0x522F => {
                    let value = operand[0];
                    borders.set(
                        "w:display",
                        match value & 7 {
                            1 => "firstPage",
                            2 => "notFirstPage",
                            _ => "allPages",
                        },
                    );
                    borders.set(
                        "w:zOrder",
                        if (value >> 3) & 3 == 1 {
                            "back"
                        } else {
                            "front"
                        },
                    );
                    borders.set(
                        "w:offsetFrom",
                        if value >> 5 == 1 { "page" } else { "text" },
                    );
                }
                0xF203 | 0xF204 => {
                    let index = usize::from(operand[0]);
                    let value = u16at(operand, 1)?;
                    if index >= widths.len() {
                        return Err("doc の段番号が不正です".into());
                    }
                    if opcode == 0xF203 {
                        widths[index] = Some(value);
                    } else {
                        gaps[index] = value;
                    }
                }
                0x3005 => equal_width = operand[0] != 0,
                0x3009 => {
                    end = match operand[0] {
                        0 => "continuous",
                        1 => "nextColumn",
                        3 => "evenPage",
                        4 => "oddPage",
                        _ => "nextPage",
                    }
                }
                0x301D if operand[0] == 2 => size.set("w:orient", "landscape"),
                0x301D => size.remove_attribute("w:orient"),
                0x500B => {
                    column_count = usize::from(u16at(operand, 0)?) + 1;
                    if column_count > widths.len() {
                        return Err("doc の段数が不正です".into());
                    }
                }
                0x900C => columns.set("w:space", &u16at(operand, 0)?.to_string()),
                0x3019 => columns.set("w:sep", if operand[0] == 0 { "0" } else { "1" }),
                0x300A => docx::set_value_property(
                    &mut section,
                    "titlePg",
                    if operand[0] == 0 { "0" } else { "1" },
                ),
                0x301A => {
                    let alignment = match operand[0] {
                        0 => "top",
                        1 => "center",
                        2 => "both",
                        3 => "bottom",
                        _ => return Err("doc の本文の縦配置が不正です".into()),
                    };
                    docx::set_value_property(&mut section, "vAlign", alignment);
                }
                0x3013 => {
                    let restart = match operand[0] {
                        0 => "newPage",
                        1 => "newSection",
                        2 => "continuous",
                        _ => return Err("doc の行番号の再開方法が不正です".into()),
                    };
                    line_numbers.set("w:restart", restart);
                }
                0x5015 => line_interval = u16at(operand, 0)?,
                0x9016 => {
                    let distance = u16at(operand, 0)?;
                    if distance == 0 {
                        line_numbers.remove_attribute("w:distance");
                    } else {
                        line_numbers.set("w:distance", &distance.to_string());
                    }
                }
                0x501B => line_numbers.set("w:start", &u16at(operand, 0)?.to_string()),
                0x300E => {
                    let code = operand[0];
                    let format = doc_page_number_format(code).unwrap_or_else(|| {
                        warnings.push(format!(
                            "旧 doc のページ番号書式 0x{code:02X} は十進数で表示します。"
                        ));
                        docx::PageNumberFormat::Decimal
                    });
                    page_numbers.set("w:fmt", format.xml());
                }
                0x3011 => page_restart = operand[0] != 0,
                0x501C => page_start_97 = u32::from(u16at(operand, 0)?),
                0x7044 => page_start = Some(u32at(operand, 0)?),
                0x3228 => right_to_left = operand[0] != 0,
                0x322A => rtl_gutter = operand[0] != 0,
                0x5026 => {
                    let code = u16at(operand, 0)?;
                    if code == 0 {
                        size.remove_attribute("w:code");
                    } else {
                        size.set("w:code", &code.to_string());
                    }
                }
                0xB01F | 0xB020 => {
                    let value = u16at(operand, 0)?;
                    if !(144..=31680).contains(&value) {
                        return Err("doc の用紙寸法が不正です".into());
                    }
                    size.set(
                        if opcode == 0xB01F { "w:w" } else { "w:h" },
                        &value.to_string(),
                    );
                }
                _ => {}
            }
        }
    }
    section.push(size);
    section.push(margins);
    if !paper_sources.attrs.is_empty() {
        section.push(paper_sources);
    }
    if page_restart {
        let start = page_start.unwrap_or(page_start_97);
        if start > 2_147_483_646 {
            return Err("doc のページ番号の開始値が不正です".into());
        }
        page_numbers.set("w:start", &start.to_string());
    }
    if !page_numbers.attrs.is_empty() {
        section.push(page_numbers);
    }
    if borders.elements().next().is_some() {
        // WordprocessingML expects the four sides in this sequence.
        let mut ordered = borders.clone();
        ordered.children.clear();
        for edge in ["top", "left", "bottom", "right"] {
            if let Some(border) = borders.child(edge) {
                ordered.push(border.clone());
            }
        }
        section.push(ordered);
    }
    if line_interval != 0 {
        line_numbers.set("w:countBy", &line_interval.to_string());
        section.push(line_numbers);
    }
    if column_count > 1 || !columns.attrs.is_empty() {
        columns.set("w:num", &column_count.to_string());
        if column_count > 1 && !equal_width {
            columns.set("w:equalWidth", "0");
            for (index, (width, gap)) in widths.into_iter().zip(gaps).take(column_count).enumerate()
            {
                let width = width
                    .filter(|width| *width >= 718)
                    .ok_or("doc の段幅が不正です")?;
                let gap = if index + 1 == column_count { 0 } else { gap };
                columns.push(
                    columns
                        .new_child("col")
                        .with("w:w", &width.to_string())
                        .with("w:space", &gap.to_string()),
                );
            }
        }
        section.push(columns);
    }
    if right_to_left {
        section.push(section.new_child("bidi"));
    }
    if rtl_gutter {
        section.push(section.new_child("rtlGutter"));
    }
    if grid_mode != 0 || grid_pitch.is_some() || grid_char_space.is_some() {
        let kind = match grid_mode {
            0 => "default",
            1 => "linesAndChars",
            2 => "lines",
            3 => "snapToChars",
            _ => return Err("doc の文書グリッドの種類が不正です".into()),
        };
        let mut grid = section.new_child("docGrid").with("w:type", kind);
        if let Some(pitch) = grid_pitch.filter(|pitch| (1..=31680).contains(pitch)) {
            grid.set("w:linePitch", &pitch.to_string());
        } else if grid_mode != 0 {
            return Err("doc の文書グリッドの行間隔が不正です".into());
        }
        if let Some(space) = grid_char_space {
            grid.set("w:charSpace", &space.to_string());
        }
        section.push(grid);
    }
    if let Some(flow) = text_flow {
        match flow {
            0 => docx::set_value_property(&mut section, "textDirection", "lrTb"),
            1 => docx::set_value_property(&mut section, "textDirection", "tbRl"),
            _ => warnings.push(format!(
                "旧 DOC のセクションの文字方向 ({flow}) は横書きで表示します。"
            )),
        }
        docx::order_section_properties(&mut section);
    }
    for (index, property) in ["footnotePr", "endnotePr"].into_iter().enumerate() {
        let mut note = section.new_child(property);
        for (name, value) in [
            ("pos", if index == 0 { footnote_position } else { None }),
            ("numFmt", note_formats[index]),
            ("numRestart", note_restarts[index]),
        ] {
            if let Some(value) = value {
                docx::set_value_property(&mut note, name, value);
            }
        }
        if let Some(offset) = note_offsets[index]
            && note_restarts[index].is_none_or(|restart| restart == "continuous")
        {
            note.set("xmlns:wxele", super::word_notes::LEGACY_NOTE_NS);
            note.set(
                "xmlns:mc",
                "http://schemas.openxmlformats.org/markup-compatibility/2006",
            );
            note.set("mc:Ignorable", "wxele");
            note.set("mc:PreserveElements", "wxele:continuousNumberOffset");
            note.push(
                Element::new("wxele:continuousNumberOffset")
                    .with("xmlns:wxele", super::word_notes::LEGACY_NOTE_NS)
                    .with("value", &offset.to_string()),
            );
        }
        if !note.children.is_empty() {
            section.push(note);
        }
    }
    Ok((section, end))
}

#[test]
fn doc_section_reader_keeps_the_sign_of_fixed_vertical_margins() {
    let word: Vec<u8> = [8, 0x9023, (-480_i16) as u16, 0x9024, (-560_i16) as u16]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
    let (section, _) = doc_section_properties(&word, 0, &mut Vec::new()).unwrap();
    let margins = section.child("pgMar").unwrap();
    assert_eq!(margins.attr("w:top"), Some("-480"));
    assert_eq!(margins.attr("w:bottom"), Some("-560"));
    let mut print = PrintSettings::default();
    super::docx::section_print(&section, &mut print);
    assert_eq!(print.page_margins().top, 24.);
    assert_eq!(print.page_margins().bottom, 28.);
}

fn doc_sections(
    word: &[u8],
    table: &[u8],
    fib_pairs: usize,
    main: &[u16],
    warnings: &mut Vec<String>,
) -> Result<Vec<(std::ops::Range<usize>, Element)>> {
    // fcPlcfSed/lcbPlcfSed is pair 6 in FibRgFcLcb97.
    let pair = fib_pairs + 6 * 8;
    let length = u32at(word, pair + 4)? as usize;
    if length == 0 {
        return Ok(Vec::new());
    }
    let offset = u32at(word, pair)? as usize;
    let plc = table
        .get(offset..)
        .and_then(|bytes| bytes.get(..length))
        .ok_or("doc のセクション一覧が切れています")?;
    if length < 20 || !(length - 4).is_multiple_of(16) || u32at(plc, 0)? != 0 {
        return Err("doc のセクション一覧が不正です".into());
    }
    let count = (length - 4) / 16;
    let mut sections = Vec::with_capacity(count);
    let mut start = 0;
    let mut kind = "nextPage";
    for i in 0..count {
        let limit = u32at(plc, (i + 1) * 4)? as usize;
        let last = i + 1 == count;
        if (last && limit < main.len())
            || (!last && (limit <= start || limit >= main.len() || main[limit - 1] != 12))
        {
            return Err("doc のセクション境界が不正です".into());
        }
        let offset = u32at(plc, (count + 1) * 4 + i * 12 + 2)?;
        let (mut properties, next_kind) = doc_section_properties(word, offset, warnings)?;
        properties.push(properties.new_child("type").with("w:val", kind));
        docx::order_section_properties(&mut properties);
        kind = next_kind;
        sections.push((start..if last { main.len() } else { limit - 1 }, properties));
        start = limit;
    }
    Ok(sections)
}

fn doc_paragraphs(units: &[u16], final_section: bool) -> Result<Vec<Paragraph>> {
    // Decode after joining pieces so a surrogate pair can span a piece boundary.
    let mut text = String::from_utf16_lossy(units);
    retain_doc_field_results(&mut text)?;
    let text = if final_section {
        text.strip_suffix('\r').unwrap_or(&text)
    } else {
        &text
    };
    Ok(text
        .split('\r')
        .map(|paragraph| Paragraph {
            text: doc_visible_text(paragraph),
            format: ParagraphFormat {
                after: Some(0.),
                line: Some(ParagraphLineSpacing::Multiple(1.)),
                ..ParagraphFormat::default()
            },
            style: Style::default(),
            page_break_before: false,
        })
        .collect())
}

struct DocTableRow {
    start: usize,
    marks: Vec<usize>,
    cell_paragraphs: Vec<usize>,
    end: usize,
    edges: Vec<i16>,
    row_borders: Option<Element>,
    cell_borders: Vec<Option<Element>>,
    vertical_merges: BTreeMap<usize, u8>,
    horizontal_merges: BTreeMap<usize, u8>,
    layout: doc_paragraph_grid::TableRowLayout,
    cell_layouts: BTreeMap<usize, doc_paragraph_grid::TableCellLayout>,
}

fn doc_table_row(
    main: &[u16],
    end: usize,
    edges: &[i16],
    in_table: impl Fn(usize) -> bool,
) -> Option<DocTableRow> {
    if edges.len() < 2 || edges.windows(2).any(|pair| pair[0] >= pair[1]) {
        return None;
    }
    let columns = edges.len() - 1;
    let mut marks = Vec::with_capacity(columns);
    let mut cell_paragraphs = Vec::with_capacity(columns);
    let mut cursor = end;
    for _ in 0..columns {
        // The row terminator follows the final cell terminator directly.
        cursor = cursor.checked_sub(1)?;
        if main[cursor] != 7 {
            return None;
        }
        marks.push(cursor);
        let mut paragraphs = 1;
        while let Some(previous) = cursor.checked_sub(1) {
            match main[previous] {
                7 => break,
                13 if !in_table(previous) => break,
                13 => paragraphs += 1,
                _ => {}
            }
            cursor = previous;
        }
        cell_paragraphs.push(paragraphs);
    }
    marks.reverse();
    cell_paragraphs.reverse();
    Some(DocTableRow {
        start: cursor,
        marks,
        cell_paragraphs,
        end,
        edges: edges.to_vec(),
        row_borders: None,
        cell_borders: Vec::new(),
        vertical_merges: BTreeMap::new(),
        horizontal_merges: BTreeMap::new(),
        layout: doc_paragraph_grid::TableRowLayout::default(),
        cell_layouts: BTreeMap::new(),
    })
}

fn doc_table_borders<'a>(
    edges: impl IntoIterator<Item = (&'static str, &'a [u8], bool)>,
    tag: &str,
    warnings: &mut Vec<String>,
) -> Result<Option<Element>> {
    let mut borders = Element::new(&format!("w:{tag}")).with(
        "xmlns:w",
        "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
    );
    for (name, bytes, explicit) in edges {
        match bytes {
            [255, 255, 255, 255]
            | [255, 255, 255, 255, 255, 255, 255, 255]
            | [_, 0, _, _]
            | [_, _, _, _, _, 0, _, _]
                if explicit =>
            {
                borders.push(borders.new_child(name).with("w:val", "nil"));
            }
            [255, 255, 255, 255] => {}
            [_, _, _, _] => doc_border(&mut borders, name, bytes, warnings)?,
            [red, green, blue, automatic, width, kind, flags, reserved] => {
                doc_border(
                    &mut borders,
                    name,
                    &[
                        8, *red, *green, *blue, *automatic, *width, *kind, *flags, *reserved,
                    ],
                    warnings,
                )?;
            }
            _ => return Err("doc の表罫線データが不正です".into()),
        }
    }
    Ok((!borders.children.is_empty()).then_some(borders))
}

impl DocTableRow {
    fn horizontal_end(&self, start: usize) -> usize {
        let mut end = start + 1;
        if matches!(self.horizontal_merges.get(&start), Some(2 | 3)) {
            while end < self.cell_paragraphs.len() && self.horizontal_merges.get(&end) == Some(&1) {
                end += 1;
            }
        }
        end
    }

    fn apply_borders<'a>(
        &mut self,
        row: Option<&[u8]>,
        cells: &'a [[[u8; 4]; 4]],
        changes: impl IntoIterator<Item = &'a doc_paragraph_grid::CellBorderChange>,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        const SIDES: [&str; 4] = ["top", "left", "bottom", "right"];
        const CELL_EDGES: [&str; 6] = ["top", "left", "bottom", "right", "tl2br", "tr2bl"];
        if let Some(row) = row {
            let edges = SIDES.into_iter().chain(["insideH", "insideV"]);
            self.row_borders = doc_table_borders(
                edges
                    .zip(row.chunks_exact(row.len() / 6))
                    .map(|(name, bytes)| (name, bytes, false)),
                "tblBorders",
                warnings,
            )?;
        }
        let mut selected = vec![[None; 6]; self.cell_paragraphs.len()];
        for (target, cell) in selected.iter_mut().zip(cells) {
            for (target, border) in target.iter_mut().zip(cell) {
                *target = Some((border.as_slice(), false));
            }
        }
        for change in changes {
            let end = change.end.min(selected.len());
            if let Some(cells) = selected.get_mut(change.first..end) {
                for cell in cells {
                    for (index, target) in cell.iter_mut().enumerate() {
                        if change.edges & (1 << index) != 0 {
                            *target = Some((change.border.as_slice(), true));
                        }
                    }
                }
            }
        }
        for cell in selected {
            self.cell_borders.push(doc_table_borders(
                CELL_EDGES
                    .into_iter()
                    .zip(cell)
                    .filter_map(|(name, border)| {
                        border.map(|(bytes, explicit)| (name, bytes, explicit))
                    }),
                "tcBorders",
                warnings,
            )?);
        }
        Ok(())
    }
}

fn project_doc_table_rows(body: &mut Element, rows: &[(usize, &DocTableRow)]) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let mut children = std::mem::take(&mut body.children).into_iter().peekable();
    let mut paragraph = 0;
    for group in rows.chunk_by(|(_, left), (_, right)| left.end + 1 == right.start) {
        let first = group[0].0;
        while paragraph < first {
            let node = children.next().ok_or("DOC の表の位置が不正です")?;
            paragraph += usize::from(matches!(&node, Node::Element(e) if e.local() == "p"));
            body.children.push(node);
        }
        let mut edges: Vec<_> = group
            .iter()
            .flat_map(|(_, row)| row.edges.iter().copied())
            .collect();
        edges.sort_unstable();
        edges.dedup();
        if edges.len() > 1025 {
            for (_, row) in group {
                body.push(project_doc_table(
                    body,
                    std::slice::from_ref(row),
                    &row.edges,
                    &mut children,
                )?);
            }
        } else {
            let table_rows: Vec<_> = group.iter().map(|(_, row)| *row).collect();
            body.push(project_doc_table(body, &table_rows, &edges, &mut children)?);
        }
        paragraph += group
            .iter()
            .map(|(_, row)| row.cell_paragraphs.iter().sum::<usize>() + 1)
            .sum::<usize>();
    }
    body.children.extend(children);
    Ok(())
}

fn doc_cell_margins(parent: &Element, name: &str, widths: [Option<u16>; 4]) -> Option<Element> {
    let mut margins = parent.new_child(name);
    for (side, width) in ["top", "left", "bottom", "right"].into_iter().zip(widths) {
        if let Some(width) = width {
            margins.push(
                parent
                    .new_child(side)
                    .with("w:type", "dxa")
                    .with("w:w", &width.to_string()),
            );
        }
    }
    (!margins.children.is_empty()).then_some(margins)
}

fn doc_cell_shading(parent: &Element, shading: doc_paragraph_grid::CellShading) -> Element {
    use doc_paragraph_grid::CellShading;
    const PATTERNS: [&str; 26] = [
        "clear",
        "solid",
        "pct5",
        "pct10",
        "pct20",
        "pct25",
        "pct30",
        "pct40",
        "pct50",
        "pct60",
        "pct70",
        "pct75",
        "pct80",
        "pct90",
        "horzStripe",
        "vertStripe",
        "reverseDiagStripe",
        "diagStripe",
        "horzCross",
        "diagCross",
        "thinHorzStripe",
        "thinVertStripe",
        "thinReverseDiagStripe",
        "thinDiagStripe",
        "thinHorzCross",
        "thinDiagCross",
    ];
    let indexed = |index: u16| {
        DOC_INDEXED_COLORS
            .get(usize::from(index))
            .unwrap_or(&"auto")
            .to_string()
    };
    let rgb = |color: &[u8]| {
        if color[3] == 0xff {
            "auto".into()
        } else {
            format!("{:02X}{:02X}{:02X}", color[0], color[1], color[2])
        }
    };
    let (pattern, foreground, background) = match shading {
        CellShading::Indexed(value) => (
            if value == u16::MAX {
                u16::MAX
            } else {
                value >> 10
            },
            indexed(value & 31),
            indexed((value >> 5) & 31),
        ),
        CellShading::Rgb(bytes) => (
            u16::from_le_bytes([bytes[8], bytes[9]]),
            rgb(&bytes[..4]),
            rgb(&bytes[4..8]),
        ),
    };
    let kind = match pattern {
        0..=25 => PATTERNS[usize::from(pattern)],
        0x25 => "pct12",
        0x26 => "pct15",
        0x2b => "pct35",
        0x2c => "pct37",
        0x2e => "pct45",
        0x31 => "pct55",
        0x33 => "pct62",
        0x34 => "pct65",
        0x39 => "pct85",
        0x3a => "pct87",
        0x3c => "pct95",
        0xffff => "nil",
        _ => "clear",
    };
    parent
        .new_child("shd")
        .with("w:val", kind)
        .with("w:color", &foreground)
        .with("w:fill", &background)
}

fn doc_table_width(parent: &Element, tag: &str, width: doc_paragraph_grid::TableWidth) -> Element {
    use doc_paragraph_grid::TableWidth;
    let (kind, width) = match width {
        TableWidth::Auto => ("auto", 0),
        TableWidth::Percent(width) => ("pct", width),
        TableWidth::Twips(width) => ("dxa", width),
    };
    parent
        .new_child(tag)
        .with("w:type", kind)
        .with("w:w", &width.to_string())
}

fn project_doc_table(
    body: &Element,
    rows: &[&DocTableRow],
    edges: &[i16],
    children: &mut impl Iterator<Item = Node>,
) -> Result<Element> {
    let mut table = body.new_child("tbl");
    let mut properties = body.new_child("tblPr");
    let placement = rows[0].layout.placement;
    if let Some(width) = placement.width {
        properties.push(doc_table_width(body, "tblW", width));
    }
    if let Some(alignment) = placement.justification() {
        properties.push(
            body.new_child("jc")
                .with("w:val", ["left", "center", "right"][usize::from(alignment)]),
        );
    }
    properties.push(body.new_child("tblLayout").with(
        "w:type",
        if placement.autofit == Some(true) {
            "autofit"
        } else {
            "fixed"
        },
    ));
    let indent = placement.indent.unwrap_or(edges[0]);
    if indent != 0 {
        properties.push(
            body.new_child("tblInd")
                .with("w:type", "dxa")
                .with("w:w", &indent.to_string()),
        );
    }
    docx::order_table_properties(&mut properties);
    table.push(properties);
    let mut grid = body.new_child("tblGrid");
    for pair in edges.windows(2) {
        let width = i32::from(pair[1]) - i32::from(pair[0]);
        grid.push(body.new_child("gridCol").with("w:w", &width.to_string()));
    }
    table.push(grid);
    let mut active_merges = std::collections::BTreeSet::new();
    let mut header_prefix = true;
    for row in rows {
        let mut next_merges = std::collections::BTreeSet::new();
        let mut tr = body.new_child("tr");
        let mut exceptions = body.new_child("tblPrEx");
        if let Some(spacing) = row.layout.spacing {
            exceptions.push(
                body.new_child("tblCellSpacing")
                    .with("w:type", "dxa")
                    .with("w:w", &spacing.to_string()),
            );
        }
        if let Some(borders) = &row.row_borders {
            exceptions.push(borders.clone());
        }
        if let Some(margins) = doc_cell_margins(body, "tblCellMar", row.layout.margins) {
            exceptions.push(margins);
        }
        if !exceptions.children.is_empty() {
            tr.push(exceptions);
        }
        let positions: Vec<_> = row
            .edges
            .iter()
            .map(|edge| edges.binary_search(edge).unwrap())
            .collect();
        let before = positions[0];
        let after = edges.len() - 1 - positions[positions.len() - 1];
        let mut properties = body.new_child("trPr");
        if before != 0 || after != 0 {
            for (name, count) in [("gridBefore", before), ("gridAfter", after)] {
                if count != 0 {
                    properties.push(body.new_child(name).with("w:val", &count.to_string()));
                }
            }
            for ((name, count), width) in [("wBefore", before), ("wAfter", after)]
                .into_iter().zip(row.layout.omitted_widths)
            {
                if count > 0 && let Some(width) = width {
                    properties.push(doc_table_width(body, name, width));
                }
            }
        }
        if row.layout.prevent_split() {
            properties.push(body.new_child("cantSplit"));
        }
        if let Some(height) = row.layout.height.filter(|&height| height != 0) {
            properties.push(
                body.new_child("trHeight")
                    .with("w:val", &height.unsigned_abs().to_string())
                    .with("w:hRule", if height < 0 { "exact" } else { "atLeast" }),
            );
        }
        header_prefix &= row.layout.header == Some(true);
        if header_prefix {
            properties.push(body.new_child("tblHeader"));
        }
        if !properties.children.is_empty() {
            tr.push(properties);
        }
        let mut index = 0;
        while index < row.cell_paragraphs.len() {
            let end = row.horizontal_end(index);
            let width = i32::from(row.edges[end]) - i32::from(row.edges[index]);
            let mut cell = body.new_child("tc");
            let mut properties = body.new_child("tcPr");
            let preferred = row.cell_layouts.get(&index).and_then(|layout| {
                layout.width.or_else(|| {
                    (end == index + 1)
                        .then_some(layout.definition_width)
                        .flatten()
                })
            });
            properties.push(if let Some(preferred) = preferred {
                doc_table_width(body, "tcW", preferred)
            } else {
                body.new_child("tcW")
                    .with("w:type", "dxa")
                    .with("w:w", &width.to_string())
            });
            let region = (positions[index], positions[end]);
            let span = region.1 - region.0;
            if span > 1 {
                properties.push(body.new_child("gridSpan").with("w:val", &span.to_string()));
            }
            let merge = match row.vertical_merges.get(&index) {
                Some(3) => Some("restart"),
                Some(1) if active_merges.contains(&region) => Some("continue"),
                _ => None,
            };
            if let Some(merge) = merge {
                properties.push(body.new_child("vMerge").with("w:val", merge));
                next_merges.insert(region);
            }
            if let Some(Some(borders)) = row.cell_borders.get(index) {
                properties.push(borders.clone());
            }
            if let Some(layout) = row.cell_layouts.get(&index) {
                if let Some(shading) = layout.shading {
                    properties.push(doc_cell_shading(body, shading));
                }
                if layout.prevent_wrap() {
                    properties.push(body.new_child("noWrap"));
                }
                if let Some(margins) = doc_cell_margins(body, "tcMar", layout.margins) {
                    properties.push(margins);
                }
                if layout.fit_text == Some(true) {
                    properties.push(body.new_child("tcFitText"));
                }
                if let Some(direction) = match layout.direction {
                    Some(1) => Some("tbLrV"),
                    Some(3) => Some("btLr"),
                    Some(5) => Some("tbRl"),
                    _ => None,
                } {
                    properties.push(body.new_child("textDirection").with("w:val", direction));
                }
                if let Some(alignment) = match layout.vertical {
                    Some(1) => Some("center"),
                    Some(2) => Some("bottom"),
                    _ => None,
                } {
                    properties.push(body.new_child("vAlign").with("w:val", alignment));
                }
                docx::order_cell_properties(&mut properties);
            }
            cell.push(properties);
            for column in index..end {
                for _ in 0..row.cell_paragraphs[column] {
                    let Some(Node::Element(content)) = children.next().filter(
                        |node| matches!(node, Node::Element(element) if element.local() == "p"),
                    ) else {
                        return Err("DOC の表のセルの段落がありません".into());
                    };
                    if column == index {
                        cell.push(content);
                    } else if !docx::paragraph_text(&content).is_empty() {
                        let target = cell
                            .elements_mut()
                            .filter(|element| element.local() == "p")
                            .last()
                            .ok_or("DOC の横結合の開始セルに段落がありません")?;
                        append_hidden_doc_cell_paragraph(target, content);
                    }
                }
            }
            tr.push(cell);
            index = end;
        }
        children.next().ok_or("DOC の表の行末がありません")?;
        table.push(tr);
        active_merges = next_merges;
    }
    Ok(table)
}

fn append_hidden_doc_cell_paragraph(target: &mut Element, paragraph: Element) {
    fn hide(element: &mut Element) {
        const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
        if element.namespace_uri() == Some(W) && element.local() == "r" {
            if element.child_ns("rPr", W).is_none() {
                element
                    .children
                    .insert(0, Node::Element(element.new_child("rPr")));
            }
            let properties = element.child_ns_mut("rPr", W).unwrap();
            docx::set_value_property(properties, "vanish", "1");
            docx::order_run_properties(properties);
        } else {
            for child in element.elements_mut() {
                hide(child);
            }
        }
    }

    let mut separator = target.new_child("r");
    separator.push(separator.new_child("br"));
    hide(&mut separator);
    target.push(separator);
    for mut node in paragraph.children {
        if let Node::Element(element) = &mut node {
            if element.local() == "pPr" {
                continue;
            }
            hide(element);
        }
        target.children.push(node);
    }
}

#[test]
fn doc_table_rows_keep_cell_text_and_widths_in_the_word_layout() {
    let raw: Vec<_> = "前\r東京\r京都\u{7}大阪\r神戸\u{7}\u{7}A\u{7}B\u{7}\u{7}後\r"
        .encode_utf16()
        .collect();
    let row = doc_table_row(&raw, 14, &[0, 960, 2400], |cp| matches!(cp, 4 | 10)).unwrap();
    assert_eq!(row.marks, [7, 13]);
    assert_eq!(row.cell_paragraphs, [2, 2]);
    let mut next = doc_table_row(&raw, 19, &[240, 1200, 2160], |_| false).unwrap();
    let mut row_borders = [0; 48];
    row_borders[16..24].copy_from_slice(&[10, 20, 30, 0, 16, 1, 0, 0]);
    let border_records = [
        0x20, 0xd6, 7, 0, 2, 0x01, 8, 1, 5, 0, // magenta top across both cells
        0x2f, 0xd6, 11, 0, 1, 0x01, 255, 255, 255, 255, 255, 255, 255, 255, // clear first top
        0x2f, 0xd6, 11, 1, 2, 0x10, 40, 80, 120, 0, 8, 1, 0, 0, // second diagonal
    ];
    let piece = doc_paragraph_grid::piece_options(1, &[&border_records], &[]).unwrap();
    let (_, _, changes) = doc_paragraph_grid::ParagraphProperties::table_borders(None, 0, &piece);
    next.apply_borders(
        Some(&row_borders),
        &[[[0; 4], [8, 1, 6, 0], [255; 4], [0; 4]]],
        changes,
        &mut Vec::new(),
    )
    .unwrap();
    let mut normalized = raw;
    for row in [&row, &next] {
        for &mark in row.marks.iter().chain(std::iter::once(&row.end)) {
            normalized[mark] = 13;
        }
    }
    let mut doc = Document::new(Kind::Document);
    doc.content = Content::Text(doc_paragraphs(&normalized, true).unwrap());
    let mut package = docx::write(&doc).unwrap();
    let mut root = package.get("word/document.xml").unwrap();
    let body = root.child_mut("body").unwrap();
    project_doc_table_rows(body, &[(1, &row), (6, &next)]).unwrap();
    let table = body.child("tbl").unwrap();
    let widths: Vec<_> = table
        .child("tblGrid")
        .unwrap()
        .elements()
        .map(|column| column.attr("w:w").unwrap())
        .collect();
    assert_eq!(widths, ["240", "720", "240", "960", "240"]);
    let tables = super::docx_tables::read(&root).unwrap();
    let cells = &tables.tables[0].rows[0].cells;
    assert_eq!(cells[0].paragraphs, 1..3);
    assert_eq!(cells[1].paragraphs, 3..5);
    let second = &tables.tables[0].rows[1];
    assert_eq!(second.grid_after, 1);
    assert_eq!(second.cells[0].paragraphs, 5..6);
    assert_eq!(second.cells[1].paragraphs, 6..7);
    assert_eq!(second.cells[0].borders[0].as_ref().unwrap().width, 0.);
    assert_eq!(
        second.cells[1].borders[0].as_ref().unwrap().color,
        [255, 0, 255]
    );
    assert_eq!(
        second.cells[1].diagonals[0].as_ref().unwrap().color,
        [40, 80, 120]
    );
    assert!(
        second.cells[0]
            .borders
            .iter()
            .flatten()
            .any(|border| border.color == [255, 0, 0])
    );
    assert!(
        second
            .outer_borders
            .iter()
            .flatten()
            .any(|border| border.color == [10, 20, 30])
    );
    package.put("word/document.xml", &root);
    let reopened = docx::read(package).unwrap();
    let Content::Text(paragraphs) = &reopened.content else {
        panic!()
    };
    assert_eq!(
        paragraphs
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>(),
        ["前", "東京", "京都", "大阪", "神戸", "A", "B", "後"]
    );
    let pages = crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    for expected in [[255, 0, 0], [10, 20, 30], [40, 80, 120]] {
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw,
            crate::layout::Draw::Line { color, .. } if *color == expected
        )));
    }
}

#[test]
fn doc_table_vertical_merge_preserves_covered_text_without_printing_it() {
    use doc_paragraph_grid::{ParagraphProperties, piece_options};

    let raw: Vec<_> = "A\u{7}B\u{7}\u{7}C\u{7}D\u{7}\u{7}E\r"
        .encode_utf16()
        .collect();
    let mut origin = doc_table_row(&raw, 4, &[0, 1200, 2400], |_| false).unwrap();
    let mut continuation = doc_table_row(&raw, 9, &[0, 1200, 2400], |_| false).unwrap();
    let mut definition = [0; 51];
    definition[..11].copy_from_slice(&[8, 0xd6, 48, 0, 2, 0, 0, 0xb0, 4, 0x60, 9]);
    definition[11] = 0x60;
    let origin_piece = piece_options(1, &[&definition], &[]).unwrap();
    origin.vertical_merges = ParagraphProperties::table_vertical_merges(None, 0, &origin_piece);
    let override_piece = piece_options(1, &[&[0x2b, 0xd6, 2, 0, 1]], &[]).unwrap();
    continuation.vertical_merges =
        ParagraphProperties::table_vertical_merges(None, 0, &override_piece);

    let normalized: Vec<_> = raw
        .into_iter()
        .map(|unit| if unit == 7 { 13 } else { unit })
        .collect();
    let mut doc = Document::new(Kind::Document);
    doc.content = Content::Text(doc_paragraphs(&normalized, true).unwrap());
    let mut package = docx::write(&doc).unwrap();
    let mut root = package.get("word/document.xml").unwrap();
    let body = root.child_mut("body").unwrap();
    project_doc_table_rows(body, &[(0, &origin), (3, &continuation)]).unwrap();
    let tables = super::docx_tables::read(&root).unwrap();
    assert!(tables.tables[0].rows[1].cells[0].continuation);
    package.put("word/document.xml", &root);
    let reopened = docx::read(package).unwrap();
    let Content::Text(paragraphs) = &reopened.content else {
        panic!()
    };
    assert_eq!(paragraphs[2].text, "C");
    let pages = crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
    let drawn: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    for letter in ['A', 'B', 'D', 'E'] {
        assert!(drawn.contains(letter), "{drawn}");
    }
    assert!(!drawn.contains('C'), "{drawn}");
}

#[test]
fn doc_table_horizontal_and_vertical_merges_share_the_full_cell_width() {
    use doc_paragraph_grid::{ParagraphProperties, piece_options};

    let raw: Vec<_> = "A\u{7}B\u{7}C\u{7}\u{7}D\u{7}E\u{7}F\u{7}\u{7}G\r"
        .encode_utf16()
        .collect();
    let edges = [0, 800, 1600, 2400];
    let mut top = doc_table_row(&raw, 6, &edges, |_| false).unwrap();
    let mut lower = doc_table_row(&raw, 13, &edges, |_| false).unwrap();
    // A merge of all three cells, followed by a split of the last one.
    let definitions = [0x24, 0x56, 0, 3, 0x25, 0x56, 2, 3];
    let piece = piece_options(1, &[&definitions], &[]).unwrap();
    top.horizontal_merges = ParagraphProperties::table_horizontal_merges(None, 0, &piece);
    lower.horizontal_merges = top.horizontal_merges.clone();
    top.vertical_merges.insert(0, 3);
    lower.vertical_merges.insert(0, 1);

    let normalized: Vec<_> = raw
        .into_iter()
        .map(|unit| if unit == 7 { 13 } else { unit })
        .collect();
    let mut doc = Document::new(Kind::Document);
    doc.content = Content::Text(doc_paragraphs(&normalized, true).unwrap());
    let mut package = docx::write(&doc).unwrap();
    let mut root = package.get("word/document.xml").unwrap();
    project_doc_table_rows(root.child_mut("body").unwrap(), &[(0, &top), (4, &lower)]).unwrap();
    let tables = super::docx_tables::read(&root).unwrap();
    let rows = &tables.tables[0].rows;
    assert_eq!(rows[0].cells[0].span, 2);
    assert_eq!(rows[0].cells[0].row_span, 2);
    assert!(rows[1].cells[0].continuation);
    assert_eq!(rows[1].cells[1].column, 2);
    package.put("word/document.xml", &root);
    let reopened = docx::read(package).unwrap();
    let reopened = docx::read(docx::write(&reopened).unwrap()).unwrap();
    let Content::Text(paragraphs) = &reopened.content else {
        panic!()
    };
    assert_eq!(paragraphs[0].text, "A\nB");
    assert_eq!(paragraphs[2].text, "D\nE");
    let pages = crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
    let drawn: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    let mut drawn: Vec<_> = drawn.chars().collect();
    drawn.sort_unstable();
    assert_eq!(drawn, ['A', 'C', 'F', 'G']);
}

#[test]
fn doc_table_row_pagination_preserves_height_split_flags_and_repeated_headers() {
    use doc_paragraph_grid::{ParagraphProperties, piece_options};

    let raw: Vec<_> = "H\u{7}\u{7}A\u{7}\u{7}B\u{7}\u{7}C\u{7}\u{7}Z\r"
        .encode_utf16()
        .collect();
    let mut rows: Vec<_> = [2, 5, 8, 11]
        .into_iter()
        .map(|end| doc_table_row(&raw, end, &[0, 2400], |_| false).unwrap())
        .collect();
    let header = [4, 0x34, 1, 7, 0x94, 0x70, 0xfe]; // exact 20 points
    let first_body = [3, 0x34, 1, 0x66, 0x34, 0, 7, 0x94, 0x4c, 4]; // min 55 points
    let remaining = [4, 0x34, 1, 0x66, 0x34, 1, 7, 0x94, 0xb4, 0xfb]; // exact 55 points
    for (row, records) in
        rows.iter_mut()
            .zip([header.as_slice(), &first_body, &remaining, &remaining])
    {
        let piece = piece_options(1, &[records], &[]).unwrap();
        row.layout = ParagraphProperties::table_row_layout(None, 0, &piece);
    }
    let normalized: Vec<_> = raw
        .into_iter()
        .map(|unit| if unit == 7 { 13 } else { unit })
        .collect();
    let mut doc = Document::new(Kind::Document);
    doc.content = Content::Text(doc_paragraphs(&normalized, true).unwrap());
    let mut package = docx::write(&doc).unwrap();
    let mut root = package.get("word/document.xml").unwrap();
    let body = root.child_mut("body").unwrap();
    let projected: Vec<_> = rows
        .iter()
        .enumerate()
        .map(|(index, row)| (index * 2, row))
        .collect();
    project_doc_table_rows(body, &projected).unwrap();
    let section = body.child_mut("sectPr").unwrap();
    section.child_mut("pgSz").unwrap().set("w:h", "2720");
    let margins = section.child_mut("pgMar").unwrap();
    margins.set("w:top", "360");
    margins.set("w:bottom", "360");
    let tables = super::docx_tables::read(&root).unwrap();
    let rows = &tables.tables[0].rows;
    assert!(rows[0].header && rows[0].exact);
    assert_eq!(rows[0].height, 20.);
    assert!(!rows[1].header && !rows[1].exact && !rows[1].cant_split);
    assert!(rows[2].exact && rows[2].cant_split && !rows[2].header);
    assert_eq!(rows[1].height, 55.);
    package.put("word/document.xml", &root);
    let reopened = docx::read(package).unwrap();
    let pages = crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 3);
    for (page, letter) in pages.iter().zip(['A', 'B', 'C']) {
        let drawn: String = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(drawn.contains('H') && drawn.contains(letter), "{drawn}");
    }
}

#[test]
fn doc_table_cell_text_layout_reaches_printed_glyphs() {
    use doc_paragraph_grid::{ParagraphProperties, piece_options};

    let raw: Vec<_> = "A\u{7}B\u{7}C\u{7}\u{7}Z\r".encode_utf16().collect();
    let mut row = doc_table_row(&raw, 6, &[0, 1440, 2880, 4320], |_| false).unwrap();
    let records = [
        7, 0x94, 0x60, 0xf6, // exact height 123.2 points
        0x2c, 0xd6, 3, 0, 1, 2, // A bottom
        0x29, 0x76, 1, 2, 1, 0, // B clockwise
        0x39, 0xd6, 3, 2, 3, 1, // C no wrap
        0x36, 0xf6, 2, 3, 1, // C fit text
        0x34, 0xd6, 6, 0, 1, 15, 3, 80, 0, // 4 pt row padding
        0x32, 0xd6, 6, 2, 3, 2, 3, 104, 1, // 18 pt left padding in C
        0x32, 0xd6, 6, 2, 3, 1, 0, 0, 0, // no top padding in C
        0x33, 0xd6, 6, 0, 1, 15, 0x13, 40, 0, // 2 pt between cells
        0x09, 0xd6, 2, 0x40, 0, // A blue background (indexed color 2)
        0x2d, 0xd6, 12, 2, 3, 10, 20, 30, 0, 210, 220, 230, 0, 5, 0, // C 25% fill
    ];
    let piece = piece_options(1, &[&records], &[]).unwrap();
    row.layout = ParagraphProperties::table_row_layout(None, 0, &piece);
    row.cell_layouts = ParagraphProperties::table_cell_layouts(None, 0, &piece);
    let normalized: Vec<_> = raw
        .into_iter()
        .map(|unit| if unit == 7 { 13 } else { unit })
        .collect();
    let mut doc = Document::new(Kind::Document);
    doc.content = Content::Text(doc_paragraphs(&normalized, true).unwrap());
    let mut package = docx::write(&doc).unwrap();
    let mut root = package.get("word/document.xml").unwrap();
    project_doc_table_rows(root.child_mut("body").unwrap(), &[(0, &row)]).unwrap();
    let tables = super::docx_tables::read(&root).unwrap();
    let cells = &tables.tables[0].rows[0].cells;
    assert_eq!(cells[0].vertical, "bottom");
    assert_eq!(
        cells[1].text_direction,
        super::docx_tables::CellTextDirection::Clockwise
    );
    assert!(cells[2].fit_text && cells[2].no_wrap);
    assert_eq!(tables.tables[0].rows[0].spacing, 2.);
    assert_eq!(cells[0].margins, [4.; 4]);
    assert_eq!(cells[2].margins, [0., 4., 4., 18.]);
    assert_eq!(
        cells[0].fill.as_ref().unwrap().background,
        Some([0, 0, 255])
    );
    assert_eq!(
        cells[2].fill.as_ref().unwrap().background,
        Some([210, 220, 230])
    );
    package.put("word/document.xml", &root);
    let reopened = docx::read(package).unwrap();
    let pages = crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
    let glyph = |label| {
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                crate::layout::Draw::Glyph(glyph) if glyph.unicode == label => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(glyph("B").rotation, 90.);
    assert!(glyph("A").y > glyph("C").y + 60.);
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw,
        crate::layout::Draw::Rect {
            color: [0, 0, 255],
            ..
        }
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw,
        crate::layout::Draw::Path {
            fill: Some([10, 20, 30, 255]),
            ..
        }
    )));
}

fn doc_dop_range(
    word: &[u8],
    table_len: usize,
    fib_pairs: usize,
) -> Result<Option<std::ops::Range<usize>>> {
    // fcDop/lcbDop is pair 31 in FibRgFcLcb97.
    let pair = fib_pairs + 31 * 8;
    let length = u32at(word, pair + 4)? as usize;
    if length == 0 {
        return Ok(None);
    }
    let offset = u32at(word, pair)? as usize;
    let end = offset
        .checked_add(length)
        .filter(|&end| end <= table_len)
        .ok_or("doc の文書設定が切れています")?;
    Ok(Some(offset..end))
}

fn doc_settings(
    word: &[u8],
    table: &[u8],
    fib_pairs: usize,
    has_footnotes: bool,
    has_endnotes: bool,
) -> Result<Option<Element>> {
    let Some(range) = doc_dop_range(word, table.len(), fib_pairs)? else {
        return Ok(None);
    };
    let dop = &table[range];
    let mirror_margins = u32at(dop, 4)? & (1 << 21) != 0;
    let tab_interval = u16at(dop, 10)?;
    let gutter_at_top = u16at(dop, 82)? & (1 << 15) != 0;
    let mut settings = Element::new("w:settings").with(
        "xmlns:w",
        "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
    );
    if mirror_margins {
        settings.push(settings.new_child("mirrorMargins"));
    } else if gutter_at_top {
        settings.push(settings.new_child("gutterAtTop"));
    }
    if tab_interval != 0 {
        settings.push(
            settings
                .new_child("defaultTabStop")
                .with("w:val", &tab_interval.to_string()),
        );
    }
    if dop[0] & 1 != 0 {
        settings.push(settings.new_child("evenAndOddHeaders"));
    }
    // Dop2000 extends Dop97 with Copts. Its second word holds
    // fAllowSpaceOfSameStyleInTable at bit 21.
    if dop.len() >= 544 && u32at(dop, 512)? & (1 << 21) != 0 {
        let mut compat = settings.new_child("compat");
        compat.push(compat.new_child("allowSpaceOfSameStyleInTable"));
        settings.push(compat);
    }
    if has_footnotes || has_endnotes {
        let pair_count = usize::from(u16at(word, fib_pairs - 2)?);
        let extension = fib_pairs + pair_count * 8;
        let version = if u16at(word, extension).unwrap_or(0) != 0 {
            u16at(word, extension + 2)?
        } else {
            u16at(word, 2)?
        };
        // Word 2002 and later use section properties for these settings.
        if version <= 0x00D9 && has_footnotes {
            let position = (dop[0] >> 5) & 3;
            let numbering = u16at(dop, 2)?;
            let mut note = settings.new_child("footnotePr");
            if let Some(position) = ["sectEnd", "pageBottom", "beneathText"].get(position as usize)
            {
                docx::set_value_property(&mut note, "pos", position);
            }
            // Dop97.nfcFtnRef follows reserved3a and precedes nfcEdnRef at byte 492.
            if let Some(format) = u16at(dop, 492).ok().and_then(doc_footnote_number_format) {
                docx::set_value_property(&mut note, "numFmt", format);
            }
            let start = numbering >> 2;
            if start != 0 {
                docx::set_value_property(&mut note, "numStart", &start.to_string());
            }
            if let Some(restart) = doc_footnote_restart((numbering & 3) as u8) {
                docx::set_value_property(&mut note, "numRestart", restart);
            }
            settings.push(note);
        }
        if has_endnotes {
            let mut note = settings.new_child("endnotePr");
            let position = u16at(dop, 54)? & 3;
            if let Some(position) = match position {
                0 => Some("sectEnd"),
                3 => Some("docEnd"),
                _ => None,
            } {
                docx::set_value_property(&mut note, "pos", position);
            }
            if version <= 0x00D9 {
                let numbering = u16at(dop, 52)?;
                if let Some(format) = u16at(dop, 494).ok().and_then(doc_footnote_number_format) {
                    docx::set_value_property(&mut note, "numFmt", format);
                }
                let start = numbering >> 2;
                if start != 0 {
                    docx::set_value_property(&mut note, "numStart", &start.to_string());
                }
                if let Some(restart) = doc_footnote_restart((numbering & 3) as u8) {
                    docx::set_value_property(&mut note, "numRestart", restart);
                }
            }
            if !note.children.is_empty() {
                settings.push(note);
            }
        }
    }
    Ok((!settings.children.is_empty()).then_some(settings))
}

#[test]
fn doc_settings_read_same_style_spacing_from_dop2000() {
    let fib_pairs = 2;
    let dop_pair = fib_pairs + 31 * 8;
    let mut word = vec![0; dop_pair + 8];
    let mut dop = vec![0; 544];
    dop[514] = 0x20;

    for (length, expected) in [(500_u32, false), (544, true)] {
        word[dop_pair + 4..dop_pair + 8].copy_from_slice(&length.to_le_bytes());
        let settings = doc_settings(&word, &dop, fib_pairs, false, false).unwrap();
        assert_eq!(
            settings
                .as_ref()
                .and_then(|settings| settings.child("compat"))
                .and_then(|compat| compat.child("allowSpaceOfSameStyleInTable"))
                .is_some(),
            expected
        );
    }
    dop[514] = 0x40;
    assert!(
        doc_settings(&word, &dop, fib_pairs, false, false)
            .unwrap()
            .is_none()
    );
}

fn doc_footnote_number_format(code: u16) -> Option<&'static str> {
    match code {
        0x28 => Some("decimal"),
        0x0C => Some("aiueo"),
        0x0D => Some("iroha"),
        0x0F => Some("decimalHalfWidth"),
        0x12 => Some("decimalEnclosedCircle"),
        _ => doc_page_number_format(u8::try_from(code).ok()?).map(docx::PageNumberFormat::xml),
    }
}

fn doc_page_number_format(code: u8) -> Option<docx::PageNumberFormat> {
    docx::PageNumberFormat::ALL
        .into_iter()
        .find(|&format| doc_write::doc_page_number_format_code(format) == code)
}

fn doc_footnote_restart(code: u8) -> Option<&'static str> {
    ["continuous", "eachSect", "eachPage"]
        .get(usize::from(code))
        .copied()
}

fn add_doc_settings(package: &mut Package, settings: &Element) -> Result<()> {
    let (path, _) = super::word_headers::settings_for_edit(package)?;
    package.put(&path, settings);
    super::word_headers::content_type(package, &path, "settings")
}

struct DocHeaderStories<'a> {
    start: u32,
    end: u32,
    offsets: &'a [u8],
}

const DOC_HEADER_VARIANTS: [(&str, &str); 6] = [
    ("header", "even"),
    ("header", "default"),
    ("footer", "even"),
    ("footer", "default"),
    ("header", "first"),
    ("footer", "first"),
];

fn doc_header_part(slot: usize, kind: &str) -> String {
    format!("word/{kind}{}.xml", slot - 5)
}

fn doc_pagination_field_type(name: &str) -> Option<u8> {
    [("PAGE", 0x21), ("NUMPAGES", 0x1A), ("SECTIONPAGES", 0x42)]
        .into_iter()
        .find_map(|(field, code)| name.eq_ignore_ascii_case(field).then_some(code))
}

fn doc_pagination_instruction(instruction: &str) -> bool {
    let mut words = instruction.split_whitespace();
    words.next().and_then(doc_pagination_field_type).is_some()
        && std::iter::from_fn(|| words.next().map(|option| (option, words.next()))).all(
            |(option, value)| {
                option == "\\*"
                    && value.is_some_and(|value| value.bytes().all(|c| c.is_ascii_alphanumeric()))
            },
        )
}

fn header_field_paragraph(part: &Element, text: &str) -> Option<Element> {
    fn push_text(parent: &mut Element, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut run = parent.new_child("r");
        let text = doc_visible_text(text);
        run.children.extend(docx::text_nodes(&run, &text, &[]));
        parent.push(run);
    }
    let mut paragraph = part.new_child("p");
    let mut depth = 0;
    let mut plain_start = 0;
    let mut field_start = 0;
    let mut separator = None;
    for (index, ch) in text.char_indices() {
        match ch {
            '\u{13}' => {
                if depth == 0 {
                    push_text(&mut paragraph, &text[plain_start..index]);
                    field_start = index;
                    separator = None;
                }
                depth += 1;
            }
            '\u{14}' if depth == 1 => separator = Some(index),
            '\u{14}' if depth == 0 => return None,
            '\u{15}' => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
                if depth == 0 {
                    plain_start = index + 1;
                    let mut cached = text[field_start..plain_start].to_string();
                    retain_doc_field_results(&mut cached).ok()?;
                    let instruction = text[field_start + 1..separator.unwrap_or(index)].trim();
                    if doc_pagination_instruction(instruction) {
                        let mut field = paragraph
                            .new_child("fldSimple")
                            .with("w:instr", instruction);
                        push_text(&mut field, &cached);
                        paragraph.push(field);
                    } else if let Some(reading) = separator
                        .filter(|&at| text[at + 1..index] == cached)
                        .and_then(|_| eq_ruby_reading(instruction, &cached))
                    {
                        let mut run = paragraph.new_child("r");
                        let mut base = run.new_child("r");
                        base.push(base.value_child("t", &cached).with("xml:space", "preserve"));
                        run.push(super::word_selection::new_ruby(
                            &run,
                            super::word_selection::RubyReading {
                                text: &reading.text,
                                size: reading.size,
                                raise_half_points: reading.raise_half_points,
                                font: reading.font,
                                alignment: reading.alignment,
                                base_sizes: &[],
                                format_only: false,
                            },
                            (Style::default().size * 2.).round() as u16,
                            vec![Node::Element(base)],
                        ));
                        paragraph.push(run);
                    } else {
                        push_text(&mut paragraph, &cached);
                    }
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    push_text(&mut paragraph, &text[plain_start..]);
    Some(paragraph)
}

fn add_doc_header_story(part: &mut Element, story: &[u16]) -> Result<()> {
    let text = String::from_utf16_lossy(story);
    if text.contains('\u{13}')
        && let Some(paragraphs) = text
            .strip_suffix('\r')
            .unwrap_or(&text)
            .split('\r')
            .map(|text| header_field_paragraph(part, text))
            .collect::<Option<Vec<_>>>()
    {
        for mut paragraph in paragraphs {
            // Match the run boundaries used by the header editor, including
            // cached results adjacent to plain text.
            super::word_headers::normalize_legacy_runs(&mut paragraph)?;
            part.push(paragraph);
        }
    } else {
        // Fields spanning several paragraphs stay as their cached text.
        for paragraph in doc_paragraphs(story, true)? {
            part.push(docx::paragraph(&paragraph));
        }
        project_doc_rubies(part, doc_ruby_fields(&text), |_, _, _, _| {
            Ok(Some((Style::default().size * 2.).round() as u16))
        })?;
    }
    Ok(())
}

#[test]
fn retains_header_ruby_after_multiline_field() {
    let mut header = Element::new("w:hdr");
    let story: Vec<u16> = concat!(
        "\u{13}IF\r condition\u{14}結果\u{15}\r",
        "😀 \u{13}EQ \\o(\\s\\up(とうきょう),東京)\u{14}東京\u{15}\r",
    )
    .encode_utf16()
    .collect();
    add_doc_header_story(&mut header, &story).unwrap();
    let mut paragraphs = header.elements();
    assert_eq!(docx::paragraph_text(paragraphs.next().unwrap()), "結果");
    let paragraph = paragraphs.next().unwrap();
    assert_eq!(docx::paragraph_text(paragraph), "😀 東京");
    let ruby = paragraph
        .elements()
        .find_map(|run| run.child("ruby"))
        .unwrap();
    assert_eq!(
        ruby.child("rt")
            .unwrap()
            .child("r")
            .unwrap()
            .child("t")
            .unwrap()
            .text(),
        "とうきょう"
    );
}

impl<'a> DocHeaderStories<'a> {
    fn read(
        word: &[u8],
        table: &'a [u8],
        fib_pairs: usize,
        lw: usize,
        main_end: u32,
    ) -> Result<Option<Self>> {
        // fcPlcfHdd/lcbPlcfHdd is pair 11 in FibRgFcLcb97.
        let pair = fib_pairs + 11 * 8;
        let length = u32at(word, pair + 4)? as usize;
        if length == 0 {
            return Ok(None);
        }
        let offset = u32at(word, pair)? as usize;
        let offsets = table
            .get(offset..)
            .and_then(|bytes| bytes.get(..length))
            .ok_or("doc のヘッダー位置一覧が切れています")?;
        let start = main_end
            .checked_add(u32at(word, lw + 16)?)
            .ok_or("doc のヘッダー位置が不正です")?;
        let count = u32at(word, lw + 20)?;
        // Some Word files retain an all-zero position table with no header
        // story, even when footnote and endnote stories exist.
        if count == 0
            && length >= 52
            && length.is_multiple_of(4)
            && offsets.iter().all(|&byte| byte == 0)
        {
            return Ok(None);
        }
        let end = start
            .checked_add(count)
            .ok_or("doc のヘッダー位置が不正です")?;
        if length < 56
            || !(length - 32).is_multiple_of(24)
            || count == 0
            || u32at(offsets, 0)? != 0
            || u32at(offsets, length - 8)? != count - 1
        {
            return Err("doc のヘッダー位置一覧が不正です".into());
        }
        Ok(Some(Self {
            start,
            end,
            offsets,
        }))
    }

    fn add_parts(
        &self,
        package: &mut Package,
        units: &[u16],
        sections: &mut [(std::ops::Range<usize>, Element)],
        apply_paragraph_properties: impl Fn(std::ops::Range<usize>, &mut [Paragraph]),
    ) -> Result<()> {
        use super::word_headers::{add_relation, content_type, relationships};
        if (self.offsets.len() - 32) / 24 != sections.len() {
            return Err("doc のヘッダーとセクションの数が一致しません".into());
        }
        let mut rels = relationships(package)?;
        let header = units
            .get(self.start as usize..self.end as usize)
            .ok_or("doc のヘッダー文字データが切れています")?;
        for (index, (_, section)) in sections.iter_mut().enumerate() {
            for (variant, (kind, page)) in DOC_HEADER_VARIANTS.into_iter().enumerate() {
                let slot = 6 + index * 6 + variant;
                let start = u32at(self.offsets, slot * 4)? as usize;
                let end = u32at(self.offsets, (slot + 1) * 4)? as usize;
                if end == start {
                    continue; // An omitted reference inherits the previous section.
                }
                let story = header
                    .get(start..end)
                    .and_then(|text| text.strip_suffix(&[13]))
                    .ok_or("doc のヘッダー本文範囲が不正です")?;
                let tag = if kind == "header" { "w:hdr" } else { "w:ftr" };
                let mut part = Element::new(tag).with(
                    "xmlns:w",
                    "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
                );
                add_doc_header_story(&mut part, story)?;
                let mut paragraphs = doc_paragraphs(story, true)?;
                let story_start = self.start as usize + start;
                apply_paragraph_properties(story_start..story_start + story.len(), &mut paragraphs);
                for (element, paragraph) in part.elements_mut().zip(paragraphs) {
                    let properties = paragraph.format;
                    let mut format = docx::paragraph_format(element);
                    format.alignment = properties.alignment;
                    format.indent = properties.indent;
                    format.before = properties.before;
                    format.after = properties
                        .after
                        .filter(|&value| value != 0.)
                        .or(format.after);
                    format.before_lines = properties.before_lines;
                    format.after_lines = properties.after_lines;
                    format.before_auto = properties.before_auto;
                    format.after_auto = properties.after_auto;
                    format.line = properties
                        .line
                        .filter(|&line| line != ParagraphLineSpacing::Multiple(1.))
                        .or(format.line);
                    docx::patch_paragraph_format(element, &format);
                    for tab in properties.tabs {
                        docx::patch_paragraph_tab(
                            element,
                            (tab.position * 20.).round() as i32,
                            Some((tab.alignment, tab.leader)),
                        );
                    }
                }
                let path = doc_header_part(slot, kind);
                package.put(&path, &part);
                content_type(package, &path, kind)?;
                let id = add_relation(&mut rels, kind, &path);
                section.push(
                    section
                        .new_child(&format!("{kind}Reference"))
                        .with("w:type", page)
                        .with("r:id", &id),
                );
            }
            docx::order_section_properties(section);
        }
        package.put("word/_rels/document.xml.rels", &rels);
        Ok(())
    }
}

fn doc_table_name(flags: u16) -> &'static str {
    if flags & 0x0200 != 0 {
        "/1Table"
    } else {
        "/0Table"
    }
}

fn doc_fib(word: &[u8]) -> Result<(u16, usize, usize, u32)> {
    if u16at(word, 0)? != 0xA5EC {
        return Err("対応する Word バイナリではありません".into());
    }
    let flags = u16at(word, 10)?;
    if flags & 0x0100 != 0 {
        return Err("暗号化された doc は未対応です".into());
    }
    let csw = u16at(word, 32)? as usize;
    let cslw_pos = 34 + csw * 2;
    let cslw = u16at(word, cslw_pos)? as usize;
    if cslw < 4 {
        return Err("doc の本文文字数がありません".into());
    }
    // FibRgLw97.ccpText counts character positions in the main story only.
    let main_end = u32at(word, cslw_pos + 2 + 3 * 4)?;
    if main_end > i32::MAX as u32 {
        return Err("doc の本文文字数が不正です".into());
    }
    let lcb_pos = cslw_pos + 2 + cslw * 4;
    let pairs = u16at(word, lcb_pos)? as usize;
    if pairs <= 33 {
        return Err("Word 97 以前の doc は未対応です".into());
    }
    Ok((flags, cslw_pos, lcb_pos, main_end))
}

struct DocPieceTable<'a> {
    plc: &'a [u8],
    count: usize,
    groups: Vec<&'a [u8]>,
}

fn doc_piece_table<'a>(word: &[u8], table: &'a [u8], lcb_pos: usize) -> Result<DocPieceTable<'a>> {
    let clx = u32at(word, lcb_pos + 2 + 33 * 8)? as usize;
    let len = u32at(word, lcb_pos + 6 + 33 * 8)? as usize;
    let clx = table
        .get(clx..clx.checked_add(len).ok_or("CLX サイズ不正")?)
        .ok_or("CLX 範囲不正")?;
    let mut pos = 0;
    let mut groups = Vec::new();
    while clx.get(pos) == Some(&1) {
        let start = pos + 3;
        pos = start + u16at(clx, pos + 1)? as usize;
        groups.push(
            clx.get(start..pos)
                .ok_or("CLX の書式データが切れています")?,
        );
    }
    if clx.get(pos) != Some(&2) {
        return Err("doc の piece table がありません".into());
    }
    let nbytes = u32at(clx, pos + 1)? as usize;
    let plc = clx
        .get(pos + 5..)
        .and_then(|data| data.get(..nbytes))
        .ok_or("piece table 範囲不正")?;
    if nbytes < 4 || !(nbytes - 4).is_multiple_of(12) {
        return Err("piece table サイズ不正".into());
    }
    let n = (nbytes - 4) / 12;
    Ok(DocPieceTable {
        plc,
        count: n,
        groups,
    })
}

pub fn read_doc(path: &Path) -> Result<Document> {
    let mut file = cfb::open(path).map_err(|error| error.to_string())?;
    let word = compound_stream(&mut file, "/WordDocument")?;
    let flags = doc_fib(&word)?.0;
    let table = compound_stream(&mut file, doc_table_name(flags))?;
    let data = if file.is_stream("/Data") {
        compound_stream(&mut file, "/Data")?
    } else {
        Vec::new()
    };
    read_doc_streams(&word, &table, &data)
}

fn read_doc_streams(word: &[u8], table: &[u8], data: &[u8]) -> Result<Document> {
    read_doc_streams_with_table_rows(word, table, data, None)
}

fn read_doc_streams_with_table_rows(
    word: &[u8],
    table: &[u8],
    data: &[u8],
    recovered_rows: Option<&mut Vec<DocTableRow>>,
) -> Result<Document> {
    use super::word_notes::NoteKind;
    let (_, cslw_pos, lcb_pos, main_end) = doc_fib(word)?;
    let headers = DocHeaderStories::read(word, table, lcb_pos + 2, cslw_pos + 2, main_end)?;
    let mut warnings = Vec::new();
    let mut comments = match doc_comments::Comments::read(
        word,
        table,
        lcb_pos + 2,
        cslw_pos + 2,
        main_end as usize,
    ) {
        Ok(comments) => comments,
        Err(error) => {
            warnings.push(error);
            None
        }
    };
    let mut notes = [NoteKind::Footnote, NoteKind::Endnote].map(|kind| {
        match doc_footnotes::Notes::read(word, table, lcb_pos + 2, cslw_pos + 2, main_end, kind) {
            Ok(notes) => notes,
            Err(error) => {
                warnings.push(error);
                None
            }
        }
    });
    let read_end = headers
        .as_ref()
        .map_or(main_end as usize, |headers| headers.end as usize)
        .max(
            notes
                .iter()
                .flatten()
                .map(|notes| notes.end)
                .max()
                .unwrap_or(0),
        );
    if read_end > 128 * 1024 * 1024 {
        return Err("doc の文字データが大きすぎます".into());
    }
    let DocPieceTable {
        plc,
        count: n,
        groups,
    } = doc_piece_table(word, table, lcb_pos)?;
    let piece_end = u32at(plc, n * 4)? as usize;
    if u32at(plc, 0)? != 0 || piece_end < read_end {
        return Err("doc の文字データが piece table の範囲外です".into());
    }
    if comments
        .as_ref()
        .is_some_and(|comments| comments.end > piece_end || comments.end > 128 * 1024 * 1024)
    {
        warnings.push("旧 DOC のコメント本文が文字データの範囲外です。".into());
        comments = None;
    }
    let read_end = comments
        .as_ref()
        .map_or(read_end, |comments| read_end.max(comments.end)) as u32;
    let character_properties = match doc_character_grid::Runs::read(word, table, lcb_pos + 2) {
        Ok(runs) => runs,
        Err(error) => {
            warnings.push(format!("文字書式の読み込みを省略しました。{error}"));
            doc_character_grid::Runs::default()
        }
    };
    let mut character_runs = Vec::new();
    let fonts = match doc_character_grid::FontTable::read(word, table, lcb_pos + 2) {
        Ok(fonts) => fonts,
        Err(error) => {
            warnings.push(format!("文字フォントの読み込みを省略しました。{error}"));
            doc_character_grid::FontTable::default()
        }
    };
    let paragraph_properties =
        match doc_paragraph_grid::ParagraphProperties::read(word, table, data, lcb_pos + 2) {
            Ok(grid) => Some(grid),
            Err(error) => {
                warnings.push(format!("段落設定の読み込みを省略しました。{error}"));
                None
            }
        };
    let mut piece_positions = Vec::new();
    let mut piece_options = BTreeMap::new();
    let mut character_options = BTreeMap::new();
    let mut character_options_warning = false;
    let mut piece_options_warning = false;
    let mut units = Vec::new();
    for i in 0..n {
        let cp0 = u32at(plc, i * 4)?;
        if cp0 >= read_end {
            break;
        }
        let cp1 = u32at(plc, (i + 1) * 4)?;
        let count = cp1
            .min(read_end)
            .checked_sub(cp0)
            .filter(|count| *count > 0)
            .ok_or("文字位置が不正です")? as usize;
        let pcd = 4 * (n + 1) + i * 8;
        let encoded = u32at(plc, pcd + 2)?;
        let compressed = encoded & 0x40000000 != 0;
        let offset = (encoded & 0x3FFFFFFF) as usize / if compressed { 2 } else { 1 };
        let stride = if compressed { 1 } else { 2 };
        let size = count.checked_mul(stride).ok_or("テキスト長が不正です")?;
        let piece_bytes = word
            .get(offset..offset.checked_add(size).ok_or("テキスト範囲不正")?)
            .ok_or("テキスト範囲不正")?;
        let prm = u16at(plc, pcd + 6)?;
        let options = *character_options.entry(prm).or_insert_with(|| {
            doc_character_grid::RunProperties::piece(prm, &groups).unwrap_or_else(|_| {
                character_options_warning = true;
                doc_character_grid::RunProperties::default()
            })
        });
        character_properties.map_piece(
            offset..offset + size,
            cp0 as usize,
            stride,
            options,
            &mut character_runs,
        );
        piece_options.entry(prm).or_insert_with(|| {
            doc_paragraph_grid::piece_options(prm, &groups, data).unwrap_or_else(|_| {
                piece_options_warning = true;
                doc_paragraph_grid::PieceOptions::default()
            })
        });
        piece_positions.push((cp0 as usize, offset, stride, prm));
        if compressed {
            units.extend(piece_bytes.iter().copied().map(compressed_text_unit));
        } else {
            units.extend(
                piece_bytes
                    .chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]])),
            );
        }
    }
    let mut note_markers = [None; 2];
    for (notes, marker) in notes.iter_mut().zip(&mut note_markers) {
        if let Some(notes) = notes {
            *marker = notes.mark(
                &mut units,
                &mut warnings,
                |cp| doc_character_grid::RunProperties::symbol_at(&character_runs, cp),
                &fonts,
            )?;
        }
    }
    let main = units
        .get(..main_end as usize)
        .ok_or("doc の本文が切れています")?;
    let locate_paragraph_options = |cp| {
        let index = piece_positions.partition_point(|&(start, _, _, _)| start <= cp);
        let &(start, fc, stride, prm) = piece_positions.get(index.checked_sub(1)?)?;
        Some((fc + (cp - start) * stride, piece_options.get(&prm)?))
    };
    use doc_paragraph_grid::ParagraphProperties;
    let in_table = |cp| {
        locate_paragraph_options(cp).is_some_and(|(fc, piece)| {
            ParagraphProperties::is_in_table(paragraph_properties.as_ref(), fc, piece)
        })
    };
    let mut table_rows = Vec::new();
    let mut table_mark_count = 0;
    for (cp, _) in main.iter().enumerate().filter(|(_, unit)| **unit == 7) {
        let Some((fc, piece)) = locate_paragraph_options(cp) else {
            continue;
        };
        if ParagraphProperties::is_table_row_mark(paragraph_properties.as_ref(), fc, Some(piece)) {
            table_mark_count += 1;
            if let Some(mut row) =
                ParagraphProperties::table_edges(paragraph_properties.as_ref(), fc, piece)
                    .and_then(|edges| doc_table_row(main, cp, edges, in_table))
            {
                let (row_borders, cell_borders, border_changes) =
                    ParagraphProperties::table_borders(paragraph_properties.as_ref(), fc, piece);
                row.apply_borders(row_borders, cell_borders, border_changes, &mut warnings)?;
                row.vertical_merges = ParagraphProperties::table_vertical_merges(
                    paragraph_properties.as_ref(),
                    fc,
                    piece,
                );
                row.horizontal_merges = ParagraphProperties::table_horizontal_merges(
                    paragraph_properties.as_ref(),
                    fc,
                    piece,
                );
                row.layout =
                    ParagraphProperties::table_row_layout(paragraph_properties.as_ref(), fc, piece);
                row.cell_layouts = ParagraphProperties::table_cell_layouts(
                    paragraph_properties.as_ref(),
                    fc,
                    piece,
                );
                table_rows.push(row);
            }
        }
    }
    if piece_options_warning {
        warnings.push("本文の断片に付随する一部の段落設定を読み込めませんでした。".into());
    }
    if character_options_warning {
        warnings.push("本文の断片に付随する一部の文字書式を読み込めませんでした。".into());
    }
    let apply_paragraph_properties =
        |units: &[u16], paragraphs: &mut [Paragraph], range, final_section| {
            doc_paragraph_grid::ParagraphProperties::apply(
                paragraph_properties.as_ref(),
                units,
                range,
                final_section,
                paragraphs,
                locate_paragraph_options,
            );
        };
    let mut sections = doc_sections(word, table, lcb_pos + 2, main, &mut warnings)?;
    if table_rows.len() != table_mark_count
        || (!table_rows.is_empty() && main.contains(&0x13) && !doc_table_fields_are_inline_ruby(main))
        || comments.is_some()
        || note_markers.iter().any(Option::is_some)
        || table_rows
            .windows(2)
            .any(|rows| rows[0].end >= rows[1].start)
        || table_rows.iter().any(|row| {
            sections
                .iter()
                .take(sections.len().saturating_sub(1))
                .any(|(range, _)| row.start < range.end && range.end <= row.end + 1)
        })
        || main.iter().filter(|&&unit| unit == 7).count()
            != table_rows
                .iter()
                .map(|row| row.marks.len() + 1)
                .sum::<usize>()
    {
        table_rows.clear();
    }
    if table_mark_count > 0 && table_rows.is_empty() {
        warnings.push("旧 DOC の表は本文の文字とタブとして読み込みました。行とセルの構造や罫線は再現されません。".into());
    }
    let mut projected_rows = Vec::new();
    let normalized = (!table_rows.is_empty()).then(|| {
        let mut normalized = main.to_vec();
        let mut paragraph = 0;
        let mut previous_end = 0;
        for row in &table_rows {
            paragraph += main[previous_end..row.start]
                .iter()
                .filter(|&&unit| unit == 13)
                .count();
            let preceding_sections = sections
                .iter()
                .take(sections.len().saturating_sub(1))
                .take_while(|(range, _)| range.end <= row.start)
                .count();
            projected_rows.push((paragraph + preceding_sections, row));
            for &mark in row.marks.iter().chain(std::iter::once(&row.end)) {
                normalized[mark] = 13;
            }
            paragraph += row.cell_paragraphs.iter().sum::<usize>() + 1;
            previous_end = row.end + 1;
        }
        normalized
    });
    let main = normalized.as_deref().unwrap_or(main);
    let settings = doc_settings(
        word,
        table,
        lcb_pos + 2,
        note_markers[0].is_some(),
        note_markers[1].is_some(),
    )?;
    let mut d = Document::new(Kind::Document);
    if sections.is_empty() {
        if headers.is_some() {
            return Err("doc のヘッダーに対応するセクションがありません".into());
        }
        let mut paragraphs = doc_paragraphs(main, true)?;
        apply_paragraph_properties(main, &mut paragraphs, 0..main.len(), true);
        let count = paragraphs.len();
        d.content = Content::Text(paragraphs);
        if !projected_rows.is_empty()
            || settings.is_some()
            || !character_runs.is_empty()
            || main.contains(&0x13)
            || fonts.has_defaults()
            || paragraph_properties
                .as_ref()
                .is_some_and(|p| p.has_styles())
        {
            let mut package = docx::write(&d)?;
            let mut root = package.get("word/document.xml")?;
            let body = root.child_mut("body").ok_or("文書本文がありません")?;
            doc_character_grid::apply(
                body,
                main,
                [(0..main.len(), count)],
                &character_runs,
                &fonts,
                paragraph_properties.as_ref(),
            )?;
            if let Some(properties) = paragraph_properties.as_ref().filter(|p| p.has_styles()) {
                properties.project_styles(&mut package, body, &d, &fonts)?;
            }
            if let Some(settings) = &settings {
                add_doc_settings(&mut package, settings)?;
            }
            project_doc_body_rubies(&mut package, &mut root, main)?;
            let body = root.child_mut("body").ok_or("文書本文がありません")?;
            project_doc_table_rows(body, &projected_rows)?;
            package.put("word/document.xml", &root);
            d = docx::read(package)?;
        }
    } else {
        let mut paragraphs = Vec::new();
        let mut ends = Vec::with_capacity(sections.len());
        for (i, (range, _)) in sections.iter().enumerate() {
            let final_section = i + 1 == sections.len();
            let mut section_paragraphs = doc_paragraphs(&main[range.clone()], final_section)?;
            apply_paragraph_properties(main, &mut section_paragraphs, range.clone(), final_section);
            paragraphs.extend(section_paragraphs);
            ends.push(paragraphs.len());
        }
        d.content = Content::Text(paragraphs);
        let mut package = docx::write(&d)?;
        if let Some(headers) = &headers {
            headers.add_parts(&mut package, &units, &mut sections, |range, paragraphs| {
                apply_paragraph_properties(&units, paragraphs, range, true);
            })?;
        }
        let mut root = package.get("word/document.xml")?;
        const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
        let body = root.child_ns_mut("body", W).ok_or("文書本文がありません")?;
        let mut previous = 0;
        let ranges = ends.iter().zip(&sections).map(|(&end, (range, _))| {
            let count = end - previous;
            previous = end;
            (range.clone(), count)
        });
        doc_character_grid::apply(
            body,
            main,
            ranges,
            &character_runs,
            &fonts,
            paragraph_properties.as_ref(),
        )?;
        if let Some(properties) = paragraph_properties.as_ref().filter(|p| p.has_styles()) {
            properties.project_styles(&mut package, body, &d, &fonts)?;
        }
        let mut boundaries = ends.into_iter().zip(sections).peekable();
        for (index, paragraph) in body.elements_mut().filter(|e| e.local() == "p").enumerate() {
            if boundaries.len() > 1 && boundaries.peek().is_some_and(|(end, _)| *end == index + 1) {
                let (_, (_, properties)) = boundaries.next().unwrap();
                if paragraph.child_ns("pPr", W).is_none() {
                    paragraph
                        .children
                        .insert(0, Node::Element(paragraph.new_child("pPr")));
                }
                paragraph.child_ns_mut("pPr", W).unwrap().push(properties);
            }
        }
        let (_, (_, final_properties)) = boundaries
            .next()
            .ok_or("doc の末尾セクションがありません")?;
        body.remove_ns("sectPr", W);
        body.push(final_properties);
        if let Some(settings) = &settings {
            add_doc_settings(&mut package, settings)?;
        }
        project_doc_body_rubies(&mut package, &mut root, main)?;
        let body = root.child_ns_mut("body", W).ok_or("文書本文がありません")?;
        project_doc_table_rows(body, &projected_rows)?;
        package.put("word/document.xml", &root);
        d = docx::read(package)?;
    }
    let format_story_runs = |units: &[u16], story: &mut Element, range, count| {
        doc_character_grid::apply(
            story,
            units,
            [(range, count)],
            &character_runs,
            &fonts,
            paragraph_properties.as_ref(),
        )
    };
    for (notes, marker) in notes.iter().zip(note_markers) {
        if let (Some(notes), Some(marker)) = (notes, marker) {
            d = notes.project(
                &d,
                &units,
                marker,
                |paragraphs, range, final_section| {
                    apply_paragraph_properties(&units, paragraphs, range, final_section)
                },
                |story, range, count| format_story_runs(&units, story, range, count),
            )?;
        }
    }
    if let Some(comments) = comments {
        // In DOCX, a custom note mark is present as text beside its reference.
        for notes in notes.iter().flatten() {
            notes.restore_custom_marks(&mut units);
        }
        match comments.project(
            &d,
            &units,
            main_end as usize,
            note_markers,
            |paragraphs, range, final_section| {
                apply_paragraph_properties(&units, paragraphs, range, final_section)
            },
            |story, range, count| format_story_runs(&units, story, range, count),
        ) {
            Ok(document) => d = document,
            Err(error) => warnings.push(error),
        }
    }
    d.warnings.extend(warnings);
    if let Some(rows) = recovered_rows {
        *rows = table_rows;
    }
    d.warnings.push("旧 DOC は本文とフィールドの保存済み表示結果を取り込みます。ヘッダーとフッターのページ番号・総ページ数・セクション内のページ数は更新します。画像・本文の一部の詳細書式・その他のフィールドの再計算は未対応です。DOC への保存は、元の段落と UTF-16 長を保つ本文置換、文字グリッド・段落の改ページ設定・対応するページ設定の編集を扱います。保存できない編集は DOCX に保存してください。".into());
    Ok(d)
}
mod doc_character_grid;
mod doc_comments;
mod doc_footnotes;
mod doc_paragraph_grid;
mod doc_write;
pub(super) use doc_write::save as write_doc;
mod ppt;
pub(super) use ppt::read as read_ppt;
pub(super) use ppt::{validate_update as validate_ppt_update, write as write_ppt};
pub(super) fn record(id: u16, data: &[u8], out: &mut Vec<u8>) {
    out.extend(id.to_le_bytes());
    out.extend((data.len() as u16).to_le_bytes());
    out.extend(data)
}
const XLS_ERRORS: [(u8, &str); 7] = [
    (0, "#NULL!"),
    (7, "#DIV/0!"),
    (15, "#VALUE!"),
    (23, "#REF!"),
    (29, "#NAME?"),
    (36, "#NUM!"),
    (42, "#N/A"),
];

pub(super) fn error_code(text: &str) -> Option<u8> {
    XLS_ERRORS
        .iter()
        .find_map(|&(code, error)| (error == text).then_some(code))
}

pub(super) fn error_name(code: u8) -> Option<&'static str> {
    XLS_ERRORS
        .iter()
        .find_map(|&(value, error)| (value == code).then_some(error))
}
pub(super) fn bof(kind: u16, out: &mut Vec<u8>) {
    let mut d = vec![];
    for n in [0x0600u16, kind, 0x0DBB, 0x07CC] {
        d.extend(n.to_le_bytes())
    }
    d.extend(0x41u32.to_le_bytes());
    d.extend(0x06u32.to_le_bytes());
    record(0x0809, &d, out)
}
#[test]
fn xlsx_conversion_preserves_both_selections_of_a_frozen_view() {
    let path = std::env::temp_dir().join(format!("wxele-frozen-selection-{}.xls", new_chart_id()));
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.frozen_panes = Some((1, 1));
    sheet.right_to_left = true;
    sheet.active_cell = Some((1, 1));
    sheet.selection_end = Some((2, 1));
    sheet.view_origin = Some((4, 3));
    let inactive = BTreeMap::from([
        (0, PaneSelection { active: (4, 4), area: (4, 4, 4, 4) }),
        (1, PaneSelection { active: (1, 5), area: (1, 4, 2, 5) }),
    ]);
    sheet.inactive_pane_selections = inactive.clone();
    sheet.ensure_cell(1, 1).input = "日本語".into();
    let mut package = super::xlsx::write(&doc).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut tree = package.get(part).unwrap();
    let view = tree.child_mut("sheetViews")
        .unwrap()
        .child_mut("sheetView")
        .unwrap();
    view.set("topLeftCell", "A1");
    view.child_mut("pane").unwrap().set("activePane", "topLeft");
    package.put(part, &tree);
    super::save(&mut super::xlsx::read(package).unwrap(), &path).unwrap();
    let reopened = super::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let sheet = &sheets[0];
    assert_eq!(sheet.frozen_panes, Some((1, 1)));
    assert_eq!(sheet.active_cell, Some((1, 1)));
    assert_eq!(sheet.selection_end, Some((2, 1)));
    assert_eq!(sheet.view_origin, Some((4, 3)));
    assert_eq!(sheet.inactive_pane_selections, inactive);
    assert!(sheet.right_to_left);
}

#[test]
fn xls_frozen_panes_keep_origin_and_active_cell_through_round_trip() {
    let path = std::env::temp_dir().join(format!("wxele-frozen-panes-{}.xls", new_chart_id()));
    let mut doc = Document::new(Kind::Spreadsheet);
    for (splits, active, origin) in [
        (Some((2, 1)), (1, 1), (15, 4)),
        (Some((2, 0)), (5, 2), (12, 1)),
        (Some((0, 1)), (1, 3), (1, 8)),
        (None, (1, 1), (2, 2)),
    ] {
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].frozen_panes = splits;
        sheets[0].active_cell = Some(active);
        sheets[0].view_origin = Some(origin);
        write_xls(&mut doc, &path).unwrap();
        let reopened = read_xls(&path).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].frozen_panes, splits);
        assert_eq!(sheets[0].active_cell, Some(active));
        assert_eq!(sheets[0].view_origin, Some(origin));
    }
    std::fs::remove_file(path).unwrap();
}

pub fn write_xls(doc: &mut Document, path: &Path) -> Result<()> {
    if let Content::Sheets(sheets) = &doc.content
        && sheets.iter().any(|sheet| !sheet.result_ranges.is_empty() || !sheet.spill_ranges.is_empty())
    {
        return Err("配列数式・データテーブルを保持するには XLSX で保存してください".into());
    }
    if doc.package.is_none() {
        return write_xls_with_notes(doc, path);
    }
    let mut converted = doc.clone();
    super::xls_validation::import(&mut converted)?;
    super::xlsx::import_xls_notes(&mut converted)?;
    write_xls_with_notes(&mut converted, path)?;
    if converted.package.is_some()
        && let (Content::Sheets(original), Content::Sheets(saved)) =
            (&mut doc.content, &mut converted.content)
    {
        for (original, saved) in original.iter_mut().zip(saved) {
            saved.legacy_notes = std::mem::take(&mut original.legacy_notes);
        }
    }
    *doc = converted;
    Ok(())
}

fn write_xls_with_notes(doc: &mut Document, path: &Path) -> Result<()> {
    let Content::Sheets(sheets) = &doc.content else {
        return Err("表計算ではありません".into());
    };
    if let Some(source) = doc.package.as_deref()
        && sheets
            .iter()
            .flat_map(|sheet| {
                sheet.source_part.as_deref().into_iter().chain(
                    sheet
                        .charts
                        .iter()
                        .filter_map(|chart| chart.source_part.as_deref()),
                )
            })
            .any(|part| {
                source.get(part).is_ok_and(|root| {
                    root.child_in_vocabulary("legacyDrawingHF").is_some()
                        || root.child_in_vocabulary("drawingHF").is_some()
                        || root
                            .child_in_vocabulary("printSettings")
                            .is_some_and(|settings| {
                                settings.child_in_vocabulary("legacyDrawingHF").is_some()
                                    || settings.child_in_vocabulary("drawingHF").is_some()
                            })
                })
            })
    {
        let mut updated = doc.clone();
        let mut comparison = source.clone();
        let Content::Sheets(sheets) = &mut updated.content else {
            unreachable!()
        };
        let mut chart_images = BTreeMap::new();
        for sheet in sheets {
            if let Some(part) = sheet.source_part.as_deref() {
                if let Some(print) = super::xlsx_header_images::convert_drawing_for_xls(
                    &mut comparison,
                    part,
                    &sheet.print,
                    &sheet.removed_header_images,
                )? {
                    sheet.print = print;
                }
                if let Some(images) =
                    super::xlsx_header_images::take_vml_for_xls(&mut comparison, part, false)?
                {
                    for (slot, image) in images {
                        if !sheet.removed_header_images.contains(&slot) {
                            sheet.header_images.entry(slot).or_insert(image);
                        }
                    }
                }
            }
            for index in 0..sheet.charts.len() {
                let print = super::charts::chart_print_settings(sheet, &sheet.charts[index]);
                let chart = &mut sheet.charts[index];
                let Some(part) = chart.source_part.as_deref() else {
                    continue;
                };
                let converted_print = if !chart_images.contains_key(part)
                    && let Some(print) = &print
                {
                    super::xlsx_header_images::convert_drawing_for_xls(
                        &mut comparison,
                        part,
                        &print.print,
                        &Default::default(),
                    )?
                } else {
                    None
                };
                if !chart_images.contains_key(part)
                    && let Some(images) =
                        super::xlsx_header_images::take_vml_for_xls(&mut comparison, part, true)?
                {
                    chart_images.insert(part.to_owned(), images);
                }
                if chart_images.contains_key(part) {
                    for bytes in [&mut chart.source_xml, &mut chart.resolved_source_xml]
                        .into_iter()
                        .flatten()
                    {
                        let mut xml = super::xml::parse(bytes)?;
                        if let Some(settings) = xml.child_in_vocabulary_mut("printSettings")
                            && let Some(namespace) = settings.namespace_uri().map(str::to_owned)
                        {
                            settings.remove_ns("legacyDrawingHF", &namespace);
                            if let Some(print) = &converted_print {
                                settings.remove_ns("drawingHF", &namespace);
                                super::xlsx_header_images::set_chart_header(settings, print);
                            }
                        }
                        *bytes = xml.bytes().into();
                    }
                }
            }
        }
        let inherited = if !chart_images.is_empty() {
            super::xls_print::header_pictures::write::prepare_with_chart_images(
                &mut updated,
                &chart_images,
            )?
        } else {
            Vec::new()
        };
        updated.package = Some(comparison.into());
        write_xls(&mut updated, path)?;
        super::xls_print::header_pictures::write::restore_sheet_picture_inheritance(
            &mut updated,
            inherited,
        );
        updated.package = None;
        *doc = updated;
        return Ok(());
    }
    if super::xls_print::header_pictures::write::has_edits(sheets) {
        let mut updated = doc.clone();
        let inherited = super::xls_print::header_pictures::write::prepare(&mut updated)?;
        write_xls(&mut updated, path)?;
        super::xls_print::header_pictures::write::restore_sheet_picture_inheritance(
            &mut updated,
            inherited,
        );
        *doc = updated;
        return Ok(());
    }
    if sheets.iter().any(|sheet| sheet.unsupported_xls_charts) {
        return Err(
            "元の XLS の未対応グラフを保持できないため、XLS への保存を中止しました。".into(),
        );
    }
    if let Some(sheet) = sheets
        .iter()
        .find(|sheet| sheet.unsupported_xls_conditional)
    {
        return Err(format!(
            "{}: 元の XLS の条件付き書式を保持できないため、XLS への保存を中止しました。",
            sheet.name
        ));
    }
    if sheets.iter().any(Sheet::has_extended_conditional) {
        return Err("条件付き書式を保持するには XLSX で保存してください。".into());
    }
    if let Some(sheet) = sheets.iter().find(|sheet| sheet.unsupported_xls_pictures) {
        return Err(format!("{}: 元の画像や画像効果を保持できないため XLS 保存を中止しました。", sheet.name));
    }
    if sheets.iter().any(|sheet| {
        !sheet.shapes.is_empty()
            || !sheet.grouped_charts.is_empty()
            || !sheet.grouped_pictures.is_empty()
            || !sheet.grouped_shapes.is_empty()
    }) {
        return Err("グラフ・画像・図形を保持するには XLSX で保存してください。".into());
    }
    let first_visible = sheets
        .iter()
        .position(|s| s.visibility.visible())
        .ok_or("表示シートがありません")?;
    let active_sheet = doc.active_sheet_index().unwrap_or(first_visible);
    let first_tab = doc
        .first_sheet_name
        .as_deref()
        .and_then(|name| {
            sheets
                .iter()
                .position(|sheet| sheet.name == name && sheet.visibility.visible())
        })
        .unwrap_or(first_visible);
    if let Some(source) = doc.package.as_deref() {
        // Prove that the source package contains only content the XLSX model can regenerate.
        // Use the original snapshot so edits do not affect the loss check.
        let mut original = super::xlsx::read(source.clone())?;
        super::xls_validation::import(&mut original)?;
        super::xlsx::import_xls_notes(&mut original)?;
        original.package = None;
        if matches!(&original.content, Content::Sheets(sheets)
            if sheets.iter().any(|sheet| sheet.chart_sheet_print.is_some() || !sheet.charts.is_empty()))
        {
            // Rebuilding charts refreshes linked text and series caches from
            // the formatted cell values, which the package reader has not calculated yet.
            original.recalculate();
        }
        let rebuilt =
            super::xlsx::rebuild_for_xls_comparison(&original, source).map_err(|error| {
                format!("既存ファイルの書式・未知要素の XLS 変換検査に失敗しました。{error}")
            })?;
        if let Some(part) = super::xlsx::xls_conversion_difference(source, rebuilt) {
            return Err(format!(
                "既存ファイルの書式・未知要素を保持できるか確認できないため XLS への変換を中止しました（差分のあるパーツ: {part}）。XLSX で保存してください。"
            ));
        }
    }
    let protection = match doc.package.as_deref() {
        Some(package) => super::xls_protection::from_xlsx(&package.get("xl/workbook.xml")?)?,
        None => doc.xls_workbook_protection.unwrap_or_default(),
    };
    let mut compiler = super::xls_formula::Compiler::for_document(doc, sheets)?;
    let mut streams = vec![];
    let mut saved_print_records = Vec::with_capacity(sheets.len());
    let mut saved_legend_layouts = Vec::with_capacity(sheets.len());
    let mut strings = super::xls_strings::Strings::default();
    let mut fonts = super::xls_fonts::Writer::new(doc)?;
    let mut notes = super::xls_notes::Writer::default();
    for (sheet_index, s) in sheets.iter().enumerate() {
        saved_legend_layouts.push(Vec::new());
        let legend_layouts = saved_legend_layouts.last_mut().unwrap();
        if s.chart_sheet_print.is_some() {
            let (stream, saved, tab_color_offset) = super::xls_charts::write_chart_sheet(
                s,
                sheets,
                &mut compiler,
                sheet_index == active_sheet,
                legend_layouts,
                &mut fonts,
            )?;
            saved_print_records.push(saved);
            streams.push((stream, Vec::new(), tab_color_offset));
            continue;
        }
        let mut rows =
            std::collections::BTreeMap::<u32, std::collections::BTreeMap<u32, &Cell>>::new();
        for (a, value) in &s.cells {
            let (r, c) = parse_address(a).ok_or("セル位置が不正です")?;
            rows.entry(r).or_default().insert(c, value);
        }
        for row in s
            .heights
            .keys()
            .chain(&s.hidden_rows)
            .chain(s.row_styles.keys())
            .chain(s.row_outline_levels.keys())
            .chain(&s.collapsed_rows)
        {
            rows.entry(*row).or_default();
        }
        let merged_starts = s.merges.iter().filter_map(|m| range(m).map(|r| r.0));
        let first_row = rows.keys().copied().chain(merged_starts).min().unwrap_or(1);
        let (mut last_row, last_column) = s.extent();
        last_row = last_row.max(rows.keys().next_back().copied().unwrap_or(0));
        if first_row == 0 || last_row > 65536 || last_column > 256 {
            return Err("xls の行列上限を超えています".into());
        }
        let block_count = if rows.is_empty() && s.merges.is_empty() {
            0
        } else {
            (last_row - first_row + 1).div_ceil(32)
        };
        let mut blocks: std::collections::BTreeMap<u32, Vec<_>> =
            (0..block_count).map(|i| (i, vec![])).collect();
        for (r, cells) in rows {
            if r == 0 || r > 65536 {
                return Err("xls 行位置が範囲外です".into());
            }
            blocks
                .entry((r - first_row) / 32)
                .or_default()
                .push((r, cells));
        }
        let mut b = vec![];
        bof(0x10, &mut b);
        let index_start = b.len();
        let mut index = vec![0; 16 + blocks.len() * 4];
        let data_rows: Vec<_> = s
            .cells
            .keys()
            .filter_map(|a| parse_address(a).map(|p| p.0))
            .collect();
        index[4..8].copy_from_slice(
            &data_rows
                .iter()
                .min()
                .map(|r| r - 1)
                .unwrap_or(0)
                .to_le_bytes(),
        );
        index[8..12].copy_from_slice(&data_rows.iter().max().copied().unwrap_or(0).to_le_bytes());
        record(0x020b, &index, &mut b);
        saved_print_records.push(super::xls_print::write(s, doc.r1c1_headings, &mut b)?);
        if let Some(settings) = s.sheet_protection {
            for (kind, value) in super::xls_protection::SHEET_RECORDS.into_iter().zip(settings) {
                record(kind, &value.to_le_bytes(), &mut b);
            }
        }
        let column_position = b.len();
        super::xls_columns::write(s, &mut b, &mut fonts)?;
        let (r, c) = (last_row, last_column);
        if r > 65536 || c > 256 {
            return Err("xls の行列上限を超えています".into());
        }
        let mut dims = vec![];
        dims.extend(if block_count == 0 { 0 } else { first_row - 1 }.to_le_bytes());
        dims.extend(if block_count == 0 { 0 } else { r }.to_le_bytes());
        dims.extend(0u16.to_le_bytes());
        dims.extend((if block_count == 0 { 0 } else { c as u16 }).to_le_bytes());
        dims.extend(0u16.to_le_bytes());
        record(0x0200, &dims, &mut b);
        let mut db_positions = vec![];
        for block in blocks.into_values() {
            let row_start = b.len();
            for (r, cells) in &block {
                super::xls_rows::write_row(
                    s,
                    *r,
                    cells.keys().next().copied(),
                    cells.keys().next_back().copied(),
                    &mut b,
                    s.row_styles
                        .get(r)
                        .map(|style| fonts.intern(style))
                        .transpose()?,
                    cells.values().any(|cell| cell.shows_current_phonetic()),
                )?;
            }
            let mut first_cells = vec![];
            for (r, cells) in block {
                if !cells.is_empty() {
                    first_cells.push(b.len());
                }
                for (c, v) in cells {
                    let mut d = vec![];
                    d.extend(((r - 1) as u16).to_le_bytes());
                    d.extend(((c - 1) as u16).to_le_bytes());
                    d.extend(fonts.intern(&v.style)?.to_le_bytes());
                    let text = v.input.strip_prefix('\'').unwrap_or(&v.input);
                    let has_rich_text = v.current_rich_text(text).is_some();
                    if v.input.starts_with('=') {
                        if has_rich_text {
                            return Err("XLS の数式セルには文字ごとの書式を保存できません".into());
                        }
                        let tokens = compiler
                            .compile(&v.input, &s.name, r, c)
                            .map_err(|e| format!("{}!{}: {e}", s.name, address(r, c)))?;
                        super::xls_formula::write(v, &tokens, d, &mut b)?;
                    } else if v.input.is_empty() {
                        record(0x0201, &d, &mut b)
                    } else if !has_rich_text
                        && (v.input.eq_ignore_ascii_case("TRUE")
                            || v.input.eq_ignore_ascii_case("FALSE"))
                    {
                        d.extend([u8::from(v.input.eq_ignore_ascii_case("TRUE")), 0]);
                        record(0x0205, &d, &mut b)
                    } else if !has_rich_text && v.value_type == 16 && !v.input.starts_with('\'') {
                        d.extend([
                            error_code(&v.value).ok_or("xls に保存できないエラー値です")?,
                            1,
                        ]);
                        record(0x0205, &d, &mut b)
                    } else if !has_rich_text
                        && let Some(n) = v
                            .literal_number()
                            .and_then(|value| value.parse::<f64>().ok())
                    {
                        d.extend(n.to_le_bytes());
                        record(0x0203, &d, &mut b)
                    } else {
                        let phonetic_font = if v.has_current_phonetic() {
                            if let Some(style) = &v.phonetic_font {
                                if 0. < style.size && style.size < 1. {
                                    return Err(format!(
                                        "{}!{}: XLS の読み仮名は 1 pt 以上です。現在の読みのサイズを保つには XLSX で保存してください",
                                        s.name,
                                        address(r, c)
                                    ));
                                }
                                fonts.note_font(style, 0).map_err(|error| {
                                    format!("{}!{}: 読み仮名の書式: {error}", s.name, address(r, c))
                                })?
                            } else {
                                fonts.note_font(&v.default_phonetic_font(), 0)?
                            }
                        } else {
                            0
                        };
                        let runs = super::xls_strings::encode_rich_text(v, &mut fonts)?;
                        d.extend(strings.intern(v, phonetic_font, runs)?.to_le_bytes());
                        record(0x00fd, &d, &mut b)
                    }
                }
            }
            let mut offsets = vec![];
            if first_cells.is_empty() {
                offsets.extend(0u32.to_le_bytes());
            } else {
                offsets.extend(
                    u32::try_from(b.len() - row_start)
                        .map_err(|_| "xls 行ブロックが大きすぎます")?
                        .to_le_bytes(),
                );
                let mut previous = row_start + 20; // end of the first 16-byte ROW payload
                for position in first_cells {
                    offsets.extend(
                        u16::try_from(position - previous)
                            .map_err(|_| "xls セル索引の間隔が大きすぎます")?
                            .to_le_bytes(),
                    );
                    previous = position;
                }
            }
            db_positions.push(b.len());
            record(0x00d7, &offsets, &mut b);
        }
        super::xls_merges::write(s, &mut b)?;
        let charts = super::xls_charts::write_embedded(
            s,
            sheets,
            &mut compiler,
            legend_layouts,
            &mut fonts,
        )?;
        notes.sheet(s, &mut fonts, &charts, &mut b)?;
        super::xls_print::write_header_footer(s, &mut b)?;
        let mut window = [0u8; 18];
        let (frozen_rows, frozen_columns) = s.frozen_panes.unwrap_or_default();
        if frozen_rows >= 65_536 || frozen_columns >= 256 {
            return Err("固定行・列が旧 XLS のシート範囲を超えています。".into());
        }
        let frozen = (frozen_rows, frozen_columns) != (0, 0);
        let active = s
            .active_cell
            .or(s.selection_end.map(|_| (1, 1)))
            .filter(|&(row, col)| (1..=65_536).contains(&row) && (1..=256).contains(&col));
        let splits = (frozen_rows, frozen_columns);
        let active_pane = frozen_pane_index(splits, active.unwrap_or((1, 1)));
        let gridline_index = s
            .gridline_color
            .map(|color| fonts.color_index(color))
            .transpose()?
            .unwrap_or(64);
        let flags = (u16::from(s.show_outline_symbols) << 7)
            | u16::from(s.show_formulas)
            | (u16::from(gridline_index == 64) << 5)
            | (u16::from(s.show_zeros) << 4)
            | (u16::from(s.show_gridlines) << 1)
            | (u16::from(s.show_headings) << 2)
            | if frozen { 0x0108 } else { 0 }
            | if s.right_to_left { 0x40 } else { 0 }
            | if sheet_index == active_sheet {
                0x600
            } else {
                0
            };
        window[..2].copy_from_slice(&flags.to_le_bytes());
        let (row, col) = s
            .view_origin
            .or(active)
            .filter(|&(row, col)| (1..=65_536).contains(&row) && (1..=256).contains(&col))
            .unwrap_or((1, 1));
        let window_row = if frozen_rows > 0 { 0 } else { (row - 1) as u16 };
        let window_col = if frozen_columns > 0 {
            0
        } else {
            (col - 1) as u16
        };
        window[2..4].copy_from_slice(&window_row.to_le_bytes());
        window[4..6].copy_from_slice(&window_col.to_le_bytes());
        window[6..8].copy_from_slice(&gridline_index.to_le_bytes());
        record(0x023e, &window, &mut b);
        if frozen {
            let mut pane = Vec::with_capacity(10);
            for value in [
                frozen_columns,
                frozen_rows,
                (row - 1).max(frozen_rows),
                (col - 1).max(frozen_columns),
            ] {
                pane.extend((value as u16).to_le_bytes());
            }
            pane.extend([active_pane, 0]);
            record(0x0041, &pane, &mut b);
            for (&index, saved) in &s.inactive_pane_selections {
                if index != active_pane
                    && index == frozen_pane_index(splits, saved.active)
                {
                    if !saved.fits((65_536, 256)) {
                        return Err("固定ペインの選択範囲が旧 XLS のシート範囲を超えています。".into());
                    }
                    let (row, col) = saved.active;
                    let (top, left, bottom, right) = saved.area;
                    let mut selection = vec![index];
                    for value in [row - 1, col - 1, 0, 1, top - 1, bottom - 1] {
                        selection.extend((value as u16).to_le_bytes());
                    }
                    selection.extend([(left - 1) as u8, (right - 1) as u8]);
                    record(0x001d, &selection, &mut b);
                }
            }
        }
        if let Some(active @ (row, col)) = active {
            let mut selection = vec![active_pane];
            let end = s
                .selection_end
                .filter(|&(r, c)| (1..=65_536).contains(&r) && (1..=256).contains(&c))
                .unwrap_or(active);
            let area = grid_rect(active, end);
            let (top, left, bottom, right) = if end == active {
                area
            } else {
                expand_grid_selection(s, area, (65_536, 256))
            };
            for value in [row - 1, col - 1, 0, 1, top - 1, bottom - 1] {
                selection.extend((value as u16).to_le_bytes());
            }
            selection.extend([(left - 1) as u8, (right - 1) as u8]);
            record(0x001d, &selection, &mut b);
        }
        let phonetic_font_id = s
            .phonetic_defaults
            .as_ref()
            .and_then(|defaults| defaults.font.as_ref())
            .map(|font| fonts.note_font(font, font.cell_script as u16))
            .transpose()?
            .unwrap_or(0);
        super::xls_print::write_phonetic_visibility(s, phonetic_font_id, &mut b)?;
        super::xls_conditional::write(s, &mut fonts, &mut compiler, &mut b)?;
        super::xls_links::write(s, &mut b)?;
        super::xls_validation::write(s, &compiler.names, &mut b)?;
        let tab_color_offset = super::xls_print::write_sheet_tab_color(s, &mut b);
        record(0x000A, &[], &mut b);
        let patch_locations: Vec<_> = std::iter::once((index_start + 16, column_position))
            .chain(
                db_positions
                    .into_iter()
                    .enumerate()
                    .map(|(i, pos)| (index_start + 20 + i * 4, pos)),
            )
            .map(|(location, target)| {
                b[location..location + 4].copy_from_slice(&(target as u32).to_le_bytes());
                location
            })
            .collect();
        streams.push((b, patch_locations, tab_color_offset));
    }
    let mut global = vec![];
    bof(0x05, &mut global);
    record(0x0042, &1200u16.to_le_bytes(), &mut global);
    super::xls_protection::write(protection, &mut global);
    let date_mode = u16::from(doc.date_system == DateSystem::Excel1904);
    record(0x0022, &date_mode.to_le_bytes(), &mut global);
    let mut window = Vec::new();
    for v in [
        0u16,
        0,
        16380,
        10000,
        0x0038,
        active_sheet as u16,
        first_tab as u16,
        1,
        600,
    ] {
        window.extend(v.to_le_bytes());
    }
    record(0x003d, &window, &mut global);
    let hide_obj: u16 = match doc.sheet_object_display {
        SheetObjectDisplay::All => 0,
        SheetObjectDisplay::Placeholders => 1,
        SheetObjectDisplay::Hidden => 2,
    };
    record(0x008d, &hide_obj.to_le_bytes(), &mut global);
    fonts.prepare_tab_colors(sheets);
    fonts.write(&mut global);
    let mut offsets = vec![];
    for s in sheets {
        let units = s.name.encode_utf16().collect::<Vec<_>>();
        if units.len() > 31 {
            return Err("xls シート名は31文字以内です".into());
        }
        let mut d = vec![0; 6];
        d[5] = if s.chart_sheet_print.is_some() { 2 } else { 0 };
        d[4] = match s.visibility {
            SheetVisibility::Visible => 0,
            SheetVisibility::Hidden => 1,
            SheetVisibility::VeryHidden => 2,
        };
        d.push(units.len() as u8);
        d.push(1);
        for u in units {
            d.extend(u.to_le_bytes())
        }
        offsets.push(global.len() + 4);
        record(0x0085, &d, &mut global)
    }
    let mut defined_names = Vec::new();
    compiler.write_names(sheets, &mut defined_names)?;
    let print_names = super::xls_print_names::write(sheets, doc.package.as_deref(), &mut compiler)?;
    compiler.write_links(&mut global)?;
    global.extend(defined_names);
    global.extend(print_names);
    if sheets.iter().any(|sheet| {
        !sheet.xls_header_pictures.is_empty()
            || sheet
                .charts
                .iter()
                .any(|chart| !chart.xls_header_pictures.is_empty())
    }) {
        super::xls_print::write_header_pictures(&doc.xls_header_picture_groups, &mut global)?;
    }
    notes.global(&mut global)?;
    strings.write(&mut global);
    record(0x000A, &[], &mut global);
    let mut off = global.len();
    for (i, (b, patches, tab_color_offset)) in streams.iter_mut().enumerate() {
        if let Some(offset) = tab_color_offset {
            super::xls_print::finalize_sheet_tab_color(b, *offset, &fonts);
        }
        for location in patches {
            let relative = u32::from_le_bytes(b[*location..*location + 4].try_into().unwrap());
            let absolute = u32::try_from(off)
                .ok()
                .and_then(|base| base.checked_add(relative))
                .ok_or("xls ファイル位置が大きすぎます")?;
            b[*location..*location + 4].copy_from_slice(&absolute.to_le_bytes());
        }
        global[offsets[i]..offsets[i] + 4].copy_from_slice(&(off as u32).to_le_bytes());
        off += b.len()
    }
    for (b, _, _) in streams {
        global.extend(b)
    }
    let cursor = std::io::Cursor::new(Vec::new());
    // BIFF8 workbooks use the broadly supported 512-byte-sector CFB container.
    let mut compound = cfb::CompoundFile::create_with_version(cfb::Version::V3, cursor)
        .map_err(|e| e.to_string())?;
    {
        let mut stream = compound
            .create_stream("/Workbook")
            .map_err(|e| e.to_string())?;
        stream.write_all(&global).map_err(|e| e.to_string())?;
    }
    let outline = super::outline_hidden::capture_book(sheets);
    if !outline.is_empty() {
        let bytes = serde_json::to_vec(&outline).map_err(|error| error.to_string())?;
        if bytes.len() as u64 >= LEGACY_STREAM_LIMIT {
            return Err("旧 XLS のアウトライン設定が大きすぎます".into());
        }
        compound
            .create_stream(super::outline_hidden::XLS_STREAM)
            .and_then(|mut stream| stream.write_all(&bytes))
            .map_err(|error| error.to_string())?;
    }
    let cursor = compound.into_inner();
    super::write_document_bytes(doc, path, &cursor.into_inner())?;
    if let Content::Sheets(sheets) = &mut doc.content {
        for ((sheet, saved), legend_layouts) in sheets
            .iter_mut()
            .zip(saved_print_records)
            .zip(saved_legend_layouts)
        {
            let [(rows, row_spans), (columns, column_spans)] = saved.breaks;
            sheet.legacy_printer_paper = saved.printer;
            sheet.print.paper = saved.paper;
            sheet.print.custom_paper = saved.custom_paper;
            sheet.print.row_breaks = rows;
            sheet.print.partial_row_breaks = row_spans;
            sheet.print.column_breaks = columns;
            sheet.print.partial_column_breaks = column_spans;
            sheet.print.automatic_paper = saved.automatic_paper;
            sheet.print.scale = saved.scale;
            sheet.print.fit_pages = Some(saved.fit_pages);
            for (chart, legend) in sheet.charts.iter_mut().zip(legend_layouts) {
                legend.apply(chart);
            }
        }
    }
    Ok(())
}
