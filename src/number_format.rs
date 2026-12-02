//! Selects Excel numeric/text sections before rendering a single section.
pub(crate) fn builtin(id: u32) -> &'static str {
    match id {
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        5 => r##""$"#,##0_);("$"#,##0)"##,
        6 => r##""$"#,##0_);[Red]("$"#,##0)"##,
        7 => r##""$"#,##0.00_);("$"#,##0.00)"##,
        8 => r##""$"#,##0.00_);[Red]("$"#,##0.00)"##,
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 => "mm-dd-yy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "m/d/yy h:mm",
        37 => "#,##0_);(#,##0)",
        38 => "#,##0_);[Red](#,##0)",
        39 => "#,##0.00_);(#,##0.00)",
        40 => "#,##0.00_);[Red](#,##0.00)",
        41 => r#"_(* #,##0_);_(* (#,##0);_(* "-"_);_(@_)"#,
        42 => r#"_("$"* #,##0_);_("$"* (#,##0);_("$"* "-"_);_(@_)"#,
        43 => r#"_(* #,##0.00_);_(* (#,##0.00);_(* "-"??_);_(@_)"#,
        44 => r#"_("$"* #,##0.00_);_("$"* (#,##0.00);_("$"* "-"??_);_(@_)"#,
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mmss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => "General",
    }
}
fn sections(format: &str) -> Option<Vec<&str>> {
    let (mut quoted, mut escaped, mut bracket) = (false, false, false);
    let mut start = 0;
    let mut out = vec![];
    for (i, c) in format.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if bracket {
            bracket = c != ']';
            continue;
        }
        if c == '\\' || (!quoted && matches!(c, '_' | '*')) {
            escaped = true;
            continue;
        }
        if c == '"' {
            quoted = !quoted;
        }
        if quoted {
            continue;
        }
        match c {
            '[' => bracket = true,
            ';' => {
                out.push(&format[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if quoted || escaped || bracket {
        return None;
    }
    out.push(&format[start..]);
    (out.len() <= 4).then_some(out)
}
type Condition = (String, f64);
fn condition(section: &str) -> Option<(String, Option<Condition>)> {
    let mut result = String::new();
    let mut found = None;
    let mut rest = section;
    while rest.starts_with('[') {
        let end = rest.find(']')?;
        let tag = &rest[1..end];
        if let Some(op) = ["<=", ">=", "<>", "<", ">", "="]
            .into_iter()
            .find(|op| tag.starts_with(op))
        {
            if found.is_some() {
                return None;
            }
            let value = tag[op.len()..]
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())?;
            found = Some((op.into(), value));
        } else {
            result.push_str(&rest[..=end]);
        }
        rest = &rest[end + 1..];
    }
    result.push_str(rest);
    Some((result, found))
}
fn matches(value: f64, (op, rhs): &Condition) -> bool {
    match op.as_str() {
        "<" => value < *rhs,
        "<=" => value <= *rhs,
        ">" => value > *rhs,
        ">=" => value >= *rhs,
        "=" => value == *rhs,
        "<>" => value != *rhs,
        _ => false,
    }
}
/// Decimal display rounding from the shortest decimal representation. This
/// avoids binary ties-to-even and 1.005 * 100 falling just below 100.5.
pub(crate) fn round_display(value: f64, places: i32) -> f64 {
    if !value.is_finite() || value == 0. {
        return value;
    }
    let repr = value.abs().to_string();
    let point = repr.find('.').unwrap_or(repr.len()) as i32;
    let mut digits = repr.bytes().filter(|b| *b != b'.').collect::<Vec<_>>();
    let cut = point + places;
    if cut < 0 {
        return 0.;
    }
    let cut = cut as usize;
    if cut >= digits.len() {
        return value;
    }
    let up = digits[cut] >= b'5';
    digits.truncate(cut);
    if up {
        let mut carry = true;
        for digit in digits.iter_mut().rev() {
            if *digit < b'9' {
                *digit += 1;
                carry = false;
                break;
            }
            *digit = b'0';
        }
        if carry {
            digits.insert(0, b'1');
        }
    }
    if digits.is_empty() {
        return 0.;
    }
    let decimal = format!(
        "{}e{}",
        String::from_utf8(digits).unwrap_or_default(),
        -places
    );
    decimal
        .parse::<f64>()
        .map(|n| n.copysign(value))
        .unwrap_or(value)
}
fn selected_numeric(value: f64, format: &str) -> Result<Option<(String, f64)>, ()> {
    let Some(parts) = sections(format) else {
        return Err(());
    };
    let Some(parsed) = parts
        .iter()
        .take(3)
        .map(|s| condition(s))
        .collect::<Option<Vec<_>>>()
    else {
        return Err(());
    };
    let conditional = parsed.iter().any(|(_, c)| c.is_some());
    let selected = if conditional {
        if parsed.get(2).is_some_and(|(_, c)| c.is_some()) {
            return Err(());
        }
        parsed
            .iter()
            .enumerate()
            .find(|(i, (_, c))| {
                c.as_ref().map_or_else(
                    || {
                        if *i == 0 && parsed.get(1).is_some_and(|(_, c)| c.is_some()) {
                            if parsed.len() > 2 {
                                value > 0.
                            } else {
                                value >= 0.
                            }
                        } else {
                            true
                        }
                    },
                    |c| matches(value, c),
                )
            })
            .map(|(_, (code, condition))| {
                let negative_section = condition
                    .as_ref()
                    .is_some_and(|(op, limit)| *limit == 0. && matches!(op.as_str(), "<" | "<="));
                (
                    code.as_str(),
                    if negative_section { value.abs() } else { value },
                )
            })
    } else {
        let index = if value < 0. && parsed.len() > 1 {
            1
        } else if value == 0. && parsed.len() > 2 {
            2
        } else {
            0
        };
        parsed
            .get(index)
            .map(|(code, _)| (code.as_str(), if index == 1 { value.abs() } else { value }))
    };
    Ok(selected.map(|(code, value)| (code.into(), value)))
}

/// The value to use when compacting a General section to fit the cell.
pub(crate) fn general_section_value(value: f64, format: &str) -> Option<f64> {
    if format.eq_ignore_ascii_case("General") {
        return Some(value);
    }
    if !format.contains(['[', ';']) {
        return None;
    }
    let (code, number) = selected_numeric(value, format).ok()??;
    display_code(&code)
        .eq_ignore_ascii_case("General")
        .then_some(number)
}

pub fn numeric(raw: &str, format: &str) -> String {
    numeric_in(raw, format, crate::date_format::DateSystem::Excel1900)
}

pub(crate) fn numeric_in(
    raw: &str,
    format: &str,
    system: crate::date_format::DateSystem,
) -> String {
    let Some(value) = raw.parse::<f64>().ok().filter(|n| n.is_finite()) else {
        return raw.into();
    };
    let (code, number) = match selected_numeric(value, format) {
        Err(()) => return raw.into(),
        Ok(None) => return "####".into(),
        Ok(Some(s)) => s,
    };
    numeric_section(raw, number, &display_code(&code), Padding::PLAIN, system)
}

/// Identifies a formatter-generated hash marker separately from literal hashes.
pub(crate) fn has_invalid_numeric_display(
    value: f64,
    format: &str,
    system: crate::date_format::DateSystem,
) -> bool {
    match selected_numeric(value, format) {
        Ok(None) => true,
        Ok(Some((code, number))) => {
            crate::date_format::format_date(number, &display_code(&code), system).as_deref()
                == Some("####")
        }
        Err(()) => false,
    }
}

#[derive(Clone, Copy)]
struct Padding {
    digit: char,
    slash: char,
}

impl Padding {
    const PLAIN: Self = Self {
        digit: ' ',
        slash: ' ',
    };
}

fn numeric_section(
    raw: &str,
    number: f64,
    code: &str,
    padding: Padding,
    system: crate::date_format::DateSystem,
) -> String {
    if code.is_empty() {
        return String::new();
    }
    if let Some(literal) = literal(code, None) {
        return literal;
    }
    if let Some(fraction) = FractionFormat::read(code) {
        return fraction
            .display(number, padding)
            .unwrap_or_else(|| raw.into());
    }
    if let Some(scientific) = ScientificFormat::read(code) {
        return scientific
            .display(number, padding.digit)
            .unwrap_or_else(|| raw.into());
    }
    crate::date_format::format_date(number, code, system).unwrap_or_else(|| {
        crate::model::format_number_single(&number.to_string(), code, padding.digit)
    })
}

#[derive(Clone, Copy)]
pub(crate) enum Spacing {
    Reserve(char),
    Repeat(char),
}

/// Format with temporary literal markers so spacing follows the same section
/// selection and token order as the ordinary formatted value.
pub(crate) fn positioned(
    raw: &str,
    value_type: u8,
    format: &str,
    system: crate::date_format::DateSystem,
) -> Option<(String, Vec<(char, Spacing)>)> {
    if !format.contains(['_', '*', '?']) {
        return None;
    }
    let (code, number) = match value_type {
        1 => {
            let number = raw.parse::<f64>().ok().filter(|n| n.is_finite())?;
            let (code, number) = selected_numeric(number, format).ok()??;
            (display_code(&code), Some(number))
        }
        2 => (display_code(text_section(format)?), None),
        _ => return None,
    };
    let mut candidates =
        ('\u{e000}'..='\u{f8ff}').filter(|&c| !code.contains(c) && !raw.contains(c));
    let mut spacing = Vec::new();
    let mut marked = String::new();
    let mut chars = code.chars();
    let (mut quoted, mut bracket) = (false, false);
    let mut optional_digit = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                marked.push(c);
                marked.push(chars.next()?);
                continue;
            }
            '"' if !bracket => quoted = !quoted,
            '[' if !quoted => bracket = true,
            ']' if !quoted => bracket = false,
            '?' if !quoted && !bracket => optional_digit = true,
            '_' | '*' if !quoted && !bracket => {
                let marker = candidates.next()?;
                let operand = chars.next()?;
                spacing.push((
                    marker,
                    if c == '_' {
                        Spacing::Reserve(operand)
                    } else {
                        Spacing::Repeat(operand)
                    },
                ));
                marked.extend(['\\', marker]);
                continue;
            }
            _ => {}
        }
        marked.push(c);
    }
    let digit_marker = if number.is_some() && optional_digit {
        candidates.next()
    } else {
        None
    };
    if spacing.is_empty() && digit_marker.is_none() {
        return None;
    }
    let slash_marker = digit_marker
        .filter(|_| FractionFormat::read(&marked).is_some())
        .and_then(|_| candidates.next());
    let padding = Padding {
        digit: digit_marker.unwrap_or(Padding::PLAIN.digit),
        slash: slash_marker.unwrap_or(Padding::PLAIN.slash),
    };
    let output = match number {
        Some(n) => numeric_section(raw, n, &marked, padding, system),
        None => literal(&marked, Some(raw))?,
    };
    if !spacing.iter().all(|(marker, _)| output.contains(*marker)) {
        return None;
    }
    for (marker, operand) in [(digit_marker, '0'), (slash_marker, '/')] {
        if let Some(marker) = marker.filter(|&marker| output.contains(marker)) {
            spacing.push((marker, Spacing::Reserve(operand)));
        }
    }
    (!spacing.is_empty()).then_some((output, spacing))
}

struct ScientificFormat<'a> {
    prefix: String,
    mantissa: &'a str,
    step: i32,
    scale_exponent: i32,
    precision: i32,
    marker: char,
    show_plus: bool,
    exponent_width: usize,
    suffix: String,
}

#[test]
fn positioned_calendar_dates_use_the_workbook_epoch() {
    let format = "_)yyyy-mm-dd*·";
    assert!(validate(format).is_ok());
    for (system, expected) in [
        (crate::date_format::DateSystem::Excel1900, "1900-01-01"),
        (crate::date_format::DateSystem::Excel1904, "1904-01-02"),
    ] {
        assert_eq!(numeric_in("1", format, system), format!(" {expected} "));
        let (marked, operations) = positioned("1", 1, format, system).unwrap();
        let [
            (reserve, Spacing::Reserve(')')),
            (repeat, Spacing::Repeat('·')),
        ] = operations.as_slice()
        else {
            panic!("expected a reservation and fill");
        };
        assert_eq!(marked, format!("{reserve}{expected}{repeat}"));
    }
}

#[test]
fn positioned_scientific_preserves_exponent_and_spacing() {
    let (marked, spacing) =
        positioned("12000", 1, "_)0.0??E+00\" V\"*·", Default::default()).unwrap();
    let mut visible = marked;
    for (marker, operation) in &spacing {
        visible = visible.replace(
            *marker,
            match operation {
                Spacing::Reserve(_) => " ",
                Spacing::Repeat(_) => "",
            },
        );
    }
    assert_eq!(visible, " 1.2  E+04 V");
    assert_eq!(spacing.len(), 3);
}

impl<'a> ScientificFormat<'a> {
    fn read(code: &'a str) -> Option<Self> {
        let mut chars = code.char_indices();
        let mut quoted = false;
        let mut start = None;
        let split = loop {
            let (index, ch) = chars.next()?;
            match ch {
                '"' => quoted = !quoted,
                '\\' | '_' | '*' if !quoted => {
                    chars.next()?;
                }
                '#' | '0' | '?' | '.' if !quoted => {
                    start.get_or_insert(index);
                }
                'E' | 'e' if !quoted && start.is_some() => break index,
                _ => {}
            }
        };
        let start = start?;
        let (prefix, prefix_percents) = literal_parts(&code[..start], None, true)?;
        let mantissa_with_scale = &code[start..split];
        let mantissa = mantissa_with_scale.trim_end_matches(',');
        let mantissa_commas = mantissa_with_scale.len() - mantissa.len();
        let marker = code[split..].chars().next()?;
        let exponent = &code[split + 1..];
        let (show_plus, exponent_tail) = if let Some(digits) = exponent.strip_prefix('+') {
            (true, digits)
        } else {
            (false, exponent.strip_prefix('-')?)
        };
        let exponent_width = exponent_tail
            .bytes()
            .take_while(|&byte| byte == b'0')
            .count();
        let suffix_with_scale = &exponent_tail[exponent_width..];
        let suffix = suffix_with_scale.trim_start_matches(',');
        let commas = mantissa_commas + suffix_with_scale.len() - suffix.len();
        let (suffix, suffix_percents) = literal_parts(suffix, None, true)?;
        let (integer, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let integer_digits = integer.bytes().filter(|&ch| ch != b',').count();
        if !(1..=9).contains(&integer_digits)
            || !integer.ends_with('0')
            || !integer.split(',').all(|group| {
                !group.is_empty() && group.bytes().all(|ch| matches!(ch, b'#' | b'0' | b'?'))
            })
            || fraction.len() > 15
            || !fraction.bytes().all(|ch| matches!(ch, b'#' | b'0' | b'?'))
            || !(1..=9).contains(&exponent_width)
            || commas > 100
        {
            return None;
        }
        Some(Self {
            prefix,
            mantissa,
            step: integer_digits as i32,
            scale_exponent: 2 * (prefix_percents + suffix_percents) - 3 * commas as i32,
            precision: fraction.len() as i32,
            marker,
            show_plus,
            exponent_width,
            suffix,
        })
    }

    fn display(&self, value: f64, digit_padding: char) -> Option<String> {
        // Use the shortest decimal form to avoid overflow or underflow while
        // scaling values near the limits of f64.
        let scientific = format!("{:e}", value.abs());
        let (coefficient, exponent) = scientific.split_once('e')?;
        let exponent =
            exponent.parse::<i32>().ok()? + if value == 0. { 0 } else { self.scale_exponent };
        let offset = exponent.rem_euclid(self.step);
        let mut exponent = exponent - offset;
        let scaled = format!("{coefficient}e{offset}").parse::<f64>().ok()?;
        let mut mantissa = round_display(scaled, self.precision);
        if mantissa >= 10_f64.powi(self.step) {
            mantissa = 1.;
            exponent += self.step;
        }
        let mantissa =
            crate::model::format_number_single(&mantissa.to_string(), self.mantissa, digit_padding);
        let sign = if exponent < 0 {
            "-"
        } else if self.show_plus {
            "+"
        } else {
            ""
        };
        Some(format!(
            "{}{}{mantissa}{}{sign}{:0width$}{}",
            if value < 0. { "-" } else { "" },
            self.prefix,
            self.marker,
            exponent.unsigned_abs(),
            self.suffix,
            width = self.exponent_width
        ))
    }
}

struct FractionFormat<'a> {
    whole: Option<&'a str>,
    separator: String,
    numerator: &'a str,
    denominator: &'a str,
    fixed: Option<u64>,
    scale_exponent: i32,
    prefix: String,
    suffix: String,
}

impl<'a> FractionFormat<'a> {
    fn read(code: &'a str) -> Option<Self> {
        let mut chars = code.char_indices();
        let mut quoted = false;
        let start = loop {
            let (index, ch) = chars.next()?;
            match ch {
                '"' => quoted = !quoted,
                '\\' | '_' | '*' if !quoted => {
                    chars.next()?;
                }
                '#' | '?' | '0' if !quoted => break index,
                _ => {}
            }
        };
        let (prefix, prefix_percents) = literal_parts(&code[..start], None, true)?;
        let body = &code[start..];
        let mut chars = body.char_indices();
        let mut quoted = false;
        let slash = loop {
            let (index, ch) = chars.next()?;
            match ch {
                '"' => quoted = !quoted,
                '\\' | '_' | '*' if !quoted => {
                    chars.next()?;
                }
                '/' if !quoted => break index,
                _ => {}
            }
        };
        let (left, tail) = (&body[..slash], &body[slash + 1..]);
        let end = tail
            .bytes()
            .take_while(|ch| matches!(ch, b'#' | b'?' | b'0'..=b'9'))
            .count();
        let (denominator, suffix) = tail.split_at(end);
        let suffix_without_commas = suffix.trim_start_matches(',');
        let commas = i32::try_from(suffix.len() - suffix_without_commas.len()).ok()?;
        let (suffix, suffix_percents) = literal_parts(suffix_without_commas, None, true)?;
        let whole_end = left
            .bytes()
            .take_while(|ch| matches!(ch, b'#' | b'?' | b'0' | b','))
            .count();
        let (whole, separator, numerator) = if whole_end == left.len() {
            (None, String::new(), left)
        } else {
            let tail = &left[whole_end..];
            let (separator, numerator) = (1..=5.min(tail.len())).rev().find_map(|digits| {
                let split = tail.len() - digits;
                let numerator = tail.get(split..)?;
                if !numerator.bytes().all(|ch| matches!(ch, b'#' | b'?' | b'0')) {
                    return None;
                }
                Some((literal(&tail[..split], None)?, numerator))
            })?;
            (Some(&left[..whole_end]), separator, numerator)
        };
        let placeholders = |text: &str| {
            !text.is_empty()
                && text.len() <= 5
                && text.bytes().all(|ch| matches!(ch, b'#' | b'?' | b'0'))
        };
        let fixed = denominator
            .parse::<u64>()
            .ok()
            .filter(|n| (1..=99_999).contains(n));
        if whole.is_some_and(|value| {
            if !value.contains(',') {
                return !placeholders(value);
            }
            !value.split(',').all(placeholders)
                || value.bytes().filter(|&ch| ch != b',').count() > 9
        }) || !placeholders(numerator)
            || (fixed.is_none() && !placeholders(denominator))
        {
            return None;
        }
        Some(Self {
            whole,
            separator,
            numerator,
            denominator,
            fixed,
            scale_exponent: 2 * (prefix_percents + suffix_percents) - 3 * commas,
            prefix,
            suffix,
        })
    }

    fn display(&self, value: f64, padding: Padding) -> Option<String> {
        let digit_padding = padding.digit;
        let absolute = if self.scale_exponent == 0 {
            value.abs()
        } else {
            format!("{}e{}", value.abs(), self.scale_exponent)
                .parse::<f64>()
                .ok()?
        };
        if !absolute.is_finite() || absolute >= 9_007_199_254_740_992. {
            return None;
        }
        let mut whole = absolute.trunc() as u64;
        let remainder = absolute.fract();
        let (mut numerator, denominator) = if let Some(fixed) = self.fixed {
            (fixed_fraction_numerator(absolute, fixed)?, fixed)
        } else {
            bounded_fraction(remainder, 10_u64.pow(self.denominator.len() as u32) - 1)
        };
        if self.whole.is_some() && numerator == denominator {
            whole += 1;
            numerator = 0;
        }
        let numerator = if self.whole.is_none() {
            u128::from(whole) * u128::from(denominator) + u128::from(numerator)
        } else {
            u128::from(numerator)
        };
        let mut out = String::new();
        if value < 0. && (whole != 0 || numerator != 0) {
            out.push('-');
        }
        out.push_str(&self.prefix);
        if let Some(code) = self.whole {
            let show_fraction = numerator != 0 || self.numerator.contains('0');
            if whole != 0 || numerator == 0 || code.contains('0') {
                if code.contains(',') {
                    out.push_str(&crate::model::format_number_single(
                        &whole.to_string(),
                        code,
                        digit_padding,
                    ));
                } else {
                    out.push_str(&fraction_digits(
                        u128::from(whole),
                        code,
                        false,
                        digit_padding,
                    ));
                }
                if show_fraction {
                    out.push_str(&self.separator);
                }
            } else if code.contains('?') {
                out.extend(code.chars().filter(|&ch| ch == '?').map(|_| digit_padding));
                out.push_str(&self.separator);
            }
            if !show_fraction {
                if self.numerator.contains('?') || self.denominator.contains('?') {
                    out.push_str(&self.separator);
                    out.extend(std::iter::repeat_n(digit_padding, self.numerator.len()));
                    out.push(padding.slash);
                    out.extend(std::iter::repeat_n(digit_padding, self.denominator.len()));
                }
                out.push_str(&self.suffix);
                return Some(out);
            }
        }
        out.push_str(&fraction_digits(
            numerator,
            self.numerator,
            false,
            digit_padding,
        ));
        out.push('/');
        if self.fixed.is_some() {
            out.push_str(self.denominator);
        } else {
            out.push_str(&fraction_digits(
                u128::from(denominator),
                self.denominator,
                true,
                digit_padding,
            ));
        }
        out.push_str(&self.suffix);
        Some(out)
    }
}

fn fixed_fraction_numerator(value: f64, denominator: u64) -> Option<u64> {
    // Round the shortest decimal representation before binary subtraction
    // can move a decimal midpoint below the rounding boundary.
    let decimal = value.to_string();
    let Some((_, digits)) = decimal.split_once('.') else {
        return Some(0);
    };
    if digits.len() > 32 {
        return Some(0);
    }
    let divisor = 10_u128.pow(digits.len() as u32);
    let numerator = digits.parse::<u128>().ok()? * u128::from(denominator);
    Some(((numerator + divisor / 2) / divisor) as u64)
}

fn fraction_digits(
    value: u128,
    placeholders: &str,
    align_left: bool,
    digit_padding: char,
) -> String {
    if value == 0 && placeholders.contains('0') {
        return placeholders
            .bytes()
            .filter_map(|ch| match ch {
                b'0' => Some('0'),
                b'?' => Some(digit_padding),
                _ => None,
            })
            .collect();
    }
    let digits = value.to_string();
    let missing = placeholders.len().saturating_sub(digits.len());
    if !align_left {
        let mut padded: String = placeholders
            .bytes()
            .take(missing)
            .filter_map(|ch| match ch {
                b'0' => Some('0'),
                b'?' => Some(digit_padding),
                _ => None,
            })
            .collect();
        padded.push_str(&digits);
        return padded;
    }
    let mut padded = String::with_capacity(digits.len() + missing);
    padded.extend(
        placeholders
            .bytes()
            .take(missing)
            .filter(|&ch| ch == b'0')
            .map(|_| '0'),
    );
    padded.push_str(&digits);
    padded.extend(
        placeholders
            .bytes()
            .take(missing)
            .filter(|&ch| ch == b'?')
            .map(|_| digit_padding),
    );
    padded
}

fn bounded_fraction(value: f64, limit: u64) -> (u64, u64) {
    // Excel's documented 0.456 example uses 1/2 for one digit, even
    // though the boundary semiconvergent 4/9 is numerically closer.
    let (mut p0, mut q0, mut p1, mut q1) = (0, 1, 1, 0);
    let mut remaining = value;
    loop {
        let term = remaining.floor();
        if term > limit as f64 || q0 + term as u64 * q1 > limit {
            break;
        }
        let term = term as u64;
        (p0, p1) = (p1, p0 + term * p1);
        (q0, q1) = (q1, q0 + term * q1);
        let remainder = remaining.fract();
        if remainder == 0. {
            return (p1, q1);
        }
        remaining = 1. / remainder;
    }
    (p1, q1)
}
pub(crate) fn date_for_text(value: f64, format: &str) -> Option<String> {
    date_for_text_in(value, format, crate::date_format::DateSystem::Excel1900)
}

pub(crate) fn date_for_text_1904(value: f64, format: &str) -> Option<String> {
    date_for_text_in(value, format, crate::date_format::DateSystem::Excel1904)
}

pub(crate) fn is_calendar_number(value: f64, format: &str) -> bool {
    value.is_finite()
        && selected_numeric(value, format)
            .ok()
            .flatten()
            .is_some_and(|(code, _)| crate::date_format::is_calendar_format(&display_code(&code)))
}

pub(crate) fn has_calendar_section(format: &str) -> bool {
    sections(format).is_some_and(|parts| {
        parts.into_iter().take(3).any(|part| {
            condition(part).is_some_and(|(code, _)| {
                crate::date_format::is_calendar_format(&display_code(&code))
            })
        })
    })
}

fn date_for_text_in(
    value: f64,
    format: &str,
    system: crate::date_format::DateSystem,
) -> Option<String> {
    let (code, number) = selected_numeric(value, format).ok()??;
    crate::date_format::format_date(number, &display_code(&code), system)
}
fn literal(code: &str, text: Option<&str>) -> Option<String> {
    literal_parts(code, text, false).map(|(text, _)| text)
}

fn literal_parts(code: &str, text: Option<&str>, allow_percent: bool) -> Option<(String, i32)> {
    let mut chars = code.chars().peekable();
    let mut out = String::new();
    let mut percents = 0;
    while let Some(c) = chars.next() {
        match c {
            '"' => loop {
                let c = chars.next()?;
                if c == '"' {
                    break;
                }
                out.push(c);
            },
            '\\' => out.push(chars.next()?),
            '_' | '*' => {
                chars.next()?;
                out.push(' ');
            }
            '@' => out.push_str(text?),
            '[' => {
                let mut tag = String::new();
                loop {
                    let c = chars.next()?;
                    if c == ']' {
                        break;
                    }
                    tag.push(c);
                }
                let tag = tag.to_ascii_lowercase();
                if !matches!(
                    tag.as_str(),
                    "black" | "blue" | "cyan" | "green" | "magenta" | "red" | "white" | "yellow"
                ) && !tag.starts_with("$-")
                {
                    return None;
                }
            }
            '%' if allow_percent => {
                percents += 1;
                out.push('%');
            }
            c if c.is_ascii_alphabetic() || matches!(c, '0'..='9' | '#' | '?' | '%') => {
                return None;
            }
            _ => out.push(c),
        }
    }
    Some((out, percents))
}
pub fn text(value: &str, format: &str) -> String {
    text_section(format)
        .and_then(|code| literal(&display_code(code), Some(value)))
        .unwrap_or_else(|| value.into())
}

fn text_section(format: &str) -> Option<&str> {
    let parts = sections(format)?;
    match parts.as_slice() {
        [_, _, _, text] => Some(text),
        [single] if has_text_placeholder(single) => Some(single),
        _ => None,
    }
}

fn has_text_placeholder(format: &str) -> bool {
    let mut chars = format.chars();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '_' | '*' if !quoted => {
                chars.next();
            }
            '[' if !quoted => {
                chars.by_ref().find(|&ch| ch == ']');
            }
            '"' => quoted = !quoted,
            '@' if !quoted => return true,
            _ => {}
        }
    }
    false
}

fn color_tag(tag: &str, palette: &[[u8; 3]]) -> Option<[u8; 3]> {
    let tag = tag.to_ascii_lowercase();
    Some(match tag.as_str() {
        "black" => [0, 0, 0],
        "blue" => [0, 0, 255],
        "cyan" => [0, 255, 255],
        "green" => [0, 255, 0],
        "magenta" => [255, 0, 255],
        "red" => [255, 0, 0],
        "white" => [255, 255, 255],
        "yellow" => [255, 255, 0],
        _ => {
            let i = tag.strip_prefix("color")?.trim().parse::<usize>().ok()?;
            if !(1..=56).contains(&i) {
                return None;
            }
            palette
                .get(i + 7)
                .copied()
                .unwrap_or_else(|| crate::formats::colors::indexed(i + 7))
        }
    })
}
pub fn default_palette() -> Vec<[u8; 3]> {
    (0..64).map(crate::formats::colors::indexed).collect()
}

/// Validates a newly entered format without changing any document data.
/// Existing unsupported source formats remain preserved by file round-tripping.
pub fn validate(format: &str) -> Result<(), String> {
    if format.is_empty() {
        return Err("表示形式を入力してください（標準は General）".into());
    }
    if format.encode_utf16().count() >= 255 {
        return Err("表示形式は254文字以内で入力してください".into());
    }
    if format.chars().any(char::is_control) {
        return Err("表示形式には改行や制御文字を使えません".into());
    }
    let parts = sections(format)
        .ok_or("引用符・角括弧・エスケープ、またはセクション数を確認してください")?;
    for (i, part) in parts.iter().enumerate() {
        let (code, cond) = condition(part).ok_or("比較条件の数値や書き方を確認してください")?;
        if i >= 2 && cond.is_some() {
            return Err("比較条件は最初の2セクションに指定してください".into());
        }
        let mut rest = code.as_str();
        while rest.starts_with('[') {
            let end = rest.find(']').ok_or("角括弧を閉じてください")?;
            let tag = rest[1..end].to_ascii_lowercase();
            if tag.starts_with("color") && color_tag(&tag, &[]).is_none() {
                return Err("色番号は Color1〜Color56 で指定してください".into());
            }
            rest = &rest[end + 1..];
        }
        let code = display_code(&code);
        if code.is_empty()
            || code.eq_ignore_ascii_case("General")
            || literal(&code, Some("文字列")).is_some()
        {
            continue;
        }
        if i == 3 {
            return Err("第4セクションは文字列と @ で指定してください".into());
        }
        if FractionFormat::read(&code).is_some() || ScientificFormat::read(&code).is_some() {
            continue;
        }
        if crate::date_format::format_date(
            45292.5,
            &code,
            crate::date_format::DateSystem::Excel1900,
        )
        .is_some()
        {
            continue;
        }
        let mut parser = ironcalc_base::formatter::parser::Parser::new(&code);
        parser.parse();
        if !matches!(
            parser.parts.as_slice(),
            [ironcalc_base::formatter::parser::ParsePart::Number(_)]
        ) {
            return Err("この表示形式はまだ編集に対応していません".into());
        }
    }
    Ok(())
}
fn display_code(code: &str) -> String {
    let mut out = String::new();
    let mut rest = code;
    while rest.starts_with('[') {
        let Some(end) = rest.find(']') else {
            break;
        };
        if color_tag(&rest[1..end], &[]).is_none() {
            out.push_str(&rest[..=end]);
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    if !out.contains("[$") {
        return out;
    }
    let mut normalized = String::with_capacity(out.len());
    append_currency_literals(&out, &mut normalized);
    normalized
}

// Keep the symbol in place. IronCalc's currency token accepts only one
// character and treats it as a prefix, so pass explicit symbols as literals.
fn append_currency_literals(code: &str, out: &mut String) {
    let mut chars = code.chars();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        if c == '['
            && !quoted
            && let Some((tag, rest)) = chars
                .as_str()
                .strip_prefix('$')
                .and_then(|s| s.split_once(']'))
            && let Some(symbol) = currency_symbol(tag)
        {
            for ch in symbol.chars() {
                out.extend(['\\', ch]);
            }
            chars = rest.chars();
            continue;
        }
        out.push(c);
        if c == '"' {
            quoted = !quoted;
        } else if (c == '\\' || (!quoted && matches!(c, '_' | '*')))
            && let Some(operand) = chars.next()
        {
            out.push(operand);
        }
    }
}

fn currency_symbol(tag: &str) -> Option<&str> {
    if tag.is_empty() || tag.starts_with('-') {
        // A locale-only tag belongs to the date and time formatter.
        return None;
    }
    if let Some((symbol, locale)) = tag.rsplit_once('-')
        && (3..=8).contains(&locale.len())
        && locale.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Some(symbol);
    }
    for (at, _) in tag.match_indices('-') {
        let locale = &tag[at + 1..];
        let Some((language, subtags)) = locale.split_once('-') else {
            continue;
        };
        if (2..=3).contains(&language.len())
            && language.bytes().all(|b| b.is_ascii_alphabetic())
            && subtags
                .split('-')
                .all(|s| (1..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            return Some(&tag[..at]);
        }
    }
    Some(tag)
}
pub fn color(value: &str, value_type: u8, format: &str, palette: &[[u8; 3]]) -> Option<[u8; 3]> {
    let code = match value_type {
        1 => {
            selected_numeric(value.parse::<f64>().ok().filter(|n| n.is_finite())?, format)
                .ok()??
                .0
        }
        2 => {
            let parts = sections(format)?;
            if parts.len() == 4 {
                parts[3].into()
            } else if parts.len() == 1 && has_text_placeholder(format) {
                format.into()
            } else {
                return None;
            }
        }
        _ => return None,
    };
    let mut rest = code.as_str();
    while rest.starts_with('[') {
        let end = rest.find(']')?;
        if let Some(color) = color_tag(&rest[1..end], palette) {
            return Some(color);
        }
        rest = &rest[end + 1..];
    }
    None
}
