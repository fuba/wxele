pub mod delimited;
mod drawing_ownership;
pub(crate) use drawing_ownership::{duplicate_sheet, duplicate_slide, isolate as isolate_shared_drawings};
pub(crate) mod charts;
pub(crate) use charts::C15 as CHART_2012_NS;
pub(crate) use charts::relpath;
pub(crate) use charts::{
    ChartLayoutCoordinates, ScatterXAxis, SecondaryChartAxisEdit, broken_chart_reference,
    bubble_options, bubble_series_ranges, chart_cell_link, chart_linked_cell_text,
    chart_text_with_cache, edit_bubble_options, edit_bubble_series_ranges, edit_chart_label_range,
    edit_chart_series_order, edit_pie_custom_label, edit_pie_explosion, edit_pie_label_position,
    edit_pie_label_visibility, edit_pie_labels, edit_pie_leader, edit_series_label,
    edit_scatter_series_ranges, edit_scatter_style, edit_scatter_x_axis,
    edit_secondary_chart_scale, hidden_legend_entries, legend_manual_layout, new_doughnut_ring,
    pie_label_display_text, plot_manual_layout, primary_chart_group, qualified_chart_area,
    rearrange_doughnut_ring, referenced_series_ranges, reset_secondary_chart_label_format,
    scatter_chart_data, scatter_chart_xml, scatter_series_ranges, scatter_style,
    scatter_style_has_lines, scatter_x_axis, workbook_bar_palette, workbook_chart_series_sources,
};
pub(crate) use charts::{
    ChartPrintSettings, chart_print_settings, edit_chart_print_header, edit_chart_print_option,
    edit_chart_print_picture, inherited_chart_print, move_chart_to_sheet, move_chart_to_worksheet,
};
pub(crate) use charts::{chart_box_shadow_locked, remove_chart_frame, remove_drawing_group};
pub(crate) mod colors;
pub(crate) mod conditional;
pub(crate) mod docx;
pub(crate) mod docx_headers;
mod docx_styles;
pub(crate) mod docx_tables;
pub(crate) mod docx_text_edit;
mod docx_theme;
mod legacy;
mod outline_hidden;
pub mod word_notes;
pub(crate) fn validate_presentation_update(doc: &Document) -> Result<()> {
    if doc
        .path
        .as_deref()
        .and_then(std::path::Path::extension)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("ppt"))
    {
        legacy::validate_ppt_update(doc)?;
    }
    Ok(())
}
mod pictures;
pub(crate) use pictures::drawing_rotation_degrees;
pub(crate) mod pivot_cache;
pub(crate) mod pptx;
mod pptx_templates;
mod printer_settings;
mod shapes;
pub(crate) use shapes::{
    drawing_run_template_from_boundary, edit_drawing_run_template, group_orientation,
    initialize_drawing_text_runs, preserve_shape_run_defaults, relocate_group,
    sheet_preset_text_rectangle, sheet_shape_paths,
};
pub(crate) use shapes::{override_preset_guide, sheet_preset_geometry};
pub(crate) use shapes::{
    standard_preset_adjustments, standard_preset_paths, standard_preset_text_rectangle,
};
pub mod word_headers;
pub(crate) mod word_runs;
pub(crate) mod word_selection;
mod xls_borders;
mod xls_charts;
pub(crate) use xls_charts::chart_axis_title_offsets;
pub(crate) use xls_charts::edit_chart_references as edit_xls_chart_references;
pub(crate) use xls_charts::{validate_xls_date_intervals, validate_xls_date_range};
mod xls_columns;
mod xls_conditional;
pub(crate) mod xls_validation;
mod xls_fonts;
mod xls_formula;
pub(crate) use xls_formula::Compiler as XlsFormulaCompiler;
mod xls_merges;
mod xls_links;
pub(crate) use xls_links::{internal_cell_link, remap_xls_locations};
mod xls_notes;
mod xls_number_formats;
mod xls_print;
pub(crate) use xls_print::validate_custom_paper as validate_xls_custom_paper;
mod xls_print_names;
mod xls_protection;
pub(crate) use xls_print_names::{validate_xls_print_range, validate_xls_print_title_move};
mod xls_rows;
mod xls_strings;
pub(crate) mod xlsx;
pub(crate) mod xlsx_header_images;
mod xml;
use crate::{Result, model::*};
pub use docx::LineNumberMode;
pub use docx::SectionStart;
pub use docx::{
    PageBorderColor, PageBorderEdit, PageBorderLine, PageBorderMeasure, PageBorderTarget,
};
pub use docx_headers::{BorderDisplay, PageAlignment};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    path::Path,
};
pub use xml::{Element, Node};
pub(crate) fn word_document(doc: &Document) -> Result<Option<Element>> {
    if let Some(source) = &doc.word_document_xml {
        return xml::parse(source.as_bytes()).map(Some);
    }
    doc.package
        .as_ref()
        .filter(|p| p.parts.contains_key("word/document.xml"))
        .map(|p| p.get("word/document.xml"))
        .transpose()
}
pub(crate) fn word_package(doc: &Document) -> Option<std::borrow::Cow<'_, Package>> {
    if doc.word_parts.is_empty() {
        return doc.package.as_deref().map(std::borrow::Cow::Borrowed);
    }
    let mut package = doc.package.as_deref().cloned().unwrap_or(Package {
        parts: BTreeMap::new(),
    });
    package.parts.extend(doc.word_parts.clone());
    Some(std::borrow::Cow::Owned(package))
}
pub fn insert_word_table(
    doc: &mut Document,
    after: usize,
    rows: usize,
    columns: usize,
) -> Result<usize> {
    docx_tables::insert(doc, after, rows, columns)
}
pub fn edit_word_table_row(
    doc: &mut Document,
    paragraph: usize,
    edit: WordTableRowEdit,
) -> Result<usize> {
    docx_tables::edit_row(doc, paragraph, edit)
}
pub fn edit_word_table_column(
    doc: &mut Document,
    paragraph: usize,
    edit: WordTableColumnEdit,
) -> Result<usize> {
    docx_tables::edit_column(doc, paragraph, edit)
}
pub(crate) fn clipboard_styles_match(source: &Package, target: &Package) -> bool {
    let (Ok(from), Ok(to)) = (xlsx::styles_part(source), xlsx::styles_part(target)) else {
        return false;
    };
    if source.parts.contains_key(&charts::relpath(&from))
        || target.parts.contains_key(&charts::relpath(&to))
    {
        return false;
    }
    let themes = |p: &Package| {
        p.parts
            .iter()
            .filter(|(k, _)| k.starts_with("xl/theme/"))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<BTreeMap<_, _>>()
    };
    if themes(source) != themes(target) {
        return false;
    }
    let theme_targets = |p: &Package| {
        p.get("xl/_rels/workbook.xml.rels").ok().map(|r| {
            r.elements()
                .filter(|e| e.attr("Type").is_some_and(|t| t.ends_with("/theme")))
                .map(|e| e.attrs.clone())
                .collect::<Vec<_>>()
        })
    };
    if theme_targets(source) != theme_targets(target) {
        return false;
    }
    let (Ok(old), Ok(new)) = (source.get(&from), target.get(&to)) else {
        return false;
    };
    if old.attrs != new.attrs {
        return false;
    }
    for section in old.elements() {
        let Some(other) = new.child(section.local()) else {
            return false;
        };
        if matches!(
            section.local(),
            "fonts"
                | "fills"
                | "borders"
                | "cellXfs"
                | "cellStyleXfs"
                | "cellStyles"
                | "dxfs"
                | "numFmts"
        ) {
            let attributes = |e: &Element| {
                e.attrs
                    .iter()
                    .filter(|(k, _)| k != "count")
                    .cloned()
                    .collect::<Vec<_>>()
            };
            if attributes(section) != attributes(other) {
                return false;
            }
            let mut items = other.elements();
            if section.elements().any(|item| {
                items
                    .next()
                    .is_none_or(|other| item.bytes() != other.bytes())
            }) {
                return false;
            }
        } else if section.bytes() != other.bytes() {
            return false;
        }
    }
    true
}
pub(crate) fn xml_for_structural_edit(source: &str) -> Result<Element> {
    xml::parse(source.as_bytes())
}

/// Materialize pending chart edits without touching the file. This gives the
/// structural editor one authoritative XML/reference model, including unsaved
/// series insertions, reordering, and range/name changes.
pub(crate) fn materialize_sheet_edit(doc: &Document) -> Result<Document> {
    let mut next = isolate_shared_drawings(doc)?.unwrap_or_else(|| doc.clone());
    next.recalculate();
    let package = xlsx::write(&next)?;
    let imported = xlsx::read(package)?;
    next.content = imported.content;
    if let (Content::Sheets(previous), Content::Sheets(current)) = (&doc.content, &mut next.content)
    {
        for sheet in current {
            if let Some(source) = previous.iter().find(|source| source.name == sheet.name) {
                sheet.unsupported_xls_charts = source.unsupported_xls_charts;
                sheet.unsupported_xls_pictures = source.unsupported_xls_pictures;
            }
        }
    }
    next.package = imported.package;
    next.xls_defined_names = imported.xls_defined_names;
    next.first_sheet_name = imported.first_sheet_name;
    next.indexed_colors = imported.indexed_colors;
    next.recalculate();
    Ok(next)
}
pub(crate) fn reload_sheet_edit(doc: &Document, package: Package) -> Result<Document> {
    let imported = xlsx::read(package)?;
    let mut next = doc.clone();
    next.content = imported.content;
    if let (Content::Sheets(previous), Content::Sheets(current)) = (&doc.content, &mut next.content)
    {
        for sheet in current {
            if let Some(source) = previous.iter().find(|source| {
                source.name == sheet.name
                    || source
                        .source_part
                        .as_ref()
                        .zip(sheet.source_part.as_ref())
                        .is_some_and(|(a, b)| a == b)
            }) {
                sheet.unsupported_xls_charts = source.unsupported_xls_charts;
                sheet.unsupported_xls_pictures = source.unsupported_xls_pictures;
            }
        }
    }
    next.package = imported.package;
    next.xls_defined_names = imported.xls_defined_names;
    next.indexed_colors = imported.indexed_colors;
    next.active_sheet_name = imported.active_sheet_name;
    next.first_sheet_name = imported.first_sheet_name;
    next.recalculate();
    Ok(next)
}
pub(crate) fn structural_drawings_supported(doc: &Document, sheet: &Sheet) -> Result<bool> {
    if sheet.source_drawings_supported {
        return Ok(true);
    }
    let package = doc.package.as_deref().ok_or("描画の参照元がありません")?;
    let part = sheet
        .source_part
        .as_deref()
        .ok_or("シートの参照元がありません")?;
    let root = package.get(part)?;
    let drawing_part = |owner: &str| -> Result<Option<String>> {
        let root = package.get(owner)?;
        let Some(id) = root
            .child("drawing")
            .and_then(|drawing| drawing.attr("r:id"))
        else {
            return Ok(None);
        };
        let relationships = package.get(&relpath(owner))?;
        let relation = relationships
            .elements()
            .find(|relation| relation.attr("Id") == Some(id))
            .ok_or("描画の参照がありません")?;
        if relation.attr("TargetMode") == Some("External") {
            return Err("外部の描画は取得しません".into());
        }
        resolve_part(owner, relation.attr("Target").ok_or("描画先がありません")?).map(Some)
    };
    let target = drawing_part(part)?;
    if let Content::Sheets(sheets) = &doc.content {
        for other in sheets.iter().filter(|other| other.name != sheet.name) {
            if let Some(owner) = other.source_part.as_deref()
                && target.is_some()
                && drawing_part(owner)? == target
            {
                return Ok(false);
            }
        }
    }
    let (pictures, picture_warnings, count) = pictures::read(package, part, &root, sheet);
    let (shapes, grouped, shape_warnings) = shapes::read(package, part, &root, sheet);
    let groups = grouped
        .shapes
        .iter()
        .map(|member| member.shape.z_order)
        .chain(grouped.pictures.iter().map(|member| member.picture.z_order))
        .chain(grouped.charts.iter().map(|member| member.chart.z_order))
        .collect::<std::collections::BTreeSet<_>>();
    Ok(!groups.is_empty()
        && picture_warnings.is_empty()
        && shape_warnings.is_empty()
        && count as usize
            == pictures.len()
                + shapes.len()
                + sheet
                    .charts
                    .iter()
                    .filter(|chart| chart.anchor.is_some())
                    .count()
                + groups.len())
}

pub(crate) fn structural_charts(package: &Package, sheet: &Sheet) -> Result<Vec<Chart>> {
    let part = sheet
        .source_part
        .as_deref()
        .ok_or("シートの参照元がありません")?;
    Ok(charts::read(package, part, &package.get(part)?, sheet))
}
pub(crate) fn refresh_structural_chart_caches(xml: &mut Element, sheets: &[Sheet]) {
    if let Some(root) = xml.child_mut("chart") {
        charts::refresh_chart_text_caches(root, sheets);
    }
    if let Some(plot) = xml.child_mut("chart").and_then(|c| c.child_mut("plotArea"))
        && let Some(sheet) = sheets.first()
    {
        charts::refresh_plot_caches(plot, sheet, sheets, true);
    }
}

pub(crate) fn edit_hidden_chart_display_unit_label(
    node: &mut Element,
    edit: impl FnOnce(&mut Element) -> Result<()>,
) -> Result<()> {
    charts::edit_hidden_display_unit_label(node, edit)
}

#[derive(Debug, Clone, Default)]
pub struct Package {
    pub parts: BTreeMap<String, Vec<u8>>,
}
impl Package {
    pub fn read(path: &Path) -> Result<Self> {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        Self::read_from(file)
    }
    pub(crate) fn read_from(reader: impl std::io::Read + std::io::Seek) -> Result<Self> {
        let mut zip = zip::ZipArchive::new(reader).map_err(|e| e.to_string())?;
        if zip.len() > 20_000 {
            return Err("ZIP 内のファイル数が上限を超えています".into());
        }
        let mut parts = BTreeMap::new();
        let mut total = 0u64;
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
            if f.is_dir() {
                continue;
            }
            total = total.saturating_add(f.size());
            if total > 512 * 1024 * 1024 {
                return Err("展開後のサイズが512 MiBを超えています".into());
            }
            if f.enclosed_name().is_none() {
                return Err("不正な ZIP パスです".into());
            }
            let mut bytes = vec![];
            f.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            if parts
                .insert(f.name().map_err(|e| e.to_string())?.into_owned(), bytes)
                .is_some()
            {
                return Err("重複する ZIP パーツです".into());
            }
        }
        Ok(Self { parts })
    }
    pub fn get(&self, name: &str) -> Result<Element> {
        let b = self
            .parts
            .get(name)
            .ok_or_else(|| format!("必須パーツがありません: {name}"))?;
        xml::parse(b)
    }
    pub fn put(&mut self, name: &str, e: &Element) {
        self.parts.insert(name.into(), e.bytes());
    }
    pub(crate) fn document_language(&self) -> Option<String> {
        const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
        const CORE_NS: &str =
            "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
        const DC_NS: &str = "http://purl.org/dc/elements/1.1/";
        let rels = self.get("_rels/.rels").ok()?;
        let rel = rels.elements().find(|rel| {
            rel.local() == "Relationship"
                && rel.namespace_uri() == Some(REL_NS)
                && matches!(
                    rel.attr("Type"),
                    Some(
                        "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties"
                            | "http://schemas.openxmlformats.org/officedocument/2006/relationships/metadata/core-properties"
                    )
                )
                && matches!(rel.attr("TargetMode"), None | Some("Internal"))
        })?;
        let part = self
            .get(&resolve_part("", rel.attr("Target")?).ok()?)
            .ok()?;
        if part.local() != "coreProperties" || part.namespace_uri() != Some(CORE_NS) {
            return None;
        }
        let language = part.child_ns("language", DC_NS)?.text();
        let language = language.trim();
        let mut tags = language.split('-');
        let is_tag = tags.next().is_some_and(|tag| {
            (2..=8).contains(&tag.len()) && tag.bytes().all(|ch| ch.is_ascii_alphabetic())
        }) && tags.all(|tag| {
            (1..=8).contains(&tag.len()) && tag.bytes().all(|ch| ch.is_ascii_alphanumeric())
        });
        is_tag.then(|| language.to_owned())
    }
    pub fn write(&self, path: &Path) -> Result<()> {
        self.write_with_replacement(path, true, None)
    }
    fn write_with_replacement(&self, path: &Path, replace: bool, source: Option<&Document>) -> Result<()> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut cursor);
            let opt = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (n, b) in &self.parts {
                zip.start_file(n, opt).map_err(|e| e.to_string())?;
                zip.write_all(b).map_err(|e| e.to_string())?;
            }
            zip.finish().map_err(|e| e.to_string())?;
        }
        atomic_write_checked(path, &cursor.into_inner(), replace, source)
    }
}
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    atomic_write_with_replacement(path, bytes, true)
}

#[cfg(windows)]
fn publish_new_file(temp: &Path, path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

    let source = std::fs::canonicalize(temp)?;
    let name = path.file_name().ok_or(std::io::ErrorKind::InvalidInput)?;
    if name.encode_wide().any(|unit| unit == 0) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let target = source.with_file_name(name);
    let encode = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    let source = encode(&source);
    let target = encode(&target);
    // Both buffers are terminated UTF-16 paths. Zero flags prohibit replacement and copying.
    if unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), 0) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn publish_new_file(temp: &Path, path: &Path) -> std::io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};

    let source = CString::new(temp.as_os_str().as_bytes())?;
    let target = CString::new(path.as_os_str().as_bytes())?;
    // Both path buffers are terminated and live throughout the call.
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            source.as_ptr(),
            libc::AT_FDCWD,
            target.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    #[cfg(target_os = "macos")]
    let result = unsafe { libc::renamex_np(source.as_ptr(), target.as_ptr(), libc::RENAME_EXCL) };
    if result == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    match error.raw_os_error() {
        // Older kernels and some filesystem drivers reject exclusive rename.
        Some(libc::ENOSYS | libc::EOPNOTSUPP | libc::EINVAL) => std::fs::hard_link(temp, path),
        _ => Err(error),
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn publish_new_file(temp: &Path, path: &Path) -> std::io::Result<()> {
    std::fs::hard_link(temp, path)
}

pub(crate) fn atomic_write_with_replacement(path: &Path, bytes: &[u8], replace: bool) -> Result<()> {
    atomic_write_checked(path, bytes, replace, None)
}

fn write_document_bytes(doc: &Document, path: &Path, bytes: &[u8]) -> Result<()> {
    atomic_write_checked(path, bytes, true, Some(doc))
}

fn atomic_write_checked(path: &Path, bytes: &[u8], replace: bool, source: Option<&Document>) -> Result<()> {
    reject_readonly_destination(path)?;
    static NEXT_TEMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if !parent.is_dir() {
        return Err("保存先のフォルダがありません".into());
    }
    let tmp = parent.join(format!(
        ".wxele-{}-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        NEXT_TEMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let mut options = std::fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    let original_mode = {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mode = std::fs::metadata(path)
            .ok()
            .filter(|metadata| metadata.is_file())
            .map(|metadata| metadata.permissions().mode() & 0o777);
        if mode.is_some() {
            options.mode(0o600);
        }
        mode
    };
    let mut f = options.open(&tmp).map_err(|e| e.to_string())?;
    let written = f.write_all(bytes).and_then(|_| {
        #[cfg(unix)]
        if let Some(mode) = original_mode {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(mode))?;
        }
        f.sync_all()
    });
    drop(f);
    if let Err(error) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(error.to_string());
    }
    if !replace {
        let published = publish_new_file(&tmp, path);
        let _ = std::fs::remove_file(&tmp);
        return published.map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                "保存先にファイルが作成されたため、上書きを中止しました。別の名前を指定してください。".into()
            } else {
                error.to_string()
            }
        });
    }
    if let Some(doc) = source && let Err(error) = check_overwrite(doc, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    if let Err(error) = reject_readonly_destination(path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    // Keep a backup: ReplaceFileW can move/remove the destination before some failures.
    #[cfg(windows)]
    if path.exists() {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn ReplaceFileW(
                a: *const u16,
                b: *const u16,
                c: *const u16,
                flags: u32,
                x: *mut std::ffi::c_void,
                y: *mut std::ffi::c_void,
            ) -> i32;
        }
        let a: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let b: Vec<u16> = tmp.as_os_str().encode_wide().chain(Some(0)).collect();
        let backup = tmp.with_extension("backup");
        let backup_wide: Vec<u16> = backup.as_os_str().encode_wide().chain(Some(0)).collect();
        let original_stamp = stamp(path);
        let delays = [10, 20, 40, 80, 160, 240];
        for attempt in 0..=delays.len() {
            if attempt > 0 && stamp(path) != original_stamp {
                let _ = std::fs::remove_file(&tmp);
                return Err(format!(
                    "{}: 再試行中に保存先が変更されました。上書きを中止しました。",
                    path.display()
                ));
            }
            let ok = unsafe {
                ReplaceFileW(
                    a.as_ptr(),
                    b.as_ptr(),
                    backup_wide.as_ptr(),
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if ok != 0 {
                let _ = std::fs::remove_file(&backup);
                return Ok(());
            }
            let error = std::io::Error::last_os_error();
            if attempt < delays.len()
                && matches!(error.raw_os_error(), Some(32 | 33 | 1175))
                && !backup.exists()
                && tmp.exists()
                && original_stamp.is_some()
                && stamp(path) == original_stamp
            {
                std::thread::sleep(std::time::Duration::from_millis(delays[attempt]));
                continue;
            }
            if backup.exists() {
                if let Err(recovery) = restore_replace_backup(path, &backup) {
                    return Err(format!(
                        "{}: {error}; {recovery}; 元の内容: {}; 新しい内容: {}",
                        path.display(),
                        backup.display(),
                        tmp.display()
                    ));
                }
                if backup.exists() {
                    return Err(format!(
                        "{}: {error}; 退避した元の内容を保持しました: {}; 新しい内容: {}",
                        path.display(),
                        backup.display(),
                        tmp.display()
                    ));
                }
            }
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("{}: {error}", path.display()));
        }
        unreachable!();
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}
#[cfg(windows)]
fn restore_replace_backup(path: &Path, backup: &Path) -> std::io::Result<()> {
    if !path.try_exists()? {
        // Linking creates the destination exclusively, so a concurrent new file is never overwritten.
        std::fs::hard_link(backup, path)?;
        std::fs::remove_file(backup)?;
    }
    Ok(())
}

#[test]
fn atomic_new_save_keeps_the_first_writer() {
    let dir = std::env::temp_dir().join(format!("wxele-new-save-{}", new_chart_id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("帳票😀.pdf");
    let gate = std::sync::Barrier::new(2);
    let payloads = [b"first PDF".as_slice(), b"second PDF".as_slice()];
    let outcomes = std::thread::scope(|scope| {
        payloads
            .map(|bytes| {
                let (gate, path) = (&gate, &path);
                scope.spawn(move || {
                    gate.wait();
                    atomic_write_with_replacement(path, bytes, false)
                })
            })
            .map(|writer| writer.join().unwrap())
    });
    let winner = match &outcomes {
        [Ok(()), Err(_)] => 0,
        [Err(_), Ok(())] => 1,
        _ => panic!("expected exactly one save to succeed: {outcomes:?}"),
    };
    assert_eq!(std::fs::read(&path).unwrap(), payloads[winner]);
    let error = atomic_write_with_replacement(&path, b"another PDF", false).unwrap_err();
    assert!(error.contains("上書きを中止"), "{error}");
    assert_eq!(std::fs::read(&path).unwrap(), payloads[winner]);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[cfg(all(test, unix))]
#[test]
fn atomic_save_preserves_unix_file_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!("wxele-save-mode-{}", new_chart_id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("workbook.xlsx");
    for mode in [0o600, 0o660] {
        std::fs::write(&path, b"before").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        atomic_write(&path, b"after").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"after");
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            mode
        );
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[cfg(all(test, windows))]
mod replace_recovery_tests {
    use super::*;
    #[test]
    fn rollback_restores_missing_destination_and_keeps_a_concurrent_destination() {
        let dir = std::env::temp_dir().join(format!(
            "wxele-rollback-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("document.bin");
        let backup = dir.join("backup.bin");
        std::fs::write(&backup, b"original").unwrap();
        restore_replace_backup(&path, &backup).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        assert!(!backup.exists());
        std::fs::write(&backup, b"earlier").unwrap();
        std::fs::write(&path, b"concurrent").unwrap();
        restore_replace_backup(&path, &backup).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"concurrent");
        assert_eq!(std::fs::read(&backup).unwrap(), b"earlier");
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(backup).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}

pub fn open(path: &Path) -> Result<Document> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "csv" | "tsv") {
        return delimited::read(path, &ext);
    }
    let initial_stamp = stamp(path);
    let mut doc = match ext.as_str() {
        "xlsx" => xlsx::read(Package::read(path)?)?,
        "docx" => docx::read(Package::read(path)?)?,
        "pptx" => pptx::read(Package::read(path)?)?,
        "xls" => legacy::read_xls(path)?,
        "doc" => legacy::read_doc(path)?,
        "ppt" => legacy::read_ppt(path)?,
        _ => return Err("対応形式: xlsx, xls, docx, doc, pptx, ppt".into()),
    };
    doc.path = Some(path.into());
    doc.source_stamp = stamp(path);
    doc.source_sha256 = Some(file_sha256(path).map_err(|e| e.to_string())?);
    if initial_stamp != doc.source_stamp || stamp(path) != initial_stamp {
        return Err("読み込み中にファイルが変更されました。もう一度開いてください。".into());
    }
    doc.read_only = filesystem_readonly(path);
    doc.title = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    doc.dirty = false;
    doc.recalculate();
    if let Content::Sheets(sheets) = &mut doc.content {
        xlsx::refresh_dynamic_print_titles(sheets, doc.package.as_deref())?;
        crate::cells::fit_loaded_cell_layout(sheets, doc.package.as_deref())?;
    }
    Ok(doc)
}

/// Applies the same refresh-on-open policy as the editor before generating output.
/// The caller can still use the saved values if planning a refresh fails.
pub fn refresh_scheduled_pivots_for_output(
    doc: &mut Document,
    engine: &mut crate::layout::TextEngine,
) -> Result<()> {
    if let Some(updated) = prepare_scheduled_pivot_refresh(doc, engine)? {
        *doc = updated;
    }
    Ok(())
}

pub(crate) fn prepare_scheduled_pivot_refresh(
    doc: &Document,
    engine: &mut crate::layout::TextEngine,
) -> Result<Option<Document>> {
    if doc.kind() != Kind::Spreadsheet || doc.package.is_none() || doc.read_only {
        return Ok(None);
    }
    let plan = pivot_cache::prepare_refresh_scheduled(doc)
        .map_err(|error| format!("ピボットの自動再集計を中止しました: {error}"))?;
    if !plan.has_changes() {
        return Ok(None);
    }
    let mut updated = doc.clone();
    plan.apply(&mut updated);
    let Content::Sheets(sheets) = &mut updated.content else {
        unreachable!("a pivot refresh preserves the document kind");
    };
    let package = updated.package.as_deref();
    xlsx::refresh_dynamic_print_titles(sheets, package)
        .map_err(|error| format!("再集計後の印刷見出しを更新できません: {error}"))?;
    engine
        .with_document_language(package, |engine| {
            for sheet in sheets {
                crate::cells::refresh_automatic_dimensions(sheet, engine)?;
            }
            Ok(())
        })
        .map_err(|error: String| format!("再集計後のセル寸法を調整できません: {error}"))?;
    Ok(Some(updated))
}

pub fn save(doc: &mut Document, path: &Path) -> Result<()> {
    save_with_replacement(doc, path, true)
}

pub(crate) fn save_new_modern_copy(doc: &mut Document, path: &Path) -> Result<()> {
    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
    if !matches!(doc.kind(), Kind::Document | Kind::Presentation)
        || !extension.eq_ignore_ascii_case(doc.extension())
    {
        return Err("文書またはプレゼンテーションの新形式の保存先を指定してください".into());
    }
    save_with_replacement(doc, path, false)
}

fn save_with_replacement(doc: &mut Document, path: &Path, replace: bool) -> Result<()> {
    reject_readonly_destination(path)?;
    if doc.kind() == Kind::Spreadsheet
        && path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("xlsx"))
        && let Some(mut isolated) = isolate_shared_drawings(doc)?
    {
        save_with_replacement(&mut isolated, path, replace)?;
        *doc = isolated;
        return Ok(());
    }
    if let Content::Sheets(ss) = &mut doc.content {
        for chart in ss.iter_mut().flat_map(|s| &mut s.charts) {
            if chart.id.is_empty() {
                chart.id = chart.source_part.clone().unwrap_or_else(new_chart_id);
            }
        }
    }
    doc.recalculate();
    check_overwrite(doc, path)?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut package = match (doc.kind(), ext.as_str()) {
        (Kind::Spreadsheet, "xls")
            if doc.pivot_refresh_on_load.is_some() || !doc.pivot_record_edits.is_empty() =>
        {
            return Err("ピボットキャッシュの変更は XLSX で保存してください".into());
        }
        (Kind::Spreadsheet, "xlsx")
            if doc
                .path
                .as_deref()
                .and_then(Path::extension)
                .is_some_and(|extension| extension.eq_ignore_ascii_case("xls"))
                && matches!(&doc.content, Content::Sheets(sheets) if sheets.iter().any(|sheet|
                    !sheet.print.row_breaks.is_empty() || !sheet.print.column_breaks.is_empty())) =>
        {
            let mut converted = doc.clone();
            if let Content::Sheets(sheets) = &mut converted.content {
                for sheet in sheets {
                    let print = &mut sheet.print;
                    for (whole, partial, last) in [
                        (&mut print.row_breaks, &mut print.partial_row_breaks, 256),
                        (
                            &mut print.column_breaks,
                            &mut print.partial_column_breaks,
                            65_536,
                        ),
                    ] {
                        // The whole break already covers these cells. Preserve
                        // any part of an explicit segment beyond the legacy edge.
                        let whole_positions: std::collections::BTreeSet<_> =
                            whole.iter().copied().collect();
                        partial.retain_mut(|span| {
                            if whole_positions.contains(&span.position) {
                                span.first = span.first.max(last + 1);
                                span.first <= span.last
                            } else {
                                true
                            }
                        });
                        partial.extend(whole.drain(..).map(|position| PartialPageBreak {
                            position,
                            first: 1,
                            last,
                        }));
                    }
                }
            }
            xlsx::write(&converted)?
        }
        (Kind::Spreadsheet, "xlsx") => xlsx::write(doc)?,
        (Kind::Spreadsheet, "xls") => {
            legacy::write_xls(doc, path)?;
            update_saved_file(doc, path);
            return Ok(());
        }
        (Kind::Document, "docx") => docx::write(doc)?,
        (Kind::Presentation, "pptx") => pptx::write(doc)?,
        (Kind::Presentation, "ppt") => {
            legacy::write_ppt(doc, path)?;
            update_saved_file(doc, path);
            return Ok(());
        }
        (Kind::Document, "doc") => {
            legacy::write_doc(doc, path)?;
            update_saved_file(doc, path);
            return Ok(());
        }
        _ => {
            return Err(format!(
                "この内容は .{} として保存してください",
                doc.extension()
            ));
        }
    };
    if let Content::Sheets(sheets) = &doc.content {
        let aliases = [
            doc.title.clone(),
            doc.path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ];
        if let Some(filename) = path.file_name() {
            crate::chart_names::relocate_workbook_names(
                &mut package,
                sheets,
                &aliases,
                &filename.to_string_lossy(),
            )?;
        }
    }
    package.write_with_replacement(path, replace, Some(doc))?;
    match doc.kind() {
        Kind::Spreadsheet => {
            let saved_doc = xlsx::read(package.clone())?;
            doc.content = saved_doc.content;
            doc.xls_header_picture_groups.clear();
            doc.workbook_normal_font = saved_doc.workbook_normal_font;
        }
        Kind::Presentation => {
            doc.content = pptx::read(package.clone())?.content;
            doc.legacy_ppt_shows = None;
        }
        _ => {}
    }
    doc.package = Some(package.into());
    doc.pivot_refresh_on_load = None;
    doc.pivot_record_edits.clear();
    doc.word_document_xml = None;
    doc.word_parts.clear();
    update_saved_file(doc, path);
    if matches!(&doc.content, Content::Sheets(_)) {
        doc.recalculate();
    }
    Ok(())
}

fn filesystem_readonly(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().readonly())
}

#[test]
fn merged_cell_perimeter_borders_survive_spreadsheet_save_and_reopen() {
    use crate::cells::{BorderPreset, apply_borders};

    let dir = std::env::temp_dir().join(format!("wxele-merged-borders-{}", new_chart_id()));
    std::fs::create_dir(&dir).unwrap();
    let line = CellBorder {
        style: "thin".into(),
        color: [0, 0, 0],
    };
    for extension in ["xlsx", "xls"] {
        let path = dir.join(format!("borders.{extension}"));
        let mut document = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut document.content else {
            unreachable!();
        };
        let sheet = &mut sheets[0];
        sheet.merges.push("B2:C3".into());
        apply_borders(sheet, (2, 3, 3, 4), BorderPreset::All, line.clone()).unwrap();
        save(&mut document, &path).unwrap();

        let reopened = open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!();
        };
        let sheet = &sheets[0];
        assert_eq!(sheet.merges, ["B2:C3"], "{extension}");
        for (row, col, expected) in [
            (2, 2, [true, false, true, false]),
            (2, 3, [false, true, true, false]),
            (3, 2, [true, false, false, true]),
            (3, 3, [false, true, false, true]),
            (2, 4, [true; 4]),
            (3, 4, [true; 4]),
        ] {
            let borders = &sheet.cell_style(row, col).unwrap().borders;
            assert_eq!(
                [&borders.left, &borders.right, &borders.top, &borders.bottom]
                    .map(Option::as_ref),
                expected.map(|present| present.then_some(&line)),
                "{extension}, row {row}, column {col}"
            );
        }
    }
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn recovery_conflict_survives_restart_and_protects_original_until_save_as() {
    let dir = std::env::temp_dir().join(format!("wxele-conflict-{}", new_chart_id()));
    std::fs::create_dir(&dir).unwrap();
    let source = dir.join("source.xlsx");
    let copy = dir.join("copy.xlsx");
    save(&mut Document::new(Kind::Spreadsheet), &source).unwrap();
    let original = std::fs::read(&source).unwrap();
    let mut doc = open(&source).unwrap();
    doc.recovery_conflict = true;
    doc.dirty = true;
    let mut doc: Document = serde_json::from_slice(&serde_json::to_vec(&doc).unwrap()).unwrap();
    assert!(save(&mut doc, &source).is_err());
    assert_eq!(std::fs::read(&source).unwrap(), original);
    doc.source_stamp = None;
    assert!(save(&mut doc, &source).is_err());
    save(&mut doc, &copy).unwrap();
    assert!(!doc.recovery_conflict);
    save(&mut doc, &copy).unwrap();
    assert_eq!(std::fs::read(&source).unwrap(), original);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn readonly_workbook_can_be_saved_as_an_editable_copy() {
    let dir = std::env::temp_dir().join(format!("wxele-readonly-{}", new_chart_id()));
    std::fs::create_dir(&dir).unwrap();
    let source = dir.join("source.xlsx");
    let copy = dir.join("copy.xlsx");
    save(&mut Document::new(Kind::Spreadsheet), &source).unwrap();
    let original = std::fs::read(&source).unwrap();
    let permissions = std::fs::metadata(&source).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    std::fs::set_permissions(&source, readonly).unwrap();
    let mut doc = open(&source).unwrap();
    assert!(doc.read_only);
    assert!(
        save(&mut doc, &source)
            .unwrap_err()
            .contains("読み取り専用")
    );
    assert_eq!(std::fs::read(&source).unwrap(), original);
    save(&mut doc, &copy).unwrap();
    assert!(!doc.read_only);
    assert!(!open(&copy).unwrap().read_only);
    std::fs::set_permissions(&source, permissions).unwrap();
    std::fs::remove_file(source).unwrap();
    std::fs::remove_file(copy).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

fn reject_readonly_destination(path: &Path) -> Result<()> {
    if filesystem_readonly(path) {
        return Err("保存先は読み取り専用です。別名で保存してください。".into());
    }
    Ok(())
}

fn update_saved_file(doc: &mut Document, path: &Path) {
    doc.source_stamp = stamp(path);
    doc.source_sha256 = file_sha256(path).ok();
    doc.recovery_conflict = false;
    doc.read_only = filesystem_readonly(path);
    doc.path = Some(path.into());
    doc.title = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into();
    doc.dirty = false;
}
fn stamp(path: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((
        m.len(),
        m.modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos()
            .try_into()
            .ok()?,
    ))
}
pub fn base_package(main: &str, typ: &str) -> Package {
    let mut p = Package::default();
    p.parts.insert("[Content_Types].xml".into(),format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/{main}\" ContentType=\"{typ}\"/></Types>").into_bytes());
    p.parts.insert("_rels/.rels".into(),format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"{main}\"/></Relationships>").into_bytes());
    p
}
pub fn add_type(p: &mut Package, part: &str, typ: &str) -> Result<()> {
    let mut e = p.get("[Content_Types].xml")?;
    if !e.elements().any(|n| n.attr("PartName") == Some(part)) {
        e.children.push(Node::Element(
            Element::new("Override")
                .with("PartName", part)
                .with("ContentType", typ),
        ));
    }
    p.put("[Content_Types].xml", &e);
    Ok(())
}
pub fn resolve_part(base: &str, target: &str) -> Result<String> {
    let full = if target.starts_with('/') {
        target.trim_start_matches('/').to_string()
    } else {
        format!(
            "{}{target}",
            base.rsplit_once('/')
                .map(|(p, _)| format!("{p}/"))
                .unwrap_or_default()
        )
    };
    let mut out = vec![];
    for s in full.split('/') {
        match s {
            "." | "" => {}
            ".." => {
                if out.pop().is_none() {
                    return Err("パッケージ外への参照です".into());
                }
            }
            _ => out.push(s),
        }
    }
    Ok(out.join("/"))
}

fn file_sha256(path: &Path) -> std::io::Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return Ok(hash.finalize().into()),
            Ok(n) => hash.update(&buffer[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
}

fn source_matches(doc: &Document, path: &Path) -> bool {
    !doc.recovery_conflict
        && stamp(path) == doc.source_stamp
        && doc.source_sha256.is_none_or(|expected| file_sha256(path).ok() == Some(expected))
}

fn check_overwrite(doc: &Document, path: &Path) -> Result<()> {
    if doc.path.as_ref().is_some_and(|p| {
        p == path || std::fs::canonicalize(p)
            .ok()
            .zip(std::fs::canonicalize(path).ok())
            .is_some_and(|(a, b)| a == b)
    }) && (doc.recovery_conflict || ((doc.source_stamp.is_some() || doc.source_sha256.is_some())
        && !source_matches(doc, path)))
    {
        if matches!(path.try_exists(), Ok(false)) {
            return Err("元ファイルが移動または削除されました。別名で保存してください。".into());
        }
        return Err("元ファイルが別のアプリで変更されました。上書きを中止しました。別名で保存してください。".into());
    }
    Ok(())
}

#[test]
fn detects_equal_size_replacement_with_restored_mtime() {
    let dir = std::env::temp_dir().join(format!("wxele-stamp-{}", new_chart_id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("book.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    save(&mut doc, &path).unwrap();
    assert_eq!(doc.source_sha256, Some(file_sha256(&path).unwrap()));
    let mut doc = open(&path).unwrap();
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    let mut external = std::fs::read(&path).unwrap();
    external[0] ^= 1;
    std::fs::write(&path, &external).unwrap();
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(modified).unwrap();
    assert_eq!(doc.source_stamp, stamp(&path));
    assert!(save(&mut doc, &path).is_err());
    assert!(write_document_bytes(&doc, &path, b"late edit").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), external);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}
