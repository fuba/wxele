use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub struct Unavailable;

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn open_documents(extension: &str) -> Result<Vec<PathBuf>, Unavailable> {
    choose(false, extension, None).map(|path| path.into_iter().collect())
}

#[cfg(target_os = "linux")]
pub fn open_documents(extension: &str) -> Result<Vec<PathBuf>, Unavailable> {
    choose_linux(false, extension, None, true)
}

#[cfg(windows)]
pub fn open_documents(extension: &str) -> Result<Vec<PathBuf>, Unavailable> {
    choose_windows(false, extension, None, true)
}

#[cfg(target_os = "macos")]
pub fn open_documents(_extension: &str) -> Result<Vec<PathBuf>, Unavailable> {
    use objc2::{MainThreadMarker, rc::autoreleasepool};
    use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};

    let main_thread = MainThreadMarker::new().ok_or(Unavailable)?;
    Ok(autoreleasepool(|_| {
        let panel = NSOpenPanel::openPanel(main_thread);
        panel.setAllowedContentTypes(&macos_file_types(OFFICE_EXTENSIONS));
        panel.setCanChooseFiles(true);
        panel.setCanChooseDirectories(false);
        panel.setAllowsMultipleSelection(true);
        if panel.runModal() != NSModalResponseOK {
            return Vec::new();
        }
        panel
            .URLs()
            .iter()
            .filter_map(|url| macos_file_path(&url))
            .collect()
    }))
}

#[cfg(target_os = "macos")]
pub fn choose(
    save: bool,
    extension: &str,
    suggested: Option<&Path>,
) -> Result<Option<PathBuf>, Unavailable> {
    Ok(choose_native(save, extension, suggested))
}

#[cfg(windows)]
pub fn choose(
    save: bool,
    extension: &str,
    suggested: Option<&Path>,
) -> Result<Option<PathBuf>, Unavailable> {
    choose_windows(save, extension, suggested, false).map(|paths| paths.into_iter().next())
}

#[cfg(windows)]
fn choose_windows(
    save: bool,
    extension: &str,
    suggested: Option<&Path>,
    multiple: bool,
) -> Result<Vec<PathBuf>, Unavailable> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let presentation_save = save && matches!(extension, "pptx" | "ppt");
    let filter: Vec<u16> = (if presentation_save {
        "プレゼンテーション (*.pptx)\0*.pptx\0旧形式プレゼンテーション (*.ppt)\0*.ppt\0\0"
    } else if save && extension == "csv" {
        "CSV\0*.csv\0\0"
    } else if save && extension == "tsv" {
        "TSV\0*.tsv\0\0"
    } else if extension == "pdf" {
        "PDF\0*.pdf\0\0"
    } else if extension == "png" {
        "Images\0*.png;*.jpg;*.jpeg\0All files\0*.*\0\0"
    } else if !save {
        "Office / CSV / TSV\0*.xlsx;*.xls;*.docx;*.doc;*.pptx;*.ppt;*.csv;*.tsv\0All files\0*.*\0\0"
    } else {
        "Office files\0*.xlsx;*.xls;*.docx;*.doc;*.pptx;*.ppt\0All files\0*.*\0\0"
    })
    .encode_utf16()
    .collect();
    let ext: Vec<u16> = extension.encode_utf16().chain(Some(0)).collect();
    let mut path = vec![0u16; 32768];
    if let Some(suggested) = suggested {
        let initial: Vec<_> = suggested.as_os_str().encode_wide().collect();
        if initial.len() < path.len() {
            path[..initial.len()].copy_from_slice(&initial);
        }
    }
    unsafe {
        let mut dialog: OPENFILENAMEW = std::mem::zeroed();
        dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        dialog.lpstrFilter = filter.as_ptr();
        if presentation_save {
            dialog.nFilterIndex = if extension == "ppt" { 2 } else { 1 };
        }
        dialog.lpstrFile = path.as_mut_ptr();
        dialog.nMaxFile = path.len() as u32;
        dialog.lpstrDefExt = ext.as_ptr();
        dialog.Flags = OFN_EXPLORER
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            };
        if multiple {
            dialog.Flags |= OFN_ALLOWMULTISELECT;
        }
        let success = if save {
            GetSaveFileNameW(&mut dialog)
        } else {
            GetOpenFileNameW(&mut dialog)
        };
        if success == 0 {
            return if CommDlgExtendedError() == 0 {
                Ok(Vec::new())
            } else {
                Err(Unavailable)
            };
        }
    }
    Ok(windows_selected_paths(&path, multiple))
}

#[cfg(windows)]
fn windows_selected_paths(buffer: &[u16], multiple: bool) -> Vec<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    let mut fields = buffer
        .split(|&code| code == 0)
        .take_while(|part| !part.is_empty());
    let Some(first) = fields.next() else {
        return Vec::new();
    };
    let path = PathBuf::from(OsString::from_wide(first));
    if multiple {
        // Explorer returns a directory followed by the selected file names,
        // or a single full path when just one item was selected.
        let files: Vec<_> = fields
            .map(|name| path.join(OsString::from_wide(name)))
            .collect();
        if !files.is_empty() {
            return files;
        }
    }
    vec![path]
}

#[cfg(all(test, windows))]
#[test]
fn windows_file_dialog_decodes_full_paths_and_multiple_file_names() {
    let single: Vec<_> = "C:\\会議\\見積 🦀.xlsx\0\0".encode_utf16().collect();
    assert_eq!(
        windows_selected_paths(&single, true),
        [PathBuf::from("C:\\会議\\見積 🦀.xlsx")]
    );
    let names: Vec<_> = "C:\\会議\0見積 🦀.xlsx\0資料 2.docx\0\0ignored"
        .encode_utf16()
        .collect();
    assert_eq!(
        windows_selected_paths(&names, true),
        [
            Path::new("C:\\会議").join("見積 🦀.xlsx"),
            Path::new("C:\\会議").join("資料 2.docx"),
        ],
    );
    assert_eq!(
        windows_selected_paths(&names, false),
        [PathBuf::from("C:\\会議")]
    );
    assert!(windows_selected_paths(&[0, 0], true).is_empty());
}
#[cfg(target_os = "macos")]
const OFFICE_EXTENSIONS: &[&str] = &["xlsx", "xls", "docx", "doc", "pptx", "ppt", "csv", "tsv"];

#[cfg(target_os = "macos")]
fn macos_file_types(
    extensions: &[&str],
) -> objc2::rc::Retained<objc2_foundation::NSArray<objc2_uniform_type_identifiers::UTType>> {
    use objc2_foundation::{NSArray, NSString};
    use objc2_uniform_type_identifiers::UTType;
    let types: Vec<_> = extensions
        .iter()
        .filter_map(|extension| UTType::typeWithFilenameExtension(&NSString::from_str(extension)))
        .collect();
    NSArray::from_retained_slice(&types)
}

#[cfg(target_os = "macos")]
pub(crate) fn macos_file_path(url: &objc2_foundation::NSURL) -> Option<PathBuf> {
    use std::{
        ffi::{CStr, OsStr},
        os::unix::ffi::OsStrExt,
        ptr::NonNull,
    };
    let mut buffer = [0_u8; libc::PATH_MAX as usize];
    let capacity = buffer.len();
    let destination = NonNull::from(&mut buffer[0]).cast();
    // Foundation writes at most capacity bytes, including the terminator.
    if !unsafe { url.getFileSystemRepresentation_maxLength(destination, capacity) } {
        return None;
    }
    let path = CStr::from_bytes_until_nul(&buffer).ok()?.to_bytes();
    (!path.is_empty()).then(|| PathBuf::from(OsStr::from_bytes(path)))
}

#[cfg(target_os = "macos")]
fn choose_native(save: bool, extension: &str, suggested: Option<&Path>) -> Option<PathBuf> {
    use objc2::{MainThreadMarker, rc::autoreleasepool};
    use objc2_app_kit::{NSModalResponseOK, NSOpenPanel, NSSavePanel};
    use objc2_foundation::{NSString, NSURL};
    use std::ffi::OsStr;

    let main_thread = MainThreadMarker::new()?;
    let extensions: &[&str] = if save && matches!(extension, "ppt" | "pptx") {
        if extension == "ppt" {
            &["ppt", "pptx"]
        } else {
            &["pptx", "ppt"]
        }
    } else if save {
        std::slice::from_ref(&extension)
    } else if extension == "png" {
        &["png", "jpg", "jpeg"]
    } else {
        OFFICE_EXTENSIONS
    };
    autoreleasepool(|_| {
        let types = macos_file_types(extensions);
        let show = |panel: &NSSavePanel| {
            panel.setAllowedContentTypes(&types);
            if panel.runModal() != NSModalResponseOK {
                return None;
            }
            let url = panel.URL()?;
            macos_file_path(&url)
        };
        if save {
            let panel = NSSavePanel::savePanel(main_thread);
            panel.setAllowsOtherFileTypes(extension != "pdf");
            if let Some(suggested) = suggested {
                if let Some(name) = suggested.file_name().and_then(OsStr::to_str) {
                    panel.setNameFieldStringValue(&NSString::from_str(name));
                }
                if let Some(directory) = suggested
                    .parent()
                    .filter(|path| path.is_absolute())
                    .and_then(Path::to_str)
                {
                    let url =
                        NSURL::fileURLWithPath_isDirectory(&NSString::from_str(directory), true);
                    panel.setDirectoryURL(Some(&url));
                }
            }
            show(&panel)
        } else {
            let panel = NSOpenPanel::openPanel(main_thread);
            panel.setCanChooseFiles(true);
            panel.setCanChooseDirectories(false);
            panel.setAllowsMultipleSelection(false);
            show(&panel)
        }
    })
}

#[cfg(target_os = "linux")]
pub fn choose(
    save: bool,
    extension: &str,
    suggested: Option<&Path>,
) -> Result<Option<PathBuf>, Unavailable> {
    choose_linux(save, extension, suggested, false).map(|paths| paths.into_iter().next())
}

// Zenity returns absolute, canonical paths through GIO. Three consecutive
// slashes cannot occur in one of those paths, even at the beginning.
#[cfg(target_os = "linux")]
const LINUX_PATH_SEPARATOR: &str = "///";

#[cfg(target_os = "linux")]
fn choose_linux(
    save: bool,
    extension: &str,
    suggested: Option<&Path>,
    multiple: bool,
) -> Result<Vec<PathBuf>, Unavailable> {
    use std::{env, ffi::OsString, process::Command};

    if env::var_os("DISPLAY").is_none_or(|value| value.is_empty())
        && env::var_os("WAYLAND_DISPLAY").is_none_or(|value| value.is_empty())
    {
        return Err(Unavailable);
    }
    let mut dialog = Command::new("zenity");
    dialog.arg("--file-selection");
    if multiple {
        dialog
            .arg("--multiple")
            .arg(format!("--separator={LINUX_PATH_SEPARATOR}"));
    }
    if save {
        let mut filename = OsString::from("--filename=");
        if let Some(suggested) = suggested {
            filename.push(suggested.as_os_str());
        } else {
            filename.push(format!("無題.{extension}"));
        }
        dialog
            .args(["--title=名前を付けて保存", "--save", "--confirm-overwrite"])
            .arg(filename);
    } else {
        dialog.arg("--title=開く").arg(if extension == "png" {
            "--file-filter=画像 | *.png *.jpg *.jpeg *.PNG *.JPG *.JPEG"
        } else {
            "--file-filter=Office / CSV / TSV | *.xlsx *.xls *.docx *.doc *.pptx *.ppt *.csv *.tsv *.XLSX *.XLS *.DOCX *.DOC *.PPTX *.PPT *.CSV *.TSV"
        }).arg("--file-filter=すべてのファイル | *");
    }
    linux_selection(dialog.output().map_err(|_| Unavailable)?, multiple)
}

#[cfg(target_os = "linux")]
fn linux_selection(
    output: std::process::Output,
    multiple: bool,
) -> Result<Vec<PathBuf>, Unavailable> {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    match output.status.code() {
        Some(0) => {
            let mut data = output.stdout.strip_suffix(b"\n").unwrap_or(&output.stdout);
            if data.is_empty() || data.contains(&0) {
                return Err(Unavailable);
            }
            if !multiple {
                return Ok(vec![PathBuf::from(OsStr::from_bytes(data))]);
            }
            let separator = LINUX_PATH_SEPARATOR.as_bytes();
            let mut paths = Vec::new();
            loop {
                let end = data
                    .windows(separator.len())
                    .position(|part| part == separator);
                let path = &data[..end.unwrap_or(data.len())];
                if !path.starts_with(b"/") {
                    return Err(Unavailable);
                }
                paths.push(PathBuf::from(OsStr::from_bytes(path)));
                let Some(end) = end else { return Ok(paths) };
                data = &data[end + separator.len()..];
            }
        }
        Some(1) => Ok(Vec::new()),
        _ => Err(Unavailable),
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn choose(_: bool, _: &str, _: Option<&Path>) -> Result<Option<PathBuf>, Unavailable> {
    Err(Unavailable)
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn linux_file_picker_keeps_path_bytes_and_distinguishes_cancel_from_failure() {
    use std::os::unix::{ffi::OsStrExt, process::ExitStatusExt};
    use std::process::{ExitStatus, Output};
    let output = |code, stdout: &[u8]| Output {
        status: ExitStatus::from_raw(code << 8),
        stdout: stdout.to_vec(),
        stderr: vec![],
    };
    let path = "/tmp/帳票 🦀 \n.xlsx ";
    let selected = linux_selection(output(0, format!("{path}\n").as_bytes()), false).unwrap();
    assert_eq!(selected[0].as_os_str().as_bytes(), path.as_bytes());
    let second = b"/tmp/second | \xff.doc";
    let buffer = [
        path.as_bytes(),
        LINUX_PATH_SEPARATOR.as_bytes(),
        second,
        b"\n",
    ]
    .concat();
    let selected = linux_selection(output(0, &buffer), true).unwrap();
    assert_eq!(selected.len(), 2);
    assert_eq!(selected[0].as_os_str().as_bytes(), path.as_bytes());
    assert_eq!(selected[1].as_os_str().as_bytes(), second);
    assert_eq!(linux_selection(output(1, b""), true), Ok(Vec::new()));
    assert!(linux_selection(output(255, b""), false).is_err());
    assert!(linux_selection(output(0, b"\n"), false).is_err());
    assert!(linux_selection(output(0, b"/tmp/a.xlsx///(null)\n"), true).is_err());
}
