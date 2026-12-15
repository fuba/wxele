use crate::{Result, model::*};

pub(super) fn charset_language(charset: u8) -> Option<&'static str> {
    match charset {
        0x80 => Some("ja-JP"),
        0x81 | 0x82 => Some("ko-KR"),
        0x86 => Some("zh-Hans"),
        0x88 => Some("zh-Hant"),
        0xa3 => Some("vi-VN"),
        _ => None,
    }
}

pub(super) fn language_charset(language: Option<&str>) -> Option<u8> {
    let mut subtags = language?.split('-');
    match subtags.next()?.to_ascii_lowercase().as_str() {
        "ja" => Some(0x80),
        "ko" => Some(0x81),
        "vi" => Some(0xa3),
        "zh" => subtags.find_map(|tag| match tag.to_ascii_lowercase().as_str() {
            "hans" | "cn" | "sg" => Some(0x86),
            "hant" | "tw" | "hk" | "mo" => Some(0x88),
            _ => None,
        }),
        _ => None,
    }
}

// A language identifies a fallback font but cannot represent every Office charset.
pub(super) fn charset_override(charset: u8) -> Option<u8> {
    (language_charset(charset_language(charset)) != Some(charset)).then_some(charset)
}

pub(super) fn font_charset(language: Option<&str>, retained: Option<u8>) -> Option<u8> {
    let preferred = language_charset(language);
    retained
        .filter(|&charset| {
            preferred.is_none() || preferred == language_charset(charset_language(charset))
        })
        .or(preferred)
}

#[test]
fn cell_protection_survives_style_edits_and_both_excel_formats() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let protection = [1, 1, 0, 0x0ab1];
    sheets[0].sheet_protection = Some(protection);
    for col in 1..=4 {
        let cell = sheets[0].ensure_cell(1, col);
        cell.input = "=1+2".into();
        cell.style.unlocked = col & 1 != 0;
        cell.style.formula_hidden = col > 2;
    }
    doc.recalculate();
    let base = std::env::temp_dir().join(format!("wxele-protection-xf-{}", std::process::id()));
    for (index, extension) in ["xls", "xlsx", "xls", "xlsx", "xlsx"].into_iter().enumerate() {
        let path = base.with_extension(format!("{index}.{extension}"));
        super::save(&mut doc, &path).unwrap();
        let saved = super::open(&path);
        std::fs::remove_file(path).unwrap();
        doc = saved.unwrap();
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        assert_eq!(sheets[0].sheet_protection, Some(protection));
        for col in 1..=4 {
            let cell = sheets[0].ensure_cell(1, col);
            assert_eq!(cell.style.unlocked, col & 1 != 0, "{extension} column {col}");
            assert_eq!(cell.style.formula_hidden, col > 2, "{extension} column {col}");
            assert_eq!(cell.value, "3");
            cell.style.bold = !cell.style.bold;
        }
    }
}

#[test]
fn regional_font_charsets_survive_xls_and_xlsx_saves() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let languages = [
        Some("ja-JP"),
        Some("ko-KR"),
        Some("zh-Hans"),
        Some("zh-Hant"),
        Some("vi-VN"),
        None,
        Some("ko-KR"),
        None,
    ];
    for (col, language) in (1..).zip(languages) {
        let cell = sheets[0].ensure_cell(1, col);
        cell.input = "漢字".into();
        cell.style.text_language = language.map(str::to_owned);
        cell.style.font_charset = match col {
            7 => Some(0x82),
            8 => Some(0xb1),
            _ => None,
        };
    }
    let rich = sheets[0].ensure_cell(2, 1);
    rich.input = "骨骨🦀".into();
    for (range, language, charset) in [(0..3, "ko-KR", Some(0x82)), (3..6, "zh-Hans", None)] {
        rich.rich_text_runs.push(CellTextRun {
            range,
            font: None,
            text_language: Some(language.into()),
            font_charset: charset,
            size: None,
            color: None,
            bold: None,
            italic: None,
            strike: None,
            underline: None,
            script: Default::default(),
        });
    }
    rich.original_input = Some(rich.input.clone());
    let annotated = sheets[0].ensure_cell(2, 2);
    annotated.input = "漢字".into();
    annotated.original_input = Some(annotated.input.clone());
    annotated.phonetic_text = Some("かんじ".into());
    annotated.show_phonetic = true;
    annotated.phonetic_font = Some(Style {
        font_charset: Some(0xb1),
        ..annotated.default_phonetic_font()
    });
    sheets[0].legacy_notes.insert(
        "A3".into(),
        LegacyCellNote {
            author: "編集者".into(),
            text: "骨骨🦀".into(),
            visible: true,
            anchor: None,
            runs: [(0, "ja-JP"), (3, "zh-Hans")]
                .into_iter()
                .map(|(start, language)| LegacyNoteRun {
                    start,
                    style: Style {
                        text_language: Some(language.into()),
                        ..Style::default()
                    },
                    script: 0,
                })
                .collect(),
            appearance: LegacyNoteAppearance {
                fill: Some([242, 232, 192]),
                stroke: Some(([32, 48, 64], 1.25)),
                insets: Some([3., 5., 4., 6.]),
                reading_order: Some(CellReadingOrder::RightToLeft),
            },
            skip_print: true,
            alignment: NoteTextAlignment {
                horizontal: Some(ParagraphAlignment::Center),
                vertical: NoteVerticalAlignment::Center,
                orientation: NoteTextOrientation::Counterclockwise,
            },
        },
    );
    doc.recalculate();
    let base = std::env::temp_dir().join(format!("wxele-font-charsets-{}", std::process::id()));
    for (index, extension) in ["xls", "xlsx", "xls"].into_iter().enumerate() {
        let path = base.with_extension(format!("{index}.{extension}"));
        super::save(&mut doc, &path).unwrap();
        let saved = super::open(&path);
        std::fs::remove_file(path).unwrap();
        doc = saved.unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        for (col, language) in (1..).zip(languages) {
            let style = &sheets[0].cell(1, col).unwrap().style;
            assert_eq!(style.text_language.as_deref(), language);
            assert_eq!(
                style.font_charset,
                match col {
                    7 => Some(0x82),
                    8 => Some(0xb1),
                    _ => None,
                }
            );
        }
        let rich = sheets[0].cell(2, 1).unwrap();
        assert_eq!(rich.input, "骨骨🦀");
        for (run, (range, language, charset)) in rich
            .rich_text_runs
            .iter()
            .zip([(0..3, "ko-KR", Some(0x82)), (3..6, "zh-Hans", None)])
        {
            assert_eq!(run.range, range);
            assert_eq!(run.text_language.as_deref(), Some(language));
            assert_eq!(run.font_charset, charset);
        }
        assert!(rich.rich_text_runs.len() >= 2);
        let annotated = sheets[0]
            .cell(2, 2)
            .unwrap()
            .phonetic_font
            .as_ref()
            .unwrap();
        assert_eq!(annotated.font_charset, Some(0xb1));
        let note = if extension == "xls" {
            let saved_note = &sheets[0].legacy_notes["A3"];
            assert_eq!(saved_note.author, "編集者");
            assert!(saved_note.visible && saved_note.skip_print);
            assert_eq!(saved_note.appearance.fill, Some([242, 232, 192]));
            assert_eq!(saved_note.appearance.stroke, Some(([32, 48, 64], 1.25)));
            assert_eq!(saved_note.appearance.insets, Some([3., 5., 4., 6.]));
            assert_eq!(
                saved_note.appearance.reading_order,
                Some(CellReadingOrder::RightToLeft)
            );
            assert_eq!(
                saved_note.alignment.horizontal,
                Some(ParagraphAlignment::Center)
            );
            assert_eq!(saved_note.alignment.vertical, NoteVerticalAlignment::Center);
            assert_eq!(
                saved_note.alignment.orientation,
                NoteTextOrientation::Counterclockwise
            );
            assert!(saved_note.anchor.is_some());
            super::xlsx::PrintNoteText::from_legacy(saved_note, 11., false)
        } else {
            super::xlsx::printable_notes(
                doc.package.as_deref(),
                &sheets[0],
                sheets,
                PrintNotes::AtEnd,
                |_, _| true,
            )
            .unwrap()
            .remove(&(3, 1))
            .unwrap()
        };
        assert_eq!(note.text, "編集者\n骨骨🦀");
        assert_eq!(
            note.spans
                .iter()
                .filter_map(|span| Some((span.range.clone(), span.style.text_language.as_deref()?)))
                .collect::<Vec<_>>(),
            [(10..13, "ja-JP"), (13..20, "zh-Hans")]
        );
    }
}

pub(super) fn normal_digit_width(style: &Style) -> f64 {
    // Older Wxele XLS files stored generic names with 7-pixel column units.
    // Keep reading and writing those units to preserve existing column geometry.
    if crate::font_assets::generic_family(&style.font).is_some() {
        return 7.;
    }
    super::xlsx::normal_font_digit_width(
        &style.font,
        f64::from((style.size * 20.).round()) / 20.,
        style.bold,
        style.italic,
    )
}
fn cell_script(value: u16) -> crate::model::CellTextScript {
    use crate::model::CellTextScript::*;
    match value {
        1 => Superscript,
        2 => Subscript,
        _ => Baseline,
    }
}

fn word(b: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        b.get(at..at + 2)
            .ok_or("xls 文字書式レコードが短すぎます")?
            .try_into()
            .unwrap(),
    ))
}
#[derive(Default)]
pub(super) struct Fonts {
    fonts: Vec<Style>,
    xfs: Vec<Vec<u8>>,
    color_indices: Vec<u16>,
    scripts: Vec<u16>,
    palette: Vec<[u8; 3]>,
    formats: std::collections::BTreeMap<u16, String>,
}
impl Fonts {
    pub(super) fn normal_font(&self) -> Option<Style> {
        // BIFF8 reserves the first style XF for the Normal cell style.
        self.xfs
            .first()
            .and_then(|xf| (word(xf, 4).ok()? & 4 != 0).then_some(word(xf, 0).ok()?))
            .and_then(|font| self.note_font(font, 0))
            .map(|mut font| {
                font.style.cell_script = cell_script(font.script);
                font.style
            })
    }

    pub(super) fn differential_number_format(&self, id: u16) -> Option<String> {
        if let Some(format) = self.formats.get(&id) {
            return Some(format.clone());
        }
        let format = crate::number_format::builtin(u32::from(id));
        (id == 0 || format != "General").then(|| format.into())
    }

    pub(super) fn indexed_colors(&self) -> Vec<[u8; 3]> {
        (0..64).map(|i| self.color(i)).collect()
    }
    pub(super) fn color(&self, index: usize) -> [u8; 3] {
        if (8..64).contains(&index) {
            self.palette
                .get(index - 8)
                .copied()
                .unwrap_or_else(|| super::colors::indexed(index))
        } else if index < 8 {
            super::colors::indexed(index)
        } else if index == 65 {
            [255, 255, 255]
        } else {
            [0, 0, 0]
        }
    }
    pub(super) fn global(&mut self, id: u16, b: &[u8]) -> Result<()> {
        match id {
            0x41e => {
                let (id, format) = super::xls_number_formats::read(b)?;
                self.formats.insert(id, format);
            }
            0x31 => {
                if b.len() < 16 {
                    return Err("xls FONTレコードが短すぎます".into());
                }
                let count = b[14] as usize;
                let wide = b[15] & 1 != 0;
                let text = b
                    .get(16..16 + count * if wide { 2 } else { 1 })
                    .ok_or("xls フォント名が切れています")?;
                let name = if wide {
                    String::from_utf16_lossy(
                        &text
                            .chunks_exact(2)
                            .map(|u| u16::from_le_bytes([u[0], u[1]]))
                            .collect::<Vec<_>>(),
                    )
                } else {
                    text.iter().map(|c| char::from(*c)).collect()
                };
                let height = word(b, 0)?;
                if height != 0 && !(20..=8191).contains(&height) {
                    return Err("xls フォントサイズが範囲外です".into());
                }
                let flags = word(b, 2)?;
                self.color_indices.push(word(b, 4)?);
                self.scripts.push(word(b, 8)?);
                self.fonts.push(Style {
                    font: name,
                    text_language: charset_language(b[12]).map(str::to_owned),
                    font_charset: charset_override(b[12]).filter(|&charset| charset != 0),
                    size: height as f32 / 20.,
                    bold: word(b, 6)? >= 700,
                    italic: flags & 2 != 0,
                    strike: flags & 8 != 0,
                    underline: match b[10] {
                        1 => "single",
                        2 => "double",
                        0x21 => "singleAccounting",
                        0x22 => "doubleAccounting",
                        _ => "none",
                    }
                    .into(),
                    ..Default::default()
                });
            }
            0xe0 => {
                if b.len() != 20 {
                    return Err("xls XFレコードの長さが不正です".into());
                }
                self.xfs.push(b.to_vec());
            }
            0x92 => {
                if word(b, 0)? != 56 || b.len() != 226 {
                    return Err("xls パレットの件数/長さが不正です".into());
                }
                self.palette = b[2..].chunks_exact(4).map(|c| [c[0], c[1], c[2]]).collect();
            }
            _ => {}
        }
        Ok(())
    }
    pub(super) fn note_font(&self, index: u16, start: usize) -> Option<LegacyNoteRun> {
        let physical = match usize::from(index) {
            4 => return None,
            n if n > 4 => n - 1,
            n => n,
        };
        let mut style = self.fonts.get(physical)?.clone();
        style.color = self.color(usize::from(self.color_indices[physical]));
        if style.size <= 0. {
            style.size = Style::default().size;
        }
        Some(LegacyNoteRun {
            start,
            style,
            script: self.scripts[physical],
        })
    }

    pub(super) fn chart_font(&self, index: u16) -> Option<Style> {
        let physical = index.checked_sub(1)?;
        self.note_font(physical + u16::from(physical >= 4), 0)
            .map(|run| run.style)
    }

    pub(super) fn chart_font_count(&self) -> usize {
        self.fonts.len()
    }

    pub(super) fn chart_local_fonts(&self) -> Self {
        Self {
            palette: self.palette.clone(),
            ..Default::default()
        }
    }

    fn read_style(&self, index: u16) -> Result<Option<Style>> {
        if self.fonts.is_empty() {
            return Ok(None);
        }
        let xf = self
            .xfs
            .get(index as usize)
            .ok_or("xls セルXF番号が不正です")?;
        let flags = word(xf, 4)?;
        let font_xf = if flags & 4 == 0 && xf[9] & 8 == 0 {
            self.xfs.get((flags >> 4) as usize).unwrap_or(xf)
        } else {
            xf
        };
        let index = word(font_xf, 0)? as usize;
        if index == 4 {
            return Err("xls 予約フォント番号が使われています".into());
        }
        let physical_index = if index > 4 { index - 1 } else { index };
        let font = self
            .fonts
            .get(physical_index)
            .ok_or("xls フォント番号が不正です")?;
        let mut style = Cell::default().style;
        style.font = font.font.clone();
        style.text_language.clone_from(&font.text_language);
        style.font_charset = font.font_charset;
        style.size = font.size;
        style.cell_script = cell_script(self.scripts[physical_index]);
        style.bold = font.bold;
        style.italic = font.italic;
        style.strike = font.strike;
        style.underline = font.underline.clone();
        let alignment = if flags & 4 == 0 && xf[9] & 0x10 == 0 {
            self.xfs.get((flags >> 4) as usize).unwrap_or(xf)
        } else {
            xf
        };
        style.horizontal = [
            "general",
            "left",
            "center",
            "right",
            "fill",
            "justify",
            "centerContinuous",
            "distributed",
        ][(alignment[6] & 7) as usize]
            .into();
        style.vertical = ["top", "center", "bottom", "justify", "distributed"]
            .get(((alignment[6] >> 4) & 7) as usize)
            .unwrap_or(&"bottom")
            .to_string();
        style.wrap = alignment[6] & 8 != 0;
        style.justify_last_line = alignment[6] & 0x80 != 0;
        style.text_rotation = alignment[7] as u16;
        style.indent = alignment[8] & 15;
        style.shrink_to_fit = alignment[8] & 0x10 != 0;
        style.reading_order = CellReadingOrder::from_code(alignment[8] >> 6);
        let color = self.color_indices[physical_index] as usize;
        style.color = self.color(color);
        let pattern = if flags & 4 == 0 && xf[9] & 0x40 == 0 {
            self.xfs.get((flags >> 4) as usize).unwrap_or(xf)
        } else {
            xf
        };
        let fill = u32::from_le_bytes(pattern[14..18].try_into().unwrap()) >> 26;
        let colors = word(pattern, 18).unwrap();
        let foreground = self.color((colors & 0x7f) as usize);
        let background = self.color(((colors >> 7) & 0x7f) as usize);
        style.fill = (fill == 1).then_some(foreground);
        style.stripe_fill = StripeFill::from_code(fill, foreground, background);
        let border = if flags & 4 == 0 && xf[9] & 0x20 == 0 {
            self.xfs.get((flags >> 4) as usize).unwrap_or(xf)
        } else {
            xf
        };
        style.borders = super::xls_borders::read(&border[10..18], |i| self.color(i))?;
        let protection = if flags & 4 == 0 && xf[9] & 0x80 == 0 {
            self.xfs.get((flags >> 4) as usize).unwrap_or(xf)
        } else {
            xf
        };
        style.unlocked = protection[4] & 1 == 0;
        style.formula_hidden = protection[4] & 2 != 0;
        let number = if flags & 4 == 0 && xf[9] & 4 == 0 {
            self.xfs.get((flags >> 4) as usize).unwrap_or(xf)
        } else {
            xf
        };
        let id = word(number, 2)?;
        style.number_format = self
            .formats
            .get(&id)
            .cloned()
            .unwrap_or_else(|| crate::number_format::builtin(u32::from(id)).into());
        Ok(Some(style))
    }
    fn apply(&self, sheet: &mut Sheet, r: u32, c: u32, index: u16) -> Result<()> {
        if let Some(style) = self.read_style(index)? {
            sheet.cells.entry(address(r, c)).or_default().style = style;
        }
        Ok(())
    }
    pub(super) fn cell(&self, id: u16, b: &[u8], sheet: &mut Sheet) -> Result<()> {
        match id {
            0x7d => {
                let columns = super::xls_columns::colinfo_range(b)?;
                if let Some(style) = self.read_style(word(b, 6)?)? {
                    for c in columns {
                        sheet.column_styles.insert(c, style.clone());
                    }
                }
            }
            0x208 => {
                if b.len() != 16 {
                    return Err("xls 行書式が短すぎます".into());
                }
                if b[12] & 0x80 != 0
                    && let Some(style) = self.read_style(word(b, 14)? & 0xfff)?
                {
                    sheet.row_styles.insert(word(b, 0)? as u32 + 1, style);
                }
            }
            0x203 | 0x204 | 0xfd | 0x205 | 0x201 | 0x27e | 0x006 => self.apply(
                sheet,
                word(b, 0)? as u32 + 1,
                word(b, 2)? as u32 + 1,
                word(b, 4)?,
            )?,
            0xbd | 0xbe => {
                if b.len() < 6 {
                    return Err("xls 複数セルレコードが短すぎます".into());
                }
                let row = word(b, 0)? as u32 + 1;
                let first = word(b, 2)? as u32;
                let last = word(b, b.len() - 2)? as u32;
                let stride = if id == 0xbd { 6 } else { 2 };
                if first > last || last > 255 || b.len() != 6 + (last - first + 1) as usize * stride
                {
                    return Err("xls 複数セルレコードの範囲/長さが不正です".into());
                }
                for col in first..=last {
                    self.apply(
                        sheet,
                        row,
                        col + 1,
                        word(b, 4 + (col - first) as usize * stride)?,
                    )?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

// XF 0 is Normal, 1–14 are the outline styles, and 15 is the default cell XF.
const BUILTIN_XF_COUNT: u16 = 16;

type FontKey = (String, u16, bool, bool, String, bool, [u8; 3], u16, u8);
type XfKey = (u16, [u8; 3], (u32, u16), [u8; 8], u16, u8);
pub(super) struct Writer {
    digit_width: f64,
    keys: std::collections::BTreeMap<FontKey, u16>,
    records: Vec<Vec<u8>>,
    palette: Vec<[u8; 3]>,
    xfs: Vec<XfKey>,
    xf_indices: std::collections::BTreeMap<XfKey, u16>,
    formats: super::xls_number_formats::Writer,
    used_palette: std::collections::BTreeSet<usize>,
}
impl Writer {
    pub(super) fn number_format(&mut self, code: &str) -> Result<u16> {
        self.formats.intern(code)
    }

    pub(super) fn new(doc: &Document) -> Result<Self> {
        let normal_font = doc.workbook_normal_font.clone().unwrap_or_default();
        let mut writer = Self {
            digit_width: normal_digit_width(&normal_font),
            keys: Default::default(),
            records: vec![],
            palette: (8..64).map(super::colors::indexed).collect(),
            xfs: vec![],
            xf_indices: Default::default(),
            formats: Default::default(),
            used_palette: Default::default(),
        };
        for (index, &color) in doc.indexed_colors.iter().enumerate() {
            if color == super::colors::indexed(index) {
                continue;
            }
            if !(8..64).contains(&index) {
                if doc.package.is_some() {
                    return Err(
                        "XLS では固定の色番号を変更できません。XLSX で保存してください。".into(),
                    );
                }
                continue;
            }
            writer.palette[index - 8] = color;
            writer.used_palette.insert(index - 8);
        }
        if let Content::Sheets(sheets) = &doc.content {
            for format in sheets.iter().flat_map(|s| {
                s.cells
                    .values()
                    .map(|c| &c.style)
                    .chain(s.row_styles.values())
                    .chain(s.column_styles.values())
                    .map(|style| style.number_format.as_str())
                    .chain(
                        s.conditional_rules
                            .iter()
                            .filter_map(|rule| rule.format.number_format.as_deref()),
                    )
            }) {
                for index in super::xls_number_formats::color_indices(format) {
                    writer.palette[index] = doc
                        .indexed_colors
                        .get(index + 8)
                        .copied()
                        .unwrap_or_else(|| super::colors::indexed(index + 8));
                    writer.used_palette.insert(index);
                }
            }
        }
        writer.intern_font(&normal_font, normal_font.cell_script as u16)?;
        Ok(writer)
    }
    pub(super) fn digit_width(&self) -> f64 {
        self.digit_width
    }
    pub(super) fn intern(&mut self, style: &Style) -> Result<u16> {
        if style.gradient_fill.is_some() {
            return Err(
                "セルのグラデーションは XLS に保存できません。XLSX で保存してください。".into(),
            );
        }
        let h = [
            "general",
            "left",
            "center",
            "right",
            "fill",
            "justify",
            "centerContinuous",
            "distributed",
        ]
        .iter()
        .position(|v| *v == style.horizontal)
        .ok_or("xls 横配置が不正です")? as u8;
        if style.justify_last_line && h != 7 {
            return Err("xls の最終行の両端揃えには横の均等割付が必要です".into());
        }
        let v = ["top", "center", "bottom", "justify", "distributed"]
            .iter()
            .position(|v| *v == style.vertical)
            .ok_or("xls 縦配置が不正です")? as u8;
        if style.indent > 15 || style.text_rotation > 180 && style.text_rotation != 255 {
            return Err("xls インデント/文字回転が範囲外です".into());
        }
        let font = self.note_font(style, style.cell_script as u16)?;
        let alignment = [
            h | (v << 4)
                | if style.wrap { 8 } else { 0 }
                | if style.justify_last_line { 0x80 } else { 0 },
            style.text_rotation as u8,
            style.indent
                | if style.shrink_to_fit { 0x10 } else { 0 }
                | ((style.reading_order as u8) << 6),
        ];
        let fill = if let Some(stripe) = style.stripe_fill {
            let foreground = self.color_index(stripe.foreground)?;
            let background = self.color_index(stripe.background)?;
            (stripe.code(), foreground | (background << 7))
        } else if let Some(color) = style.fill {
            (1, self.color_index(color)? | (0x41 << 7))
        } else {
            (0, 0x40 | (0x41 << 7))
        };
        let borders = super::xls_borders::write(&style.borders, |color| {
            self.color_index(color)
                .map(|index| if index == 0 { 64 } else { index })
        })?;
        let number = self.formats.intern(&style.number_format)?;
        let protection = u8::from(!style.unlocked) | (u8::from(style.formula_hidden) << 1);
        let key = (font, alignment, fill, borders, number, protection);
        if let Some(index) = self.xf_indices.get(&key) {
            return Ok(*index);
        }
        if self.xfs.len() >= 4000 {
            return Err("xls セル書式が多すぎます".into());
        }
        let index = self.xfs.len() as u16 + BUILTIN_XF_COUNT;
        self.xfs.push(key);
        self.xf_indices.insert(key, index);
        Ok(index)
    }
    pub(super) fn note_font(&mut self, style: &Style, script: u16) -> Result<u16> {
        let physical = self.intern_font(style, script)? - 1;
        Ok(physical + u16::from(physical >= 4))
    }

    pub(super) fn chart_font(&mut self, style: &Style) -> Result<u16> {
        self.intern_font(style, 0)
    }

    fn intern_font(&mut self, style: &Style, script: u16) -> Result<u16> {
        let height = (style.size * 20.).round();
        if !height.is_finite() || height != 0. && !(20. ..=8191.).contains(&height) {
            return Err("xls フォントサイズが範囲外です".into());
        }
        let charset = font_charset(style.text_language.as_deref(), style.font_charset).unwrap_or(0);
        let key = (
            style.font.clone(),
            height as u16,
            style.bold,
            style.italic,
            style.underline.clone(),
            style.strike,
            style.color,
            script,
            charset,
        );
        if let Some(index) = self.keys.get(&key) {
            return Ok(*index);
        }
        let units: Vec<_> = style.font.encode_utf16().collect();
        if units.is_empty() || units.len() > 31 || units.contains(&0) {
            return Err("xls フォント名はUTF-16で1〜31文字です".into());
        }
        if self.records.len() >= 1023 {
            return Err("xls フォントの種類が多すぎます".into());
        }
        let underline = match style.underline.as_str() {
            "none" => 0,
            "single" => 1,
            "double" => 2,
            "singleAccounting" => 0x21,
            "doubleAccounting" => 0x22,
            _ => return Err("xls 下線の種類が不正です".into()),
        };
        let color = self.color_index(style.color)?;
        let mut b = vec![];
        for value in [
            height as u16,
            if style.italic { 2 } else { 0 }
                | if style.strike { 8 } else { 0 }
                | if underline != 0 { 4 } else { 0 },
            color,
            if style.bold { 700 } else { 400 },
            script,
        ] {
            b.extend(value.to_le_bytes());
        }
        b.extend([underline, 0, charset, 0, units.len() as u8, 1]);
        for unit in units {
            b.extend(unit.to_le_bytes());
        }
        let index = self.records.len() as u16 + 1;
        self.keys.insert(key, index);
        self.records.push(b);
        Ok(index)
    }
    pub(super) fn color_index(&mut self, color: [u8; 3]) -> Result<u16> {
        let color = if let Some(i) = (0..8).find(|i| super::colors::indexed(*i) == color) {
            i as u16
        } else if let Some(i) = self
            .used_palette
            .iter()
            .copied()
            .find(|i| self.palette[*i] == color)
            .or_else(|| {
                self.palette
                    .iter()
                    .position(|&candidate| candidate == color)
            })
        {
            self.used_palette.insert(i);
            i as u16 + 8
        } else {
            let index = (0..56)
                .find(|i| !self.used_palette.contains(i))
                .ok_or("xls の独自色は56色以内です")?;
            self.palette[index] = color;
            self.used_palette.insert(index);
            index as u16 + 8
        };
        Ok(color)
    }

    pub(super) fn prepare_tab_colors(&mut self, sheets: &[Sheet]) {
        let colors = sheets.iter().filter_map(|sheet| sheet.tab_color);
        // A fallback tab color must not replace a palette entry used by the workbook
        // or an existing exact match for another tab.
        for color in colors.clone() {
            if let Some(index) = self.palette.iter().position(|&value| value == color) {
                self.used_palette.insert(index);
            }
        }
        for color in colors {
            if self.palette.contains(&color) {
                continue;
            }
            let Some(index) =
                (0..self.palette.len()).find(|index| !self.used_palette.contains(index))
            else {
                break;
            };
            self.palette[index] = color;
            self.used_palette.insert(index);
        }
    }

    pub(super) fn tab_color_index(&self, color: [u8; 3]) -> u8 {
        let index = self
            .palette
            .iter()
            .enumerate()
            .min_by_key(|(_, candidate)| {
                candidate
                    .iter()
                    .zip(color)
                    .map(|(&a, b)| i32::from(a).abs_diff(i32::from(b)).pow(2))
                    .sum::<u32>()
            })
            .unwrap()
            .0;
        index as u8 + 8
    }
    pub(super) fn write(&self, out: &mut Vec<u8>) {
        fn rec(out: &mut Vec<u8>, id: u16, b: &[u8]) {
            out.extend(id.to_le_bytes());
            out.extend((b.len() as u16).to_le_bytes());
            out.extend(b);
        }
        for b in &self.records {
            rec(out, 0x31, b);
        }
        self.formats.write(out);
        let mut parent = [0; 20];
        parent[4..6].copy_from_slice(&0xfff5u16.to_le_bytes());
        parent[6] = 0x20;
        parent[18..20].copy_from_slice(&(0x40u16 | (0x41 << 7)).to_le_bytes());
        for _ in 0..BUILTIN_XF_COUNT - 1 {
            rec(out, 0xe0, &parent);
        }
        let mut default = parent;
        default[4..6].copy_from_slice(&1u16.to_le_bytes());
        rec(out, 0xe0, &default);
        for (font, alignment, (pattern, colors), borders, number, protection) in &self.xfs {
            let mut xf = vec![0; 20];
            xf[..2].copy_from_slice(&font.to_le_bytes());
            xf[2..4].copy_from_slice(&number.to_le_bytes());
            xf[4] = *protection;
            xf[6..9].copy_from_slice(alignment);
            xf[9] = if *protection == 1 { 0x7c } else { 0xfc };
            xf[10..18].copy_from_slice(borders);
            let lines = u32::from_le_bytes(xf[14..18].try_into().unwrap());
            xf[14..18].copy_from_slice(&(lines | (pattern << 26)).to_le_bytes());
            xf[18..20].copy_from_slice(&colors.to_le_bytes());
            rec(out, 0xe0, &xf);
        }
        rec(out, 0x0293, &[0, 0x80, 0, 0xff]);
        for level in 0..7 {
            rec(out, 0x0293, &[1 + level, 0x80, 1, level]);
            rec(out, 0x0293, &[8 + level, 0x80, 2, level]);
        }
        let mut palette = 56u16.to_le_bytes().to_vec();
        for i in 0..56 {
            let color = self
                .palette
                .get(i)
                .copied()
                .unwrap_or_else(|| super::colors::indexed(i + 8));
            palette.extend(color);
            palette.push(0);
        }
        rec(out, 0x92, &palette);
    }
}
