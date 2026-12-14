use super::{
    Page, Result, TextEngine,
    plan::{self, DeviceCaps, PagePlan, PaperRequest},
};
use windows_sys::Win32::{
    Foundation::GlobalFree,
    Graphics::{Gdi::*, Printing::*},
    Storage::Xps::*,
    System::Memory::*,
    UI::Controls::Dialogs::*,
};
struct Resources(PRINTDLGW);
impl Drop for Resources {
    fn drop(&mut self) {
        unsafe {
            if !self.0.hDC.is_null() {
                DeleteDC(self.0.hDC);
            }
            if !self.0.hDevMode.is_null() {
                GlobalFree(self.0.hDevMode);
            }
            if !self.0.hDevNames.is_null() {
                GlobalFree(self.0.hDevNames);
            }
        }
    }
}
struct Locked(windows_sys::Win32::Foundation::HGLOBAL);
impl Drop for Locked {
    fn drop(&mut self) {
        unsafe {
            GlobalUnlock(self.0);
        }
    }
}
#[derive(Clone, Copy)]
struct DriverDefaults {
    color: (u32, i16),
    paper_source: (u32, i16),
    duplex: (u32, i16),
    resolution_fields: u32,
    resolution: [i16; 2],
}
fn driver_defaults(resources: &Resources) -> Result<DriverDefaults> {
    unsafe {
        if GlobalSize(resources.0.hDevMode) < std::mem::size_of::<DEVMODEW>() {
            return Err("プリンターの設定データが短すぎます".into());
        }
        let pointer = GlobalLock(resources.0.hDevMode).cast::<DEVMODEW>();
        if pointer.is_null() {
            return Err("プリンターの設定を取得できません".into());
        }
        let _lock = Locked(resources.0.hDevMode);
        let mode = &*pointer;
        if usize::from(mode.dmSize) < std::mem::size_of::<DEVMODEW>()
            || usize::from(mode.dmSize) + usize::from(mode.dmDriverExtra)
                > GlobalSize(resources.0.hDevMode)
        {
            return Err("プリンター設定のデータ境界が不正です".into());
        }
        Ok(DriverDefaults {
            color: (mode.dmFields & DM_COLOR, mode.dmColor),
            paper_source: (
                mode.dmFields & DM_DEFAULTSOURCE,
                mode.Anonymous1.Anonymous1.dmDefaultSource,
            ),
            duplex: (mode.dmFields & DM_DUPLEX, mode.dmDuplex),
            resolution_fields: mode.dmFields & (DM_PRINTQUALITY | DM_YRESOLUTION),
            resolution: [
                mode.Anonymous1.Anonymous1.dmPrintQuality,
                mode.dmYResolution,
            ],
        })
    }
}
fn set_page_color(mode: &mut DEVMODEW, monochrome: bool, original: (u32, i16)) {
    mode.dmFields = (mode.dmFields & !DM_COLOR) | original.0;
    mode.dmColor = original.1;
    if monochrome {
        mode.dmFields |= DM_COLOR;
        mode.dmColor = DMCOLOR_MONOCHROME;
    }
}
fn set_page_paper_source(mode: &mut DEVMODEW, source: Option<i16>, default: (u32, i16)) {
    let (flag, value) = source.map_or(default, |bin| (DM_DEFAULTSOURCE, bin));
    mode.dmFields = (mode.dmFields & !DM_DEFAULTSOURCE) | flag;
    mode.Anonymous1.Anonymous1.dmDefaultSource = value;
}
fn set_prepared_page_mode(mode: &mut DEVMODEW) {
    // Wxele lays out handouts and copies before sending pages to GDI.
    mode.dmFields |= DM_COPIES | DM_COLLATE | DM_SCALE | DM_NUP;
    mode.Anonymous1.Anonymous1.dmCopies = 1;
    mode.Anonymous1.Anonymous1.dmScale = 100;
    mode.dmCollate = DMCOLLATE_FALSE;
    mode.Anonymous2.dmNup = DMNUP_ONEUP;
}
fn validate_resolution(requested: [Option<u32>; 2], draft: bool) -> Result<()> {
    if !draft {
        for (direction, dpi) in ["横", "縦"].into_iter().zip(requested) {
            if let Some(dpi) = dpi
                && !(1..=32767).contains(&dpi)
            {
                return Err(format!(
                    "Windows のプリンターに指定する{direction}解像度は 1〜32767 dpi です（指定値 {dpi} dpi）"
                ));
            }
        }
    }
    Ok(())
}

fn set_page_resolution(
    mode: &mut DEVMODEW,
    requested: [Option<u32>; 2],
    draft: bool,
    defaults: DriverDefaults,
) -> Result<()> {
    validate_resolution(requested, draft)?;
    if draft {
        mode.dmFields = (mode.dmFields & !DM_YRESOLUTION) | DM_PRINTQUALITY;
        mode.Anonymous1.Anonymous1.dmPrintQuality = DMRES_DRAFT as i16;
        mode.dmYResolution = 0;
        return Ok(());
    }
    let [x, y] = std::array::from_fn(|axis| {
        requested[axis].map_or(defaults.resolution[axis], |dpi| dpi as i16)
    });
    mode.dmFields =
        (mode.dmFields & !(DM_PRINTQUALITY | DM_YRESOLUTION)) | defaults.resolution_fields;
    if requested[0].is_some() {
        mode.dmFields |= DM_PRINTQUALITY;
    }
    if requested[1].is_some() {
        mode.dmFields |= DM_YRESOLUTION;
    }
    mode.Anonymous1.Anonymous1.dmPrintQuality = x;
    mode.dmYResolution = y;
    Ok(())
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct PageDriverRequest {
    paper: PaperRequest,
    paper_source: Option<i16>,
    duplex: Option<crate::model::PrintDuplex>,
    monochrome: bool,
    resolution: [Option<u32>; 2],
    draft: bool,
}
impl PageDriverRequest {
    fn is_duplex(self, defaults: DriverDefaults) -> bool {
        use crate::model::PrintDuplex;
        match self.duplex {
            Some(PrintDuplex::LongEdge | PrintDuplex::ShortEdge) => true,
            Some(PrintDuplex::SingleSided) => false,
            None => {
                defaults.duplex.0 != 0
                    && matches!(defaults.duplex.1, DMDUP_VERTICAL | DMDUP_HORIZONTAL)
            }
        }
    }

    fn new(page: &Page) -> Result<Self> {
        Ok(Self {
            paper: PaperRequest::for_page(page)?,
            paper_source: page.draws.iter().find_map(|draw| match draw {
                crate::layout::Draw::PrintPaperSource(bin) => Some(*bin),
                _ => None,
            }),
            monochrome: crate::print_color::is_grayscale(page),
            resolution: super::page_resolution(page),
            duplex: super::page_duplex(page),
            draft: super::page_is_draft(page),
        })
    }
}
fn configure(
    resources: &mut Resources,
    request: PageDriverRequest,
    defaults: DriverDefaults,
) -> Result<DeviceCaps> {
    let paper = request.paper;
    unsafe {
        let size = GlobalSize(resources.0.hDevMode);
        if size < std::mem::size_of::<DEVMODEW>() {
            return Err("プリンターの設定データが短すぎます".into());
        }
        let pointer = GlobalLock(resources.0.hDevMode).cast::<DEVMODEW>();
        if pointer.is_null() {
            return Err("プリンターの設定を取得できません".into());
        }
        let _lock = Locked(resources.0.hDevMode);
        let mode = &mut *pointer;
        if usize::from(mode.dmSize) < std::mem::size_of::<DEVMODEW>()
            || usize::from(mode.dmSize) + usize::from(mode.dmDriverExtra) > size
        {
            return Err("プリンター設定のデータ境界が不正です".into());
        }
        set_page_paper_source(mode, request.paper_source, defaults.paper_source);
        let (duplex_flag, duplex) = request.duplex.map_or(defaults.duplex, |duplex| {
            use crate::model::PrintDuplex;
            let value = match duplex {
                PrintDuplex::SingleSided => DMDUP_SIMPLEX,
                PrintDuplex::LongEdge => DMDUP_VERTICAL,
                PrintDuplex::ShortEdge => DMDUP_HORIZONTAL,
            };
            (DM_DUPLEX, value)
        });
        mode.dmFields = (mode.dmFields & !DM_DUPLEX) | duplex_flag;
        mode.dmDuplex = duplex;
        set_page_color(mode, request.monochrome, defaults.color);
        set_page_resolution(mode, request.resolution, request.draft, defaults)?;
        set_prepared_page_mode(mode);
        mode.dmFields &= !(DM_PAPERWIDTH | DM_PAPERLENGTH | DM_FORMNAME);
        mode.dmFields |= DM_ORIENTATION | DM_PAPERSIZE;
        let fields = &mut mode.Anonymous1.Anonymous1;
        fields.dmOrientation = if paper.landscape {
            DMORIENT_LANDSCAPE as i16
        } else {
            DMORIENT_PORTRAIT as i16
        };
        fields.dmPaperSize = paper.code;
        if paper.code == 0 {
            mode.dmFields |= DM_PAPERWIDTH | DM_PAPERLENGTH;
            fields.dmPaperWidth = paper.tenths_mm[0];
            fields.dmPaperLength = paper.tenths_mm[1];
        }
        let dc = ResetDCW(resources.0.hDC, pointer);
        if dc.is_null() {
            return Err("プリンターが用紙設定を受理しませんでした".into());
        }
        resources.0.hDC = dc;
        Ok(DeviceCaps {
            dpi: [
                GetDeviceCaps(dc, LOGPIXELSX as i32),
                GetDeviceCaps(dc, LOGPIXELSY as i32),
            ],
            physical: [
                GetDeviceCaps(dc, PHYSICALWIDTH as i32),
                GetDeviceCaps(dc, PHYSICALHEIGHT as i32),
            ],
            printable: [
                GetDeviceCaps(dc, HORZRES as i32),
                GetDeviceCaps(dc, VERTRES as i32),
            ],
            offset: [
                GetDeviceCaps(dc, PHYSICALOFFSETX as i32),
                GetDeviceCaps(dc, PHYSICALOFFSETY as i32),
            ],
        })
    }
}
struct Job {
    dc: HDC,
    active: bool,
}
impl Drop for Job {
    fn drop(&mut self) {
        if self.active {
            unsafe {
                AbortDoc(self.dc);
            }
        }
    }
}
#[derive(Default)]
struct DuplexCopyBoundary {
    previous: Option<(usize, PageDriverRequest)>,
    open_back: bool,
}

impl DuplexCopyBoundary {
    fn advance(
        &mut self,
        source: usize,
        request: PageDriverRequest,
        defaults: DriverDefaults,
    ) -> bool {
        let duplex = request.is_duplex(defaults);
        let same_request = self
            .previous
            .is_some_and(|(_, previous)| previous == request);
        let new_copy = self
            .previous
            .is_some_and(|(previous, _)| source <= previous);
        let pad = duplex && same_request && new_copy && self.open_back;
        self.open_back = duplex && (pad || !same_request || !self.open_back);
        self.previous = Some((source, request));
        pad
    }
}

fn uncollated_sides(
    requests: &[PageDriverRequest],
    counts: &[u16],
    defaults: DriverDefaults,
) -> Vec<(usize, bool)> {
    let mut sides = Vec::new();
    let mut start = 0;
    for group in requests.chunk_by(|left, right| left == right) {
        let end = start + group.len();
        if group[0].is_duplex(defaults) && counts[start..end].iter().any(|&copies| copies > 1) {
            for front in (start..end).step_by(2) {
                let back = front + 1;
                let back_copies = if back < end { counts[back] } else { 0 };
                for copy in 0..counts[front].max(back_copies) {
                    sides.push((front, copy >= counts[front]));
                    sides.push((if back < end { back } else { front }, copy >= back_copies));
                }
            }
        } else {
            for (offset, &copies) in counts[start..end].iter().enumerate() {
                sides.extend(std::iter::repeat_n(
                    (start + offset, false),
                    usize::from(copies),
                ));
            }
        }
        start = end;
    }
    sides
}

#[allow(clippy::too_many_arguments)]
fn run(
    pages: &[Page],
    selected: &[usize],
    engine: &mut TextEngine,
    resources: &mut Resources,
    output: Option<&std::path::Path>,
    counts: Option<&[u16]>,
    collate: bool,
    mut record_page: impl FnMut(usize, PagePlan),
) -> Result<()> {
    // Validate each distinct stock before starting the job; driver refusal must
    // not print the first page of a job whose later paper size is unsupported.
    let defaults = driver_defaults(resources)?;
    let mut checked = std::collections::BTreeMap::new();
    let mut effective_pages = Vec::with_capacity(selected.len());
    for &index in selected {
        let page = &pages[index];
        let page_error = |error| format!("印刷する{}ページ目: {error}", index + 1);
        let request = PageDriverRequest::new(page).map_err(page_error)?;
        let caps = match checked.entry(request) {
            std::collections::btree_map::Entry::Occupied(entry) => *entry.get(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let mut check = |candidate: PageDriverRequest| {
                    configure(resources, candidate, defaults).and_then(|caps| {
                        PagePlan::for_stock(page, caps, candidate.paper)?;
                        Ok(caps)
                    })
                };
                let initial = check(request);
                let (effective, caps) = match initial {
                    Ok(caps) => (request, caps),
                    Err(error) => request
                        .paper
                        .equivalent_stocks(page)
                        .find_map(|paper| {
                            let effective = PageDriverRequest { paper, ..request };
                            check(effective).ok().map(|caps| (effective, caps))
                        })
                        .ok_or_else(|| page_error(error))?,
                };
                *entry.insert((effective, caps))
            }
        };
        PagePlan::for_stock(page, caps.1, caps.0.paper).map_err(page_error)?;
        effective_pages.push(caps.0);
    }
    let mut job = Job {
        dc: resources.0.hDC,
        active: false,
    };
    let name = "Wxele Document"
        .encode_utf16()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let output = output.map(|p| {
        p.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    });
    let mut current = None;
    let mut duplex_boundary = DuplexCopyBoundary::default();
    let order: Vec<_> = match counts {
        Some(counts) if collate => plan::variable_copy_indices(counts, true)
            .map(|source| (source, false))
            .collect(),
        Some(counts) => uncollated_sides(&effective_pages, counts, defaults),
        None => (0..selected.len()).map(|source| (source, false)).collect(),
    };
    for (index, (source, blank)) in order.into_iter().enumerate() {
        let page_index = selected[source];
        let page = &pages[page_index];
        let page_error = |error| format!("印刷する{}ページ目: {error}", page_index + 1);
        let request = PageDriverRequest::new(page).map_err(page_error)?;
        let (request, _) = checked[&request];
        let caps = match current {
            Some((previous, caps)) if previous == request => caps,
            _ => {
                let caps = configure(resources, request, defaults).map_err(page_error)?;
                job.dc = resources.0.hDC;
                current = Some((request, caps));
                caps
            }
        };
        let plan = PagePlan::for_stock(page, caps, request.paper).map_err(page_error)?;
        unsafe {
            if index == 0 {
                let mut info: DOCINFOW = std::mem::zeroed();
                info.cbSize = std::mem::size_of::<DOCINFOW>() as i32;
                info.lpszDocName = name.as_ptr();
                info.lpszOutput = output.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());
                if StartDocW(job.dc, &info) <= 0 {
                    return Err("印刷ジョブを開始できません".into());
                }
                job.active = true;
            }
            if collate
                && duplex_boundary.advance(source, request, defaults)
                && (StartPage(job.dc) <= 0 || EndPage(job.dc) <= 0)
            {
                return Err(page_error("両面印刷の部区切りを送信できません".into()));
            }
            if blank {
                if StartPage(job.dc) <= 0 || EndPage(job.dc) <= 0 {
                    return Err(page_error("両面印刷の空白面を送信できません".into()));
                }
                continue;
            }
            if StartPage(job.dc) <= 0 {
                return Err(page_error("印刷ページを開始できません".into()));
            }
            SetStretchBltMode(job.dc, HALFTONE);
            SetBrushOrgEx(job.dc, 0, 0, std::ptr::null_mut());
        }
        for band in plan.bands() {
            if !plan.intersects_printable(band) {
                continue;
            }
            let (w, h, mut data) =
                plan::raster_band(engine, page, &plan, band).map_err(page_error)?;
            for pixel in data.chunks_exact_mut(4) {
                pixel.swap(0, 2);
                pixel[3] = 255;
            }
            let [x, y, dw, dh] = plan.destination(band);
            if dh <= 0 {
                continue;
            }
            let mut bitmap: BITMAPINFO = unsafe { std::mem::zeroed() };
            bitmap.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bitmap.bmiHeader.biWidth = w as i32;
            bitmap.bmiHeader.biHeight = -(h as i32);
            bitmap.bmiHeader.biPlanes = 1;
            bitmap.bmiHeader.biBitCount = 32;
            bitmap.bmiHeader.biCompression = BI_RGB;
            let result = unsafe {
                StretchDIBits(
                    job.dc,
                    x,
                    y,
                    dw,
                    dh,
                    0,
                    0,
                    w as i32,
                    h as i32,
                    data.as_ptr().cast(),
                    &bitmap,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                )
            };
            if result == 0 || result == -1 {
                return Err(page_error("印刷描画に失敗しました".into()));
            }
        }
        if unsafe { EndPage(job.dc) } <= 0 {
            return Err(page_error("印刷ページの送信に失敗しました".into()));
        }
        record_page(source, plan);
    }
    if unsafe { EndDoc(job.dc) } <= 0 {
        return Err("印刷ジョブの終了に失敗しました".into());
    }
    job.active = false;
    Ok(())
}
use std::os::windows::ffi::OsStrExt;
pub(crate) fn print_job(
    pages: &[Page],
    engine: &mut TextEngine,
    copies: Option<u16>,
    page_range: &str,
    _destination: Option<&str>,
) -> Result<super::PrintReport> {
    plan::validate_page_count(pages.len())?;
    let ranges = super::page_ranges(page_range, pages.len())?;
    let selected = plan::page_indices(pages.len(), &ranges)?;
    // The dialog can represent any contiguous selection, including overlapping
    // or adjacent intervals entered in the ribbon.
    let dialog_range = if ranges.is_empty() {
        None
    } else {
        contiguous_dialog_range(&selected)
    };
    let fixed_selection = !ranges.is_empty() && dialog_range.is_none();
    if fixed_selection {
        plan::validate_paper(pages, selected.iter().copied())?;
        validate_page_resolutions(pages, &selected)?;
    }
    let mut resources = Resources(unsafe { std::mem::zeroed() });
    resources.0.lStructSize = std::mem::size_of::<PRINTDLGW>() as u32;
    resources.0.Flags = PD_RETURNDC | PD_NOSELECTION | PD_COLLATE;
    let default_copies = plan::page_copies(&pages[selected[0]], copies);
    let mixed = copies.is_none()
        && pages
            .iter()
            .any(|page| plan::page_copies(page, None) != default_copies);
    let dialog_copies = if mixed { 1 } else { default_copies };
    plan::validate_copies(1, dialog_copies)?;
    resources.0.nCopies = dialog_copies;
    resources.0.nMinPage = 1;
    resources.0.nMaxPage = pages.len() as u16;
    (resources.0.nFromPage, resources.0.nToPage) = (1, resources.0.nMaxPage);
    if let Some(range) = dialog_range {
        (resources.0.nFromPage, resources.0.nToPage) = range;
        resources.0.Flags |= PD_PAGENUMS;
    } else if fixed_selection {
        resources.0.Flags |= PD_NOPAGENUMS;
    }
    if unsafe { PrintDlgW(&mut resources.0) } == 0 {
        return Err("キャンセル、またはプリンターを利用できません".into());
    }
    let copies = resources.0.nCopies;
    let collate = resources.0.Flags & PD_COLLATE != 0;
    let mut selected = if fixed_selection {
        selected
    } else if resources.0.Flags & PD_PAGENUMS != 0 {
        plan::page_indices(pages.len(), &[(resources.0.nFromPage, resources.0.nToPage)])?
    } else {
        plan::page_indices(pages.len(), &[])?
    };
    if super::split_order(page_range).0 {
        selected.reverse();
    }
    plan::validate_paper(pages, selected.iter().copied())?;
    validate_page_resolutions(pages, &selected)?;
    let counts = plan::selected_copies(
        selected.iter().map(|&index| &pages[index]),
        (!mixed).then_some(copies),
        if mixed { copies } else { 1 },
    )?;
    let mut report = super::PrintReport::default();
    let mut affected = vec![false; selected.len()];
    run(
        pages,
        &selected,
        engine,
        &mut resources,
        None,
        Some(&counts),
        collate,
        |source, page| {
            record_resolution_change(
                &mut report,
                &mut affected[source],
                selected[source] + 1,
                &page,
            );
        },
    )?;
    Ok(report)
}

fn contiguous_dialog_range(selected: &[usize]) -> Option<(u16, u16)> {
    let (&first, &last) = selected.first().zip(selected.last())?;
    // page_indices returns sorted, unique, zero-based indices.
    if last - first + 1 != selected.len() {
        return None;
    }
    Some(((first + 1).try_into().ok()?, (last + 1).try_into().ok()?))
}

fn record_resolution_change(
    report: &mut super::PrintReport,
    affected: &mut bool,
    page_number: usize,
    page: &PagePlan,
) {
    if !*affected && page.resolution_mismatch() {
        *affected = true;
        report.mismatched_pages += 1;
        report
            .first_resolution_change
            .get_or_insert((page_number, page.requested_dpi, page.dpi));
    }
}

fn validate_page_resolutions(pages: &[Page], selected: &[usize]) -> Result<()> {
    for &index in selected {
        let page = &pages[index];
        validate_resolution(super::page_resolution(page), super::page_is_draft(page)).map_err(
            |error| format!("{} ページ目の印刷設定に問題があります。{error}", index + 1),
        )?;
    }
    Ok(())
}
/// Noninteractive QA through the named OS virtual printer, never the default
/// physical printer. An existing destination is rejected before opening a job.
pub fn verify_virtual_pdf(
    pages: &[Page],
    engine: &mut TextEngine,
    path: &std::path::Path,
) -> Result<Vec<PagePlan>> {
    Ok(verify_virtual_pdf_range(pages, engine, path, "")?
        .into_iter()
        .map(|audit| audit.plan)
        .collect())
}

#[derive(Debug, serde::Serialize)]
pub struct VirtualPrintPage {
    pub source_page: usize,
    #[serde(flatten)]
    pub plan: PagePlan,
}

pub fn verify_virtual_pdf_range(
    pages: &[Page],
    engine: &mut TextEngine,
    path: &std::path::Path,
    page_range: &str,
) -> Result<Vec<VirtualPrintPage>> {
    verify_virtual_pdf_range_with_copies(pages, engine, path, page_range, None)
}

pub fn verify_virtual_pdf_range_with_copies(
    pages: &[Page],
    engine: &mut TextEngine,
    path: &std::path::Path,
    page_range: &str,
    copies: Option<u16>,
) -> Result<Vec<VirtualPrintPage>> {
    plan::validate(pages)?;
    let selected = super::output_indices(page_range, pages.len())?;
    let counts = copies
        .map(|copies| {
            plan::selected_copies(selected.iter().map(|&index| &pages[index]), Some(copies), 1)
        })
        .transpose()?;
    validate_page_resolutions(pages, &selected)?;
    plan::validate_paper(pages, selected.iter().copied())?;
    if path.exists() {
        return Err("検証用の出力先が既に存在します".into());
    }
    let name = "Microsoft Print to PDF"
        .encode_utf16()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let mut printer = PRINTER_HANDLE::default();
    if unsafe { OpenPrinterW(name.as_ptr(), &mut printer, std::ptr::null()) } == 0 {
        return Err("Microsoft Print to PDF が見つかりません".into());
    }
    struct Printer(PRINTER_HANDLE);
    impl Drop for Printer {
        fn drop(&mut self) {
            unsafe {
                ClosePrinter(self.0);
            }
        }
    }
    let _printer = Printer(printer);
    let size = unsafe {
        DocumentPropertiesW(
            std::ptr::null_mut(),
            printer,
            name.as_ptr(),
            std::ptr::null_mut(),
            std::ptr::null(),
            0,
        )
    };
    if size < std::mem::size_of::<DEVMODEW>() as i32 {
        return Err("仮想プリンターの設定を取得できません".into());
    }
    let mut resources = Resources(unsafe { std::mem::zeroed() });
    resources.0.hDevMode = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, size as usize) };
    if resources.0.hDevMode.is_null() {
        return Err("印刷設定用メモリを確保できません".into());
    }
    let mode = unsafe { GlobalLock(resources.0.hDevMode) }.cast::<DEVMODEW>();
    if mode.is_null() {
        return Err("印刷設定用メモリを取得できません".into());
    }
    let status = unsafe {
        DocumentPropertiesW(
            std::ptr::null_mut(),
            printer,
            name.as_ptr(),
            mode,
            std::ptr::null(),
            DM_OUT_BUFFER,
        )
    };
    let dc = if status == 1 {
        unsafe { CreateDCW(std::ptr::null(), name.as_ptr(), std::ptr::null(), mode) }
    } else {
        std::ptr::null_mut()
    };
    unsafe {
        GlobalUnlock(resources.0.hDevMode);
    }
    if dc.is_null() {
        return Err("仮想プリンターを初期化できません".into());
    }
    resources.0.hDC = dc;
    let mut audits = Vec::with_capacity(selected.len());
    run(
        pages,
        &selected,
        engine,
        &mut resources,
        Some(path),
        counts.as_deref(),
        counts.is_some(),
        |source, plan| {
            audits.push(VirtualPrintPage {
                source_page: selected[source] + 1,
                plan,
            })
        },
    )?;
    Ok(audits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepared_pages_override_driver_imposition_and_copies() {
        let mut mode = DEVMODEW {
            dmFields: DM_NUP | DM_DUPLEX,
            dmDuplex: DMDUP_VERTICAL,
            ..DEVMODEW::default()
        };
        mode.Anonymous2.dmNup = DMNUP_SYSTEM;
        mode.Anonymous1.Anonymous1.dmCopies = 3;
        mode.Anonymous1.Anonymous1.dmScale = 80;
        mode.dmCollate = DMCOLLATE_TRUE;

        set_prepared_page_mode(&mut mode);

        assert_eq!(
            mode.dmFields,
            DM_NUP | DM_DUPLEX | DM_COPIES | DM_COLLATE | DM_SCALE
        );
        assert_eq!(unsafe { mode.Anonymous2.dmNup }, DMNUP_ONEUP);
        assert_eq!(unsafe { mode.Anonymous1.Anonymous1.dmCopies }, 1);
        assert_eq!(unsafe { mode.Anonymous1.Anonymous1.dmScale }, 100);
        assert_eq!(mode.dmCollate, DMCOLLATE_FALSE);
        assert_eq!(mode.dmDuplex, DMDUP_VERTICAL);
    }

    #[test]
    fn resolution_validation_uses_only_the_final_page_selection() {
        use crate::layout::Draw;
        let valid = Page {
            label: "Valid".into(),
            width: 612.,
            height: 792.,
            draws: vec![Draw::PrintResolution([Some(600), None])],
        };
        let mut invalid = valid.clone();
        invalid.draws = vec![Draw::PrintResolution([Some(40_000), None])];
        let pages = [valid, invalid];
        assert!(validate_page_resolutions(&pages, &[0]).is_ok());
        let error = validate_page_resolutions(&pages, &[1]).unwrap_err();
        assert!(error.to_string().contains("2 ページ目"));
        assert!(error.to_string().contains("40000 dpi"));
    }
    #[test]
    fn consecutive_pages_share_a_driver_request_only_when_settings_match() {
        use crate::layout::Draw;
        let normal = Page {
            label: "Normal".into(),
            width: 595.28,
            height: 841.89,
            draws: vec![],
        };
        let request = PageDriverRequest::new(&normal).unwrap();
        let mut page = normal.clone();
        page.label = "Next".into();
        assert!(PageDriverRequest::new(&page).unwrap() == request);
        for marker in [
            Draw::Grayscale,
            Draw::DraftPrintQuality,
            Draw::PrintResolution([Some(600), None]),
        ] {
            page.draws = vec![marker];
            assert!(PageDriverRequest::new(&page).unwrap() != request);
        }
        page.draws.clear();
        std::mem::swap(&mut page.width, &mut page.height);
        assert!(PageDriverRequest::new(&page).unwrap() != request);
    }

    #[test]
    fn dialog_accepts_normalized_contiguous_ribbon_ranges() {
        for (ranges, expected) in [
            (vec![(5, 7), (2, 4), (3, 5), (2, 2)], Some((2, 7))),
            (vec![(2, 4), (6, 7)], None),
            (vec![(65535, 65535)], Some((65535, 65535))),
        ] {
            let selected = plan::page_indices(65535, &ranges).unwrap();
            assert_eq!(contiguous_dialog_range(&selected), expected);
        }
    }

    #[test]
    fn print_audit_distinguishes_requested_and_device_resolution() {
        use crate::layout::Draw;
        let page = Page {
            label: "Draft".into(),
            width: 612.,
            height: 792.,
            draws: vec![Draw::DraftPrintQuality, Draw::Grayscale],
        };
        let plan = PagePlan::new(
            &page,
            DeviceCaps {
                dpi: [600; 2],
                physical: [5100, 6600],
                printable: [5100, 6600],
                offset: [0; 2],
            },
        )
        .unwrap();
        let audit = serde_json::to_value(&plan).unwrap();
        assert_eq!(audit["requested_dpi"], serde_json::json!([null, null]));
        assert_eq!(audit["dpi"], serde_json::json!([600, 600]));
        assert_eq!(audit["draft"], true);
        assert_eq!(audit["monochrome"], true);
        assert!(!plan.resolution_mismatch());
        let mut plan = plan;
        plan.requested_dpi = [Some(600), None];
        assert!(!plan.resolution_mismatch());
        plan.requested_dpi = [Some(300), None];
        assert!(plan.resolution_mismatch());
        let mut report = super::super::PrintReport::default();
        let mut affected = false;
        for _ in 0..2 {
            record_resolution_change(&mut report, &mut affected, 5, &plan);
        }
        assert_eq!(report.mismatched_pages, 1);
        assert_eq!(
            report.first_resolution_change,
            Some((5, [Some(300), None], [600, 600]))
        );
    }
    #[test]
    fn uncollated_duplex_repeats_sheets_with_their_original_sides() {
        use crate::model::PrintDuplex;
        let page = Page {
            width: 612.,
            height: 792.,
            draws: vec![crate::layout::Draw::PrintDuplex(PrintDuplex::LongEdge)],
            label: String::new(),
        };
        let duplex = PageDriverRequest::new(&page).unwrap();
        let simplex = PageDriverRequest {
            duplex: Some(PrintDuplex::SingleSided),
            ..duplex
        };
        let defaults = DriverDefaults {
            color: (0, 0),
            paper_source: (0, 0),
            duplex: (0, 0),
            resolution_fields: 0,
            resolution: [0; 2],
        };
        assert_eq!(
            uncollated_sides(&[duplex, duplex, duplex, simplex], &[2, 2, 2, 2], defaults),
            [
                (0, false),
                (1, false),
                (0, false),
                (1, false),
                (2, false),
                (2, true),
                (2, false),
                (2, true),
                (3, false),
                (3, false)
            ]
        );
        assert_eq!(
            uncollated_sides(&[duplex, duplex], &[1, 2], defaults),
            [(0, false), (1, false), (0, true), (1, false)]
        );
        assert_eq!(
            uncollated_sides(&[duplex, duplex, duplex], &[1, 1, 1], defaults),
            [(0, false), (1, false), (2, false)]
        );
    }

    #[test]
    fn duplex_collation_pads_odd_copies_with_the_same_driver_settings() {
        use crate::model::PrintDuplex;
        let page = Page {
            width: 612.,
            height: 792.,
            draws: vec![],
            label: String::new(),
        };
        let defaults = DriverDefaults {
            color: (0, 0),
            paper_source: (0, 0),
            duplex: (DM_DUPLEX, DMDUP_VERTICAL),
            resolution_fields: 0,
            resolution: [0; 2],
        };
        let request = PageDriverRequest::new(&page).unwrap();
        let mut boundary = DuplexCopyBoundary::default();
        assert_eq!(
            [0, 1, 2, 0, 1, 2, 0].map(|source| boundary.advance(source, request, defaults)),
            [false, false, false, true, false, false, true]
        );
        let mut boundary = DuplexCopyBoundary::default();
        assert_eq!(
            [0, 1, 0, 1].map(|source| boundary.advance(source, request, defaults)),
            [false; 4]
        );
        let simplex = PageDriverRequest {
            duplex: Some(PrintDuplex::SingleSided),
            ..request
        };
        assert!(!boundary.advance(0, simplex, defaults));
        assert!(!boundary.advance(0, simplex, defaults));
    }

    #[test]
    fn paper_source_requests_restore_dialog_defaults() {
        let mut mode = DEVMODEW {
            dmFields: DM_ORIENTATION,
            ..Default::default()
        };
        set_page_paper_source(&mut mode, Some(4), (0, 0));
        assert_eq!(mode.dmFields, DM_ORIENTATION | DM_DEFAULTSOURCE);
        assert_eq!(unsafe { mode.Anonymous1.Anonymous1.dmDefaultSource }, 4);
        set_page_paper_source(&mut mode, None, (DM_DEFAULTSOURCE, 15));
        assert_eq!(mode.dmFields, DM_ORIENTATION | DM_DEFAULTSOURCE);
        assert_eq!(unsafe { mode.Anonymous1.Anonymous1.dmDefaultSource }, 15);
        set_page_paper_source(&mut mode, None, (0, 0));
        assert_eq!(mode.dmFields, DM_ORIENTATION);
    }
    #[test]
    fn resolution_requests_restore_driver_defaults_and_keep_other_fields() {
        let defaults = DriverDefaults {
            color: (0, 0),
            paper_source: (0, 0),
            duplex: (0, 0),
            resolution_fields: DM_PRINTQUALITY,
            resolution: [-3, 0],
        };
        let mut mode = DEVMODEW {
            dmFields: DM_ORIENTATION,
            ..Default::default()
        };
        set_page_resolution(&mut mode, [Some(600), Some(1200)], false, defaults).unwrap();
        assert_eq!(
            mode.dmFields & (DM_PRINTQUALITY | DM_YRESOLUTION),
            DM_PRINTQUALITY | DM_YRESOLUTION
        );
        assert_eq!(unsafe { mode.Anonymous1.Anonymous1.dmPrintQuality }, 600);
        assert_eq!(mode.dmYResolution, 1200);
        set_page_resolution(&mut mode, [Some(300), None], false, defaults).unwrap();
        assert_eq!(mode.dmFields, DM_ORIENTATION | DM_PRINTQUALITY);
        assert_eq!(unsafe { mode.Anonymous1.Anonymous1.dmPrintQuality }, 300);
        assert_eq!(mode.dmYResolution, 0);
        set_page_resolution(&mut mode, [None, Some(600)], false, defaults).unwrap();
        assert_eq!(
            mode.dmFields,
            DM_ORIENTATION | DM_PRINTQUALITY | DM_YRESOLUTION
        );
        assert_eq!(unsafe { mode.Anonymous1.Anonymous1.dmPrintQuality }, -3);
        assert_eq!(mode.dmYResolution, 600);
        set_page_resolution(&mut mode, [None; 2], true, defaults).unwrap();
        assert_eq!(mode.dmFields, DM_ORIENTATION | DM_PRINTQUALITY);
        assert_eq!(
            unsafe { mode.Anonymous1.Anonymous1.dmPrintQuality },
            DMRES_DRAFT as i16
        );
        assert_eq!(mode.dmYResolution, 0);
        set_page_resolution(&mut mode, [None; 2], false, defaults).unwrap();
        assert_eq!(mode.dmFields, DM_ORIENTATION | DM_PRINTQUALITY);
        assert_eq!(unsafe { mode.Anonymous1.Anonymous1.dmPrintQuality }, -3);
        assert_eq!(mode.dmYResolution, 0);
        let error =
            set_page_resolution(&mut mode, [Some(300), Some(40_000)], false, defaults).unwrap_err();
        assert!(error.to_string().contains("縦解像度"));
        assert!(error.to_string().contains("40000 dpi"));
        assert_eq!(mode.dmFields, DM_ORIENTATION | DM_PRINTQUALITY);
        assert_eq!(unsafe { mode.Anonymous1.Anonymous1.dmPrintQuality }, -3);
        assert_eq!(mode.dmYResolution, 0);
        assert!(set_page_resolution(&mut mode, [Some(0), None], false, defaults).is_err());
    }
    #[test]
    fn monochrome_driver_request_restores_original_color_on_following_pages() {
        let mut mode = DEVMODEW {
            dmFields: DM_ORIENTATION | DM_COLOR,
            dmColor: DMCOLOR_COLOR,
            ..Default::default()
        };
        let original = (DM_COLOR, mode.dmColor);
        set_page_color(&mut mode, true, original);
        assert_eq!(mode.dmColor, DMCOLOR_MONOCHROME);
        assert_ne!(mode.dmFields & DM_COLOR, 0);
        set_page_color(&mut mode, false, original);
        assert_eq!(mode.dmColor, DMCOLOR_COLOR);
        assert_ne!(mode.dmFields & DM_ORIENTATION, 0);
        set_page_color(&mut mode, false, (DM_COLOR, DMCOLOR_MONOCHROME));
        assert_eq!(mode.dmColor, DMCOLOR_MONOCHROME);
        // Some drivers leave a value in dmColor without marking it valid.
        let no_color_setting = (0, DMCOLOR_COLOR);
        set_page_color(&mut mode, true, no_color_setting);
        assert_eq!(mode.dmFields, DM_ORIENTATION | DM_COLOR);
        set_page_color(&mut mode, false, no_color_setting);
        assert_eq!(mode.dmFields, DM_ORIENTATION);
    }
    #[test]
    fn virtual_printer_rejects_invalid_resolution_without_creating_output() {
        let path = std::env::temp_dir().join(format!(
            "wxele-printer-invalid-dpi-{}-{}.pdf",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let first = Page {
            width: 612.,
            height: 792.,
            draws: vec![],
            label: "First".into(),
        };
        let mut second = first.clone();
        second
            .draws
            .push(crate::layout::Draw::PrintResolution([None, Some(40_000)]));
        let error =
            verify_virtual_pdf(&[first, second], &mut TextEngine::default(), &path).unwrap_err();
        assert!(error.contains("2 ページ目"));
        assert!(error.contains("縦解像度"));
        assert!(!path.exists());
    }

    #[test]
    #[ignore = "requires Microsoft Print to PDF"]
    fn virtual_printer_reports_the_page_that_requires_unsupported_stock() {
        let path = std::env::temp_dir().join(format!(
            "wxele-printer-unsupported-stock-{}-{}.pdf",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let letter = Page {
            width: 612.,
            height: 792.,
            draws: vec![],
            label: "Letter".into(),
        };
        let oversized = Page {
            width: 8000.,
            height: 8000.,
            draws: vec![crate::layout::Draw::PrintPaper(0)],
            label: "Custom".into(),
        };
        let result = verify_virtual_pdf(&[letter, oversized], &mut TextEngine::default(), &path);
        let created = path.exists();
        if created {
            std::fs::remove_file(&path).unwrap();
        }
        assert!(!created);
        let error = result.unwrap_err();
        assert!(error.contains("2ページ目"), "{error}");
        assert!(error.contains("用紙"), "{error}");
    }

    #[test]
    #[ignore = "requires Microsoft Print to PDF"]
    fn virtual_printer_writes_mixed_stock_in_one_job() {
        use crate::layout::Draw;
        let path =
            std::env::temp_dir().join(format!("wxele-printer-mixed-{}.pdf", std::process::id()));
        let pages = [
            Page {
                width: 595.28,
                height: 841.89,
                label: "A4".into(),
                draws: vec![Draw::PrintPaper(9)],
            },
            Page {
                width: 8000.,
                height: 8000.,
                label: "Skipped".into(),
                draws: vec![Draw::PrintResolution([Some(40_000), None])],
            },
            Page {
                width: 792.,
                height: 612.,
                label: "Letter".into(),
                draws: vec![Draw::PrintPaper(1), Draw::DraftPrintQuality],
            },
        ];
        let result =
            verify_virtual_pdf_range(&pages, &mut TextEngine::default(), &path, "３、１、３");
        let output = std::fs::read(&path);
        if output.is_ok() {
            std::fs::remove_file(&path).unwrap();
        }
        let audit = result.unwrap();
        assert_eq!(audit.len(), 2);
        let json = serde_json::to_value(&audit).unwrap();
        assert_eq!(json[0]["source_page"], 1);
        assert_eq!(json[1]["source_page"], 3);
        assert_eq!(json[0]["paper"]["code"], 9);
        assert_eq!(json[1]["draft"], true);
        let output = output.unwrap();
        assert!(output.starts_with(b"%PDF-"));
        let pdf = String::from_utf8_lossy(&output);
        let sizes: Vec<_> = pdf
            .match_indices("/MediaBox")
            .filter_map(|(index, name)| {
                let value = pdf[index + name.len()..].trim_start().strip_prefix('[')?;
                let (box_values, _) = value.split_once(']')?;
                let points: Vec<f32> = box_values
                    .split_whitespace()
                    .map(str::parse)
                    .collect::<std::result::Result<_, _>>()
                    .ok()?;
                let [left, bottom, right, top] = points.as_slice() else {
                    return None;
                };
                Some([right - left, top - bottom])
            })
            .collect();
        assert_eq!(sizes.len(), 2, "{sizes:?}");
        for (actual, expected) in sizes.iter().zip([&pages[0], &pages[2]]) {
            assert!((actual[0] - expected.width).abs() <= 1., "{sizes:?}");
            assert!((actual[1] - expected.height).abs() <= 1., "{sizes:?}");
        }
    }

    #[test]
    #[ignore = "requires Microsoft Print to PDF"]
    fn virtual_printer_prints_xlsx_with_manual_break_and_repeated_title() {
        use crate::{
            formats::xlsx,
            layout::{self, Draw},
            model::{Content, Document, Kind},
        };

        let mut workbook = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut workbook.content else {
            unreachable!()
        };
        let sheet = &mut sheets[0];
        sheet.print.range = "A1:B4".into();
        sheet.print.repeat_rows = "1:1".into();
        sheet.print.row_breaks = vec![2];
        for (row, text) in [(1, "売上集計"), (2, "東京"), (3, "大阪"), (4, "福岡")] {
            sheet.ensure_cell(row, 1).input = text.into();
            sheet.ensure_cell(row, 2).input = (row * 10).to_string();
        }
        workbook.recalculate();
        let mut reopened = xlsx::read(xlsx::write(&workbook).unwrap()).unwrap();
        reopened.recalculate();
        let mut engine = TextEngine::default();
        let pages = layout::pages(&reopened, &mut engine).unwrap();
        assert_eq!(pages.len(), 2);
        for (page, expected, excluded) in [(&pages[0], "東京", "大阪"), (&pages[1], "大阪", "東京")]
        {
            let text: String = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect();
            assert!(text.contains("売上集計"), "{text}");
            assert!(
                text.contains(expected) && !text.contains(excluded),
                "{text}"
            );
        }

        let path = std::env::temp_dir().join(format!(
            "wxele-printer-xlsx-titles-{}-{}.pdf",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let result = verify_virtual_pdf_range(&pages, &mut engine, &path, "");
        let output = std::fs::read(&path);
        if path.exists() {
            std::fs::remove_file(&path).unwrap();
        }
        let audit = serde_json::to_value(result.unwrap()).unwrap();
        assert_eq!(audit[0]["source_page"], 1);
        assert_eq!(audit[1]["source_page"], 2);
        let output = output.unwrap();
        assert!(output.starts_with(b"%PDF-"));
        let pdf = String::from_utf8_lossy(&output);
        assert_eq!(pdf.matches("/MediaBox").count(), 2);
    }

    #[test]
    fn existing_virtual_printer_output_is_rejected_before_opening_a_job() {
        let path = std::env::temp_dir().join(format!(
            "wxele-printer-existing-{}-{}.pdf",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&path, b"original").unwrap();
        let page = Page {
            width: 612.,
            height: 792.,
            draws: vec![],
            label: "test".into(),
        };
        let mut engine = TextEngine::default();
        assert!(
            verify_virtual_pdf(&[page], &mut engine, &path)
                .unwrap_err()
                .contains("既に存在")
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        std::fs::remove_file(path).unwrap();
    }
}
