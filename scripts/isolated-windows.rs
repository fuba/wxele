// Windows-only test driver. Build with rustc --edition 2021.
// No desktop switch, shared application state, global input or shared clipboard access.
use std::{env, io, mem, path::PathBuf, ptr::null_mut};

type Handle = *mut std::ffi::c_void;
#[repr(C)]
struct Startup {
    size: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    fields: [u32; 8],
    show: u16,
    reserved_len: u16,
    reserved_ptr: *mut u8,
    stdio: [Handle; 3],
}
#[repr(C)]
struct Process {
    process: Handle,
    thread: Handle,
    pid: u32,
    tid: u32,
}
#[link(name = "user32")]
extern "system" {
    fn CreateWindowStationW(name: *const u16, flags: u32, access: u32, security: Handle) -> Handle;
    fn SetProcessWindowStation(handle: Handle) -> i32;
    fn GetProcessWindowStation() -> Handle;
    fn CloseWindowStation(handle: Handle) -> i32;
    fn CreateDesktopW(
        name: *const u16,
        device: Handle,
        mode: Handle,
        flags: u32,
        access: u32,
        security: Handle,
    ) -> Handle;
    fn CloseDesktop(handle: Handle) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn CreateProcessW(
        app: *const u16,
        command: *mut u16,
        security: Handle,
        thread: Handle,
        inherit: i32,
        flags: u32,
        env: Handle,
        dir: Handle,
        info: *const Startup,
        result: *mut Process,
    ) -> i32;
    fn WaitForSingleObject(handle: Handle, timeout: u32) -> u32;
    fn TerminateProcess(handle: Handle, code: u32) -> i32;
    fn GetExitCodeProcess(handle: Handle, code: *mut u32) -> i32;
    fn GetCurrentThreadId() -> u32;
    fn CloseHandle(handle: Handle) -> i32;
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

#[repr(C)]
struct Target {
    private: bool,
    pid: u32,
    window: Handle,
}
#[link(name = "user32")]
extern "system" {
    fn EnumDesktopWindows(
        desk: Handle,
        callback: unsafe extern "system" fn(Handle, isize) -> i32,
        arg: isize,
    ) -> i32;
    fn GetWindowThreadProcessId(hwnd: Handle, pid: *mut u32) -> u32;
    fn IsWindowVisible(hwnd: Handle) -> i32;
    fn GetWindowRect(hwnd: Handle, rect: *mut i32) -> i32;
    fn SetWindowPos(hwnd: Handle, after: Handle, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
    fn GetClientRect(hwnd: Handle, rect: *mut i32) -> i32;
    fn SendMessageTimeoutW(
        hwnd: Handle, msg: u32, key: usize, data: isize,
        flags: u32, timeout: u32, result: *mut usize,
    ) -> isize;
    fn GetKeyboardLayout(thread: u32) -> Handle;
    fn VkKeyScanExW(ch: u16, layout: Handle) -> i16;
    fn MapVirtualKeyExW(code: u32, kind: u32, layout: Handle) -> u32;
    fn PostMessageW(hwnd: Handle, msg: u32, key: usize, data: isize) -> i32;
    fn SetProcessDpiAwarenessContext(value: isize) -> i32;
    fn GetThreadDesktop(id: u32) -> Handle;
    fn SetThreadDesktop(desk: Handle) -> i32;
    fn AttachThreadInput(src: u32, dst: u32, attach: i32) -> i32;
    fn SetKeyboardState(keys: *const u8) -> i32;
    fn GetDpiForWindow(hwnd: Handle) -> u32;
    fn GetWindowTextW(hwnd: Handle, buf: *mut u16, size: i32) -> i32;
}
unsafe extern "system" fn find(hwnd: Handle, arg: isize) -> i32 {
    let target = &mut *(arg as *mut Target);
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == target.pid && (target.private || IsWindowVisible(hwnd) != 0) && title(hwnd).contains("Wxele") {
        target.window = hwnd;
        return 0;
    }
    1
}
unsafe fn title(hwnd: Handle) -> String {
    let mut buf = [0u16; 256];
    let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), 256);
    String::from_utf16_lossy(&buf[..n as usize])
}
fn delay(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
}
fn resize_mode(mode: &str) -> bool {
    matches!(mode, "--resize-both" | "--resize-width" | "--resize-original"
        | "--resize-redo-width" | "--resize-redo-both")
}
fn merged_mode(mode: &str) -> bool {
    matches!(mode, "--merged-entry" | "--merged-formula")
}

fn sort_mode(mode: &str) -> bool {
    matches!(mode, "--saved-filter" | "--cleared-unique" | "--roster-short" | "--roster-tall")
}

fn chart_columns(mode: &str) -> bool {
    matches!(mode, "--chart-headers" | "--chart-plain" | "--chart-raw")
}

fn print_breaks(mode: &str) -> bool {
    matches!(mode, "--breaks-short" | "--breaks-tall" | "--titles-short" | "--titles-tall")
}

fn visible_paste(mode: &str) -> bool {
    matches!(mode, "--visible-full" | "--visible-formulas")
}

fn validation_mode(mode: &str) -> bool {
    matches!(mode, "--dv-create" | "--dv-reuse")
}

fn private_mode(mode: &str) -> bool {
    if validation_mode(mode) { return true; }
    if matches!(mode, "--form-entry" | "--form-author") { return true; }
    if visible_paste(mode) || chart_columns(mode) || print_breaks(mode) || mode == "--filtered-cut" { return true; }
    if sort_mode(mode) || matches!(mode, "--word-history" | "--word-styles" | "--grid-links" | "--stamp") { return true; }
    resize_mode(mode) || merged_mode(mode) || matches!(mode, "--spill-four" | "--spill-two" | "--spill-price" | "--paste-formats" | "--layout" | "--layout-undo" | "--widths" | "--heights" | "--widths-heading" | "--heights-heading")
}

// A private desktop alone shares the station clipboard. Never fall back to
// the interactive station if creation or attachment fails.
struct PrivateStation {
    original: Handle,
    station: Handle,
}

impl PrivateStation {
    unsafe fn create(name: &str) -> io::Result<Self> {
        let original = GetProcessWindowStation();
        if original.is_null() { return Err(io::Error::last_os_error()); }
        const CWF_CREATE_ONLY: u32 = 1;
        const GENERIC_ALL: u32 = 0x10000000;
        let station = CreateWindowStationW(wide(name).as_ptr(), CWF_CREATE_ONLY, GENERIC_ALL, null_mut());
        if station.is_null() { return Err(io::Error::last_os_error()); }
        let guard = Self { original, station };
        if SetProcessWindowStation(station) == 0 || GetProcessWindowStation() != station {
            return Err(io::Error::last_os_error());
        }
        Ok(guard)
    }
}

impl Drop for PrivateStation {
    fn drop(&mut self) {
        unsafe {
            SetProcessWindowStation(self.original);
            CloseWindowStation(self.station);
        }
    }
}

unsafe fn edit(desk: Handle, pid: u32, mode: &str) -> bool {
    if private_mode(mode) && SetThreadDesktop(desk) == 0 {
        eprintln!("Cannot attach to private desktop: {}", io::Error::last_os_error());
        return false;
    }
    let mut target = Target {
        private: private_mode(mode),
        pid,
        window: null_mut(),
    };
    for _ in 0..100 {
        EnumDesktopWindows(desk, find, &mut target as *mut _ as isize);
        if !target.window.is_null() {
            break;
        }
        delay(100);
    }
    let w = target.window;
    if w.is_null() {
        eprintln!("No application window on test desktop: {}", io::Error::last_os_error());
        return false;
    }
    delay(1200);
    let dpi = GetDpiForWindow(w) as isize;
    let mut rect = [0i32; 4];
    if dpi == 0 || GetClientRect(w, rect.as_mut_ptr()) == 0 {
        return false;
    }
    let button_positions = mode == "--sales-mouse-buttons";
    let mode = if button_positions { "--sales-mouse" } else { mode };
    let compact = mode.ends_with("-compact");
    let mode = mode.strip_suffix("-compact").unwrap_or(mode);
    let wildcard = mode == "--sheet-wildcard";
    let freeze = matches!(mode, "--freeze-dynamic" | "--freeze-print" | "--sheet-freeze" | "--freeze-short" | "--freeze-hold" | "--fill-hold");
    if compact || wildcard || freeze || (private_mode(mode) && !merged_mode(mode)) {
        let mut owner = 0;
        GetWindowThreadProcessId(w, &mut owner);
        let mut frame = [0; 4];
        let (width, height) = match mode {
            "--roster-short" | "--breaks-short" | "--titles-short" => (1280, 720),
            "--roster-tall" => (1460, 940),
            _ if sort_mode(mode) => (1280, 850),
            _ if freeze || private_mode(mode) => (1460, 940),
            _ if wildcard => (1100, 720),
            _ => (960, 600),
        };
        let size = [(width * dpi / 96) as i32, (height * dpi / 96) as i32];
        if owner != pid || GetWindowRect(w, frame.as_mut_ptr()) == 0
            || SetWindowPos(w, null_mut(), 0, 0,
                frame[2] - frame[0] + size[0] - (rect[2] - rect[0]),
                frame[3] - frame[1] + size[1] - (rect[3] - rect[1]), 0x16) == 0
        {
            return false;
        }
        delay(600);
        if GetClientRect(w, rect.as_mut_ptr()) == 0
            || [rect[2] - rect[0], rect[3] - rect[1]] != size
        {
            eprintln!("Expected client size {size:?}, got {rect:?}");
            return false;
        }
    }
    let width = (rect[2] - rect[0]) as isize * 96 / dpi;
    let height = (rect[3] - rect[1]) as isize * 96 / dpi;
    println!("{} dpi={dpi} width={width} height={height}", title(w));
    let post = |msg, key, data| {
        let mut owner = 0;
        GetWindowThreadProcessId(w, &mut owner);
        if owner == pid {
            if PostMessageW(w, msg, key, data) == 0 {
                eprintln!("Message {msg:#x} failed: {}", io::Error::last_os_error());
            }
        }
    };
    // Keep the short Tab/edit sequence available for input timing diagnostics.
    let rapid = mode == "--protected" && std::env::var_os("WXELE_TEST_RAPID_TAB").is_some();
    let press = |key, scan: isize| {
        post(0x100, key, 1 | (scan << 16));
        delay(if rapid { 35 } else { 90 });
        post(0x101, key, 0xc0000001 | (scan << 16));
        delay(if rapid { 105 } else { 350 });
    };
    let mut owner = 0;
    let tid = GetWindowThreadProcessId(w, &mut owner);
    // Modifier state is local to the test thread and its own child only.
    let original = GetThreadDesktop(GetCurrentThreadId());
    if owner != pid || original.is_null() || SetThreadDesktop(desk) == 0 {
        return false;
    }
    let search = matches!(mode, "--preview-match" | "--preview-exclude" | "--preview-address");
    let preview = matches!(mode, "--preview-match" | "--preview-exclude" | "--preview-address" | "--preview-current" | "--preview-all" | "--preview-even" | "--preview-clear" | "--preview-menu-even" | "--preview-menu-both" | "--preview-menu-from" | "--preview-menu-through" | "--preview-menu-omit");
    let bubble = matches!(mode, "--bubble-zero" | "--bubble-na");
    if resize_mode(mode) || freeze || wildcard || preview || bubble || matches!(mode, "--sales-mouse" | "--sales-handle" | "--sales-reverse" | "--sales-filter" | "--sales-filter-click" | "--sales-filter-header") {
        // Let the initial workbook render finish before the first grid click.
        // A visible top-level window can still be displaying the start screen.
        delay(900);
        // Logical client coordinates for the sales fixture at standard UI scale.
        let point = |x: isize, y: isize| ((y * dpi / 96) << 16) | (x * dpi / 96);
        let drag = |x, y, ex, ey| {
            let mut owner = 0;
            GetWindowThreadProcessId(w, &mut owner);
            if owner != pid {
                return false;
            }

            // Queue the gesture together without moving the system pointer.
            let start = point(x, y);
            let end = point(ex, ey);
            for (message, buttons, position) in [
                (0x200, 0, start), // WM_MOUSEMOVE
                (0x201, 1, start), // WM_LBUTTONDOWN
                (0x200, 1, end),
                (0x202, 0, end), // WM_LBUTTONUP
            ] {
                // Exercise the client coordinates carried by the button messages
                // when no separate move was delivered at either endpoint.
                if (button_positions || search) && message == 0x200 {
                    continue;
                }
                if PostMessageW(w, message, buttons, position) == 0 {
                    eprintln!("Mouse message {message:#x}: {}", io::Error::last_os_error());
                    return false;
                }
            }
            delay(if resize_mode(mode) { 180 } else if preview { 800 } else { 450 });
            true
        };
        let click = |x, y| drag(x, y, x, y);
        if preview || bubble {
            // Use the minimum logical width for preview and chart commands.
            let mut outer = [0; 4];
            let target = (960 * dpi / 96) as i32;
            if GetWindowRect(w, outer.as_mut_ptr()) == 0
                || SetWindowPos(w, null_mut(), 0, 0,
                    outer[2] - outer[0] + target - (rect[2] - rect[0]),
                    outer[3] - outer[1], 0x16) == 0
            {
                SetThreadDesktop(original);
                return false;
            }
            delay(650);
        }
        if search {
            let exclude = mode == "--preview-exclude";
            press(0x72, 61); // F3 opens and focuses the empty search field.
            if mode == "--preview-address" {
                if !click(238, 148) {
                    SetThreadDesktop(original);
                    return false;
                }
                press(0x44, 32); // D2
                press(0x32, 3);
            } else {
                // The portrait fixture has 111 in the first header and 999 in the last.
                let (key, scan) = if exclude { (0x31, 2) } else { (0x39, 10) };
                for _ in 0..3 {
                    press(key, scan);
                }
            }
            press(13, 28);
            println!("found: {}", title(w));
            if !click(if exclude { 563 } else { 470 }, 148) {
                SetThreadDesktop(original);
                return false;
            }
            press(0x1b, 1);
        }
        if resize_mode(mode) {
            // Resize A by 28 px, then row 1 by 24 px.
            if !drag(190, 201, 218, 201) || !drag(25, 253, 25, 277) {
                SetThreadDesktop(original);
                return false;
            }
        } else if mode == "--fill-hold" {
            // Select A1:B1 and grab the lower-right fill handle. As for the
            // heading test, use the coordinates of the button event itself.
            if !drag(80, 225, 165, 225) {
                SetThreadDesktop(original);
                return false;
            }
            delay(600);
            post(0x201, 1, point(172, 234));
            delay(400);
            post(0x200, 1, point(172, 941));
            delay(5000);
            post(0x202, 0, point(172, 941));
            delay(650);
        } else if freeze {
            let heading = |x: isize, y: isize, slot: isize| {
                let at = point(x, y);
                post(0x200, 0, at);
                post(0x204, 2, at); // WM_RBUTTONDOWN
                post(0x205, 0, at); // WM_RBUTTONUP
                delay(800);
                let applied = click(x + 65, y + 21 + 34 * slot);
                // Let the next heading use the updated pane and menu layout.
                delay(400);
                applied
            };
            if !heading(28, 252, 6) || !heading(165, 201, 7) {
                SetThreadDesktop(original);
                return false;
            }
            if matches!(mode, "--freeze-print" | "--freeze-dynamic") {
                // Repeat both axes on paper, then remove both on-screen splits.
                if !heading(28, 252, 8) || !heading(165, 201, 9)
                    || !heading(28, 252, 7) || !heading(165, 201, 8)
                {
                    SetThreadDesktop(original);
                    return false;
                }
            } else if mode != "--sheet-freeze" {
                // Use button coordinates for the anchor and a single captured
                // move one client pixel past the corner. An in-client synthetic
                // move arms leave tracking against the unrelated real pointer.
                let corner = point(1461, 941);
                post(0x201, 1, point(214, 268));
                delay(400);
                post(0x200, 1, corner);
                delay(if mode == "--freeze-short" { 350 } else { 5000 });
                post(0x202, 0, corner);
                delay(650);
            }
        } else if wildcard {
            // Whole cell, skip formulas, wildcards and visible cells only.
            if !click(713, 67) || !click(795, 56) || !click(795, 80)
                || !click(290, 84) || !click(95, 55)
            {
                SetThreadDesktop(original);
                return false;
            }
            press(0x31, 2);
            press(0x6a, 55); // VK_MULTIPLY, independent of keyboard layout
            press(0x33, 4);
            if !click(340, 55) {
                SetThreadDesktop(original);
                return false;
            }
            press(0x37, 8);
            if !click(660, 67) {
                SetThreadDesktop(original);
                return false;
            }
        } else if bubble {
            // Select chart, reveal Series, choose Zero, optionally include #N/A.
            if !click(480, 525) || !click(899, 19) || !click(808, 19)
                || !click(612, 48) || !click(612, 94)
                || (mode == "--bubble-na" && !click(557, 71))
                || !click(731, 73) || !click(731, 119) || !click(703, 97)
            {
                SetThreadDesktop(original);
                return false;
            }
        } else if preview {
            // "even" selects page 2. Clearing it must allow landscape,
            // which removes that page from the two-page portrait fixture.
            let choose = || match mode {
                "--preview-current" => click(362, 21),
                "--preview-even" | "--preview-clear" => {
                    if !click(295, 18) {
                        return false;
                    }
                    for (key, scan) in [(0x45, 18), (0x56, 47), (0x45, 18), (0x4e, 49), (13, 28)] {
                        press(key, scan);
                    }
                    mode == "--preview-even" || click(362, 21)
                }
                "--preview-menu-even" | "--preview-menu-both" | "--preview-menu-from" | "--preview-menu-through" | "--preview-menu-omit" => {
                    let pages = |y| click(295, 44) && click(295, y);
                    match mode {
                        "--preview-menu-from" => pages(170),
                        "--preview-menu-through" => pages(191),
                        "--preview-menu-omit" => pages(170) && pages(191) && pages(149),
                        _ => pages(107) && (mode == "--preview-menu-even" || pages(65)),
                    }
                }
                _ => true,
            };
            // The next click must not run on the previous page. Do not retry a
            // click: the current-page control becomes Clear after selection.
            let wait_preview = |step: &str, page: usize, selected: bool, dirty: bool| {
                if mode != "--preview-current" && !search {
                    return true;
                }
                let marker = format!("印刷プレビュー {page}/");
                for _ in 0..60 {
                    let caption = title(w);
                    if caption.contains(&marker)
                        && caption.contains("（印刷対象 1ページ）") == selected
                        && caption.contains('*') == dirty
                    {
                        println!("{step}: {caption}");
                        return true;
                    }
                    delay(80);
                }
                eprintln!("{step}: expected page {page}, selected={selected}, dirty={dirty}, got {}", title(w));
                false
            };
            if (!search && !wait_preview("initial preview", 1, false, false))
                || (!search && (!click(513, 21) || !wait_preview("next page", 2, false, false)))
                || !choose()
                || !wait_preview("select current", 2, true, false)
                || !click(687, 79)
                || !wait_preview("center", 2, true, true)
                || !click(209, 79)
                || !wait_preview("orientation guard", 2, true, true)
            {
                SetThreadDesktop(original);
                return false;
            }
            press(0x1b, 1);
        } else if matches!(mode, "--sales-filter" | "--sales-filter-click" | "--sales-filter-header") {
            // On the Data tab, keep the first row and edit the second visible
            // row. With the header hidden the same record is at the top.
            let keep = mode == "--sales-filter-header";
            let heading = if keep { 186 } else { 199 };
            let quantity = if keep { 241 } else { 225 };
            // The Data ribbon moves Names and Table off this page below 1280.
            let header_x = if width < 1280 { 269 } else { 481 };
            if (keep && !drag(header_x, 75, header_x + 1, 75)) || !drag(237, heading, 238, heading) {
                SetThreadDesktop(original);
                return false;
            }
            if mode != "--sales-filter" {
                if !drag(290, heading + 191, 291, heading + 191) {
                    SetThreadDesktop(original);
                    return false;
                }
            } else {
                // Home reaches multi-select, the first enabled command.
                press(0x24, 0x147);
                press(0x28, 0x150);
                press(13, 28);
            }
            if !drag(292, quantity, 293, quantity) {
                SetThreadDesktop(original);
                return false;
            }
            press(0x37, 8);
            press(13, 28);
        } else {
            // The compact Home ribbon raises the column header by 56 logical px.
            let offset: isize = if compact { 56 } else { 0 };
            let drag = |x, y: isize, ex, ey: isize| drag(x, y - offset, ex, ey - offset);
            let mut sent = drag(292, 254, 293, 254);
            press(0x37, 8);
            press(13, 28);
            // Re-enter B2 at a distinct point. Winit suppresses identical moves,
            // even if the private desktop sent a cursor leave between gestures.
            if mode == "--sales-handle" {
                sent &= drag(300, 255, 301, 255);
                sent &= drag(337, 267, 337, 308);
            } else if mode == "--sales-reverse" {
                sent &= drag(300, 308, 301, 255);
            } else {
                sent &= drag(300, 255, 301, 308);
            }
            // Widen A by 40 logical pixels using its header boundary.
            sent &= drag(252, 199, 292, 199);
            if !sent {
                SetThreadDesktop(original);
                return false;
            }
        }
    } else if mode == "--estimate" {
        // Navigate from the merged title to C14 and edit quantity and price.
        for _ in 0..13 {
            press(0x28, 0x150);
        }
        for (key, scan) in [
            (0x27, 0x14d), (0x27, 0x14d), (0x36, 7), (9, 15), (9, 15),
            (0x31, 2), (0x32, 3), (0x30, 11), (0x30, 11), (0x30, 11), (13, 28),
        ] {
            press(key, scan);
        }
    } else if mode == "--line-break" {
        // Edit A2 and select the space immediately before the crab emoji.
        for (key, scan) in [(0x28, 0x150), (0x71, 0x3c), (0x23, 0x14f), (0x25, 0x14b)] {
            press(key, scan);
        }
    } else if matches!(mode, "--hide-dimensions" | "--style-date" | "--format-percent") {
        // Start at A1. Move to the date in B3.
        for (key, scan) in [(0x28, 0x150), (0x28, 0x150), (0x27, 0x14d)] {
            press(key, scan);
        }
    } else if mode == "--protected" {
        // Tab skips locked formulas and wraps from E2 to A1.
        for (key, scan) in [
            (0x36, 7), (9, 15), (0x33, 4), (0x30, 11), (9, 15),
            (0x38, 9), (9, 15), (0x37, 8), (13, 28),
        ] {
            press(key, scan);
        }
    } else if mode == "--table-append" {
        // A1 -> C4, enter the price, then Tab past the calculated column.
        for (key, scan) in [
            (0x28, 0x150), (0x28, 0x150), (0x28, 0x150), (0x27, 0x14d), (0x27, 0x14d),
            (0x32, 3), (0x35, 6), (0x30, 11), (0x30, 11), (9, 15), (9, 15),
            // sales, 4, 100
            (0x53, 31), (0x41, 30), (0x4c, 38), (0x45, 18), (0x53, 31),
            (9, 15), (0x34, 5), (9, 15), (0x31, 2), (0x30, 11), (0x30, 11), (13, 28),
        ] {
            press(key, scan);
        }
    } else if private_mode(mode) || matches!(mode, "--sales-filter-key" | "--save-sheet" | "--save-table" | "--save-blank") {
        // Start at A1. Open the menu after setting up the private key state.
    } else if matches!(mode, "--sales-filter-clear" | "--sales-filter-fill") {
        // Start at C2. Shift+Down will extend to C4 across hidden row 3.
        for (key, scan) in [(0x27, 0x14d), (0x27, 0x14d), (0x28, 0x150)] {
            press(key, scan);
        }
    } else if mode == "--sales-subtotal" {
        // C5, below the saved auto-filter. Down skips the hidden last row.
        for (key, scan) in [(0x27, 0x14d), (0x27, 0x14d), (0x28, 0x150), (0x28, 0x150), (0x28, 0x150)] {
            press(key, scan);
        }
    } else if mode == "--sales-right" {
        // Reopen at the saved selection B3 and move to E3.
        for _ in 0..3 {
            press(0x27, 0x14d);
        }
    } else {
        // Enter 7 in B2. Enter advances to B3.
        for (key, scan) in [(0x27, 0x14d), (0x28, 0x150), (0x37, 8), (13, 28)] {
            press(key, scan);
        }
        if !title(w).contains('*') {
            SetThreadDesktop(original);
            return false;
        }
    }
    let modified_key = |modifier: usize, key, scan: isize, shift: bool, alt: bool| {
        let (left, code) = match modifier {
            0x10 => (0xa0, 0x2a), // Shift
            0x11 => (0xa2, 0x1d), // Ctrl
            0x12 => (0xa4, 0x38), // Alt
            _ => return false,
        };
        if AttachThreadInput(GetCurrentThreadId(), tid, 1) == 0 {
            return false;
        }
        let mut keys = [0u8; 256];
        keys[modifier] = 128;
        keys[left] = 128;
        if alt {
            keys[0x12] = 128;
            keys[0xa4] = 128;
        }
        if shift {
            keys[0x10] = 128;
            keys[0xa0] = 128;
        }
        if SetKeyboardState(keys.as_ptr()) == 0 {
            AttachThreadInput(GetCurrentThreadId(), tid, 0);
            return false;
        }
        // Handle the chord synchronously on this private desktop. Queued
        // letter messages can otherwise be translated after the modifier is lost.
        let send = |msg, vk, data| {
            SendMessageTimeoutW(w, msg, vk, data, 2, 1500, null_mut()) != 0
        };
        let pressed = send(0x100, modifier, 1 | (code << 16))
            && (!alt || send(0x100, 0x12, 0x380001))
            && (!shift || send(0x100, 0x10, 0x2a0001))
            && SetKeyboardState(keys.as_ptr()) != 0
            && send(0x100, key, 1 | (scan << 16));
        let released = send(0x101, key, 0xc0000001 | (scan << 16));
        delay(300);
        let cleared = SetKeyboardState([0; 256].as_ptr()) != 0;
        // Finish releasing the modifier before detaching the private queues.
        let modifier_up = (!shift || send(0x101, 0x10, 0xc02a0001))
            && (!alt || send(0x101, 0x12, 0xc0380001))
            && send(0x101, modifier, 0xc0000001 | (code << 16));
        delay(350);
        AttachThreadInput(GetCurrentThreadId(), tid, 0) != 0 && cleared && pressed && released && modifier_up
    };
    let chord = |modifier, key, scan| modified_key(modifier, key, scan, false, false);
    let ctrl = |key, scan| chord(0x11, key, scan);
    let click = |x: isize, y: isize| {
        let pos = ((y * dpi / 96) << 16) | (x * dpi / 96);
        post(0x200, 0, pos);
        delay(180);
        post(0x201, 1, pos);
        post(0x202, 0, pos);
        delay(600);
    };
    let filled = if target.private && validation_mode(mode) {
        let select = |last, scan| {
            click(60, 154);
            if !ctrl(0x41, 0x1e) { return false; }
            press(0x47, 0x22);
            press(0x33, 4);
            press(last, scan);
            press(13, 28);
            delay(300);
            true
        };
        let open = || click(if title(w).to_ascii_lowercase().contains(".xlsx") { 1275 } else { 1156 }, 55);
        if !select(0x30, 11) { return false; }
        if mode == "--dv-create" {
            if !chord(0x10, 0x28, 0x150) { return false; }
            open();
            click(306, 66);
            for (key, scan) in [(0x36, 7), (0xbc, 0x33), (0x38, 9)] { press(key, scan); }
            click(574, 55);
            click(1270, 156);
            click(1230, 207);
        } else {
            open();
            click(627, 55);
            if !select(0x31, 2) { return false; }
            click(1270, 156);
            click(1230, 182);
        }
        true
    } else if target.private && mode == "--form-entry" {
        // Start from a locked formula and use the protected ribbon to reach A1.
        press(0x27, 0x14d);
        click(340, 65);
        for (key, scan) in [
            (0x36, 7), (13, 28), (0x32, 3), (13, 28), (0x33, 4), (0x30, 11),
            (13, 28), (0x39, 10), (13, 28), (0x35, 6),
        ] { press(key, scan); }
        if !chord(0x10, 13, 28) { return false; }
        press(0x38, 9);
        press(9, 15);
        press(0x34, 5);
        if !chord(0x10, 13, 28) { return false; }
        press(0x37, 8);
        press(13, 28);
        true
    } else if target.private && mode == "--form-author" {
        // Use the name box rather than assuming a particular row height.
        let select = |key, scan| {
            click(63, 149);
            if !ctrl(0x41, 0x1e) { return false; }
            press(key, scan);
            press(0x31, 2);
            press(0x34, 5);
            press(13, 28);
            true
        };
        if !select(0x43, 0x2e) { return false; }
        click(255, 65);
        if !select(0x46, 0x21) { return false; }
        click(328, 65);
        click(414, 65);
        click(340, 65);
        press(0x36, 7);
        press(13, 28);
        true
    } else if target.private && visible_paste(mode) {
        // Navigate in screen order over hidden columns B/E and hidden row 4.
        let select = |right: usize| {
            if !ctrl(0x24, 0x147) { return false; }
            for _ in 0..right { press(0x27, 0x14d); }
            press(0x28, 0x150);
            press(0x28, 0x150);
            if !chord(0x10, 0x27, 0x14d) || !chord(0x10, 0x28, 0x150)
                || !chord(0x10, 0x79, 0x44) { return false; }
            // Select visible cells via Shift+F10 on any keyboard layout.
            press(0x23, 0x14f);
            press(0x26, 0x148);
            press(0x26, 0x148);
            press(13, 28);
            true
        };
        if !select(0) || !ctrl(0x42, 0x30) || !ctrl(0x43, 0x2e) { return false; }
        delay(600);
        if !select(2) { return false; }
        if mode == "--visible-full" {
            if !ctrl(0x56, 0x2f) { return false; }
        } else {
            if !modified_key(0x11, 0x56, 0x2f, false, true) { return false; }
            press(0x24, 0x147);
            press(0x28, 0x150);
            press(0x28, 0x150);
            press(13, 28);
        }
        delay(600);
        ctrl(0x5a, 0x2c) && ctrl(0x59, 0x15)
    } else if mode == "--filtered-cut" {
        // C2 to C4 across a filtered record. Save only after undo and redo.
        for (key, scan) in [(0x27, 0x14d), (0x27, 0x14d), (0x28, 0x150)] {
            press(key, scan);
        }
        delay(400);
        if !ctrl(0x58, 0x2d) { return false; }
        delay(500);
        press(0x28, 0x150);
        delay(400);
        for (key, scan) in [(0x56, 0x2f), (0x5a, 0x2c), (0x59, 0x15)] {
            if !ctrl(key, scan) { return false; }
            delay(600);
        }
        true
    } else if chart_columns(mode) || print_breaks(mode) {
        let start = if mode == "--chart-plain" { 250 } else { 230 };
        let drag = |x: isize, end: isize, flags| {
            let pos = |x: isize, y: isize| ((y * dpi / 96) << 16) | (x * dpi / 96);
            post(0x200, flags, pos(x, start));
            delay(250);
            post(0x201, flags | 1, pos(x, start));
            delay(300);
            post(0x200, flags | 1, pos(end, 290));
            delay(400);
            post(0x202, flags, pos(end, 290));
            delay(400);
        };
        if print_breaks(mode) { click(167, 301); } else { drag(205, 267, 0); }
        if AttachThreadInput(GetCurrentThreadId(), tid, 1) == 0 { return false; }
        let mut keys = [0u8; 256];
        keys[0x11] = 128;
        keys[0xa2] = 128;
        let ready = SetKeyboardState(keys.as_ptr()) != 0;
        if ready {
            post(0x100, 0x11, 0x1d0001);
            delay(250);
            if print_breaks(mode) { click(340, 352); } else { drag(76, 76, 8); }
        }
        let cleared = SetKeyboardState([0; 256].as_ptr()) != 0;
        post(0x101, 0x11, 0xc01d0001);
        delay(350);
        if AttachThreadInput(GetCurrentThreadId(), tid, 0) == 0 || !ready || !cleared {
            return false;
        }
        if print_breaks(mode) {
            // Start from the Linux "removed" fixture (column breaks only).
            click(151, 119);
            click(284, 114);
            click(624, 114);
            if !ctrl(0x5a, 0x2c) { return false; }
            click(780, 119);
            click(151, 119);
            click(284, 59);
            click(624, 59);
            if mode.starts_with("--breaks-") {
                click(284, 114);
                click(624, 114);
                click(425, 379);
                click(284, 114);
                click(624, 114);
            }
        } else {
            click(940, 56);
            if mode == "--chart-raw" { click(1140, 46); }
            click(1010, 66);
        }
        true
    } else if mode == "--grid-links" {
        // Resolve the brackets on the application's keyboard layout (JIS or US).
        let layout = GetKeyboardLayout(tid);
        let bracket = |ch: u8, shift| {
            let key = VkKeyScanExW(ch as u16, layout);
            if !(0..=255).contains(&key) { return false; }
            let scan = MapVirtualKeyExW(key as u32, 0, layout) as isize;
            scan != 0 && modified_key(0x11, key as usize, scan, shift, false)
        };
        // Mark the second reference B1, then retrace to the named source and its dependent.
        let second = || ctrl(0x24, 0x147) && bracket(b'[', false) && bracket(b']', true);
        if !second() || !ctrl(0x49, 0x17)
            || !second() || !bracket(b'[', true) || !ctrl(0x42, 0x30)
            || !bracket(b']', false) || !ctrl(0x49, 0x17) || !ctrl(0x24, 0x147) {
            return false;
        }
        // Follow A2's worksheet link and B2's calculated HYPERLINK.
        for right in [false, true] {
            press(0x28, 0x150);
            if right { press(0x27, 0x14d); }
            if !bracket(b'[', false) || !ctrl(0x49, 0x17) || !ctrl(0x24, 0x147) {
                return false;
            }
        }
        press(0x77, 0x42);
        press(0x27, 0x14d);
        press(0x28, 0x150);
        press(0x77, 0x42);
        ctrl(0x55, 0x16)
    } else if mode == "--word-styles" {
        click(700, 350);
        if !ctrl(0x24, 0x147) { return false; }
        for _ in 0..4 { press(0x28, 0x150); }
        click(460, 68);
        click(456, 132);
        click(700, 350);
        if !ctrl(0x24, 0x147) { return false; }
        for _ in 0..4 { press(0x28, 0x150); }
        press(0x23, 0x14f);
        press(0x0d, 0x1c);
        press(0x32, 0x03);
        press(0x33, 0x04);
        true
    } else if mode == "--word-history" {
        click(700, 350);
        if !ctrl(0x24, 0x147) { return false; }
        press(0x28, 0x150);
        press(0x23, 0x14f);
        if !chord(0x10, 0x24, 0x147) { return false; }
        // Undo must reselect the addressee. Redo must leave the caret after 2.
        press(0x31, 0x02);
        if !ctrl(0x5a, 0x2c) { return false; }
        press(0x32, 0x03);
        if !ctrl(0x5a, 0x2c) || !ctrl(0x59, 0x15) { return false; }
        press(0x33, 0x04);
        true
    } else if matches!(mode, "--roster-short" | "--roster-tall") {
        let short = mode == "--roster-short";
        let select = |columns| {
            ctrl(0x24, 0x147)
                && (0..3).all(|_| chord(0x10, 0x28, 0x150))
                && (1..columns).all(|_| chord(0x10, 0x27, 0x14d))
        };
        if !select(2) { return false; }
        // Add missing readings, update the stale one and sort the complete records.
        if short { click(974, 111); } else { click(1154, 158); }
        if short { click(890, 111); } else { click(1070, 158); }
        if !ctrl(0x5a, 0x2c) || !ctrl(0x59, 0x15) || !select(3) { return false; }
        click(357, 71);
        if short { click(416, 71); } else { click(357, 92); }
        click(273, 63);
        ctrl(0x5a, 0x2c) && ctrl(0x59, 0x15)
    } else if sort_mode(mode) {
        if !ctrl(0x24, 0x147) { return false; }
        press(0x27, 0x14d);
        press(0x28, 0x150);
        if mode == "--cleared-unique" {
            click(393, 49);
            press(0x42, 0x30);
            click(683, 60);
        } else {
            click(273, 63);
        }
        ctrl(0x5a, 0x2c) && ctrl(0x59, 0x15)
    } else if mode == "--stamp" {
        // The source can reopen with the last edited cell active.
        if !ctrl(0x24, 0x147) { return false; }
        for _ in 0..13 { press(0x28, 0x150); }
        for _ in 0..2 { press(0x27, 0x14d); }
        press(0x38, 9);
        press(13, 28);
        ctrl(0x5a, 0x2c) && ctrl(0x59, 0x15)
    } else if merged_mode(mode) {
        // Select both groups of merged fields in the estimate header A3:F7.
        let home = ctrl(0x24, 0x147);
        for _ in 0..2 { press(0x28, 0x150); }
        let selected = home && chord(0x10, 0x27, 0x14d)
            && (0..4).all(|_| chord(0x10, 0x28, 0x150));
        let typed = selected && if mode == "--merged-formula" {
            // '=' needs Shift on a Japanese keyboard and is unshifted on US layouts.
            let layout = GetKeyboardLayout(tid);
            "=a13*2".encode_utf16().all(|ch| {
                let mapping = VkKeyScanExW(ch, layout);
                let key = (mapping & 0xff) as usize;
                let scan = MapVirtualKeyExW(key as u32, 0, layout) as isize;
                if mapping < 0 || scan == 0 { return false; }
                match mapping >> 8 {
                    0 => { press(key, scan); true }
                    1 => {
                        // Printable keys must pass through the message queue for
                        // TranslateMessage. Keep Shift local to the private pair.
                        if AttachThreadInput(GetCurrentThreadId(), tid, 1) == 0 {
                            return false;
                        }
                        let mut keys = [0u8; 256];
                        keys[0x10] = 128;
                        keys[0xa0] = 128;
                        let ready = SetKeyboardState(keys.as_ptr()) != 0;
                        if ready { press(key, scan); }
                        let cleared = SetKeyboardState([0; 256].as_ptr()) != 0;
                        AttachThreadInput(GetCurrentThreadId(), tid, 0) != 0 && ready && cleared
                    }
                    _ => false,
                }
            })
        } else {
            press(0x37, 8);
            true
        };
        typed && ctrl(13, 28)
    } else if matches!(mode, "--spill-four" | "--spill-two" | "--spill-price") {
        // The second run reopens the first save, which may have moved to A2.
        let home = ctrl(0x24, 0x147);
        if mode == "--spill-price" {
            // Raise B5 from 100 to 600, replacing a top-two data point.
            press(0x27, 0x14d);
            for _ in 0..4 { press(0x28, 0x150); }
            press(0x36, 7);
            press(0x30, 11);
            press(0x30, 11);
        } else {
            let digit = if mode == "--spill-four" { 4 } else { 2 };
            press(0x30 + digit, 1 + digit as isize);
        }
        press(13, 28);
        home
    } else if resize_mode(mode) {
        let (undo, redo) = match mode {
            "--resize-both" => (0, 0),
            "--resize-width" => (1, 0),
            "--resize-original" => (2, 0),
            "--resize-redo-width" => (2, 1),
            "--resize-redo-both" => (2, 2),
            _ => unreachable!(),
        };
        (0..undo).all(|_| ctrl(0x5a, 0x2c)) && (0..redo).all(|_| ctrl(0x59, 0x15))
    } else if target.private && mode == "--paste-formats" {
        let copied = (0..3).all(|_| chord(0x10, 0x27, 0x14d))
            && ctrl(0x43, 0x2e);
        delay(450);
        copied && [(2, 1), (4, 3)].into_iter().all(|(row, option)| {
            if !ctrl(0x24, 0x147) {
                return false;
            }
            for _ in 0..row {
                press(0x28, 0x150);
            }
            if !modified_key(0x11, 0x56, 0x2f, false, true) {
                return false;
            }
            for _ in 0..option {
                press(0x28, 0x150);
            }
            press(13, 28);
            delay(450);
            true
        })
    } else if target.private {
        let rows = mode.starts_with("--heights");
        let (arrow, scan) = if rows { (0x28, 0x150) } else { (0x27, 0x14d) };
        let layout = matches!(mode, "--layout" | "--layout-undo");
        // Make A1 bold and select A1:B2 for the combined paste.
        let selected = (!layout || ctrl(0x42, 0x30)) && chord(0x10, arrow, scan)
            && (!layout || chord(0x10, 0x28, 0x150));
        let copied = selected && ctrl(0x43, 0x2e);
        delay(450);
        let opened = if mode.ends_with("-heading") {
            let (x, y) = if rows { (28, 294) } else { (310, 201) };
            let at = ((y * dpi / 96) << 16) | (x * dpi / 96);
            post(0x200, 0, at);
            post(0x204, 2, at);
            post(0x205, 0, at);
            delay(600);
            press(0x23, 0x14f);
            true
        } else {
            let home = ctrl(0x24, 0x147);
            press(arrow, scan);
            press(arrow, scan);
            if layout {
                press(0x28, 0x150);
                press(0x28, 0x150);
            }
            let menu = chord(0x10, 0x79, 0x44);
            let slot = if layout { 14 } else if rows { 13 } else { 12 };
            for _ in 0..slot { press(0x28, 0x150); }
            home && menu
        };
        press(13, 28);
        copied && opened && (!layout || (ctrl(0x5a, 0x2c)
            && (mode == "--layout-undo" || ctrl(0x59, 0x15))))
    } else if mode == "--hide-dimensions" {
        chord(0x10, 0x28, 0x150) && chord(0x10, 0x27, 0x14d)
            && ctrl(0x39, 0x0a) && ctrl(0x30, 0x0b)
    } else if mode == "--format-percent" {
        modified_key(0x11, 0x35, 0x06, true, false)
    } else if mode == "--style-date" {
        ctrl(0x42, 0x30)
    } else if mode == "--freeze-dynamic" {
        // Recalculate both OFFSET titles after the screen splits are gone.
        let home = ctrl(0x24, 0x147);
        delay(350);
        press(0x32, 3);
        press(13, 28);
        home
    } else if freeze || wildcard || preview || bubble || mode == "--estimate" {
        true
    } else if mode == "--line-break" {
        let inserted = chord(0x10, 0x25, 0x14b) && chord(0x12, 13, 28);
        press(13, 28);
        inserted
    } else if matches!(mode, "--sales-filter-clear" | "--sales-filter-fill") {
        let selected = chord(0x10, 0x28, 0x150);
        if mode == "--sales-filter-fill" {
            selected && ctrl(0x44, 0x20)
        } else {
            press(0x2e, 0x153);
            press(0x2e, 0x153);
            selected
        }
    } else if matches!(mode, "--save-sheet" | "--save-table" | "--save-blank") {
        let opened = chord(0x12, 0x28, 0x150);
        if mode == "--save-blank" {
            // Home selects multi-select. The first value is blank.
            press(0x24, 0x147);
            press(0x28, 0x150);
        } else {
            // 東京 sorts last, except when the table has the 販売実績 totals label.
            press(0x23, 0x14f);
            if mode == "--save-table" {
                press(0x26, 0x148);
            }
        }
        press(13, 28);
        delay(500);
        opened && modified_key(0x11, 0x4c, 0x26, true, false)
    } else if mode == "--sales-filter-key" {
        let opened = chord(0x12, 0x28, 0x150);
        // Home, Down, Enter chooses Tiếng Việt. Edit its quantity in B4.
        for (key, scan) in [(0x24, 0x147), (0x28, 0x150), (13, 28), (0x27, 0x14d), (0x37, 8), (13, 28)] {
            press(key, scan);
        }
        opened
    } else if mode == "--sales-subtotal" {
        chord(0x12, 0xbb, 0x0d)
    } else if mode == "--protected" {
        // Enter is queued, but the modifier chords are sent synchronously.
        // Allow the editor to commit and restore grid focus before Ctrl+Home.
        delay(1000);
        ctrl(0x24, 0x147) && chord(0x10, 0x27, 0x14d) && ctrl(0x42, 0x30)
    } else if matches!(mode, "--sales-handle" | "--sales-filter" | "--sales-filter-click" | "--sales-filter-header" | "--table-append") {
        true
    } else if mode == "--sales-right" {
        ctrl(0x52, 0x13)
    } else {
        let ready = if mode == "--sales-clear" {
            // Delete, delete again on the empty cell, undo and redo.
            press(0x2e, 0x153);
            press(0x2e, 0x153);
            ctrl(0x5a, 0x2c) && ctrl(0x59, 0x15)
        } else {
            ctrl(0x44, 0x20)
        };
        if ready && matches!(mode, "--sales-chain" | "--sales-clear") {
            // Ctrl+R is synchronous. Do not let it overtake a queued arrow.
            let moved = (0..3).all(|_| {
                let down = SendMessageTimeoutW(w, 0x100, 0x27, 0x014d0001, 2, 1500, null_mut());
                let up = SendMessageTimeoutW(w, 0x101, 0x27, 0xc14d0001, 2, 1500, null_mut());
                delay(450);
                down != 0 && up != 0
            });
            moved && ctrl(0x52, 0x13)
        } else {
            ready
        }
    };
    // Wait for the edit to reach the window title before requesting Save.
    let dirty = filled && (0..30).any(|_| {
        if title(w).contains('*') {
            return true;
        }
        delay(100);
        false
    });
    if !dirty {
        eprintln!("{mode}: edit not confirmed before save, title={}", title(w));
    }
    // Allow the Enter commit and its focus change to settle before Ctrl+S.
    if dirty {
        delay(450);
    }
    let ok = dirty && ctrl(0x53, 0x1f);
    if dirty && !ok {
        eprintln!("{mode}: Ctrl+S input failed: {}", io::Error::last_os_error());
    }
    SetThreadDesktop(original);
    if !ok {
        return false;
    }
    for _ in 0..50 {
        let current = title(w);
        if current.contains("Wxele") && !current.contains('*') {
            println!("after save: {current}");
            post(0x10, 0, 0);
            return true;
        }
        delay(100);
    }
    eprintln!("{mode}: save not confirmed, title={}", title(w));
    false
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().collect();
    let editing = match &args[1..] {
        [_, _, _] => false,
        [_, _, _, flag] if flag == "--estimate" || private_mode(flag) => true,
        [_, _, _, flag] if matches!(flag.as_str(),
            "--freeze-short" | "--freeze-hold" | "--fill-hold" | "--freeze-dynamic" | "--freeze-print" | "--sheet-freeze" | "--sheet-wildcard" | "--sales-mouse-buttons" | "--sales-mouse-compact" | "--sales-handle-compact" | "--sales-reverse-compact"
        ) => true,
        [_, _, _, flag] if matches!(flag.as_str(), "--hide-dimensions" | "--style-date" | "--format-percent" | "--bubble-zero" | "--bubble-na" | "--preview-match" | "--preview-exclude" | "--preview-address" | "--preview-current" | "--preview-all" | "--preview-even" | "--preview-clear" | "--preview-menu-even" | "--preview-menu-both" | "--preview-menu-from" | "--preview-menu-through" | "--preview-menu-omit" | "--line-break" | "--sales-filter-fill" | "--sales-filter-clear" | "--sales-filter-key" | "--save-sheet" | "--save-table" | "--save-blank" | "--sales-subtotal" | "--sales" | "--sales-right" | "--sales-chain" | "--sales-clear" | "--sales-mouse" | "--sales-handle" | "--sales-reverse" | "--sales-filter" | "--sales-filter-click" | "--sales-filter-header" | "--table-append" | "--protected") => true,
        _ => {
            return Err(io::Error::other(
                "Usage: check.exe bundle input new-output-directory [--breaks-short|--breaks-tall|--titles-short|--titles-tall|--chart-headers|--chart-plain|--chart-raw|--stamp|--roster-short|--roster-tall|--saved-filter|--cleared-unique|--merged-entry|--merged-formula|--spill-four|--spill-two|--spill-price|--resize-both|--resize-width|--resize-original|--resize-redo-width|--resize-redo-both|--paste-formats|--layout|--layout-undo|--widths|--heights|--widths-heading|--heights-heading|--fill-hold|--freeze-short|--freeze-hold|--freeze-dynamic|--freeze-print|--sheet-freeze|--sheet-wildcard|--grid-links|--word-styles|--word-history|--estimate|--hide-dimensions|--style-date|--format-percent|--bubble-zero|--bubble-na|--preview-match|--preview-exclude|--preview-address|--preview-current|--preview-all|--preview-even|--preview-clear|--preview-menu-even|--preview-menu-both|--preview-menu-from|--preview-menu-through|--preview-menu-omit|--line-break|--sales-filter-fill|--sales-filter-clear|--sales-filter-key|--save-sheet|--save-table|--save-blank|--sales-subtotal|--sales|--sales-right|--sales-chain|--sales-clear|--sales-mouse|--sales-handle|--sales-reverse|--sales-mouse-buttons|--sales-mouse-compact|--sales-handle-compact|--sales-reverse-compact|--sales-filter|--sales-filter-click|--sales-filter-header|--table-append|--protected]",
            ))
        }
    };
    let exe = PathBuf::from(&args[1]).join("wxele.exe").canonicalize()?;
    let input = PathBuf::from(&args[2]).canonicalize()?;
    let out = PathBuf::from(&args[3]);
    std::fs::create_dir(&out)?;
    let out = env::current_dir()?.join(out);
    env::set_var("LOCALAPPDATA", &out);
    env::set_var("APPDATA", &out);
    env::set_var("ICED_BACKEND", "tiny-skia");
    let image = out.join("view.png");
    let mut command = if editing {
        let copy = if matches!(args[4].as_str(), "--word-history" | "--word-styles") {
            let ext = input.extension().filter(|ext| *ext == "docx" || *ext == "doc")
                .ok_or_else(|| io::Error::other("Expected Word document"))?;
            out.join("notice").with_extension(ext)
        } else if validation_mode(&args[4]) || print_breaks(&args[4]) || matches!(args[4].as_str(), "--estimate" | "--stamp" | "--form-author") || merged_mode(&args[4]) {
            let ext = input.extension().filter(|ext| *ext == "xlsx" || *ext == "xls")
                .ok_or_else(|| io::Error::other("Expected an XLS or XLSX estimate"))?;
            out.join("estimate").with_extension(ext)
        } else {
            out.join("sales.xlsx")
        };
        std::fs::copy(input, &copy)?;
        let tab = match args[4].as_str() {
            mode if print_breaks(mode) => r#" --ribbon "ページ レイアウト""#,
            mode if chart_columns(mode) => " --ribbon 挿入",
            "--form-entry" | "--form-author" => " --ribbon 表示",
            "--word-styles" => " --ribbon 段落の書式",
            "--sheet-wildcard" => " --ribbon 検索と置換",
            mode if validation_mode(mode) || sort_mode(mode) || mode == "--sales-filter-header" => " --ribbon データ",
            "--preview-match" | "--preview-exclude" | "--preview-address" | "--preview-current" | "--preview-all" | "--preview-even" | "--preview-clear" | "--preview-menu-even" | "--preview-menu-both" | "--preview-menu-from" | "--preview-menu-through" | "--preview-menu-omit" => " --preview",
            _ => "",
        };
        wide(&format!(
            r#""{}" --portable-fonts --open "{}"{tab}"#,
            exe.display(),
            copy.display()
        ))
    } else {
        wide(&format!(
            r#""{}" --portable-fonts --open "{}" --capture "{}""#,
            exe.display(),
            input.display(),
            image.display()
        ))
    };
    let app = wide(exe.to_str().unwrap());
    let id = format!(
        "WxeleTest-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    unsafe {
        assert_ne!(SetProcessDpiAwarenessContext(-4), 0);
        let private = editing && private_mode(&args[4]);
        let _station = if private { Some(PrivateStation::create(&id)?) } else { None };
        let desktop = wide(&id);
        let mut name = if private { wide(&format!(r"{id}\{id}")) } else { desktop.clone() };
        let desk = CreateDesktopW(desktop.as_ptr(), null_mut(), null_mut(), 0, 0x01ff, null_mut());
        if desk.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut info: Startup = mem::zeroed();
        info.size = mem::size_of::<Startup>() as u32;
        info.desktop = name.as_mut_ptr();
        let mut child: Process = mem::zeroed();
        if CreateProcessW(
            app.as_ptr(),
            command.as_mut_ptr(),
            null_mut(),
            null_mut(),
            0,
            0x08000000,
            null_mut(),
            null_mut(),
            &info,
            &mut child,
        ) == 0
        {
            let error = io::Error::last_os_error();
            CloseDesktop(desk);
            return Err(error);
        }
        CloseHandle(child.thread);
        let ok = if private {
            let handle = desk as usize;
            let pid = child.pid;
            let mode = args[4].clone();
            std::thread::spawn(move || edit(handle as Handle, pid, &mode)).join().unwrap_or(false)
        } else {
            !editing || edit(desk, child.pid, &args[4])
        };
        let result = WaitForSingleObject(child.process, if ok { 30000 } else { 0 });
        if result != 0 {
            TerminateProcess(child.process, 1);
            WaitForSingleObject(child.process, 5000);
        }
        let mut code = 1;
        GetExitCodeProcess(child.process, &mut code);
        CloseHandle(child.process);
        CloseDesktop(desk);
        assert_eq!((result, code), (0, 0));
    }
    if !editing {
        println!("{} bytes: {}", image.metadata()?.len(), image.display());
    }
    Ok(())
}
