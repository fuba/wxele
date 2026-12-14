//! Spreadsheet date/time display. Calculation epochs are a separate concern.
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, Timelike};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum DateSystem {
    #[default]
    Excel1900,
    Excel1904,
}

impl DateSystem {
    pub(crate) fn convert_serial(self, serial: f64, target: Self) -> Option<f64> {
        if !serial.is_finite() {
            return None;
        }
        if self == target {
            return Some(serial);
        }
        if !(0. ..3_000_000.).contains(&serial) {
            return None;
        }
        let days = serial.floor();
        let date = self.civil_date(days as i64)?;
        Some(target.serial(date)? + (serial - days))
    }

    pub(crate) fn civil_date(self, days: i64) -> Option<NaiveDate> {
        match self {
            Self::Excel1900 => excel1900_date(days),
            Self::Excel1904 => {
                NaiveDate::from_ymd_opt(1904, 1, 1)?.checked_add_signed(Duration::try_days(days)?)
            }
        }
    }

    pub(crate) fn serial(self, date: NaiveDate) -> Option<f64> {
        match self {
            Self::Excel1900 => excel1900_serial(date),
            Self::Excel1904 => {
                let epoch = NaiveDate::from_ymd_opt(1904, 1, 1)?;
                (date >= epoch && date.year() <= 9999)
                    .then_some(date.signed_duration_since(epoch).num_days() as f64)
            }
        }
    }

    pub(crate) fn add_calendar_months(self, serial: f64, months: u32) -> Option<f64> {
        let bounds = match self {
            Self::Excel1900 => 1. ..2_958_466.,
            Self::Excel1904 => 0. ..2_957_004.,
        };
        if !bounds.contains(&serial) {
            return None;
        }
        let (start, day) = if self == Self::Excel1900 && serial.floor() == 60. {
            (NaiveDate::from_ymd_opt(1900, 2, 1)?, 29)
        } else {
            let date = self.civil_date(serial.floor() as i64)?;
            (date.with_day(1)?, date.day())
        };
        let month = start.checked_add_months(chrono::Months::new(months))?;
        let shifted =
            if self == Self::Excel1900 && month.year() == 1900 && month.month() == 2 && day >= 29 {
                60.
            } else {
                let date = (1..=day).rev().find_map(|day| month.with_day(day))?;
                self.serial(date)?
            };
        Some(shifted + serial.fract())
    }
}

pub(crate) fn iso_cell(value: &str) -> Option<(f64, &'static str)> {
    iso_cell_in(value, DateSystem::Excel1900)
}

pub(crate) fn iso_cell_in(value: &str, system: DateSystem) -> Option<(f64, &'static str)> {
    let (date, seconds, format) = if let Ok(date) = NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        (date, 0., "yyyy-mm-dd")
    } else {
        let timestamp = iso_datetime(value)?;
        let nanos = timestamp.nanosecond();
        if nanos >= 1_000_000_000 {
            return None;
        }
        let seconds = f64::from(timestamp.num_seconds_from_midnight()) + f64::from(nanos) / 1e9;
        let format = if nanos == 0 {
            "yyyy-mm-dd hh:mm:ss"
        } else {
            "yyyy-mm-dd hh:mm:ss.000"
        };
        (timestamp.date(), seconds, format)
    };
    let day = system.serial(date)?;
    // Adding a time near midnight to a large serial can round to the next day.
    let serial = (day + seconds / 86400.).min((day + 1.).next_down());
    Some((serial, format))
}

pub(crate) fn iso_datetime(value: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f")
        .ok()
        .or_else(|| {
            DateTime::parse_from_rfc3339(value)
                .ok()
                .map(|time| time.naive_utc())
        })
        .or_else(|| {
            NaiveDate::parse_from_str(value, "%Y-%m-%d")
                .ok()?
                .and_hms_opt(0, 0, 0)
        })
}

pub(crate) fn iso_timestamp_from_serial(serial: f64, system: DateSystem) -> Option<String> {
    if !serial.is_finite() || !(0. ..=3_000_000.).contains(&serial) {
        return None;
    }
    let days = serial.floor() as i64;
    if system == DateSystem::Excel1900 && days <= 60 && matches!(days, 0 | 60) {
        return None;
    }
    let date = system.civil_date(days)?;
    if !(1900..=9999).contains(&date.year()) {
        return None;
    }
    const NANOS_PER_DAY: i64 = 86_400_000_000_000;
    // A subnanosecond fraction before midnight still belongs to the source day.
    let nanos = ((serial.fract() * NANOS_PER_DAY as f64).round() as i64).min(NANOS_PER_DAY - 1);
    let datetime = date
        .and_hms_opt(0, 0, 0)?
        .checked_add_signed(Duration::nanoseconds(nanos))?;
    Some(datetime.format("%Y-%m-%dT%H:%M:%S%.f").to_string())
}

#[test]
fn iso_timestamp_preserves_the_day_immediately_before_midnight() {
    for (system, midnight, previous_day) in [
        (DateSystem::Excel1900, 2_f64, "1900-01-01"),
        (DateSystem::Excel1904, 1_f64, "1904-01-01"),
    ] {
        let timestamp = iso_timestamp_from_serial(midnight.next_down(), system).unwrap();
        assert_eq!(timestamp, format!("{previous_day}T23:59:59.999999999"));
        assert!(iso_cell_in(&timestamp, system).unwrap().0 < midnight);
    }
    let (serial, _) = iso_cell("2024-01-01T23:59:59.999999999").unwrap();
    let (midnight, _) = iso_cell("2024-01-02").unwrap();
    assert_eq!(serial, midnight.next_down());
}

pub(crate) fn excel1900_serial(date: NaiveDate) -> Option<f64> {
    if !(1900..=9999).contains(&date.year()) {
        return None;
    }
    let base = NaiveDate::from_ymd_opt(1899, 12, 31)?;
    let leap_day = i64::from(date >= NaiveDate::from_ymd_opt(1900, 3, 1)?);
    Some((date.signed_duration_since(base).num_days() + leap_day) as f64)
}

pub(crate) fn excel1900_date(days: i64) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(1899, 12, 31)?
        .checked_add_signed(Duration::days(days - i64::from(days > 60)))
}

pub(crate) fn serial_month(serial: f64, system: DateSystem) -> Option<u32> {
    let bounds = match system {
        DateSystem::Excel1900 => 1. ..2_958_466.,
        DateSystem::Excel1904 => 0. ..2_957_004.,
    };
    if !bounds.contains(&serial) {
        return None;
    }
    let days = serial.floor() as i64;
    if system == DateSystem::Excel1900 && days == 60 {
        return Some(2);
    }
    Some(system.civil_date(days)?.month())
}

#[derive(Debug)]
enum Token {
    Literal(String),
    Field(char, usize),
    Elapsed(char, usize),
    Fraction(usize),
    AmPm(bool),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Locale {
    English,
    Japanese,
    JapaneseGannen,
}

fn tokens(format: &str) -> Option<(Vec<Token>, Option<Locale>)> {
    let chars = format.chars().collect::<Vec<_>>();
    let mut out = vec![];
    let mut locale = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '"' => {
                i += 1;
                let start = i;
                while i < chars.len() && chars[i] != '"' {
                    i += 1;
                }
                if i == chars.len() {
                    return None;
                }
                out.push(Token::Literal(chars[start..i].iter().collect()));
                i += 1;
            }
            '\\' => {
                i += 1;
                out.push(Token::Literal(chars.get(i)?.to_string()));
                i += 1;
            }
            '_' | '*' => {
                chars.get(i + 1)?;
                out.push(Token::Literal(" ".into()));
                i += 2;
            }
            '[' => {
                i += 1;
                let start = i;
                while i < chars.len() && chars[i] != ']' {
                    i += 1;
                }
                if i == chars.len() {
                    return None;
                }
                let tag = chars[start..i]
                    .iter()
                    .collect::<String>()
                    .to_ascii_lowercase();
                i += 1;
                if tag.chars().all(|c| c == 'h')
                    || tag.chars().all(|c| c == 'm')
                    || tag.chars().all(|c| c == 's')
                {
                    out.push(Token::Elapsed(tag.chars().next()?, tag.len()));
                } else {
                    match tag.as_str() {
                        "$-409" | "$-en-us" => locale = Some(Locale::English),
                        "$-411" | "$-ja-jp" => locale = Some(Locale::Japanese),
                        "$-ja-jp-x-gannen" => locale = Some(Locale::JapaneseGannen),
                        "black" | "blue" | "cyan" | "green" | "magenta" | "red" | "white"
                        | "yellow" => {}
                        _ => return None,
                    }
                }
            }
            '.' if matches!(
                out.last(),
                Some(Token::Field('s', _) | Token::Elapsed('s', _))
            ) =>
            {
                i += 1;
                let start = i;
                while i < chars.len() && chars[i] == '0' {
                    i += 1;
                }
                let n = i - start;
                if n == 0 || n > 9 {
                    return None;
                }
                out.push(Token::Fraction(n));
            }
            _ => {
                let rest = chars[i..]
                    .iter()
                    .take(5)
                    .collect::<String>()
                    .to_ascii_lowercase();
                if rest.starts_with("am/pm") || rest.starts_with("a/p") {
                    let short = rest.starts_with("a/p");
                    out.push(Token::AmPm(short));
                    i += if short { 3 } else { 5 };
                } else if matches!(
                    c.to_ascii_lowercase(),
                    'y' | 'm' | 'd' | 'h' | 's' | 'a' | 'g' | 'e'
                ) {
                    let field = c.to_ascii_lowercase();
                    let start = i;
                    while i < chars.len() && chars[i].to_ascii_lowercase() == field {
                        i += 1;
                    }
                    let n = i - start;
                    let valid = match field {
                        'y' => matches!(n, 1 | 2 | 4),
                        'm' => n <= 5,
                        'd' => n <= 4,
                        'a' => matches!(n, 3 | 4),
                        'g' => n <= 3,
                        _ => n <= 2,
                    };
                    if !valid {
                        return None;
                    }
                    out.push(Token::Field(field, n));
                } else if c.is_ascii_alphabetic()
                    || matches!(c, '0'..='9' | '#' | '?' | '@' | '%' | '*' | '_' | ';')
                {
                    return None;
                } else {
                    out.push(Token::Literal(c.to_string()));
                    i += 1;
                }
            }
        }
    }
    out.iter()
        .any(|t| matches!(t, Token::Field(..) | Token::Elapsed(..)))
        .then_some((out, locale))
}

/// Returns None for non-date or unsupported formats, retaining the caller's
/// ordinary numeric formatting path. Does not modify the stored serial value.
pub fn format_date(value: f64, format: &str, system: DateSystem) -> Option<String> {
    let (tokens, locale) = tokens(format)?;
    if !value.is_finite() {
        return None;
    }
    if value < 0. {
        return Some("####".into());
    }
    if value > 3_000_000. {
        return Some("####".into());
    }
    let precision = tokens
        .iter()
        .filter_map(|t| {
            if let Token::Fraction(n) = t {
                Some(*n)
            } else {
                None
            }
        })
        .max()
        .unwrap_or(0);
    let factor = 10u64.pow(precision as u32);
    let seconds_shown = tokens
        .iter()
        .any(|t| matches!(t, Token::Field('s', _) | Token::Elapsed('s', _)));
    let mut days = value.floor() as i64;
    let fractional_ticks = value.fract() * 86400. * factor as f64;
    let ticks = if seconds_shown {
        fractional_ticks.round()
    } else {
        (fractional_ticks + value.abs().max(1.) * f64::EPSILON * 86400. * factor as f64 * 2.)
            .floor()
    } as u64;
    let day_ticks = 86400 * factor;
    days += (ticks / day_ticks) as i64;
    let ticks = ticks % day_ticks;
    let seconds = ticks / factor;
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let (year, month, day, weekday) = if system == DateSystem::Excel1900 && days == 60 {
        (1900, 2, 29, 3)
    } else if system == DateSystem::Excel1900 && days == 0 {
        (1900, 1, 0, 6)
    } else {
        let date = system.civil_date(days)?;
        if date.year() > 9999 {
            return Some("####".into());
        }
        let weekday = if system == DateSystem::Excel1900 {
            ((days + 6) % 7) as usize
        } else {
            date.weekday().num_days_from_sunday() as usize
        };
        (date.year(), date.month(), date.day(), weekday)
    };
    let months = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let weekdays = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    let japanese = match locale {
        Some(Locale::Japanese | Locale::JapaneseGannen) => true,
        Some(Locale::English) => false,
        None => tokens
            .iter()
            .any(|token| matches!(token, Token::Field('g', _))),
    };
    let era = ERAS
        .into_iter()
        .find(|&(start, _)| (year, month, day) >= start);
    let jp_weekdays = ["日", "月", "火", "水", "木", "金", "土"];
    let twelve = tokens.iter().any(|t| matches!(t, Token::AmPm(_)));
    let padded = |n: u64, width: usize| format!("{n:0width$}");
    let mut out = String::new();
    for (i, token) in tokens.iter().enumerate() {
        let text = match token {
            Token::Literal(s) => s.clone(),
            Token::Fraction(n) => format!(".{}", padded(ticks % factor, *n)),
            Token::AmPm(short) => if hour < 12 {
                if *short { "A" } else { "AM" }
            } else if *short {
                "P"
            } else {
                "PM"
            }
            .into(),
            Token::Elapsed(c, n) => padded(
                days as u64
                    * match c {
                        'h' => 24,
                        'm' => 1440,
                        _ => 86400,
                    }
                    + match c {
                        'h' => hour,
                        'm' => seconds / 60,
                        _ => seconds,
                    },
                *n,
            ),
            Token::Field(c, n) => match c {
                'g' if japanese => era?.1[*n - 1].into(),
                'e' if japanese => {
                    let era_year = year - era?.0.0 + 1;
                    if era_year == 1 && locale == Some(Locale::JapaneseGannen) {
                        "元".into()
                    } else {
                        padded(era_year as u64, *n)
                    }
                }
                'e' => format!("{year:04}"),
                'y' => {
                    if *n <= 2 {
                        padded((year % 100) as u64, 2)
                    } else {
                        format!("{year:04}")
                    }
                }
                'm' => {
                    if is_minute_field(&tokens, i, *n) {
                        padded(minute, *n)
                    } else {
                        match n {
                            1 | 2 => padded(month as u64, *n),
                            3 | 4 if japanese => format!("{month}月"),
                            5 if japanese => month.to_string(),
                            3 => months[month as usize - 1][..3].into(),
                            4 => months[month as usize - 1].into(),
                            _ => months[month as usize - 1][..1].into(),
                        }
                    }
                }
                'd' => match n {
                    1 | 2 => padded(day as u64, *n),
                    3 if japanese => jp_weekdays[weekday].into(),
                    4 if japanese => format!("{}曜日", jp_weekdays[weekday]),
                    3 => weekdays[weekday][..3].into(),
                    _ => weekdays[weekday].into(),
                },
                'a' => {
                    if *n == 3 {
                        jp_weekdays[weekday].into()
                    } else {
                        format!("{}曜日", jp_weekdays[weekday])
                    }
                }
                'h' => padded(
                    if twelve {
                        if hour % 12 == 0 { 12 } else { hour % 12 }
                    } else {
                        hour
                    },
                    *n,
                ),
                's' => padded(second, *n),
                _ => return None,
            },
        };
        out.push_str(&text);
    }
    Some(out)
}

fn is_minute_field(tokens: &[Token], index: usize, width: usize) -> bool {
    let field = |token: &Token| match token {
        Token::Field(c, _) | Token::Elapsed(c, _) => Some(*c),
        _ => None,
    };
    width <= 2
        && (tokens[..index].iter().rev().find_map(field) == Some('h')
            || tokens[index + 1..].iter().find_map(field) == Some('s'))
}

pub(crate) fn is_time_format(format: &str) -> bool {
    !is_calendar_format(format) && tokens(format).is_some_and(|(tokens, _)| {
        tokens.iter().any(|t| matches!(t, Token::Field('h' | 's', _) | Token::Elapsed(..)))
    })
}

// Keep clock entry separate from date import: identifiers in CSV and
// existing text cells must not change type merely because they contain ':'.
pub(crate) fn typed_time(input: &str) -> Option<(String, String)> {
    parse_time_entry(input, false)
}

pub(crate) fn elapsed_format(format: &str) -> bool {
    tokens(format).is_some_and(|(tokens, _)| {
        tokens.iter().any(|t| matches!(t, Token::Elapsed(..)))
    })
}

pub(crate) fn parse_time_entry(input: &str, elapsed: bool) -> Option<(String, String)> {
    let text: String = input.trim().chars().map(|ch| match ch {
        '０'..='９' | '：' => char::from_u32(ch as u32 - 0xfee0).unwrap(),
        _ => ch,
    }).collect();
    let mut fields = text.split(':');
    let hour = fields.next()?;
    let minute = fields.next()?;
    let second = fields.next();
    if fields.next().is_some() || hour.is_empty() || hour.len() > if elapsed { 4 } else { 2 }
        || minute.len() != 2 || second.is_some_and(|s| s.len() != 2)
        || !text.bytes().all(|b| b.is_ascii_digit() || b == b':')
    {
        return None;
    }
    let hours: u32 = hour.parse().ok()?;
    if (hours >= 24 && !elapsed) || (hour.len() > 2 && hour.starts_with('0')) {
        return None;
    }
    let time = chrono::NaiveTime::from_hms_opt(
        0, minute.parse().ok()?, second.unwrap_or("00").parse().ok()?,
    )?;
    let serial = f64::from(hours * 3600 + time.num_seconds_from_midnight()) / 86400.;
    let format = match (hours >= 24, second.is_some()) {
        (true, true) => "[h]:mm:ss",
        (true, false) => "[h]:mm",
        (false, true) => "hh:mm:ss",
        (false, false) => "hh:mm",
    };
    Some((serial.to_string(), format.into()))
}

pub(crate) fn is_calendar_format(format: &str) -> bool {
    tokens(format).is_some_and(|(tokens, _)| {
        tokens.iter().enumerate().any(|(index, token)| match token {
            Token::Field('y' | 'd' | 'e' | 'g' | 'a', _) => true,
            Token::Field('m', width) => !is_minute_field(&tokens, index, *width),
            _ => false,
        })
    })
}

const ERAS: [((i32, u32, u32), [&str; 3]); 5] = [
    ((2019, 5, 1), ["R", "令", "令和"]),
    ((1989, 1, 8), ["H", "平", "平成"]),
    ((1926, 12, 25), ["S", "昭", "昭和"]),
    ((1912, 7, 30), ["T", "大", "大正"]),
    ((1868, 10, 23), ["M", "明", "明治"]),
];

/// Require an unambiguous year and never interpret a plain identifier as a date.
pub(crate) fn imported_date(text: &str, system: DateSystem) -> Option<(String, String)> {
    static DATE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let pattern = DATE.get_or_init(|| regex::Regex::new(
        r"^([0-9]{4}|(?:令和|平成|昭和|大正|明治)(?:元|[0-9]{1,2}))([年./-])([0-9]{1,2})([月./-])([0-9]{1,2})(日?)(?:[ T]([0-9]{1,2}):([0-9]{2})(?::([0-9]{2}))?)?$"
    ).unwrap());
    let text: String = text
        .trim()
        .chars()
        .map(|ch| match ch {
            '０'..='９' | '／' | '－' | '．' | '：' => {
                char::from_u32(ch as u32 - 0xfee0).unwrap()
            }
            '　' => ' ',
            _ => ch,
        })
        .collect();
    let m = pattern.captures(&text)?;
    let month = m[3].parse().ok()?;
    let day = m[5].parse().ok()?;
    let (year, mut format) = if &m[2] == "年" {
        if &m[4] != "月" || &m[6] != "日" {
            return None;
        }
        if let Some((start, names)) = ERAS.iter().find(|(_, names)| m[1].starts_with(names[2])) {
            let suffix = m[1].strip_prefix(names[2])?;
            let n: i32 = if suffix == "元" {
                1
            } else {
                suffix.parse().ok()?
            };
            let year = start.0 + n - 1;
            let actual = ERAS.iter().find(|(d, _)| (year, month, day) >= *d)?;
            if actual.0 != *start {
                return None;
            }
            (year, r#"[$-ja-JP-x-gannen]ggge"年"m"月"d"日""#.to_owned())
        } else {
            (m[1].parse().ok()?, r#"yyyy"年"m"月"d"日""#.to_owned())
        }
    } else {
        if m[2] != m[4] || !m[6].is_empty() {
            return None;
        }
        let sep = &m[2];
        (m[1].parse().ok()?, format!("yyyy{sep}mm{sep}dd"))
    };
    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    let mut value = system.serial(date)?;
    if let Some(hour) = m.get(7) {
        let seconds = m.get(9).map_or(Some(0), |s| s.as_str().parse().ok())?;
        let time = date.and_hms_opt(hour.as_str().parse().ok()?, m[8].parse().ok()?, seconds)?;
        value += f64::from(time.num_seconds_from_midnight()) / 86400.;
        format.push_str(if m.get(9).is_some() {
            " hh:mm:ss"
        } else {
            " hh:mm"
        });
    }
    Some((value.to_string(), format))
}

#[test]
fn imported_dates_respect_epochs_eras_and_leap_days() {
    use DateSystem::*;
    for raw in [
        "2023/2/29",
        "1900/2/29",
        "令和元年4月30日",
        "平成31年5月1日",
        "昭和64年1月8日",
        "20270101",
        "01/02/03",
        "2026/3-4",
        "2024/1/1 24:00",
        "2024年5月1",
        "2026-04-01T00:00Z",
    ] {
        assert!(imported_date(raw, Excel1900).is_none(), "{raw}");
    }
    assert!(imported_date("1903-12-31", Excel1904).is_none());
    for (raw, expected) in [
        ("令和元年5月1日", "令和元年5月1日"),
        ("平成３１年４月３０日", "平成31年4月30日"),
        ("２０２４／２／２９　９：３０", "2024/02/29 09:30"),
        ("2026-04-01T13:05:30", "2026-04-01 13:05:30"),
        ("2026年4月1日", "2026年4月1日"),
    ] {
        let check = |system| {
            let (n, code) = imported_date(raw, system).unwrap();
            let value = n.parse().unwrap();
            assert_eq!(
                format_date(value, &code, system).as_deref(),
                Some(expected),
                "{raw}"
            );
            value
        };
        assert_eq!(check(Excel1900) - check(Excel1904), 1462.);
    }
}
