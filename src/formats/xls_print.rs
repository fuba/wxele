//! BIFF8 print records. No printer driver data or foreign processing engine is used.
pub(crate) mod header_pictures;
use crate::{Result, model::*};

const PLS: u16 = 0x004d;
const HF_PICTURE: u16 = 0x0866;
const PHONETIC_INFO: u16 = 0x00ef;
const SHEET_EXT: u16 = 0x0862;
const MAX_PLS_RECORD_BYTES: usize = 256 * 1024;

pub(super) fn word(b: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        b.get(at..at + 2)
            .ok_or("xls 印刷レコードが短すぎます")?
            .try_into()
            .unwrap(),
    ))
}

fn read_sheet_tab_color(data: &[u8], fonts: &super::xls_fonts::Fonts) -> Option<[u8; 3]> {
    if word(data, 0).ok()? != SHEET_EXT {
        return None;
    }
    let plain = *data.get(16)? & 0x7f;
    if !(8..=63).contains(&plain) {
        return None;
    }
    if data.len() == 40 && word(data, 12).ok()? == 40 && data[20] & 0x7f == plain {
        let kind = u32::from_le_bytes(data[24..28].try_into().ok()?);
        let color = match kind {
            1 => {
                let index = u32::from_le_bytes(data[28..32].try_into().ok()?);
                (index <= 65).then(|| fonts.color(index as usize))
            }
            2 => data[28..31].try_into().ok(),
            _ => None,
        };
        let tint = f64::from_le_bytes(data[32..40].try_into().ok()?);
        if let Some(color) = color
            && (-1.0..=1.0).contains(&tint)
        {
            return Some(super::colors::tint(color, tint));
        }
    }
    Some(fonts.color(usize::from(plain)))
}

pub(super) fn write_sheet_tab_color(sheet: &Sheet, out: &mut Vec<u8>) -> Option<usize> {
    let [r, g, b] = sheet.tab_color?;
    let data_offset = out.len() + 4;
    let mut data = [0; 40];
    data[..2].copy_from_slice(&SHEET_EXT.to_le_bytes());
    data[12..16].copy_from_slice(&40u32.to_le_bytes());
    data[20] = 0x80; // Calculate conditional formatting formulas.
    data[24..28].copy_from_slice(&2u32.to_le_bytes()); // XCLRRGB.
    data[28..32].copy_from_slice(&[r, g, b, 255]);
    super::legacy::record(SHEET_EXT, &data, out);
    Some(data_offset)
}

pub(super) fn finalize_sheet_tab_color(
    stream: &mut [u8],
    offset: usize,
    fonts: &super::xls_fonts::Writer,
) {
    // Use the finished workbook palette for the fallback index in both fields.
    let index = fonts.tab_color_index(stream[offset + 28..offset + 31].try_into().unwrap());
    stream[offset + 16] = index;
    stream[offset + 20] |= index;
}

#[test]
fn xls_plain_tab_color_uses_an_exact_palette_color_when_space_is_available() {
    use std::io::Read;
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let colors = [[24, 105, 173], [128, 0, 0]];
    sheets[0].tab_color = Some(colors[0]);
    let mut second = Sheet::new("書式");
    second.tab_color = Some(colors[1]);
    let cell = second.ensure_cell(1, 1);
    cell.input = "基準".into();
    cell.style.fill = Some([17, 34, 51]);
    sheets.push(second);

    let path = std::env::temp_dir().join(format!("wxele-plain-tab-rgb-{}.xls", new_chart_id()));
    crate::formats::save(&mut doc, &path).unwrap();
    let mut bytes = Vec::new();
    cfb::open(&path)
        .unwrap()
        .open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    std::fs::remove_file(path).unwrap();

    let mut palette = None;
    let mut tab_indices = Vec::new();
    let mut rest = bytes.as_slice();
    while rest.len() >= 4 {
        let id = word(rest, 0).unwrap();
        let size = usize::from(word(rest, 2).unwrap());
        let (data, next) = rest[4..].split_at(size);
        match id {
            0x0092 => palette = Some(&data[2..]),
            SHEET_EXT => {
                assert_eq!(data[16], data[20] & 0x7f);
                tab_indices.push(usize::from(data[16] - 8));
            }
            _ => {}
        }
        rest = next;
    }
    assert_eq!(tab_indices.len(), colors.len());
    let palette = palette.unwrap();
    for (index, color) in tab_indices.into_iter().zip(colors) {
        assert_eq!(palette[index * 4..index * 4 + 3], color);
    }
}

#[test]
fn sheet_tab_color_leaves_all_palette_slots_available_for_cells() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let tab_color = [24, 105, 173];
    sheets[0].tab_color = Some(tab_color);
    let mut second = Sheet::new("書式");
    // The default font color occupies one of the 56 custom palette slots.
    for row in 1..=55 {
        let cell = second.ensure_cell(row, 1);
        cell.input = "色".into();
        cell.style.fill = Some([row as u8, 17, 99]);
    }
    sheets.push(second);

    let path = std::env::temp_dir().join(format!("wxele-tab-palette-{}.xls", new_chart_id()));
    crate::formats::save(&mut doc, &path).unwrap();
    let doc = crate::formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].tab_color, Some(tab_color));
    for row in 1..=55 {
        let cell = sheets[1].display_cell(row, 1).unwrap();
        assert_eq!(cell.style.color, Style::default().color);
        assert_eq!(cell.style.fill, Some([row as u8, 17, 99]));
    }
}

#[test]
fn sheet_tab_rgb_survives_legacy_and_modern_workbook_saves() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].tab_color = Some([24, 105, 173]);
    sheets[0].ensure_cell(1, 1).input = "表紙".into();
    let mut second = Sheet::new("比較");
    second.tab_color = Some([255, 0, 0]);
    sheets.push(second);
    let path = std::env::temp_dir().join(format!("wxele-tab-color-{}.xls", new_chart_id()));
    let xlsx = path.with_extension("xlsx");
    crate::formats::save(&mut doc, &path).unwrap();
    for output in [&xlsx, &path] {
        let input = if output == &xlsx { &path } else { &xlsx };
        let mut doc = crate::formats::open(input).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].tab_color, Some([24, 105, 173]));
        assert_eq!(sheets[1].tab_color, Some([255, 0, 0]));
        crate::formats::save(&mut doc, output).unwrap();
    }
    let doc = crate::formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].tab_color, Some([24, 105, 173]));
    assert_eq!(sheets[1].tab_color, Some([255, 0, 0]));
    std::fs::remove_file(xlsx).unwrap();
    std::fs::remove_file(path).unwrap();
}
fn setup_copies(value: u16, sheet: &str, warnings: &mut Vec<String>) -> u16 {
    if value <= 32_767 {
        return value.max(1);
    }
    warnings.push(format!(
        "{sheet}: XLS の不正な印刷部数（{value}部）を1部として読み込みました"
    ));
    1
}

fn setup_is_landscape(flags: u16) -> bool {
    // With fNoOrient set, BIFF8 uses portrait and ignores fPortrait.
    const PORTRAIT: u16 = 0x0002;
    const NO_ORIENTATION: u16 = 0x0040;
    flags & (PORTRAIT | NO_ORIENTATION) == 0
}

fn margin(
    b: &[u8],
    at: usize,
    default: f32,
    sheet: &str,
    label: &str,
    warnings: &mut Vec<String>,
) -> f32 {
    let value = if at == 0 { Some(b) } else { b.get(at..at + 8) };
    let inches = value
        .and_then(|bytes| bytes.try_into().ok())
        .map(f64::from_le_bytes);
    let Some(v) = inches.filter(|&v| (0. ..=49.).contains(&v) && (at == 0 || v < 49.)) else {
        warnings.push(format!(
            "{sheet}: XLS の不正な印刷余白（{label}）を {default} pt として読み込みました"
        ));
        return default;
    };
    let points = (v * 72.) as f32;
    // Setup margins exclude 49 inches. Keep the nearest storable value below
    // that limit when a valid double rounds up in the layout model.
    if at != 0 {
        points.min((49.0_f32 * 72.).next_down())
    } else {
        points
    }
}

#[derive(Default)]
pub(super) struct EmbeddedChartPageSetup {
    pub(super) centering: Option<[bool; 2]>,
    pub(super) setup: Option<PrintSettings>,
    pub(super) margins: Option<PageMargins>,
    pub(super) headers: Option<PrintSettings>,
    pub(super) own_feed: bool,
    pub(super) pictures: Vec<Vec<u8>>,
}

pub(super) fn embedded_chart_page_setup(
    records: &[(u16, &[u8])],
    sheet: &Sheet,
    warnings: &mut Vec<String>,
) -> Result<EmbeddedChartPageSetup> {
    let mut setup = None;
    let mut centering = None;
    let mut printer = None;
    let mut headers = None;
    let mut pictures = Vec::new();
    let mut setup_stock = None;
    let mut setup_has_copies = false;
    let mut margins = sheet.print.page_margins();
    let mut has_margins = false;
    for (index, (kind, data)) in records
        .iter()
        .copied()
        .enumerate()
        .take_while(|(_, (id, _))| !matches!(id, 0x1001 | 0x1002))
    {
        let (value, label) = match kind {
            0x26 => (&mut margins.left, "左"),
            0x27 => (&mut margins.right, "右"),
            0x28 => (&mut margins.top, "上"),
            0x29 => (&mut margins.bottom, "下"),
            0x83 | 0x84 => {
                if let Ok(value) = word(data, 0) {
                    centering.get_or_insert([true; 2])[usize::from(kind == 0x84)] = value != 0;
                } else {
                    warnings.push(format!("{}: XLS グラフの中央配置を読み込めません", sheet.name));
                }
                continue;
            }
            0x14 | 0x15 | 0x089c => {
                read_print_header_footer(
                    kind,
                    data,
                    headers.get_or_insert_with(PrintSettings::default),
                    &sheet.name,
                    warnings,
                );
                continue;
            }
            HF_PICTURE => {
                pictures.push(data.to_vec());
                continue;
            }
            PLS => {
                if data.len() < 2 {
                    warnings.push(format!(
                        "{}: XLS グラフのプリンター設定レコードが短すぎます",
                        sheet.name
                    ));
                    continue;
                }
                printer = read_printer_segments(
                    data,
                    records[index + 1..]
                        .iter()
                        .take_while(|(kind, _)| *kind == 0x003c)
                        .map(|(_, data)| Ok(*data)),
                )?;
                continue;
            }
            0xa1 if data.len() == 34 => {
                let flags = word(data, 10)?;
                let mut print = super::charts::inherited_chart_print(sheet);
                print.black_and_white = flags & 8 != 0;
                print.draft = flags & 16 != 0;
                print.first_page_number =
                    (flags & 128 != 0).then_some(i32::from(word(data, 4)? as i16));
                setup_stock = None;
                setup_has_copies = false;
                if flags & 4 == 0 {
                    let paper = word(data, 0)?;
                    setup_stock = Some(paper);
                    if standard_stock(paper) || paper >= 256 {
                        print.paper = crate::paper::name(&paper.to_string());
                        print.custom_paper = None;
                        print.automatic_paper = false;
                    }
                    print.landscape = setup_is_landscape(flags);
                    let copies = word(data, 32)?;
                    setup_has_copies = copies != 0;
                    print.copies = setup_copies(copies, &sheet.name, warnings);
                    print.print_dpi = [word(data, 12)?, word(data, 14)?]
                        .map(|dpi| (dpi != 0).then_some(u32::from(dpi)));
                }
                margins.header =
                    margin(data, 16, margins.header, &sheet.name, "ヘッダー", warnings);
                margins.footer =
                    margin(data, 24, margins.footer, &sheet.name, "フッター", warnings);
                has_margins = true;
                setup = Some(print);
                continue;
            }
            0xa1 => {
                warnings.push(format!(
                    "{}: XLS グラフの印刷設定の長さが不正です",
                    sheet.name
                ));
                continue;
            }
            _ => continue,
        };
        *value = margin(data, 0, *value, &sheet.name, label, warnings);
        has_margins = true;
    }
    let own_feed = printer
        .as_ref()
        .is_some_and(|printer| printer.paper_source.is_some() || printer.duplex.is_some());
    if let Some(printer) = printer {
        let print = setup.get_or_insert_with(|| super::charts::inherited_chart_print(sheet));
        if own_feed {
            print.paper_source = printer.paper_source;
            print.duplex = printer.duplex;
        }
        if setup_stock.is_none() {
            print.landscape = printer.landscape.unwrap_or(print.landscape);
            for (dpi, resolved) in print.print_dpi.iter_mut().zip(printer.resolution) {
                if resolved.is_some() {
                    *dpi = resolved;
                }
            }
        }
        if !setup_has_copies && let Some(copies) = printer.copies {
            print.copies = copies.clamp(1, 32767);
        }
        let stock = printer.paper_code;
        let use_device_stock = matches!(setup_stock, None | Some(0));
        let unnamed_private_stock = setup_stock.is_some_and(|paper| paper >= 256)
            && stock.is_none();
        if let Some((_, dimensions)) = printer.paper_fields
            && (use_device_stock || stock == setup_stock || unnamed_private_stock)
        {
            if print.automatic_paper {
                print.paper = crate::paper::name(&stock.unwrap_or(0).to_string());
            }
            print.custom_paper = Some(dimensions);
            print.automatic_paper = false;
        } else if use_device_stock && let Some(stock) = stock.filter(|&stock| standard_stock(stock))
        {
            print.paper = crate::paper::name(&stock.to_string());
            print.custom_paper = None;
            print.automatic_paper = false;
        }
    }
    Ok(EmbeddedChartPageSetup {
        centering,
        setup,
        margins: has_margins.then_some(margins),
        headers,
        own_feed,
        pictures,
    })
}

#[test]
fn embedded_chart_keeps_its_explicit_private_stock() {
    let sheet = Sheet::new("印刷");
    let mut setup = [0; 34];
    setup[..2].copy_from_slice(&300u16.to_le_bytes());
    setup[10] = 2;
    setup[32] = 1;
    let [l0, l1] = 2400u16.to_le_bytes();
    let [w0, w1] = 1500u16.to_le_bytes();
    for (stock, fields, resolved) in [
        (9, 0x0002, false),
        (301, 0x000e, false),
        (300, 0x000e, true),
        (0, 0x000c, true),
    ] {
        let mode = public_printer_mode(&sheet.print, stock, fields, [l0, l1, w0, w1]);
        let record = encode_printer(&mode);
        let loaded = embedded_chart_page_setup(
            &[(PLS, &record[4..]), (0xa1, &setup)],
            &sheet,
            &mut Vec::new(),
        )
        .unwrap()
        .setup
        .unwrap();
        assert_eq!(loaded.paper, "OOXML:300");
        assert!(!loaded.automatic_paper);
        assert_eq!(
            loaded.custom_paper,
            resolved.then_some([1500. * 72. / 254., 2400. * 72. / 254.])
        );
    }
}

#[test]
fn embedded_chart_reads_split_printer_preferences() {
    let mut sheet = Sheet::new("印刷");
    sheet.print.paper = "Letter".into();
    let print = PrintSettings {
        landscape: true,
        paper_source: Some(4),
        duplex: Some(PrintDuplex::LongEdge),
        ..Default::default()
    };
    let [l0, l1] = 2400u16.to_le_bytes();
    let [w0, w1] = 1500u16.to_le_bytes();
    let record = encode_printer(&public_printer_mode(&print, 256, 0x000e, [l0, l1, w0, w1]));
    let (first, rest) = record[4..].split_at(68);
    let mut setup = [0; 34];
    setup[10] = 4;
    let mut warnings = Vec::new();
    let loaded = embedded_chart_page_setup(
        &[(PLS, first), (0x003c, rest), (0xa1, &setup)],
        &sheet,
        &mut warnings,
    )
    .unwrap();
    assert!(loaded.own_feed);
    let loaded = loaded.setup.unwrap();
    assert!(warnings.is_empty());
    assert!(loaded.landscape && !loaded.automatic_paper);
    assert_eq!(crate::paper::code(&loaded.paper), Some(256));
    let [width, height] = loaded.custom_paper.unwrap();
    assert!((width - 150. * 72. / 25.4).abs() < 0.01);
    assert!((height - 240. * 72. / 25.4).abs() < 0.01);
    assert_eq!(loaded.paper_source, Some(4));
    assert_eq!(loaded.duplex, Some(PrintDuplex::LongEdge));
    assert_eq!(sheet.print.size(), (612., 792.));

    // An explicit Setup stock can use a custom axis from the matching PLS stock.
    setup[..2].copy_from_slice(&9u16.to_le_bytes());
    setup[10] = 2;
    let record = encode_printer(&public_printer_mode(&print, 9, 0x0006, [l0, l1, 0, 0]));
    let loaded = embedded_chart_page_setup(
        &[(PLS, &record[4..]), (0xa1, &setup)],
        &sheet,
        &mut warnings,
    )
    .unwrap()
    .setup
    .unwrap();
    assert!(!loaded.landscape && !loaded.automatic_paper);
    assert_eq!(crate::paper::code(&loaded.paper), Some(9));
    assert_eq!(loaded.size(), (595.28, 2400. * 72. / 254.));

    // A link for a different stock cannot provide dimensions for the Setup stock.
    setup[..2].copy_from_slice(&1u16.to_le_bytes());
    let loaded = embedded_chart_page_setup(
        &[(PLS, &record[4..]), (0xa1, &setup)],
        &sheet,
        &mut warnings,
    )
    .unwrap()
    .setup
    .unwrap();
    assert_eq!(loaded.size(), (612., 792.));

    // A printer-specific stock is resolved by its matching PLS dimensions.
    setup[..2].copy_from_slice(&256u16.to_le_bytes());
    let custom = encode_printer(&public_printer_mode(&print, 256, 0x000e, [l0, l1, w0, w1]));
    let loaded = embedded_chart_page_setup(
        &[(PLS, &custom[4..]), (0xa1, &setup)],
        &sheet,
        &mut warnings,
    )
    .unwrap()
    .setup
    .unwrap();
    assert!(!loaded.automatic_paper);
    assert_eq!(crate::paper::code(&loaded.paper), Some(256));
    assert_eq!(loaded.size(), (width, height));

    // An unrelated PLS record leaves the chart's explicit stock unresolved.
    let loaded = embedded_chart_page_setup(
        &[(PLS, &record[4..]), (0xa1, &setup)],
        &sheet,
        &mut warnings,
    )
    .unwrap()
    .setup
    .unwrap();
    assert!(!loaded.automatic_paper);
    assert_eq!(crate::paper::code(&loaded.paper), Some(256));
    assert!(loaded.custom_paper.is_none());
}

#[test]
fn xls_setup_margin_rounding_stays_below_the_exclusive_limit() {
    let mut setup = [0; 34];
    let mut warnings = Vec::new();
    setup[16..24].copy_from_slice(&49.0_f64.next_down().to_le_bytes());
    let points = margin(&setup, 16, 36., "印刷", "ヘッダー", &mut warnings);
    assert_eq!(points, (49.0_f32 * 72.).next_down());
    assert!(warnings.is_empty());
    let mut sheet = Sheet::new("印刷");
    sheet.print.margins = Some(PageMargins {
        header: points,
        ..sheet.print.page_margins()
    });
    assert!(write(&sheet, false, &mut Vec::new()).is_ok());
    setup[16..24].copy_from_slice(&49.0_f64.to_le_bytes());
    assert_eq!(
        margin(&setup, 16, 36., "印刷", "ヘッダー", &mut warnings),
        36.
    );
    assert_eq!(
        warnings,
        ["印刷: XLS の不正な印刷余白（ヘッダー）を 36 pt として読み込みました"]
    );
    assert_eq!(
        margin(&49.0_f64.to_le_bytes(), 0, 36., "印刷", "左", &mut warnings),
        3528.
    );
}
pub(super) fn next<'a>(b: &'a [u8], pos: &mut usize) -> Result<(u16, &'a [u8])> {
    let id = word(b, *pos)?;
    let len = word(b, *pos + 2)? as usize;
    let start = pos.checked_add(4).ok_or("xls レコード位置が不正です")?;
    let end = start.checked_add(len).ok_or("xls レコード長が不正です")?;
    let data = b.get(start..end).ok_or("xls レコードが切れています")?;
    *pos = end;
    Ok((id, data))
}
fn text(b: &[u8]) -> Result<String> {
    if b.is_empty() {
        return Ok(String::new());
    }
    // Older writers also use a bare zero character count for an empty record.
    if b == [0, 0] {
        return Ok(String::new());
    }
    let (value, consumed) = header_string(b)?;
    if consumed != b.len() {
        return Err("xls ヘッダー/フッター文字列の長さが不正です".into());
    }
    Ok(value)
}

fn header_string(b: &[u8]) -> Result<(String, usize)> {
    let len = word(b, 0)? as usize;
    if len > 255 {
        return Err("xls ヘッダー/フッターはUTF-16で255文字以内です".into());
    }
    // BIFF8 readers ignore the reserved bits in XLUnicodeString.
    let flags = *b.get(2).ok_or("xls ヘッダー文字列が短すぎます")?;
    let wide = flags & 1 != 0;
    let end = 3 + len * if wide { 2 } else { 1 };
    let data = b.get(3..end).ok_or("xls ヘッダー文字列が切れています")?;
    let value = if wide {
        String::from_utf16(
            &data
                .chunks_exact(2)
                .map(|x| u16::from_le_bytes([x[0], x[1]]))
                .collect::<Vec<_>>(),
        )
        .map_err(|_| "xls ヘッダー/フッターのUnicodeが不正です")?
    } else {
        data.iter().map(|v| char::from(*v)).collect()
    };
    Ok((value, end))
}

struct PrinterSetup {
    paper_fields: Option<(usize, [f32; 2])>,
    paper_code: Option<u16>,
    landscape: Option<bool>,
    resolution: [Option<u32>; 2],
    copies: Option<u16>,
    paper_source: Option<i16>,
    duplex: Option<crate::model::PrintDuplex>,
    public_layout: (usize, usize, u32),
}

fn standard_stock(code: u16) -> bool {
    crate::paper::dimensions_for_code(u32::from(code)).is_some()
}

fn user_stock(print: &PrintSettings) -> Option<u16> {
    let code = u16::try_from(crate::paper::code(&print.paper)?).ok()?;
    (256..=i16::MAX as u16).contains(&code).then_some(code)
}

// Build a portable DEVMODEW without a device name or driver-private bytes.
pub(super) fn portable_printer_mode(print: &PrintSettings) -> Option<Vec<u8>> {
    let (stock, fields, dimensions) = if let Some(dimensions) = print.custom_paper {
        generated_paper(print, dimensions).ok()?
    } else {
        let stock = u16::try_from(crate::paper::code(&print.paper)?).ok()?;
        if !standard_stock(stock) {
            return None;
        }
        (stock, 0x0002, [0; 4])
    };
    Some(public_printer_mode(print, stock, fields, dimensions))
}

pub(super) fn portable_printer_preferences(print: &PrintSettings) -> Vec<u8> {
    public_printer_mode(print, 0, 0, [0; 4])
}

pub(super) fn portable_printer_source(
    print: &PrintSettings,
    data: &[u8],
) -> Option<LegacyPrinterPaper> {
    if !print.automatic_paper || portable_printer_mode(print)?.as_slice() != data {
        return None;
    }
    let stock = u16::try_from(crate::paper::code(&print.paper)?).ok()?;
    Some(LegacyPrinterPaper {
        stock,
        records: encode_printer(data).into(),
        options: Some(LegacyPrinterOptions {
            landscape: print.landscape,
            copies: print.copies,
            dpi: print.print_dpi,
        }),
    })
}

fn encode_printer(mode: &[u8]) -> Vec<u8> {
    // Two reserved Pls bytes precede the DEVMODEW.
    let mut record = Vec::with_capacity(mode.len() + 6);
    let first = mode.len().min(8222);
    record.extend(PLS.to_le_bytes());
    record.extend(((first + 2) as u16).to_le_bytes());
    record.extend([0; 2]);
    record.extend(&mode[..first]);
    for continuation in mode[first..].chunks(8224) {
        record.extend(0x003cu16.to_le_bytes());
        record.extend((continuation.len() as u16).to_le_bytes());
        record.extend(continuation);
    }
    record
}

fn public_printer_mode(
    print: &PrintSettings,
    stock: u16,
    mut fields: u32,
    dimensions: [u8; 4],
) -> Vec<u8> {
    let mut mode = vec![0; 220];
    mode[64..66].copy_from_slice(&0x0401u16.to_le_bytes());
    mode[68..70].copy_from_slice(&220u16.to_le_bytes());
    fields |= 1; // DM_ORIENTATION
    let orientation = if print.landscape { 2u16 } else { 1 };
    mode[76..78].copy_from_slice(&orientation.to_le_bytes());
    mode[78..80].copy_from_slice(&stock.to_le_bytes());
    mode[80..84].copy_from_slice(&dimensions);
    for (flag, at, value) in [
        (0x0100, 86, Some(u32::from(print.copies))), // DM_COPIES
        (
            0x0200,
            88,
            print
                .paper_source
                .and_then(|source| u32::try_from(source).ok()),
        ),
        (0x0400, 90, print.print_dpi[0]),
        (
            0x1000,
            94,
            print
                .duplex
                .map(|value| super::printer_settings::duplex_code(value) as u32),
        ), // DM_PRINTQUALITY
        (0x2000, 96, print.print_dpi[1]), // DM_YRESOLUTION
    ] {
        if let Some(value) = value.filter(|value| (1..=i16::MAX as u32).contains(value)) {
            fields |= flag;
            mode[at..at + 2].copy_from_slice(&(value as i16).to_le_bytes());
        }
    }
    mode[72..76].copy_from_slice(&fields.to_le_bytes());
    mode
}

fn read_printer_setup(data: &[u8], stream: &[u8], pos: &mut usize) -> Result<Option<PrinterSetup>> {
    let continuations = std::iter::from_fn(|| {
        if *pos >= stream.len() {
            return None;
        }
        match word(stream, *pos) {
            Ok(0x003c) => Some(next(stream, pos).map(|(_, data)| data)),
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        }
    });
    read_printer_segments(data, continuations)
}

fn read_printer_segments<'a>(
    data: &[u8],
    continuations: impl IntoIterator<Item = Result<&'a [u8]>>,
) -> Result<Option<PrinterSetup>> {
    use super::printer_settings::{DeviceMode, PUBLIC_PREFIX_LEN as PREFIX};
    let data = data.get(2..).ok_or("xls Pls レコードが短すぎます")?;
    let mut prefix = Vec::with_capacity(PREFIX);
    prefix.extend_from_slice(&data[..data.len().min(PREFIX)]);
    let mut total_size = data.len();
    // Only the public prefix is needed. Count continuation bytes to validate
    // the declared size without allocating or interpreting private driver data.
    for continuation in continuations {
        let continuation = continuation?;
        prefix.extend_from_slice(&continuation[..continuation.len().min(PREFIX - prefix.len())]);
        total_size += continuation.len();
    }
    Ok(
        DeviceMode::read(&prefix, total_size).map(|mode| PrinterSetup {
            paper_fields: mode.paper_fields(),
            paper_code: mode.paper_code(),
            landscape: mode.landscape(),
            resolution: mode.resolution(),
            copies: mode.copies(),
            paper_source: mode.paper_source(),
            duplex: mode.duplex(),
            public_layout: mode.public_layout(),
        }),
    )
}

type WorkbookPrintMetadata = (
    Vec<[u8; 3]>,
    bool,
    SheetObjectDisplay,
    Option<String>,
    Vec<String>,
    Option<Style>,
    Option<String>,
    Vec<Vec<u8>>,
    super::xls_fonts::Fonts,
);

pub(super) fn read(b: &[u8], sheets: &mut [Sheet]) -> Result<WorkbookPrintMetadata> {
    let mut pos = 0;
    let mut offsets = vec![];
    let mut fonts = super::xls_fonts::Fonts::default();
    let mut objects = SheetObjectDisplay::All;
    let mut window_count = 0;
    let mut primary_window = None;
    let mut warnings = Vec::new();
    let mut header_picture_groups = Vec::new();
    let mut drawing_group = Vec::new();
    let mut in_group = false;
    loop {
        let (id, data) = next(b, &mut pos)?;
        fonts.global(id, data)?;
        in_group = id == 0x00eb || (in_group && id == 0x003c);
        if in_group {
            drawing_group.extend_from_slice(data);
        }
        if id == 0x0809 && word(data, 0)? != 0x0600 {
            return Ok((
                vec![],
                false,
                objects,
                None,
                warnings,
                None,
                None,
                vec![],
                fonts,
            ));
        }
        if id == HF_PICTURE {
            header_picture_groups.push(data.to_vec());
        }
        if id == 0x003d {
            if primary_window.is_none() && word(data, 8)? & 0x05 == 0 {
                primary_window = Some((
                    window_count,
                    usize::from(word(data, 10)?),
                    usize::from(word(data, 12)?),
                ));
            }
            window_count += 1;
        }
        if id == 0x008d {
            objects = match word(data, 0)? {
                1 => SheetObjectDisplay::Placeholders,
                2 => SheetObjectDisplay::Hidden,
                _ => SheetObjectDisplay::All,
            };
        }
        if id == 0x0085 {
            if data.len() < 8 {
                return Err("xls シート位置が短すぎます".into());
            }
            let mut name = vec![data[6], 0];
            name.extend_from_slice(&data[7..]);
            offsets.push((
                u32::from_le_bytes(data[..4].try_into().unwrap()) as usize,
                data[5],
                text(&name)?,
            ));
        }
        if id == 0x000a {
            break;
        }
    }
    let assets = header_pictures::sheet::images(&drawing_group);
    drop(drawing_group);
    let active_sheet = primary_window
        .and_then(|(_, index, _)| offsets.get(index))
        .filter(|(_, kind, _)| matches!(*kind, 0 | 2))
        .map(|(_, _, name)| name.clone());
    let mut r1c1_headings = None;
    let first_sheet = primary_window
        .and_then(|(_, _, index)| offsets.get(index))
        .filter(|(_, kind, _)| matches!(*kind, 0 | 2))
        .map(|(_, _, name)| name.clone());
    let normal_font = fonts.normal_font();
    let digit_width = normal_font
        .as_ref()
        .map_or(7., super::xls_fonts::normal_digit_width);
    for (offset, kind, name) in offsets {
        if !matches!(kind, 0 | 2) {
            continue;
        }
        let Some(sheet) = sheets.iter_mut().find(|sheet| sheet.name == name) else {
            continue;
        };
        let mut pos = offset;
        let mut window_index = 0;
        let selected_window = primary_window.map_or(0, |(index, _, _)| index);
        let mut active_pane = 3;
        let mut frozen_window = false;
        let (id, data) = next(b, &mut pos)?;
        if id != 0x0809
            || word(data, 0)? != 0x0600
            || word(data, 2)? != if kind == 2 { 0x0020 } else { 0x0010 }
        {
            return Err("xls ワークシートの開始位置が不正です".into());
        }
        let mut p = PrintSettings {
            paper: "Letter".into(),
            fit_width: false,
            fit_pages: Some([1, 1]),
            grid: false,
            margins: Some(PageMargins {
                left: 50.4,
                right: 50.4,
                top: 54.,
                bottom: 54.,
                header: 36.,
                footer: 36.,
            }),
            ..Default::default()
        };
        let mut notes = super::xls_notes::Notes::default();
        let mut widths = super::xls_columns::WidthRecords::new(digit_width);
        let mut printer_setup = None;
        let mut setup_has_printer_fields = false;
        let mut setup_has_copies = false;
        let mut substream_depth = 0_u32;
        let mut custom_view = false;
        let mut phonetic_ranges = Vec::new();
        let mut selection_area = None;
        let mut phonetic_default_font = None;
        let mut phonetic_default_flags = None;
        let mut phonetic_columns = [false; 256];
        loop {
            let record_start = pos;
            let (id, data) = next(b, &mut pos)?;
            if id == 0x0809 {
                substream_depth += 1;
                if substream_depth > 64 {
                    return Err("xls サブストリームの入れ子が深すぎます".into());
                }
                continue;
            }
            if id == 0x000a {
                if substream_depth > 0 {
                    substream_depth -= 1;
                    continue;
                }
                if custom_view {
                    return Err("xls カスタムビューの終端がありません".into());
                }
                break;
            }
            if substream_depth > 0 {
                continue;
            }
            if id == 0x01aa {
                if custom_view {
                    return Err("xls カスタムビューの入れ子が不正です".into());
                }
                custom_view = true;
                continue;
            }
            if id == 0x01ab {
                if !custom_view {
                    return Err("xls カスタムビューの開始がありません".into());
                }
                custom_view = false;
                continue;
            }
            if custom_view {
                continue;
            }
            if id == PHONETIC_INFO {
                phonetic_ranges = read_phonetic_ranges(b, &mut pos, data)?;
                phonetic_default_font = Some(word(data, 0)?);
                phonetic_default_flags = Some(word(data, 2)?);
                continue;
            }
            if let Some(index) = super::xls_protection::SHEET_RECORDS.iter().position(|&kind| kind == id) {
                if data.len() != 2 {
                    return Err("XLS シート保護レコードの長さが不正です".into());
                }
                sheet.sheet_protection.get_or_insert([0; 4])[index] = word(data, 0)?;
                continue;
            }
            notes.record(id, data, b, &mut pos)?;
            fonts.cell(id, data, sheet)?;
            let mut m = p.page_margins();
            match id {
                SHEET_EXT => sheet.tab_color = read_sheet_tab_color(data, &fonts),
                HF_PICTURE => sheet.xls_header_pictures.push(data.to_vec()),
                0x01b8 | 0x0800 => super::xls_links::read(id, data, b, &mut pos, sheet)?,
                0x01b2 | 0x01be => {
                    if (id == 0x01b2) != sheet.xls_validation.is_empty() {
                        return Err("XLS の入力規則レコード順が不正です".into());
                    }
                    sheet.xls_validation.push(data.to_vec());
                }
                432 => super::xls_conditional::read(data, b, &mut pos, sheet, &fonts)?,
                // Orphan CF and extended conditional records (MS-XLS §2.3.1).
                433 | 2169..=2171 => sheet.unsupported_xls_conditional = true,
                0x000f => {
                    let r1c1 = match data {
                        [0, 0] => true,
                        [1, 0] => false,
                        _ => return Err("xls CalcRefMode レコードが不正です".into()),
                    };
                    if r1c1_headings.is_some_and(|previous| previous != r1c1) {
                        return Err("xls のシート間でセル参照形式が一致しません".into());
                    }
                    r1c1_headings = Some(r1c1);
                }
                0x0225 | 0x0208 => super::xls_rows::read(id, data, sheet)?,
                0x023e => {
                    let index = window_index;
                    window_index += 1;
                    if index != selected_window {
                        continue;
                    }
                    let flags = word(data, 0)?;
                    frozen_window = flags & 0x0008 != 0;
                    sheet.right_to_left = flags & 0x40 != 0;
                    sheet.show_outline_symbols = flags & 0x80 != 0;
                    sheet.show_formulas = flags & 1 != 0;
                    sheet.show_gridlines = flags & 0x02 != 0;
                    sheet.gridline_color = (flags & 0x20 == 0)
                        .then(|| word(data, 6).ok())
                        .flatten()
                        .filter(|&index| index < 64)
                        .map(|index| fonts.color(usize::from(index)));
                    sheet.show_headings = flags & 0x04 != 0;
                    sheet.show_zeros = flags & 0x10 != 0;
                    if let (Ok(row), Ok(col)) = (word(data, 2), word(data, 4))
                        && col < 256
                    {
                        sheet.view_origin = Some((u32::from(row) + 1, u32::from(col) + 1));
                    }
                }
                0x0041 if window_index == selected_window + 1 => {
                    active_pane = data.get(8).copied().unwrap_or(3);
                    if frozen_window && data.len() >= 9 {
                        let (columns, rows) = (word(data, 0)?, word(data, 2)?);
                        if columns < 256 && (rows, columns) != (0, 0) {
                            sheet.frozen_panes = Some((u32::from(rows), u32::from(columns)));
                        }
                    }
                    if (active_pane != 3 || sheet.frozen_panes.is_some())
                        && let (Ok(row), Ok(col)) = (word(data, 4), word(data, 6))
                        && col < 256
                    {
                        let (rows, columns) = sheet.frozen_panes.unwrap_or_default();
                        sheet.view_origin = Some((
                            u32::from(row).max(rows) + 1,
                            u32::from(col).max(columns) + 1,
                        ));
                    }
                }
                0x001d
                    if window_index == selected_window + 1
                        && data.len() >= 9
                        && data[0] == active_pane =>
                {
                    let row = u32::from(word(data, 1)?) + 1;
                    let column = u32::from(word(data, 3)?) + 1;
                    if column <= 256 {
                        sheet.active_cell = Some((row, column));
                        selection_area = None;
                        if data.len() == 15 && word(data, 5)? == 0 && word(data, 7)? == 1 {
                            let area = (
                                u32::from(word(data, 9)?) + 1,
                                u32::from(data[13]) + 1,
                                u32::from(word(data, 11)?) + 1,
                                u32::from(data[14]) + 1,
                            );
                            if area.0 <= area.2 && area.1 <= area.3 {
                                selection_area = Some(area);
                            }
                        }
                    }
                }
                0x001d if window_index == selected_window + 1 && data.len() == 15 => {
                    let selection = PaneSelection {
                        active: (u32::from(word(data, 1)?) + 1, u32::from(word(data, 3)?) + 1),
                        area: (
                            u32::from(word(data, 9)?) + 1,
                            u32::from(data[13]) + 1,
                            u32::from(word(data, 11)?) + 1,
                            u32::from(data[14]) + 1,
                        ),
                    };
                    if let Some(splits) = sheet.frozen_panes
                        && selection.fits((65_536, 256))
                        && data[0] == frozen_pane_index(splits, selection.active)
                        && word(data, 5)? == 0
                        && word(data, 7)? == 1
                    {
                        sheet.inactive_pane_selections.insert(data[0], selection);
                    }
                }
                0x0055 | 0x007d | 0x0099 => {
                    widths.read(id, data, sheet)?;
                    if id == 0x007d {
                        let visible = word(data, 8)? & 8 != 0;
                        for col in super::xls_columns::colinfo_range(data)? {
                            phonetic_columns[col as usize - 1] = visible;
                        }
                    }
                }
                0x00e5 => super::xls_merges::read(data, sheet)?,
                0x0026 => m.left = margin(data, 0, m.left, &sheet.name, "左", &mut warnings),
                0x0027 => m.right = margin(data, 0, m.right, &sheet.name, "右", &mut warnings),
                0x0028 => m.top = margin(data, 0, m.top, &sheet.name, "上", &mut warnings),
                0x0029 => m.bottom = margin(data, 0, m.bottom, &sheet.name, "下", &mut warnings),
                0x0014 | 0x0015 | 0x089c => {
                    read_print_header_footer(id, data, &mut p, &sheet.name, &mut warnings);
                }
                0x002a | 0x002b | 0x0083 | 0x0084 => {
                    let (setting, label) = match id {
                        0x002a => (&mut p.headings, "行列見出し"),
                        0x002b => (&mut p.grid, "枠線"),
                        0x0083 => (&mut p.center_horizontal, "水平中央"),
                        _ => (&mut p.center_vertical, "垂直中央"),
                    };
                    if let Ok(value) = word(data, 0) {
                        *setting = value != 0;
                        if kind == 2 && matches!(id, 0x83 | 0x84) {
                            sheet.chart_print_centering.get_or_insert([true; 2])
                                [usize::from(id == 0x84)] = value != 0;
                        }
                    } else {
                        warnings.push(format!(
                            "{}: XLS の印刷オプション（{label}）が短すぎます",
                            sheet.name
                        ));
                    }
                }
                0x0033 if kind == 2 => {
                    use crate::model::XlsChartPrintSize;
                    sheet.xls_chart_print_size = match word(data, 0)? {
                        1 => XlsChartPrintSize::FillPage,
                        3 => XlsChartPrintSize::Actual,
                        _ => XlsChartPrintSize::Proportional,
                    };
                }
                0x0081 => {
                    let Ok(flags) = word(data, 0) else {
                        warnings.push(format!(
                            "{}: XLS のシート設定（改ページ・アウトライン）が短すぎます",
                            sheet.name
                        ));
                        continue;
                    };
                    sheet.show_auto_page_breaks = flags & 1 != 0;
                    p.fit_width = flags & 0x0100 != 0;
                    sheet.outline_apply_styles = flags & 0x0020 != 0;
                    sheet.outline_summary_below = flags & 0x0040 != 0;
                    // BIFF8 denotes the opposite side relative to the sheet direction.
                    sheet.outline_summary_right = flags & 0x0080 == 0;
                }
                0x001a | 0x001b => {
                    let vertical = id == 0x001a;
                    match read_breaks(data, vertical) {
                        Ok(breaks) if vertical => {
                            (p.column_breaks, p.partial_column_breaks) = breaks
                        }
                        Ok(breaks) => (p.row_breaks, p.partial_row_breaks) = breaks,
                        Err(error) => {
                            let axis = if vertical { "列" } else { "行" };
                            warnings.push(format!(
                                "{}: XLS の{axis}の改ページを読み込めません: {error}",
                                sheet.name
                            ));
                        }
                    }
                }
                PLS => {
                    if data.len() < 2 {
                        warnings.push(format!(
                            "{}: XLS のプリンター設定レコードが短すぎます",
                            sheet.name
                        ));
                        continue;
                    }
                    printer_setup = read_printer_setup(data, b, &mut pos)?
                        .map(|setup| (setup, &b[record_start..pos]));
                }
                0x00a1 => {
                    if data.len() != 34 {
                        warnings.push(format!(
                            "{}: XLS の印刷設定レコードの長さが不正です",
                            sheet.name
                        ));
                        continue;
                    }
                    let flags = word(data, 10)?;
                    p.black_and_white = flags & 8 != 0;
                    p.draft = flags & 16 != 0;
                    p.print_notes = match (flags & 32 != 0, flags & 512 != 0) {
                        (true, true) => PrintNotes::AtEnd,
                        (true, false) => PrintNotes::AsDisplayed,
                        _ => PrintNotes::None,
                    };
                    setup_has_printer_fields = flags & 4 == 0;
                    setup_has_copies = false;
                    if setup_has_printer_fields {
                        p.paper = crate::paper::name(&word(data, 0)?.to_string());
                        let scale = word(data, 2)?;
                        p.scale = match scale {
                            0 => 1.,
                            10..=400 => f32::from(scale) / 100.,
                            _ => {
                                warnings.push(format!(
                                    "{}: XLS の不正な印刷倍率（{scale}%）を100%として読み込みました",
                                    sheet.name
                                ));
                                1.
                            }
                        };
                        let copies = word(data, 32)?;
                        setup_has_copies = copies != 0;
                        p.copies = setup_copies(copies, &sheet.name, &mut warnings);
                        p.print_dpi = [word(data, 12)?, word(data, 14)?]
                            .map(|dpi| (dpi != 0).then_some(u32::from(dpi)));
                        p.landscape = setup_is_landscape(flags);
                    }
                    let first = word(data, 4)? as i16;
                    p.first_page_number = (flags & 128 != 0).then_some(i32::from(first));
                    p.fit_pages = Some([word(data, 6)?, word(data, 8)?].map(|pages| {
                        if pages <= i16::MAX as u16 {
                            u32::from(pages)
                        } else {
                            warnings.push(format!(
                                "{}: XLS の不正な印刷ページ数（{pages}）を1として読み込みました",
                                sheet.name
                            ));
                            1
                        }
                    }));
                    p.over_then_down = flags & 1 != 0;
                    p.errors = match (flags >> 10) & 3 {
                        1 => PrintErrors::Blank,
                        2 => PrintErrors::Dash,
                        3 => PrintErrors::NotAvailable,
                        _ => PrintErrors::Displayed,
                    };
                    m.header = margin(data, 16, m.header, &sheet.name, "ヘッダー", &mut warnings);
                    m.footer = margin(data, 24, m.footer, &sheet.name, "フッター", &mut warnings);
                }
                _ => {}
            }
            p.margins = Some(m);
        }
        sheet.legacy_printer_paper = None;
        let explicit_private_stock =
            setup_has_printer_fields && crate::paper::code(&p.paper).is_some_and(|code| code >= 256);
        let fallback_paper = |print: &mut PrintSettings, warnings: &mut Vec<String>| {
            if crate::paper::dimensions(&print.paper).is_none() && print.custom_paper.is_none() {
                if explicit_private_stock {
                    warnings.push(format!(
                        "{}: XLS の独自用紙（{}）の寸法がありません。印刷には用紙寸法を指定してください",
                        sheet.name, print.paper,
                    ));
                    return;
                }
                warnings.push(format!(
                    "{}: XLS の用紙サイズ（{}）を特定できないため Letter として読み込みました",
                    sheet.name, print.paper,
                ));
                print.paper = "Letter".into();
            }
        };
        if let Some((printer, records)) = printer_setup {
            p.paper_source = printer.paper_source;
            p.duplex = printer.duplex;
            if !setup_has_printer_fields {
                p.landscape = printer.landscape.unwrap_or(false);
                p.print_dpi = printer.resolution;
            }
            if !setup_has_copies {
                p.copies = printer.copies.unwrap_or(1);
            }
            if !setup_has_printer_fields || crate::paper::code(&p.paper) == Some(0) {
                if let Some(code) = printer.paper_code
                    && (standard_stock(code) || code >= 256 && printer.paper_fields.is_some())
                {
                    p.paper = crate::paper::name(&code.to_string());
                } else if printer.paper_fields.is_some() {
                    p.paper = crate::paper::name("0");
                }
            }
            let sheet_stock = crate::paper::code(&p.paper);
            // A DEVMODE can supply dimensions without naming a stock. If the
            // sheet names a private stock, a device stock must match it.
            let different_private_stock = setup_has_printer_fields
                && sheet_stock
                    .zip(printer.paper_code)
                    .is_some_and(|(sheet, device)| sheet >= 256 && sheet != u32::from(device));
            if !different_private_stock
                && (crate::paper::dimensions(&p.paper).is_none()
                    || printer.paper_code.map(u32::from) == sheet_stock)
                && let Some((_, dimensions)) = printer.paper_fields
            {
                p.custom_paper = Some(dimensions);
            }
            if !explicit_private_stock
                && crate::paper::dimensions(&p.paper).is_none()
                && p.custom_paper.is_none()
                && let Some(stock) = printer.paper_code.filter(|&stock| standard_stock(stock))
            {
                p.paper = crate::paper::name(&stock.to_string());
            }
            fallback_paper(&mut p, &mut warnings);
            if let Some(stock) =
                crate::paper::code(&p.paper).and_then(|code| u16::try_from(code).ok())
                && (standard_stock(stock)
                    || stock >= 256
                    || p.custom_paper.is_some() && stock == 0)
                && records.len() <= MAX_PLS_RECORD_BYTES
            {
                sheet.legacy_printer_paper = Some(LegacyPrinterPaper {
                    stock,
                    records: std::sync::Arc::new(records.to_vec()),
                    options: Some(LegacyPrinterOptions {
                        landscape: p.landscape,
                        copies: p.copies,
                        dpi: p.print_dpi,
                    }),
                });
            }
        } else {
            fallback_paper(&mut p, &mut warnings);
        }
        p.automatic_paper = !setup_has_printer_fields;
        p.margin = p.page_margins().left;
        widths.finish(sheet);
        let phonetic_rows = index_phonetic_ranges(&phonetic_ranges);
        sheet.phonetic_defaults = phonetic_default_flags.map(|flags| {
            crate::model::SheetPhoneticDefaults {
                font: phonetic_default_font
                    .and_then(|index| fonts.note_font(index, 0))
                    .map(|font| font.style),
                flags,
            }
        });
        for (address, cell) in &mut sheet.cells {
            if cell.has_current_phonetic()
                && let Some((row, col)) = parse_address(address)
            {
                cell.show_phonetic = phonetic_columns
                    .get(col as usize - 1)
                    .copied()
                    .unwrap_or(false)
                    || phonetic_rows.get(col as usize - 1).is_some_and(|ranges| {
                        let index = ranges.partition_point(|&(_, bottom)| bottom < row);
                        ranges.get(index).is_some_and(|&(top, _)| top <= row)
                    });
                cell.phonetic_font = cell
                    .xls_phonetic_extension
                    .as_deref()
                    .and_then(super::xls_strings::phonetic_font_index)
                    .and_then(|index| fonts.note_font(index, 0))
                    .map(|font| font.style)
                    .or_else(|| {
                        sheet.phonetic_defaults.as_ref().and_then(|defaults| defaults.font.clone())
                    });
                if let Some(flags) = phonetic_default_flags {
                    use super::xls_strings::{
                        phonetic_alignment_from_flags, phonetic_type_from_flags,
                    };
                    cell.phonetic_alignment
                        .get_or_insert_with(|| phonetic_alignment_from_flags(flags));
                    cell.phonetic_type
                        .get_or_insert_with(|| phonetic_type_from_flags(flags));
                }
            }
        }
        if !sheet.default_rows_hidden {
            let default = sheet.default_row_height;
            sheet.heights.retain(|row, height| {
                *height != default || !sheet.automatic_row_heights.contains_key(row)
            });
            sheet
                .automatic_row_heights
                .retain(|row, _| sheet.heights.contains_key(row));
        }
        sheet.selection_end = sheet
            .active_cell
            .zip(selection_area)
            .and_then(|(active, area)| grid_selection_endpoint(sheet, active, area, (65_536, 256)));
        header_pictures::sheet::load(sheet, &assets, &notes.drawing, &notes.picture_objects);
        sheet.unsupported_xls_pictures |= notes.unsupported_picture_object;
        if sheet.unsupported_xls_pictures {
            warnings.push(format!("{}: 一部の画像または画像効果を再現できません。元の XLS は保存できません。", sheet.name));
        }
        sheet.legacy_notes = notes.finish(sheet, &fonts)?;
        if sheet.view_origin == Some((1, 1)) && sheet.active_cell.unwrap_or((1, 1)) == (1, 1) {
            sheet.view_origin = None;
        }
        sheet.print = p;
    }
    super::xls_print_names::read(b, sheets)?;
    Ok((
        fonts.indexed_colors(),
        r1c1_headings.unwrap_or(false),
        objects,
        active_sheet,
        warnings,
        normal_font,
        first_sheet,
        header_picture_groups,
        fonts,
    ))
}

pub(in crate::formats) fn write_header_pictures(
    pictures: &[Vec<u8>],
    out: &mut Vec<u8>,
) -> Result<()> {
    for data in pictures {
        if !(14..=8224).contains(&data.len()) || word(data, 0)? != HF_PICTURE {
            return Err("XLS のヘッダー／フッター画像レコードが不正です".into());
        }
        super::legacy::record(HF_PICTURE, data, out);
    }
    Ok(())
}

type Breaks = (Vec<u32>, Vec<PartialPageBreak>);

fn read_breaks(data: &[u8], vertical: bool) -> Result<Breaks> {
    let count = word(data, 0)? as usize;
    if count > if vertical { 255 } else { 1026 } || data.len() != 2 + count * 6 {
        return Err("xls 改ページの件数/長さが不正です".into());
    }
    let mut segments: Vec<(u32, u16, u16)> = Vec::with_capacity(count);
    for i in 0..count {
        let at = 2 + i * 6;
        let position = word(data, at)? as u32;
        let start = word(data, at + 2)?;
        let end = word(data, at + 4)?;
        if (vertical && position > 255)
            || (!vertical && end > 16383)
            || end <= start
            || segments
                .last()
                .is_some_and(|&(p, _, e)| p > position || (p == position && e >= start))
        {
            return Err("xls 改ページの位置/順序が不正です".into());
        }
        if let Some(previous) = segments.last_mut()
            && previous.0 == position
            && previous.2.checked_add(1) == Some(start)
        {
            previous.2 = end;
        } else {
            segments.push((position, start, end));
        }
    }
    let mut whole = vec![];
    let mut partial = vec![];
    for (i, &(position, start, end)) in segments.iter().enumerate() {
        if position > 0 {
            if start == 0
                && segments.get(i + 1).is_none_or(|next| next.0 != position)
                && (end == if vertical { 65535 } else { 255 } || !vertical && end == 16383)
            {
                whole.push(position);
            } else {
                partial.push(PartialPageBreak {
                    position,
                    first: u32::from(start) + 1,
                    last: u32::from(end) + 1,
                });
            }
        }
    }
    Ok((whole, partial))
}

pub(super) struct SavedPrintRecords {
    pub breaks: [Breaks; 2],
    pub printer: Option<LegacyPrinterPaper>,
    pub automatic_paper: bool,
    pub paper: String,
    pub custom_paper: Option<[f32; 2]>,
    pub scale: f32,
    pub fit_pages: [u32; 2],
}

pub(super) fn write(
    sheet: &Sheet,
    r1c1_headings: bool,
    out: &mut Vec<u8>,
) -> Result<SavedPrintRecords> {
    if !(1..=32_767).contains(&sheet.print.copies) {
        return Err("印刷部数は1〜32767を指定してください".into());
    }
    if sheet.print.print_dpi.contains(&Some(0)) {
        return Err("印刷解像度には正の値を指定してください".into());
    }
    if sheet.print.paper_source.is_some_and(|source| source <= 0) {
        return Err("給紙トレイには正の値を指定してください".into());
    }
    let normalized;
    let p = if sheet
        .print
        .custom_paper
        .is_some_and(|size| is_standard_size(&sheet.print, size))
    {
        normalized = PrintSettings {
            custom_paper: None,
            ..sheet.print.clone()
        };
        &normalized
    } else {
        &sheet.print
    };
    fn rec(out: &mut Vec<u8>, id: u16, data: &[u8]) {
        out.extend(id.to_le_bytes());
        out.extend((data.len() as u16).to_le_bytes());
        out.extend(data);
    }
    let code = crate::paper::code(&p.paper).and_then(|code| u16::try_from(code).ok());
    let mut paper = if let Some(dimensions) = p.custom_paper {
        custom_stock(sheet, dimensions)
    } else {
        code.filter(|&paper| standard_stock(paper) || paper >= 256)
            .ok_or("xls 保存に対応しない用紙です")?
    };
    let mut printer_records = None;
    if let Some(source) = &sheet.legacy_printer_paper {
        printer_records = printer_records_for_save(source, paper, p)?;
    }
    if printer_records.is_none()
        && let Some(dimensions) = p.custom_paper
    {
        let (stock, fields, dimensions) = generated_paper(p, dimensions)?;
        paper = stock;
        printer_records =
            Some(encode_printer(&public_printer_mode(p, stock, fields, dimensions)).into());
    }
    if printer_records.is_none() && (p.paper_source.is_some() || p.duplex.is_some()) {
        let mode = portable_printer_mode(p).unwrap_or_else(|| portable_printer_preferences(p));
        printer_records = Some(encode_printer(&mode).into());
    }
    let scale = match p.scale_percent()? {
        0 => 100, // BIFF8 has no defined automatic percentage sentinel.
        percent => percent,
    };
    if printer_records.is_none()
        && p.automatic_paper
        && scale == 100
        && !default_printer_matches(None, p)?
        && let Some(mode) = portable_printer_mode(p)
    {
        let record = encode_printer(&mode);
        if default_printer_matches(Some(&record), p)? {
            printer_records = Some(record.into());
        }
    }
    let automatic_paper = p.automatic_paper
        && scale == 100
        && default_printer_matches(printer_records.as_deref(), p)?;
    let pages = p.fit_pages.unwrap_or([1, 0]);
    if pages.iter().any(|n| *n > 32767) {
        return Err("xls 印刷ページ数が範囲外です".into());
    }
    let (first_page, [horizontal_dpi, vertical_dpi]) = checked_page_setup_fields(p)?;
    let m = p.page_margins();
    for (id, value) in [(0x000f, !r1c1_headings), (0x2a, p.headings), (0x2b, p.grid)] {
        rec(out, id, &u16::from(value).to_le_bytes());
    }
    rec(out, 0x0082, &1u16.to_le_bytes()); // GridSet is required after PrintGrid.
    let gutter_level = |levels: &std::collections::BTreeMap<u32, u8>| {
        let highest = levels.values().copied().max().unwrap_or(0).min(7);
        if highest == 0 {
            0
        } else {
            u16::from(highest) + 1
        }
    };
    let mut gutters = [0u8; 8];
    gutters[4..6].copy_from_slice(&gutter_level(&sheet.row_outline_levels).to_le_bytes());
    gutters[6..8].copy_from_slice(&gutter_level(&sheet.column_outline_levels).to_le_bytes());
    rec(out, 0x0080, &gutters);
    super::xls_rows::write_default(sheet, out)?;
    let flags = u16::from(sheet.show_auto_page_breaks)
        | (u16::from(sheet.outline_apply_styles) << 5)
        | (u16::from(sheet.outline_summary_below) << 6)
        | (u16::from(!sheet.outline_summary_right) << 7)
        | (u16::from(p.fit_width) << 8);
    rec(out, 0x81, &flags.to_le_bytes());
    let mut saved_breaks: [Breaks; 2] = Default::default();
    for (axis, (id, positions, partial, max_position, max_count, extent, max_end)) in [
        (
            0x1bu16,
            &p.row_breaks,
            &p.partial_row_breaks,
            65535,
            1026,
            255,
            16383,
        ),
        (
            0x1au16,
            &p.column_breaks,
            &p.partial_column_breaks,
            255,
            255,
            65535,
            65535,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut sorted: Vec<_> = positions.iter().map(|&n| (n, 0, extent)).collect();
        sorted.sort_unstable();
        sorted.dedup();
        let whole_positions: std::collections::BTreeSet<_> = positions.iter().copied().collect();
        for span in partial {
            if span.first == 0 || span.first > span.last || span.last - 1 > max_end {
                return Err("xls 改ページの区間が範囲外です".into());
            }
            // The BIFF whole break covers the legacy sheet dimensions.
            if whole_positions.contains(&span.position) && span.last - 1 <= extent {
                continue;
            }
            sorted.push((span.position, span.first - 1, span.last - 1));
        }
        sorted.sort_unstable();
        let mut merged: Vec<(u32, u32, u32)> = Vec::with_capacity(sorted.len());
        for (position, first, last) in sorted {
            if let Some(previous) = merged.last_mut()
                && previous.0 == position
                && previous.2 + 1 >= first
            {
                previous.2 = previous.2.max(last);
            } else {
                merged.push((position, first, last));
            }
        }
        if merged.iter().any(|&(_, first, last)| first == last) {
            return Err(
                "XLS の部分改ページには2行または2列以上が必要です。XLSX で保存してください。"
                    .into(),
            );
        }
        if merged.len() > max_count || merged.iter().any(|&(n, _, _)| n == 0 || n > max_position) {
            return Err("xls 改ページの件数/位置が範囲外です".into());
        }
        if !merged.is_empty() {
            let mut b = (merged.len() as u16).to_le_bytes().to_vec();
            for (position, first, last) in merged {
                b.extend((position as u16).to_le_bytes());
                b.extend((first as u16).to_le_bytes());
                b.extend((last as u16).to_le_bytes());
            }
            saved_breaks[axis] = read_breaks(&b, axis == 1)?;
            rec(out, id, &b);
        }
    }
    for (id, value) in [(0x14, &p.header), (0x15, &p.footer)] {
        let value = crate::header_footer::field_codes(value);
        let units: Vec<_> = value.encode_utf16().collect();
        if units.len() > 255 {
            return Err("xls ヘッダー/フッターはUTF-16で255文字以内です".into());
        }
        let mut b = vec![];
        if !units.is_empty() {
            b.extend((units.len() as u16).to_le_bytes());
            b.push(1);
            for u in units {
                b.extend(u.to_le_bytes());
            }
        }
        rec(out, id, &b);
    }
    for (id, value) in [(0x83, p.center_horizontal), (0x84, p.center_vertical)] {
        rec(out, id, &u16::from(value).to_le_bytes());
    }
    for (id, value) in [
        (0x26, m.left),
        (0x27, m.right),
        (0x28, m.top),
        (0x29, m.bottom),
    ] {
        rec(out, id, &(value as f64 / 72.).to_le_bytes());
    }
    if let Some(records) = &printer_records {
        out.extend_from_slice(records);
    }
    let errors = match p.errors {
        PrintErrors::Displayed => 0,
        PrintErrors::Blank => 1,
        PrintErrors::Dash => 2,
        PrintErrors::NotAvailable => 3,
    };
    let flags = (u16::from(p.black_and_white) << 3)
        | (u16::from(p.draft) << 4)
        | (u16::from(p.print_notes != PrintNotes::None) << 5)
        | (u16::from(p.print_notes == PrintNotes::AtEnd) << 9)
        | (u16::from(automatic_paper) << 2)
        | u16::from(p.over_then_down)
        | if p.landscape { 0 } else { 2 }
        | if p.first_page_number.is_some() {
            128
        } else {
            0
        }
        | (errors << 10);
    let mut b = vec![];
    for v in [
        paper,
        scale,
        first_page as u16,
        pages[0] as u16,
        pages[1] as u16,
        flags,
        horizontal_dpi,
        vertical_dpi,
    ] {
        b.extend(v.to_le_bytes());
    }
    b.extend((m.header as f64 / 72.).to_le_bytes());
    b.extend((m.footer as f64 / 72.).to_le_bytes());
    b.extend(p.copies.to_le_bytes());
    rec(out, 0xa1, &b);
    let custom_paper = if p.custom_paper.is_some() {
        let invalid = "xls の保存用プリンター設定から独自用紙の寸法を取得できません";
        let records = printer_records.as_deref().ok_or(invalid)?;
        let mut position = 0;
        let (_, data) = next(records, &mut position)?;
        Some(
            read_printer_setup(data, records, &mut position)?
                .and_then(|setup| setup.paper_fields)
                .ok_or(invalid)?
                .1,
        )
    } else {
        None
    };
    let printer = printer_records.map(|records| {
        let records = match records {
            std::borrow::Cow::Borrowed(_) => {
                sheet.legacy_printer_paper.as_ref().unwrap().records.clone()
            }
            std::borrow::Cow::Owned(records) => std::sync::Arc::new(records),
        };
        LegacyPrinterPaper {
            stock: paper,
            records,
            options: Some(LegacyPrinterOptions {
                landscape: p.landscape,
                copies: p.copies,
                dpi: p.print_dpi,
            }),
        }
    });
    Ok(SavedPrintRecords {
        breaks: saved_breaks,
        printer,
        automatic_paper,
        paper: crate::paper::name(&paper.to_string()),
        custom_paper,
        scale: f32::from(scale) / 100.,
        fit_pages: pages,
    })
}

fn default_printer_matches(records: Option<&[u8]>, print: &PrintSettings) -> Result<bool> {
    let printer = if let Some(records) = records {
        let mut position = 0;
        let (_, data) = next(records, &mut position)?;
        read_printer_setup(data, records, &mut position)?
    } else {
        None
    };
    let dimensions = printer
        .as_ref()
        .and_then(|mode| mode.paper_fields)
        .map(|(_, size)| size);
    let paper = printer
        .as_ref()
        .and_then(|mode| mode.paper_code)
        .filter(|&code| standard_stock(code) || code >= 256 && dimensions.is_some())
        .unwrap_or(if dimensions.is_some() { 0 } else { 1 });
    let expected_paper = crate::paper::code(&print.paper);
    let dimensions_match = match (dimensions, print.custom_paper) {
        (Some(saved), Some(requested)) => {
            saved.into_iter().zip(requested).all(|(saved, requested)| {
                saved == requested
                    || custom_paper_units(requested)
                        .is_ok_and(|units| saved == f32::from(units) * 72. / 254.)
            })
        }
        _ => dimensions == print.custom_paper,
    };
    Ok(
        printer.as_ref().and_then(|mode| mode.paper_source) == print.paper_source
            && printer.as_ref().and_then(|mode| mode.duplex) == print.duplex
            && expected_paper == Some(u32::from(paper))
            && dimensions_match
            && printer
                .as_ref()
                .and_then(|mode| mode.landscape)
                .unwrap_or(false)
                == print.landscape
            && printer.as_ref().and_then(|mode| mode.copies).unwrap_or(1) == print.copies
            && printer.as_ref().map_or([None; 2], |mode| mode.resolution) == print.print_dpi,
    )
}

fn custom_stock(sheet: &Sheet, dimensions: [f32; 2]) -> u16 {
    if let Some((stock, _)) = inherited_paper_axis(&sheet.print, dimensions) {
        return stock;
    }
    if let Some(stock) = user_stock(&sheet.print) {
        return stock;
    }
    let Some(source) = &sheet.legacy_printer_paper else {
        return 0;
    };
    let stock = source.stock;
    if crate::paper::code(&sheet.print.paper) != Some(u32::from(stock)) {
        return 0;
    }
    if stock >= 256 {
        return stock;
    }
    let records = source.records.as_slice();
    let mut pos = 0;
    let Ok((PLS, data)) = next(records, &mut pos) else {
        return 0;
    };
    match read_printer_setup(data, records, &mut pos) {
        Ok(Some(setup)) if setup.paper_fields.is_some() => stock,
        _ => 0,
    }
}

pub(super) fn checked_page_setup_fields(print: &PrintSettings) -> Result<(i16, [u16; 2])> {
    let first_page = i16::try_from(print.first_page_number.unwrap_or(1))
        .map_err(|_| "XLS の先頭ページ番号は−32768〜32767で指定してください")?;
    let m = print.page_margins();
    if [m.left, m.right, m.top, m.bottom, m.header, m.footer]
        .into_iter()
        .any(|value| !(0. ..=49. * 72.).contains(&value))
    {
        return Err("xls 印刷余白が範囲外です".into());
    }
    if m.header >= 49. * 72. || m.footer >= 49. * 72. {
        return Err("xls ヘッダー/フッター余白は49インチ未満です".into());
    }
    let [horizontal, vertical] = print.print_dpi.map(|dpi| {
        u16::try_from(dpi.unwrap_or(0))
            .map_err(|_| "xls に保存できる印刷解像度は 65535 DPI 以下です")
    });
    Ok((first_page, [horizontal?, vertical?]))
}

pub(crate) fn validate_custom_paper(sheet: &Sheet, dimensions: [f32; 2]) -> Result<()> {
    if is_standard_size(&sheet.print, dimensions) {
        return Ok(());
    }
    if let Some(source) = &sheet.legacy_printer_paper {
        let mut print = sheet.print.clone();
        print.custom_paper = Some(dimensions);
        if printer_records_for_save(source, custom_stock(sheet, dimensions), &print)?.is_some() {
            return Ok(());
        }
    }
    generated_paper(&sheet.print, dimensions).map(|_| ())
}

fn is_standard_size(print: &PrintSettings, dimensions: [f32; 2]) -> bool {
    crate::paper::dimensions(&print.paper) == Some(dimensions)
}

fn inherited_paper_axis(print: &PrintSettings, dimensions: [f32; 2]) -> Option<(u16, usize)> {
    if let Some(stock) = crate::paper::code(&print.paper)
        && let Some(standard) = crate::paper::dimensions(&print.paper)
    {
        let [width, height] = std::array::from_fn(|axis| dimensions[axis] == standard[axis]);
        if width != height {
            return Some((stock as u16, usize::from(height)));
        }
    }
    None
}

fn generated_paper(print: &PrintSettings, dimensions: [f32; 2]) -> Result<(u16, u32, [u8; 4])> {
    if let Some((stock, inherited)) = inherited_paper_axis(print, dimensions) {
        let changed = 1 - inherited;
        let units = custom_paper_units(dimensions[changed])?.to_le_bytes();
        let mut fields = [0; 4];
        fields[inherited * 2..inherited * 2 + 2].copy_from_slice(&units);
        return Ok((stock, [0x0006, 0x000a][inherited], fields));
    }
    let stock = user_stock(print);
    let flags = if stock.is_some() { 0x000e } else { 0x000c };
    Ok((stock.unwrap_or(0), flags, custom_paper_fields(dimensions)?))
}

fn printer_records_for_save<'a>(
    source: &'a LegacyPrinterPaper,
    paper: u16,
    print: &PrintSettings,
) -> Result<Option<std::borrow::Cow<'a, [u8]>>> {
    let records = source.records.as_slice();
    let invalid = "元の xls プリンター設定が不正です。xlsx で保存してください。";
    if records.len() > MAX_PLS_RECORD_BYTES {
        return Err(invalid.into());
    }
    let mut pos = 0;
    let Ok((PLS, data)) = next(records, &mut pos) else {
        return Err(invalid.into());
    };
    let Some(setup) = read_printer_setup(data, records, &mut pos)? else {
        return Err(invalid.into());
    };
    if pos != records.len() {
        return Err(invalid.into());
    }
    let mut edits = std::collections::BTreeMap::new();
    let mut patch = |offset, bytes: &[u8]| {
        edits.extend((offset..).zip(bytes.iter().copied()));
    };
    let (name_width, public_len, flags) = setup.public_layout;
    let mut updated_flags = flags;
    let invalid_paper_fields = (flags & 0x0002 != 0 && setup.paper_code.is_none())
        || (flags & 0x000c != 0 && setup.paper_fields.is_none());
    let unrelated_device_stock = paper >= 256
        && paper == source.stock
        && print.custom_paper.is_none()
        && setup.paper_code.is_some_and(|stock| stock != paper);
    if invalid_paper_fields
        || paper != source.stock
        || (!unrelated_device_stock && print.custom_paper.is_some() != setup.paper_fields.is_some())
    {
        let (stock, dimensions, paper_flags) = if let Some(dimensions) = print.custom_paper {
            let (stock, flags, fields) = generated_paper(print, dimensions)?;
            (stock, fields, flags)
        } else {
            (paper, [0; 4], 0x0002)
        };
        patch(name_width + 14, &stock.to_le_bytes());
        patch(name_width + 16, &dimensions);
        updated_flags = (updated_flags & !0x000e) | paper_flags;
    } else if let Some(dimensions) = print.custom_paper {
        let (field_offset, original) = setup.paper_fields.ok_or(invalid)?;
        if original != dimensions {
            if let Some(stock_size) =
                crate::paper::dimensions(&crate::paper::name(&paper.to_string()))
                    .filter(|_| setup.paper_code == Some(paper))
            {
                updated_flags &= !0x000c;
                for (axis, flag, offset) in [(0, 0x0008, 2), (1, 0x0004, 0)] {
                    if dimensions[axis] != stock_size[axis] {
                        let units = custom_paper_units(dimensions[axis])?;
                        patch(field_offset + offset, &units.to_le_bytes());
                        updated_flags |= flag;
                    }
                }
            } else {
                patch(field_offset, &custom_paper_fields(dimensions)?);
                updated_flags |= 0x000c;
            }
            if paper == 0 && flags & 0x000c != 0x000c {
                patch(name_width + 14, &[0; 2]);
                updated_flags &= !0x0002;
            }
        }
    }
    if let Some(baseline) = source.options {
        for (flag, at, changed, value) in [
            (
                0x0001,
                12,
                print.landscape != baseline.landscape,
                Some(if print.landscape { 2 } else { 1 }),
            ),
            (
                0x0100,
                22,
                print.copies != baseline.copies,
                Some(u32::from(print.copies)),
            ),
            (
                0x0400,
                26,
                print.print_dpi[0] != baseline.dpi[0],
                print.print_dpi[0],
            ),
            (
                0x2000,
                32,
                print.print_dpi[1] != baseline.dpi[1],
                print.print_dpi[1],
            ),
        ] {
            if !changed {
                continue;
            }
            let offset = name_width + at;
            let value = value.filter(|value| (1..=i16::MAX as u32).contains(value));
            if value.is_some() {
                updated_flags |= flag;
            } else {
                updated_flags &= !flag;
            }
            if value.is_some() || offset + 2 <= public_len {
                patch(offset, &(value.unwrap_or(0) as i16).to_le_bytes());
            }
        }
    }
    for (changed, flag, at, value) in [
        (
            setup.paper_source != print.paper_source,
            0x0200,
            24,
            print.paper_source,
        ),
        (
            setup.duplex != print.duplex,
            0x1000,
            30,
            print.duplex.map(super::printer_settings::duplex_code),
        ),
    ] {
        if !changed {
            continue;
        }
        if let Some(value) = value {
            patch(name_width + at, &value.to_le_bytes());
            updated_flags |= flag;
        } else {
            updated_flags &= !flag;
        }
    }
    if flags != updated_flags {
        patch(name_width + 8, &updated_flags.to_le_bytes());
    }
    if edits.is_empty() && data[..2] == [0, 0] {
        return Ok(Some(records.into()));
    }
    if let Some((&last_byte, _)) = edits.last_key_value()
        && last_byte >= public_len
    {
        let new_public_len = last_byte + 1;
        let mut mode = data[2..].to_vec();
        let mut pos = data.len() + 4;
        while pos < records.len() {
            let (_, continuation) = next(records, &mut pos)?;
            mode.extend_from_slice(continuation);
        }
        super::printer_settings::extend_public(&mut mode, name_width, public_len, new_public_len);
        for (offset, value) in edits {
            mode[offset] = value;
        }
        return Ok(Some(encode_printer(&mode).into()));
    }
    let mut output = records.to_vec();
    // The reserved Pls word is ignored on read and must be zero on write.
    output[4..6].fill(0);
    let mut pos = 0;
    let mut logical_start = 0;
    while pos < records.len() {
        let payload_start = pos + if pos == 0 { 6 } else { 4 };
        next(records, &mut pos)?;
        let logical_end = logical_start + pos - payload_start;
        for (&logical, &value) in edits.range(logical_start..logical_end) {
            output[payload_start + logical - logical_start] = value;
        }
        logical_start = logical_end;
    }
    Ok(Some(output.into()))
}

fn custom_paper_fields(dimensions: [f32; 2]) -> Result<[u8; 4]> {
    let [width, length] = dimensions.map(custom_paper_units);
    let [w0, w1] = width?.to_le_bytes();
    let [l0, l1] = length?.to_le_bytes();
    Ok([l0, l1, w0, w1])
}

fn custom_paper_units(points: f32) -> Result<i16> {
    let units = (points * 254. / 72.).round();
    if !(1. ..=f32::from(i16::MAX)).contains(&units) || (units * 72. / 254. - points).abs() > 0.001
    {
        return Err("xls の独自用紙寸法は 0.1 mm 単位で指定してください。xlsx では任意の寸法を保存できます。".into());
    }
    Ok(units as i16)
}

fn read_print_header_footer(
    kind: u16,
    data: &[u8],
    print: &mut PrintSettings,
    sheet: &str,
    warnings: &mut Vec<String>,
) {
    let result = match kind {
        0x14 => text(data).map(|value| print.header = value),
        0x15 => text(data).map(|value| print.footer = value),
        0x089c => read_header_footer(data, print),
        _ => unreachable!(),
    };
    if let Err(error) = result {
        warnings.push(format!(
            "{sheet}: XLS のヘッダー・フッターを読み込めません: {error}"
        ));
    }
}

fn read_header_footer(data: &[u8], p: &mut PrintSettings) -> Result<()> {
    if data.len() < 38 || word(data, 0)? != 0x089c {
        return Err("xls HeaderFooter レコードが不正です".into());
    }
    if data[12..28].iter().any(|v| *v != 0) {
        return Ok(());
    }
    let flags = word(data, 28)?;
    let mut at = 38;
    let mut strings = Vec::new();
    for i in 0..4 {
        let count = word(data, 30 + i * 2)? as usize;
        if count > 255 || count > 0 && flags & if i < 2 { 1 } else { 2 } == 0 {
            return Err("xls HeaderFooter 文字数/有効フラグが不正です".into());
        }
        if count == 0 {
            strings.push(String::new());
            continue;
        }
        if word(data, at)? as usize != count {
            return Err("xls HeaderFooter 文字数が一致しません".into());
        }
        let (value, consumed) = header_string(&data[at..])?;
        at += consumed;
        strings.push(value);
    }
    if at != data.len() {
        return Err("xls HeaderFooter レコードの長さが不正です".into());
    }
    p.header_scale_with_doc = flags & 4 != 0;
    p.header_align_with_margins = flags & 8 != 0;
    p.header_footer_variants = if flags & 3 != 0 {
        Some(HeaderFooterVariants {
            different_first: flags & 2 != 0,
            different_odd_even: flags & 1 != 0,
            even_header: strings[0].clone(),
            even_footer: strings[1].clone(),
            first_header: strings[2].clone(),
            first_footer: strings[3].clone(),
            ..Default::default()
        })
    } else {
        None
    };
    Ok(())
}
fn index_phonetic_ranges(ranges: &[PrintArea]) -> [Vec<(u32, u32)>; 256] {
    let mut columns: [Vec<(u32, u32)>; 256] = std::array::from_fn(|_| Vec::new());
    for &(top, left, bottom, right) in ranges {
        for rows in &mut columns[left as usize - 1..right as usize] {
            rows.push((top, bottom));
        }
    }
    columns.map(merge_title_ranges)
}

fn read_phonetic_ranges(b: &[u8], pos: &mut usize, data: &[u8]) -> Result<Vec<PrintArea>> {
    let count = usize::from(word(data, 4)?);
    if count > 8192 {
        return Err("xls のふりがな表示範囲が多すぎます".into());
    }
    let mut refs = data[6..].to_vec();
    while refs.len() < count * 8 {
        let (id, tail) = next(b, pos)?;
        if id != 0x003c || tail.is_empty() {
            return Err("xls のふりがな表示範囲が途切れています".into());
        }
        refs.extend_from_slice(tail);
    }
    refs.chunks_exact(8)
        .take(count)
        .map(|item| {
            let [top, bottom, left, right] =
                [0, 2, 4, 6].map(|at| u32::from(u16::from_le_bytes([item[at], item[at + 1]])) + 1);
            if top > bottom || left > right || right > 256 {
                return Err("xls のふりがな表示範囲が不正です".into());
            }
            Ok((top, left, bottom, right))
        })
        .collect()
}

pub(super) fn write_phonetic_visibility(sheet: &Sheet, font_id: u16, out: &mut Vec<u8>) -> Result<()> {
    let mut cells: Vec<_> = sheet
        .cells
        .iter()
        .filter(|(_, cell)| cell.shows_current_phonetic())
        .filter_map(|(address, _)| parse_address(address))
        .collect();
    let mut ranges = coalesce_phonetic_cells(&mut cells);
    if ranges.len() > 8192 {
        for (row, col) in &mut cells {
            std::mem::swap(row, col);
        }
        let transposed = coalesce_phonetic_cells(&mut cells);
        if transposed.len() < ranges.len() {
            ranges = transposed
                .into_iter()
                .map(|(top, left, bottom, right)| (left, top, right, bottom))
                .collect();
        }
    }
    if ranges.is_empty() && sheet.phonetic_defaults.is_none() {
        return Ok(());
    }
    if ranges.len() > 8192 {
        return Err("xls のふりがな表示範囲が多すぎます".into());
    }
    let flags = sheet.phonetic_defaults.as_ref().map_or(3, |defaults| defaults.flags);
    let mut data = Vec::with_capacity(6 + ranges.len() * 8);
    data.extend_from_slice(&font_id.to_le_bytes());
    data.extend_from_slice(&flags.to_le_bytes());
    data.extend_from_slice(&(ranges.len() as u16).to_le_bytes());
    for (top, left, bottom, right) in ranges {
        for index in [top, bottom, left, right] {
            data.extend_from_slice(&((index - 1) as u16).to_le_bytes());
        }
    }
    for (index, bytes) in data.chunks(8224).enumerate() {
        let id = if index == 0 { PHONETIC_INFO } else { 0x003c };
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(bytes);
    }
    Ok(())
}

fn coalesce_phonetic_cells(cells: &mut [(u32, u32)]) -> Vec<PrintArea> {
    cells.sort_unstable();
    let mut ranges: Vec<PrintArea> = Vec::new();
    for &(row, col) in cells.iter() {
        if let Some(last) = ranges
            .last_mut()
            .filter(|last| last.0 == row && last.3 + 1 == col)
        {
            last.3 = col;
        } else {
            ranges.push((row, col, row, col));
        }
    }
    ranges.sort_unstable_by_key(|&(top, left, _, right)| (left, right, top));
    let mut merged: Vec<PrintArea> = Vec::new();
    for (top, left, bottom, right) in ranges {
        if let Some(last) = merged
            .last_mut()
            .filter(|last| last.1 == left && last.3 == right && last.2 + 1 == top)
        {
            last.2 = bottom;
        } else {
            merged.push((top, left, bottom, right));
        }
    }
    merged
}

pub(super) fn write_header_footer(sheet: &Sheet, out: &mut Vec<u8>) -> Result<()> {
    let p = &sheet.print;
    let variants = p.header_footer_variants.clone().unwrap_or_default();
    let (even_header, even_footer) = if variants.different_odd_even {
        variants.even_text(p)
    } else {
        (variants.even_header.as_str(), variants.even_footer.as_str())
    };
    let values = [
        even_header,
        even_footer,
        &variants.first_header,
        &variants.first_footer,
    ];
    let mut payload = vec![0u8; 38];
    payload[..2].copy_from_slice(&0x089cu16.to_le_bytes());
    let flags = u16::from(variants.different_odd_even)
        | (u16::from(variants.different_first) << 1)
        | (u16::from(p.header_scale_with_doc) << 2)
        | (u16::from(p.header_align_with_margins) << 3);
    payload[28..30].copy_from_slice(&flags.to_le_bytes());
    for (i, text) in values.into_iter().enumerate() {
        let text = crate::header_footer::field_codes(text);
        let units = text.encode_utf16().collect::<Vec<_>>();
        if units.len() > 255 {
            return Err("xls 先頭/偶数ヘッダーはUTF-16で255文字以内です".into());
        }
        if !units.is_empty()
            && !(if i < 2 {
                variants.different_odd_even
            } else {
                variants.different_first
            })
        {
            return Err("xls では無効な先頭/偶数ヘッダーの文字を保持できません。有効にするか、xlsxで保存してください。".into());
        }
        payload[30 + i * 2..32 + i * 2].copy_from_slice(&(units.len() as u16).to_le_bytes());
        if !units.is_empty() {
            payload.extend((units.len() as u16).to_le_bytes());
            payload.push(1);
            for unit in units {
                payload.extend(unit.to_le_bytes());
            }
        }
    }
    out.extend(0x089cu16.to_le_bytes());
    out.extend((payload.len() as u16).to_le_bytes());
    out.extend(payload);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn xls_writes_new_header_images_and_removes_existing_ones() {
        use image::ImageEncoder;
        let mut data = Vec::new();
        let mut seed = 1234u32;
        let input: Vec<u8> = (0..128 * 64 * 3)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 24) as u8
            })
            .collect();
        image::codecs::png::PngEncoder::new(&mut data)
            .write_image(&input, 128, 64, image::ExtendedColorType::Rgb8)
            .unwrap();
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let sheet = &mut sheets[0];
        sheet.ensure_cell(1, 1).input = "画像".into();
        sheet.print.header = "&C&G".into();
        sheet.header_images.insert(
            "CH".into(),
            HeaderImageEdit {
                data: data.clone().into(),
                width: 84.,
                height: 33.,
                rotation: 90.,
                crop: [0, -16384, 8192, 0],
                flip: [false, true],
            },
        );
        let mut second = Sheet::new("別のシート");
        second.ensure_cell(1, 1).input = "同じ画像".into();
        second.print.footer = "&R&G".into();
        second.header_images.insert(
            "RF".into(),
            HeaderImageEdit {
                data: data.clone().into(),
                width: 36.,
                height: 21.,
                rotation: 0.,
                crop: [0; 4],
                flip: [true, false],
            },
        );
        sheets.push(second);
        let path = std::env::temp_dir().join(format!(
            "wxele-xls-author-header-images-{}.xls",
            std::process::id()
        ));
        let checked = (|| -> Result<()> {
            crate::formats::save(&mut doc, &path)?;
            doc = crate::formats::open(&path)?;
            assert!(doc.xls_header_picture_groups.len() > 1);
            let image_store: Vec<u8> = doc
                .xls_header_picture_groups
                .iter()
                .flat_map(|fragment| fragment[14..].iter().copied())
                .collect();
            let location: Vec<_> = image_store
                .windows(data.len())
                .enumerate()
                .filter_map(|(offset, bytes)| (bytes == data.as_slice()).then_some(offset))
                .collect();
            let [offset] = location.as_slice() else {
                panic!("expected one embedded image")
            };
            // The FBSE reference count precedes the image record and its UID.
            assert_eq!(&image_store[offset - 37..offset - 33], &2u32.to_le_bytes());
            let Content::Sheets(sheets) = &mut doc.content else {
                unreachable!()
            };
            let raw = &sheets[0].xls_header_pictures;
            let images = header_pictures::convert(&doc.xls_header_picture_groups, raw).unwrap();
            let [(slot, image)] = images.as_slice() else {
                panic!()
            };
            assert_eq!(slot, "CH");
            assert_eq!(image.data.as_ref(), &data);
            assert_eq!([image.width, image.height, image.rotation], [84., 33., 90.]);
            assert_eq!(image.crop, [0, -16384, 8192, 0]);
            assert_eq!(image.flip, [false, true]);
            let second = header_pictures::convert(
                &doc.xls_header_picture_groups,
                &sheets[1].xls_header_pictures,
            )
            .unwrap();
            let [(slot, image)] = second.as_slice() else {
                panic!()
            };
            assert_eq!(slot, "RF");
            assert_eq!([image.width, image.height], [36., 21.]);
            assert_eq!(image.flip, [true, false]);
            // The marker can be removed by text editing while the image
            // remains available in the original BIFF drawing.
            sheets[0].print.header.clear();
            assert!(crate::formats::xlsx_header_images::remove(
                &mut sheets[0],
                None,
                &doc.xls_header_picture_groups,
                crate::formats::xlsx_header_images::Variant::Ordinary,
                false,
                1
            )?);
            crate::formats::save(&mut doc, &path)?;
            doc = crate::formats::open(&path)?;
            assert!(!doc.xls_header_picture_groups.is_empty());
            let Content::Sheets(sheets) = &mut doc.content else {
                unreachable!()
            };
            assert!(sheets[0].xls_header_pictures.is_empty());
            let retained = header_pictures::convert(
                &doc.xls_header_picture_groups,
                &sheets[1].xls_header_pictures,
            )
            .unwrap();
            assert_eq!(retained[0].0, "RF");
            assert_eq!([retained[0].1.width, retained[0].1.height], [36., 21.]);
            assert!(crate::formats::xlsx_header_images::remove(
                &mut sheets[1],
                None,
                &doc.xls_header_picture_groups,
                crate::formats::xlsx_header_images::Variant::Ordinary,
                true,
                2
            )?);
            crate::formats::save(&mut doc, &path)?;
            let reopened = crate::formats::open(&path)?;
            assert!(reopened.xls_header_picture_groups.is_empty());
            let Content::Sheets(sheets) = &reopened.content else {
                unreachable!()
            };
            assert!(sheets[0].xls_header_pictures.is_empty());
            Ok(())
        })();
        let _ = std::fs::remove_file(path);
        checked.unwrap();
    }

    #[test]
    fn xls_header_picture_records_survive_native_save_and_reopen() {
        use image::ImageEncoder;
        let art = |flags: u16, id: u16, bytes: &[u8]| {
            [
                flags.to_le_bytes().as_slice(),
                id.to_le_bytes().as_slice(),
                (bytes.len() as u32).to_le_bytes().as_slice(),
                bytes,
            ]
            .concat()
        };
        let record = |flags, bytes: &[u8]| {
            let mut payload = vec![0; 14];
            payload[..2].copy_from_slice(&HF_PICTURE.to_le_bytes());
            payload[12] = flags;
            payload.extend_from_slice(bytes);
            payload
        };
        let mut png = vec![0; 17];
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(
                &[195, 36, 64, 255, 39, 177, 91, 255, 30, 83, 196, 255],
                3,
                1,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        let mut entry = vec![0; 36];
        entry.extend(art(0x6e00, 0xf01e, &png));
        let store = art(0x1f, 0xf001, &art(0x62, 0xf007, &entry));
        let group = record(2, &art(0x0f, 0xf000, &store));
        let shape_props = [
            0, 1, 0, 0, 0xff, 0xff, 2, 1, 0x55, 0x55, 0, 0, 4, 65, 1, 0, 0, 0, 128, 131, 6, 0, 0,
            0, b'C', 0, b'H', 0, 0, 0,
        ];
        let mut shape = art(0x4b2, 0xf00a, &[1, 4, 0, 0, 0x40, 0x0a, 0, 0]);
        shape.extend(art(0x43, 0xf00b, &shape_props));
        shape.extend(art(0, 0xf010, &[80, 0, 0, 0, 40, 0, 0, 0]));
        let drawing = art(0x0f, 0xf002, &art(0x0f, 0xf003, &art(0x0f, 0xf004, &shape)));
        let pictures = vec![record(1, &drawing[..17]), record(5, &drawing[17..])];
        let mut doc = Document::new(Kind::Spreadsheet);
        doc.xls_header_picture_groups = vec![group.clone()];
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].xls_header_pictures = pictures.clone();
        sheets[0].print.header = "&C&G".into();
        let path = std::env::temp_dir().join(format!(
            "wxele-xls-header-picture-records-{}.xls",
            std::process::id()
        ));
        let converted = path.with_extension("xlsx");
        let returned = path.with_file_name(format!(
            "wxele-xls-returned-header-picture-{}.xls",
            std::process::id()
        ));
        let checked = (|| -> Result<()> {
            for _ in 0..2 {
                crate::formats::save(&mut doc, &path)?;
                doc = crate::formats::open(&path)?;
                assert_eq!(doc.xls_header_picture_groups, std::slice::from_ref(&group));
                let Content::Sheets(sheets) = &mut doc.content else {
                    unreachable!()
                };
                assert_eq!(sheets[0].xls_header_pictures, pictures);
                assert_eq!(sheets[0].print.header, "&C&G");
                sheets[0].ensure_cell(1, 1).input = "東京".into();
            }
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            assert_eq!(sheets[0].cell(1, 1).unwrap().input, "東京");
            let verify_header_pixels = |document: &Document, pixels: &[u8]| -> Result<()> {
                let pages = crate::layout::print_pages_for(
                    document,
                    &mut crate::layout::TextEngine::default(),
                    crate::layout::PrintScope::Workbook,
                )?;
                assert!(pages[0].draws.iter().any(|draw| matches!(draw,
                    crate::layout::Draw::Image { w, h, x, image, .. }
                        if (*w - 60.).abs() < 0.01 && (*h - 30.).abs() < 0.01
                            && (*x + *w / 2. - pages[0].width / 2.).abs() < 0.01
                            && image.width == 2 && image.height == 2
                            && image.pixels.chunks_exact(4).zip(pixels.chunks_exact(4))
                                .all(|(actual, expected)| actual == expected
                                    || actual[3] == 0 && expected[3] == 0)
                )));
                Ok(())
            };
            let verify_header = |document: &Document| {
                verify_header_pixels(
                    document,
                    &[0, 0, 0, 0, 0, 0, 0, 0, 30, 83, 196, 255, 39, 177, 91, 255],
                )
            };
            verify_header(&doc)?;
            let mut unsupported = doc.clone();
            let Content::Sheets(sheets) = &mut unsupported.content else {
                unreachable!()
            };
            // A missing continuation must not produce an XLSX with only some images.
            sheets[0].xls_header_pictures.pop();
            assert!(
                crate::formats::save(&mut unsupported, &converted)
                    .unwrap_err()
                    .contains("ヘッダー／フッター画像")
            );
            assert!(!converted.exists());
            crate::formats::save(&mut doc, &converted)?;
            assert!(doc.xls_header_picture_groups.is_empty());
            let package = doc.package.as_ref().unwrap();
            let vml = package
                .parts
                .keys()
                .find(|part| part.ends_with(".vml"))
                .unwrap();
            let root = package.get(vml)?;
            let shape = root.child("shape").unwrap();
            assert!(shape.attr("style").unwrap().contains("flip:x"));
            assert_eq!(
                shape.child("imagedata").unwrap().attr("cropleft"),
                Some("21845f")
            );
            assert_eq!(
                shape.child("imagedata").unwrap().attr("croptop"),
                Some("-65536f")
            );
            verify_header(&doc)?;
            let mut reopened = crate::formats::open(&converted)?;
            verify_header(&reopened)?;
            let mut unsupported = reopened.clone();
            let source = std::sync::Arc::make_mut(unsupported.package.as_mut().unwrap());
            let vml = source
                .parts
                .keys()
                .find(|part| part.ends_with(".vml"))
                .unwrap()
                .clone();
            let mut drawing = source.get(&vml)?;
            drawing.child_mut("shape").unwrap().set("stroked", "true");
            source.put(&vml, &drawing);
            assert!(
                crate::formats::save(&mut unsupported, &returned)
                    .unwrap_err()
                    .contains("ヘッダー／フッター画像")
            );
            assert!(!returned.exists());
            let source = std::sync::Arc::make_mut(reopened.package.as_mut().unwrap());
            let mut drawing = source.get(&vml)?;
            let shape = drawing.child_mut("shape").unwrap();
            shape.set("style", "POSITION:absolute; margin-left:0.0pt; margin-top:0pt; Width:60pt; Height:30pt; flip: X");
            let data = shape.child_mut("imagedata").unwrap();
            let relation = data.attr("o:relid").unwrap().to_owned();
            data.remove_attribute("o:relid");
            data.set("xmlns:office", "urn:schemas-microsoft-com:office:office");
            data.set("office:relid", &relation);
            data.set("grayscale", " False ");
            data.set("bilevel", "0");
            data.set("croptop", "-100%");
            data.set("cropleft", "0.3333282470703125");
            shape
                .children
                .insert(0, crate::formats::Node::Text("\n    ".into()));
            shape
                .children
                .push(crate::formats::Node::Text("\n  ".into()));
            source.put(&vml, &drawing);
            verify_header(&reopened)?;
            for (effect, value) in [
                ("grayscale", "true"),
                ("bilevel", "true"),
                ("chromakey", "#1e53c4"),
                ("filled", "true"),
                ("fill-element", "t"),
            ] {
                use image::Pixel;
                let mut effected = reopened.clone();
                let source = std::sync::Arc::make_mut(effected.package.as_mut().unwrap());
                let mut drawing = source.get(&vml)?;
                let shape = drawing.child_mut("shape").unwrap();
                if effect == "filled" {
                    shape.set(effect, value);
                    shape.set("fillcolor", "#ff0088");
                } else if effect == "fill-element" {
                    shape.set("filled", "f");
                    shape.set("fillcolor", "#ff0000");
                    shape.push(
                        shape
                            .new_child("fill")
                            .with("on", value)
                            .with("type", "solid")
                            .with("color", "#ff0088"),
                    );
                } else {
                    shape.child_mut("imagedata").unwrap().set(effect, value);
                }
                source.put(&vml, &drawing);
                let gray = |rgb| image::Rgb::<u8>(rgb).to_luma().0[0];
                let (first, second) = if effect == "bilevel" {
                    (0, 255)
                } else {
                    (gray([30, 83, 196]), gray([39, 177, 91]))
                };
                let mut pixels = [
                    0, 0, 0, 0, 0, 0, 0, 0, first, first, first, 255, second, second, second, 255,
                ];
                if effect == "chromakey" {
                    pixels[8..].copy_from_slice(&[0, 0, 0, 0, 39, 177, 91, 255]);
                } else if matches!(effect, "filled" | "fill-element") {
                    pixels = [
                        255, 0, 136, 255, 255, 0, 136, 255, 30, 83, 196, 255, 39, 177, 91, 255,
                    ];
                }
                verify_header_pixels(&effected, &pixels)?;
                crate::formats::save(&mut effected, &returned)?;
                verify_header_pixels(&crate::formats::open(&returned)?, &pixels)?;
            }
            crate::formats::save(&mut reopened, &returned)?;
            verify_header(&crate::formats::open(&returned)?)?;
            Ok(())
        })();
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(converted);
        let _ = std::fs::remove_file(returned);
        checked.unwrap();
    }

    #[test]
    fn imported_xls_left_margin_matches_the_print_settings_summary() {
        let mut book = Vec::new();
        rec(&mut book, 0x0809, &[0, 6, 5, 0]);
        let pointer = book.len() + 4;
        rec(&mut book, 0x0085, &[0, 0, 0, 0, 0, 0, 1, 0, b'S']);
        rec(&mut book, 0x000a, &[]);
        let offset = book.len() as u32;
        book[pointer..pointer + 4].copy_from_slice(&offset.to_le_bytes());
        rec(&mut book, 0x0809, &[0, 6, 16, 0]);
        rec(&mut book, 0x0026, &0.875f64.to_le_bytes());
        rec(&mut book, 0x0027, &0.625f64.to_le_bytes());
        rec(&mut book, 0x000a, &[]);
        let mut sheets = [Sheet::new("S")];
        read(&book, &mut sheets).unwrap();
        assert_eq!(sheets[0].print.margin, 63.);
        let margins = sheets[0].print.page_margins();
        assert_eq!((margins.left, margins.right), (63., 45.));
    }

    #[test]
    fn phonetic_visibility_coalesces_consecutive_rows_without_covering_gaps() {
        let mut sheet = Sheet::new("S");
        for row in (1..=8193).chain([8195]) {
            let cell = sheet.ensure_cell(row, 1);
            cell.input = "東京".into();
            cell.original_input = Some(cell.input.clone());
            cell.phonetic_text = Some("とうきょう".into());
            cell.show_phonetic = true;
        }
        let mut records = Vec::new();
        write_phonetic_visibility(&sheet, 0, &mut records).unwrap();
        let mut pos = 0;
        let (id, payload) = next(&records, &mut pos).unwrap();
        assert_eq!(id, PHONETIC_INFO);
        assert_eq!(
            read_phonetic_ranges(&records, &mut pos, payload).unwrap(),
            [(1, 1, 8193, 1), (8195, 1, 8195, 1)]
        );
    }

    #[test]
    fn alternating_phonetics_fit_xls_range_limit_without_enabling_gaps() {
        let mut sheet = Sheet::new("S");
        for row in 1..=9000 {
            for col in 1..=2 {
                let cell = sheet.ensure_cell(row, col);
                cell.input = "山".into();
                cell.original_input = Some(cell.input.clone());
                cell.phonetic_text = Some("やま".into());
                cell.show_phonetic = col == 1 || row % 2 == 1;
            }
        }
        let mut records = Vec::new();
        write_phonetic_visibility(&sheet, 0, &mut records).unwrap();
        let mut pos = 0;
        let (id, payload) = next(&records, &mut pos).unwrap();
        assert_eq!(id, PHONETIC_INFO);
        let ranges = read_phonetic_ranges(&records, &mut pos, payload).unwrap();
        assert_eq!(pos, records.len());
        assert_eq!(ranges.len(), 4501);
        let columns = index_phonetic_ranges(&ranges);
        assert_eq!(columns[0], [(1, 9000)]);
        assert!(
            columns[1]
                .iter()
                .copied()
                .eq((1..=9000).step_by(2).map(|row| (row, row)))
        );
        assert!(columns[2..].iter().all(Vec::is_empty));
    }

    #[test]
    fn phonetic_visibility_index_merges_overlaps_without_filling_gaps() {
        let columns =
            index_phonetic_ranges(&[(7, 2, 8, 2), (2, 1, 4, 2), (4, 2, 6, 3), (10, 2, 10, 2)]);
        assert_eq!(columns[0], [(2, 4)]);
        assert_eq!(columns[1], [(2, 8), (10, 10)]);
        assert_eq!(columns[2], [(4, 6)]);
        assert!(columns[3].is_empty());
    }

    #[test]
    fn biff_column_geometry_uses_the_normal_style_font() {
        let mut book = Vec::new();
        rec(&mut book, 0x0809, &[0, 6, 5, 0]);
        for (name, twips) in [("Calibri", 220_u16), ("Fira Sans", 600)] {
            let mut font = vec![0; 16];
            font[..2].copy_from_slice(&twips.to_le_bytes());
            font[14] = name.len() as u8;
            font.extend_from_slice(name.as_bytes());
            rec(&mut book, 0x0031, &font);
        }
        let mut normal = [0; 20];
        normal[0] = 1;
        normal[4] = 4;
        rec(&mut book, 0x00e0, &normal);
        let pointer = book.len() + 4;
        rec(&mut book, 0x0085, &[0, 0, 0, 0, 0, 0, 1, 0, b'S']);
        rec(&mut book, 0x000a, &[]);
        let offset = book.len() as u32;
        book[pointer..pointer + 4].copy_from_slice(&offset.to_le_bytes());
        rec(&mut book, 0x0809, &[0, 6, 16, 0]);
        rec(&mut book, 0x0055, &[10, 0]);
        rec(&mut book, 0x007d, &[0, 0, 0, 0, 0, 8, 0, 0, 1, 0, 0, 0]);
        rec(&mut book, 0x000a, &[]);
        let mut sheets = [Sheet::new("S")];
        read(&book, &mut sheets).unwrap();
        let digit = super::super::xlsx::normal_font_digit_width("Fira Sans", 30., false, false);
        assert!(digit > 14.);
        assert_eq!(sheets[0].stored_column_width(1), 0.);
        assert_eq!(sheets[0].widths[&1], ((8. * digit + 5.) * 0.75) as f32);
        assert_eq!(
            sheets[0].default_column_width,
            ((10. * digit + 5.) * 0.75) as f32
        );
    }

    #[test]
    fn colinfo_phonetic_default_survives_as_cell_visibility() {
        let mut book = Vec::new();
        rec(&mut book, 0x0809, &[0, 6, 5, 0]);
        let mut font = vec![0; 16];
        font[..2].copy_from_slice(&180u16.to_le_bytes());
        font[14] = 4;
        font.extend_from_slice(b"Base");
        rec(&mut book, 0x0031, &font);
        font[16..].copy_from_slice(b"Ruby");
        rec(&mut book, 0x0031, &font);
        rec(&mut book, 0x00e0, &[0; 20]);
        let pointer = book.len() + 4;
        rec(&mut book, 0x0085, &[0, 0, 0, 0, 0, 0, 1, 0, b'S']);
        rec(&mut book, 0x000a, &[]);
        let offset = book.len() as u32;
        book[pointer..pointer + 4].copy_from_slice(&offset.to_le_bytes());
        rec(&mut book, 0x0809, &[0, 6, 16, 0]);
        rec(&mut book, 0x007d, &[0, 0, 0, 0, 0, 8, 0, 0, 8, 0, 0, 0]);
        rec(&mut book, PHONETIC_INFO, &[0, 0, 6, 0, 0, 0]);
        rec(&mut book, 0x000a, &[]);
        let mut sheets = [Sheet::new("S")];
        for col in 1..=2 {
            let cell = sheets[0].ensure_cell(1, col);
            cell.input = "東京".into();
            cell.original_input = Some(cell.input.clone());
            cell.phonetic_text = Some("とうきょう".into());
        }
        // An explicit cell font and alignment take precedence over the sheet defaults.
        sheets[0].ensure_cell(1, 2).xls_phonetic_extension = Some(
            [1u16, 12, 1, 3, 0, 1, 1, 0x3068]
                .into_iter()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
                .into(),
        );
        sheets[0].ensure_cell(1, 2).phonetic_type = Some(crate::model::PhoneticType::NoConversion);
        sheets[0].ensure_cell(1, 2).phonetic_alignment =
            Some(crate::model::PhoneticAlignment::Center);
        read(&book, &mut sheets).unwrap();
        assert!(sheets[0].cell(1, 1).unwrap().show_phonetic);
        assert!(!sheets[0].cell(1, 2).unwrap().show_phonetic);
        let font = sheets[0]
            .cell(1, 1)
            .unwrap()
            .phonetic_font
            .as_ref()
            .unwrap();
        assert_eq!((font.font.as_str(), font.size), ("Base", 9.));
        assert_eq!(
            sheets[0].cell(1, 1).unwrap().phonetic_type,
            Some(crate::model::PhoneticType::Hiragana)
        );
        assert_eq!(
            sheets[0].cell(1, 1).unwrap().phonetic_alignment,
            Some(crate::model::PhoneticAlignment::Left)
        );
        let font = sheets[0]
            .cell(1, 2)
            .unwrap()
            .phonetic_font
            .as_ref()
            .unwrap();
        assert_eq!((font.font.as_str(), font.size), ("Ruby", 9.));
        assert_eq!(
            sheets[0].cell(1, 2).unwrap().phonetic_type,
            Some(crate::model::PhoneticType::NoConversion)
        );
        assert_eq!(
            sheets[0].cell(1, 2).unwrap().phonetic_alignment,
            Some(crate::model::PhoneticAlignment::Center)
        );
        let mut records = Vec::new();
        write_phonetic_visibility(&sheets[0], 0, &mut records).unwrap();
        let mut pos = 0;
        let (id, payload) = next(&records, &mut pos).unwrap();
        assert_eq!(id, PHONETIC_INFO);
        assert_eq!(
            read_phonetic_ranges(&records, &mut pos, payload).unwrap(),
            [(1, 1, 1, 1)]
        );
        let defaults = sheets[0].phonetic_defaults.clone().unwrap();
        sheets[0].cells.clear();
        let mut doc = crate::model::Document::new(crate::model::Kind::Spreadsheet);
        doc.content = crate::model::Content::Sheets(Vec::from(sheets));
        let path = std::env::temp_dir().join(format!(
            "wxele-phonetic-sheet-defaults-{}.xls",
            crate::model::new_chart_id()
        ));
        crate::formats::save(&mut doc, &path).unwrap();
        let reopened = crate::formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let crate::model::Content::Sheets(sheets) = reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].phonetic_defaults.as_ref(), Some(&defaults));
    }

    #[test]
    fn adjacent_break_records_are_classified_by_their_combined_span() {
        let bytes = |last: u16| {
            [2u16, 3, 0, 127, 3, 128, last]
                .into_iter()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        };
        assert_eq!(read_breaks(&bytes(255), false).unwrap(), (vec![3], vec![]));
        assert_eq!(
            read_breaks(&bytes(256), false).unwrap(),
            (
                vec![],
                vec![PartialPageBreak {
                    position: 3,
                    first: 1,
                    last: 257
                },]
            )
        );
    }
    fn rec(out: &mut Vec<u8>, id: u16, b: &[u8]) {
        out.extend(id.to_le_bytes());
        out.extend((b.len() as u16).to_le_bytes());
        out.extend(b);
    }

    #[test]
    fn xls_no_orientation_flag_uses_portrait_even_with_linked_landscape_printer() {
        let device = PrintSettings {
            paper: "Letter".into(),
            landscape: true,
            copies: 5,
            ..Default::default()
        };
        let printer = encode_printer(&portable_printer_mode(&device).unwrap());
        for (flags, landscape) in [(0x0040u16, false), (0x0002, false), (0x0000, true)] {
            let mut setup = [0; 34];
            setup[..2].copy_from_slice(&9u16.to_le_bytes());
            setup[2..4].copy_from_slice(&100u16.to_le_bytes());
            setup[10..12].copy_from_slice(&flags.to_le_bytes());
            setup[32..34].copy_from_slice(&3u16.to_le_bytes());

            let sheet = Sheet::new("S");
            let chart = embedded_chart_page_setup(
                &[(PLS, &printer[4..]), (0x00a1, &setup)],
                &sheet,
                &mut Vec::new(),
            )
            .unwrap()
            .setup
            .unwrap();
            let mut book = Vec::new();
            rec(&mut book, 0x0809, &[0, 6, 5, 0]);
            let pointer = book.len() + 4;
            rec(&mut book, 0x0085, &[0, 0, 0, 0, 0, 0, 1, 0, b'S']);
            rec(&mut book, 0x000a, &[]);
            let offset = book.len() as u32;
            book[pointer..pointer + 4].copy_from_slice(&offset.to_le_bytes());
            rec(&mut book, 0x0809, &[0, 6, 16, 0]);
            book.extend_from_slice(&printer);
            rec(&mut book, 0x00a1, &setup);
            rec(&mut book, 0x000a, &[]);
            let mut sheets = [sheet];
            read(&book, &mut sheets).unwrap();
            for settings in [&sheets[0].print, &chart] {
                assert_eq!(settings.landscape, landscape);
                assert_eq!(settings.paper, "A4");
                assert_eq!(settings.copies, 3);
            }
        }
    }

    #[test]
    fn invalid_setup_copies_do_not_schedule_a_large_print_job() {
        for (stored, expected) in [(0u16, 1), (32_767, 32_767), (32_768, 1), (65_535, 1)] {
            let mut setup = [0; 34];
            setup[..2].copy_from_slice(&9u16.to_le_bytes());
            setup[32..34].copy_from_slice(&stored.to_le_bytes());
            let sheet = Sheet::new("S");
            let mut warnings = Vec::new();
            let chart =
                embedded_chart_page_setup(&[(0xa1, &setup)], &sheet, &mut warnings).unwrap();
            assert_eq!(chart.setup.unwrap().copies, expected);
            assert_eq!(warnings.len(), usize::from(stored > 32_767));

            let mut book = Vec::new();
            rec(&mut book, 0x0809, &[0, 6, 5, 0]);
            let pointer = book.len() + 4;
            rec(&mut book, 0x0085, &[0, 0, 0, 0, 0, 0, 1, 0, b'S']);
            rec(&mut book, 0x000a, &[]);
            let offset = book.len() as u32;
            book[pointer..pointer + 4].copy_from_slice(&offset.to_le_bytes());
            rec(&mut book, 0x0809, &[0, 6, 16, 0]);
            rec(&mut book, 0x00a1, &setup);
            rec(&mut book, 0x000a, &[]);
            let mut sheets = [sheet];
            let (_, _, _, _, warnings, _, _, _, _) = read(&book, &mut sheets).unwrap();
            assert_eq!(sheets[0].print.copies, expected);
            assert_eq!(warnings.len(), usize::from(stored > 32_767));
            sheets[0].print.copies = stored;
            assert_eq!(
                write(&sheets[0], false, &mut Vec::new()).is_ok(),
                (1..=32_767).contains(&stored)
            );
        }
    }

    #[test]
    fn missing_setup_copies_use_linked_printer_without_changing_sheet_stock() {
        let printer_settings = PrintSettings {
            paper: "Letter".into(),
            landscape: true,
            copies: 5,
            print_dpi: [Some(600); 2],
            ..Default::default()
        };
        let printer = encode_printer(&portable_printer_mode(&printer_settings).unwrap());
        for (stored, expected) in [(0u16, 5), (1, 1), (32_768, 1)] {
            let mut setup = [0; 34];
            setup[..2].copy_from_slice(&9u16.to_le_bytes());
            setup[2..4].copy_from_slice(&100u16.to_le_bytes());
            setup[10..12].copy_from_slice(&2u16.to_le_bytes());
            setup[12..14].copy_from_slice(&300u16.to_le_bytes());
            setup[32..34].copy_from_slice(&stored.to_le_bytes());
            let sheet = Sheet::new("S");
            let chart = embedded_chart_page_setup(
                &[(PLS, &printer[4..]), (0x00a1, &setup)],
                &sheet,
                &mut Vec::new(),
            )
            .unwrap()
            .setup
            .unwrap();

            let mut book = Vec::new();
            rec(&mut book, 0x0809, &[0, 6, 5, 0]);
            let pointer = book.len() + 4;
            rec(&mut book, 0x0085, &[0, 0, 0, 0, 0, 0, 1, 0, b'S']);
            rec(&mut book, 0x000a, &[]);
            let offset = book.len() as u32;
            book[pointer..pointer + 4].copy_from_slice(&offset.to_le_bytes());
            rec(&mut book, 0x0809, &[0, 6, 16, 0]);
            book.extend_from_slice(&printer);
            rec(&mut book, 0x00a1, &setup);
            rec(&mut book, 0x000a, &[]);
            let mut sheets = [sheet];
            let (_, _, _, _, warnings, _, _, _, _) = read(&book, &mut sheets).unwrap();
            assert_eq!(warnings.len(), usize::from(stored > 32_767));
            for settings in [&sheets[0].print, &chart] {
                assert_eq!(settings.copies, expected);
                assert_eq!(settings.paper, "A4");
                assert!(!settings.landscape);
                assert_eq!(settings.print_dpi, [Some(300), None]);
            }

            let mut doc = Document::new(Kind::Spreadsheet);
            sheets[0].ensure_cell(1, 1).input = "印刷対象".into();
            doc.content = Content::Sheets(sheets.into());
            doc.recalculate();
            let path = std::env::temp_dir().join(format!("wxele-linked-copies-{}.xls", new_chart_id()));
            crate::formats::save(&mut doc, &path).unwrap();
            let reopened = crate::formats::open(&path).unwrap();
            std::fs::remove_file(path).unwrap();
            let pages = crate::layout::print_pages_for(
                &reopened,
                &mut crate::layout::TextEngine::default(),
                crate::layout::PrintScope::Sheet(0),
            )
            .unwrap();
            assert_eq!(pages.len(), 1);
            assert!(pages[0].draws.iter().any(|draw| {
                matches!(draw, crate::layout::Draw::SheetPrintCopies(count) if *count == expected)
            }));
        }
    }
    #[test]
    fn header_strings_ignore_reserved_flags_and_preserve_unicode() {
        assert_eq!(text(&[1, 0, 0xfe, 0xe9]).unwrap(), "é");
        assert_eq!(text(&[2, 0, 0xff, 0x3d, 0xd8, 0x42, 0xde]).unwrap(), "🙂");
        assert!(text(&[1, 0, 1, 0x3d, 0xd8]).is_err());
        assert!(text(&[1, 0, 0, b'A', b'B']).is_err());
        assert_eq!(text(&[0, 0]).unwrap(), "");
        let mut payload = vec![0; 38];
        payload[..2].copy_from_slice(&0x089cu16.to_le_bytes());
        payload[28] = 1;
        payload[30] = 2;
        payload.extend([2, 0, 0xff, 0x3d, 0xd8, 0x42, 0xde]);
        let mut settings = PrintSettings::default();
        read_header_footer(&payload, &mut settings).unwrap();
        assert_eq!(settings.header_footer_variants.unwrap().even_header, "🙂");
    }
    #[test]
    fn xls_resolves_reserved_stock_and_preserves_explicit_private_stock() {
        let printer = encode_printer(&portable_printer_mode(&PrintSettings::default()).unwrap());
        for (stock, records, expected, warns) in [
            (119u16, &[][..], "Letter", true),
            (119, printer.as_slice(), "A4", false),
            (300, &[][..], "OOXML:300", true),
            (300, printer.as_slice(), "OOXML:300", true),
        ] {
            let mut book = Vec::new();
            rec(&mut book, 0x0809, &[0, 6, 5, 0]);
            let pointer = book.len() + 4;
            rec(&mut book, 0x0085, &[0, 0, 0, 0, 0, 0, 1, 0, b'S']);
            rec(&mut book, 0x000a, &[]);
            let offset = book.len() as u32;
            book[pointer..pointer + 4].copy_from_slice(&offset.to_le_bytes());
            rec(&mut book, 0x0809, &[0, 6, 16, 0]);
            book.extend_from_slice(records);
            let mut setup = [0; 34];
            setup[..2].copy_from_slice(&stock.to_le_bytes());
            setup[2..4].copy_from_slice(&100u16.to_le_bytes());
            setup[10..12].copy_from_slice(&2u16.to_le_bytes());
            rec(&mut book, 0x00a1, &setup);
            rec(&mut book, 0x000a, &[]);

            let mut sheets = [Sheet::new("S")];
            let (_, _, _, _, warnings, _, _, _, _) = read(&book, &mut sheets).unwrap();
            assert_eq!(sheets[0].print.paper, expected);
            assert_eq!(
                warnings
                    .iter()
                    .any(|warning| warning.contains(&format!("OOXML:{stock}"))),
                warns
            );
            if let Some([width, height]) = crate::paper::dimensions(expected) {
                assert_eq!(sheets[0].print.size(), (width, height));
            } else {
                assert!(sheets[0].print.custom_paper.is_none());
                assert!(sheets[0].print.size().0.is_nan());
                sheets[0].print.duplex = Some(PrintDuplex::LongEdge);
            }
            let mut saved = Vec::new();
            write(&sheets[0], false, &mut saved).unwrap();
            let mut has_long_edge = false;
            let mut position = 0;
            loop {
                let (id, data) = next(&saved, &mut position).unwrap();
                if id == PLS {
                    has_long_edge = read_printer_setup(data, &saved, &mut position)
                        .unwrap()
                        .is_some_and(|printer| printer.duplex == Some(PrintDuplex::LongEdge));
                }
                if id == 0x00a1 {
                    assert_eq!(
                        u32::from(word(data, 0).unwrap()),
                        crate::paper::code(expected).unwrap()
                    );
                    assert_eq!(has_long_edge, stock >= 256);
                    break;
                }
            }
        }
    }

    #[test]
    fn custom_stock_from_pls_continuations_reaches_sheet_layout() {
        for (name_width, public_size) in [(64, 220usize), (32, 156)] {
            let mut device = vec![0; public_size + 3];
            device[name_width..name_width + 2].copy_from_slice(&0x0401u16.to_le_bytes());
            device[name_width + 4..name_width + 6]
                .copy_from_slice(&(public_size as u16).to_le_bytes());
            device[name_width + 6..name_width + 8].copy_from_slice(&3u16.to_le_bytes());
            device[name_width + 8..name_width + 12].copy_from_slice(&0x250du32.to_le_bytes());
            device[name_width + 12..name_width + 14].copy_from_slice(&2u16.to_le_bytes());
            device[name_width + 16..name_width + 18].copy_from_slice(&3100u16.to_le_bytes());
            device[name_width + 18..name_width + 20].copy_from_slice(&1900u16.to_le_bytes());
            device[name_width + 22..name_width + 24].copy_from_slice(&4u16.to_le_bytes());
            device[name_width + 26..name_width + 28].copy_from_slice(&600u16.to_le_bytes());
            device[name_width + 32..name_width + 34].copy_from_slice(&1200u16.to_le_bytes());
            let build = |paper: u16, flags: Option<u16>, device: &[u8]| {
                let mut book = Vec::new();
                rec(&mut book, 0x0809, &[0, 6, 5, 0]);
                let pointer = book.len() + 4;
                rec(&mut book, 0x0085, &[0, 0, 0, 0, 0, 0, 1, 0, b'S']);
                rec(&mut book, 0x000a, &[]);
                let offset = book.len() as u32;
                book[pointer..pointer + 4].copy_from_slice(&offset.to_le_bytes());
                rec(&mut book, 0x0809, &[0, 6, 16, 0]);
                let split = name_width + 17;
                rec(&mut book, 0x004d, &[&[0, 0], &device[..split]].concat());
                rec(&mut book, 0x003c, &device[split..]);
                if let Some(flags) = flags {
                    let mut setup = [0; 34];
                    setup[..2].copy_from_slice(&paper.to_le_bytes());
                    setup[2..4].copy_from_slice(&100u16.to_le_bytes());
                    setup[10..12].copy_from_slice(&flags.to_le_bytes());
                    rec(&mut book, 0x00a1, &setup);
                }
                rec(&mut book, 0x000a, &[]);
                book
            };
            let mut named_device = device.clone();
            named_device[name_width + 8..name_width + 12].copy_from_slice(&0x250fu32.to_le_bytes());
            named_device[name_width + 14..name_width + 16].copy_from_slice(&256u16.to_le_bytes());
            for (stock, expected, custom) in [(256, "OOXML:256", true), (257, "OOXML:257", false)] {
                let mut sheets = [Sheet::new("S")];
                let (_, _, _, _, warnings, _, _, _, _) =
                    read(&build(stock, Some(2), &named_device), &mut sheets).unwrap();
                assert_eq!(sheets[0].print.paper, expected);
                assert_eq!(sheets[0].print.custom_paper.is_some(), custom);
                assert_eq!(
                    warnings.iter().any(|warning| warning.contains("OOXML:257")),
                    !custom
                );
                let saved = write(&sheets[0], false, &mut Vec::new()).unwrap();
                assert_eq!(saved.paper, expected);
                assert_eq!(
                    saved.printer.unwrap().records,
                    sheets[0].legacy_printer_paper.as_ref().unwrap().records
                );
            }
            for reserved in [48_u16, 49, 0x8000, 0xffff] {
                let mut reserved_device = device.clone();
                reserved_device[name_width + 8..name_width + 12]
                    .copy_from_slice(&0x250fu32.to_le_bytes());
                reserved_device[name_width + 14..name_width + 16]
                    .copy_from_slice(&reserved.to_le_bytes());
                let mut with_dimensions = [Sheet::new("S")];
                read(&build(0, Some(4), &reserved_device), &mut with_dimensions).unwrap();
                assert_eq!(with_dimensions[0].print.paper, "OOXML:0");
                assert!(with_dimensions[0].print.custom_paper.is_some());
                let expected = with_dimensions[0].print.clone();
                let mut doc = Document::new(Kind::Spreadsheet);
                doc.content = Content::Sheets(Vec::from(with_dimensions));
                let package = crate::formats::xlsx::write(&doc).unwrap();
                let mode = package
                    .parts
                    .iter()
                    .find_map(|(path, data)| {
                        path.starts_with("xl/printerSettings/").then_some(data)
                    })
                    .unwrap();
                assert_eq!(mode.len(), 220);
                assert_eq!(&mode[..64], &[0; 64]);
                assert_eq!(&mode[70..72], &[0; 2]);
                let converted = crate::formats::xlsx::read(package).unwrap();
                let Content::Sheets(sheets) = &converted.content else {
                    unreachable!()
                };
                let actual = &sheets[0].print;
                assert!(actual.automatic_paper);
                assert!(sheets[0].has_linked_printer);
                assert_eq!(actual.custom_paper, expected.custom_paper);
                assert_eq!(actual.landscape, expected.landscape);
                assert_eq!(actual.print_dpi, expected.print_dpi);
                assert_eq!(actual.copies, expected.copies);
                let package = crate::formats::xlsx::write(&converted).unwrap();
                assert_eq!(
                    package
                        .parts
                        .keys()
                        .filter(|path| path.starts_with("xl/printerSettings/"))
                        .count(),
                    1
                );

                reserved_device[name_width + 8..name_width + 12]
                    .copy_from_slice(&0x2503u32.to_le_bytes());
                let mut without_dimensions = [Sheet::new("S")];
                read(
                    &build(0, Some(4), &reserved_device),
                    &mut without_dimensions,
                )
                .unwrap();
                assert_eq!(without_dimensions[0].print.paper, "Letter");
                assert!(without_dimensions[0].print.custom_paper.is_none());
                let expected = without_dimensions[0].print.size();
                let mut doc = Document::new(Kind::Spreadsheet);
                doc.content = Content::Sheets(Vec::from(without_dimensions));
                let converted =
                    crate::formats::xlsx::read(crate::formats::xlsx::write(&doc).unwrap()).unwrap();
                let Content::Sheets(sheets) = converted.content else {
                    unreachable!()
                };
                assert_eq!(sheets[0].print.size(), expected);
            }
            let mut sheet = [Sheet::new("S")];
            read(&build(256, Some(0), &device), &mut sheet).unwrap();
            assert!(sheet[0].print.landscape);
            assert_eq!(sheet[0].print.print_dpi, [None; 2]);
            assert_eq!(sheet[0].print.copies, 4);
            assert_eq!(
                sheet[0].print.size(),
                (3100. * 72. / 254., 1900. * 72. / 254.)
            );
            read(&build(256, Some(2), &device), &mut sheet).unwrap();
            assert!(!sheet[0].print.landscape);
            assert_eq!(sheet[0].print.paper, "OOXML:256");
            assert_eq!(sheet[0].print.print_dpi, [None; 2]);
            assert_eq!(sheet[0].print.copies, 4);
            let mut doc = Document::new(Kind::Spreadsheet);
            doc.content = Content::Sheets(Vec::from(sheet));
            let pages =
                crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
            assert!((pages[0].width - 1900. * 72. / 254.).abs() < 0.01);
            assert!((pages[0].height - 3100. * 72. / 254.).abs() < 0.01);
            let package = crate::formats::xlsx::write(&doc).unwrap();
            let converted = crate::formats::xlsx::read(package).unwrap();
            let Content::Sheets(original) = &doc.content else {
                panic!()
            };
            let Content::Sheets(converted) = &converted.content else {
                panic!()
            };
            assert_eq!(
                converted[0].print.custom_paper,
                original[0].print.custom_paper
            );
            let original_records = original[0]
                .legacy_printer_paper
                .as_ref()
                .unwrap()
                .records
                .clone();
            let path = std::env::temp_dir()
                .join(format!("wxele-pls-{}-{name_width}.xls", std::process::id()));
            crate::formats::save(&mut doc, &path).unwrap();
            doc = crate::formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &mut doc.content else {
                panic!()
            };
            sheets[0].cells.insert(
                "A1".into(),
                Cell {
                    input: "印刷テスト".into(),
                    ..Cell::default()
                },
            );
            crate::formats::save(&mut doc, &path).unwrap();
            doc = crate::formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &mut doc.content else {
                panic!()
            };
            assert_eq!(sheets[0].cells["A1"].input, "印刷テスト");
            let printer = sheets[0].legacy_printer_paper.as_ref().unwrap();
            assert_eq!(printer.stock, 256);
            assert_eq!(printer.records, original_records);
            let resized = [2000., 3200.].map(|units| units * 72. / 254.);
            sheets[0].print.custom_paper = Some(resized);
            crate::formats::save(&mut doc, &path).unwrap();
            doc = crate::formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &mut doc.content else {
                panic!()
            };
            assert_eq!(sheets[0].print.custom_paper, Some(resized));
            let mut expected = original_records.as_ref().clone();
            let [length_low, length_high] = 3200u16.to_le_bytes();
            expected[6 + name_width + 16] = length_low;
            let continuation = 6 + name_width + 17 + 4;
            expected[continuation] = length_high;
            expected[continuation + 1..continuation + 3].copy_from_slice(&2000u16.to_le_bytes());
            assert_eq!(
                sheets[0]
                    .legacy_printer_paper
                    .as_ref()
                    .unwrap()
                    .records
                    .as_ref(),
                &expected
            );
            sheets[0].print.copies = 3;
            sheets[0].print.print_dpi = [Some(300), Some(900)];
            crate::formats::save(&mut doc, &path).unwrap();
            doc = crate::formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &mut doc.content else {
                panic!()
            };
            let records = &sheets[0].legacy_printer_paper.as_ref().unwrap().records;
            for (at, value) in [(22, 3u16), (26, 300), (32, 900)] {
                let at = continuation + at - 17;
                expected[at..at + 2].copy_from_slice(&value.to_le_bytes());
            }
            assert_eq!(records.as_ref(), &expected);
            assert_eq!(sheets[0].print.copies, 3);
            assert_eq!(sheets[0].print.print_dpi, [Some(300), Some(900)]);
            sheets[0].print.custom_paper.as_mut().unwrap()[0] += 1.;
            let saved = std::fs::read(&path).unwrap();
            assert!(crate::formats::save(&mut doc, &path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), saved);
            std::fs::remove_file(&path).unwrap();

            let mut sheet = [Sheet::new("S")];
            read(&build(9, Some(64), &device), &mut sheet).unwrap();
            assert_eq!(sheet[0].print.paper, "A4");
            assert!(sheet[0].print.custom_paper.is_none());
            let (width, height) = sheet[0].print.size();
            assert!(width < height);
            let mut standard = device.clone();
            standard[name_width + 8..name_width + 12].copy_from_slice(&0x2503u32.to_le_bytes());
            standard[name_width + 12..name_width + 14].copy_from_slice(&1u16.to_le_bytes());
            standard[name_width + 14..name_width + 16].copy_from_slice(&9u16.to_le_bytes());
            standard[public_size..].copy_from_slice(&[0x10, 0x80, 0xfe]);
            let mut partial = standard.clone();
            partial[name_width + 8..name_width + 12].copy_from_slice(&0x250bu32.to_le_bytes());
            read(&build(0, Some(2), &partial), &mut sheet).unwrap();
            assert_eq!(
                sheet[0].print.custom_paper,
                Some([1900. * 72. / 254., 841.89])
            );
            let original_partial = sheet[0]
                .legacy_printer_paper
                .as_ref()
                .unwrap()
                .records
                .clone();
            let mut partial_doc = Document::new(Kind::Spreadsheet);
            partial_doc.content = Content::Sheets(sheet.to_vec());
            crate::formats::save(&mut partial_doc, &path).unwrap();
            let reopened = crate::formats::open(&path).unwrap();
            let Content::Sheets(reopened_sheets) = &reopened.content else {
                panic!()
            };
            assert_eq!(
                reopened_sheets[0].print.custom_paper,
                sheet[0].print.custom_paper
            );
            assert_eq!(
                reopened_sheets[0]
                    .legacy_printer_paper
                    .as_ref()
                    .unwrap()
                    .records,
                original_partial
            );
            let converted =
                crate::formats::xlsx::read(crate::formats::xlsx::write(&reopened).unwrap())
                    .unwrap();
            let pages = crate::layout::pages(&converted, &mut crate::layout::TextEngine::default())
                .unwrap();
            assert_eq!(
                (pages[0].width, pages[0].height),
                (1900. * 72. / 254., 841.89)
            );
            std::fs::remove_file(&path).unwrap();
            let mut resized_sheet = sheet[0].clone();
            let resized_partial = [2000., 3000.].map(|units| units * 72. / 254.);
            resized_sheet.print.custom_paper = Some(resized_partial);
            let records = printer_records_for_save(
                resized_sheet.legacy_printer_paper.as_ref().unwrap(),
                0,
                &resized_sheet.print,
            )
            .unwrap()
            .unwrap();
            let mut pos = 0;
            let (_, data) = next(&records, &mut pos).unwrap();
            let printer = read_printer_setup(data, &records, &mut pos)
                .unwrap()
                .unwrap();
            assert_eq!(printer.paper_fields.unwrap().1, resized_partial);
            assert_eq!(printer.paper_code, None);
            read(&build(0, Some(2), &standard), &mut sheet).unwrap();
            assert_eq!(sheet[0].print.paper, "A4");
            assert_eq!(sheet[0].print.custom_paper, None);
            assert_eq!(sheet[0].print.size(), (595.28, 841.89));
            assert_eq!(sheet[0].legacy_printer_paper.as_ref().unwrap().stock, 9);
            let mut named_doc = Document::new(Kind::Spreadsheet);
            named_doc.content = Content::Sheets(sheet.to_vec());
            let xlsx = crate::formats::xlsx::write(&named_doc).unwrap();
            let xlsx = crate::formats::xlsx::read(xlsx).unwrap();
            let pages =
                crate::layout::pages(&xlsx, &mut crate::layout::TextEngine::default()).unwrap();
            assert_eq!((pages[0].width, pages[0].height), (595.28, 841.89));
            read(&build(9, Some(2), &standard), &mut sheet).unwrap();
            let source = sheet[0].legacy_printer_paper.as_ref().unwrap();
            let mut expected = source.records.as_ref().clone();
            let mut settings = sheet[0].print.clone();
            settings.landscape = true;
            settings.copies = 2;
            let orientation_offset = 6 + name_width + 12;
            expected[orientation_offset..orientation_offset + 2]
                .copy_from_slice(&2u16.to_le_bytes());
            let copies_offset = continuation + 22 - 17;
            expected[copies_offset..copies_offset + 2].copy_from_slice(&2u16.to_le_bytes());
            let mut standard_doc = Document::new(Kind::Spreadsheet);
            standard_doc.content = Content::Sheets(sheet.to_vec());
            let Content::Sheets(sheets) = &mut standard_doc.content else {
                panic!()
            };
            sheets[0].print = settings;
            crate::formats::save(&mut standard_doc, &path).unwrap();
            let mut reopened = crate::formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            assert_eq!(sheets[0].print.paper, "A4");
            assert!(sheets[0].print.landscape);
            assert_eq!(sheets[0].print.copies, 2);
            assert_eq!(
                sheets[0]
                    .legacy_printer_paper
                    .as_ref()
                    .unwrap()
                    .records
                    .as_ref(),
                &expected
            );
            for (paper, custom, expected_code) in
                [("A4", Some(resized), 0), ("A5", None, 11), ("A4", None, 9)]
            {
                let Content::Sheets(sheets) = &mut reopened.content else {
                    panic!()
                };
                sheets[0].print.paper = paper.into();
                sheets[0].print.custom_paper = custom;
                crate::formats::save(&mut reopened, &path).unwrap();
                reopened = crate::formats::open(&path).unwrap();
                let Content::Sheets(sheets) = &reopened.content else {
                    panic!()
                };
                let sheet = &sheets[0];
                assert_eq!(sheet.print.custom_paper, custom);
                assert_eq!(
                    crate::paper::code(&sheet.print.paper),
                    Some(u32::from(expected_code))
                );
                let source = sheet.legacy_printer_paper.as_ref().unwrap();
                assert!(source.records.ends_with(&[0x10, 0x80, 0xfe]));
                let mut pos = 0;
                let (_, data) = next(&source.records, &mut pos).unwrap();
                let printer = read_printer_setup(data, &source.records, &mut pos)
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    printer.paper_code,
                    (expected_code != 0).then_some(expected_code)
                );
                assert_eq!(
                    printer.paper_fields.map(|(_, dimensions)| dimensions),
                    custom
                );
            }
            std::fs::remove_file(&path).unwrap();
            read(&build(0, Some(64), &device), &mut sheet).unwrap();
            assert!(!sheet[0].print.landscape);
            assert_eq!(
                sheet[0].print.size(),
                (1900. * 72. / 254., 3100. * 72. / 254.)
            );
            for flags in [None, Some(4 | 2)] {
                read(&build(9, flags, &device), &mut sheet).unwrap();
                let settings = &sheet[0].print;
                assert!(settings.automatic_paper);
                assert_eq!(settings.paper, "OOXML:0");
                assert!(settings.landscape);
                assert_eq!(settings.print_dpi, [Some(600), Some(1200)]);
                assert_eq!(settings.copies, 4);
                assert_eq!(settings.size(), (3100. * 72. / 254., 1900. * 72. / 254.));
                assert_eq!(sheet[0].legacy_printer_paper.as_ref().unwrap().stock, 0);
            }
            let mut fallback = Document::new(Kind::Spreadsheet);
            fallback.content = Content::Sheets(sheet.to_vec());
            crate::formats::save(&mut fallback, &path).unwrap();
            let reopened = crate::formats::open(&path).unwrap();
            let Content::Sheets(reopened) = reopened.content else {
                panic!()
            };
            assert_eq!(reopened[0].print.size(), sheet[0].print.size());
            assert!(reopened[0].print.automatic_paper);
            assert_eq!(reopened[0].print.print_dpi, sheet[0].print.print_dpi);
            assert_eq!(reopened[0].print.copies, 4);
            assert_eq!(
                reopened[0].legacy_printer_paper.as_ref().unwrap().records,
                sheet[0].legacy_printer_paper.as_ref().unwrap().records
            );
            std::fs::remove_file(&path).unwrap();
            let mut named = device.clone();
            named[name_width + 8..name_width + 12].copy_from_slice(&3u32.to_le_bytes());
            named[name_width + 14..name_width + 16].copy_from_slice(&5u16.to_le_bytes());
            read(&build(9, Some(4), &named), &mut sheet).unwrap();
            assert_eq!(sheet[0].print.paper, "Legal");
            assert_eq!(sheet[0].print.size(), (1008., 612.));
            assert!(sheet[0].print.custom_paper.is_none());
            assert_eq!(sheet[0].print.copies, 1);
            named[name_width + 8..name_width + 12].copy_from_slice(&1u32.to_le_bytes());
            read(&build(0, Some(2), &named), &mut sheet).unwrap();
            assert_eq!(sheet[0].print.paper, "Letter");
            let records = sheet[0]
                .legacy_printer_paper
                .as_ref()
                .unwrap()
                .records
                .clone();
            let mut fallback = Document::new(Kind::Spreadsheet);
            fallback.content = Content::Sheets(sheet.to_vec());
            crate::formats::save(&mut fallback, &path).unwrap();
            let reopened = crate::formats::open(&path).unwrap();
            let Content::Sheets(reopened) = reopened.content else {
                panic!()
            };
            assert_eq!(reopened[0].print.paper, "Letter");
            assert_eq!(
                reopened[0].legacy_printer_paper.as_ref().unwrap().records,
                records
            );
            std::fs::remove_file(&path).unwrap();
            named[name_width + 8..name_width + 12].copy_from_slice(&7u32.to_le_bytes());
            named[name_width + 14..name_width + 16].copy_from_slice(&9u16.to_le_bytes());
            let width = crate::paper::dimensions("A4").unwrap()[0];
            let dimensions = [width, 3100. * 72. / 254.];
            for (code, flags) in [(9, None), (9, Some(4)), (0, Some(2)), (9, Some(2))] {
                read(&build(code, flags, &named), &mut sheet).unwrap();
                assert_eq!(sheet[0].print.paper, "A4");
                assert_eq!(sheet[0].print.custom_paper, Some(dimensions));
                let expected = if flags.is_none_or(|flags| flags & 4 != 0) {
                    (dimensions[1], dimensions[0])
                } else {
                    (dimensions[0], dimensions[1])
                };
                assert_eq!(sheet[0].print.size(), expected);
            }
            let mut mixed = Document::new(Kind::Spreadsheet);
            mixed.content = Content::Sheets(sheet.to_vec());
            crate::formats::save(&mut mixed, &path).unwrap();
            let reopened = crate::formats::open(&path).unwrap();
            let Content::Sheets(reopened) = reopened.content else {
                panic!()
            };
            assert_eq!(reopened[0].print.paper, "A4");
            assert_eq!(reopened[0].print.custom_paper, Some(dimensions));
            assert_eq!(
                reopened[0].legacy_printer_paper.as_ref().unwrap().records,
                sheet[0].legacy_printer_paper.as_ref().unwrap().records
            );
            let Content::Sheets(sheets) = &mut mixed.content else {
                panic!()
            };
            let resized = [width, 3200. * 72. / 254.];
            validate_custom_paper(&sheets[0], resized).unwrap();
            assert!(validate_custom_paper(&sheets[0], [width, resized[1] + 0.05]).is_err());
            sheets[0].print.custom_paper = Some(resized);
            crate::formats::save(&mut mixed, &path).unwrap();
            mixed = crate::formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &mut mixed.content else {
                panic!()
            };
            assert_eq!(sheets[0].print.custom_paper, Some(resized));
            let source = sheets[0].legacy_printer_paper.as_ref().unwrap();
            let mut pos = 0;
            let (_, data) = next(&source.records, &mut pos).unwrap();
            let mode = read_printer_setup(data, &source.records, &mut pos)
                .unwrap()
                .unwrap();
            assert_eq!(mode.public_layout.2 & 0x000e, 0x0006);
            sheets[0].print.custom_paper = None;
            crate::formats::save(&mut mixed, &path).unwrap();
            let restored = crate::formats::open(&path).unwrap();
            let Content::Sheets(restored) = restored.content else {
                panic!()
            };
            assert_eq!(restored[0].print.paper, "A4");
            assert_eq!(restored[0].print.custom_paper, None);
            std::fs::remove_file(&path).unwrap();
            device.pop();
            read(&build(256, Some(2), &device), &mut sheet).unwrap();
            assert!(sheet[0].print.custom_paper.is_none());
            read(&build(0, Some(2), &device), &mut sheet).unwrap();
            assert_eq!(sheet[0].print.paper, "Letter");
            assert_eq!(sheet[0].print.size(), (612., 792.));
        }
    }

    #[test]
    fn xls_clears_the_reserved_printer_word_when_resaving() {
        let print = PrintSettings {
            paper: "A4".into(),
            ..PrintSettings::default()
        };
        let stock = 9;
        let mode = public_printer_mode(&print, stock, 0x0002, [0; 4]);
        let mut records = encode_printer(&mode);
        let expected = records.clone();
        records[4..6].copy_from_slice(&[0x34, 0x12]);
        let source = LegacyPrinterPaper {
            stock,
            records: records.into(),
            options: None,
        };
        let rewritten = printer_records_for_save(&source, stock, &print)
            .unwrap()
            .unwrap();
        assert_eq!(rewritten.as_ref(), expected);
    }

    #[test]
    fn xls_replaces_invalid_printer_dimensions_with_the_standard_stock_on_save() {
        let print = PrintSettings {
            paper: "A4".into(),
            paper_source: Some(4),
            ..PrintSettings::default()
        };
        let stock = 9;
        let mode = public_printer_mode(&print, stock, 0x000e, [0x1c, 0x0c, 0xff, 0xff]);
        let source = LegacyPrinterPaper {
            stock,
            records: encode_printer(&mode).into(),
            options: None,
        };
        let rewritten = printer_records_for_save(&source, stock, &print)
            .unwrap()
            .unwrap();
        let mut position = 0;
        let (_, data) = next(&rewritten, &mut position).unwrap();
        let printer = read_printer_setup(data, &rewritten, &mut position)
            .unwrap()
            .unwrap();
        assert_eq!(printer.public_layout.2 & 0x000e, 0x0002);
        assert_eq!(printer.paper_code, Some(stock));
        assert_eq!(printer.paper_source, Some(4));
        assert!(printer.paper_fields.is_none());
    }

    #[test]
    fn xls_keeps_automatic_stock_when_short_printer_records_need_more_fields() {
        let path = std::env::temp_dir().join(format!(
            "wxele-xls-short-printer-{}.xls",
            std::process::id()
        ));
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let sheet = &mut sheets[0];
        sheet.ensure_cell(1, 1).input = "印刷確認".into();
        sheet.print.automatic_paper = true;
        let stock = 9;
        let mut mode = public_printer_mode(&sheet.print, stock, 0x0002, [0; 4]);
        mode.truncate(84);
        mode[..2].copy_from_slice(&u16::from(b'P').to_le_bytes());
        mode[68..70].copy_from_slice(&84u16.to_le_bytes());
        mode[72..76].copy_from_slice(&3u32.to_le_bytes());
        let private: Vec<u8> = (0..9000).map(|index| (index % 251) as u8).collect();
        mode[70..72].copy_from_slice(&(private.len() as u16).to_le_bytes());
        mode.extend_from_slice(&private);
        sheet.legacy_printer_paper = Some(LegacyPrinterPaper {
            stock,
            records: encode_printer(&mode).into(),
            options: Some(LegacyPrinterOptions {
                landscape: false,
                copies: 1,
                dpi: [None; 2],
            }),
        });
        crate::formats::save(&mut doc, &path).unwrap();
        let mut doc = crate::formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        assert!(sheets[0].print.automatic_paper);
        let print = &mut sheets[0].print;
        print.copies = 3;
        print.print_dpi = [Some(600), Some(1200)];
        print.paper_source = Some(4);
        print.duplex = Some(PrintDuplex::LongEdge);
        crate::formats::save(&mut doc, &path).unwrap();
        let reopened = crate::formats::open(&path);
        std::fs::remove_file(path).unwrap();
        let reopened = reopened.unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert!(sheets[0].print.automatic_paper);
        let printer = sheets[0].legacy_printer_paper.as_ref().unwrap();
        let mut position = 0;
        let (_, data) = next(&printer.records, &mut position).unwrap();
        let mut mode = data[2..].to_vec();
        while position < printer.records.len() {
            let (id, data) = next(&printer.records, &mut position).unwrap();
            assert_eq!(id, 0x003c);
            mode.extend_from_slice(data);
        }
        let public_len = usize::from(word(&mode, 68).unwrap());
        assert_eq!(public_len, 98);
        assert_eq!(word(&mode, 0).unwrap(), u16::from(b'P'));
        assert_eq!(usize::from(word(&mode, 70).unwrap()), private.len());
        assert_eq!(mode[public_len..], private);
        position = 0;
        let (_, data) = next(&printer.records, &mut position).unwrap();
        let printer = read_printer_setup(data, &printer.records, &mut position)
            .unwrap()
            .unwrap();
        assert_eq!(printer.paper_code, Some(stock));
        assert_eq!(printer.copies, Some(3));
        assert_eq!(printer.resolution, [Some(600), Some(1200)]);
        assert_eq!(printer.paper_source, Some(4));
        assert_eq!(printer.duplex, Some(PrintDuplex::LongEdge));
        use crate::layout::{Draw, PrintScope, TextEngine, print_pages_for};
        let pages =
            print_pages_for(&reopened, &mut TextEngine::default(), PrintScope::Sheet(0)).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!((pages[0].width, pages[0].height), (595.28, 841.89));
        let draws = &pages[0].draws;
        assert!(
            draws
                .iter()
                .any(|draw| matches!(draw, Draw::SheetPrintCopies(3)))
        );
        assert!(
            draws
                .iter()
                .any(|draw| matches!(draw, Draw::PrintResolution([Some(600), Some(1200)])))
        );
        assert!(
            draws
                .iter()
                .any(|draw| matches!(draw, Draw::PrintPaperSource(4)))
        );
        assert!(
            draws
                .iter()
                .any(|draw| matches!(draw, Draw::PrintDuplex(PrintDuplex::LongEdge)))
        );
    }

    #[test]
    fn xls_saves_feed_settings_when_the_source_printer_record_is_short() {
        let mut sheet = Sheet::new("S");
        sheet.print.paper = "A4".into();
        sheet.print.automatic_paper = true;
        let stock = 9;
        let mut mode = public_printer_mode(&sheet.print, stock, 0x0002, [0; 4]);
        mode.truncate(84);
        mode[68..70].copy_from_slice(&84u16.to_le_bytes());
        sheet.legacy_printer_paper = Some(LegacyPrinterPaper {
            stock,
            records: encode_printer(&mode).into(),
            options: None,
        });
        sheet.print.paper_source = Some(4);
        sheet.print.duplex = Some(PrintDuplex::LongEdge);
        let saved = write(&sheet, false, &mut Vec::new()).unwrap();
        assert!(saved.automatic_paper);
        let printer = saved.printer.unwrap();
        let mut position = 0;
        let (_, data) = next(&printer.records, &mut position).unwrap();
        let printer = read_printer_setup(data, &printer.records, &mut position)
            .unwrap()
            .unwrap();
        assert_eq!(printer.paper_code, Some(stock));
        assert_eq!(printer.paper_source, Some(4));
        assert_eq!(printer.duplex, Some(PrintDuplex::LongEdge));
    }

    #[test]
    fn xls_updates_and_clears_feed_settings_in_the_original_printer_record() {
        let path = std::env::temp_dir().join(format!("wxele-xls-feed-{}.xls", std::process::id()));
        let mut doc = Document::new(Kind::Spreadsheet);
        for (source, duplex) in [
            (Some(2), Some(PrintDuplex::LongEdge)),
            (Some(4), Some(PrintDuplex::ShortEdge)),
            (None, None),
        ] {
            let Content::Sheets(sheets) = &mut doc.content else {
                unreachable!()
            };
            let print = &mut sheets[0].print;
            print.paper = "A4".into();
            print.print_dpi = [Some(600), Some(1200)];
            print.paper_source = source;
            print.duplex = duplex;
            crate::formats::save(&mut doc, &path).unwrap();
            doc = crate::formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            let print = &sheets[0].print;
            assert!(sheets[0].legacy_printer_paper.is_some());
            assert_eq!(print.paper, "A4");
            assert_eq!(print.print_dpi, [Some(600), Some(1200)]);
            assert_eq!((print.paper_source, print.duplex), (source, duplex));
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn xls_saves_standard_size_entered_as_custom_without_losing_print_preferences() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let sheet = &mut sheets[0];
        let size = crate::paper::dimensions("A4").unwrap();
        sheet.print.paper = "A4".into();
        validate_custom_paper(sheet, size).unwrap();
        sheet.print.custom_paper = Some(size);
        sheet.print.landscape = true;
        sheet.print.paper_source = Some(4);
        sheet.print.duplex = Some(PrintDuplex::ShortEdge);
        let path = std::env::temp_dir().join(format!(
            "wxele-xls-exact-standard-stock-{}.xls",
            std::process::id()
        ));
        let checked = (|| -> Result<()> {
            crate::formats::save(&mut doc, &path)?;
            let reopened = crate::formats::open(&path)?;
            for saved in [doc, reopened] {
                let Content::Sheets(sheets) = saved.content else {
                    unreachable!()
                };
                let print = &sheets[0].print;
                assert_eq!(print.paper, "A4");
                assert_eq!(print.custom_paper, None);
                assert_eq!(print.size(), (size[1], size[0]));
                assert_eq!(print.paper_source, Some(4));
                assert_eq!(print.duplex, Some(PrintDuplex::ShortEdge));
            }
            Ok(())
        })();
        let _ = std::fs::remove_file(path);
        checked.unwrap();
    }

    #[test]
    fn xls_updates_the_current_paper_stock_when_custom_dimensions_replace_a_standard() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let print = &mut sheets[0].print;
        let size = [2100., 3000.].map(|value| value * 72. / 254.);
        print.paper = "A4".into();
        print.custom_paper = Some([size[0] + 0.0005, size[1]]);
        print.paper_source = Some(4);
        let path = std::env::temp_dir().join(format!(
            "wxele-xls-saved-paper-stock-{}.xls",
            std::process::id()
        ));
        let checked = (|| -> Result<()> {
            for _ in 0..2 {
                crate::formats::save(&mut doc, &path)?;
                let reopened = crate::formats::open(&path)?;
                for document in [&doc, &reopened] {
                    let Content::Sheets(sheets) = &document.content else {
                        unreachable!()
                    };
                    let print = &sheets[0].print;
                    assert_eq!(crate::paper::code(&print.paper), Some(0));
                    assert_eq!(print.custom_paper, Some(size));
                    assert_eq!(print.paper_source, Some(4));
                }
            }
            Ok(())
        })();
        let _ = std::fs::remove_file(path);
        checked.unwrap();
    }

    #[test]
    fn xls_keeps_automatic_paper_when_custom_dimensions_snap_to_printer_units() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let print = &mut sheets[0].print;
        let size = [2150., 3000.].map(|value| value * 72. / 254.);
        print.paper = crate::paper::name("300");
        print.automatic_paper = true;
        print.custom_paper = Some([size[0] + 0.0005, size[1]]);
        print.landscape = true;
        print.paper_source = Some(4);
        let path = std::env::temp_dir().join(format!(
            "wxele-xls-auto-paper-rounding-{}.xls",
            std::process::id()
        ));
        let checked = (|| -> Result<()> {
            crate::formats::save(&mut doc, &path)?;
            for saved in [doc, crate::formats::open(&path)?] {
                let Content::Sheets(sheets) = saved.content else {
                    unreachable!()
                };
                let print = &sheets[0].print;
                assert!(print.automatic_paper);
                assert_eq!(crate::paper::code(&print.paper), Some(300));
                assert_eq!(print.size(), (size[1], size[0]));
                assert_eq!(print.paper_source, Some(4));
            }
            Ok(())
        })();
        let _ = std::fs::remove_file(path);
        checked.unwrap();
    }

    #[test]
    fn xls_japanese_stock_and_orientation_reach_print_preview() {
        use crate::layout::{Draw, TextEngine, pages};

        let cases = [
            ("はがき", 43, false, [100., 148.]),
            ("往復はがき", 69, false, [200., 148.]),
            ("角形2号", 71, true, [332., 240.]),
            ("長形3号 (回転)", 86, false, [235., 120.]),
        ];
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        *sheets = cases
            .iter()
            .map(|&(name, _, landscape, _)| {
                let mut sheet = Sheet::new(name);
                sheet.print.paper = name.into();
                sheet.print.landscape = landscape;
                sheet.ensure_cell(1, 1).input = "印刷".into();
                sheet
            })
            .collect();
        let path =
            std::env::temp_dir().join(format!("wxele-japanese-stock-{}.xls", std::process::id()));
        crate::formats::save(&mut doc, &path).unwrap();
        let reopened = crate::formats::open(&path);
        std::fs::remove_file(path).unwrap();
        let reopened = reopened.unwrap();
        let preview = pages(&reopened, &mut TextEngine::default()).unwrap();
        assert_eq!(preview.len(), cases.len());
        for (page, (name, code, _, millimeters)) in preview.iter().zip(cases) {
            let actual = [page.width, page.height].map(|points| points * 25.4 / 72.);
            for (actual, expected) in actual.into_iter().zip(millimeters) {
                assert!(
                    (actual - expected).abs() < 0.01,
                    "{name}: {actual} ≠ {expected}"
                );
            }
            assert!(
                page.draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::PrintPaper(stock) if *stock == code))
            );
        }
    }

    #[test]
    fn xls_current_and_reopened_documents_use_the_saved_integer_print_scale() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let path =
            std::env::temp_dir().join(format!("wxele-xls-print-scale-{}.xls", std::process::id()));
        let checked = (|| -> Result<()> {
            for (requested, expected) in [(0.834, 0.83), (1.257, 1.26), (0., 1.)] {
                let Content::Sheets(sheets) = &mut doc.content else {
                    unreachable!()
                };
                sheets[0].print.scale = requested;
                crate::formats::save(&mut doc, &path)?;
                let reopened = crate::formats::open(&path)?;
                for current in [&doc, &reopened] {
                    let Content::Sheets(sheets) = &current.content else {
                        unreachable!()
                    };
                    assert_eq!(sheets[0].print.scale, expected);
                }
            }
            Ok(())
        })();
        let _ = std::fs::remove_file(path);
        checked.unwrap();
    }

    #[test]
    fn xls_to_xlsx_preserves_page_order_and_numbered_headers() {
        let mut document = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut document.content else {
            unreachable!();
        };
        let sheet = &mut sheets[0];
        sheet.print.paper = "A4".into();
        sheet.print.range = "A1:B2".into();
        sheet.print.first_page_number = Some(7);
        sheet.print.header = "&LPage &P of &N".into();
        sheet.default_column_width = 300.;
        sheet.default_row_height = 400.;
        for (row, column, text) in [(1, 1, "NW"), (1, 2, "NE"), (2, 1, "SW"), (2, 2, "SE")] {
            sheet.ensure_cell(row, column).input = text.into();
        }
        let xls = std::env::temp_dir().join(format!("wxele-page-order-{}.xls", std::process::id()));
        let xlsx = xls.with_extension("xlsx");
        let page_text = |document: &Document| -> Result<Vec<String>> {
            use crate::layout::{Draw, TextEngine, pages};
            Ok(pages(document, &mut TextEngine::default())?
                .into_iter()
                .map(|page| {
                    page.draws
                        .into_iter()
                        .filter_map(|draw| match draw {
                            Draw::Glyph(glyph) => Some(glyph.unicode),
                            _ => None,
                        })
                        .collect()
                })
                .collect())
        };
        let checked = (|| -> Result<()> {
            for (across_first, cells) in [
                (true, ["NW", "NE", "SW", "SE"]),
                (false, ["NW", "SW", "NE", "SE"]),
            ] {
                let Content::Sheets(sheets) = &mut document.content else {
                    unreachable!();
                };
                sheets[0].print.over_then_down = across_first;
                crate::formats::save(&mut document, &xls)?;
                let mut original = crate::formats::open(&xls)?;
                let expected = page_text(&original)?;
                assert_eq!(expected.len(), 4);
                for (offset, (page, cell)) in expected.iter().zip(cells).enumerate() {
                    assert!(page.contains(cell), "{page:?}");
                    assert!(
                        page.replace(' ', "").contains(&format!("Page{}of4", offset + 7)),
                        "{page:?}"
                    );
                }
                crate::formats::save(&mut original, &xlsx)?;
                assert_eq!(page_text(&crate::formats::open(&xlsx)?)?, expected);
            }
            Ok(())
        })();
        let _ = std::fs::remove_file(xls);
        let _ = std::fs::remove_file(xlsx);
        checked.unwrap();
    }

    #[test]
    fn xls_fit_width_with_unlimited_height_survives_xlsx_conversion() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let sheet = &mut sheets[0];
        sheet.print.fit_width = true;
        sheet.print.fit_pages = None;
        sheet.print.range = "A1:F120".into();
        sheet.default_column_width = 77.25;
        for row in 1..=120 {
            sheet.ensure_cell(row, 6).input = row.to_string();
        }
        let path =
            std::env::temp_dir().join(format!("wxele-xls-fit-width-{}.xls", std::process::id()));
        let xlsx_path = path.with_extension("xlsx");
        let checked = (|| -> Result<()> {
            crate::formats::save(&mut doc, &path)?;
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            assert_eq!(sheets[0].print.fit_pages, Some([1, 0]));
            let mut original = crate::formats::open(&path)?;
            let print_tiles = |doc: &Document| -> Result<_> {
                let Content::Sheets(sheets) = &doc.content else {
                    unreachable!()
                };
                assert!(sheets[0].print.fit_width);
                assert_eq!(sheets[0].print.fit_pages, Some([1, 0]));
                let package = doc.package.as_deref();
                let regions = super::super::xlsx::print_regions(package, 0, &sheets[0], sheets)?;
                crate::layout::print_guide_pages(
                    &sheets[0],
                    sheets,
                    package,
                    &regions.areas,
                    regions.has_dynamic_range,
                    doc.sheet_object_display,
                )
            };
            let expected = print_tiles(&original)?;
            assert!(expected.len() > 1);
            crate::formats::save(&mut original, &xlsx_path)?;
            assert_eq!(print_tiles(&crate::formats::open(&xlsx_path)?)?, expected);
            Ok(())
        })();
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(xlsx_path);
        checked.unwrap();
    }

    #[test]
    fn xls_paper_inherits_either_standard_axis_without_a_source_printer() {
        let stock = crate::paper::dimensions("A4").unwrap();
        let custom = 3100. * 72. / 254.;
        for (axis, flags) in [(0, 0x000a), (1, 0x0006)] {
            let mut dimensions = stock;
            dimensions[axis] = custom;
            let mut doc = Document::new(Kind::Spreadsheet);
            let Content::Sheets(sheets) = &mut doc.content else {
                panic!()
            };
            sheets[0].print.paper = "A4".into();
            validate_custom_paper(&sheets[0], dimensions).unwrap();
            sheets[0].print.custom_paper = Some(dimensions);
            let path = std::env::temp_dir().join(format!(
                "wxele-inherited-paper-{}-{axis}.xls",
                std::process::id()
            ));
            crate::formats::save(&mut doc, &path).unwrap();
            let reopened = crate::formats::open(&path).unwrap();
            let Content::Sheets(sheets) = reopened.content else {
                panic!()
            };
            assert_eq!(sheets[0].print.paper, "A4");
            assert_eq!(sheets[0].print.custom_paper, Some(dimensions));
            let source = sheets[0].legacy_printer_paper.as_ref().unwrap();
            let mut pos = 0;
            let (_, data) = next(&source.records, &mut pos).unwrap();
            let mode = read_printer_setup(data, &source.records, &mut pos)
                .unwrap()
                .unwrap();
            assert_eq!(mode.public_layout.2 & 0x000e, flags);
            let Content::Sheets(live) = &mut doc.content else {
                panic!()
            };
            assert_eq!(
                live[0].legacy_printer_paper.as_ref().unwrap().records,
                source.records
            );
            live[0].print.custom_paper = None;
            crate::formats::save(&mut doc, &path).unwrap();
            let restored = crate::formats::open(&path).unwrap();
            std::fs::remove_file(path).unwrap();
            let Content::Sheets(restored) = restored.content else {
                panic!()
            };
            assert_eq!(restored[0].print.paper, "A4");
            assert_eq!(restored[0].print.custom_paper, None);
            let source = restored[0].legacy_printer_paper.as_ref().unwrap();
            let mut pos = 0;
            let (_, data) = next(&source.records, &mut pos).unwrap();
            let mode = read_printer_setup(data, &source.records, &mut pos)
                .unwrap()
                .unwrap();
            assert_eq!(mode.public_layout.2 & 0x000e, 0x0002);
        }
    }

    #[test]
    fn header_footer_extension_offsets_unicode_and_flags_match_biff_layout() {
        let mut sheet = Sheet::new("Header");
        sheet.print.header_scale_with_doc = false;
        sheet.print.header_align_with_margins = true;
        sheet.print.header_footer_variants = Some(HeaderFooterVariants {
            different_first: true,
            different_odd_even: true,
            even_header: "Even".into(),
            even_footer: String::new(),
            first_header: "日本語 😀".into(),
            first_footer: "Foot".into(),
            ..Default::default()
        });
        let mut bytes = vec![];
        write_header_footer(&sheet, &mut bytes).unwrap();
        assert_eq!(word(&bytes, 0).unwrap(), 0x89c);
        let data = &bytes[4..];
        assert_eq!(word(data, 0).unwrap(), 0x89c);
        assert!(data[2..28].iter().all(|v| *v == 0));
        assert_eq!(word(data, 28).unwrap(), 11);
        assert_eq!(word(data, 30).unwrap(), 4);
        assert_eq!(word(data, 32).unwrap(), 0);
        assert_eq!(word(data, 34).unwrap(), 6);
        assert_eq!(word(data, 38).unwrap(), 4);
        assert_eq!(data[40], 1);
        let mut print = PrintSettings::default();
        read_header_footer(data, &mut print).unwrap();
        assert!(!print.header_scale_with_doc && print.header_align_with_margins);
        assert_eq!(
            print.header_footer_variants.unwrap().first_header,
            "日本語 😀"
        );
    }
    #[test]
    fn malformed_header_extensions_do_not_mutate_settings_and_foreign_views_are_ignored() {
        let mut sheet = Sheet::new("Header");
        sheet.print.header_footer_variants = Some(HeaderFooterVariants {
            different_first: true,
            first_header: "日本語".into(),
            ..Default::default()
        });
        let mut b = vec![];
        write_header_footer(&sheet, &mut b).unwrap();
        let data = &b[4..];
        for end in 0..data.len() {
            let mut p = PrintSettings::default();
            let before = serde_json::to_value(&p).unwrap();
            assert!(read_header_footer(&data[..end], &mut p).is_err());
            assert_eq!(serde_json::to_value(p).unwrap(), before);
        }
        for (offset, value) in [(34, 256u16), (38, 2u16), (28, 12u16)] {
            let mut bad = data.to_vec();
            bad[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
            assert!(read_header_footer(&bad, &mut PrintSettings::default()).is_err());
        }
        let mut view = data.to_vec();
        view[12] = 1;
        let mut p = PrintSettings::default();
        let before = serde_json::to_value(&p).unwrap();
        read_header_footer(&view, &mut p).unwrap();
        assert_eq!(serde_json::to_value(p).unwrap(), before);
    }
    #[test]
    fn offsets_and_sheet_names_resolve_independent_of_model_order() {
        let mut b = vec![];
        rec(&mut b, 0x809, &[0, 6, 5, 0]);
        let mut pointers = vec![];
        for name in ["一", "二"] {
            let mut bound = vec![0; 6];
            bound.extend([1, 1]);
            bound.extend(name.encode_utf16().next().unwrap().to_le_bytes());
            pointers.push(b.len() + 4);
            rec(&mut b, 0x85, &bound);
        }
        rec(&mut b, 10, &[]);
        for (i, pointer) in pointers.into_iter().enumerate() {
            let offset = b.len() as u32;
            b[pointer..pointer + 4].copy_from_slice(&offset.to_le_bytes());
            rec(&mut b, 0x809, &[0, 6, 16, 0]);
            rec(&mut b, 0x26, &((i + 1) as f64 / 4.).to_le_bytes());
            rec(&mut b, 10, &[]);
        }
        let mut sheets = vec![Sheet::new("二"), Sheet::new("一")];
        read(&b, &mut sheets).unwrap();
        assert_eq!(sheets[0].print.page_margins().left, 36.);
        assert_eq!(sheets[1].print.page_margins().left, 18.);
        b.truncate(b.len() - 5);
        assert!(read(&b, &mut sheets).is_err());
    }
}
