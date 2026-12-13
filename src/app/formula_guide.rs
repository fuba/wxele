use crate::ui_abi::{FUNCTION_BASE, FUNCTION_GUIDES};

// Scan the unfinished expression, ignoring delimiters inside strings,
// quoted sheet names, array constants and structured references.
fn scan(input: &str) -> Option<(Vec<(char, &str, usize)>, bool)> {
    let expr = input.strip_prefix('=')?;
    let mut stack = Vec::new();
    let mut quote = None;
    let mut brackets = 0usize;
    for (i, ch) in expr.char_indices() {
        if let Some(end) = quote {
            if ch == end {
                quote = None;
            }
            continue;
        }
        match ch {
            '[' => brackets += 1,
            ']' => brackets = brackets.checked_sub(1)?,
            _ if brackets > 0 => (),
            '"' | '\'' => quote = Some(ch),
            '(' | '{' => {
                let name = expr[..i]
                    .trim_end()
                    .rsplit(|c: char| !c.is_alphanumeric() && c != '_' && c != '.')
                    .next()?;
                stack.push((ch, name, 0usize));
            }
            ')' | '}' => {
                let (open, _, _) = stack.pop()?;
                if !matches!((open, ch), ('(', ')') | ('{', '}')) {
                    return None;
                }
            }
            ',' | ';' => stack.last_mut()?.2 += 1,
            _ => (),
        }
    }
    Some((stack, quote.is_none() && brackets == 0))
}

fn active(input: &str) -> Option<(usize, usize)> {
    let (stack, _) = scan(input)?;
    let (_, name, arg) = stack
        .iter()
        .rev()
        .find(|(open, name, _)| *open == '(' && !name.is_empty())?;
    let index = FUNCTION_GUIDES
        .iter()
        .position(|(f, _)| name.eq_ignore_ascii_case(f))?;
    Some((index, *arg))
}

pub(super) fn at_cursor(
    input: &str,
    cursor: Option<iced::widget::text_input::Cursor>,
) -> Option<(String, String)> {
    use iced::widget::text_input::{Value, cursor::State};
    if !input.starts_with('=') {
        return None;
    }
    let Some(cursor) = cursor else {
        return hint(input);
    };
    let position = match cursor.state(&Value::new(input)) {
        State::Index(i) => i,
        State::Selection { end, .. } => end,
    };
    hint(prefix(input, position))
}

fn prefix(input: &str, position: usize) -> &str {
    use unicode_segmentation::UnicodeSegmentation;
    let end = input
        .grapheme_indices(true)
        .nth(position)
        .map_or(input.len(), |(i, _)| i);
    &input[..end]
}

#[test]
fn cursor_position_counts_graphemes() {
    let expr = "=IF(A1,\"👩‍💻\",0)";
    assert_eq!(hint(prefix(expr, 11)).unwrap().0, "IF  [偽の場合]");
    assert!(hint(prefix(expr, 13)).is_none());
}

fn hint(input: &str) -> Option<(String, String)> {
    let (index, arg) = active(input)?;
    let name = FUNCTION_GUIDES[index].0;
    let guide = super::ui_runtime::formula_bar_label(FUNCTION_BASE + index as u8, false);
    let parts: Vec<_> = guide.split(',').collect();
    let label = match parts.get(arg).copied() {
        Some(s) if s != "…" => s.to_owned(),
        _ if parts.last() == Some(&"…") => {
            let repeat = if name.ends_with("IFS") { 2 } else { 1 };
            let offset = parts.len() - 1 - repeat;
            let n = arg - offset;
            parts[offset + n % repeat].replace('1', &(1 + n / repeat).to_string())
        }
        _ => return None,
    };
    Some((
        format!("{name}  {label}"),
        format!("{name}({})", guide.replace(',', ", ")),
    ))
}

#[test]
fn guides_follow_nested_calls_and_repeating_pairs() {
    let label = |expr| hint(expr).unwrap().0;
    assert_eq!(
        label("=sumifs(C:C,'東,京''支店'!A:A,\">=2,000\",B:B,"),
        "SUMIFS  条件2"
    );
    assert_eq!(label("=IF(A1,ROUND(SUM(A1,B1),"), "ROUND  桁数");
    assert_eq!(label("=IF(A1,ROUND(SUM(A1,B1),0),"), "IF  [偽の場合]");
    assert_eq!(label("=COUNTIFS(A:A,1,B:B,2,"), "COUNTIFS  条件範囲3");
    assert_eq!(label("=SUM({1,2;3,4},表[金額,税込],"), "SUM  数値3");
    for input in [
        "SUM(",
        "=SUM()",
        "=SUM(())",
        "=foo(",
        "=IF(1,2,3,",
        "=SUM(}",
    ] {
        assert!(hint(input).is_none());
    }
    for (name, guide) in FUNCTION_GUIDES {
        assert_eq!(
            hint(&format!("={name}(")).unwrap().1,
            format!("{name}({})", guide.replace(',', ", "))
        );
    }
}

pub(super) fn suggestions(
    input: &str,
    cursor: Option<iced::widget::text_input::Cursor>,
) -> Vec<&'static str> {
    use iced::widget::text_input::{Value, cursor::State};
    if !input.starts_with('=') {
        return vec![];
    }
    if let Some(cursor) = cursor {
        let value = Value::new(input);
        if !matches!(cursor.state(&value), State::Index(i) if i == value.len()) {
            return vec![];
        }
    }
    let start = input.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let token = &input[start.len()..];
    if token.len() < 2
        || !start
            .trim_end()
            .ends_with(['=', '(', ',', ';', '+', '-', '*', '/', '^', '&', '<', '>'])
        || !matches!(scan(start), Some((_, true)))
    {
        return vec![];
    }
    let mut names: Vec<_> = FUNCTION_GUIDES
        .iter()
        .map(|pair| pair.0)
        .filter(|name| {
            name.get(..token.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(token))
        })
        .collect();
    names.sort_unstable_by_key(|s| (s.len(), *s));
    names
}

pub(super) fn complete(input: &str, name: &str) -> String {
    let start = input.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    format!("{start}{name}(")
}

#[test]
fn completion_only_changes_an_unquoted_function_prefix() {
    assert_eq!(
        suggestions("=su", None),
        ["SUM", "SUMIF", "SUMIFS", "SUBTOTAL"]
    );
    assert_eq!(suggestions("=IF(A1, sumif", None), ["SUMIF", "SUMIFS"]);
    assert_eq!(complete("=IF(A1, sumif", "SUMIFS"), "=IF(A1, SUMIFS(");
    assert_eq!(suggestions("='東京'!A2+ro", None)[0], "ROUND");
    for input in [
        "sum",
        "=S",
        "=A1",
        "=SUM1",
        "=sheet!SUM",
        "=\"x,SU",
        "='A+SU",
        "=表[項目,SU",
        "=_SUM",
        "=SUM(",
        "=SUM(A1)",
    ] {
        assert!(suggestions(input, None).is_empty(), "{input}");
    }
}
