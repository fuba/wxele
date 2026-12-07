//! Physical page coordinates and bounded raster bands, independent of OS calls.
use crate::{
    Result,
    layout::{Page, TextEngine},
};
pub const MAX_BAND_PIXELS: u32 = 4 * 1024 * 1024;

fn preferred_stock(page: &Page) -> Option<u32> {
    page.draws.iter().find_map(|draw| match draw {
        crate::layout::Draw::PrintPaper(code) => Some(*code),
        _ => None,
    })
}

fn named_stock(
    sides: [f32; 2],
    preferred: Option<u32>,
    to_device_units: fn(f32) -> u32,
) -> Option<&'static (&'static str, u32, [f32; 2])> {
    if preferred == Some(0) {
        return None;
    }
    let device_size = sides.map(to_device_units);
    crate::paper::PAPERS
        .iter()
        .filter(|(_, code, [w, h])| {
            let stock = [w.min(*h), w.max(*h)];
            (stock[0] - sides[0]).abs() < 0.2
                && (stock[1] - sides[1]).abs() < 0.2
                && (preferred == Some(*code) || stock.map(to_device_units) == device_size)
        })
        .min_by_key(|(_, code, _)| Some(*code) != preferred)
}

fn windows_tenths_mm(points: f32) -> u32 {
    (f64::from(points) * 254. / 72.).round() as u32
}

pub(super) fn cups_hundredths_mm(points: f32) -> u32 {
    (f64::from(points) * 2540. / 72.).round() as u32
}

pub(crate) fn preview_stock_name(page: &Page, windows_printer: bool) -> Option<&'static str> {
    let sides = [page.width.min(page.height), page.width.max(page.height)];
    let units = if windows_printer {
        windows_tenths_mm
    } else {
        cups_hundredths_mm
    };
    named_stock(sides, preferred_stock(page), units).map(|stock| stock.0)
}

#[cfg(any(test, not(windows)))]
pub(super) fn spool_stock(page: &Page) -> Result<u32> {
    if !crate::paper::valid([page.width, page.height]) {
        return Err("印刷用紙の寸法が不正です".into());
    }
    let sides = [page.width.min(page.height), page.width.max(page.height)];
    Ok(named_stock(sides, preferred_stock(page), cups_hundredths_mm).map_or(0, |stock| stock.1))
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub struct PaperRequest {
    pub landscape: bool,
    pub code: i16,
    pub tenths_mm: [i16; 2],
}
impl PaperRequest {
    pub fn new(width: f32, height: f32) -> Result<Self> {
        Self::with_stock(width, height, None)
    }

    pub(super) fn for_page(page: &Page) -> Result<Self> {
        Self::with_stock(page.width, page.height, preferred_stock(page))
    }

    #[cfg(windows)]
    pub(super) fn equivalent_stocks(self, page: &Page) -> impl Iterator<Item = Self> {
        let sides = [page.width.min(page.height), page.width.max(page.height)];
        let landscape = page.width > page.height;
        crate::paper::PAPERS
            .iter()
            .filter_map(move |&(_, code, [width, height])| {
                let code = i16::try_from(code).ok()?;
                if code == self.code {
                    return None;
                }
                let stock = [width.min(height), width.max(height)];
                let tenths_mm = stock.map(|points| windows_tenths_mm(points) as i16);
                (tenths_mm == self.tenths_mm
                    && (stock[0] - sides[0]).abs() < 0.2
                    && (stock[1] - sides[1]).abs() < 0.2)
                    .then_some(Self {
                        landscape: landscape != (width > height),
                        code,
                        tenths_mm,
                    })
            })
            .chain((self.code != 0).then_some(Self {
                landscape,
                code: 0,
                tenths_mm: self.tenths_mm,
            }))
    }

    fn with_stock(width: f32, height: f32, preferred: Option<u32>) -> Result<Self> {
        if !crate::paper::valid([width, height]) {
            return Err("印刷用紙の寸法が不正です".into());
        }
        let sides = [width.min(height), width.max(height)];
        let mm = sides.map(windows_tenths_mm);
        if mm
            .iter()
            .any(|&value| value == 0 || value > i16::MAX as u32)
        {
            return Err("用紙寸法がプリンタードライバーの上限を超えています".into());
        }
        let stock = named_stock(sides, preferred, windows_tenths_mm);
        let native_is_wide = stock.is_some_and(|(_, _, size)| size[0] > size[1]);
        Ok(Self {
            landscape: (width > height) != native_is_wide,
            code: stock.map_or(0, |p| p.1 as i16),
            tenths_mm: mm.map(|v| v as i16),
        })
    }
}
#[derive(Debug, Clone, Copy)]
pub struct DeviceCaps {
    pub dpi: [i32; 2],
    pub physical: [i32; 2],
    pub printable: [i32; 2],
    pub offset: [i32; 2],
}
#[derive(Debug, Clone, serde::Serialize)]
pub struct PagePlan {
    pub paper: PaperRequest,
    pub requested_dpi: [Option<u32>; 2],
    pub draft: bool,
    pub monochrome: bool,
    pub scale: f32,
    pub raster: [u32; 2],
    pub origin: [i32; 2],
    pub destination: [i32; 2],
    pub(super) dpi: [i32; 2],
    printable: [i32; 2],
    band_rows: u32,
}
#[derive(Debug, Clone, Copy)]
pub struct Band {
    pub top: u32,
    pub rows: u32,
}
impl PagePlan {
    #[cfg(windows)]
    pub(super) fn resolution_mismatch(&self) -> bool {
        self.requested_dpi
            .iter()
            .zip(self.dpi)
            .any(|(requested, actual)| {
                requested.is_some_and(|dpi| i64::from(dpi) != i64::from(actual))
            })
    }

    pub fn new(page: &Page, caps: DeviceCaps) -> Result<Self> {
        let paper = PaperRequest::for_page(page)?;
        Self::for_stock(page, caps, paper)
    }

    pub(super) fn for_stock(page: &Page, caps: DeviceCaps, paper: PaperRequest) -> Result<Self> {
        let custom = paper.code == 0 || preferred_stock(page) == Some(0);
        for i in 0..2 {
            if !(36..=9600).contains(&caps.dpi[i])
                || caps.physical[i] <= 0
                || caps.printable[i] <= 0
                || caps.offset[i] < 0
                || i64::from(caps.offset[i]) + i64::from(caps.printable[i])
                    > i64::from(caps.physical[i]) + 2
            {
                return Err("プリンターの解像度・印字領域が不正です".into());
            }
        }
        let actual = std::array::from_fn::<_, 2, _>(|axis| {
            f64::from(caps.physical[axis]) * 25.4 / f64::from(caps.dpi[axis])
        });
        let wanted = [page.width, page.height].map(|points| f64::from(points) * 25.4 / 72.);
        for i in 0..2 {
            let tolerance = if custom {
                25.4 / f64::from(caps.dpi[i]) + 0.1
            } else {
                2.
            };
            if (actual[i] - wanted[i]).abs() > tolerance {
                return Err(format!(
                    "プリンターが指定用紙寸法を受理していません。指定 {:.2} × {:.2} mm、ドライバー {:.2} × {:.2} mm。指定寸法で保存するには「PDF 出力」を使ってください。",
                    wanted[0], wanted[1], actual[0], actual[1],
                ));
            }
        }
        // Rasterize at the finer device axis, within the rendering cap. The
        // printer downsamples the coarser axis while preserving physical size.
        let scale = caps.dpi[0].max(caps.dpi[1]).clamp(72, 600) as f32 / 72.;
        let raster = [
            (page.width * scale).ceil() as u32,
            (page.height * scale).ceil() as u32,
        ];
        if raster.contains(&0) || raster[0] > MAX_BAND_PIXELS {
            return Err("印刷画像の寸法が上限を超えています".into());
        }
        Ok(Self {
            paper,
            requested_dpi: super::page_resolution(page),
            draft: super::page_is_draft(page),
            monochrome: crate::print_color::is_grayscale(page),
            scale,
            raster,
            origin: caps.offset.map(|v| -v),
            destination: [
                (page.width as f64 * caps.dpi[0] as f64 / 72.).round() as i32,
                (page.height as f64 * caps.dpi[1] as f64 / 72.).round() as i32,
            ],
            dpi: caps.dpi,
            printable: caps.printable,
            band_rows: (MAX_BAND_PIXELS / raster[0]).min(1024),
        })
    }
    pub fn bands(&self) -> impl Iterator<Item = Band> + '_ {
        (0..self.raster[1])
            .step_by(self.band_rows as usize)
            .map(|top| Band {
                top,
                rows: self.band_rows.min(self.raster[1] - top),
            })
    }
    pub fn intersects_printable(&self, band: Band) -> bool {
        let [x, y, w, h] = self.destination(band);
        h > 0
            && x < i32::MAX - w
            && y < i32::MAX - h
            && x + w > 0
            && y + h > 0
            && x < self.printable[0]
            && y < self.printable[1]
    }
    pub fn destination(&self, band: Band) -> [i32; 4] {
        let y = |row: u32| {
            ((row as f64 * self.dpi[1] as f64 / (72. * self.scale as f64)).round() as i32)
                .min(self.destination[1])
        };
        let top = y(band.top);
        let bottom = y(band.top + band.rows);
        [
            self.origin[0],
            self.origin[1] + top,
            self.destination[0],
            bottom - top,
        ]
    }
}
pub fn validate(pages: &[Page]) -> Result<()> {
    validate_page_count(pages.len())?;
    validate_paper(pages, 0..pages.len())
}

pub(super) fn validate_page_count(count: usize) -> Result<()> {
    if count == 0 || count > u16::MAX as usize {
        return Err("印刷ページ数は1〜65535で指定してください".into());
    }
    Ok(())
}

pub(super) fn validate_paper(
    pages: &[Page],
    indices: impl IntoIterator<Item = usize>,
) -> Result<()> {
    for index in indices {
        let page = &pages[index];
        if !crate::paper::valid([page.width, page.height]) {
            return Err(format!("印刷する{}ページ目の用紙寸法が不正です", index + 1));
        }
    }
    Ok(())
}

pub(super) fn validate_copies(page_count: usize, copies: u16) -> Result<()> {
    if !(1..=32767).contains(&copies) {
        return Err("印刷部数は1〜32767で指定してください".into());
    }
    if page_count.saturating_mul(usize::from(copies)) > usize::from(u16::MAX) {
        return Err("部数を含む印刷ページ数は65535までです".into());
    }
    Ok(())
}

pub(super) fn page_copies(page: &Page, override_copies: Option<u16>) -> u16 {
    override_copies.unwrap_or_else(|| {
        page.draws
            .iter()
            .find_map(|draw| match draw {
                crate::layout::Draw::SheetPrintCopies(copies) => Some(*copies),
                _ => None,
            })
            .unwrap_or(1)
    })
}

pub(super) fn variable_copy_indices(counts: &[u16], collate: bool) -> std::vec::IntoIter<usize> {
    let mut order = Vec::new();
    if collate {
        let mut remaining: Vec<_> = counts.iter().copied().enumerate().collect();
        while !remaining.is_empty() {
            remaining.retain_mut(|(index, copies)| {
                order.push(*index);
                *copies -= 1;
                *copies > 0
            });
        }
    } else {
        for (index, copies) in counts.iter().copied().enumerate() {
            order.extend(std::iter::repeat_n(index, usize::from(copies)));
        }
    }
    order.into_iter()
}

pub(super) fn selected_copies<'a>(
    pages: impl Iterator<Item = &'a Page>,
    override_copies: Option<u16>,
    multiplier: u16,
) -> Result<Vec<u16>> {
    validate_copies(1, multiplier)?;
    let mut counts = Vec::new();
    let mut total = 0usize;
    for page in pages {
        let copies = page_copies(page, override_copies)
            .checked_mul(multiplier)
            .ok_or("印刷部数は1〜32767で指定してください")?;
        validate_copies(1, copies)?;
        total += usize::from(copies);
        if total > usize::from(u16::MAX) {
            return Err("部数を含む印刷ページ数は65535までです".into());
        }
        counts.push(copies);
    }
    Ok(counts)
}

#[cfg(test)]
pub(crate) fn select_pages<'a>(pages: &'a [Page], ranges: &[(u16, u16)]) -> Result<Vec<&'a Page>> {
    Ok(page_indices(pages.len(), ranges)?
        .into_iter()
        .map(|index| &pages[index])
        .collect())
}

pub(crate) fn page_indices(page_count: usize, ranges: &[(u16, u16)]) -> Result<Vec<usize>> {
    if ranges.is_empty() {
        return Ok((0..page_count).collect());
    }
    let mut selected = vec![false; page_count];
    for &(first, last) in ranges {
        if first == 0 || last < first || usize::from(last) > page_count {
            return Err(format!(
                "印刷ページ範囲が不正です。指定は{first}〜{last}、全{page_count}ページです"
            ));
        }
        selected[usize::from(first - 1)..usize::from(last)].fill(true);
    }
    Ok(selected
        .into_iter()
        .enumerate()
        .filter_map(|(index, selected)| selected.then_some(index))
        .collect())
}

#[cfg(test)]
pub(super) fn copy_order(
    pages: &[impl std::borrow::Borrow<Page>],
    copies: u16,
    collate: bool,
) -> impl Iterator<Item = &Page> {
    copy_indices(pages.len(), copies, collate).map(|index| pages[index].borrow())
}

#[cfg(any(windows, test))]
#[cfg(test)]
pub(super) fn copy_indices(
    page_count: usize,
    copies: u16,
    collate: bool,
) -> impl Iterator<Item = usize> {
    let copies = usize::from(copies);
    (0..page_count * copies).map(move |i| if collate { i % page_count } else { i / copies })
}
pub fn raster_band(
    engine: &mut TextEngine,
    page: &Page,
    plan: &PagePlan,
    band: Band,
) -> Result<(u32, u32, Vec<u8>)> {
    if !plan.scale.is_finite()
        || plan.scale <= 0.
        || plan.raster.contains(&0)
        || (page.width * plan.scale).ceil() as u32 != plan.raster[0]
        || (page.height * plan.scale).ceil() as u32 != plan.raster[1]
        || u64::from(plan.raster[0]) * u64::from(band.rows) > u64::from(MAX_BAND_PIXELS)
    {
        return Err("印刷画像の帯メモリ上限か元ページ寸法が不正です".into());
    }
    if band.rows == 0
        || band
            .top
            .checked_add(band.rows)
            .is_none_or(|end| end > plan.raster[1])
    {
        return Err("印刷画像の帯範囲が不正です".into());
    }
    Ok(engine.raster_rows(page, plan.scale, band.top..band.top + band.rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{layout::Draw, model::Style};
    fn page(w: f32, h: f32) -> Page {
        Page {
            width: w,
            height: h,
            draws: vec![],
            label: "test".into(),
        }
    }
    fn letter() -> DeviceCaps {
        DeviceCaps {
            dpi: [300, 300],
            physical: [2550, 3300],
            printable: [2400, 3000],
            offset: [75, 150],
        }
    }
    #[test]
    fn physical_page_keeps_scale_and_compensates_for_nonprintable_origin() {
        let p = page(612., 792.);
        let plan = PagePlan::new(&p, letter()).unwrap();
        assert_eq!(plan.origin, [-75, -150]);
        assert_eq!(plan.destination, [2550, 3300]);
        // A point 36pt from the paper edge stays exactly half an inch away.
        assert_eq!(plan.origin[0] + 150 + letter().offset[0], 150);
        assert!(plan.scale > 4.);
        assert!(plan.bands().count() > 1);
        let bands = plan.bands().collect::<Vec<_>>();
        let mut last = plan.origin[1];
        let mut source = 0;
        for band in bands {
            assert_eq!(band.top, source);
            source += band.rows;
            let [_, y, _, h] = plan.destination(band);
            assert_eq!(y, last);
            last = y + h;
            assert!(u64::from(plan.raster[0]) * u64::from(band.rows) <= u64::from(MAX_BAND_PIXELS));
        }
        assert_eq!(source, plan.raster[1]);
        assert_eq!(last, plan.origin[1] + 3300);
    }
    #[test]
    fn anisotropic_printer_dpi_and_high_resolution_do_not_stretch_physical_points() {
        let mut caps = letter();
        for (dpi, physical, printable, offset) in [
            ([300, 600], [2550, 6600], [2400, 6000], [75, 300]),
            ([600, 300], [5100, 3300], [4800, 3000], [150, 150]),
        ] {
            let caps = DeviceCaps {
                dpi,
                physical,
                printable,
                offset,
            };
            let plan = PagePlan::new(&page(612., 792.), caps).unwrap();
            assert_eq!(plan.raster, [5100, 6600]);
            assert_eq!(plan.destination, physical);
            assert_eq!(plan.origin, offset.map(|value| -value));
            let mut boundary = plan.origin[1];
            for band in plan.bands() {
                let [x, y, w, h] = plan.destination(band);
                assert_eq!((x, y, w), (plan.origin[0], boundary, physical[0]));
                assert!(h > 0);
                assert!(plan.raster[0] * band.rows <= MAX_BAND_PIXELS);
                boundary += h;
            }
            assert_eq!(boundary, plan.origin[1] + physical[1]);
        }
        caps.dpi = [600, 1200];
        caps.physical = [5100, 13200];
        caps.printable = [4800, 12000];
        caps.offset = [150, 600];
        let plan = PagePlan::new(&page(612., 792.), caps).unwrap();
        assert_eq!(plan.destination, [5100, 13200]);
        assert_eq!(plan.raster, [5100, 6600]);
        assert_eq!(
            plan.bands().map(|b| plan.destination(b)[3]).sum::<i32>(),
            13200
        );
        caps.dpi = [2400, 2400];
        caps.physical = [20400, 26400];
        caps.printable = [19200, 24000];
        caps.offset = [600, 1200];
        let plan = PagePlan::new(&page(612., 792.), caps).unwrap();
        assert!((plan.scale - 600. / 72.).abs() < 0.001);
        assert!(
            plan.bands()
                .all(|b| plan.raster[0] * b.rows <= MAX_BAND_PIXELS)
        );
    }
    #[test]
    fn paper_requests_cover_orientation_custom_sizes_and_driver_short_limits() {
        let a4 = PaperRequest::new(595.28, 841.89).unwrap();
        assert_eq!(a4.code, 9);
        assert_eq!(a4.tenths_mm, [2100, 2970]);
        assert!(!a4.landscape);
        let landscape = PaperRequest::new(841.89, 595.28).unwrap();
        assert_eq!(landscape.code, 9);
        assert!(landscape.landscape);
        let custom = PaperRequest::new(400., 500.).unwrap();
        assert_eq!(custom.code, 0);
        assert_eq!(custom.tenths_mm, [1411, 1764]);
        let [width, height] = crate::paper::dimensions("封筒 B6").unwrap();
        let wide_stock = PaperRequest::new(width, height).unwrap();
        assert_eq!(wide_stock.code, 35);
        assert!(!wide_stock.landscape);
        assert!(PaperRequest::new(height, width).unwrap().landscape);
        for (w, h) in [(0., 100.), (f32::NAN, 100.), (14400., 14400.)] {
            assert!(PaperRequest::new(w, h).is_err());
        }
    }
    #[test]
    #[cfg(windows)]
    fn explicit_custom_stock_fallback_requires_same_tenth_millimeter_size() {
        let mut custom = page(595.28, 841.89);
        custom.draws.push(Draw::PrintPaper(0));
        let request = PaperRequest::for_page(&custom).unwrap();
        assert_eq!(request.code, 0);
        assert_eq!(request.equivalent_stocks(&custom).next().unwrap().code, 9);
        custom.width += 0.16;
        let request = PaperRequest::for_page(&custom).unwrap();
        assert!(request.equivalent_stocks(&custom).next().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn named_stock_retry_follows_dimensions_and_adjusts_rotated_stock_orientation() {
        let mut original = page(792., 612.);
        original.draws.push(Draw::PrintPaper(2));
        let request = PaperRequest::for_page(&original).unwrap();
        assert_eq!(request.code, 2);
        let alternatives: Vec<_> = request.equivalent_stocks(&original).collect();
        let custom = *alternatives.last().unwrap();
        assert_eq!(custom.code, 0);
        assert!(custom.landscape);
        assert!(
            alternatives
                .iter()
                .all(|item| item.tenths_mm == request.tenths_mm)
        );
        assert!(
            alternatives
                .iter()
                .any(|item| item.code == 1 && item.landscape)
        );
        assert!(
            alternatives
                .iter()
                .any(|item| item.code == 75 && !item.landscape)
        );
        assert!(
            !alternatives
                .iter()
                .any(|item| item.code == 2 || item.code == 9)
        );
    }

    #[test]
    fn custom_stock_rejects_a_driver_substitution_within_named_stock_tolerance() {
        let mut custom = page(612., 792.);
        custom.draws.push(crate::layout::Draw::PrintPaper(0));
        let caps = letter();
        assert!(PagePlan::new(&custom, caps).is_ok());
        custom.width += 2.;
        let error = PagePlan::new(&custom, caps).unwrap_err();
        assert!(error.contains("指定 216.61 × 279.40 mm"), "{error}");
        assert!(error.contains("ドライバー 215.90 × 279.40 mm"), "{error}");
        assert!(error.contains("「PDF 出力」"), "{error}");
        let named = page(612., 792.);
        let mut substitution = caps;
        substitution.physical[0] += substitution.dpi[0] / 25;
        assert!(PagePlan::new(&named, substitution).is_ok());
        let paper = PaperRequest::with_stock(named.width, named.height, Some(0)).unwrap();
        assert!(PagePlan::for_stock(&named, substitution, paper).is_err());
    }

    #[test]
    fn invalid_caps_wrong_stock_and_all_clipped_bands_are_handled() {
        let p = page(612., 792.);
        let mut wrong = letter();
        wrong.physical = [2480, 3508];
        assert!(PagePlan::new(&p, wrong).is_err());
        for bad in [
            DeviceCaps {
                dpi: [0, 300],
                ..letter()
            },
            DeviceCaps {
                offset: [-1, 0],
                ..letter()
            },
            DeviceCaps {
                printable: [3000, 3300],
                ..letter()
            },
        ] {
            assert!(PagePlan::new(&p, bad).is_err());
        }
        let mut plan = PagePlan::new(
            &page(72., 72.),
            DeviceCaps {
                dpi: [72, 72],
                physical: [72, 72],
                printable: [72, 12],
                offset: [0, 60],
            },
        )
        .unwrap();
        plan.band_rows = 8;
        assert!(!plan.intersects_printable(plan.bands().next().unwrap()));
        assert!(plan.intersects_printable(plan.bands().last().unwrap()));
        assert!(validate(&[]).is_err());
        assert!(validate(&vec![p; 65536]).is_err());
    }
    #[test]
    fn banded_raster_has_no_missing_or_repeated_rows() {
        let mut p = page(144., 120.);
        for row in 0..120 {
            p.draws.push(Draw::Rect {
                x: 0.,
                y: row as f32,
                w: 144.,
                h: 1.,
                color: [row as u8, 255 - row as u8, 23],
            });
        }
        let mut plan = PagePlan::new(
            &p,
            DeviceCaps {
                dpi: [600, 600],
                physical: [1200, 1000],
                printable: [1200, 1000],
                offset: [0, 0],
            },
        )
        .unwrap();
        plan.band_rows = 31;
        let mut engine = TextEngine::default();
        let (_, _, full) = engine.raster(&p, plan.scale);
        let mut joined = vec![];
        for band in plan.bands() {
            let (_, _, data) = raster_band(&mut engine, &p, &plan, band).unwrap();
            joined.extend(data);
        }
        assert!(
            full == joined,
            "banded stripe pixels differ from the full page"
        );
    }
    #[test]
    fn banded_text_rotation_and_nested_clips_match_full_page_pixels() {
        let mut p = page(144., 120.);
        let mut engine = TextEngine::default();
        p.draws.push(Draw::Clip {
            x: 3.,
            y: 3.,
            w: 130.,
            h: 110.,
        });
        p.draws.push(Draw::ClipPolygon([
            [10., 4.],
            [135., 23.],
            [115., 115.],
            [3., 94.],
        ]));
        let mut glyphs = engine
            .shape(
                "日本語 😀 Tiếng Việt",
                &Style {
                    size: 12.,
                    italic: true,
                    wrap: true,
                    ..Default::default()
                },
                10.,
                15.,
                115.,
                100.,
            )
            .0;
        for d in &mut glyphs {
            if let Draw::Glyph(g) = d {
                g.rotation = 15.;
            }
        }
        p.draws.push(Draw::Image {
            x: 20.,
            y: 45.,
            w: 90.,
            h: 30.,
            rotation: 33.,
            image: std::sync::Arc::new(crate::pictures::RasterImage {
                width: 2,
                height: 2,
                pixels: vec![
                    255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 255, 255, 255, 0, 0,
                ],
            }),
        });
        p.draws.extend(glyphs);
        p.draws.push(Draw::Grayscale);
        p.draws.push(Draw::EndClip);
        p.draws.push(Draw::EndClip);
        let mut plan = PagePlan::new(
            &p,
            DeviceCaps {
                dpi: [144, 144],
                physical: [288, 240],
                printable: [288, 240],
                offset: [0, 0],
            },
        )
        .unwrap();
        plan.band_rows = 29;
        let (_, _, full) = engine.raster(&p, plan.scale);
        let mut joined = vec![];
        for band in plan.bands() {
            joined.extend(raster_band(&mut engine, &p, &plan, band).unwrap().2);
        }
        assert_eq!(full.len(), joined.len());
        let differing = full.iter().zip(&joined).filter(|(a, b)| a != b).count();
        assert!(
            differing < full.len() / 1000,
            "{differing} differing channels in {}",
            full.len()
        );
    }
}
#[test]
fn print_plan_preserves_explicit_stock_with_the_same_dimensions() {
    use crate::model::{Content, Document, Kind, Sheet};
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.paper = "Letter".into();
    sheets[0].print.range = "A1".into();
    let mut small = Sheet::new("Small");
    small.print.paper = "Letter Small".into();
    small.print.range = "A1".into();
    sheets.push(small);
    let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(
        [pages[0].width, pages[0].height],
        [pages[1].width, pages[1].height]
    );
    assert_eq!(PaperRequest::for_page(&pages[0]).unwrap().code, 1);
    assert_eq!(PaperRequest::for_page(&pages[1]).unwrap().code, 2);
    let mismatched = Page {
        label: "Mismatch".into(),
        width: 595.28,
        height: 841.89,
        draws: vec![crate::layout::Draw::PrintPaper(2)],
    };
    assert_eq!(PaperRequest::for_page(&mismatched).unwrap().code, 9);
}

#[test]
fn preview_uses_windows_printer_paper_precision_only_for_physical_output() {
    let mut page = Page {
        label: String::new(),
        width: 595.33,
        height: 841.89,
        draws: Vec::new(),
    };
    assert_eq!(PaperRequest::for_page(&page).unwrap().code, 9);
    assert_eq!(preview_stock_name(&page, true), Some("A4"));
    assert_eq!(preview_stock_name(&page, false), None);

    page.draws.push(crate::layout::Draw::PrintPaper(0));
    assert_eq!(PaperRequest::for_page(&page).unwrap().code, 0);
    assert_eq!(preview_stock_name(&page, true), None);
    assert_eq!(preview_stock_name(&page, false), None);
}

#[cfg(test)]
mod copy_tests {
    use super::*;

    #[test]
    fn mixed_sheet_copies_follow_collation_and_explicit_overrides() {
        let page = |copies| Page {
            width: 100.,
            height: 100.,
            label: String::new(),
            draws: vec![crate::layout::Draw::SheetPrintCopies(copies)],
        };
        let pages = [page(2), page(2), page(1), page(3)];
        let counts = selected_copies(pages.iter(), None, 1).unwrap();
        assert_eq!(counts, [2, 2, 1, 3]);
        assert_eq!(
            variable_copy_indices(&counts, true).collect::<Vec<_>>(),
            [0, 1, 2, 3, 0, 1, 3, 3]
        );
        assert_eq!(
            variable_copy_indices(&counts, false).collect::<Vec<_>>(),
            [0, 0, 1, 1, 2, 3, 3, 3]
        );
        assert_eq!(
            selected_copies(pages[1..3].iter(), None, 2).unwrap(),
            [4, 2]
        );
        assert_eq!(selected_copies(pages.iter(), Some(1), 1).unwrap(), [1; 4]);
        assert!(selected_copies([page(32767), page(32767), page(2)].iter(), None, 1).is_err());
    }
}
