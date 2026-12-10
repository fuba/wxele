//! BIFF8 SST/Continue writer. All text uses UTF-16, without locale conversion.
use crate::Result;
use crate::model::{Cell, CellTextScript, PhoneticAlignment, PhoneticRun, PhoneticType};
use std::collections::BTreeMap;
const RECORD_LIMIT: usize = 8224;

pub(super) fn rich_text_runs(
    text: &str,
    raw: &[u8],
    fonts: &super::xls_fonts::Fonts,
) -> Result<Vec<crate::model::CellTextRun>> {
    let mut bytes_by_unit = Vec::new();
    for (byte, character) in text.char_indices() {
        bytes_by_unit.push(Some(byte));
        if character.len_utf16() == 2 {
            bytes_by_unit.push(None);
        }
    }
    bytes_by_unit.push(Some(text.len()));
    let mut formats = raw
        .chunks_exact(4)
        .map(|run| {
            let start = usize::from(u16::from_le_bytes([run[0], run[1]]));
            let font = u16::from_le_bytes([run[2], run[3]]);
            (start, font)
        })
        .peekable();
    let mut result: Vec<crate::model::CellTextRun> = Vec::new();
    let mut previous_font = None;
    while let Some((start, font)) = formats.next() {
        if start == bytes_by_unit.len() - 1 && formats.peek().is_none() {
            break;
        }
        let end = formats
            .peek()
            .map_or(bytes_by_unit.len() - 1, |&(start, _)| start);
        let range = bytes_by_unit
            .get(start)
            .copied()
            .flatten()
            .zip(bytes_by_unit.get(end).copied().flatten())
            .filter(|(start, end)| start < end)
            .ok_or("XLS のセル内文字書式の範囲が不正です")?;
        if previous_font == Some(font)
            && let Some(previous) = result.last_mut()
        {
            previous.range.end = range.1;
            continue;
        }
        let run = fonts
            .note_font(font, 0)
            .ok_or("XLS のセル内文字書式のフォントが不正です")?;
        let style = run.style;
        result.push(crate::model::CellTextRun {
            range: range.0..range.1,
            font: Some(style.font),
            text_language: style.text_language,
            font_charset: style.font_charset,
            size: Some(style.size),
            color: Some(style.color),
            bold: Some(style.bold),
            italic: Some(style.italic),
            strike: Some(style.strike),
            underline: Some(style.underline),
            script: Some(match run.script {
                1 => CellTextScript::Superscript,
                2 => CellTextScript::Subscript,
                _ => CellTextScript::Baseline,
            }),
        });
        previous_font = Some(font);
    }
    Ok(result)
}

#[derive(Default)]
pub(super) struct Strings {
    indices: BTreeMap<String, BTreeMap<StringFormatting, u32>>,
    values: Vec<(Vec<u16>, StringFormatting)>,
    references: u32,
}

type StringFormatting = (Vec<[u16; 2]>, Vec<u8>);

pub(super) fn encode_rich_text(
    cell: &Cell,
    fonts: &mut super::xls_fonts::Writer,
) -> Result<Vec<[u16; 2]>> {
    let text = cell.input.strip_prefix('\'').unwrap_or(&cell.input);
    let Some(runs) = cell.current_rich_text(text) else {
        return Ok(Vec::new());
    };
    if text.encode_utf16().count() > 32767 {
        return Err("xls セル文字列はUTF-16で32767文字以内です".into());
    }
    let base = fonts.note_font(&cell.style, cell.style.cell_script as u16)?;
    let mut formats = Vec::new();
    let mut active_font = base;
    let mut change_font = |offset, font| {
        if font != active_font {
            formats.push([offset, font]);
            active_font = font;
        }
    };
    let mut previous = 0;
    let mut offset = 0u16;
    for run in runs {
        let gap = text
            .get(previous..run.range.start)
            .ok_or("XLS のセル内文字書式の範囲が不正です")?;
        let span = text
            .get(run.range.clone())
            .filter(|text| !text.is_empty())
            .ok_or("XLS のセル内文字書式の範囲が不正です")?;
        if !gap.is_empty() {
            change_font(offset, base);
        }
        offset += gap.encode_utf16().count() as u16;
        let style = crate::layout::cell_run_style(&cell.style, run, 1.);
        change_font(offset, fonts.note_font(&style, style.cell_script as u16)?);
        offset += span.encode_utf16().count() as u16;
        previous = run.range.end;
    }
    if previous < text.len() {
        change_font(offset, base);
    }
    Ok(formats)
}

#[test]
fn identical_xls_character_fonts_share_a_format_run() {
    use crate::model::{CellTextRun, Document, Kind};
    let text = "a🦀東京z";
    let mut cell = Cell {
        input: text.into(),
        original_input: Some(text.into()),
        ..Default::default()
    };
    for range in [1..5, 5..8, 8..11] {
        cell.rich_text_runs.push(CellTextRun {
            range,
            font: None,
            text_language: None,
            font_charset: None,
            size: None,
            color: None,
            bold: Some(true),
            italic: None,
            strike: None,
            underline: None,
            script: Default::default(),
        });
    }
    let mut fonts = super::xls_fonts::Writer::new(&Document::new(Kind::Spreadsheet)).unwrap();
    let base = fonts.note_font(&cell.style, 0).unwrap();
    let runs = encode_rich_text(&cell, &mut fonts).unwrap();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0][0], 1);
    assert_ne!(runs[0][1], base);
    assert_eq!(runs[1], [5, base]);
}

#[test]
fn rich_text_font_ranges_use_utf16_offsets() {
    let mut fonts = super::xls_fonts::Fonts::default();
    let mut font = vec![0; 16];
    font[..2].copy_from_slice(&280u16.to_le_bytes());
    font[6..8].copy_from_slice(&700u16.to_le_bytes());
    font[14] = 4;
    font.extend_from_slice(b"Ruby");
    fonts.global(0x0031, &font).unwrap();
    let runs = rich_text_runs("🦀東京", &[2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 255, 255], &fonts).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(&"🦀東京"[runs[0].range.clone()], "東京");
    assert_eq!(runs[0].font.as_deref(), Some("Ruby"));
    assert_eq!(runs[0].size, Some(14.));
    assert_eq!(runs[0].bold, Some(true));
    assert!(rich_text_runs("🦀東京", &[1, 0, 0, 0], &fonts).is_err());
}

#[test]
fn long_xls_shared_string_keeps_font_runs_and_ruby_across_continue_records() {
    use crate::{
        formats,
        model::{CellTextRun, Content, Document, Kind},
    };

    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(1, 1);
    let text = format!("{}🦀東京", "ab".repeat(2100));
    cell.input = text.clone();
    cell.original_input = Some(text.clone());
    cell.rich_text_runs = (0..4200)
        .step_by(2)
        .map(|start| CellTextRun {
            range: start..start + 1,
            font: None,
            text_language: None,
            font_charset: None,
            size: None,
            color: None,
            bold: Some(true),
            italic: None,
            strike: None,
            underline: None,
            script: Default::default(),
        })
        .collect();
    cell.phonetic_text = Some("とうきょう".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 4202,
        end: 4204,
        text: "とうきょう".into(),
    }];
    cell.show_phonetic = true;
    let mut unformatted = cell.clone();
    unformatted.rich_text_runs.clear();
    *sheets[0].ensure_cell(1, 2) = unformatted;
    let path = std::env::temp_dir().join(format!("wxele-long-rich-sst-{}.xls", std::process::id()));
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path);
    std::fs::remove_file(path).unwrap();
    let reopened = reopened.unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let a = sheets[0].cell(1, 1).unwrap();
    let b = sheets[0].cell(1, 2).unwrap();
    for cell in [a, b] {
        assert_eq!(cell.input, text);
        assert_eq!(cell.phonetic_text.as_deref(), Some("とうきょう"));
        assert_eq!(cell.phonetic_runs[0].start, 4202);
        assert_eq!(cell.phonetic_runs[0].end, 4204);
        assert!(cell.show_phonetic);
    }
    assert_eq!(a.rich_text_runs.len(), 4200);
    for (offset, run) in a.rich_text_runs.iter().enumerate() {
        assert_eq!(run.range.start, offset);
        assert_eq!(run.bold, Some(offset % 2 == 0));
    }
    assert_eq!(
        &text[a.rich_text_runs.last().unwrap().range.clone()],
        "b🦀東京"
    );
    assert!(b.rich_text_runs.is_empty());
}

#[test]
fn multiline_xls_cell_prints_ruby_with_the_formatted_parent_text() {
    use crate::{
        formats,
        layout::{Draw, TextEngine, pages},
        model::{CellTextRun, Content, Document, Kind},
    };
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.widths.insert(1, 180.);
    sheet.heights.insert(1, 90.);
    let cell = sheet.ensure_cell(1, 1);
    let text = "先頭\n🦀東京";
    cell.input = text.into();
    cell.original_input = Some(text.into());
    cell.style.wrap = true;
    cell.style.size = 20.;
    cell.rich_text_runs.push(CellTextRun {
        range: text.find("東京").unwrap()..text.len(),
        font: None,
        text_language: None,
        font_charset: None,
        size: None,
        color: Some([130, 35, 65]),
        bold: Some(true),
        italic: None,
        strike: None,
        underline: None,
        script: Default::default(),
    });
    cell.phonetic_text = Some("とうきょう".into());
    cell.phonetic_runs.push(PhoneticRun {
        start: 5,
        end: 7,
        text: "とうきょう".into(),
    });
    cell.show_phonetic = true;
    let path = std::env::temp_dir().join(format!(
        "wxele-multiline-rich-sst-{}.xls",
        std::process::id()
    ));
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path);
    std::fs::remove_file(path).unwrap();
    let print = pages(&reopened.unwrap(), &mut TextEngine::default()).unwrap();
    assert_eq!(print.len(), 1);
    let glyph = |text| {
        print[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    let (first_line, reading, parent) = (glyph("先"), glyph("と"), glyph("東"));
    assert!(first_line.y < parent.y);
    assert!(reading.y < parent.y);
    assert!(reading.x >= parent.x - parent.advance);
    assert_eq!(parent.weight, cosmic_text::Weight::BOLD);
    assert_eq!(parent.color, [130, 35, 65]);
}

#[test]
fn preserves_whole_cell_script_and_prints_it_after_format_conversion() {
    use crate::{
        formats,
        layout::{Draw, TextEngine, pages},
        model::{Content, Document, Kind},
    };
    use CellTextScript::{Baseline, Subscript, Superscript};

    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let scripts = [Baseline, Superscript, Subscript];
    sheets[0].heights.insert(1, 50.);
    for (index, (value, script)) in ["H", "2", "3"].into_iter().zip(scripts).enumerate() {
        let cell = sheets[0].ensure_cell(1, index as u32 + 1);
        cell.input = value.into();
        cell.style.size = 20.;
        cell.style.cell_script = script;
    }
    doc.recalculate();
    let id = crate::model::new_chart_id();
    for extension in ["xls", "xlsx", "xls"] {
        let path = std::env::temp_dir().join(format!("wxele-whole-cell-script-{id}.{extension}"));
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        for (index, script) in scripts.into_iter().enumerate() {
            let cell = sheets[0].cell(1, index as u32 + 1).unwrap();
            assert_eq!(cell.style.cell_script, script, "{extension}");
            assert!(cell.rich_text_runs.is_empty());
        }
        let print = pages(&doc, &mut TextEngine::default()).unwrap();
        let glyph = |value| {
            print[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == value => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        let (base, raised, lowered) = (glyph("H"), glyph("2"), glyph("3"));
        assert!(raised.y < base.y && base.y < lowered.y, "{extension}");
        assert!(
            raised.size < base.size && lowered.size < base.size,
            "{extension}"
        );
    }
}

#[test]
fn rich_cell_runs_inherit_the_cell_script_unless_they_override_it() {
    use crate::{
        formats,
        layout::{Draw, TextEngine, pages},
        model::{CellTextRun, Content, Document, Kind},
    };
    use CellTextScript::{Baseline, Subscript, Superscript};

    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].heights.insert(1, 50.);
    sheets[0].widths.insert(1, 130.);
    let cell = sheets[0].ensure_cell(1, 1);
    cell.input = "H2O3".into();
    cell.original_input = Some(cell.input.clone());
    cell.style.size = 20.;
    cell.style.cell_script = Superscript;
    cell.rich_text_runs = vec![
        CellTextRun {
            range: 1..2,
            bold: Some(true),
            ..Default::default()
        },
        CellTextRun {
            range: 2..3,
            script: Some(Baseline),
            ..Default::default()
        },
        CellTextRun {
            range: 3..4,
            script: Some(Subscript),
            ..Default::default()
        },
    ];
    doc.recalculate();

    let id = crate::model::new_chart_id();
    for (index, extension) in ["xlsx", "xls", "xlsx"].into_iter().enumerate() {
        let path =
            std::env::temp_dir().join(format!("wxele-inherited-cell-script-{id}.{extension}"));
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let cell = sheets[0].cell(1, 1).unwrap();
        assert_eq!(cell.style.cell_script, Superscript);
        let run = |start| {
            cell.rich_text_runs
                .iter()
                .find(|run| run.range.start == start)
                .unwrap()
        };
        assert_eq!(run(1).bold, Some(true));
        assert_eq!(run(1).script, (index != 0).then_some(Superscript));
        assert_eq!(run(2).script, Some(Baseline));
        assert_eq!(run(3).script, Some(Subscript));

        let print = pages(&doc, &mut TextEngine::default()).unwrap();
        let glyph = |value| {
            print[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == value => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        let (gap, inherited, baseline, subscript) =
            (glyph("H"), glyph("2"), glyph("O"), glyph("3"));
        assert_eq!(gap.size, inherited.size, "{extension}");
        assert!(
            inherited.y < baseline.y && baseline.y < subscript.y,
            "{extension}"
        );
        assert!(
            inherited.size < baseline.size && subscript.size < baseline.size,
            "{extension}"
        );
    }
}

#[test]
fn preserves_raised_and_lowered_cell_text_between_xls_and_xlsx() {
    use crate::{
        formats,
        layout::{Draw, TextEngine, pages},
        model::{Content, Document, Kind},
    };
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.heights.insert(1, 45.);
    sheet.widths.insert(1, 120.);
    let cell = sheet.ensure_cell(1, 1);
    let text = "🦀H2O3";
    cell.input = text.into();
    cell.original_input = Some(text.into());
    cell.style.size = 20.;
    cell.rich_text_runs = [
        (text.find('2').unwrap(), CellTextScript::Superscript),
        (text.find('3').unwrap(), CellTextScript::Subscript),
    ]
    .into_iter()
    .map(|(start, script)| crate::model::CellTextRun {
        range: start..start + 1,
        font: None,
        text_language: None,
        font_charset: None,
        size: None,
        color: None,
        bold: None,
        italic: None,
        strike: None,
        underline: None,
        script: Some(script),
    })
    .collect();
    let id = crate::model::new_chart_id();
    for extension in ["xls", "xlsx", "xls"] {
        let path = std::env::temp_dir().join(format!("wxele-cell-script-{id}.{extension}"));
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let cell = sheets[0].cell(1, 1).unwrap();
        let scripts: Vec<_> = cell
            .rich_text_runs
            .iter()
            .filter_map(|run| {
                let script = run.script?;
                (script != CellTextScript::Baseline).then(|| (&text[run.range.clone()], script))
            })
            .collect();
        assert_eq!(
            scripts,
            [
                ("2", CellTextScript::Superscript),
                ("3", CellTextScript::Subscript)
            ]
        );
        let print = pages(&doc, &mut TextEngine::default()).unwrap();
        let glyph = |value| {
            print[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == value => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        let (base, raised, lowered) = (glyph("H"), glyph("2"), glyph("3"));
        assert!(raised.y < base.y && base.y < lowered.y, "{extension}");
        assert!(
            raised.size < base.size && lowered.size < base.size,
            "{extension}"
        );
    }
    for extension in ["xls", "xlsx"] {
        std::fs::remove_file(
            std::env::temp_dir().join(format!("wxele-cell-script-{id}.{extension}")),
        )
        .unwrap();
    }
}

#[test]
fn xls_shared_string_font_run_survives_conversion_to_xlsx() {
    use crate::{
        formats,
        model::{Content, Document, Kind},
    };
    use std::io::{Cursor, Read, Write};

    let path = std::env::temp_dir().join(format!("wxele-rich-sst-{}.xls", std::process::id()));
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 1).input = "🦀東京".into();
    formats::save(&mut doc, &path).unwrap();
    let mut cfb = cfb::CompoundFile::open(Cursor::new(std::fs::read(&path).unwrap())).unwrap();
    let mut workbook = Vec::new();
    cfb.open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut workbook)
        .unwrap();
    let mut pos = 0;
    let mut sheets = Vec::new();
    loop {
        let start = pos;
        let (id, data) = super::xls_print::next(&workbook, &mut pos).unwrap();
        if id == 0x0085 {
            sheets.push(start + 4);
        } else if id == 0x00fc {
            let length = data.len() as u16;
            assert_eq!(data[10], 1);
            workbook[start + 14] |= 8;
            workbook.splice(start + 15..start + 15, 1u16.to_le_bytes());
            workbook.splice(pos + 2..pos + 2, [2, 0, 0, 0]);
            workbook[start + 2..start + 4].copy_from_slice(&(length + 6).to_le_bytes());
            for at in sheets {
                let offset = u32::from_le_bytes(workbook[at..at + 4].try_into().unwrap()) + 6;
                workbook[at..at + 4].copy_from_slice(&offset.to_le_bytes());
            }
            break;
        }
    }
    cfb.open_stream("/Workbook")
        .unwrap()
        .write_all(&workbook)
        .unwrap();
    cfb.flush().unwrap();
    std::fs::write(&path, cfb.into_inner().into_inner()).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    let check = |doc: &Document| {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let cell = sheets[0].cell(1, 1).unwrap();
        let runs = cell.current_rich_text(&cell.input).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(&cell.input[runs[0].range.clone()], "東京");
        assert!(runs[0].font.is_some());
    };
    check(&reopened);
    let Content::Sheets(sheets) = &mut reopened.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 2).input = "保持".into();
    let cell = sheets[0].ensure_cell(1, 1);
    cell.rich_text_runs[0].bold = Some(true);
    cell.rich_text_runs[0].underline = Some("single".into());
    cell.rich_text_runs[0].size = Some(14.);
    cell.rich_text_edited = true;
    cell.phonetic_text = Some("とうきょう".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 2,
        end: 4,
        text: "とうきょう".into(),
    }];
    cell.show_phonetic = true;
    formats::save(&mut reopened, &path).unwrap();
    reopened = formats::open(&path).unwrap();
    check(&reopened);
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let cell = sheets[0].cell(1, 1).unwrap();
    assert_eq!(cell.rich_text_runs[0].bold, Some(true));
    assert_eq!(cell.phonetic_text.as_deref(), Some("とうきょう"));
    assert!(cell.show_phonetic);
    let xlsx = path.with_extension("xlsx");
    formats::save(&mut reopened, &xlsx).unwrap();
    let mut package = formats::Package::read(&xlsx).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut inline_package = package.clone();
    let mut inline_sheet = inline_package.get(part).unwrap();
    let inline_bold = inline_sheet
        .child_mut("sheetData")
        .unwrap()
        .child_mut("row")
        .unwrap()
        .child_mut("c")
        .unwrap()
        .child_mut("is")
        .unwrap()
        .elements_mut()
        .find_map(|run| run.child_mut("rPr"))
        .unwrap()
        .child_mut("b")
        .unwrap();
    inline_bold.set("val", "true");
    inline_bold.name = "s:b".into();
    inline_bold.set(
        "xmlns:s",
        "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
    );
    let inline_underline = inline_sheet
        .child_mut("sheetData")
        .unwrap()
        .child_mut("row")
        .unwrap()
        .child_mut("c")
        .unwrap()
        .child_mut("is")
        .unwrap()
        .elements_mut()
        .find_map(|run| run.child_mut("rPr"))
        .unwrap()
        .child_mut("u")
        .unwrap();
    inline_underline.remove_attribute("val");
    let inline_text = inline_sheet
        .child_mut("sheetData")
        .unwrap()
        .child_mut("row")
        .unwrap()
        .child_mut("c")
        .unwrap()
        .child_mut("is")
        .unwrap()
        .elements_mut()
        .find(|run| run.child("rPr").is_some())
        .unwrap()
        .child_mut("t")
        .unwrap();
    inline_text.set("xml:space", "default");
    let inline_color = inline_sheet
        .child_mut("sheetData")
        .unwrap()
        .child_mut("row")
        .unwrap()
        .child_mut("c")
        .unwrap()
        .child_mut("is")
        .unwrap()
        .elements_mut()
        .find_map(|run| run.child_mut("rPr"))
        .unwrap()
        .child_mut("color")
        .unwrap();
    inline_color.remove_attribute("rgb");
    inline_color.set("theme", "4");
    let inline_size = inline_sheet
        .child_mut("sheetData")
        .unwrap()
        .child_mut("row")
        .unwrap()
        .child_mut("c")
        .unwrap()
        .child_mut("is")
        .unwrap()
        .elements_mut()
        .find_map(|run| run.child_mut("rPr"))
        .unwrap()
        .child_mut("sz")
        .unwrap();
    inline_size.set("val", "14.0");
    inline_package.put(part, &inline_sheet);
    let mut inline_doc = super::xlsx::read(inline_package).unwrap();
    let inline_path = path.with_extension("inline.xls");
    formats::save(&mut inline_doc, &inline_path).unwrap();
    let inline_saved = formats::open(&inline_path);
    std::fs::remove_file(inline_path).unwrap();
    let inline_saved = inline_saved.unwrap();
    check(&inline_saved);
    let Content::Sheets(sheets) = &inline_saved.content else {
        unreachable!()
    };
    assert_eq!(
        sheets[0].cell(1, 1).unwrap().rich_text_runs[0].size,
        Some(14.)
    );
    assert_eq!(
        sheets[0].cell(1, 1).unwrap().rich_text_runs[0].color,
        Some([79, 129, 189])
    );
    assert_eq!(
        sheets[0].cell(1, 1).unwrap().rich_text_runs[0]
            .underline
            .as_deref(),
        Some("single")
    );

    let mut sheet = package.get(part).unwrap();
    let cell = sheet
        .child_mut("sheetData")
        .unwrap()
        .child_mut("row")
        .unwrap()
        .elements_mut()
        .find(|cell| cell.attr("r") == Some("A1"))
        .unwrap();
    let mut item = cell.child("is").unwrap().clone();
    item.name = "si".into();
    let bold = item
        .elements_mut()
        .find_map(|run| run.child_mut("rPr"))
        .unwrap()
        .child_mut("b")
        .unwrap();
    bold.remove_attribute("val");
    cell.set("t", "s");
    cell.remove("is");
    cell.push(formats::Element::value("v", "0"));
    package.put(part, &sheet);
    let mut sst = formats::Element::new("sst").with(
        "xmlns",
        "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
    );
    sst.push(item);
    package.put("xl/sharedStrings.xml", &sst);
    let rels = "xl/_rels/workbook.xml.rels";
    let mut relationships = package.get(rels).unwrap();
    relationships.push(
        formats::Element::new("Relationship")
            .with("Id", "richStringExample")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings",
            )
            .with("Target", "sharedStrings.xml"),
    );
    package.put(rels, &relationships);
    let mut types = package.get("[Content_Types].xml").unwrap();
    types.push(
        formats::Element::new("Override")
            .with("PartName", "/xl/sharedStrings.xml")
            .with(
                "ContentType",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml",
            ),
    );
    package.put("[Content_Types].xml", &types);
    package.write(&xlsx).unwrap();
    let mut converted = formats::open(&xlsx).unwrap();
    check(&converted);
    formats::save(&mut converted, &path).unwrap();
    let converted_back = formats::open(&path);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(xlsx).unwrap();
    let converted_back = converted_back.unwrap();
    check(&converted_back);
    let Content::Sheets(sheets) = &converted_back.content else {
        unreachable!()
    };
    let cell = sheets[0].cell(1, 1).unwrap();
    assert_eq!(cell.rich_text_runs[0].bold, Some(true));
    assert_eq!(cell.phonetic_text.as_deref(), Some("とうきょう"));
    assert!(cell.show_phonetic);
}

#[test]
fn phonetic_storage_rebuilds_when_only_the_base_range_changes() {
    let mut cell = Cell {
        input: "東京東京".into(),
        original_input: Some("東京東京".into()),
        phonetic_text: Some("とうきょう".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 2,
            text: "とうきょう".into(),
        }],
        phonetic_type: Some(PhoneticType::Hiragana),
        phonetic_alignment: Some(PhoneticAlignment::Left),
        ..Cell::default()
    };
    let mut strings = Strings::default();
    strings.intern(&cell, 0, Vec::new()).unwrap();
    cell.xls_phonetic_extension = Some(strings.values[0].1.1.clone().into());
    cell.phonetic_runs[0].start = 2;
    cell.phonetic_runs[0].end = 4;
    let index = strings.intern(&cell, 0, Vec::new()).unwrap();
    let stored = &strings.values[index as usize].1.1;
    assert_eq!(phonetic_runs(stored).unwrap(), cell.phonetic_runs);
    assert_eq!(phonetic_type(stored), Some(PhoneticType::Hiragana));
    assert_eq!(phonetic_alignment(stored), Some(PhoneticAlignment::Left));
}
#[test]
fn malformed_biff_phonetic_span_does_not_hide_other_readings() {
    let cell = Cell {
        input: "🦀山".into(),
        original_input: Some("🦀山".into()),
        phonetic_text: Some("かにやま".into()),
        phonetic_runs: vec![
            PhoneticRun {
                start: 0,
                end: 2,
                text: "かに".into(),
            },
            PhoneticRun {
                start: 2,
                end: 3,
                text: "やま".into(),
            },
        ],
        ..Default::default()
    };
    let mut strings = Strings::default();
    let index = strings.intern(&cell, 0, Vec::new()).unwrap();
    let first_record = 14 + "かにやま".encode_utf16().count() * 2;
    for (offset, value) in [(0, 999_u16), (4, 1)] {
        let mut raw = strings.values[index as usize].1.1.clone();
        let field = first_record + offset;
        raw[field..field + 2].copy_from_slice(&value.to_le_bytes());
        let (reading, runs) = phonetic_content(&raw, &cell.input).unwrap();
        assert_eq!(reading, "やま");
        assert_eq!(runs, cell.phonetic_runs[1..]);
    }
    let mut raw = strings.values[index as usize].1.1.clone();
    raw[14..16].copy_from_slice(&0xd800_u16.to_le_bytes());
    assert!(phonetic_text(&raw).is_none());
    let (reading, runs) = phonetic_content(&raw, &cell.input).unwrap();
    assert_eq!(reading, "やま");
    assert_eq!(runs, cell.phonetic_runs[1..]);
}

#[test]
fn recovered_biff_phonetics_print_and_convert_to_xlsx() {
    use crate::layout::{self, Draw, TextEngine};
    use crate::model::{Content, Document, Kind};
    use std::io::{Cursor, Read, Write};

    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].widths.insert(1, 120.);
    sheets[0].heights.insert(1, 32.);
    let cell = sheets[0].ensure_cell(1, 1);
    cell.input = "🦀山".into();
    cell.original_input = Some(cell.input.clone());
    cell.show_phonetic = true;
    cell.phonetic_text = Some("かにやま".into());
    cell.phonetic_runs = vec![
        PhoneticRun {
            start: 0,
            end: 2,
            text: "かに".into(),
        },
        PhoneticRun {
            start: 2,
            end: 3,
            text: "やま".into(),
        },
    ];
    let path = std::env::temp_dir().join(format!(
        "wxele-biff-ruby-recovery-{}.xls",
        std::process::id()
    ));
    let reopened = (|| -> Result<Document> {
        let io_error = |error: std::io::Error| error.to_string();
        super::legacy::write_xls(&mut doc, &path)?;
        let mut cfb = cfb::CompoundFile::open(Cursor::new(std::fs::read(&path).map_err(io_error)?))
            .map_err(io_error)?;
        let mut bytes = Vec::new();
        cfb.open_stream("/Workbook")
            .and_then(|mut stream| stream.read_to_end(&mut bytes))
            .map_err(io_error)?;
        let reading: Vec<_> = "かにやま"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let at = bytes
            .windows(reading.len())
            .position(|part| part == reading)
            .ok_or("テスト用の読み仮名がありません")?;
        bytes[at..at + 2].copy_from_slice(&0xd800_u16.to_le_bytes());
        cfb.open_stream("/Workbook")
            .and_then(|mut stream| stream.write_all(&bytes))
            .map_err(io_error)?;
        cfb.flush().map_err(io_error)?;
        std::fs::write(&path, cfb.into_inner().into_inner()).map_err(io_error)?;
        super::open(&path)
    })();
    let _ = std::fs::remove_file(path);
    let reopened = reopened.unwrap();
    let converted = super::xlsx::read(super::xlsx::write(&reopened).unwrap()).unwrap();
    for mut doc in [reopened, converted] {
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let cell = sheets[0].cell(1, 1).unwrap();
        assert_eq!(cell.input, "🦀山");
        assert_eq!(cell.phonetic_text.as_deref(), Some("やま"));
        assert_eq!(cell.phonetic_runs[0].start, 2);
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let glyphs: String = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(glyphs.contains("やま"));
        assert!(!glyphs.contains('に'));
    }
}

#[test]
fn print_keeps_phonetic_font_and_alignment_after_xls_and_xlsx_saves() {
    use crate::layout::{self, Draw, TextEngine};
    use crate::model::{CellTextRun, Content, Document, Kind, Style};

    let mut book = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut book.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.widths.insert(1, 180.);
    let reading_color = [128, 0, 0];
    for (row, alignment) in [(1, PhoneticAlignment::Left), (2, PhoneticAlignment::Center)] {
        sheet.heights.insert(row, 60.);
        let cell = sheet.ensure_cell(row, 1);
        cell.input = "日本橋".into();
        cell.original_input = Some(cell.input.clone());
        cell.show_phonetic = true;
        cell.phonetic_text = Some("に".into());
        cell.phonetic_runs = vec![PhoneticRun {
            start: 0,
            end: 3,
            text: "に".into(),
        }];
        cell.phonetic_alignment = Some(alignment);
        cell.style.size = 20.;
        cell.phonetic_font = Some(Style {
            size: 8.,
            color: reading_color,
            ..Style::default()
        });
    }
    let base_color = [142, 35, 70];
    let default_reading_color = [35, 75, 152];
    sheet.heights.insert(3, 60.);
    let cell = sheet.ensure_cell(3, 1);
    cell.input = "🦀山".into();
    cell.original_input = Some(cell.input.clone());
    cell.style.size = 20.;
    cell.style.color = default_reading_color;
    cell.rich_text_runs.push(CellTextRun {
        range: 0.."🦀".len(),
        size: Some(6.),
        ..Default::default()
    });
    cell.rich_text_runs.push(CellTextRun {
        range: "🦀".len().."🦀山".len(),
        color: Some(base_color),
        size: Some(12.),
        font: Some("Noto Sans CJK JP".into()),
        font_charset: Some(128),
        ..Default::default()
    });
    cell.rich_text_edited = true;
    cell.phonetic_text = Some("やま".into());
    cell.phonetic_runs.push(PhoneticRun {
        start: 2,
        end: 3,
        text: "やま".into(),
    });
    cell.show_phonetic = true;
    cell.phonetic_edited = true;
    let path = std::env::temp_dir().join(format!("wxele-printed-ruby-{}.xls", std::process::id()));
    let mut xlsx = super::xlsx::read(super::xlsx::write(&book).unwrap()).unwrap();
    let modern = xlsx.clone();
    super::legacy::write_xls(&mut book.clone(), &path).unwrap();
    let direct_xls = super::open(&path).unwrap();
    super::legacy::write_xls(&mut xlsx, &path).unwrap();
    let reopened = super::open(&path);
    std::fs::remove_file(path).unwrap();
    let xls = reopened.unwrap();
    let converted = super::xlsx::read(super::xlsx::write(&xls).unwrap()).unwrap();
    for saved in [&modern, &direct_xls, &xls, &converted] {
        let Content::Sheets(sheets) = &saved.content else {
            unreachable!()
        };
        let font = sheets[0]
            .cell(3, 1)
            .unwrap()
            .phonetic_font
            .as_ref()
            .unwrap();
        assert_eq!(font.font, "Noto Sans CJK JP");
        assert_eq!(font.text_language.as_deref(), Some("ja-JP"));
    }
    let mut engine = TextEngine::default();
    for mut saved in [book, modern, direct_xls, xls, converted] {
        saved.recalculate();
        let pages = layout::pages(&saved, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
        let glyphs = |text| {
            pages[0].draws.iter().filter_map(move |draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                _ => None,
            })
        };
        let readings: Vec<_> = glyphs("に").collect();
        let bases: Vec<_> = glyphs("日").collect();
        assert_eq!(readings.len(), 2);
        assert_eq!(bases.len(), 2);
        for (reading, base) in readings.iter().zip(&bases) {
            assert!(reading.y < base.y);
            assert!((reading.size / base.size - 0.4).abs() < 0.01);
            assert_eq!(reading.color, reading_color);
        }
        let base = glyphs("山").next().unwrap();
        let reading = glyphs("や").next().unwrap();
        assert_eq!(base.color, base_color);
        assert_eq!(reading.color, default_reading_color);
        assert!((reading.size - crate::model::default_ruby_size(12.)).abs() < 0.03);
        assert!(reading.y < base.y);
        let left_offset = readings[0].x - bases[0].x;
        let center_offset = readings[1].x - bases[1].x;
        assert!(center_offset > left_offset + 5.);
    }
}

#[test]
fn partially_edited_phonetics_survive_biff_roundtrip() {
    use crate::layout::{self, Draw, TextEngine};
    use crate::model::{Content, Document, Kind};
    use std::io::Read;

    let path = std::env::temp_dir().join(format!("wxele-biff-ruby-{}.xls", std::process::id()));
    let roundtrip = || -> Result<Document> {
        let mut document = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut document.content else {
            unreachable!()
        };
        sheets[0].widths.insert(1, 120.);
        sheets[0].heights.insert(1, 32.);
        let cell = sheets[0].ensure_cell(1, 1);
        cell.input = "🦀中川".into();
        cell.style.size = 16.;
        cell.original_input = Some(cell.input.clone());
        cell.phonetic_text = Some("かにちゅうかわ".into());
        cell.phonetic_runs = [(0, 2, "かに"), (2, 3, "ちゅう"), (3, 4, "かわ")]
            .into_iter()
            .map(|(start, end, text)| PhoneticRun {
                start,
                end,
                text: text.into(),
            })
            .collect();
        cell.show_phonetic = true;
        let mut hidden_reading = cell.clone();
        hidden_reading.show_phonetic = false;
        *sheets[0].ensure_cell(2, 1) = hidden_reading;
        let xlsx = super::xlsx::read(super::xlsx::write(&document)?)?;
        let Content::Sheets(sheets) = &xlsx.content else {
            unreachable!()
        };
        let xlsx_cell = &sheets[0].cells["A1"];
        assert_eq!(xlsx_cell.phonetic_font.as_ref().unwrap().size, 6.7);
        assert_eq!(xlsx_cell.scaled_phonetic_size(16.), 6.7);
        super::legacy::write_xls(&mut document, &path)?;
        let mut document = super::open(&path)?;
        let Content::Sheets(sheets) = &mut document.content else {
            unreachable!()
        };
        sheets[0]
            .ensure_cell(1, 1)
            .set_user_input("🦀日本川".into());
        super::legacy::write_xls(&mut document, &path)?;
        let mut workbook = Vec::new();
        cfb::open(&path)
            .unwrap()
            .open_stream("/Workbook")
            .unwrap()
            .read_to_end(&mut workbook)
            .unwrap();
        let mut row_flags = Vec::new();
        let mut records = workbook.as_slice();
        while let [id_lo, id_hi, len_lo, len_hi, payload @ ..] = records {
            let len = usize::from(u16::from_le_bytes([*len_lo, *len_hi]));
            let (data, rest) = payload.split_at(len);
            if u16::from_le_bytes([*id_lo, *id_hi]) == 0x0208 {
                row_flags.push((data[0], data[15] & 0x40 != 0));
            }
            records = rest;
        }
        assert_eq!(row_flags, [(0, true), (1, false)]);
        super::open(&path)
    };
    let reopened = roundtrip();
    let _ = std::fs::remove_file(&path);
    let reopened = reopened.unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let cell = &sheets[0].cells["A1"];
    assert_eq!(cell.input, "🦀日本川");
    assert_eq!(cell.phonetic_text.as_deref(), Some("かにかわ"));
    assert_eq!(
        cell.phonetic_runs
            .iter()
            .map(|run| (run.start, run.end, run.text.as_str()))
            .collect::<Vec<_>>(),
        [(0, 2, "かに"), (4, 5, "かわ")]
    );
    assert!(cell.show_phonetic);
    let saved_size = cell.phonetic_font.as_ref().unwrap().size;
    assert_eq!(saved_size, 6.7);
    assert_eq!(saved_size, cell.default_phonetic_font().size);

    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    let glyph = |text| {
        pages[0].draws.iter().find_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
            _ => None,
        })
    };
    let river = glyph("川").unwrap();
    let reading_end = glyph("わ").unwrap();
    assert!(reading_end.y < river.y);
    assert!((reading_end.size - saved_size * river.size / cell.style.size).abs() < 0.03);
    assert!((reading_end.x - river.x).abs() < cell.style.size);
    assert!(glyph("ち").is_none());
}

impl Strings {
    pub(super) fn intern(&mut self, cell: &Cell, font_id: u16, runs: Vec<[u16; 2]>) -> Result<u32> {
        if self.references == i32::MAX as u32 {
            return Err("xls 文字列参照が多すぎます".into());
        }
        self.references += 1;
        let text = cell.input.strip_prefix('\'').unwrap_or(&cell.input);
        let units: Vec<_> = text.encode_utf16().collect();
        if units.len() > 32767 {
            return Err("xls セル文字列はUTF-16で32767文字以内です".into());
        }
        let mut extension = Vec::new();
        if cell.original_input.as_deref() == Some(cell.input.as_str())
            && let Some(reading) = &cell.phonetic_text
        {
            if let Some(raw) = &cell.xls_phonetic_extension
                && phonetic_text(raw).as_ref() == Some(reading)
                && phonetic_runs(raw).as_deref() == Some(cell.phonetic_runs.as_slice())
            {
                extension.extend_from_slice(raw);
                extension[4..6].copy_from_slice(&font_id.to_le_bytes());
                if let Some(kind) = cell.phonetic_type {
                    extension[6] = (extension[6] & !3) | type_bits(kind) as u8;
                }
                if let Some(alignment) = cell.phonetic_alignment {
                    extension[6] =
                        (extension[6] & !0x0c) | ((alignment_bits(alignment) as u8) << 2);
                }
            } else {
                let runs = cell.phonetic_runs_for(text, reading);
                let reading: Vec<_> = reading.encode_utf16().collect();
                let size = 10 + reading.len() * 2 + runs.len() * 6;
                if size > usize::from(u16::MAX) {
                    return Err("xls に保存できるふりがなの長さを超えています".into());
                }
                let count = reading.len() as u16;
                // Phs type 3 allows arbitrary Unicode characters in the reading.
                let alignment = cell.phonetic_alignment.unwrap_or(PhoneticAlignment::Center);
                let flags = cell.phonetic_type.map_or(3, type_bits) | (alignment_bits(alignment) << 2);
                for field in [
                    1,
                    size as u16,
                    font_id,
                    flags,
                    runs.len() as u16,
                    count,
                    count,
                ] {
                    extension.extend(field.to_le_bytes());
                }
                for unit in reading {
                    extension.extend(unit.to_le_bytes());
                }
                let mut reading_start = 0;
                for run in runs {
                    for field in [reading_start, run.start, run.end - run.start] {
                        extension.extend((field as u16).to_le_bytes());
                    }
                    reading_start += run.text.encode_utf16().count();
                }
            }
        }
        let variants = self.indices.entry(text.to_owned()).or_default();
        let formatting = (runs, extension);
        if let Some(index) = variants.get(&formatting) {
            return Ok(*index);
        }
        let index = self.values.len() as u32;
        variants.insert(formatting.clone(), index);
        self.values.push((units, formatting));
        Ok(index)
    }
    pub(super) fn write(&self, out: &mut Vec<u8>) {
        fn flush(out: &mut Vec<u8>, id: &mut u16, payload: &mut Vec<u8>) {
            out.extend(id.to_le_bytes());
            out.extend((payload.len() as u16).to_le_bytes());
            out.append(payload);
            *id = 0x003c;
        }
        let mut id = 0x00fc;
        let mut payload = self.references.to_le_bytes().to_vec();
        payload.extend((self.values.len() as u32).to_le_bytes());
        for (units, (runs, extension)) in &self.values {
            // String headers are indivisible. At a string boundary Continue starts
            // with the next header, without a character-encoding byte.
            let header_len =
                3 + 2 * usize::from(!runs.is_empty()) + 4 * usize::from(!extension.is_empty());
            if RECORD_LIMIT - payload.len() < header_len {
                flush(out, &mut id, &mut payload);
            }
            payload.extend((units.len() as u16).to_le_bytes());
            payload.push(
                1 | (u8::from(!extension.is_empty()) << 2) | (u8::from(!runs.is_empty()) << 3),
            );
            if !runs.is_empty() {
                payload.extend((runs.len() as u16).to_le_bytes());
            }
            if !extension.is_empty() {
                payload.extend((extension.len() as u32).to_le_bytes());
            }
            let mut at = 0;
            while at < units.len() {
                let pair = (0xd800..=0xdbff).contains(&units[at]);
                let count = if pair { 2 } else { 1 };
                if RECORD_LIMIT - payload.len() < count * 2 {
                    flush(out, &mut id, &mut payload);
                    // Continued character data must repeat fHighByte.
                    payload.push(1);
                }
                for unit in &units[at..at + count] {
                    payload.extend(unit.to_le_bytes());
                }
                at += count;
            }
            for [start, font] in runs {
                if RECORD_LIMIT - payload.len() < 4 {
                    flush(out, &mut id, &mut payload);
                }
                payload.extend(start.to_le_bytes());
                payload.extend(font.to_le_bytes());
            }
            if !extension.is_empty() {
                let text_end = 14 + usize::from(word(extension, 10).unwrap()) * 2;
                let pieces = std::iter::once(&extension[..14])
                    .chain(extension[14..text_end].chunks_exact(2))
                    .chain(extension[text_end..].chunks_exact(6));
                for piece in pieces {
                    if RECORD_LIMIT - payload.len() < piece.len() {
                        flush(out, &mut id, &mut payload);
                    }
                    payload.extend_from_slice(piece);
                }
            }
        }
        flush(out, &mut id, &mut payload);
    }
}

fn alignment_bits(alignment: PhoneticAlignment) -> u16 {
    match alignment {
        PhoneticAlignment::NoControl => 0,
        PhoneticAlignment::Left => 1,
        PhoneticAlignment::Center => 2,
        PhoneticAlignment::Distributed => 3,
    }
}

fn type_bits(kind: PhoneticType) -> u16 {
    match kind {
        PhoneticType::HalfWidthKatakana => 0,
        PhoneticType::FullWidthKatakana => 1,
        PhoneticType::Hiragana => 2,
        PhoneticType::NoConversion => 3,
    }
}

pub(super) fn phonetic_type(extension: &[u8]) -> Option<PhoneticType> {
    word(extension, 6).map(phonetic_type_from_flags)
}

pub(super) fn phonetic_type_from_flags(flags: u16) -> PhoneticType {
    match flags & 3 {
        0 => PhoneticType::HalfWidthKatakana,
        1 => PhoneticType::FullWidthKatakana,
        2 => PhoneticType::Hiragana,
        _ => PhoneticType::NoConversion,
    }
}

pub(super) fn phonetic_alignment(extension: &[u8]) -> Option<PhoneticAlignment> {
    word(extension, 6).map(phonetic_alignment_from_flags)
}

pub(super) fn phonetic_alignment_from_flags(flags: u16) -> PhoneticAlignment {
    match (flags >> 2) & 3 {
        0 => PhoneticAlignment::NoControl,
        1 => PhoneticAlignment::Left,
        2 => PhoneticAlignment::Center,
        _ => PhoneticAlignment::Distributed,
    }
}

impl crate::model::SheetPhoneticDefaults {
    pub(crate) fn from_settings(
        font: Option<crate::model::Style>,
        kind: PhoneticType,
        alignment: PhoneticAlignment,
    ) -> Self {
        Self {
            font,
            flags: type_bits(kind) | (alignment_bits(alignment) << 2),
        }
    }

    pub(crate) fn apply_to_new_reading(&self, cell: &mut Cell) {
        cell.phonetic_font.clone_from(&self.font);
        cell.phonetic_type = Some(phonetic_type_from_flags(self.flags));
        cell.phonetic_alignment = Some(phonetic_alignment_from_flags(self.flags));
    }
}

pub(super) fn phonetic_font_index(extension: &[u8]) -> Option<u16> {
    word(extension, 4)
}

fn word(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn phonetic_data(extension: &[u8]) -> Option<(Vec<u16>, &[u8])> {
    let runs = usize::from(word(extension, 8)?);
    let count = usize::from(word(extension, 10)?);
    let end = 14 + count * 2;
    if word(extension, 0)? != 1
        || count == 0
        || count > 32767
        || runs > 32767
        || usize::from(word(extension, 2)?) + 4 != extension.len()
        || usize::from(word(extension, 12)?) != count
        || end + runs * 6 != extension.len()
    {
        return None;
    }
    let units = extension[14..end]
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
    Some((units.collect(), &extension[end..]))
}

fn phonetic_text(extension: &[u8]) -> Option<String> {
    let (units, _) = phonetic_data(extension)?;
    String::from_utf16(&units).ok()
}

fn phonetic_runs(extension: &[u8]) -> Option<Vec<PhoneticRun>> {
    let (units, records) = phonetic_data(extension)?;
    phonetic_records(&units, records).into_iter().collect()
}

#[test]
fn implicit_biff_phonetics_fit_rows_and_print_through_xlsx_conversion() {
    use crate::layout::{self, Draw, TextEngine};
    use crate::model::{Content, Document, Kind};

    let mut doc = Document::new(Kind::Spreadsheet);
    let base = "👩‍💻か\u{3099}山";
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    let initial_height = 10.;
    let ink = [21, 84, 136];
    sheet.widths.insert(1, 100.);
    for (row, visible) in [(1, true), (2, false)] {
        sheet.heights.insert(row, initial_height);
        sheet.automatic_row_heights.insert(row, initial_height);
        let cell = sheet.ensure_cell(row, 1);
        cell.input = base.into();
        cell.original_input = Some(base.into());
        cell.phonetic_text = Some("がやま".into());
        cell.show_phonetic = visible;
        cell.phonetic_alignment = Some(PhoneticAlignment::Distributed);
        cell.phonetic_type = Some(PhoneticType::NoConversion);
        cell.phonetic_font = Some(crate::model::Style {
            size: 6.5,
            color: ink,
            ..cell.default_phonetic_font()
        });
    }

    let path = std::env::temp_dir().join(format!(
        "wxele-implicit-ruby-{}.xls",
        crate::model::new_chart_id()
    ));
    super::legacy::write_xls(&mut doc, &path).unwrap();
    let original = super::open(&path).unwrap();
    let modern_path = path.with_extension("xlsx");
    super::save(&mut original.clone(), &modern_path).unwrap();
    let modern = super::open(&modern_path);
    std::fs::remove_file(modern_path).unwrap();
    let mut modern = modern.unwrap();
    super::legacy::write_xls(&mut modern, &path).unwrap();
    let reopened = super::open(&path);
    std::fs::remove_file(path).unwrap();
    let reopened = reopened.unwrap();
    let mut engine = TextEngine::default();
    for (book, implicit, stage) in [
        (&original, true, "original XLS"),
        (&modern, false, "converted XLSX"),
        (&reopened, false, "converted-back XLS"),
    ] {
        let Content::Sheets(sheets) = &book.content else {
            unreachable!()
        };
        let sheet = &sheets[0];
        assert!(sheet.row_height(1) > initial_height);
        assert_eq!(sheet.automatic_row_heights[&1], sheet.row_height(1));
        assert_eq!(sheet.row_height(2), initial_height);
        for (row, visible) in [(1, true), (2, false)] {
            let cell = sheet.cell(row, 1).unwrap();
            assert_eq!(cell.input, base);
            assert_eq!(cell.shows_current_phonetic(), visible);
            assert_eq!(cell.phonetic_text.as_deref(), Some("がやま"));
            assert_eq!(cell.phonetic_runs.is_empty(), implicit);
            assert_eq!(
                cell.effective_phonetic_runs(base)[0].end,
                base.encode_utf16().count()
            );
            assert_eq!(cell.phonetic_alignment, Some(PhoneticAlignment::Distributed));
            assert_eq!(cell.phonetic_type, Some(PhoneticType::NoConversion));
            let font = cell.phonetic_font.as_ref().unwrap();
            assert_eq!(font.size, 6.5);
            assert_eq!(font.color, ink);
        }
        let pages = layout::pages(book, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
        let reading: String = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.color == ink => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(reading, "がやま", "{stage}");
        let (_, _, pixels) = engine.raster(&pages[0], 3.);
        assert!(pixels.chunks_exact(4).any(|pixel| {
            pixel[..3]
                .iter()
                .zip(ink)
                .all(|(&actual, expected)| actual.abs_diff(expected) <= 15)
        }));
    }
}

fn phonetic_records(units: &[u16], records: &[u8]) -> Vec<Option<PhoneticRun>> {
    let mut runs = Vec::new();
    let mut records = records.chunks_exact(6).peekable();
    while let Some(record) = records.next() {
        let run = (|| {
            let start = usize::from(word(record, 2)?);
            let end = start + usize::from(word(record, 4)?);
            let reading_start = usize::from(word(record, 0)?);
            let reading_end = match records.peek() {
                Some(next) => usize::from(word(next, 0)?),
                None => units.len(),
            };
            let text = String::from_utf16(units.get(reading_start..reading_end)?).ok()?;
            Some(PhoneticRun { start, end, text })
        })();
        runs.push(run);
    }
    runs
}

pub(super) fn phonetic_content(extension: &[u8], base: &str) -> Option<(String, Vec<PhoneticRun>)> {
    let (units, records) = phonetic_data(extension)?;
    if records.is_empty() {
        return Some((String::from_utf16(&units).ok()?, Vec::new()));
    }
    let mut runs = phonetic_records(&units, records)
        .into_iter()
        .flatten()
        .collect();
    crate::model::retain_valid_phonetic_runs(base, &mut runs);
    let reading = runs.iter().map(|run| run.text.as_str()).collect();
    (!runs.is_empty()).then_some((reading, runs))
}

/// A cached FORMULA string is not in the SST; STRING uses the same character
/// continuation convention, with a 16-bit length instead of a short count.
pub(super) fn formula_result(text: &str, out: &mut Vec<u8>) -> Result<()> {
    let units = text.encode_utf16().collect::<Vec<_>>();
    if units.len() > 32767 {
        return Err("xls 数式の文字列結果はUTF-16で32767文字以内です".into());
    }
    let mut id = 0x0207;
    let mut payload = (units.len() as u16).to_le_bytes().to_vec();
    payload.push(1);
    let mut at = 0;
    while at < units.len() {
        let count = if (0xd800..=0xdbff).contains(&units[at]) {
            2
        } else {
            1
        };
        if RECORD_LIMIT - payload.len() < count * 2 {
            super::legacy::record(id, &payload, out);
            id = 0x003c;
            payload = vec![1];
        }
        for u in &units[at..at + count] {
            payload.extend(u.to_le_bytes());
        }
        at += count;
    }
    super::legacy::record(id, &payload, out);
    Ok(())
}
