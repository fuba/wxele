use crate::{
    Result,
    layout::{Draw, Page, TextEngine, transform_draw},
};
pub(crate) fn slide_frame(x: f32, y: f32, width: f32, height: f32) -> Draw {
    use crate::model::{PathCommand, ShapeStroke};
    Draw::Path {
        commands: vec![
            PathCommand::Move([x, y]),
            PathCommand::Line([x + width, y]),
            PathCommand::Line([x + width, y + height]),
            PathCommand::Line([x, y + height]),
            PathCommand::Close,
        ],
        fill: None,
        stroke: Some(ShapeStroke {
            color: [0, 0, 0, 255],
            width: 0.5,
            dash: vec![],
            style: Default::default(),
        }),
    }
}
pub(crate) fn validate_slide_print_area(
    (width, height): (f32, f32),
    m: crate::model::PageMargins,
) -> Result<()> {
    if !crate::paper::valid([width, height]) {
        return Err("印刷用紙の寸法が不正です".into());
    }
    let margins = [m.left, m.right, m.top, m.bottom];
    if margins.iter().any(|n| !n.is_finite() || *n < 0.)
        || width - m.left - m.right < 12.
        || height - m.top - m.bottom < 12.
    {
        return Err("用紙に印刷領域を確保できません。用紙サイズと余白を確認してください。".into());
    }
    Ok(())
}

/// Fit presentation pages onto physical paper without changing source slides.
/// Other document kinds retain their established physical page coordinates.
pub fn prepare(
    pages: Vec<Page>,
    kind: crate::model::Kind,
    settings: &crate::model::PrintSettings,
) -> Result<Vec<Page>> {
    prepare_in_direction(pages, kind, settings, false)
}

pub(crate) fn prepare_in_direction(
    pages: Vec<Page>,
    kind: crate::model::Kind,
    settings: &crate::model::PrintSettings,
    right_to_left: bool,
) -> Result<Vec<Page>> {
    plan::validate(&pages)?;
    if kind != crate::model::Kind::Presentation {
        return Ok(pages);
    }
    if settings.slide_handout == crate::slides::Handout::SpeakerNotes {
        return Err("ノートページの生成には元のプレゼンテーションが必要です".into());
    }
    if settings.slide_handout == crate::slides::Handout::Outline {
        return Err("アウトラインの生成には元のプレゼンテーションが必要です".into());
    }
    let (width, height) = settings.size();
    let m = settings.page_margins();
    validate_slide_print_area((width, height), m)?;
    let actual_size =
        settings.slide_handout == crate::slides::Handout::Single && !settings.slide_print_fit;
    let [columns, rows] = settings.slide_handout.grid(width > height);
    let per_sheet = columns * rows;
    let gap = 12.;
    let notes = settings.slide_handout == crate::slides::Handout::ThreeWithNotes;
    let horizontal_slots = if notes { 2 } else { columns };
    let cell_width =
        (width - m.left - m.right - gap * (horizontal_slots - 1) as f32) / horizontal_slots as f32;
    let cell_height = (height - m.top - m.bottom - gap * (rows - 1) as f32) / rows as f32;
    if cell_width < 12. || cell_height < if notes { 56. } else { 12. } {
        return Err("配布資料のスライドを配置する領域が足りません".into());
    }
    let sheet_count = pages.len().div_ceil(per_sheet);
    let mut slides = pages.into_iter();
    let mut sheets = Vec::with_capacity(sheet_count);
    let paper = settings.print_paper_code();
    for sheet in 0..sheet_count {
        let mut label = format!("配布資料 {}", sheet + 1);
        let mut draws = Vec::new();
        for (index, page) in slides.by_ref().take(per_sheet).enumerate() {
            if per_sheet == 1 {
                label = page.label;
            }
            let scale = if actual_size {
                draws.push(Draw::Clip {
                    x: m.left,
                    y: m.top,
                    w: cell_width,
                    h: cell_height,
                });
                1.
            } else {
                (cell_width / page.width).min(cell_height / page.height)
            };
            let (column, row) =
                if settings.slide_handout_vertical && settings.slide_handout.supports_order() {
                    (index / rows, index % rows)
                } else {
                    (index % columns, index / columns)
                };
            let column = if right_to_left {
                horizontal_slots - 1 - column
            } else {
                column
            };
            let x = m.left
                + column as f32 * (cell_width + gap)
                + (cell_width - page.width * scale).max(0.) / 2.;
            let y = m.top
                + row as f32 * (cell_height + gap)
                + (cell_height - page.height * scale).max(0.) / 2.;
            draws.push(Draw::Clip {
                x,
                y,
                w: page.width * scale,
                h: page.height * scale,
            });
            draws.extend(page.draws.into_iter().map(|draw| {
                let mut draw = transform_draw(draw, scale, x, y);
                if actual_size && let Draw::OutlineHeading { position, .. } = &mut draw {
                    position[0] = position[0].clamp(m.left, m.left + cell_width);
                    position[1] = position[1].clamp(m.top, m.top + cell_height);
                }
                draw
            }));
            draws.push(Draw::EndClip);
            if settings.slide_print_frame {
                draws.push(slide_frame(x, y, page.width * scale, page.height * scale));
            }
            if actual_size {
                draws.push(Draw::EndClip);
            }
            if notes {
                let left = if right_to_left {
                    m.left
                } else {
                    m.left + cell_width + gap
                };
                let right = if right_to_left {
                    m.left + cell_width
                } else {
                    width - m.right
                };
                let top = m.top + index as f32 * (cell_height + gap);
                for line in 1..=7 {
                    let y = top + cell_height * line as f32 / 8.;
                    draws.push(Draw::Line {
                        x: left,
                        y,
                        x2: right,
                        y2: y,
                        width: 0.5,
                        color: [110, 110, 110],
                    });
                }
            }
        }
        draws.extend(paper.map(Draw::PrintPaper));
        draws.extend(crate::print_color::marker(settings.slide_print_color));
        sheets.push(Page {
            width,
            height,
            draws,
            label,
        });
    }
    Ok(sheets)
}

#[test]
fn vertical_handout_order_survives_pptx_and_fills_columns_first() {
    use crate::{
        formats::pptx,
        model::{Document, Kind},
        slides::Handout,
    };
    let mut doc = Document::new(Kind::Presentation);
    doc.print.slide_handout = Handout::Four;
    doc.print.slide_handout_vertical = true;
    let reopened = pptx::read(pptx::write(&doc).unwrap()).unwrap();
    assert!(reopened.print.slide_handout_vertical);
    let slides: Vec<_> = (0..4)
        .map(|index| Page {
            width: 960.,
            height: 540.,
            draws: Vec::new(),
            label: index.to_string(),
        })
        .collect();
    let positions = |settings: &crate::model::PrintSettings| {
        let pages = prepare(slides.clone(), Kind::Presentation, settings).unwrap();
        assert_eq!(pages.len(), 1);
        pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Clip { x, y, .. } => Some([*x, *y]),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let vertical = positions(&reopened.print);
    let mut settings = reopened.print;
    settings.slide_handout_vertical = false;
    let horizontal = positions(&settings);
    assert_eq!(horizontal.len(), 4);
    assert_eq!(
        vertical.as_slice(),
        &[horizontal[0], horizontal[2], horizontal[1], horizontal[3]]
    );
}

#[test]
fn single_slide_handout_round_trips_and_fits_the_printable_area() {
    use crate::{
        formats::pptx,
        model::{Document, Kind},
        slides::Handout,
    };
    let mut doc = Document::new(Kind::Presentation);
    doc.print.slide_handout = Handout::OnePerPage;
    doc.print.slide_print_fit = false;
    let package = pptx::write(&doc).unwrap();
    let properties = package.get("ppt/wxele-presProps1.xml").unwrap();
    assert_eq!(
        properties.child("prnPr").unwrap().attr("prnWhat"),
        Some("handouts1")
    );
    let reopened = pptx::read(package).unwrap();
    assert_eq!(reopened.print.slide_handout, Handout::OnePerPage);
    assert!(!reopened.print.slide_print_fit);
    let slide = Page {
        width: 1200.,
        height: 675.,
        draws: Vec::new(),
        label: "Slide 1".into(),
    };
    let handout = prepare(vec![slide.clone()], Kind::Presentation, &reopened.print).unwrap();
    assert_eq!(handout.len(), 1);
    let margin = reopened.print.page_margins();
    let printable_width = handout[0].width - margin.left - margin.right;
    assert!(matches!(
        handout[0].draws.first(),
        Some(Draw::Clip { w, .. }) if (*w - printable_width).abs() < 0.01
    ));
    let mut settings = reopened.print;
    settings.slide_handout = Handout::Single;
    let oversized = Page {
        height: 1200.,
        ..slide.clone()
    };
    let slides = prepare(vec![slide, oversized], Kind::Presentation, &settings).unwrap();
    let printable_height = slides[0].height - margin.top - margin.bottom;
    assert!(matches!(
        slides[0].draws.get(1),
        Some(Draw::Clip { x, y, w, h })
            if *x == margin.left && *w == 1200. && *h == 675.
                && *y == margin.top + (printable_height - *h).max(0.) / 2.
    ));
    assert!(matches!(
        slides[1].draws.get(1),
        Some(Draw::Clip { x, y, w, h })
            if *x == margin.left && *y == margin.top && *w == 1200. && *h == 1200.
    ));
}

pub mod plan;
fn page_duplex(page: &Page) -> Option<crate::model::PrintDuplex> {
    page.draws.iter().find_map(|draw| match draw {
        Draw::PrintDuplex(duplex) => Some(*duplex),
        _ => None,
    })
}
fn page_is_draft(page: &Page) -> bool {
    page.draws
        .iter()
        .any(|draw| matches!(draw, Draw::DraftPrintQuality))
}

fn page_resolution(page: &Page) -> [Option<u32>; 2] {
    if page_is_draft(page) {
        return [None; 2];
    }
    page.draws
        .iter()
        .find_map(|draw| match draw {
            Draw::PrintResolution(dpi) => Some(dpi.map(|axis| axis.filter(|&dpi| dpi > 0))),
            _ => None,
        })
        .unwrap_or_default()
}
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::print_job;
#[cfg(windows)]
pub use windows::{
    VirtualPrintPage, verify_virtual_pdf, verify_virtual_pdf_range,
    verify_virtual_pdf_range_with_copies,
};

#[derive(Default)]
pub(crate) struct PrintReport {
    pub mismatched_pages: usize,
    pub first_resolution_change: Option<(usize, [Option<u32>; 2], [i32; 2])>,
    paper_source_fallbacks: usize,
    first_paper_source_fallback: Option<(usize, i16)>,
}

impl PrintReport {
    pub(crate) fn status(&self) -> String {
        let mut status = "印刷ジョブを送信しました".to_owned();
        if let Some((page, [x, y], [actual_x, actual_y])) = self.first_resolution_change {
            let requested =
                |dpi: Option<u32>| dpi.map_or_else(|| "自動".into(), |dpi| dpi.to_string());
            status.push_str(&format!(
                "。{} ページで解像度が変わりました（{page} ページ目は指定 {}×{}、実際 {actual_x}×{actual_y} dpi）",
                self.mismatched_pages,
                requested(x),
                requested(y)
            ));
        }
        if let Some((page, source)) = self.first_paper_source_fallback {
            status.push_str(&format!(
                "。{} ページは印刷キューの既定の給紙を使用します（{page} ページ目の給紙指定 {source} に対応するトレイを特定できませんでした）",
                self.paper_source_fallbacks
            ));
        }
        status
    }
}

#[test]
fn print_status_reports_requested_and_actual_resolution() {
    assert_eq!(PrintReport::default().status(), "印刷ジョブを送信しました");
    let status = PrintReport {
        mismatched_pages: 2,
        first_resolution_change: Some((5, [Some(300), None], [600, 600])),
        ..PrintReport::default()
    }
    .status();
    assert!(status.contains("2 ページ"));
    assert!(status.contains("5 ページ目"));
    assert!(status.contains("指定 300×自動、実際 600×600 dpi"));
}

pub fn print(pages: &[Page], engine: &mut TextEngine) -> Result<()> {
    print_with_copies(pages, engine, 1)
}

pub fn print_with_copies(pages: &[Page], engine: &mut TextEngine, copies: u16) -> Result<()> {
    print_job(pages, engine, Some(copies), "", None).map(|_| ())
}

#[cfg(not(windows))]
pub fn print_to_cups(
    pages: &[Page],
    engine: &mut TextEngine,
    destination: &str,
    copies: u16,
    page_range: &str,
) -> Result<()> {
    print_to_cups_with_copy_override(pages, engine, destination, Some(copies), page_range)
}

#[cfg(not(windows))]
pub fn print_to_cups_with_copy_override(
    pages: &[Page],
    engine: &mut TextEngine,
    destination: &str,
    copies: Option<u16>,
    page_range: &str,
) -> Result<()> {
    print_to_cups_status(pages, engine, destination, copies, page_range).map(|_| ())
}

#[cfg(not(windows))]
pub fn print_to_cups_status(
    pages: &[Page],
    engine: &mut TextEngine,
    destination: &str,
    copies: Option<u16>,
    page_range: &str,
) -> Result<String> {
    print_job(pages, engine, copies, page_range, Some(destination)).map(|report| report.status())
}

fn split_order(value: &str) -> (bool, &str) {
    let value = value.trim();
    let end = value.find(char::is_whitespace).unwrap_or(value.len());
    let prefix = &value[..end];
    if prefix == "逆順" || prefix.eq_ignore_ascii_case("reverse") {
        (true, value[end..].trim_start())
    } else {
        (false, value)
    }
}

/// Apply output order after resolving parity, duplicate and overlapping pages.
pub(crate) fn output_indices(value: &str, page_count: usize) -> Result<Vec<usize>> {
    let ranges = page_ranges(value, page_count)?;
    let mut indices = plan::page_indices(page_count, &ranges)?;
    if split_order(value).0 {
        indices.reverse();
    }
    Ok(indices)
}

fn split_parity(value: &str) -> (Option<u16>, &str) {
    let end = value.find(char::is_whitespace).unwrap_or(value.len());
    let parity = match &value[..end] {
        "奇数" | "奇数ページ" => 1,
        "偶数" | "偶数ページ" => 0,
        word if word.eq_ignore_ascii_case("odd") => 1,
        word if word.eq_ignore_ascii_case("even") => 0,
        _ => return (None, value),
    };
    (Some(parity), value[end..].trim_start())
}

#[derive(Debug, Clone, Copy)]
pub enum PageOption {
    Both,
    Odd,
    Even,
    ToggleReverse,
    ExcludeCurrent,
    FromCurrent,
    ThroughCurrent,
}

impl PageOption {
    pub(crate) fn apply(self, value: &str, index: usize, count: usize) -> Result<String> {
        let (reverse, rest) = split_order(value);
        let (parity, range) = split_parity(rest);
        let edited;
        let (reverse, parity, range) = match self {
            Self::Both => (reverse, "", range),
            Self::Odd => (reverse, "奇数", range),
            Self::Even => (reverse, "偶数", range),
            Self::ToggleReverse => (!reverse, "", rest),
            _ if index >= count || count > usize::from(u16::MAX) => {
                return Err("表示中のページを指定できません".into());
            }
            Self::FromCurrent => return Ok(format!("{}:", index + 1)),
            Self::ThroughCurrent => return Ok(format!(":{}", index + 1)),
            Self::ExcludeCurrent => {
                let selected = output_indices(value, count)?;
                if !selected.contains(&index) {
                    return Err("表示中のページが出力対象にありません".into());
                }
                if selected.len() == 1 {
                    return Err("最後の1ページは除外できません".into());
                }
                // Remove from the underlying ranges, before applying parity. This
                // keeps long odd/even selections within the 128-range limit.
                let mut pages = plan::page_indices(count, &numeric_page_ranges(range, count)?)?;
                pages.retain(|&page| page != index);
                edited = spool_page_ranges(&pages);
                let filter = match parity {
                    Some(0) => "偶数",
                    Some(_) => "奇数",
                    None => "",
                };
                (reverse, filter, edited.as_str())
            }
        };
        let result = [if reverse { "逆順" } else { "" }, parity, range]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if matches!(self, Self::ExcludeCurrent) {
            page_ranges(&result, count)?;
        }
        Ok(result)
    }
}

pub(crate) fn page_ranges(value: &str, page_count: usize) -> Result<Vec<(u16, u16)>> {
    let (_, value) = split_order(value);
    let (parity, range) = split_parity(value);
    let Some(parity) = parity else {
        return numeric_page_ranges(range, page_count);
    };
    if page_count > usize::from(u16::MAX) {
        return Err("奇数・偶数の指定は全65535ページまでです".into());
    }
    // Normalize overlaps before filtering. Parity is based on the original
    // preview positions, independent of the printed header page numbers.
    let ranges = numeric_page_ranges(range, page_count)?;
    let selected: Vec<_> = plan::page_indices(page_count, &ranges)?
        .into_iter()
        .map(|index| (index + 1) as u16)
        .filter(|page| page % 2 == parity)
        .map(|page| (page, page))
        .collect();
    // Empty ranges mean "all pages" downstream. Never silently print them.
    if selected.is_empty() {
        return Err("指定した範囲に該当するページがありません".into());
    }
    Ok(selected)
}

fn numeric_page_ranges(value: &str, page_count: usize) -> Result<Vec<(u16, u16)>> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(Vec::new());
    }
    let mut ranges = Vec::new();
    for (position, part) in value.split([',', '、', '，']).enumerate() {
        if ranges.len() == 128 {
            return Err("印刷ページ範囲は128件までです".into());
        }
        let index = |text| crate::output_number::parse_unsigned(text, u64::MAX);
        let (first, last) = if let Some((first, last)) = part.split_once([':', '：']) {
            match (first.trim(), last.trim()) {
                ("", "") => (None, None),
                ("", last) => (Some(1), index(last)),
                (first, "") => (index(first), Some(page_count as u64)),
                (first, last) => (index(first), index(last)),
            }
        } else {
            let (first, last) = crate::output_number::range_bounds(part);
            (index(first), index(last))
        };
        let (Some(first), Some(last)) = (first, last) else {
            return Err(format!(
                "印刷ページの{}番目は 2、2-4、:3、5: のように指定してください",
                position + 1
            ));
        };
        if let Some(missing) = [first, last]
            .into_iter()
            .find(|&page| page == 0 || page > page_count as u64)
        {
            return Err(format!(
                "印刷ページの{}番目の範囲にある{missing}ページ目はありません（全{page_count}ページ）",
                position + 1
            ));
        }
        if first > last {
            return Err(format!(
                "印刷ページの{}番目の範囲は開始が終了より後です",
                position + 1
            ));
        }
        let (Ok(first), Ok(last)) = (u16::try_from(first), u16::try_from(last)) else {
            return Err(format!(
                "印刷ページの{}番目は65535ページ目まで指定できます",
                position + 1
            ));
        };
        ranges.push((first, last));
    }
    Ok(ranges)
}

#[cfg(any(test, not(windows)))]
fn spool_media(page: &Page) -> Result<String> {
    // The PDF already carries page orientation. Select the physical stock here.
    let custom;
    let name = match plan::spool_stock(page)? {
        1 | 2 | 18 | 54 | 75 => "na_letter_8.5x11in",
        3 | 4 | 17 => "na_ledger_11x17in",
        5 => "na_legal_8.5x14in",
        6 => "na_invoice_5.5x8.5in",
        7 => "na_executive_7.25x10.5in",
        8 | 67 | 76 => "iso_a3_297x420mm",
        9 | 10 | 55 | 77 => "iso_a4_210x297mm",
        11 | 61 | 78 => "iso_a5_148x210mm",
        12 | 79 => "jis_b4_257x364mm",
        13 | 62 | 80 => "jis_b5_182x257mm",
        14 | 41 => "na_foolscap_8.5x13in",
        16 => "na_10x14_10x14in",
        19 => "na_number-9_3.875x8.875in",
        20 => "na_number-10_4.125x9.5in",
        21 => "na_number-11_4.5x10.375in",
        22 => "na_number-12_4.75x11in",
        23 => "na_number-14_5x11.5in",
        24 => "na_c_17x22in",
        25 => "na_d_22x34in",
        26 => "na_e_34x44in",
        27 | 100 | 113 => "iso_dl_110x220mm",
        28 => "iso_c5_162x229mm",
        29 | 105 | 118 => "iso_c3_324x458mm",
        30 | 104 | 117 => "iso_c4_229x324mm",
        31 => "iso_c6_114x162mm",
        32 => "iso_c6c5_114x229mm",
        33 | 42 => "iso_b4_250x353mm",
        34 => "iso_b5_176x250mm",
        35 | 98 | 111 => "iso_b6_125x176mm",
        36 => "om_italian_110x230mm",
        37 => "na_monarch_3.875x7.5in",
        38 => "na_personal_3.625x6.5in",
        39 => "na_fanfold-us_11x14.875in",
        40 => "na_fanfold-eur_8.5x12in",
        43 | 81 => "jpn_hagaki_100x148mm",
        44 => "na_9x11_9x11in",
        45 => "na_10x11_10x11in",
        46 => "na_11x15_11x15in",
        47 => "om_invite_220x220mm",
        50 | 56 => "na_letter-extra_9.5x12in",
        51 => "na_legal-extra_9.5x15in",
        53 => "iso_a4-extra_235.5x322.3mm",
        59 => "na_letter-plus_8.5x12.69in",
        60 => "om_folio_210x330mm",
        63 | 68 => "iso_a3-extra_322x445mm",
        64 => "iso_a5-extra_174x235mm",
        65 => "iso_b5-extra_201x276mm",
        66 => "iso_a2_420x594mm",
        69 | 82 => "jpn_oufuku_148x200mm",
        70 | 83 => "iso_a6_105x148mm",
        71 | 84 => "jpn_kaku2_240x332mm",
        72 | 85 => "jpn_kaku3_216x277mm",
        73 | 86 => "jpn_chou3_120x235mm",
        74 | 87 => "jpn_chou4_90x205mm",
        88 | 89 => "jis_b6_128x182mm",
        90 => "na_11x12_11x12in",
        91 | 92 => "jpn_you4_105x235mm",
        93 | 106 => "prc_16k_146x215mm",
        94 | 95 | 107 | 108 => "prc_32k_97x151mm",
        96 | 109 => "prc_1_102x165mm",
        97 | 110 => "prc_2_102x176mm",
        99 | 112 => "prc_4_110x208mm",
        101 | 114 => "prc_zl_120x230mm",
        102 | 115 => "prc_7_160x230mm",
        103 | 116 => "prc_8_120x309mm",
        _ => {
            // CUPS represents media dimensions in hundredths of a millimeter.
            let [width, height] = [page.width.min(page.height), page.width.max(page.height)]
                .map(plan::cups_hundredths_mm);
            if width == 0 {
                return Err("独自用紙の寸法が CUPS の指定単位（0.01 mm）未満です".into());
            }
            custom = format!(
                "Custom.{}.{:02}x{}.{:02}mm",
                width / 100,
                width % 100,
                height / 100,
                height % 100
            );
            &custom
        }
    };
    Ok(format!("media={name}"))
}

#[cfg(any(test, not(windows)))]
fn requested_spool_source(page: &Page) -> Option<i16> {
    page.draws.iter().find_map(|draw| match draw {
        Draw::PrintPaperSource(bin) => Some(*bin),
        _ => None,
    })
}

#[cfg(any(test, not(windows)))]
fn spool_source(source: i16) -> Option<(&'static str, Option<&'static str>)> {
    // A PPD-only slot is used only when the destination advertises that name.
    match source {
        1 => Some(("Upper", Some("top"))),
        2 => Some(("Lower", Some("bottom"))),
        3 => Some(("Middle", Some("middle"))),
        4 => Some(("Manual", Some("manual"))),
        5 => Some(("Envelope", Some("envelope"))),
        6 => Some(("EnvelopeManual", None)),
        7 => Some(("Auto", Some("auto"))),
        8 => Some(("Tractor", None)),
        9 => Some(("AnySmallFormat", None)),
        10 => Some(("AnyLargeFormat", None)),
        11 => Some(("LargeCapacity", Some("large-capacity"))),
        14 => Some(("Cassette", None)),
        _ => None,
    }
}

#[cfg(any(test, not(windows)))]
const PPD_RESOLUTION_OPTIONS: [&str; 4] =
    ["Resolution", "SetResolution", "JCLResolution", "CNRes_PGP"];

#[cfg(any(test, not(windows)))]
fn spool_resolution_option_keys() -> impl Iterator<Item = &'static str> + Clone {
    ["printer-resolution"]
        .into_iter()
        .chain(PPD_RESOLUTION_OPTIONS)
}

#[cfg(any(test, not(windows)))]
fn spool_resolution(page: &Page, defaults: Option<[u32; 2]>) -> Option<[u32; 2]> {
    let requested = page_resolution(page);
    match (requested, defaults) {
        ([Some(x), Some(y)], _)
        | ([Some(x), None], Some([_, y]))
        | ([None, Some(y)], Some([x, _])) => Some([x, y]),
        ([Some(dpi), None] | [None, Some(dpi)], None) => Some([dpi; 2]),
        ([None, None], _) => None,
    }
}

#[cfg(any(test, not(windows)))]
struct SpoolBatch {
    pages: std::ops::Range<usize>,
    options: Vec<String>,
}

// Input is a non-empty subset of output_indices, in output order.
pub(crate) fn filtered_page_range(indices: &mut [usize], count: usize) -> Result<String> {
    if indices.is_empty() {
        return Err("出力するページがありません".into());
    }
    let reverse = indices.first() > indices.last();
    if reverse {
        indices.reverse();
    }
    // A long odd/even selection can exceed the 128 explicit range limit.
    let parity = indices.len() > 128 && indices.iter().all(|i| i % 2 == indices[0] % 2);
    let mut value = if parity {
        let filter = if indices[0] % 2 == 0 { "奇数" } else { "偶数" };
        format!("{filter} {}", format_page_runs(indices, 2))
    } else {
        spool_page_ranges(indices)
    };
    if reverse {
        indices.reverse();
        value.insert_str(0, "逆順 ");
    }
    if output_indices(&value, count)? != indices {
        return Err("選択した出力ページを確認してください".into());
    }
    Ok(value)
}

fn spool_page_ranges(indices: &[usize]) -> String {
    format_page_runs(indices, 1)
}

fn format_page_runs(indices: &[usize], step: usize) -> String {
    let mut ranges = Vec::new();
    for group in indices.chunk_by(|left, right| *right == *left + step) {
        let first = group[0] + 1;
        let last = group[group.len() - 1] + 1;
        ranges.push(if first == last {
            first.to_string()
        } else {
            format!("{first}〜{last}")
        });
    }
    ranges.join("、")
}

#[cfg(any(test, not(windows)))]
fn spool_submission_error(indices: &[usize], submitted: usize, error: &str) -> String {
    let pages = spool_page_ranges(indices);
    let failure = format!("ページ {pages} の印刷キューへの送信に失敗しました: {error}");
    if submitted == 0 {
        failure
    } else {
        format!("{submitted} 件を印刷キューに送信済みです。{failure}")
    }
}

#[cfg(any(test, not(windows)))]
fn listed_spool_choices<'a>(listing: &'a str, key: &str) -> Option<&'a str> {
    listing.lines().find_map(|line| {
        let (option, choices) = line.split_once(':')?;
        option
            .split('/')
            .next()?
            .trim()
            .eq_ignore_ascii_case(key)
            .then_some(choices)
    })
}

#[cfg(any(test, not(windows)))]
fn spool_batches_for(
    pages: &[&Page],
    source_indices: &[usize],
    default_dpi: Option<[u32; 2]>,
    listed_options: Option<&str>,
) -> Result<(Vec<SpoolBatch>, PrintReport)> {
    let mut batches: Vec<SpoolBatch> = Vec::new();
    let mut report = PrintReport::default();
    let input_slots = listed_options
        .map(|listing| listed_spool_choices(listing, "InputSlot").unwrap_or_default());
    let duplex_options = [
        "Duplex",
        "JCLDuplex",
        "EFDuplex",
        "EFDuplexing",
        "KD03Duplex",
    ]
    .into_iter()
    .filter_map(|key| {
        let choices = listed_spool_choices(listed_options?, key)?;
        Some((key, choices))
    })
    .collect::<Vec<_>>();
    let gray_model = listed_options
        .and_then(|listing| listed_spool_choices(listing, "ColorModel"))
        .and_then(|choices| {
            ["Gray", "DeviceGray", "FastGray"]
                .into_iter()
                .find_map(|expected| {
                    choices
                        .split_ascii_whitespace()
                        .map(|choice| choice.trim_start_matches('*'))
                        .find(|choice| choice.eq_ignore_ascii_case(expected))
                })
        });
    let resolution_options = PPD_RESOLUTION_OPTIONS
        .into_iter()
        .filter_map(|key| {
            let choices = listed_spool_choices(listed_options?, key)?;
            Some((key, choices))
        })
        .collect::<Vec<_>>();
    for (index, page) in pages.iter().enumerate() {
        let source = source_indices.get(index).copied().unwrap_or(index) + 1;
        let mut options = vec![
            spool_media(page)
                .map_err(|error| format!("印刷する{source}ページ目の用紙設定: {error}"))?,
        ];
        if let Some(requested) = requested_spool_source(page) {
            let slot = spool_source(requested).and_then(|(legacy, standard)| {
                input_slots.map_or_else(
                    || standard.map(|_| legacy),
                    |choices| {
                        // An advertised list with no matching tray leaves selection to the queue.
                        choices
                            .split_whitespace()
                            .map(|choice| choice.trim_start_matches('*'))
                            .find(|choice| {
                                choice.eq_ignore_ascii_case(legacy)
                                    || standard
                                        .is_some_and(|name| choice.eq_ignore_ascii_case(name))
                            })
                    },
                )
            });
            if let Some(slot) = slot {
                // lpr supplies destination defaults by option name. Set InputSlot
                // explicitly so a fixed default cannot override this request.
                options.push(format!("InputSlot={slot}"));
            } else {
                report.paper_source_fallbacks += 1;
                report
                    .first_paper_source_fallback
                    .get_or_insert((source, requested));
            }
        }
        if let Some(duplex) = page_duplex(page) {
            use crate::model::PrintDuplex;
            let (ipp, ppd_choices): (&str, &[&str]) = match duplex {
                PrintDuplex::SingleSided => ("one-sided", &["None", "False"]),
                PrintDuplex::LongEdge => (
                    "two-sided-long-edge",
                    &["DuplexNoTumble", "LongEdge", "Top"],
                ),
                PrintDuplex::ShortEdge => (
                    "two-sided-short-edge",
                    &["DuplexTumble", "ShortEdge", "Bottom"],
                ),
            };
            options.push(format!("sides={ipp}"));
            // A saved PPD option takes precedence over sides in CUPS.
            for (key, choices) in &duplex_options {
                if let Some(choice) = choices
                    .split_ascii_whitespace()
                    .map(|choice| choice.trim_start_matches('*'))
                    .find(|choice| {
                        ppd_choices
                            .iter()
                            .any(|expected| choice.eq_ignore_ascii_case(expected))
                    })
                {
                    options.push(format!("{key}={choice}"));
                }
            }
        }
        if page_is_draft(page) {
            options.push("print-quality=3".into());
        } else if let Some([x, y]) = spool_resolution(page, default_dpi) {
            options.push(if x == y {
                format!("printer-resolution={x}dpi")
            } else {
                format!("printer-resolution={x}x{y}dpi")
            });
            for (key, choices) in &resolution_options {
                if let Some(choice) = choices
                    .split_ascii_whitespace()
                    .map(|choice| choice.trim_start_matches('*'))
                    .find(|choice| parse_spool_resolution(choice) == Some([x, y]))
                {
                    options.push(format!("{key}={choice}"));
                }
            }
        }
        if crate::print_color::is_grayscale(page) {
            options.push("print-color-mode=monochrome".into());
            if let Some(choice) = gray_model {
                // CUPS can prioritize the driver's ColorModel over the IPP mode.
                options.push(format!("ColorModel={choice}"));
            }
        }
        if let Some(previous) = batches.last_mut()
            && previous.options == options
        {
            previous.pages.end += 1;
        } else {
            batches.push(SpoolBatch {
                pages: index..index + 1,
                options,
            });
        }
    }
    Ok((batches, report))
}

#[cfg(test)]
fn spool_batches(pages: &[&Page], default_dpi: Option<[u32; 2]>) -> Result<Vec<SpoolBatch>> {
    spool_batches_for(pages, &[], default_dpi, None).map(|(batches, _)| batches)
}

#[cfg(any(test, not(windows)))]
fn parse_spool_resolution(value: &str) -> Option<[u32; 2]> {
    let value = value.trim_matches(['\'', '"']).to_ascii_lowercase();
    let (value, scale) = value
        .strip_suffix("dpi")
        .map(|number| (number, 100u64))
        .or_else(|| value.strip_suffix("dpcm").map(|number| (number, 254)))?;
    let (x, y) = value.split_once('x').unwrap_or((value, value));
    let parse = |axis: &str| {
        let number = u64::from(axis.parse::<u32>().ok()?);
        u32::try_from((number * scale + 50) / 100)
            .ok()
            .filter(|&dpi| dpi > 0)
    };
    Some([parse(x)?, parse(y)?])
}

#[cfg(any(test, not(windows)))]
fn parse_spool_default_resolution(options: &str) -> Option<[u32; 2]> {
    let mut quote = None;
    let mut escaped = false;
    let tokens = options.split(|character: char| {
        if std::mem::take(&mut escaped) {
            return false;
        }
        if character == '\\' {
            escaped = true;
        } else if quote == Some(character) {
            quote = None;
        } else if quote.is_none() {
            if matches!(character, '\'' | '"') {
                quote = Some(character);
            } else {
                return character.is_ascii_whitespace();
            }
        }
        false
    });
    let keys = spool_resolution_option_keys().chain(["printer-resolution-default"]);
    let mut candidates = [None; PPD_RESOLUTION_OPTIONS.len() + 2];
    for (key, value) in tokens.filter_map(|token| token.split_once('=')) {
        let Some(slot) = keys.clone().position(|option| option.eq_ignore_ascii_case(key)) else {
            continue;
        };
        if let Some(resolution) = parse_spool_resolution(value) {
            candidates[slot] = Some(resolution);
        }
    }
    candidates.into_iter().flatten().next()
}

#[cfg(not(windows))]
fn query_spool_options(destination: Option<&str>, list: bool) -> Option<String> {
    let mut command = std::process::Command::new("lpoptions");
    if let Some(destination) = destination {
        command.args(["-p", destination]);
    }
    if list {
        command.arg("-l");
    }
    let output = command.output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(any(test, not(windows)))]
fn spool_queue_settings(
    pages: &[&Page],
    mut query: impl FnMut(bool) -> Option<String>,
) -> (Option<[u32; 2]>, Option<String>) {
    let needs_default_resolution = pages.iter().any(|page| {
        let [x, y] = page_resolution(page);
        x.is_some() != y.is_some()
    });
    let defaults = needs_default_resolution
        .then(|| query(false).and_then(|options| parse_spool_default_resolution(&options)))
        .flatten();
    let listed = if pages.iter().any(|page| {
        page_duplex(page).is_some()
            || crate::print_color::is_grayscale(page)
            || page_resolution(page).iter().any(Option::is_some)
            || requested_spool_source(page)
                .and_then(spool_source)
                .is_some()
    }) {
        query(true)
    } else {
        None
    };
    let defaults = defaults.or_else(|| {
        needs_default_resolution
            .then(|| listed.as_deref().and_then(parse_listed_spool_resolution))
            .flatten()
    });
    (defaults, listed)
}

#[cfg(any(test, not(windows)))]
fn parse_listed_spool_resolution(options: &str) -> Option<[u32; 2]> {
    spool_resolution_option_keys().find_map(|key| {
        listed_spool_choices(options, key)?
            .split_ascii_whitespace()
            .find_map(|choice| parse_spool_resolution(choice.strip_prefix('*')?))
    })
}

#[cfg(not(windows))]
pub(crate) fn printer_destinations() -> Result<Vec<String>> {
    let output = std::process::Command::new("lpstat")
        .arg("-e")
        .output()
        .map_err(|error| format!("OS の lpstat を起動できません: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "プリンターの一覧を取得できません: {}",
            cups_command_error("lpstat", &output)
        ));
    }
    Ok(parse_printer_destinations(&output.stdout))
}

#[cfg(any(test, not(windows)))]
pub(crate) fn same_print_destination(left: &str, right: &str) -> bool {
    let (left_queue, left_instance) = left.split_once('/').unwrap_or((left, ""));
    let (right_queue, right_instance) = right.split_once('/').unwrap_or((right, ""));
    left_queue.eq_ignore_ascii_case(right_queue) && left_instance == right_instance
}

#[cfg(any(test, not(windows)))]
pub(crate) fn valid_print_destination(name: &str) -> bool {
    if name.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let (queue, instance) = name
        .split_once('/')
        .map_or((name, None), |(queue, instance)| (queue, Some(instance)));
    !queue.is_empty()
        && !queue.contains('#')
        && instance.is_none_or(|instance| !instance.is_empty() && !instance.contains('/'))
}

#[cfg(any(test, not(windows)))]
fn validate_print_destination(destination: Option<&str>) -> Result<()> {
    if destination.is_some_and(|name| !valid_print_destination(name)) {
        return Err(
            "印刷先はプリンター名またはプリンター名/インスタンス名で指定してください".into(),
        );
    }
    Ok(())
}

#[cfg(any(test, not(windows)))]
fn parse_printer_destinations(names: &[u8]) -> Vec<String> {
    let mut names = names
        .split(|&byte| byte == b'\n')
        .filter_map(|line| std::str::from_utf8(line).ok())
        .map(str::trim)
        .filter(|name| valid_print_destination(name))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    names.sort_unstable_by_key(|name| {
        let (queue, instance) = name.split_once('/').unwrap_or((name, ""));
        (
            queue.to_ascii_lowercase(),
            instance.to_owned(),
            name.clone(),
        )
    });
    names.dedup_by(|left, right| same_print_destination(left, right));
    names
}

#[cfg(not(windows))]
pub(crate) fn print_job(
    pages: &[Page],
    engine: &mut TextEngine,
    copies: Option<u16>,
    page_range: &str,
    destination: Option<&str>,
) -> Result<PrintReport> {
    validate_print_destination(destination)?;
    plan::validate_page_count(pages.len())?;
    let indices = output_indices(page_range, pages.len())?;
    plan::validate_paper(pages, indices.iter().copied())?;
    let pages: Vec<_> = indices.iter().map(|&index| &pages[index]).collect();
    let counts = plan::selected_copies(pages.iter().copied(), copies, 1)?;
    let (default_dpi, listed_options) =
        spool_queue_settings(&pages, |list| query_spool_options(destination, list));
    let (batches, report) =
        spool_batches_for(&pages, &indices, default_dpi, listed_options.as_deref())?;
    let batches: Vec<_> = batches
        .into_iter()
        .flat_map(|batch| {
            let mut start = batch.pages.start;
            counts[batch.pages.clone()]
                .chunk_by(|a, b| a == b)
                .map(move |group| {
                    let pages = start..start + group.len();
                    start = pages.end;
                    (
                        SpoolBatch {
                            pages,
                            options: batch.options.clone(),
                        },
                        group[0],
                    )
                })
        })
        .collect();
    // Finish every PDF before submitting anything to the OS queue.
    let files = batches
        .iter()
        .map(|(batch, _)| {
            let range = batch.pages.clone();
            spool_pdf(&pages[range.clone()], &indices[range.clone()], engine).map_err(|error| {
                let pages = spool_page_ranges(&indices[range]);
                format!("ページ {pages} の印刷用 PDF を準備できません: {error}")
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let batch_counts: Vec<_> = batches.iter().map(|(_, count)| *count).collect();
    let (order, job_copies) = if let [count] = batch_counts.as_slice() {
        (vec![0].into_iter(), *count)
    } else {
        (plan::variable_copy_indices(&batch_counts, true), 1)
    };
    for (submitted, index) in order.enumerate() {
        let (batch, _) = &batches[index];
        if let Err(error) = submit_spool_job(&files[index], &batch.options, job_copies, destination)
        {
            return Err(
                spool_submission_error(&indices[batch.pages.clone()], submitted, &error).into(),
            );
        }
    }
    Ok(report)
}

#[cfg(not(windows))]
struct SpoolPdf {
    directory: std::path::PathBuf,
    path: std::path::PathBuf,
}

#[cfg(not(windows))]
impl Drop for SpoolPdf {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_dir(&self.directory);
    }
}

#[cfg(not(windows))]
fn spool_pdf(pages: &[&Page], indices: &[usize], engine: &mut TextEngine) -> Result<SpoolPdf> {
    use std::os::unix::fs::DirBuilderExt;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let directory = std::env::temp_dir().join(format!(
        "wxele-print-{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    // The PDF writer atomically replaces its output, so protect the directory
    // containing both the final PDF and the writer's temporary file.
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&directory)
        .map_err(|e| e.to_string())?;
    let file = SpoolPdf {
        path: directory.join("pages.pdf"),
        directory,
    };
    crate::pdf::export_with_labels(pages, engine, &file.path, indices)?;
    Ok(file)
}

#[cfg(any(test, not(windows)))]
fn spool_job_command(
    path: &std::path::Path,
    options: &[String],
    copies: u16,
    destination: Option<&str>,
) -> std::process::Command {
    let mut command = std::process::Command::new("lpr");
    if let Some(destination) = destination {
        command.args(["-P", destination]);
    }
    // The PDF already contains the complete page layout, including handouts.
    command.arg(format!("-#{copies}"));
    for option in [
        "print-scaling=none",
        // Older CUPS filters use these flags for the same layout decision.
        "fitplot=false",
        "fit-to-page=false",
        // Let CUPS resolve the batch's media dimensions through the PPD.
        // lpr would otherwise import a saved PageSize or PageRegion preset.
        "PageSize=",
        "PageRegion=",
        // Keep the orientation in the PDF even when a saved queue preset rotates jobs.
        "orientation-requested=3",
        "landscape=false",
        "position=center",
        "number-up=1",
        "booklet=off",
        "page-border=none",
        "job-sheets=none",
        // Page selection is already baked into each batch PDF. Override any
        // saved queue range or odd/even filter across the supported page limit.
        "page-ranges=1-65535",
        "page-set=all",
        "outputorder=normal",
        // Disable queue mirroring for both standard and PPD-based filters.
        "mirror=false",
        "MirrorPrint=False",
        "collate=true",
        "multiple-document-handling=separate-documents-collated-copies",
    ]
    .into_iter()
    .chain(options.iter().map(String::as_str))
    {
        command.args(["-o", option]);
    }
    command.arg(path);
    command
}

#[cfg(not(windows))]
fn submit_spool_job(
    file: &SpoolPdf,
    options: &[String],
    copies: u16,
    destination: Option<&str>,
) -> Result<()> {
    let output = spool_job_command(&file.path, options, copies, destination)
        .output()
        .map_err(|e| format!("OS の lpr を起動できません: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(cups_command_error("lpr", &output))
    }
}

#[cfg(any(test, not(windows)))]
fn cups_command_error(command: &str, output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = [stderr.trim(), stdout.trim()]
        .into_iter()
        .find(|message| !message.is_empty());
    match detail {
        Some(message) => format!("{command} ({}) {message}", output.status),
        None => format!("{command} が異常終了しました ({})", output.status),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cups_media_matches_document_dimensions_for_every_stock() {
        for &(label, code, [width, height]) in crate::paper::PAPERS {
            let mut page = page(width, height);
            page.draws.push(Draw::PrintPaper(code));
            let media = spool_media(&page).unwrap();
            let custom = media.strip_prefix("media=Custom.");
            let dimensions = custom.unwrap_or_else(|| media.rsplit_once('_').unwrap().1);
            let tolerance = if custom.is_some() { 0.015 } else { 0.2 };
            let (size, factor) = if let Some(inches) = dimensions.strip_suffix("in") {
                (inches, 72.)
            } else {
                (dimensions.strip_suffix("mm").unwrap(), 72. / 25.4)
            };
            let (a, b) = size.split_once('x').unwrap();
            let [a, b] = [a, b].map(|value| value.parse::<f32>().unwrap() * factor);
            assert!(
                (a.min(b) - width.min(height)).abs() < tolerance
                    && (a.max(b) - width.max(height)).abs() < tolerance,
                "{label} ({code}) uses {media} for {width} × {height} pt"
            );
        }
    }

    #[test]
    fn cups_command_error_uses_exit_status_and_available_diagnostics() {
        #[cfg(unix)]
        use std::os::unix::process::ExitStatusExt;
        #[cfg(windows)]
        use std::os::windows::process::ExitStatusExt;
        let mut output = std::process::Output {
            #[cfg(windows)]
            status: std::process::ExitStatus::from_raw(7),
            #[cfg(unix)]
            status: std::process::ExitStatus::from_raw(7 << 8),
            stdout: b"queue unavailable\n".to_vec(),
            stderr: b" \r\n".to_vec(),
        };
        assert!(cups_command_error("lpstat", &output).ends_with("queue unavailable"));
        output.stderr = b"job rejected\n".to_vec();
        assert!(cups_command_error("lpr", &output).ends_with("job rejected"));
        output.stderr.clear();
        output.stdout.clear();
        let error = cups_command_error("lpstat", &output);
        assert!(error.starts_with("lpstat が異常終了"));
        assert!(error.contains('7'));
    }

    #[test]
    fn cups_submission_error_identifies_noncontiguous_original_pages() {
        let error = spool_submission_error(&[1, 2, 5], 1, "queue unavailable");
        assert!(error.contains("1 件を印刷キューに送信済み"));
        assert!(error.contains("ページ 2〜3、6"));
        assert!(error.ends_with("queue unavailable"));
    }

    #[test]
    fn cups_reports_original_page_for_unsupported_paper_dimensions() {
        let invalid = page(f32::NAN, 14400.);
        let error = spool_batches_for(&[&invalid], &[5], None, None)
            .err()
            .unwrap();
        assert!(error.to_string().contains("6ページ目"));
        let wide = page(14400., 792.);
        assert_eq!(spool_media(&wide).unwrap(), "media=Custom.279.40x5080.00mm");
        let tiny = page(0.001, 792.);
        let error = spool_batches_for(&[&tiny], &[7], None, None).err().unwrap();
        assert!(error.contains("8ページ目") && error.contains("0.01 mm"));
    }

    #[cfg(unix)]
    #[test]
    fn cups_spool_pdf_is_private_and_removed_on_drop() {
        use std::os::unix::fs::PermissionsExt;

        let mut engine = TextEngine::default();
        let page = page(612., 792.);
        let file = spool_pdf(&[&page], &[5], &mut engine).unwrap();
        let mode = std::fs::metadata(&file.directory)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0);
        let bytes = std::fs::read(&file.path).unwrap();
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(String::from_utf8_lossy(&bytes).contains("/St 6"));
        let directory = file.directory.clone();
        drop(file);
        assert!(!directory.exists());
    }

    #[test]
    fn cups_preserves_prepared_pdf_pages_without_booklet_imposition() {
        let path = std::path::Path::new("帳票 batch.pdf");
        let command = spool_job_command(path, &["media=iso_a4_210x297mm".into()], 2, None);
        assert_eq!(command.get_program(), "lpr");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                "-#2",
                "-o",
                "print-scaling=none",
                "-o",
                "fitplot=false",
                "-o",
                "fit-to-page=false",
                "-o",
                "PageSize=",
                "-o",
                "PageRegion=",
                "-o",
                "orientation-requested=3",
                "-o",
                "landscape=false",
                "-o",
                "position=center",
                "-o",
                "number-up=1",
                "-o",
                "booklet=off",
                "-o",
                "page-border=none",
                "-o",
                "job-sheets=none",
                "-o",
                "page-ranges=1-65535",
                "-o",
                "page-set=all",
                "-o",
                "outputorder=normal",
                "-o",
                "mirror=false",
                "-o",
                "MirrorPrint=False",
                "-o",
                "collate=true",
                "-o",
                "multiple-document-handling=separate-documents-collated-copies",
                "-o",
                "media=iso_a4_210x297mm",
                "帳票 batch.pdf",
            ],
        );
    }

    #[test]
    fn cups_named_destinations_are_deduplicated_and_passed_as_one_argument() {
        for invalid in ["", "Lab A4", "Lab_A4/", "Lab_A4/a/b", "Lab#A4", "Lab\0A4"] {
            assert!(
                validate_print_destination(Some(invalid)).is_err(),
                "{invalid:?}"
            );
        }
        assert!(validate_print_destination(None).is_ok());
        assert!(validate_print_destination(Some("Lab_A4/両面")).is_ok());
        assert_eq!(
            parse_printer_destinations(
                ["Lab_A4\r\n\nPrinter_日本\nlab_a4\nLab_A4/両面\nlab_a4/両面\ninvalid line\nLab_A4/\n/bad\nLab_A4/a/b\n".as_bytes(), b"bad\xff\n"].concat().as_slice(),
            ),
            ["Lab_A4", "Lab_A4/両面", "Printer_日本"],
        );
        let path = std::path::Path::new("帳票 batch.pdf");
        let command = spool_job_command(path, &[], 1, Some("Lab_A4/両面"));
        assert_eq!(
            command.get_args().take(3).collect::<Vec<_>>(),
            ["-P", "Lab_A4/両面", "-#1"]
        );
    }

    #[test]
    fn explicit_custom_paper_near_a4_is_not_substituted_with_stock() {
        use crate::model::{Content, Document, Kind, Sheet};
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        let mut custom = Sheet::new("Custom");
        sheets[0].print.range = "A1".into();
        custom.print.range = "A1".into();
        custom.print.custom_paper = Some([595.4, 841.9]);
        custom.print.landscape = true;
        sheets.push(custom);
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(spool_media(&pages[0]).unwrap(), "media=iso_a4_210x297mm");
        assert_eq!(
            spool_media(&pages[1]).unwrap(),
            "media=Custom.210.04x297.00mm"
        );
        let requested = plan::PaperRequest::for_page(&pages[1]).unwrap();
        assert!(requested.landscape);
        assert_eq!(requested.code, 0);
        assert_eq!(requested.tenths_mm, [2100, 2970]);
        assert_eq!([pages[1].width, pages[1].height], [841.9, 595.4]);

        let mut unnamed = page(841.9, 595.4);
        assert_eq!(
            spool_media(&unnamed).unwrap(),
            "media=Custom.210.04x297.00mm"
        );
        unnamed.draws.push(Draw::PrintPaper(9));
        assert_eq!(spool_media(&unnamed).unwrap(), "media=iso_a4_210x297mm");

        unnamed.width = 841.89;
        unnamed.height = 595.44;
        assert_eq!(plan::PaperRequest::for_page(&unnamed).unwrap().code, 9);
        unnamed.draws.clear();
        let windows = plan::PaperRequest::for_page(&unnamed).unwrap();
        assert_eq!(windows.code, 0);
        assert_eq!(windows.tenths_mm, [2101, 2970]);
    }

    fn page(width: f32, height: f32) -> Page {
        Page {
            width,
            height,
            draws: Vec::new(),
            label: String::new(),
        }
    }

    #[test]
    fn cups_batches_keep_supported_paper_sources_with_custom_media() {
        let pages = [Some(2), Some(2), Some(1), None, Some(256)].map(|source| Page {
            width: 432.125,
            height: 612.375,
            draws: source.map(Draw::PrintPaperSource).into_iter().collect(),
            label: String::new(),
        });
        let batches = spool_batches(&pages.each_ref(), None).unwrap();
        assert_eq!(batches.len(), 3);
        let media = &batches[2].options[0];
        assert!(media.starts_with("media=Custom."));
        assert_eq!(batches[0].pages, 0..2);
        assert_eq!(batches[0].options, [media, "InputSlot=Lower"]);
        assert_eq!(batches[1].pages, 2..3);
        assert_eq!(batches[1].options, [media, "InputSlot=Upper"]);
        assert_eq!(batches[2].pages, 3..5);
    }

    #[test]
    fn cups_batches_use_known_trays_and_keep_unmapped_sources_at_the_queue_default() {
        let pages = [
            None,
            Some(301),
            Some(1),
            Some(1),
            Some(2),
            Some(3),
            Some(4),
            Some(5),
            Some(11),
        ]
        .map(|source| Page {
            draws: source.map(Draw::PrintPaperSource).into_iter().collect(),
            ..page(595.28, 841.89)
        });
        let (batches, report) = spool_batches_for(
            &pages.each_ref(),
            &[2, 4, 6, 7, 8, 9, 10, 11, 12],
            None,
            Some("InputSlot/Media Source: *Top Bottom Middle Manual Envelope LargeCapacity"),
        )
        .unwrap();
        assert_eq!(report.paper_source_fallbacks, 1);
        assert_eq!(report.first_paper_source_fallback, Some((5, 301)));
        assert!(report.status().contains("5 ページ目の給紙指定 301"));
        assert_eq!(batches.len(), 7);
        assert_eq!(batches[0].pages, 0..2);
        assert_eq!(batches[0].options, ["media=iso_a4_210x297mm"]);
        assert_eq!(batches[1].pages, 2..4);
        for (batch, slot) in batches[1..].iter().zip([
            "Top",
            "Bottom",
            "Middle",
            "Manual",
            "Envelope",
            "LargeCapacity",
        ]) {
            assert_eq!(
                batch.options,
                ["media=iso_a4_210x297mm".into(), format!("InputSlot={slot}")]
            );
        }
        let (batches, report) = spool_batches_for(
            &pages.each_ref(),
            &[],
            None,
            Some("InputSlot/Media Source: *Auto Top"),
        )
        .unwrap();
        assert_eq!(report.paper_source_fallbacks, 6);
        assert_eq!(batches.len(), 3);
        assert_eq!(
            batches[1].options,
            ["media=iso_a4_210x297mm", "InputSlot=Top"]
        );
        assert_eq!(batches[2].pages, 4..9);
        assert_eq!(batches[2].options, ["media=iso_a4_210x297mm"]);

        let (batches, report) = spool_batches_for(
            &pages.each_ref(),
            &[],
            None,
            Some("PageSize/Media Size: *A4 Letter"),
        )
        .unwrap();
        assert_eq!(report.paper_source_fallbacks, 8);
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].pages, 0..9);
        assert_eq!(batches[0].options, ["media=iso_a4_210x297mm"]);
    }

    #[test]
    fn cups_uses_optional_trays_only_when_advertised() {
        let standard = [6, 8, 9, 10, 14];
        let pages = standard.map(|source| Page {
            draws: vec![Draw::PrintPaperSource(source)],
            ..page(595.28, 841.89)
        });
        let listing = "InputSlot/Media Source: *Upper EnvelopeManual Tractor AnySmallFormat AnyLargeFormat Cassette";
        let (batches, report) =
            spool_batches_for(&pages.each_ref(), &[], None, Some(listing)).unwrap();
        assert_eq!(report.paper_source_fallbacks, 0);
        assert_eq!(batches.len(), standard.len());
        for (batch, slot) in batches.iter().zip(listing.split_whitespace().skip(3)) {
            assert_eq!(
                batch.options,
                ["media=iso_a4_210x297mm".into(), format!("InputSlot={slot}")]
            );
        }
        for listing in [None, Some("InputSlot/Media Source: *Upper Manual")] {
            let (batches, report) =
                spool_batches_for(&pages.each_ref(), &[], None, listing).unwrap();
            assert_eq!(report.paper_source_fallbacks, standard.len());
            assert_eq!(batches.len(), 1);
            assert_eq!(batches[0].options, ["media=iso_a4_210x297mm"]);
        }
    }

    #[test]
    fn cups_automatic_source_overrides_the_queues_fixed_tray() {
        let default = page(595.28, 841.89);
        let automatic = Page {
            draws: vec![Draw::PrintPaperSource(7)],
            ..page(595.28, 841.89)
        };
        let pages = [&default, &automatic, &default];
        let (batches, report) = spool_batches_for(
            &pages,
            &[0, 3, 4],
            None,
            Some("InputSlot/Media Source: *Lower Auto Manual"),
        )
        .unwrap();
        assert_eq!(report.paper_source_fallbacks, 0);
        assert_eq!(batches.len(), 3);
        assert_eq!(batches[0].options, ["media=iso_a4_210x297mm"]);
        assert_eq!(
            batches[1].options,
            ["media=iso_a4_210x297mm", "InputSlot=Auto"]
        );
        assert_eq!(batches[2].options, batches[0].options);

        let (batches, report) = spool_batches_for(
            &pages,
            &[0, 3, 4],
            None,
            Some("InputSlot/Media Source: *Lower Manual"),
        )
        .unwrap();
        assert_eq!(report.first_paper_source_fallback, Some((4, 7)));
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].pages, 0..3);
    }

    #[test]
    fn cups_batches_keep_duplex_modes_and_queue_defaults_distinct() {
        use crate::model::PrintDuplex;
        let settings = [
            Some(PrintDuplex::ShortEdge),
            Some(PrintDuplex::ShortEdge),
            None,
            Some(PrintDuplex::SingleSided),
            Some(PrintDuplex::LongEdge),
        ];
        let pages = settings.map(|duplex| Page {
            width: 612.,
            height: 792.,
            draws: duplex.map(Draw::PrintDuplex).into_iter().collect(),
            label: String::new(),
        });
        let refs = pages.each_ref();
        let batches = spool_batches(&refs, None).unwrap();
        let modes: Vec<_> = batches
            .iter()
            .map(|batch| {
                let sides = batch
                    .options
                    .iter()
                    .find(|option| option.starts_with("sides="));
                (batch.pages.clone(), sides.map(String::as_str))
            })
            .collect();
        assert_eq!(
            modes,
            [
                (0..2, Some("sides=two-sided-short-edge")),
                (2..3, None),
                (3..4, Some("sides=one-sided")),
                (4..5, Some("sides=two-sided-long-edge")),
            ]
        );
        let (batches, _) = spool_batches_for(
            &refs,
            &[],
            None,
            spool_queue_settings(&refs, |list| {
                assert!(list);
                Some(
                    concat!(
                        "Duplex/Two-sided: *None DuplexNoTumble\n",
                        "JCLDuplex/Two-sided: *LongEdge False ShortEdge",
                    )
                    .into(),
                )
            })
            .1
            .as_deref(),
        )
        .unwrap();
        assert_eq!(batches[0].options.last().unwrap(), "JCLDuplex=ShortEdge");
        assert_eq!(batches[1].options.len(), 1);
        assert!(batches[2].options.contains(&"Duplex=None".into()));
        assert_eq!(batches[2].options.last().unwrap(), "JCLDuplex=False");
        assert!(batches[3].options.contains(&"Duplex=DuplexNoTumble".into()));
        assert_eq!(batches[3].options.last().unwrap(), "JCLDuplex=LongEdge");
    }

    #[test]
    fn cups_batches_keep_rotated_named_media_and_distinct_custom_pages_in_order() {
        let named = |stock: &str| {
            let [width, height] = crate::paper::dimensions(stock).unwrap();
            let mut page = page(width, height);
            page.draws
                .push(Draw::PrintPaper(crate::paper::code(stock).unwrap()));
            page
        };
        let mut custom = page(400., 500.);
        custom.draws.push(Draw::PrintPaper(0));
        let pages = [
            named("角形3号"),
            named("角形3号 (回転)"),
            custom,
            named("PRC 封筒 #10 (回転)"),
            named("封筒 #11"),
            named("Letter Small"),
        ];
        let batches = spool_batches(&pages.iter().collect::<Vec<_>>(), None).unwrap();
        let actual: Vec<_> = batches
            .iter()
            .map(|batch| (batch.pages.clone(), batch.options[0].as_str()))
            .collect();
        assert_eq!(
            actual,
            [
                (0..2, "media=jpn_kaku3_216x277mm"),
                (2..3, "media=Custom.141.11x176.39mm"),
                (3..4, "media=iso_c3_324x458mm"),
                (4..5, "media=na_number-11_4.5x10.375in"),
                (5..6, "media=na_letter_8.5x11in"),
            ]
        );
    }

    #[test]
    fn draft_sheet_suppresses_grid_and_requests_draft_quality_for_its_pages() {
        use crate::model::{Content, Document, Kind, Sheet};
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        let settings = &mut sheets[0].print;
        settings.range = "A1:B2".into();
        settings.grid = true;
        settings.draft = true;
        settings.print_dpi = [Some(600), Some(1200)];
        let cell = sheets[0].ensure_cell(1, 1);
        cell.input = "Draft".into();
        cell.display = cell.input.clone();
        cell.style.color = [51, 102, 153];
        let mut second = Sheet::new("Second");
        second.print.range = "A1:B2".into();
        second.print.grid = true;
        sheets.push(second);
        let mut third = sheets[1].clone();
        third.name = "Colored".into();
        third.gridline_color = Some([51, 102, 153]);
        sheets.push(third);
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 3);
        let grid_colors = |page: &Page| {
            page.draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Line { color, .. } => Some(*color),
                    _ => None,
                })
                .collect::<std::collections::BTreeSet<_>>()
        };
        assert!(grid_colors(&pages[0]).is_empty());
        assert!(!crate::print_color::is_grayscale(&pages[0]));
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw,
            Draw::Glyph(glyph) if glyph.color == [51, 102, 153]
        )));
        assert_eq!(grid_colors(&pages[1]), [[0; 3]].into());
        assert_eq!(grid_colors(&pages[2]), [[51, 102, 153]].into());
        let editor = crate::cells::sheet_draws(
            &Sheet::new("Editor"),
            &[(1, 0., 15.)],
            &[(1, 0., 48.)],
            &mut TextEngine::default(),
            1.,
            true,
        );
        assert!(editor.iter().any(|draw| matches!(
            draw,
            Draw::Line {
                color: [210, 216, 224],
                ..
            }
        )));
        assert_eq!(page_resolution(&pages[0]), [None; 2]);
        let batches = spool_batches(&pages.iter().collect::<Vec<_>>(), None).unwrap();
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].pages, 0..1);
        assert!(
            !batches[0]
                .options
                .iter()
                .any(|option| option == "print-color-mode=monochrome")
        );
        assert!(
            batches[0]
                .options
                .iter()
                .any(|option| option == "print-quality=3")
        );
        assert_eq!(batches[1].pages, 1..3);
        assert!(
            !batches[1]
                .options
                .iter()
                .any(|option| option == "print-color-mode=monochrome")
        );
        assert!(
            !batches[1]
                .options
                .iter()
                .any(|option| option == "print-quality=3")
        );
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].print.black_and_white = true;
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert!(crate::print_color::is_grayscale(&pages[0]));
        assert!(page_is_draft(&pages[0]));
        let batches = spool_batches(&pages.iter().collect::<Vec<_>>(), None).unwrap();
        assert!(
            batches[0]
                .options
                .iter()
                .any(|option| option == "print-color-mode=monochrome")
        );
    }

    #[test]
    fn cups_resolution_defaults_preserve_the_unspecified_axis() {
        let defaults = parse_spool_default_resolution(
            "printer-info='Example printer-resolution=42dpi queue' \
             printer-resolution-default=\"600x1200dpi\"",
        );
        assert_eq!(defaults, Some([600, 1200]));
        let listed = parse_listed_spool_resolution(
            "Quality/Print Quality: *300dpi 600dpi\nResolution/Output Resolution: 300dpi *600x1200dpi 1200dpi",
        );
        assert_eq!(listed, defaults);
        assert_eq!(
            parse_listed_spool_resolution("Resolution/Output Resolution: 300dpi 600dpi"),
            None
        );
        assert_eq!(
            parse_spool_default_resolution("printer-resolution-default=300dpi Resolution=600dpi"),
            Some([600; 2])
        );
        assert_eq!(
            parse_spool_default_resolution(
                "printer-resolution=1200dpi Resolution=600dpi printer-resolution-default=300dpi"
            ),
            Some([1200; 2])
        );
        assert_eq!(
            parse_spool_default_resolution("printer-resolution=100x200dpcm"),
            Some([254, 508])
        );
        assert_eq!(
            parse_spool_default_resolution("Resolution='300X600DPI'"),
            Some([300, 600])
        );
        assert_eq!(
            parse_spool_default_resolution("printer-resolution=0dpi Resolution=600dpi"),
            Some([600; 2])
        );
        assert_eq!(
            parse_spool_default_resolution("printer-info=\"Office printer-resolution=600dpi\""),
            None
        );
        let mut horizontal = page(612., 792.);
        horizontal
            .draws
            .push(Draw::PrintResolution([Some(300), None]));
        let mut vertical = page(612., 792.);
        vertical
            .draws
            .push(Draw::PrintResolution([None, Some(300)]));
        let default_page = page(612., 792.);
        let batches = spool_batches(&[&horizontal, &vertical, &default_page], listed).unwrap();
        assert!(
            batches[0]
                .options
                .iter()
                .any(|value| value == "printer-resolution=300x1200dpi")
        );
        assert!(
            batches[1]
                .options
                .iter()
                .any(|value| value == "printer-resolution=600x300dpi")
        );
        assert!(
            !batches[2]
                .options
                .iter()
                .any(|value| value.starts_with("printer-resolution="))
        );
    }

    #[test]
    fn cups_listed_resolution_prefers_standard_keys_regardless_of_listing_order() {
        let driver = "JCLResolution/Driver: *600x1200dpi 1200dpi";
        let standard = "printer-resolution/Resolution: *300x600dpi 600dpi";
        for listing in [
            format!("{driver}\n{standard}"),
            format!("{standard}\n{driver}"),
        ] {
            assert_eq!(parse_listed_spool_resolution(&listing), Some([300, 600]));
        }
        let listing = format!(
            "{driver}\nResolution/Quality: *300x600dpi\nprinter-resolution/Resolution: *Auto"
        );
        assert_eq!(parse_listed_spool_resolution(&listing), Some([300, 600]));
        assert_eq!(parse_listed_spool_resolution(driver), Some([600, 1200]));
    }

    #[test]
    fn cups_partial_resolution_uses_saved_driver_options_before_queue_defaults() {
        let mut sheet = page(595.28, 841.89);
        sheet.draws.push(Draw::PrintResolution([Some(300), None]));
        for key in ["SetResolution", "JCLResolution", "CNRes_PGP"] {
            let (resolution, listing) = spool_queue_settings(&[&sheet], |list| {
                Some(if list {
                    format!("{key}/Resolution: *600dpi 600x1200dpi 300x1200dpi")
                } else {
                    format!("printer-resolution-default=600dpi {key}=600x1200dpi")
                })
            });
            let (batches, _) =
                spool_batches_for(&[&sheet], &[], resolution, listing.as_deref()).unwrap();
            assert_eq!(
                batches[0].options,
                [
                    "media=iso_a4_210x297mm".to_owned(),
                    "printer-resolution=300x1200dpi".to_owned(),
                    format!("{key}=300x1200dpi"),
                ]
            );
        }
    }

    #[test]
    fn cups_tray_and_resolution_share_one_option_listing() {
        let mut sheet = page(595.28, 841.89);
        sheet.draws.extend([
            Draw::PrintResolution([Some(300), None]),
            Draw::PrintPaperSource(4),
        ]);
        let mut queries = Vec::new();
        let (resolution, listing) = spool_queue_settings(&[&sheet], |list| {
            queries.push(list);
            Some(if list {
                "Resolution/Resolution: *600x1200dpi 300x1200DPI\nInputSlot/Source: *Top Manual"
                    .into()
            } else {
                "copies=1".into()
            })
        });
        assert_eq!(queries, [false, true]);
        let (batches, _) =
            spool_batches_for(&[&sheet], &[], resolution, listing.as_deref()).unwrap();
        assert_eq!(
            batches[0].options,
            [
                "media=iso_a4_210x297mm",
                "InputSlot=Manual",
                "printer-resolution=300x1200dpi",
                "Resolution=300x1200DPI",
            ]
        );
    }

    #[test]
    fn cups_sets_advertised_monochrome_color_model_only_for_grayscale_pages() {
        let color = page(595.28, 841.89);
        let gray = Page {
            draws: vec![Draw::Grayscale],
            ..page(595.28, 841.89)
        };
        let pages = [&color, &gray];
        let (_, listing) = spool_queue_settings(&pages, |list| {
            assert!(list);
            Some("ColorModel/Print Mode: *RGB FastGray DeviceGray Gray".into())
        });
        let (batches, _) = spool_batches_for(&pages, &[], None, listing.as_deref()).unwrap();
        assert_eq!(batches[0].options, ["media=iso_a4_210x297mm"]);
        assert_eq!(
            batches[1].options,
            [
                "media=iso_a4_210x297mm",
                "print-color-mode=monochrome",
                "ColorModel=Gray",
            ]
        );

        let (batches, _) =
            spool_batches_for(&pages, &[], None, Some("ColorModel/Print Mode: *RGB CMYK")).unwrap();
        assert_eq!(
            batches[1].options,
            ["media=iso_a4_210x297mm", "print-color-mode=monochrome",]
        );
    }

    #[test]
    fn cups_sets_only_advertised_ppd_choices_matching_both_resolution_axes() {
        let mut sheet = page(595.28, 841.89);
        sheet
            .draws
            .push(Draw::PrintResolution([Some(600), Some(1200)]));
        let (defaults, listing) = spool_queue_settings(&[&sheet], |list| {
            assert!(list);
            Some(
                "Resolution/Quality: *300dpi 600dpi\nJCLResolution/Quality: *300dpi 600x1200dpi"
                    .into(),
            )
        });
        let (batches, _) = spool_batches_for(&[&sheet], &[], defaults, listing.as_deref()).unwrap();
        assert_eq!(
            batches[0].options,
            [
                "media=iso_a4_210x297mm",
                "printer-resolution=600x1200dpi",
                "JCLResolution=600x1200dpi",
            ]
        );
    }

    #[test]
    fn draft_quality_overrides_numeric_resolution_in_the_print_plan() {
        let mut draft = page(612., 792.);
        draft.draws.extend([
            Draw::PrintResolution([Some(600), Some(1200)]),
            Draw::DraftPrintQuality,
        ]);
        let mut normal = page(612., 792.);
        normal
            .draws
            .push(Draw::PrintResolution([Some(600), Some(1200)]));
        assert_eq!(page_resolution(&draft), [None; 2]);
        assert_eq!(page_resolution(&normal), [Some(600), Some(1200)]);
        let batches = spool_batches(&[&draft, &normal], None).unwrap();
        assert_eq!(batches.len(), 2);
        assert!(
            batches[0]
                .options
                .iter()
                .any(|option| option == "print-quality=3")
        );
        assert!(
            !batches[0]
                .options
                .iter()
                .any(|option| option.starts_with("printer-resolution="))
        );
        assert!(
            batches[1]
                .options
                .iter()
                .any(|option| option == "printer-resolution=600x1200dpi")
        );
    }

    #[test]
    fn spreadsheet_resolution_follows_selected_pages_and_splits_mixed_spool_requests() {
        use crate::model::{Content, Document, Kind, Sheet};
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].print.range = "A1:A1".into();
        sheets[0].print.print_dpi = [Some(600), Some(1200)];
        let mut second = Sheet::new("Second");
        second.print.range = "A1:A1".into();
        second.print.print_dpi = [Some(300), None];
        second.print.custom_paper = Some([500., 700.]);
        sheets.push(second);
        let pages = crate::layout::print_pages_for(
            &doc,
            &mut TextEngine::default(),
            crate::layout::PrintScope::Workbook,
        )
        .unwrap();
        assert_eq!(pages.len(), 2);
        assert_eq!(page_resolution(&pages[0]), [Some(600), Some(1200)]);
        assert_eq!(page_resolution(&pages[1]), [Some(300), None]);
        let batches = spool_batches(&pages.iter().collect::<Vec<_>>(), None).unwrap();
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].pages, 0..1);
        assert_eq!(batches[1].pages, 1..2);
        assert!(
            batches[1]
                .options
                .iter()
                .any(|option| option.starts_with("media=Custom."))
        );
        assert!(
            batches[0]
                .options
                .iter()
                .any(|option| option == "printer-resolution=600x1200dpi")
        );
        assert!(
            batches[1]
                .options
                .iter()
                .any(|option| option == "printer-resolution=300dpi")
        );
        let selected = plan::select_pages(&pages, &[(2, 2)]).unwrap();
        let selected_batches = spool_batches(&selected, Some([600, 1200])).unwrap();
        assert_eq!(selected_batches[0].pages, 0..1);
        assert!(
            selected_batches[0]
                .options
                .iter()
                .any(|option| option.starts_with("media=Custom."))
        );
        assert!(
            selected_batches[0]
                .options
                .iter()
                .any(|option| option == "printer-resolution=300x1200dpi")
        );
        assert_eq!(spool_resolution(selected[0], None), Some([300, 300]));
        assert_eq!(spool_resolution(&pages[0], None), Some([600, 1200]));
    }

    #[test]
    fn reverse_order_is_applied_after_selection() {
        assert_eq!(output_indices("逆順", 3).unwrap(), [2, 1, 0]);
        assert_eq!(output_indices("逆順　偶数 ２〜８", 9).unwrap(), [7, 5, 3, 1]);
        assert_eq!(output_indices("Reverse odd 1,3-6,5:", 7).unwrap(), [6, 4, 2, 0]);
        assert_eq!(output_indices("reverse 1,3,2", 5).unwrap(), [2, 1, 0]);
        for invalid in ["逆順 偶数 1", "reverse reverse", "逆順 0", "reverse 3-1"] {
            assert!(output_indices(invalid, 4).is_err());
        }
    }

    #[test]
    fn preview_menu_keeps_numeric_limits_across_manual_duplex_passes() {
        use super::PageOption::*;
        let apply = |option: super::PageOption, text: &str| option.apply(text, 0, 8).unwrap();
        let front = apply(Odd, " ２〜６、８ ");
        assert_eq!(output_indices(&front, 8).unwrap(), [2, 4]);
        let back = apply(ToggleReverse, &apply(Even, &front));
        assert_eq!(output_indices(&back, 8).unwrap(), [7, 5, 3, 1]);
        assert_eq!(apply(Both, &back), "逆順 ２〜６、８");
        assert_eq!(apply(Both, &apply(ToggleReverse, &back)), "２〜６、８");
        assert_eq!(apply(Odd, "REVERSE　Even 3:"), "逆順 奇数 3:");
        assert_eq!(apply(ToggleReverse, "逆順"), "");
        assert!(output_indices(&apply(Even, "1"), 8).is_err());
        assert!(output_indices(&apply(Both, "奇数 xyz"), 8).is_err());
    }

    #[test]
    fn preview_page_edits_use_original_numbers_and_keep_exclusions_safe() {
        use super::PageOption::*;
        let omit = |text: &str, page, count| ExcludeCurrent.apply(text, page, count);
        let range = omit("逆順 偶数 ２〜６、４〜８", 3, 8).unwrap();
        assert_eq!(output_indices(&range, 8).unwrap(), [7, 5, 1]);
        let range = omit(&range, 7, 8).unwrap();
        assert_eq!(output_indices(&range, 8).unwrap(), [5, 1]);
        assert!(omit("奇数", 0, 2).is_err());
        assert!(omit("逆順 3:", 1, 5).is_err());
        assert!(omit("invalid", 0, 3).is_err());
        assert!(omit("", 0, 1).is_err());
        let large = omit("odd", 200, 1000).unwrap();
        assert_eq!(output_indices(&large, 1000).unwrap().len(), 499);
        assert_eq!(FromCurrent.apply("奇数", 2, 6).unwrap(), "3:");
        assert_eq!(ThroughCurrent.apply("逆順", 2, 6).unwrap(), ":3");
    }

    #[test]
    fn odd_and_even_pages_follow_preview_numbers_even_for_disjoint_ranges() {
        for (input, pages) in [
            ("奇数", vec![1, 3, 5, 7]),
            ("偶数ページ", vec![2, 4, 6]),
            ("Odd ５：、：３、３", vec![1, 3, 5, 7]),
            ("EVEN 3-6", vec![4, 6]),
            ("奇数　２〜６", vec![3, 5]),
        ] {
            let selected = page_ranges(input, 7).unwrap();
            assert_eq!(selected, pages.into_iter().map(|n| (n, n)).collect::<Vec<_>>());
        }
        for input in ["偶数", "even 1", "odd 2", "奇数 偶数", "odd 1,"] {
            assert!(page_ranges(input, 1).is_err(), "{input}");
        }
        assert_eq!(page_ranges("even", 600).unwrap().len(), 300);
        assert_eq!(page_ranges("odd", 65535).unwrap().last(), Some(&(65535, 65535)));
        assert!(page_ranges("even", 65536).is_err());
    }

    #[test]
    fn filtered_pages_keep_long_parity_runs_and_exclusions_in_output_order() {
        for spec in ["逆順 偶数", "奇数"] {
            let mut pages = output_indices(spec, 600).unwrap();
            pages.drain(99..102);
            let expected = pages.clone();
            let range = filtered_page_range(&mut pages, 600).unwrap();
            assert_eq!(output_indices(&range, 600).unwrap(), expected);
        }
        assert!(filtered_page_range(&mut [], 600).is_err());
    }

    #[test]
    fn print_page_range_is_one_based_and_preserves_prepared_pages() {
        assert!(page_ranges("  ", 12).unwrap().is_empty());
        assert_eq!(page_ranges("3", 12).unwrap(), [(3, 3)]);
        assert_eq!(
            page_ranges("2 - 3、1，3", 12).unwrap(),
            [(2, 3), (1, 1), (3, 3)]
        );
        assert_eq!(
            page_ranges("２－３、＋１，４〜５，６～７", 12).unwrap(),
            [(2, 3), (1, 1), (4, 5), (6, 7)]
        );
        assert_eq!(
            page_ranges("２–３、４−６、７：８,9:10", 12).unwrap(),
            [(2, 3), (4, 6), (7, 8), (9, 10)]
        );
        assert!(page_ranges("−2", 12).is_err());
        assert_eq!(page_ranges("：２、５：", 6).unwrap(), [(1, 2), (5, 6)]);
        assert!(page_ranges("7:", 6).is_err());
        let error = page_ranges("２、６５５３６：", 6).unwrap_err();
        assert!(
            error.contains("2番目")
                && error.contains("65536ページ目")
                && error.contains("全6ページ"),
            "{error}"
        );
        assert!(
            page_ranges("１：", 65_536)
                .unwrap_err()
                .contains("65535ページ目まで")
        );
        assert!(
            page_ranges("１、５：２", 6)
                .unwrap_err()
                .to_string()
                .contains("2番目")
        );
        assert!(
            page_ranges("７：", 6)
                .unwrap_err()
                .to_string()
                .contains("全6ページ")
        );
        for (input, missing) in [
            ("2、7", "7"),
            ("2、3-7", "7"),
            ("2、:7", "7"),
            ("2、7-3", "7"),
            ("２、０：", "0"),
            ("２、：０", "0"),
        ] {
            let error = page_ranges(input, 6).unwrap_err();
            assert!(
                error.contains("2番目")
                    && error.contains(&format!("{missing}ページ目"))
                    && error.contains("全6ページ"),
                "{error}"
            );
        }
        for invalid in [
            "0",
            "3-2",
            "2-",
            "1,,3",
            "65536",
            "1,",
            "２～",
            "：",
            "1:2-3",
            "０",
            "６５５３６",
        ] {
            assert!(page_ranges(invalid, 12).is_err());
        }
        let mut pages = [page(612., 792.), page(595.28, 841.89), page(612., 792.)];
        pages[1].label = "sheet page 7".into();
        assert_eq!(plan::select_pages(&pages, &[]).unwrap().len(), 3);
        let range = plan::select_pages(&pages, &[(3, 3), (2, 2), (2, 2)]).unwrap();
        assert_eq!(range.len(), 2);
        assert_eq!(range[0].label, "sheet page 7");
        assert_eq!(range[0].width, 595.28);
        assert!(std::ptr::eq(range[0], &pages[1]));
        let separate = plan::select_pages(&pages, &[(3, 3), (1, 1)]).unwrap();
        assert!(std::ptr::eq(separate[0], &pages[0]));
        assert!(std::ptr::eq(separate[1], &pages[2]));
        for invalid in [(0, 2), (2, 1), (1, 4)] {
            assert!(plan::select_pages(&pages, &[(1, 1), invalid]).is_err());
        }
        let copies = 30_000;
        assert!(plan::validate_copies(pages.len(), copies).is_err());
        assert!(plan::validate_copies(range.len(), copies).is_ok());
        pages[0].width = f32::NAN;
        assert!(plan::validate_paper(&pages, [1, 2]).is_ok());
        assert!(
            plan::validate_paper(&pages, [0, 2])
                .unwrap_err()
                .to_string()
                .contains("1ページ目")
        );
    }

    #[test]
    fn print_copies_keep_page_order_and_validate_total_before_spooling() {
        let mut pages = [page(612., 792.), page(612., 792.)];
        pages[0].label = "A".into();
        pages[1].label = "B".into();
        let order = |collate| {
            plan::copy_order(&pages, 3, collate)
                .map(|page| page.label.as_str())
                .collect::<String>()
        };
        assert_eq!(order(true), "ABABAB");
        assert_eq!(order(false), "AAABBB");
        assert!(plan::validate_copies(2, 32767).is_ok());
        assert!(plan::validate_copies(3, 32767).is_err());
        assert!(plan::validate_copies(1, 0).is_err());
    }

    #[test]
    fn docx_rounded_paper_dimensions_select_stock_without_resizing_pages() {
        use crate::{
            formats::docx,
            model::{Document, Kind},
        };
        let mut doc = Document::new(Kind::Document);
        doc.set_text("A4");
        let template = docx::write(&doc).unwrap();
        for (width, height, code, stock, media) in [
            (11906, 16838, None, 9, "iso_a4_210x297mm"),
            (16838, 11906, None, 9, "iso_a4_210x297mm"),
            (11907, 16839, None, 9, "iso_a4_210x297mm"),
            (11906, 16838, Some("1"), 9, "iso_a4_210x297mm"),
            (11906, 16838, Some("240"), 9, "iso_a4_210x297mm"),
            (11906, 16838, Some("invalid"), 9, "iso_a4_210x297mm"),
            (11908, 16838, None, 9, "Custom.210.04x297.00mm"),
            (11906, 16838, Some("0"), 0, "Custom.210.01x297.00mm"),
        ] {
            let mut package = template.clone();
            let mut root = package.get("word/document.xml").unwrap();
            let size = root
                .child_mut("body")
                .unwrap()
                .child_mut("sectPr")
                .unwrap()
                .child_mut("pgSz")
                .unwrap();
            size.set("w:w", &width.to_string());
            size.set("w:h", &height.to_string());
            size.remove_attribute("w:code");
            if let Some(code) = code {
                size.set("w:code", code);
            }
            if width > height {
                size.set("w:orient", "landscape");
            }
            package.put("word/document.xml", &root);
            let doc = docx::read(package).unwrap();
            let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
            assert_eq!(pages.len(), 1);
            let page = &pages[0];
            assert_eq!(
                [page.width, page.height],
                [width as f32 / 20., height as f32 / 20.]
            );
            assert_eq!(plan::PaperRequest::for_page(page).unwrap().code, stock);
            assert_eq!(spool_media(page).unwrap(), format!("media={media}"));
        }
    }

    #[test]
    fn cups_media_selects_stock_without_overriding_pdf_orientation() {
        for (stock, expected) in [
            ("Folio", "media=na_foolscap_8.5x13in"),
            ("ドイツ標準連続用紙", "media=na_fanfold-eur_8.5x12in"),
            ("ドイツ Legal 連続用紙", "media=na_foolscap_8.5x13in"),
        ] {
            let [w, h] = crate::paper::dimensions(stock).unwrap();
            let mut sheet = page(w, h);
            sheet
                .draws
                .push(Draw::PrintPaper(crate::paper::code(stock).unwrap()));
            assert_eq!(spool_media(&sheet).unwrap(), expected);
        }
        let mut custom = page(612., 936.);
        custom.draws.push(Draw::PrintPaper(0));
        assert_eq!(
            spool_media(&custom).unwrap(),
            "media=Custom.215.90x330.20mm"
        );
        let [width, height] = crate::paper::dimensions("はがき").unwrap();
        let postcards = [page(width, height), page(height, width)];
        assert_eq!(
            spool_media(&postcards[0]).unwrap(),
            "media=jpn_hagaki_100x148mm"
        );
        assert_eq!(
            spool_batches(&[&postcards[0], &postcards[1]], None).unwrap()[0].pages,
            0..2
        );
        let [envelope_width, envelope_height] = crate::paper::dimensions("長形3号 (回転)").unwrap();
        assert_eq!(
            spool_media(&page(envelope_width, envelope_height)).unwrap(),
            "media=jpn_chou3_120x235mm"
        );
        for (stock, media) in [
            ("封筒 110 × 230 mm", "media=om_italian_110x230mm"),
            ("Letter Plus", "media=na_letter-plus_8.5x12.69in"),
            ("15 × 11 in", "media=na_11x15_11x15in"),
            ("12 × 11 in", "media=na_11x12_11x12in"),
        ] {
            let [width, height] = crate::paper::dimensions(stock).unwrap();
            for (width, height) in [(width, height), (height, width)] {
                assert_eq!(spool_media(&page(width, height)).unwrap(), media);
            }
        }
        assert_eq!(
            spool_media(&page(400., 310.5)).unwrap(),
            "media=Custom.109.54x141.11mm"
        );
        assert_eq!(
            spool_batches(&[&postcards[0], &page(612., 792.), &postcards[1]], None)
                .unwrap()
                .into_iter()
                .map(|batch| batch.pages)
                .collect::<Vec<_>>(),
            [0..1, 1..2, 2..3]
        );
    }
}
