//! Spreadsheet header/footer codes. Document processing stays in Rust;
//! only reading the local wall clock uses the operating system.
use crate::{
    Result,
    formats::{Element, Package, colors::WorkbookColors},
    model::*,
};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub text: String,
    pub style: Style,
    pub script: i8,
    pub shadow: bool,
    pub outline: bool,
}
#[derive(Clone, Debug)]
pub(crate) struct InlineImage {
    pub width: f32,
    pub height: f32,
    pub rotation: f32,
    pub effect_padding: [f32; 4],
    pub image: std::sync::Arc<crate::pictures::RasterImage>,
}
impl InlineImage {
    pub(crate) fn bounds(&self) -> [f32; 2] {
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        let (sin, cos) = (sin.abs(), cos.abs());
        [
            self.width * cos + self.height * sin,
            self.width * sin + self.height * cos,
        ]
    }
}
#[derive(Clone, Copy)]
pub(crate) struct AnchorLocation {
    pub x: f32,
    pub line_top: f32,
    pub line_height: f32,
}
pub struct Fields<'a> {
    pub page: i64,
    pub total: usize,
    pub sheet: &'a str,
    pub file: &'a str,
    pub directory: &'a str,
    pub date: &'a str,
    pub time: &'a str,
}
pub struct Theme {
    colors: WorkbookColors,
    major: ThemeFont,
    minor: ThemeFont,
}

struct ThemeFont {
    latin: String,
    east_asian: [Option<String>; 4],
    vietnamese: Option<String>,
}
impl Theme {
    pub fn new(package: Option<&Package>) -> Self {
        let empty = Package::default();
        let p = package.unwrap_or(&empty);
        let colors = WorkbookColors::read(p, None);
        let root = p.get(&crate::formats::colors::theme_part(p)).ok();
        let fonts = root
            .as_ref()
            .and_then(|r| r.child("themeElements"))
            .and_then(|e| e.child("fontScheme"));
        let font = |latin, east_asian| {
            let resolve = |name, script| {
                crate::formats::pptx::drawing_theme_font(fonts, name, script).map(str::to_owned)
            };
            ThemeFont {
                latin: resolve(latin, None).unwrap_or_else(|| "sans-serif".into()),
                east_asian: crate::formats::pptx::EAST_ASIAN_SCRIPTS
                    .map(|script| resolve(east_asian, Some(script))),
                vietnamese: resolve(latin, Some("Viet")),
            }
        };
        Self {
            colors,
            major: font("+mj-lt", "+mj-ea"),
            minor: font("+mn-lt", "+mn-ea"),
        }
    }
    fn color_prefix(&self, text: &str) -> Option<([u8; 3], usize)> {
        if let [a, b, sign @ (b'+' | b'-'), x, y, rest @ ..] = text.as_bytes()
            && [a, b, x, y].into_iter().all(u8::is_ascii_digit)
        {
            // SpreadsheetML describes two tint digits. Excel's formatting
            // documentation also uses three, including 100 for a full tint.
            let len = if rest.first().is_some_and(u8::is_ascii_digit) {
                6
            } else {
                5
            };
            let code = &text[..len];
            let index = code[..2].parse::<u8>().ok()?.min(11);
            let mut tint = code[3..].parse::<f64>().ok()?.min(100.) / 100.;
            if *sign == b'-' {
                tint = -tint;
            }
            return Some((
                self.colors.resolve(
                    &Element::new("color")
                        .with("theme", &index.to_string())
                        .with("tint", &tint.to_string()),
                    [0; 3],
                ),
                len,
            ));
        }
        let code = text
            .get(..6)
            .filter(|code| code.as_bytes().iter().all(u8::is_ascii_hexdigit))?;
        crate::formats::colors::rgb(code).map(|color| (color, 6))
    }
}
pub fn local_date_time() -> Result<(String, String)> {
    #[cfg(target_os = "macos")]
    if let Some(formatted) = macos_date_time() {
        return Ok(formatted);
    }
    #[cfg(windows)]
    let time = {
        let mut time = windows_sys::Win32::Foundation::SYSTEMTIME::default();
        // SAFETY: SYSTEMTIME is writable for the duration of this synchronous OS call.
        unsafe {
            windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut time);
        }
        if let Some(formatted) = windows_date_time(&time) {
            return Ok(formatted);
        }
        time
    };
    #[cfg(windows)]
    let (year, month, day, hour, minute) = (
        time.wYear as i32,
        time.wMonth as u32,
        time.wDay as u32,
        time.wHour as u32,
        time.wMinute as u32,
    );
    #[cfg(unix)]
    let (year, month, day, hour, minute) = {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs();
        let seconds: libc::time_t = seconds.try_into().map_err(|_| "現在時刻がOSの範囲外です")?;
        let mut time = std::mem::MaybeUninit::<libc::tm>::uninit();
        // SAFETY: Both pointers reference valid, distinct objects. localtime_r initializes
        // the complete platform-defined tm on success and does not use a shared tm buffer.
        if unsafe { libc::localtime_r(&seconds, time.as_mut_ptr()) }.is_null() {
            return Err("ローカル時刻を取得できません".into());
        }
        // SAFETY: The non-null localtime_r result above initialized this tm.
        let time = unsafe { time.assume_init() };
        #[cfg(target_os = "linux")]
        if let Some(formatted) = unix_date_time(&time, c"") {
            return Ok(formatted);
        }
        (
            time.tm_year + 1900,
            (time.tm_mon + 1) as u32,
            time.tm_mday as u32,
            time.tm_hour as u32,
            time.tm_min as u32,
        )
    };
    if chrono::NaiveDate::from_ymd_opt(year, month, day).is_none() || hour > 23 || minute > 59 {
        return Err("OSのローカル時刻が不正です".into());
    }
    Ok((
        format!("{year:04}-{month:02}-{day:02}"),
        format!("{hour:02}:{minute:02}"),
    ))
}

#[cfg(target_os = "macos")]
fn macos_date_time() -> Option<(String, String)> {
    use objc2_foundation::{NSDate, NSDateFormatter, NSDateFormatterStyle as Style};

    objc2::rc::autoreleasepool(|_| {
        let now = NSDate::date();
        let format = |date, time| {
            NSDateFormatter::localizedStringFromDate_dateStyle_timeStyle(&now, date, time)
                .to_string()
        };
        let date = format(Style::ShortStyle, Style::NoStyle);
        let time = format(Style::NoStyle, Style::ShortStyle);
        (!date.is_empty() && !time.is_empty()).then_some((date, time))
    })
}

#[cfg(target_os = "linux")]
fn unix_date_time(time: &libc::tm, name: &std::ffi::CStr) -> Option<(String, String)> {
    // SAFETY: The name is NUL-terminated. A null base requests a fresh
    // locale object, leaving the process and thread locales unchanged.
    let locale =
        unsafe { libc::newlocale(libc::LC_TIME_MASK, name.as_ptr(), std::ptr::null_mut()) };
    if locale.is_null() {
        return None;
    }
    let format = |pattern: &std::ffi::CStr| {
        let mut buffer = [0u8; 256];
        // SAFETY: locale is live, time is initialized, and buffer is
        // writable for the supplied length.
        let written = unsafe {
            libc::strftime_l(
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                pattern.as_ptr(),
                time,
                locale,
            )
        };
        if written == 0 || written >= buffer.len() {
            return None;
        }
        std::str::from_utf8(&buffer[..written])
            .ok()
            .map(str::to_owned)
    };
    let date = format(c"%x");
    let locale_pattern = |item| {
        // SAFETY: Locale data remains live until freelocale below.
        let pattern = unsafe { libc::nl_langinfo_l(item, locale) };
        if pattern.is_null() {
            return None;
        }
        unsafe { std::ffi::CStr::from_ptr(pattern) }.to_str().ok()
    };
    let clock = locale_pattern(libc::T_FMT)
        .map(|pattern| {
            if pattern == "%r" {
                locale_pattern(libc::T_FMT_AMPM)
                    .filter(|pattern| !pattern.is_empty())
                    .unwrap_or("%I:%M:%S %p")
            } else {
                pattern
            }
        })
        .map(short_time_pattern)
        .and_then(|pattern| std::ffi::CString::new(pattern).ok())
        .and_then(|pattern| format(&pattern))
        .or_else(|| format(c"%X"));
    // SAFETY: This function exclusively owns the valid locale handle.
    unsafe { libc::freelocale(locale) };
    date.zip(clock)
}

#[cfg(target_os = "linux")]
fn short_time_pattern(pattern: &str) -> String {
    const SECONDS: &[&str] = &[":%S", ":%OS", ".%S", ".%OS", "%S秒", " %S초"];
    let mut output = String::with_capacity(pattern.len());
    let mut rest = pattern;
    while !rest.is_empty() {
        if let Some(tail) = rest.strip_prefix("%%") {
            output.push_str("%%");
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix("%T") {
            output.push_str("%H:%M");
            rest = tail;
        } else if let Some(tail) = SECONDS.iter().find_map(|suffix| rest.strip_prefix(suffix)) {
            rest = tail;
        } else {
            let ch = rest.chars().next().unwrap();
            output.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    output
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn unix_print_time_uses_the_selected_locale_and_handles_missing_locale() {
    // SAFETY: libc::tm is a C record of integers and a nullable pointer.
    let mut time: libc::tm = unsafe { std::mem::zeroed() };
    time.tm_year = 126;
    time.tm_mon = 10;
    time.tm_mday = 10;
    time.tm_hour = 18;
    time.tm_min = 37;
    let (date, first) = unix_date_time(&time, c"C").unwrap();
    assert_eq!(date, "11/10/26");
    time.tm_sec = 49;
    let (date_after, second) = unix_date_time(&time, c"C").unwrap();
    assert_eq!(date_after, date);
    assert_eq!(first, "18:37");
    assert_eq!(second, first);
    assert_eq!(short_time_pattern("%H時%M分%S秒"), "%H時%M分");
    assert_eq!(short_time_pattern("%H시 %M분 %S초"), "%H시 %M분");
    assert_eq!(short_time_pattern("%p %I:%M:%S"), "%p %I:%M");
    assert_eq!(short_time_pattern("%%T %%S %T"), "%%T %%S %H:%M");
    assert!(unix_date_time(&time, c"wxele_invalid_locale").is_none());
}

#[cfg(windows)]
fn windows_date_time(
    time: &windows_sys::Win32::Foundation::SYSTEMTIME,
) -> Option<(String, String)> {
    use std::ptr::null;
    use windows_sys::Win32::Globalization::{
        DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS,
    };
    fn format(call: impl Fn(*mut u16, i32) -> i32) -> Option<String> {
        let required = call(std::ptr::null_mut(), 0);
        if required <= 1 {
            return None;
        }
        let mut buffer = vec![0; required as usize];
        let written = call(buffer.as_mut_ptr(), required);
        if written <= 1 || written > required || buffer[written as usize - 1] != 0 {
            return None;
        }
        String::from_utf16(&buffer[..written as usize - 1]).ok()
    }
    // SAFETY: Each call reads the same valid SYSTEMTIME snapshot. The buffer
    // is either null with length zero or writable for its supplied length.
    let date = format(|buffer, length| unsafe {
        GetDateFormatEx(null(), DATE_SHORTDATE, time, null(), buffer, length, null())
    })?;
    let clock = format(|buffer, length| unsafe {
        GetTimeFormatEx(null(), TIME_NOSECONDS, time, null(), buffer, length)
    })?;
    Some((date, clock))
}

#[cfg(all(test, windows))]
#[test]
fn windows_short_print_time_ignores_seconds() {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    let mut time = SYSTEMTIME {
        wYear: 2026,
        wMonth: 11,
        wDay: 10,
        wHour: 18,
        wMinute: 37,
        ..Default::default()
    };
    let first = windows_date_time(&time).unwrap();
    time.wSecond = 49;
    assert_eq!(windows_date_time(&time).unwrap(), first);
    time.wMinute += 1;
    let second = windows_date_time(&time).unwrap();
    assert_eq!(first.0, second.0);
    assert_ne!(first.1, second.1);
}
fn base_style() -> Style {
    Style {
        size: 9.,
        wrap: false,
        ..Default::default()
    }
}
fn append(
    runs: &mut Vec<Run>,
    text: &str,
    style: &Style,
    script: i8,
    [shadow, outline]: [bool; 2],
) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = runs.last_mut()
        && last.style == *style
        && last.script == script
        && last.shadow == shadow
        && last.outline == outline
        && last.text != "\u{fffc}"
    {
        last.text.push_str(text);
    } else {
        runs.push(Run {
            text: text.into(),
            style: style.clone(),
            script,
            shadow,
            outline,
        });
    }
}

fn append_with_theme(
    runs: &mut Vec<Run>,
    run: &Run,
    theme_font: Option<&ThemeFont>,
    section_language: Option<&'static str>,
) {
    use crate::formats::pptx::{EAST_ASIAN_SCRIPTS, east_asian_script, infer_east_asian_script};
    let Run {
        text,
        style,
        script,
        shadow,
        outline,
    } = run;
    let effects = [*shadow, *outline];
    let Some(theme_font) = theme_font else {
        append(runs, text, style, *script, effects);
        return;
    };
    let language = infer_east_asian_script(text).or(section_language);
    let mut start = 0;
    let mut current = style.font.as_str();
    let mut piece = style.clone();
    for (word_start, word) in text.split_word_bound_indices() {
        let vietnamese = theme_font
            .vietnamese
            .as_deref()
            .filter(|&font| font != style.font && word.graphemes(true).any(vietnamese_cluster));
        for (offset, cluster) in word.grapheme_indices(true) {
            let at = word_start + offset;
            let font = east_asian_script(cluster, language)
                .and_then(|script| EAST_ASIAN_SCRIPTS.iter().position(|&name| name == script))
                .and_then(|index| theme_font.east_asian[index].as_deref())
                .or(vietnamese)
                .unwrap_or(&style.font);
            if font != current {
                piece.font = current.into();
                append(runs, &text[start..at], &piece, *script, effects);
                start = at;
                current = font;
            }
        }
    }
    piece.font = current.into();
    append(runs, &text[start..], &piece, *script, effects);
}

fn vietnamese_cluster(cluster: &str) -> bool {
    let mut decomposed = cluster.nfd();
    let Some(base) = decomposed.next() else {
        return false;
    };
    if matches!(base, 'đ' | 'Đ') {
        return true;
    }
    if !matches!(base.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u' | 'y') {
        return false;
    }
    let mut circumflex = false;
    let mut tone = false;
    for mark in decomposed {
        match mark {
            '\u{0306}' if base.eq_ignore_ascii_case(&'a') => return true,
            '\u{031b}' if matches!(base.to_ascii_lowercase(), 'o' | 'u') => return true,
            '\u{0309}' | '\u{0323}' => return true,
            '\u{0302}' => circumflex = true,
            '\u{0300}' | '\u{0301}' | '\u{0303}' => tone = true,
            _ => {}
        }
    }
    circumflex && tone
}
pub fn parse(value: &str, fields: &Fields<'_>, theme: &Theme) -> Result<[Vec<Run>; 3]> {
    parse_with_images(value, fields, theme, None, &mut Default::default(), false)
}

pub(crate) fn has_picture_at(value: &str, position: usize) -> bool {
    picture_codes(value, position).next().is_some()
}

pub(crate) fn remove_pictures_at(value: &mut String, position: usize) -> bool {
    let ranges = picture_codes(value, position).collect::<Vec<_>>();
    let changed = !ranges.is_empty();
    for range in ranges.into_iter().rev() {
        value.replace_range(range, "");
    }
    changed
}

// Return the code and byte count including the closing bracket. Both the
// renderer and the image editor must recognize the same field boundaries.
fn named_field(tail: &str) -> Option<(&'static str, usize)> {
    let end = tail.bytes().take(48).position(|b| b == b']')?;
    let code = match tail[..end].to_ascii_lowercase().as_str() {
        "page" | "ページ番号" | "ページ" => "&P",
        "pages" | "総ページ数" | "ページ数" => "&N",
        "sheet" | "tab" | "シート名" => "&A",
        "file" | "ファイル名" => "&F",
        "path" | "パス" | "ファイルのパス" => "&Z",
        "date" | "日付" => "&D",
        "time" | "時刻" => "&T",
        "picture" | "図" | "画像" => "&G",
        _ => return None,
    };
    Some((code, end + 1))
}

fn picture_codes(value: &str, position: usize) -> impl Iterator<Item = std::ops::Range<usize>> {
    let mut chars = value.char_indices();
    let mut align = 1;
    std::iter::from_fn(move || {
        while let Some((start, ch)) = chars.next() {
            if ch != '&' {
                continue;
            }
            match chars.next().map(|(_, ch)| ch.to_ascii_uppercase()) {
                Some('L') => align = 0,
                Some('C') => align = 1,
                Some('R') => align = 2,
                Some('G') if align == position => return Some(start..start + 2),
                Some('[') => {
                    if let Some((code, len)) = named_field(chars.as_str()) {
                        chars.by_ref().find(|&(_, c)| c == ']');
                        if code == "&G" && align == position {
                            return Some(start..start + 2 + len);
                        }
                    }
                }
                Some('"') => {
                    let mut font = chars.clone();
                    if font.any(|(_, ch)| ch == '"') {
                        chars = font;
                    }
                }
                _ => {}
            }
        }
        None
    })
}

#[test]
fn named_picture_slots_preserve_literals_and_other_sections() {
    let mut text = r#"&L&[図]&C&&[Picture]&"A&[図],Bold"&R&[pIcTuRe]&L&[画像]&[Page]"#.to_owned();
    assert!(has_picture_at(&text, 0));
    assert!(!has_picture_at(&text, 1));
    assert!(has_picture_at(&text, 2));
    assert_eq!(field_codes(&text), r#"&L&G&C&&[Picture]&"A&[図],Bold"&R&G&L&G&P"#);
    assert!(remove_pictures_at(&mut text, 0));
    assert_eq!(text, r#"&L&C&&[Picture]&"A&[図],Bold"&R&[pIcTuRe]&L&[Page]"#);
    assert!(!remove_pictures_at(&mut text, 0));
    assert!(remove_pictures_at(&mut text, 2));
    assert_eq!(field_codes(r#"&"未閉鎖&[図]&[ファイルのパス]"#), r#"&"未閉鎖&G&Z"#);
}

#[test]
fn picture_codes_follow_header_parsing_after_an_unclosed_font() {
    let mut header = String::from("&L&\"フォント&G&R&&G&G");
    assert!(has_picture_at(&header, 0));
    assert!(has_picture_at(&header, 2));
    assert!(remove_pictures_at(&mut header, 2));
    assert_eq!(header, "&L&\"フォント&G&R&&G");
    assert!(!has_picture_at(&header, 2));
    assert!(!has_picture_at("&L&\"A&G,Bold\"タイトル", 0));
}

/// Accept named fields pasted from a page setup editor. Skip escaped ampersands
/// and quoted font names. Bound the lookahead even for incomplete fields.
pub(crate) fn field_codes(value: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    if !value.contains("&[") {
        return Cow::Borrowed(value);
    }
    let mut out = String::with_capacity(value.len());
    let mut chars = value.char_indices();
    let mut copied = 0;
    while let Some((start, ch)) = chars.next() {
        if ch != '&' {
            continue;
        }
        match chars.next() {
            Some((_, '"')) => {
                let mut font = chars.clone();
                if font.any(|(_, ch)| ch == '"') {
                    chars = font;
                }
            }
            Some((_, '[')) => {
                let Some((code, len)) = named_field(chars.as_str()) else {
                    continue;
                };
                out.push_str(&value[copied..start]);
                out.push_str(code);
                copied = start + 2 + len;
                chars.by_ref().find(|&(_, c)| c == ']');
            }
            _ => {}
        }
    }
    if copied == 0 {
        return Cow::Borrowed(value);
    }
    out.push_str(&value[copied..]);
    Cow::Owned(out)
}

pub(crate) fn parse_with_images(
    value: &str,
    fields: &Fields<'_>,
    theme: &Theme,
    images: Option<&[Option<InlineImage>]>,
    inline: &mut [std::collections::BTreeMap<usize, InlineImage>; 3],
    omit_graphics: bool,
) -> Result<[Vec<Run>; 3]> {
    if value.len() > 65536 {
        return Err("ヘッダー/フッターが64KiBを超えます".into());
    }
    let expanded = field_codes(value);
    let value = expanded.as_ref();
    let mut sections: [Vec<(Run, Option<&ThemeFont>)>; 3] = Default::default();
    let mut styles = [base_style(), base_style(), base_style()];
    let mut theme_fonts = [None; 3];
    let mut scripts = [0i8; 3];
    let mut shadows = [false; 3];
    let mut outlines = [false; 3];
    let mut align = 1;
    let mut i = 0;
    let is_field = |tail: &str| {
        tail.chars()
            .next()
            .is_some_and(|ch| ch.is_ascii() && !ch.is_ascii_whitespace() && !ch.is_ascii_control())
    };
    while i < value.len() {
        let start = i;
        let c = value[i..].chars().next().unwrap();
        i += c.len_utf8();
        if c != '&' || !is_field(&value[i..]) {
            i = value[i..]
                .match_indices('&')
                .find(|(offset, _)| is_field(&value[i + offset + 1..]))
                .map_or(value.len(), |(offset, _)| i + offset);
            sections[align].push((
                Run {
                    text: value[start..i].into(),
                    style: styles[align].clone(),
                    script: scripts[align],
                    shadow: shadows[align],
                    outline: outlines[align],
                },
                theme_fonts[align],
            ));
            continue;
        }
        let code = value[i..].chars().next().unwrap().to_ascii_uppercase();
        i += code.len_utf8();
        let style = &mut styles[align];
        let script = &mut scripts[align];
        let mut literal = None;
        match code {
            'L' => align = 0,
            'C' => align = 1,
            'R' => align = 2,
            'B' => style.bold = !style.bold,
            'I' => style.italic = !style.italic,
            'S' => style.strike = !style.strike,
            'H' => shadows[align] = !shadows[align],
            'O' => outlines[align] = !outlines[align],
            'U' => {
                style.underline = if style.underline == "single" {
                    "none"
                } else {
                    "single"
                }
                .into()
            }
            'E' => {
                style.underline = if style.underline == "double" {
                    "none"
                } else {
                    "double"
                }
                .into()
            }
            'X' | 'Y' => {
                let direction = if code == 'X' { 1 } else { -1 };
                if *script == 0 {
                    *script = direction;
                } else if *script == direction {
                    *script = 0;
                }
            }
            '[' => literal = Some("&[".into()),
            '&' => literal = Some("&".to_string()),
            'P' | 'N' => {
                let page_number = code == 'P';
                let number = if page_number {
                    i128::from(fields.page)
                } else {
                    fields.total as i128
                };
                let suffix = &value[i..];
                let offset_text = if page_number {
                    suffix.strip_prefix('&').unwrap_or(suffix)
                } else {
                    suffix
                };
                let (offset, consumed) = signed_page_offset(offset_text).unwrap_or((0, 0));
                if consumed != 0 {
                    i += suffix.len() - offset_text.len() + consumed;
                }
                literal = Some((number + offset).to_string());
            }
            'A' => literal = Some(fields.sheet.into()),
            'F' => literal = Some(fields.file.into()),
            'Z' => literal = Some(fields.directory.into()),
            'D' => literal = Some(fields.date.into()),
            'T' => literal = Some(fields.time.into()),
            'G' if omit_graphics => {}
            'G' => {
                if let Some(image) = images.and_then(|images| images[align].as_ref()) {
                    inline[align].insert(sections[align].len(), image.clone());
                    sections[align].push((
                        Run {
                            text: "\u{fffc}".into(),
                            style: style.clone(),
                            script: *script,
                            shadow: false,
                            outline: false,
                        },
                        None,
                    ));
                }
            }
            'K' => {
                if let Some((color, consumed)) = theme.color_prefix(&value[i..]) {
                    style.color = color;
                    i += consumed;
                } else {
                    literal = Some(value[start..i].into());
                }
            }
            '"' => {
                if let Some(end) = value[i..].find('"') {
                    let font = &value[i..i + end];
                    i += end + 1;
                    let (name, kind) = font
                        .split_once(',')
                        .map_or((font, None), |(a, b)| (a, Some(b)));
                    if name == "+" {
                        style.font.clone_from(&theme.major.latin);
                        theme_fonts[align] = Some(&theme.major);
                    } else if name == "-" && kind.is_none() {
                        style.font.clone_from(&theme.minor.latin);
                        theme_fonts[align] = Some(&theme.minor);
                    } else if !name.is_empty() && name != "-" {
                        style.font = name.into();
                        theme_fonts[align] = None;
                    }
                    if let Some(kind) = kind {
                        let lower: String =
                            kind.chars().flat_map(char::to_lowercase).nfc().collect();
                        style.bold = [
                            "bold",
                            "太字",
                            "粗体",
                            "粗體",
                            "굵게",
                            "đậm",
                            "gras",
                            "fett",
                            "negrita",
                            "negrito",
                            "grassetto",
                        ]
                        .iter()
                        .any(|name| lower.contains(name));
                        style.italic = [
                            "italic",
                            "斜体",
                            "斜體",
                            "기울임꼴",
                            "nghiêng",
                            "kursiv",
                            "cursiva",
                            "cursivo",
                            "corsivo",
                            "italique",
                            "itálica",
                            "itálico",
                        ]
                        .iter()
                        .any(|name| lower.contains(name));
                    }
                } else {
                    literal = Some(value[start..i].into());
                }
            }
            '0'..='9' => {
                while i - start < 4 && value.as_bytes().get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                }
                if let Ok(size) = value[start + 1..i].parse::<u16>()
                    && (1..=409).contains(&size)
                {
                    style.size = size as f32;
                } else {
                    literal = Some(value[start..i].into());
                }
            }
            _ => {}
        }
        if let Some(text) = literal {
            sections[align].push((
                Run {
                    text,
                    style: styles[align].clone(),
                    script: scripts[align],
                    shadow: shadows[align],
                    outline: outlines[align],
                },
                theme_fonts[align],
            ));
        }
    }
    Ok(std::array::from_fn(|align| {
        let section = std::mem::take(&mut sections[align]);
        let section_language = section
            .iter()
            .find_map(|(run, _)| crate::formats::pptx::infer_east_asian_script(&run.text));
        let images = std::mem::take(&mut inline[align]);
        let mut runs = Vec::new();
        for (index, (run, theme_font)) in section.into_iter().enumerate() {
            if let Some(image) = images.get(&index) {
                inline[align].insert(runs.len(), image.clone());
                runs.push(run);
            } else {
                append_with_theme(&mut runs, &run, theme_font, section_language);
            }
        }
        runs
    }))
}

fn signed_page_offset(text: &str) -> Option<(i128, usize)> {
    let sign = match text.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let digits = text.as_bytes()[1..]
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let end = 1 + digits;
    let magnitude = text[1..end].parse::<u64>().ok()?;
    Some((sign * i128::from(magnitude), end))
}

pub(crate) fn append_standalone_image(
    runs: &mut Vec<Run>,
    inline: &mut std::collections::BTreeMap<usize, InlineImage>,
    image: InlineImage,
) {
    if inline.is_empty() {
        inline.insert(runs.len(), image);
        runs.push(Run {
            text: "\u{fffc}".into(),
            style: base_style(),
            script: 0,
            shadow: false,
            outline: false,
        });
    }
}

/// Shape whole sections together so Unicode clusters, kerning and BiDi survive style runs.
pub fn render(
    engine: &mut crate::layout::TextEngine,
    runs: &[Run],
    width: f32,
    align: cosmic_text::Align,
) -> (Vec<crate::layout::Draw>, f32) {
    render_inline(engine, runs, width, align, &Default::default())
}

pub(crate) fn render_inline(
    engine: &mut crate::layout::TextEngine,
    runs: &[Run],
    width: f32,
    align: cosmic_text::Align,
    images: &std::collections::BTreeMap<usize, InlineImage>,
) -> (Vec<crate::layout::Draw>, f32) {
    let (draws, height, _, _) = render_with_wrap(
        engine,
        runs,
        width,
        align,
        LineLayout::Single,
        images,
        &mut std::collections::BTreeMap::new(),
    );
    (draws, height)
}
pub(crate) use crate::model::{TabAlignment, TabLeader, TabStop};

impl TabLeader {
    pub(crate) fn draw(
        self,
        glyph: &cosmic_text::LayoutGlyph,
        x: f32,
        baseline: f32,
        color: [u8; 3],
    ) -> Option<crate::layout::Draw> {
        if glyph.w <= 0. {
            return None;
        }
        // Scale the rule with the tab's font, without adding printable characters.
        let size = glyph.font_size;
        let thin = (size * 0.06).max(0.3);
        let (offset, width, dash) = match self {
            Self::Dot => (0., thin, vec![thin, size * 0.21]),
            Self::Hyphen => (-size * 0.29, thin, vec![size * 0.27, size * 0.15]),
            Self::Underscore => (size * 0.12, thin, vec![]),
            Self::Heavy => (size * 0.12, thin * 2., vec![]),
            Self::MiddleDot => (-size * 0.29, thin, vec![thin, size * 0.21]),
        };
        let [r, g, b] = color;
        let left = x + glyph.x;
        let y = baseline + offset;
        Some(crate::layout::Draw::Path {
            commands: vec![
                PathCommand::Move([left, y]),
                PathCommand::Line([left + glyph.w, y]),
            ],
            fill: None,
            stroke: Some(ShapeStroke {
                color: [r, g, b, 255],
                width,
                dash,
                style: Default::default(),
            }),
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TabStops<'a> {
    pub wrap: cosmic_text::Wrap,
    pub(crate) custom: &'a [TabStop],
    pub(crate) interval: f32,
    pub(crate) hanging: bool,
    pub(crate) relax_kinsoku: bool,
    pub(crate) break_latin_words: bool,
    pub(crate) word_decimal: bool,
}

pub(crate) struct WrappedLines<'a> {
    pub(crate) fit_text: bool,
    pub(crate) first_indent: f32,
    pub(crate) right_to_left: bool,
    pub(crate) spacing: Option<crate::model::ParagraphLineSpacing>,
    pub(crate) tabs: TabStops<'a>,
    pub(crate) minimum_height: f32,
    pub(crate) expand_soft_break: bool,
    pub(crate) blocked_rows: &'a [[f32; 2]],
}

pub(crate) fn shape_paragraph_line(
    line: &mut cosmic_text::BufferLine,
    fonts: &mut cosmic_text::FontSystem,
    reading_order: CellReadingOrder,
) -> cosmic_text::ShapeLine {
    use cosmic_text::{AttrsList, ShapeLine, Shaping};
    let Some(mark) = crate::layout::cell_direction_mark(reading_order)
        .filter(|&mark| !line.text().is_empty() && !line.text().starts_with(mark))
    else {
        return line.shape(fonts, 8).clone();
    };
    let prefix = mark.len_utf8();
    let mut text = String::with_capacity(prefix + line.text().len());
    text.push(mark);
    text.push_str(line.text());
    let original = line.attrs_list();
    let mut attributes = AttrsList::new(&original.defaults());
    for (range, style) in original.spans_iter() {
        attributes.add_span(range.start + prefix..range.end + prefix, &style.as_attrs());
    }
    let mut shaped = ShapeLine::new(fonts, &text, &attributes, Shaping::Advanced, 8);
    // Keep the resolved bidi levels and restore offsets into the original line.
    shaped.spans.retain_mut(|span| {
        span.words.retain_mut(|word| {
            word.glyphs.retain_mut(|glyph| {
                if glyph.end <= prefix {
                    return false;
                }
                glyph.start = glyph.start.saturating_sub(prefix);
                glyph.end -= prefix;
                true
            });
            !word.glyphs.is_empty()
        });
        span.decoration_spans.retain_mut(|(range, _)| {
            if range.end <= prefix {
                return false;
            }
            range.start = range.start.saturating_sub(prefix);
            range.end -= prefix;
            true
        });
        !span.words.is_empty()
    });
    shaped
}

pub(crate) struct TextLine {
    pub range: std::ops::Range<usize>,
    pub top: f32,
    pub bottom: f32,
}

pub(crate) fn render_wrapped(
    engine: &mut crate::layout::TextEngine,
    runs: &[Run],
    width: f32,
    align: cosmic_text::Align,
    lines: WrappedLines<'_>,
    images: &std::collections::BTreeMap<usize, InlineImage>,
    anchors: &mut std::collections::BTreeMap<usize, Option<AnchorLocation>>,
) -> (Vec<crate::layout::Draw>, f32, f32, Vec<TextLine>) {
    render_with_wrap(
        engine,
        runs,
        width,
        align,
        LineLayout::Wrap(lines),
        images,
        anchors,
    )
}
enum LineLayout<'a> {
    Single,
    Wrap(WrappedLines<'a>),
}

#[cfg(windows)]
fn regional_decimal_separator() -> Option<String> {
    use windows_sys::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SDECIMAL};

    // SAFETY: A null locale name selects the user default. The first call
    // queries the required length and the second supplies a writable buffer.
    unsafe {
        let length = GetLocaleInfoEx(std::ptr::null(), LOCALE_SDECIMAL, std::ptr::null_mut(), 0);
        if length <= 1 {
            return None;
        }
        let mut buffer = vec![0; length as usize];
        let written = GetLocaleInfoEx(
            std::ptr::null(),
            LOCALE_SDECIMAL,
            buffer.as_mut_ptr(),
            length,
        );
        if written <= 1 || written > length {
            return None;
        }
        String::from_utf16(&buffer[..written as usize - 1]).ok()
    }
}

#[cfg(target_os = "macos")]
fn regional_decimal_separator() -> Option<String> {
    let separator = objc2::rc::autoreleasepool(|_| {
        objc2_foundation::NSLocale::currentLocale()
            .decimalSeparator()
            .to_string()
    });
    (!separator.is_empty()).then_some(separator)
}

#[cfg(target_os = "linux")]
fn regional_decimal_separator() -> Option<String> {
    // SAFETY: The empty C string requests the user's environment locale.
    // The fresh locale leaves the global locale unchanged.
    let locale =
        unsafe { libc::newlocale(libc::LC_NUMERIC_MASK, c"".as_ptr(), std::ptr::null_mut()) };
    if locale.is_null() {
        return None;
    }
    // SAFETY: Copy the NUL-terminated radix string before releasing its locale.
    unsafe {
        let radix = libc::nl_langinfo_l(libc::RADIXCHAR, locale);
        let separator = (!radix.is_null())
            .then(|| std::ffi::CStr::from_ptr(radix))
            .and_then(|value| value.to_str().ok())
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        libc::freelocale(locale);
        separator
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn regional_decimal_separator() -> Option<String> {
    None
}

fn place_tabs(
    shaped: &mut cosmic_text::ShapeLine,
    text: &str,
    tabs: TabStops<'_>,
    indent: f32,
    placed_tabs: &mut std::collections::BTreeMap<usize, (TabAlignment, Option<TabLeader>)>,
    separator: &str,
) -> Option<usize> {
    if !text.contains('\t') {
        return None;
    }
    let rtl_decimal = shaped.rtl && tabs.word_decimal;
    let mut glyphs = shaped
        .spans
        .iter_mut()
        .flat_map(|span| {
            let level = span.level;
            span.words
                .iter_mut()
                .flat_map(move |word| word.glyphs.iter_mut().map(move |glyph| (glyph, level)))
        })
        .collect::<Vec<_>>();
    glyphs.sort_by_key(|(glyph, _)| glyph.start);
    let is_tab = |glyph: &cosmic_text::ShapeGlyph| text.get(glyph.start..glyph.end) == Some("\t");
    let mut x = indent;
    let mut first_tab = None;
    for i in 0..glyphs.len() {
        if is_tab(glyphs[i].0) {
            first_tab.get_or_insert(glyphs[i].0.start);
            let mut following = 0.;
            let mut decimal = None;
            let mut first_number_end = None;
            let mut number_finished = false;
            let field = &glyphs[i + 1..];
            let field = &field[..field
                .iter()
                .position(|(glyph, _)| is_tab(glyph))
                .unwrap_or(field.len())];
            for (index, (glyph, _)) in field.iter().enumerate() {
                let width = glyph.width(9.);
                if let Some(cluster) = text.get(glyph.start..glyph.end) {
                    let full_width_separator =
                        matches!((separator, cluster), (".", "．") | (",", "，"));
                    if text[glyph.start..].starts_with(separator)
                        || (tabs.word_decimal && full_width_separator)
                    {
                        decimal.get_or_insert((index, following));
                    }
                    if tabs.word_decimal && !number_finished {
                        let digit = |ch: char| {
                            ch.is_ascii_digit() || matches!(ch, '０'..='９' | '٠'..='٩' | '۰'..='۹')
                        };
                        if cluster.chars().any(digit) {
                            first_number_end = Some((index, following + width));
                        } else if first_number_end.is_some()
                            && !(matches!(
                                cluster,
                                "." | "．" | "," | "，" | "٬" | "\u{a0}" | "\u{202f}"
                            ) && text[glyph.end..].chars().next().is_some_and(digit))
                        {
                            number_finished = true;
                        }
                    }
                }
                following += width;
            }
            let decimal_offset = if rtl_decimal {
                decimal.or(first_number_end).map(|(target, _)| {
                    let levels = field.iter().map(|(_, level)| *level).collect::<Vec<_>>();
                    let visual = unicode_bidi::BidiInfo::reorder_visual(&levels);
                    let after = visual
                        .iter()
                        .rev()
                        .take_while(|&&index| index != target)
                        .map(|&index| field[index].0.width(9.))
                        .sum::<f32>();
                    // Measure from the right edge of the field to the separator.
                    after
                        + if decimal.is_some() || levels[target].is_rtl() {
                            field[target].0.width(9.)
                        } else {
                            0.
                        }
                })
            } else {
                decimal.or(first_number_end).map(|(_, offset)| offset)
            };
            let implicit = TabStop {
                position: 0.,
                alignment: TabAlignment::Start,
                leader: None,
            };
            let (stop, alignment, leader) = tabs
                .hanging
                .then_some(&implicit)
                .into_iter()
                .chain(tabs.custom)
                .filter_map(|stop| {
                    let aligned = stop.position
                        - match stop.alignment {
                            TabAlignment::Start => 0.,
                            TabAlignment::Center => following / 2.,
                            TabAlignment::End => following,
                            TabAlignment::Decimal => decimal_offset.unwrap_or(following),
                            TabAlignment::Bar => return None,
                        };
                    (aligned > x + 0.001).then_some((
                        stop.position,
                        aligned,
                        stop.alignment,
                        stop.leader,
                    ))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map_or_else(
                    || {
                        let last = tabs
                            .custom
                            .iter()
                            .rfind(|stop| !matches!(stop.alignment, TabAlignment::Bar))
                            .map_or(x, |stop| x.max(stop.position));
                        (
                            ((last / tabs.interval).floor() + 1.) * tabs.interval,
                            TabAlignment::Start,
                            None,
                        )
                    },
                    |(_, aligned, alignment, leader)| (aligned, alignment, leader),
                );
            let glyph = &mut glyphs[i].0;
            placed_tabs.insert(glyph.start, (alignment, leader));
            let size = glyph.metrics_opt.map_or(9., |metrics| metrics.font_size);
            glyph.x_advance = (stop - x) / size;
        }
        x += glyphs[i].0.width(9.);
    }
    first_tab
}

#[cfg(test)]
#[test]
fn word_decimal_tabs_follow_the_selected_separator() {
    use cosmic_text::{Align, Attrs, AttrsList, FontSystem, Hinting, ShapeLine, Shaping, Wrap};

    let mut fonts = FontSystem::new();
    let stops = [TabStop {
        position: 90.,
        alignment: TabAlignment::Decimal,
        leader: None,
    }];
    let tabs = TabStops {
        wrap: Wrap::None,
        custom: &stops,
        interval: 36.,
        hanging: false,
        relax_kinsoku: false,
        break_latin_words: false,
        word_decimal: true,
    };
    for (text, separator, anchor) in [
        ("\t1.234,50", ",", ","),
        ("\t987,6", ",", ","),
        ("\t１２，３", ",", "，"),
        ("\t١٢٣٫٤", "٫", "٫"),
        ("\t1,234.50", ".", "."),
    ] {
        let mut shape = ShapeLine::new(
            &mut fonts,
            text,
            &AttrsList::new(&Attrs::new()),
            Shaping::Advanced,
            8,
        );
        place_tabs(
            &mut shape,
            text,
            tabs,
            0.,
            &mut Default::default(),
            separator,
        );
        let lines = shape.layout(
            9.,
            Some(200.),
            Wrap::None,
            Some(Align::Left),
            None,
            Hinting::Disabled,
        );
        let anchor = text.find(anchor).unwrap();
        let glyph = lines[0]
            .glyphs
            .iter()
            .find(|glyph| glyph.start == anchor)
            .unwrap();
        assert!((glyph.x - 90.).abs() < 0.01, "{text}: {}", glyph.x);
    }
}

pub(crate) type BreakAdvance<'a> = dyn Fn(&[cosmic_text::LayoutGlyph], usize) -> Option<f32> + 'a;

pub(crate) fn layout_wrapped_line(
    mut shaped: cosmic_text::ShapeLine,
    width: f32,
    first_indent: f32,
    align: cosmic_text::Align,
    text: &str,
    tabs: Option<TabStops<'_>>,
    placed_tabs: &mut std::collections::BTreeMap<usize, (TabAlignment, Option<TabLeader>)>,
    break_advance: Option<&BreakAdvance<'_>>,
) -> Vec<cosmic_text::LayoutLine> {
    if let Some(tabs) = tabs.filter(|tabs| tabs.relax_kinsoku || tabs.break_latin_words) {
        crate::layout::add_word_break_opportunities(
            &mut shaped,
            text,
            tabs.relax_kinsoku,
            tabs.break_latin_words,
        );
    }
    let layout = |shape: &cosmic_text::ShapeLine, width| {
        shape.layout(
            9.,
            Some(width),
            tabs.map_or(cosmic_text::Wrap::None, |tabs| tabs.wrap),
            Some(align),
            None,
            cosmic_text::Hinting::Disabled,
        )
    };
    let mut output = Vec::new();
    let mut indent = first_indent;
    let mut previous = None;
    let separator = tabs
        .filter(|tabs| {
            tabs.word_decimal
                && text.contains('\t')
                && tabs
                    .custom
                    .iter()
                    .any(|stop| stop.alignment == TabAlignment::Decimal)
        })
        .and_then(|_| regional_decimal_separator());
    loop {
        let first_tab = tabs.and_then(|tabs| {
            place_tabs(
                &mut shaped,
                text,
                tabs,
                indent,
                placed_tabs,
                separator.as_deref().unwrap_or("."),
            )
        });
        // An auto-fit cell's width is measured with these same tab advances,
        // then reconstructed from column edges and margins in points.
        let available = width - indent + if first_tab.is_some() { 0.001 } else { 0. };
        let mut lines = layout(&shaped, available);
        let start =
            |line: &cosmic_text::LayoutLine| line.glyphs.iter().map(|glyph| glyph.start).min();
        let overflow = |line: &cosmic_text::LayoutLine, next: &cosmic_text::LayoutLine| {
            let advance = break_advance?(&line.glyphs, start(next)?)?;
            (line.w + advance > available + 0.001).then_some(advance)
        };
        let first_overflow = break_advance.and_then(|_| {
            lines
                .windows(2)
                .position(|pair| overflow(&pair[0], &pair[1]).is_some())
        });
        let mut retried = false;
        if first_overflow == Some(0) {
            let mut limit = available;
            while lines
                .get(1)
                .and_then(|next| overflow(&lines[0], next))
                .is_some()
            {
                // Reject the current break and keep the nearest earlier candidate.
                let reduced = lines[0].w.min(limit) - 0.001;
                if reduced < 1. {
                    break;
                }
                let retry = layout(&shaped, reduced);
                if retry
                    .get(1)
                    .and_then(start)
                    .is_none_or(|next| Some(next) >= lines.get(1).and_then(start))
                {
                    break;
                }
                limit = reduced;
                lines = retry;
                retried = true;
            }
            if retried {
                let shift = match align {
                    cosmic_text::Align::Right => available - limit,
                    cosmic_text::Align::Center => (available - limit) / 2.,
                    _ => 0.,
                };
                for glyph in &mut lines[0].glyphs {
                    glyph.x += shift;
                }
            }
        }
        // Lines before the first remaining tab are already correct at the normal width.
        let consumed = if let Some(tab) = first_tab.filter(|_| indent == 0.) {
            lines
                .iter()
                .skip(1)
                .take_while(|line| start(line).is_some_and(|start| start <= tab))
                .count()
                .max(1)
        } else {
            1
        };
        let consumed = match first_overflow.map(|index| index.max(1)) {
            Some(index) if indent != 0. || first_tab.is_some() => consumed.min(index),
            Some(index) => index,
            None => consumed,
        };
        let boundary = lines.get(consumed).and_then(start);
        let Some(boundary) = boundary.filter(|boundary| {
            (indent != 0. || first_tab.is_some() || first_overflow.is_some())
                && previous.is_none_or(|previous| *boundary > previous)
        }) else {
            output.extend(lines);
            return output;
        };
        // Keep glyph positions in the original text for Unicode extraction and anchors.
        shaped.spans.retain_mut(|span| {
            span.words.retain_mut(|word| {
                word.glyphs.retain(|glyph| glyph.start >= boundary);
                !word.glyphs.is_empty()
            });
            !span.words.is_empty()
        });
        output.extend(lines.drain(..consumed));
        indent = 0.;
        previous = Some(boundary);
    }
}

pub(crate) fn expand_soft_line(
    line: &cosmic_text::LayoutRun<'_>,
    width: f32,
    after: Option<usize>,
    allow_gap: impl Fn(&cosmic_text::LayoutGlyph) -> bool,
) -> Option<Vec<cosmic_text::LayoutGlyph>> {
    let is_space = |glyph: &cosmic_text::LayoutGlyph| {
        line.text
            .get(glyph.start..glyph.end)
            .is_some_and(|text| text.chars().all(|ch| ch == ' ' || ch == '\u{3000}'))
    };
    let (left, right) = line
        .glyphs
        .iter()
        .filter(|glyph| {
            !is_space(glyph) && glyph.w > 0. && after.is_none_or(|end| glyph.start >= end)
        })
        .fold(
            (f32::INFINITY, f32::NEG_INFINITY),
            |(left, right), glyph| (left.min(glyph.x), right.max(glyph.x + glyph.w)),
        );
    let origin = if after.is_some() { 0. } else { left };
    let extra = width - (right - origin);
    if !extra.is_finite() || extra <= 0. {
        return None;
    }
    let mut gaps = line
        .glyphs
        .iter()
        .filter(|glyph| {
            is_space(glyph)
                && glyph.w > 0.
                && glyph.x >= left
                && glyph.x + glyph.w <= right
                && after.is_none_or(|end| glyph.start >= end)
                && allow_gap(glyph)
        })
        .map(|glyph| glyph.x + glyph.w / 2.)
        .collect::<Vec<_>>();
    if gaps.is_empty() {
        return None;
    }
    gaps.sort_by(f32::total_cmp);
    let increase = extra / gaps.len() as f32;
    let mut glyphs = line.glyphs.to_vec();
    for glyph in &mut glyphs {
        let preceding = gaps.partition_point(|gap| *gap < glyph.x);
        if is_space(glyph) && gaps.get(preceding) == Some(&(glyph.x + glyph.w / 2.)) {
            glyph.w += increase;
        }
        glyph.x += preceding as f32 * increase - origin;
    }
    Some(glyphs)
}

fn render_with_wrap(
    engine: &mut crate::layout::TextEngine,
    runs: &[Run],
    width: f32,
    align: cosmic_text::Align,
    layout: LineLayout<'_>,
    images: &std::collections::BTreeMap<usize, InlineImage>,
    anchors: &mut std::collections::BTreeMap<usize, Option<AnchorLocation>>,
) -> (Vec<crate::layout::Draw>, f32, f32, Vec<TextLine>) {
    use crate::layout::{Draw, Glyph};
    use crate::model::ParagraphLineSpacing::{AtLeast, Exact, Multiple};
    use cosmic_text::{Attrs, Buffer, Color, Family, Metrics, Shaping, Weight, Wrap};
    let fit_text = matches!(&layout, LineLayout::Wrap(lines) if lines.fit_text);
    let right_to_left = matches!(&layout, LineLayout::Wrap(lines) if lines.right_to_left);
    let (spacing, first_indent, tabs, minimum_height, expand_soft_break, blocked_rows) =
        match layout {
            LineLayout::Single => (None, 0., None, 0., false, &[][..]),
            LineLayout::Wrap(lines) => (
                lines.spacing,
                lines.first_indent,
                Some(if fit_text {
                    TabStops {
                        wrap: Wrap::None,
                        ..lines.tabs
                    }
                } else {
                    lines.tabs
                }),
                lines.minimum_height,
                lines.expand_soft_break && align == cosmic_text::Align::Justified,
                lines.blocked_rows,
            ),
        };
    let bar_rules = |height, rtl| {
        tabs.into_iter()
            .flat_map(|tabs| tabs.custom)
            .filter(|stop| matches!(stop.alignment, TabAlignment::Bar))
            .map(move |stop| {
                let x = if rtl {
                    width - stop.position
                } else {
                    stop.position
                };
                Draw::Line {
                    x,
                    y: 0.,
                    x2: x,
                    y2: height,
                    width: 0.5,
                    color: [0; 3],
                }
            })
    };
    if runs.is_empty() {
        return (
            bar_rules(minimum_height, false).collect(),
            minimum_height,
            0.,
            Vec::new(),
        );
    }
    let mut buffer = Buffer::new(&mut engine.fonts, Metrics::new(9., 13.05));
    buffer.set_size(Some(width.max(1.)), None);
    buffer.set_wrap(tabs.map_or(Wrap::None, |tabs| tabs.wrap));
    let mut text = String::new();
    let mut previous_cr = false;
    let ranges: Vec<_> = runs
        .iter()
        .enumerate()
        .map(|(index, run)| {
            let start = text.len();
            let value = if previous_cr {
                run.text.strip_prefix('\n').unwrap_or(&run.text)
            } else {
                &run.text
            };
            let mut chars = value.chars().peekable();
            while let Some(ch) = chars.next() {
                match ch {
                    '\r' => {
                        if chars.peek() == Some(&'\n') {
                            chars.next();
                        }
                        text.push('\n');
                    }
                    '\u{2028}' | '\u{2029}' => text.push('\n'),
                    _ => text.push(ch),
                }
            }
            if !run.text.is_empty() {
                previous_cr = run.text.ends_with('\r');
            }
            (start..text.len(), index)
        })
        .collect();
    // The shaping buffer does not create the empty line after a terminal newline.
    let trailing_break = text.ends_with('\n');
    let mut styles = ranges.iter().peekable();
    let overrides = engine
        .fallback
        .ranges_with_styles(&engine.fonts, &text, |start| {
            while styles.peek().is_some_and(|(range, _)| range.end <= start) {
                styles.next();
            }
            let (_, index) = styles
                .peek()
                .expect("each byte belongs to a formatting run");
            &runs[*index].style
        });
    let mut pieces = Vec::new();
    let mut first_override = 0;
    for (range, index) in &ranges {
        let mut cursor = range.start;
        while overrides
            .get(first_override)
            .is_some_and(|(replacement, _)| replacement.end <= range.start)
        {
            first_override += 1;
        }
        for (replacement, name) in &overrides[first_override..] {
            if replacement.start >= range.end {
                break;
            }
            let start = replacement.start.max(range.start);
            let end = replacement.end.min(range.end);
            if start >= end {
                continue;
            }
            if cursor < start {
                pieces.push((cursor..start, *index, None));
            }
            pieces.push((start..end, *index, Some(name.as_str())));
            cursor = end;
        }
        if cursor < range.end {
            pieces.push((cursor..range.end, *index, None));
        }
    }
    buffer.set_rich_text(
        pieces.iter().map(|(range, index, family)| {
            let run = &runs[*index];
            let style = &run.style;
            let size = style.size * if run.script == 0 { 1. } else { 0.65 };
            (
                &text[range.clone()],
                Attrs::new()
                    .family(if let Some(name) = family {
                        Family::Name(name)
                    } else if style.font == "sans-serif" {
                        crate::font_assets::document_sans_serif(engine.fonts.db())
                            .map_or(Family::SansSerif, Family::Name)
                    } else {
                        Family::Name(
                            crate::font_assets::canonical_family(&style.font)
                                .unwrap_or(&style.font),
                        )
                    })
                    .style(if style.italic {
                        cosmic_text::Style::Italic
                    } else {
                        cosmic_text::Style::Normal
                    })
                    .weight(if style.bold {
                        Weight::BOLD
                    } else {
                        Weight::NORMAL
                    })
                    .color(Color::rgb(style.color[0], style.color[1], style.color[2]))
                    .metadata(*index)
                    .metrics(Metrics::new(size, style.size * 1.45)),
            )
        }),
        &Attrs::new(),
        Shaping::Advanced,
        Some(align),
    );
    let mut inline_layouts = Vec::new();
    let mut tab_leaders = Vec::new();
    let protect_graphemes = tabs.is_some_and(|tabs| tabs.wrap != Wrap::None)
        && crate::layout::graphemes_crossing_line_breaks(&text)
            .next()
            .is_some();
    let custom_layout = !images.is_empty()
        || !anchors.is_empty()
        || protect_graphemes
        || right_to_left
        || first_indent != 0.
        || tabs.is_some_and(|tabs| {
            tabs.relax_kinsoku || tabs.break_latin_words || text.contains('\t')
        });
    if !custom_layout {
        buffer.shape_until_scroll(&mut engine.fonts, false);
    } else {
        for (line_i, line) in buffer.lines.iter_mut().enumerate() {
            let mut shaped = shape_paragraph_line(
                line,
                &mut engine.fonts,
                if right_to_left {
                    CellReadingOrder::RightToLeft
                } else {
                    CellReadingOrder::Context
                },
            );
            if protect_graphemes {
                let ranges: Vec<_> =
                    crate::layout::graphemes_crossing_line_breaks(line.text()).collect();
                if !ranges.is_empty() {
                    crate::layout::keep_inline_groups_together(&mut shaped, 0, &ranges);
                }
            }
            for glyph in shaped
                .spans
                .iter_mut()
                .flat_map(|span| &mut span.words)
                .flat_map(|word| &mut word.glyphs)
            {
                if let Some(image) = images.get(&glyph.metadata) {
                    let [width, height] = image.bounds();
                    let [left, top, right, bottom] = image.effect_padding;
                    let height = height + top + bottom;
                    glyph.x_advance = width + left + right;
                    glyph.x_offset = 0.;
                    glyph.y_offset = 0.;
                    glyph.ascent = height;
                    glyph.descent = 0.;
                    glyph.font_monospace_em_width = None;
                    glyph.metrics_opt = Some(Metrics::new(1., height));
                } else if anchors.contains_key(&glyph.metadata) {
                    glyph.x_advance = 0.;
                    glyph.y_advance = 0.;
                    glyph.ascent = 0.;
                    glyph.descent = 0.;
                    glyph.font_monospace_em_width = None;
                    glyph.metrics_opt = None;
                }
            }
            let indent = if line_i == 0 { first_indent } else { 0. };
            let rtl = shaped.rtl;
            let mut leaders = std::collections::BTreeMap::new();
            inline_layouts.extend(
                layout_wrapped_line(
                    shaped,
                    width.max(1.),
                    indent,
                    align,
                    line.text(),
                    tabs,
                    &mut leaders,
                    None,
                )
                .into_iter()
                .map(|layout| (line_i, rtl, layout)),
            );
            tab_leaders.push(leaders);
        }
    }
    let layouts = if !custom_layout {
        buffer.layout_runs().collect::<Vec<_>>()
    } else {
        let mut top = 0.;
        inline_layouts
            .iter()
            .map(|(line_i, rtl, layout)| {
                let glyph_height = layout.max_ascent + layout.max_descent;
                let mut line_height = layout.line_height_opt.unwrap_or(13.05);
                if layout
                    .glyphs
                    .iter()
                    .any(|glyph| images.contains_key(&glyph.metadata))
                {
                    line_height = line_height.max(glyph_height);
                }
                let line = cosmic_text::LayoutRun {
                    line_i: *line_i,
                    text: buffer.lines[*line_i].text(),
                    rtl: *rtl,
                    glyphs: &layout.glyphs,
                    decorations: &layout.decorations,
                    line_y: top + (line_height - glyph_height) / 2. + layout.max_ascent,
                    line_top: top,
                    line_height,
                    line_w: layout.w,
                };
                top += line_height;
                line
            })
            .collect()
    };
    let mut draws = vec![];
    let mut lines = Vec::new();
    let rtl = layouts.first().is_some_and(|line| line.rtl);
    let mut height: f32 = 0.;
    let mut measured_width = 0_f32;
    let mut layouts = layouts.into_iter().enumerate().peekable();
    let mut displacement = 0.;
    while let Some((index, mut line)) = layouts.next() {
        let indent = if index == 0 { first_indent } else { 0. };
        let mut x = if right_to_left || line.rtl {
            0.
        } else {
            indent
        };
        if tabs.is_none() {
            // The shaper clamps negative alignment space to zero.
            let overflow = (line.line_w - width.max(1.)).max(0.);
            x += match (align, line.rtl) {
                (cosmic_text::Align::Right, false) => -overflow,
                (cosmic_text::Align::Left, true) => overflow,
                (cosmic_text::Align::Center, false) => -overflow / 2.,
                (cosmic_text::Align::Center, true) => overflow / 2.,
                _ => 0.,
            };
        }
        let wrapped = layouts
            .peek()
            .is_some_and(|(_, next)| next.line_i == line.line_i);
        let soft_break = !wrapped && (layouts.peek().is_some() || trailing_break);
        let expanded = if fit_text {
            let after = line
                .glyphs
                .iter()
                .filter(|glyph| line.text.get(glyph.start..glyph.end) == Some("\t"))
                .map(|glyph| glyph.end)
                .max();
            crate::layout::expand_table_text_line(
                line.text,
                line.glyphs,
                width - indent - line.line_w,
                after,
            )
        } else if align == cosmic_text::Align::Justified {
            let available = width - indent;
            let last_tab = tab_leaders.get(line.line_i).and_then(|tabs| {
                line.glyphs
                    .iter()
                    .filter_map(|glyph| {
                        let &(alignment, _) = tabs.get(&glyph.start)?;
                        Some((glyph.end, alignment))
                    })
                    .max_by_key(|&(end, _)| end)
            });
            if soft_break
                && expand_soft_break
                && last_tab
                    .is_none_or(|(_, alignment)| !line.rtl && alignment == TabAlignment::Start)
            {
                let after = last_tab.map(|(end, _)| end);
                expand_soft_line(&line, available, after, |_| true).or_else(|| {
                    crate::layout::expand_cjk_line(
                        line.text,
                        line.glyphs,
                        available - line.line_w,
                        after,
                        |_| true,
                    )
                })
            } else if wrapped
                && last_tab
                    .is_none_or(|(_, alignment)| !line.rtl && alignment == TabAlignment::Start)
            {
                crate::layout::expand_cjk_line(
                    line.text,
                    line.glyphs,
                    available - line.line_w,
                    last_tab.map(|(end, _)| end),
                    |_| true,
                )
            } else {
                None
            }
        } else {
            None
        };
        if let Some(glyphs) = &expanded {
            line.glyphs = glyphs;
        }
        let natural = line.line_height;
        let mut clip = false;
        if let Some(spacing) = spacing {
            let adjusted = match spacing {
                AtLeast(minimum) => natural.max(minimum),
                Exact(points) => points,
                Multiple(factor) => natural * factor,
            };
            clip = matches!(spacing, Exact(_)) && adjusted < natural;
            let extra = adjusted - natural;
            line.line_y += height - line.line_top + if clip { extra } else { extra / 2. };
            line.line_top = height;
            line.line_height = adjusted;
        } else {
            line.line_top += displacement;
            line.line_y += displacement;
        }
        for &[top, bottom] in blocked_rows {
            if line.line_top < bottom && line.line_top + line.line_height > top {
                let shift = bottom - line.line_top;
                line.line_top += shift;
                line.line_y += shift;
                displacement += shift;
            }
        }
        height = height.max(line.line_top + line.line_height);
        let start = draws.len();
        if clip {
            draws.push(Draw::Clip {
                x,
                y: line.line_top,
                w: width - indent,
                h: line.line_height,
            });
        }
        if let Some(leaders) = tab_leaders
            .get(line.line_i)
            .filter(|leaders| !leaders.is_empty())
        {
            for glyph in line.glyphs {
                if let Some((_, Some(leader))) = leaders.get(&glyph.start) {
                    draws.extend(leader.draw(
                        glyph,
                        x,
                        line.line_y,
                        runs[glyph.metadata].style.color,
                    ));
                }
            }
        }
        let carriers = crate::layout::cluster_carriers(line.glyphs);
        for chunk in line
            .glyphs
            .chunk_by(|a, b| a.metadata == b.metadata && a.font_id == b.font_id)
        {
            let Some(first) = chunk.first() else {
                continue;
            };
            if let Some(image) = images.get(&first.metadata) {
                let [width, height] = image.bounds();
                let [left, _, _, bottom] = image.effect_padding;
                draws.push(Draw::Image {
                    x: x + first.x + left + (width - image.width) / 2.,
                    y: line.line_y - bottom - (height + image.height) / 2.,
                    w: image.width,
                    h: image.height,
                    rotation: image.rotation,
                    image: image.image.clone(),
                });
                continue;
            }
            if let Some(anchor) = anchors.get_mut(&first.metadata) {
                anchor.get_or_insert(AnchorLocation {
                    x: x + first.x,
                    line_top: line.line_top,
                    line_height: line.line_height,
                });
                continue;
            }
            let run = &runs[first.metadata];
            let style = &run.style;
            let shift = match run.script {
                1 => -style.size * 0.33,
                -1 => style.size * 0.2,
                _ => 0.,
            };
            if style.underline != "none" || style.strike {
                let metrics = engine
                    .fonts
                    .db()
                    .with_face_data(first.font_id, |data, index| {
                        let face = ttf_parser::Face::parse(data, index).ok()?;
                        let unit = first.font_size / face.units_per_em() as f32;
                        Some((
                            face.underline_metrics()
                                .map(|m| (m.position as f32 * unit, m.thickness as f32 * unit)),
                            face.strikeout_metrics()
                                .map(|m| (m.position as f32 * unit, m.thickness as f32 * unit)),
                        ))
                    })
                    .flatten();
                let left = chunk.iter().map(|g| g.x).fold(f32::INFINITY, f32::min);
                let right = chunk
                    .iter()
                    .map(|g| g.x + g.w)
                    .fold(f32::NEG_INFINITY, f32::max);
                let mut draw_line = |position: f32, thickness: f32| {
                    draws.push(Draw::Line {
                        x: x + left,
                        y: line.line_y + shift - position,
                        x2: x + right,
                        y2: line.line_y + shift - position,
                        width: thickness.max(0.3),
                        color: style.color,
                    })
                };
                if style.underline != "none" {
                    let (position, thickness) = metrics
                        .and_then(|m| m.0)
                        .unwrap_or((-first.font_size * 0.1, first.font_size * 0.05));
                    draw_line(position, thickness);
                    if style.underline == "double" {
                        draw_line(position - thickness.max(0.3) * 2.5, thickness);
                    }
                }
                if style.strike {
                    let (position, thickness) = metrics
                        .and_then(|m| m.1)
                        .unwrap_or((first.font_size * 0.3, first.font_size * 0.05));
                    draw_line(position, thickness);
                }
            }
            let first_glyph = draws.len();
            for g in chunk {
                draws.push(Draw::Glyph(Glyph {
                    font: g.font_id,
                    id: g.glyph_id,
                    x: x + g.x + g.x_offset * g.font_size,
                    y: line.line_y + g.y - g.y_offset * g.font_size + shift,
                    size: g.font_size,
                    color: style.color,
                    unicode: if carriers
                        .get(&(g.start, g.end))
                        .is_some_and(|(i, _)| std::ptr::eq(g, &line.glyphs[*i]))
                    {
                        line.text.get(g.start..g.end).unwrap_or("").into()
                    } else {
                        String::new()
                    },
                    advance: if carriers
                        .get(&(g.start, g.end))
                        .is_some_and(|(i, _)| std::ptr::eq(g, &line.glyphs[*i]))
                    {
                        carriers[&(g.start, g.end)].1
                    } else {
                        0.
                    },
                    upright_center: None,
                    horizontal_in_vertical: false,
                    weight: g.font_weight,
                    rotation: 0.,
                    mirrored: false,
                    affine: None,
                    cache_flags: g.cache_key_flags,
                    outline: run.outline,
                }));
            }
            if run.shadow {
                let shadows: Vec<_> = draws[first_glyph..]
                    .iter()
                    .filter_map(|draw| {
                        let Draw::Glyph(glyph) = draw else {
                            return None;
                        };
                        let mut shadow = glyph.clone();
                        let offset = (glyph.size * 0.08).max(0.35);
                        shadow.x += offset;
                        shadow.y += offset;
                        shadow.color = [128; 3];
                        crate::pdf::glyph_outline::outline(engine, &shadow)
                    })
                    .collect();
                draws.splice(first_glyph..first_glyph, shadows);
            }
        }
        if clip {
            draws.push(Draw::EndClip);
        }
        let fitted = fit_text
            .then(|| {
                crate::layout::fit_table_text_line(
                    &draws[start..],
                    indent,
                    width - indent,
                    line.line_w,
                )
            })
            .flatten();
        measured_width = measured_width.max(if expanded.is_some() || fitted.is_some() {
            width - indent
        } else {
            line.line_w
        });
        if let Some(fitted) = fitted {
            draws.truncate(start);
            draws.extend(fitted);
        }
        if tabs.is_some() {
            lines.push(TextLine {
                range: start..draws.len(),
                top: line.line_top,
                bottom: line.line_top + line.line_height,
            });
        }
    }
    if height == 0. || spacing.is_none() {
        height = height.max(minimum_height);
    }
    if trailing_break {
        height += if tabs.is_some() {
            minimum_height
        } else {
            let (_, index) = ranges.iter().rfind(|(range, _)| !range.is_empty()).unwrap();
            let size = runs[*index].style.size;
            size * 1.45
        };
    }
    draws.extend(bar_rules(height, rtl));
    (draws, height, measured_width, lines)
}

fn escape_unit(value: &str) -> Option<u16> {
    let b = value.as_bytes();
    if b.len() < 7
        || b[0] != b'_'
        || b[1] != b'x'
        || b[6] != b'_'
        || !b[2..6].iter().all(u8::is_ascii_hexdigit)
    {
        return None;
    }
    u16::from_str_radix(&value[2..6], 16).ok()
}
/// Decode SpreadsheetML ST_Xstring once. Escaped underscores do not trigger a second pass.
pub fn decode_xml_text(value: &str) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < value.len() {
        if let Some(unit) = escape_unit(&value[i..]) {
            if (0xD800..=0xDBFF).contains(&unit) {
                if let Some(low) = value
                    .get(i + 7..)
                    .and_then(escape_unit)
                    .filter(|v| (0xDC00..=0xDFFF).contains(v))
                {
                    out.push(
                        char::from_u32(
                            0x10000 + ((unit as u32 - 0xD800) << 10) + (low as u32 - 0xDC00),
                        )
                        .unwrap(),
                    );
                    i += 14;
                    continue;
                }
            } else if let Some(c) = char::from_u32(unit as u32) {
                out.push(c);
                i += 7;
                continue;
            }
            // Keep malformed surrogate escapes intact instead of losing the source text.
            out.push_str(&value[i..i + 7]);
            i += 7;
        } else {
            let c = value[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}
pub fn encode_xml_text(value: &str) -> String {
    let mut out = String::new();
    for (i, c) in value.char_indices() {
        if c == '_' && escape_unit(&value[i..]).is_some() {
            out.push_str("_x005F_");
        } else if matches!(c, '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}') {
            out.push_str(&format!("_x{:04X}_", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// File path field: absolute directory, with exactly one trailing platform separator.
pub fn directory(path: &std::path::Path) -> String {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let Some(parent) = absolute.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return String::new();
    };
    let mut value = parent.to_string_lossy().into_owned();
    if !(value.ends_with(std::path::MAIN_SEPARATOR) || cfg!(windows) && value.ends_with('/')) {
        value.push(std::path::MAIN_SEPARATOR);
    }
    value
}

/// Only migrate fields absent from old recovery records; explicit unsaved settings win.
pub(crate) fn restore_legacy_settings(
    recovered: &mut [Sheet],
    saved: &[Sheet],
    raw: Option<&serde_json::Value>,
) {
    for (i, sheet) in recovered.iter_mut().enumerate() {
        let Some(raw) = raw.and_then(|r| r.get(i)) else {
            continue;
        };
        let Some(source) = crate::sheet_visibility::recovery_source(sheet, saved, raw) else {
            continue;
        };
        sheet.has_linked_printer = source.has_linked_printer;
        let print = raw.get("print");
        if print.and_then(|p| p.get("automatic_paper")).is_none()
            && sheet.print.paper == source.print.paper
            && sheet.print.custom_paper.is_none()
        {
            sheet.print.automatic_paper = source.print.automatic_paper;
        }
        if print.is_none_or(|p| {
            p.get("range").is_none() && p.get("unsupported_legacy_print_range").is_none()
        }) {
            sheet.print.range.clone_from(&source.print.range);
            sheet
                .print
                .unsupported_legacy_print_range
                .clone_from(&source.print.unsupported_legacy_print_range);
        }
        if raw.get("chart_sheet_print").is_none() {
            sheet
                .chart_sheet_print
                .clone_from(&source.chart_sheet_print);
        }
        if raw.get("chart_print_centering").is_none() && sheet.chart_sheet_print.is_some() {
            sheet.chart_print_centering = source.chart_print_centering;
        }
        if raw.get("xls_chart_print_size").is_none()
            && sheet.chart_sheet_print.is_some()
            && source.chart_sheet_print.is_some()
        {
            sheet.xls_chart_print_size = source.xls_chart_print_size;
            // Older XLS recovery snapshots used the printable area as the chart size.
            if let ([chart], [original]) = (sheet.charts.as_mut_slice(), source.charts.as_slice())
                && original.anchor.is_some()
            {
                chart.anchor.clone_from(&original.anchor);
            }
        }
        if print.and_then(|p| p.get("black_and_white")).is_none() {
            sheet.print.black_and_white = source.print.black_and_white;
        }
        if print.and_then(|p| p.get("draft")).is_none() {
            sheet.print.draft = source.print.draft;
        }
        if print.and_then(|p| p.get("print_dpi")).is_none() {
            sheet.print.print_dpi = source.print.print_dpi;
        }
        if print.and_then(|p| p.get("copies")).is_none() {
            sheet.print.copies = source.print.copies;
        }
        if print.and_then(|p| p.get("print_notes")).is_none() {
            sheet.print.print_notes = source.print.print_notes;
        }
        if print.and_then(|p| p.get("errors")).is_none() {
            sheet.print.errors = source.print.errors;
        }
        if print.and_then(|p| p.get("margins")).is_none() {
            sheet.print.margins = source.print.margins;
        }
        if print.and_then(|p| p.get("custom_paper")).is_none() {
            sheet.print.custom_paper = source.print.custom_paper;
        }
        if print.and_then(|p| p.get("first_page_number")).is_none() {
            sheet.print.first_page_number = source.print.first_page_number;
        }
        if print.is_none_or(|p| {
            [
                "repeat_rows",
                "repeat_columns",
                "print_title_formula",
                "unsupported_print_titles",
            ]
            .iter()
            .all(|key| p.get(key).is_none())
        }) {
            sheet
                .print
                .print_title_formula
                .clone_from(&source.print.print_title_formula);
            sheet
                .print
                .unsupported_print_titles
                .clone_from(&source.print.unsupported_print_titles);
            sheet
                .print
                .repeat_rows
                .clone_from(&source.print.repeat_rows);
            sheet
                .print
                .repeat_columns
                .clone_from(&source.print.repeat_columns);
        }
        if print.and_then(|p| p.get("row_breaks")).is_none() {
            sheet.print.row_breaks.clone_from(&source.print.row_breaks);
        }
        if print.and_then(|p| p.get("column_breaks")).is_none() {
            sheet
                .print
                .column_breaks
                .clone_from(&source.print.column_breaks);
        }
        if print.and_then(|p| p.get("partial_row_breaks")).is_none()
            && !sheet.page_break_xml.contains_key("rowBreaks")
        {
            sheet
                .print
                .partial_row_breaks
                .clone_from(&source.print.partial_row_breaks);
        }
        if print.and_then(|p| p.get("partial_column_breaks")).is_none()
            && !sheet.page_break_xml.contains_key("colBreaks")
        {
            sheet
                .print
                .partial_column_breaks
                .clone_from(&source.print.partial_column_breaks);
        }
        if print
            .and_then(|p| p.get("header_footer_variants"))
            .is_none()
        {
            sheet
                .print
                .header_footer_variants
                .clone_from(&source.print.header_footer_variants);
        }
        if print.and_then(|p| p.get("header_scale_with_doc")).is_none() {
            sheet.print.header_scale_with_doc = source.print.header_scale_with_doc;
        }
        if print
            .and_then(|p| p.get("header_align_with_margins"))
            .is_none()
        {
            sheet.print.header_align_with_margins = source.print.header_align_with_margins;
        }
    }
}
#[cfg(test)]
#[test]
fn spreadsheet_footer_reserves_its_terminal_blank_line() {
    let mut engine = crate::layout::TextEngine::default();
    let mut run = Run {
        text: "本文".into(),
        style: Style {
            size: 14.,
            ..Style::default()
        },
        script: 0,
        shadow: false,
        outline: false,
    };
    let (_, height) = render(&mut engine, &[run.clone()], 200., cosmic_text::Align::Right);
    let render_height = |engine: &mut crate::layout::TextEngine, runs: &[Run]| {
        render(engine, runs, 200., cosmic_text::Align::Right).1
    };
    run.text.push('\n');
    let lf = render_height(&mut engine, &[run.clone()]);
    assert!((lf - height - 20.3).abs() < 0.01, "{height} -> {lf}");
    for ending in ["\r", "\r\n"] {
        run.text = format!("本文{ending}");
        assert_eq!(render_height(&mut engine, &[run.clone()]), lf);
    }
    run.text = "本文\r".into();
    let mut continuation = run.clone();
    continuation.text = "\n".into();
    continuation.style.size = 30.;
    assert_eq!(render_height(&mut engine, &[run, continuation]), lf);
}

#[cfg(test)]
#[test]
fn inline_image_does_not_create_a_soft_break_in_a_print_header() {
    use crate::layout::{Draw, TextEngine};
    let run = |text: &str| Run {
        text: text.into(),
        style: Style::default(),
        script: 0,
        shadow: false,
        outline: false,
    };
    let image = InlineImage {
        width: 54.,
        height: 24.,
        rotation: 0.,
        effect_padding: [0.; 4],
        image: std::sync::Arc::new(crate::pictures::RasterImage {
            width: 1,
            height: 1,
            pixels: vec![0, 0, 0, 255],
        }),
    };
    let (draws, _) = render_inline(
        &mut TextEngine::default(),
        &[run("A"), run("\u{fffc}"), run("日本語 7\nB")],
        60.,
        cosmic_text::Align::Left,
        &[(1, image)].into(),
    );
    let glyph = |text| {
        draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    let (image_x, image_bottom) = draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Image { x, y, h, .. } => Some((*x, y + h)),
            _ => None,
        })
        .unwrap();
    assert!(glyph("A").x < image_x && image_x + 54. <= glyph("7").x);
    assert!((glyph("A").y - glyph("7").y).abs() < 0.01);
    assert!((image_bottom - glyph("7").y).abs() < 0.01);
    assert!(glyph("B").y > glyph("7").y);
}

#[cfg(test)]
#[test]
fn oversized_footer_image_keeps_right_and_bottom_anchors() {
    use crate::layout::{Draw, TextEngine};
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        1,
        1,
        image::Rgba([255, 0, 0, 255]),
    ))
    .write_to(&mut png, image::ImageFormat::Png)
    .unwrap();
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.print.custom_paper = Some([172., 200.]);
    sheet.print.fit_width = false;
    sheet.print.footer = "&R見本&G".into();
    sheet.header_images.insert(
        "RF".into(),
        HeaderImageEdit {
            data: png.into_inner().into(),
            width: 130.,
            height: 220.,
            rotation: 0.,
            crop: [0; 4],
            flip: [false; 2],
        },
    );
    let bottom = 200. - sheet.print.page_margins().footer;
    let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let draws = &pages[0].draws;
    let start = draws
        .iter()
        .position(|draw| {
            matches!(
                draw,
                Draw::Clip {
                    x: 36.,
                    y: 0.,
                    w: 100.,
                    h: 200.
                }
            )
        })
        .unwrap();
    let end = draws[start + 1..]
        .iter()
        .position(|draw| matches!(draw, Draw::EndClip))
        .unwrap();
    let footer = &draws[start + 1..start + 1 + end];
    let (x, y, w, h) = footer
        .iter()
        .find_map(|draw| match draw {
            Draw::Image { x, y, w, h, .. } => Some((*x, *y, *w, *h)),
            _ => None,
        })
        .unwrap();
    assert!(x < 36. && y < 0.);
    assert!((x + w - 136.).abs() < 1.);
    assert!(y + h <= bottom + 0.01 && y + h > bottom - 14.);
    let mut engine = TextEngine::default();
    let pixel = |page, engine: &mut TextEngine| {
        let (width, _, pixels) = engine.raster(page, 1.);
        let offset = ((80 * width + 80) * 4) as usize;
        <[u8; 4]>::try_from(&pixels[offset..offset + 4]).unwrap()
    };
    assert_eq!(pixel(&pages[0], &mut engine), [255, 0, 0, 255]);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.black_and_white = true;
    let monochrome = crate::layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pixel(&monochrome[0], &mut engine), [77, 77, 77, 255]);
    assert_eq!(pixel(&pages[0], &mut engine), [255, 0, 0, 255]);
}

#[cfg(test)]
#[test]
fn named_fields_respect_literals_font_names_and_offsets() {
    assert_eq!(
        field_codes(r#"&L&"A&[Page],Bold"&&[Page] &&&[Time]&R&[Path]&[File] &[Tab] &[Date]"#),
        r#"&L&"A&[Page],Bold"&&[Page] &&&T&R&Z&F &A &D"#,
    );
    let fields = Fields {
        page: 3, total: 7, sheet: "売上", file: "a.xls", directory: "",
        date: "2026/12/15", time: "12:30",
    };
    let runs = parse(
        "&C&[シート名] &[PAGE]+2/&[総ページ数] &&[Page] &[不明] &[日付] &[時刻]",
        &fields,
        &Theme::new(None),
    ).unwrap();
    assert_eq!(
        runs[1].iter().map(|r| r.text.as_str()).collect::<String>(),
        "売上 5/7 &[Page] &[不明] 2026/12/15 12:30"
    );
}

#[cfg(test)]
#[test]
fn spreadsheet_numbering_and_header_variants_follow_the_print_scope_after_reload() {
    let mut original = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut original.content else {
        unreachable!()
    };
    let first = &mut sheets[0].print;
    first.fit_width = false;
    first.range = "A1:C1".into();
    first.column_breaks = vec![1, 2];
    first.first_page_number = Some(32_767);
    first.header = "&CODD &[Page]/&[Pages]".into();
    first.header_footer_variants = Some(HeaderFooterVariants {
        different_first: true,
        different_odd_even: true,
        first_header: "&CFIRST &[ページ番号]/&[総ページ数]".into(),
        even_header: "&CEVEN &[Page]/&N".into(),
        ..Default::default()
    });
    let mut next = Sheet::new("続き");
    next.print = first.clone();
    next.print.range = "A1:A1".into();
    next.print.column_breaks.clear();
    next.print.first_page_number = None;
    next.print
        .header_footer_variants
        .as_mut()
        .unwrap()
        .different_first = false;
    next.print
        .header_footer_variants
        .as_mut()
        .unwrap()
        .first_header
        .clear();
    sheets.push(next);
    let mut engine = crate::layout::TextEngine::default();
    let text = |pages: &[crate::layout::Page]| {
        pages
            .iter()
            .map(|page| {
                page.draws
                    .iter()
                    .filter_map(|draw| match draw {
                        crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                        _ => None,
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
    };
    for extension in ["xls", "xlsx"] {
        let path = std::env::temp_dir().join(format!(
            "wxele-print-numbering-{}.{extension}",
            std::process::id(),
        ));
        let mut doc = original.clone();
        crate::formats::save(&mut doc, &path).unwrap();
        let doc = crate::formats::open(&path).unwrap();
        let Content::Sheets(saved) = &doc.content else { unreachable!() };
        assert_eq!(saved[0].print.header, "&CODD &P/&N");
        let variants = saved[0].print.header_footer_variants.as_ref().unwrap();
        assert_eq!(variants.first_header, "&CFIRST &P/&N");
        assert_eq!(variants.even_header, "&CEVEN &P/&N");
        assert_eq!(
            text(&crate::layout::pages(&doc, &mut engine).unwrap()),
            [
                "FIRST 32767/4",
                "EVEN 32768/4",
                "ODD 32769/4",
                "EVEN 32770/4"
            ],
            "{extension}",
        );
        assert_eq!(
            text(
                &crate::layout::pages_for(&doc, &mut engine, crate::layout::PrintScope::Sheet(1))
                    .unwrap()
            ),
            ["ODD 1/1"],
            "{extension}",
        );
        std::fs::remove_file(path).unwrap();
    }
}

#[cfg(test)]
#[test]
fn print_footer_applies_offsets_to_the_generated_page_count() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.footer = "&C&P&+2/&N+2頁 &N-4 &N+無 &N&B終 &0122026".into();
    let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    let text: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(text.contains("3/3頁 -3 1+無 1終 2026"), "{text}");
}

#[cfg(test)]
#[test]
fn spreadsheet_header_ignores_opposing_script_codes_while_a_script_is_active() {
    let fields = Fields {
        page: 1,
        total: 1,
        sheet: "表",
        file: "",
        directory: "",
        date: "",
        time: "",
    };
    let runs = parse(
        "&L&X上&Y付&X標準&Y下付き&C&Y下&X付&Y標準&X上付き&R本文",
        &fields,
        &Theme::new(None),
    )
    .unwrap();
    assert_eq!(
        runs.each_ref().map(|section| section
            .iter()
            .map(|run| (run.text.as_str(), run.script))
            .collect::<Vec<_>>()),
        [
            vec![("上付", 1), ("標準", 0), ("下付き", -1)],
            vec![("下付", -1), ("標準", 0), ("上付き", 1)],
            vec![("本文", 0)],
        ]
    );
}

#[cfg(test)]
#[test]
fn spreadsheet_header_accepts_mixed_case_format_codes() {
    let fields = Fields {
        page: 3,
        total: 8,
        sheet: "表😀",
        file: "資料.xlsx",
        directory: "",
        date: "",
        time: "",
    };
    let theme = Theme::new(None);
    let lower = "&l&b日本語&b &a&c&p+2/&n&r&k007744Tiếng Việt";
    let upper = "&L&B日本語&B &A&C&P+2/&N&R&K007744Tiếng Việt";
    assert_eq!(
        parse(lower, &fields, &theme).unwrap(),
        parse(upper, &fields, &theme).unwrap()
    );

    for localized in [
        "Gras Italique",
        "Fett Kursiv",
        "Negrita Cursiva",
        "Đậm Nghiêng",
    ] {
        let text = format!(r#"&L&"Noto Sans,{localized}"資料&"-,Regular"通常"#);
        let expected = r#"&L&"Noto Sans,Bold Italic"資料&"-,Regular"通常"#;
        assert_eq!(
            parse(&text, &fields, &theme).unwrap(),
            parse(expected, &fields, &theme).unwrap(),
            "{localized}"
        );
    }

    let mut header = String::from("&l&g&c&&g&r&G");
    assert!(has_picture_at(&header, 0));
    assert!(!has_picture_at(&header, 1));
    assert!(remove_pictures_at(&mut header, 0));
    assert_eq!(header, "&l&c&&g&r&G");
    assert!(has_picture_at(&header, 2));
}

#[cfg(test)]
#[test]
fn spreadsheet_footer_omits_unresolved_image_markers_from_print() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.footer = "&C見本&G頁 &P &&G".into();
    let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
    let text: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "見本頁 1 &G");
}

#[cfg(test)]
#[test]
fn print_header_resolves_theme_fonts_without_overriding_explicit_fonts() {
    let mut package = Package::default();
    package.parts.insert(
        "xl/theme/theme1.xml".into(),
        br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
          <a:themeElements><a:fontScheme>
            <a:majorFont><a:latin typeface="Major Latin"/><a:ea typeface="Major EA"/>
              <a:font script="Jpan" typeface="Major Japanese"/>
              <a:font script="Hang" typeface="Major Korean"/>
              <a:font script="Viet" typeface="Major Vietnamese"/>
            </a:majorFont>
            <a:minorFont><a:latin typeface="Minor Latin"/>
              <a:font script="Hans" typeface="Minor Chinese"/>
              <a:font script="Hant" typeface="Minor Traditional"/>
            </a:minorFont>
          </a:fontScheme></a:themeElements>
        </a:theme>"#
            .to_vec(),
    );
    let theme = Theme::new(Some(&package));
    let fields = Fields {
        page: 1,
        total: 1,
        sheet: "中文",
        file: "",
        directory: "",
        date: "",
        time: "",
    };
    let sections = parse(
        "&L&\"+\"A日本語かな한글👩‍💻 Tiếng Vie\u{0323}\u{0302}t café&\"-,Bold\"カナ&C&\"-\"&A&R&\"Named Font\"日本語 tiếng",
        &fields,
        &theme,
    )
    .unwrap();
    let left = &sections[0];
    let fonts: Vec<_> = left
        .iter()
        .map(|run| (run.text.as_str(), run.style.font.as_str()))
        .collect();
    assert_eq!(
        fonts,
        [
            ("A", "Major Latin"),
            ("日本語かな", "Major Japanese"),
            ("한글", "Major Korean"),
            ("👩‍💻 ", "Major Latin"),
            ("Tiếng", "Major Vietnamese"),
            (" ", "Major Latin"),
            ("Vie\u{0323}\u{0302}t", "Major Vietnamese"),
            (" café", "Major Latin"),
            ("カナ", "Major Japanese"),
        ]
    );
    assert!(left.last().unwrap().style.bold);
    assert_eq!(sections[1][0].style.font, "Minor Chinese");
    assert_eq!(sections[2][0].style.font, "Named Font");
    assert_eq!(sections[2][0].text, "日本語 tiếng");
    let sections = parse("&\"+\"𛀁ｶ", &fields, &theme).unwrap();
    assert_eq!(sections[1][0].text, "𛀁ｶ");
    assert_eq!(sections[1][0].style.font, "Major Japanese");
    let sections = parse("&L&\"+\"日本&B語かな&R&\"-\"&A", &fields, &theme).unwrap();
    assert_eq!(sections[0][0].text, "日本");
    assert_eq!(sections[0][0].style.font, "Major Japanese");
    assert_eq!(sections[0][1].text, "語かな");
    assert_eq!(sections[0][1].style.font, "Major Japanese");
    assert!(sections[0][1].style.bold);
    assert_eq!(sections[2][0].style.font, "Minor Chinese");
    let sections = parse("&\"+\"「漢字々」&東京かな。", &fields, &theme).unwrap();
    let runs = &sections[1];
    assert_eq!(runs[0].text, "「漢字々」");
    assert_eq!(runs[0].style.font, "Major Japanese");
    assert_eq!(runs[1].text, "&");
    assert_eq!(runs[1].style.font, "Major Latin");
    assert_eq!(runs[2].text, "東京かな。");
    assert_eq!(runs[2].style.font, "Major Japanese");
    let sections = parse("&\"+\"A︵かな︶﹐👩‍💻", &fields, &theme).unwrap();
    let runs = &sections[1];
    assert_eq!(runs[1].text, "︵かな︶﹐");
    assert_eq!(runs[1].style.font, "Major Japanese");
    assert_eq!(runs[2].text, "👩‍💻");
    assert_eq!(runs[2].style.font, "Major Latin");
    let sections = parse("&\"-\"漢字 ㄏㄢˋ ㄊㄧㄢˉ", &fields, &theme).unwrap();
    let runs = &sections[1];
    assert_eq!(runs[0].text, "漢字");
    assert_eq!(runs[0].style.font, "Minor Traditional");
    assert!(
        runs.iter()
            .any(|run| run.text.contains("ㄏㄢˋ") && run.style.font == "Minor Traditional")
    );
    assert!(
        runs.iter()
            .any(|run| run.text.contains("ㄊㄧㄢˉ") && run.style.font == "Minor Traditional")
    );

    for kind in [
        "粗体 斜体",
        "粗體 斜體",
        "굵게 기울임꼴",
        "Đậm Nghiêng",
        "Đậm Nghiêng",
        "Đa\u{0323}\u{0302}m Nghie\u{0302}ng",
        "굵게 기울임꼴",
    ] {
        let sections = parse(
            &format!("&\"+,{kind}\"한글&\"-,Regular\"한글"),
            &fields,
            &theme,
        )
        .unwrap();
        let runs = &sections[1];
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].style.font, "Major Korean");
        assert!(runs[0].style.bold && runs[0].style.italic, "{kind}");
        assert!(!runs[1].style.bold && !runs[1].style.italic, "{kind}");
    }
}

#[cfg(test)]
#[test]
fn word_header_soft_break_justifies_only_the_final_left_tab_field() {
    use crate::layout::{Draw, TextEngine};
    let mut engine = TextEngine::default();
    for (text, first, last) in [("A\tB C\nD", "B", "C"), ("A\t日本語\nD", "日", "語")] {
        let run = Run {
            text: text.into(),
            style: base_style(),
            script: 0,
            shadow: false,
            outline: false,
        };
        let mut position = |expand, alignment| {
            let stops = [TabStop {
                position: 55.,
                alignment,
                leader: None,
            }];
            let (draws, _, measured, _) = render_wrapped(
                &mut engine,
                std::slice::from_ref(&run),
                180.,
                cosmic_text::Align::Justified,
                WrappedLines {
                    fit_text: false,
                    first_indent: 0.,
                    right_to_left: false,
                    spacing: None,
                    minimum_height: 10.,
                    expand_soft_break: expand,
                    blocked_rows: &[],
                    tabs: TabStops {
                        wrap: cosmic_text::Wrap::WordOrGlyph,
                        custom: &stops,
                        interval: 36.,
                        hanging: false,
                        relax_kinsoku: false,
                        break_latin_words: false,
                        word_decimal: true,
                    },
                },
                &Default::default(),
                &mut Default::default(),
            );
            let positions = ["A", first, last, "D"].map(|value| {
                draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Glyph(glyph) if glyph.unicode == value => Some(glyph.x),
                        _ => None,
                    })
                    .unwrap()
            });
            (positions, measured)
        };
        let (plain, plain_width) = position(false, TabAlignment::Start);
        let (justified, justified_width) = position(true, TabAlignment::Start);
        assert_eq!(
            [plain[0], plain[1], plain[3]],
            [justified[0], justified[1], justified[3]]
        );
        assert!(justified[2] > plain[2] + 30.);
        assert!(plain_width < justified_width);
        assert_eq!(justified_width, 180.);
        assert_eq!(
            position(false, TabAlignment::Center),
            position(true, TabAlignment::Center)
        );
    }
}

#[cfg(test)]
#[test]
fn spreadsheet_header_outline_exports_stroked_searchable_text() {
    use crate::layout::{Draw, Page, TextEngine};
    let fields = Fields {
        page: 1,
        total: 1,
        sheet: "Sheet",
        file: "",
        directory: "",
        date: "",
        time: "",
    };
    let runs = parse("&C&O A&R C&C&O B", &fields, &Theme::new(None)).unwrap();
    assert!(runs[1][0].outline);
    assert!(!runs[1][1].outline && !runs[2][0].outline);
    let mut engine = TextEngine::default();
    let (draws, _) = render(&mut engine, &runs[1], 200., cosmic_text::Align::Center);
    let glyph = draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "A" => Some(glyph),
            _ => None,
        })
        .unwrap();
    assert!(glyph.outline);
    assert!(matches!(
        crate::pdf::glyph_outline::stroked(&engine, glyph),
        Some(Draw::Path {
            fill: None,
            stroke: Some(_),
            ..
        })
    ));
    let path =
        std::env::temp_dir().join(format!("wxele-outline-header-{}.pdf", std::process::id()));
    let page = Page {
        width: 200.,
        height: 70.,
        label: "Header".into(),
        draws,
    };
    crate::pdf::export(&[page], &mut engine, &path).unwrap();
    let pdf = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(pdf.windows(4).any(|bytes| bytes == b"1 Tr"));
    assert!(pdf.windows(6).any(|bytes| bytes == b"<0041>"));
}

#[cfg(test)]
#[test]
fn spreadsheet_header_shadow_toggles_and_leaves_text_as_glyphs() {
    use crate::layout::{Draw, TextEngine};
    let fields = Fields {
        page: 1,
        total: 1,
        sheet: "Sheet",
        file: "",
        directory: "",
        date: "",
        time: "",
    };
    let runs = parse("&L&H A&R B&L&H C", &fields, &Theme::new(None)).unwrap();
    assert!(runs[0][0].shadow);
    assert!(!runs[0][1].shadow && !runs[2][0].shadow);
    let mut engine = TextEngine::default();
    let (draws, height) = render(&mut engine, &runs[0], 200., cosmic_text::Align::Left);
    let shadow = draws
        .iter()
        .position(|draw| {
            matches!(
                draw,
                Draw::Path {
                    fill: Some([128, 128, 128, 255]),
                    ..
                }
            )
        })
        .unwrap();
    let text = draws
        .iter()
        .position(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "A"))
        .unwrap();
    assert!(shadow < text);
    let plain = parse("&L A C", &fields, &Theme::new(None)).unwrap();
    assert_eq!(
        height,
        render(&mut engine, &plain[0], 200., cosmic_text::Align::Left).1
    );
    assert_eq!(
        draws
            .iter()
            .filter(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "A"))
            .count(),
        1
    );
}

#[cfg(test)]
#[test]
fn print_header_theme_tint_accepts_two_and_three_digits_before_unicode() {
    let theme = Theme::new(None);
    let fields = Fields {
        page: 1,
        total: 1,
        sheet: "Sheet1",
        file: "",
        directory: "",
        date: "",
        time: "",
    };
    let short = parse(
        "&C&K04+25日本語😀&K04-20한국어&K123456中文",
        &fields,
        &theme,
    )
    .unwrap();
    let long = parse(
        "&C&K04+025日本語😀&K04-020한국어&K123456中文",
        &fields,
        &theme,
    )
    .unwrap();
    assert_eq!(short, long);
    let runs = &short[1];
    assert_eq!(runs[0].text, "日本語😀");
    assert_eq!(runs[1].text, "한국어");
    assert_ne!(runs[0].style.color, runs[1].style.color);
    assert_eq!(runs[2].style.color, [0x12, 0x34, 0x56]);
    let (draws, _) = render(
        &mut crate::layout::TextEngine::default(),
        runs,
        300.,
        cosmic_text::Align::Center,
    );
    for (text, color) in [
        ("日", runs[0].style.color),
        ("한", runs[1].style.color),
        ("中", runs[2].style.color),
    ] {
        assert!(draws.iter().any(|draw| matches!(draw,
            crate::layout::Draw::Glyph(glyph) if glyph.unicode == text && glyph.color == color
        )));
    }
    let malformed = parse("&C&K04+2日本語", &fields, &theme).unwrap();
    assert_eq!(malformed[1][0].text, "&K04+2日本語");
}

#[cfg(test)]
#[test]
fn print_header_preserves_ampersands_before_unicode_and_line_endings() {
    let fields = Fields {
        page: 2,
        total: 5,
        sheet: "Sheet1",
        file: "",
        directory: "",
        date: "",
        time: "",
    };
    let sections = parse(
        "&L東京 & 大阪&名古屋&&京都&\n&😀&C&P/&N&R末尾&",
        &fields,
        &Theme::new(None),
    )
    .unwrap();
    let [left, center, right] =
        sections.map(|runs| runs.into_iter().map(|run| run.text).collect::<String>());
    assert_eq!(left, "東京 & 大阪&名古屋&京都&\n&😀");
    assert_eq!(center, "2/5");
    assert_eq!(right, "末尾&");
}

#[cfg(test)]
#[test]
fn printed_header_wrap_keeps_combining_marks_with_their_base() {
    use crate::layout::{Draw, TextEngine};

    let style = base_style();
    let width = style.size;
    let run = Run {
        text: "甲 \u{3099}東京".into(),
        style,
        script: 0,
        shadow: false,
        outline: false,
    };
    let (draws, _, _, lines) = render_wrapped(
        &mut TextEngine::default(),
        &[run],
        width,
        cosmic_text::Align::Left,
        WrappedLines {
            fit_text: false,
            first_indent: 0.,
            right_to_left: false,
            spacing: None,
            minimum_height: 0.,
            expand_soft_break: false,
            blocked_rows: &[],
            tabs: TabStops {
                wrap: cosmic_text::Wrap::WordOrGlyph,
                custom: &[],
                interval: 36.,
                hanging: false,
                relax_kinsoku: false,
                break_latin_words: false,
                word_decimal: false,
            },
        },
        &Default::default(),
        &mut Default::default(),
    );
    assert!(lines.len() > 1);
    let line_text: Vec<String> = lines
        .iter()
        .map(|line| {
            draws[line.range.clone()]
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect()
        })
        .collect();
    assert!(
        line_text.iter().any(|text| text.contains(" \u{3099}")),
        "{line_text:?}"
    );
}

#[cfg(test)]
#[test]
fn printed_header_line_separators_match_lf_across_formatting_runs() {
    use crate::layout::{Draw, TextEngine};
    let make_run = |text: &str, size| {
        let mut style = base_style();
        style.size = size;
        Run {
            text: text.into(),
            style,
            script: 0,
            shadow: false,
            outline: false,
        }
    };
    let mut engine = TextEngine::default();
    let layout = |engine: &mut TextEngine, runs: &[Run]| {
        let (draws, height) = render(engine, runs, 240., cosmic_text::Align::Center);
        let glyphs = draws
            .into_iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(g) => Some((g.unicode, g.x, g.y, g.size)),
                _ => None,
            })
            .collect::<Vec<_>>();
        (glyphs, height)
    };
    let expected = layout(
        &mut engine,
        &[make_run("A\n", 11.), make_run("B\nC\n", 14.)],
    );
    let windows = layout(
        &mut engine,
        &[make_run("A\r", 11.), make_run("\nB\r\nC\r", 14.)],
    );
    let unicode = layout(
        &mut engine,
        &[
            make_run("A\u{2028}", 11.),
            make_run("B\u{2029}C\u{2028}", 14.),
        ],
    );
    assert_eq!(windows, expected);
    assert_eq!(unicode, expected);
    assert_eq!(expected.0.len(), 3);
    assert!(expected.0.windows(2).all(|p| p[0].2 < p[1].2));
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    #[test]
    fn recovered_paper_preserves_an_explicit_letter_selection() {
        let mut saved = Sheet::new("帳票");
        saved.print.paper = "Letter".into();
        saved.print.automatic_paper = true;
        let mut recovered = [saved.clone()];
        recovered[0].print.automatic_paper = false;
        let mut raw = serde_json::to_value(&recovered).unwrap();
        restore_legacy_settings(&mut recovered, std::slice::from_ref(&saved), Some(&raw));
        assert!(!recovered[0].print.automatic_paper);

        raw[0]["print"]
            .as_object_mut()
            .unwrap()
            .remove("automatic_paper");
        restore_legacy_settings(&mut recovered, &[saved], Some(&raw));
        assert!(recovered[0].print.automatic_paper);
    }

    #[test]
    fn new_sheet_does_not_inherit_print_settings_from_a_reused_name() {
        let mut saved = Sheet::new("再利用");
        saved.source_part = Some("xl/worksheets/sheet1.xml".into());
        saved.print.copies = 3;
        let mut recovered = [Sheet::new("再利用")];
        let raw = serde_json::json!([{"name":"再利用","source_part":null,"print":{}}]);
        restore_legacy_settings(&mut recovered, std::slice::from_ref(&saved), Some(&raw));
        assert_eq!(recovered[0].print.copies, 1);

        let legacy = serde_json::json!([{"name":"再利用","print":{}}]);
        restore_legacy_settings(&mut recovered, &[saved], Some(&legacy));
        assert_eq!(recovered[0].print.copies, 3);
    }

    #[test]
    fn recovered_print_range_and_break_survive_xlsx_roundtrip() {
        use crate::model::{Content, Document, Kind};
        let mut saved = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut saved.content else {
            unreachable!()
        };
        sheets[0].print.range = "A1:A4".into();
        sheets[0].print.row_breaks = vec![2];
        for row in 1..=4 {
            sheets[0].ensure_cell(row, 1).input = format!("行{row}");
        }
        let saved =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&saved).unwrap()).unwrap();
        let Content::Sheets(source) = &saved.content else {
            unreachable!()
        };
        let mut recovered = saved.clone();
        let Content::Sheets(sheets) = &mut recovered.content else {
            unreachable!()
        };
        sheets[0].print.range.clear();
        sheets[0].print.row_breaks.clear();
        restore_legacy_settings(sheets, source, Some(&serde_json::json!([{"print":{}}])));
        let reopened =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&recovered).unwrap()).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].print.row_breaks, [2]);
        assert_eq!(sheets[0].print.range, source[0].print.range);
        let pages =
            crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);

        let Content::Sheets(sheets) = &mut recovered.content else {
            unreachable!()
        };
        sheets[0].print.range.clear();
        sheets[0].print.row_breaks.clear();
        let raw = serde_json::to_value(&*sheets).unwrap();
        restore_legacy_settings(sheets, source, Some(&raw));
        let reopened =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&recovered).unwrap()).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert!(sheets[0].print.range.is_empty());
        assert!(sheets[0].print.row_breaks.is_empty());
        let pages =
            crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
    }

    #[test]
    fn old_header_flags_follow_source_part_and_explicit_recovery_values_win() {
        let mut saved = Sheet::new("Old");
        saved.source_part = Some("xl/worksheets/s.xml".into());
        saved.print.black_and_white = true;
        saved.print.draft = true;
        saved.print.print_dpi = [Some(600), Some(300)];
        saved.print.copies = 3;
        saved.print.print_notes = crate::model::PrintNotes::AtEnd;
        saved.print.errors = crate::model::PrintErrors::Blank;
        saved.print.custom_paper = Some([500., 700.]);
        saved.print.first_page_number = Some(7);
        saved.print.repeat_rows = "$1:$2".into();
        saved.print.unsupported_legacy_print_range = Some("Print_Area".into());
        saved.print.repeat_columns = "$A:$B".into();
        saved.print.print_title_formula = Some("Old!$1:$2".into());
        saved.print.column_breaks = vec![5];
        let partial = crate::model::PartialPageBreak {
            position: 6,
            first: 2,
            last: 4,
        };
        saved.print.partial_row_breaks.push(partial);
        saved.print.partial_column_breaks.push(partial);
        saved.chart_sheet_print = Some(saved.print.clone());
        saved.xls_chart_print_size = XlsChartPrintSize::Actual;
        let mut chart: Chart =
            serde_json::from_value(serde_json::json!({"kind":"棒","range":"A1:B2","title":"比較"}))
                .unwrap();
        chart.anchor = Some(DrawingAnchor::Absolute {
            x: 0.,
            y: 0.,
            width: 240.,
            height: 100.,
        });
        saved.charts.push(chart);
        saved.print.header_scale_with_doc = false;
        saved.print.header_align_with_margins = false;
        saved.print.header_footer_variants = Some(crate::model::HeaderFooterVariants {
            different_first: true,
            different_odd_even: true,
            first_header: "先頭".into(),
            even_footer: "偶数".into(),
            ..Default::default()
        });
        let mut recovered = saved.clone();
        recovered.name = "Renamed".into();
        recovered.print.black_and_white = false;
        recovered.print.draft = false;
        recovered.print.print_dpi = [None; 2];
        recovered.print.copies = 1;
        recovered.print.print_notes = crate::model::PrintNotes::None;
        recovered.print.errors = crate::model::PrintErrors::Displayed;
        recovered.print.custom_paper = None;
        recovered.print.first_page_number = None;
        recovered.print.repeat_rows.clear();
        recovered.print.unsupported_legacy_print_range = None;
        recovered.print.repeat_columns.clear();
        recovered.print.print_title_formula = None;
        assert!(serde_json::to_value(&recovered.print).unwrap()["print_title_formula"].is_null());
        recovered.print.column_breaks.clear();
        recovered.print.partial_row_breaks.clear();
        recovered.print.partial_column_breaks.clear();
        recovered.page_break_xml.insert("colBreaks".into(), None);
        assert_eq!(
            serde_json::to_value(&recovered.print).unwrap()["partial_row_breaks"],
            serde_json::json!([])
        );
        recovered.chart_sheet_print = None;
        recovered.xls_chart_print_size = XlsChartPrintSize::Proportional;
        recovered.charts[0].anchor = None;
        recovered.print.header_scale_with_doc = true;
        recovered.print.header_align_with_margins = true;
        recovered.print.header_footer_variants = None;
        let mut sheets = vec![recovered.clone()];
        let mut same_name = Sheet::new("Renamed");
        same_name.print.copies = 9;
        restore_legacy_settings(
            &mut sheets,
            &[same_name, saved.clone()],
            Some(&serde_json::json!([{"print":{}}])),
        );
        assert!(
            !sheets[0].print.header_scale_with_doc && !sheets[0].print.header_align_with_margins
        );
        assert!(sheets[0].print.black_and_white);
        assert_eq!(
            sheets[0].print.header_footer_variants,
            saved.print.header_footer_variants
        );
        assert!(sheets[0].print.draft);
        assert_eq!(sheets[0].print.print_dpi, [Some(600), Some(300)]);
        assert_eq!(sheets[0].print.copies, 3);
        assert_eq!(sheets[0].print.print_notes, crate::model::PrintNotes::AtEnd);
        assert_eq!(sheets[0].print.errors, crate::model::PrintErrors::Blank);
        assert_eq!(sheets[0].print.custom_paper, Some([500., 700.]));
        assert_eq!(sheets[0].print.first_page_number, Some(7));
        assert_eq!(sheets[0].print.repeat_rows, "$1:$2");
        assert_eq!(
            sheets[0].print.unsupported_legacy_print_range.as_deref(),
            Some("Print_Area")
        );
        assert_eq!(sheets[0].print.repeat_columns, "$A:$B");
        assert_eq!(
            sheets[0].print.print_title_formula.as_deref(),
            Some("Old!$1:$2")
        );
        assert_eq!(sheets[0].print.column_breaks, [5]);
        assert_eq!(sheets[0].print.partial_row_breaks, [partial]);
        assert!(sheets[0].print.partial_column_breaks.is_empty());
        assert_eq!(sheets[0].chart_sheet_print.as_ref().unwrap().copies, 3);
        assert_eq!(sheets[0].xls_chart_print_size, XlsChartPrintSize::Actual);
        assert_eq!(sheets[0].charts[0].anchor, saved.charts[0].anchor);
        let mut sheets = vec![recovered];
        restore_legacy_settings(
            &mut sheets,
            &[saved],
            Some(
                &serde_json::json!([{"xls_chart_print_size":"Proportional","print":{
                    "header_scale_with_doc":true,"black_and_white":false,
                        "draft":false,"print_dpi":[null,null],"copies":1,
                        "custom_paper":null,"first_page_number":null,
                        "repeat_rows":"","column_breaks":[],"partial_row_breaks":[],
                        "range":"","header_footer_variants":null,
                        "print_notes":"None","errors":"Displayed"
                }}]),
            ),
        );
        assert!(sheets[0].print.header_scale_with_doc);
        assert!(!sheets[0].print.header_align_with_margins);
        assert!(!sheets[0].print.black_and_white);
        assert!(sheets[0].print.header_footer_variants.is_none());
        assert!(!sheets[0].print.draft);
        assert_eq!(sheets[0].print.print_dpi, [None; 2]);
        assert_eq!(sheets[0].print.copies, 1);
        assert_eq!(
            sheets[0].xls_chart_print_size,
            XlsChartPrintSize::Proportional
        );
        assert!(sheets[0].charts[0].anchor.is_none());
        assert_eq!(sheets[0].print.print_notes, crate::model::PrintNotes::None);
        assert_eq!(sheets[0].print.errors, crate::model::PrintErrors::Displayed);
        assert_eq!(sheets[0].print.custom_paper, None);
        assert_eq!(sheets[0].print.first_page_number, None);
        assert!(sheets[0].print.repeat_rows.is_empty());
        assert!(sheets[0].print.unsupported_legacy_print_range.is_none());
        assert!(sheets[0].print.repeat_columns.is_empty());
        assert!(sheets[0].print.print_title_formula.is_none());
        assert!(sheets[0].print.column_breaks.is_empty());
        assert!(sheets[0].print.partial_row_breaks.is_empty());
    }
}
