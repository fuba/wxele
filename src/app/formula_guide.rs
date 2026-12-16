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

pub(super) fn in_function_argument(prefix: &str) -> bool {
    scan(prefix).is_some_and(|(stack, clear)| {
        clear && stack.last().is_some_and(|(open, name, _)| *open == '(' && !name.is_empty())
    })
}

fn active(input: &str) -> Option<(usize, usize)> {
    let (stack, _) = scan(input)?;
    let (_, name, arg) = stack
        .iter()
        .rev()
        .find(|(open, name, _)| *open == '(' && !name.is_empty())?;
    let mut name = *name;
    for prefix in ["_xlfn.", "_xlws."] {
        if name.get(..prefix.len()).is_some_and(|s| s.eq_ignore_ascii_case(prefix)) {
            name = &name[prefix.len()..];
        }
    }
    let index = FUNCTION_GUIDES
        .iter()
        .position(|(f, _)| name.eq_ignore_ascii_case(f))?;
    Some((index, *arg))
}

pub(super) fn at_cursor(input: &str, cursor: Option<State>) -> Option<(String, String)> {
    if !input.starts_with('=') {
        return None;
    }
    let Some(cursor) = cursor else {
        return hint(input);
    };
    let position = match cursor {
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
    if FUNCTION_GUIDES[index].1.is_empty() {
        return (arg == 0).then(|| (format!("{name}  引数なし"), format!("{name}()")));
    }
    let parts: Vec<_> = guide.split(',').collect();
    let label = match parts.get(arg).copied() {
        Some(s) if s != "…" => s.to_owned(),
        _ if parts.last() == Some(&"…") => {
            let repeat = if name.ends_with("IFS") || name == "SORTBY" { 2 } else { 1 };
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
    assert_eq!(label("=_xlfn.XLOOKUP(A1,B:B,C:C,"), "XLOOKUP  [見つからない場合]");
    assert_eq!(label("=_xlfn._xlws.FILTER(A:A,"), "FILTER  条件");
    assert_eq!(label("=SORTBY(A1:C5,B1:B5,-1,"), "SORTBY  基準配列2");
    assert_eq!(label("=SORTBY(A1:C5,B1:B5,-1,A1:A5,"), "SORTBY  [順序2]");
    assert_eq!(label("=CHOOSECOLS(A1:F8,3,5,"), "CHOOSECOLS  列番号3");
    assert_eq!(label("=TAKE(VSTACK(A1:B2,D1:E2),"), "TAKE  行数");
    assert_eq!(label(r#"=TEXTSPLIT(A1,",",";",TRUE,0,"#), "TEXTSPLIT  [埋める値]");
    assert_eq!(suggestions("=TAKE(vst", None), ["VSTACK"]);
    assert_eq!(suggestions("=textsp", None), ["TEXTSPLIT"]);
    assert_eq!(label("=IFS(A1>0,1,A1<0,"), "IFS  結果2");
    assert_eq!(label(r#"=TEXTJOIN(",",TRUE,A1,B1,"#), "TEXTJOIN  文字列3");
    assert_eq!(label("=MAXIFS(D:D,A:A,1,B:B,"), "MAXIFS  条件2");
    assert_eq!(label("=WORKDAY.INTL(A1,3,1,"), "WORKDAY.INTL  [祭日]");
    assert_eq!(suggestions("=workday.i", None), ["WORKDAY.INTL"]);
    assert_eq!(suggestions("=xlo", None), ["XLOOKUP"]);
    assert!(suggestions("=user.XLO", None).is_empty());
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

use iced::widget::text_input::cursor::State;

// Exact Japanese terms are completion shortcuts only. Do not translate formulas
// on input or save: the same strings can be workbook-defined names.
fn japanese_functions(term: &str) -> &'static [&'static str] {
    match term {
        "ごうけい" | "合計" | "合算" => &["SUM", "SUMIF", "SUMIFS", "SUBTOTAL"],
        "条件合計" => &["SUMIF", "SUMIFS"],
        "小計" => &["SUBTOTAL", "AGGREGATE"],
        "へいきん" | "平均" => &["AVERAGE", "AVERAGEIF", "AVERAGEIFS"],
        "けんすう" | "件数" | "個数" => &["COUNTA", "COUNT", "COUNTIF", "COUNTIFS", "COUNTBLANK"],
        "最大" | "最大値" => &["MAX", "MAXIFS"],
        "最小" | "最小値" => &["MIN", "MINIFS"],
        "中央値" => &["MEDIAN"],
        "標準偏差" => &["STDEV.S", "STDEV.P"],
        "分散" => &["VAR.S", "VAR.P"],
        "順位" => &["RANK.EQ", "RANK.AVG"],
        "四捨五入" => &["ROUND", "MROUND"],
        "切り上げ" | "切上げ" => &["ROUNDUP", "CEILING.MATH"],
        "切り捨て" | "切捨て" => &["ROUNDDOWN", "FLOOR.MATH", "INT"],
        "へんさいがく" | "返済額" | "支払額" => &["PMT", "PPMT", "IPMT"],
        "利率" | "金利" => &["RATE"],
        "減価償却" => &["SLN", "DDB", "SYD"],
        "けんさく" | "検索" => &["XLOOKUP", "VLOOKUP", "HLOOKUP", "MATCH"],
        "抽出" => &["FILTER", "UNIQUE"],
        "並べ替え" => &["SORT", "SORTBY"],
        "ふりがな" | "フリガナ" | "読み" | "ルビ" => &["PHONETIC"],
        "半角" => &["ASC"],
        "全角" => &["DBCS"],
        "もじすう" | "文字数" => &["LEN"],
        "きょう" | "今日" | "本日" => &["TODAY"],
        "現在日時" => &["NOW"],
        "げつまつ" | "月末" => &["EOMONTH"],
        "営業日" => &["WORKDAY", "NETWORKDAYS", "WORKDAY.INTL", "NETWORKDAYS.INTL"],
        _ => &[],
    }
}

fn split(input: &str, cursor: Option<State>) -> Option<(&str, &str, &str)> {
    if !input.starts_with(['=', '＝']) {
        return None;
    }
    let left = match cursor {
        Some(State::Selection { .. }) => return None,
        Some(State::Index(i)) => prefix(input, i),
        None => input,
    };
    let start = left.trim_end_matches(|c: char| c.is_alphabetic() || matches!(c, '.' | '．'));
    // Only offer a full-width equals shortcut at the very start. A committed
    // text cell, quoted literal or earlier expression must stay untouched.
    if input.starts_with('＝') && start != "＝" {
        return None;
    }
    let token = &left[start.len()..];
    let start = if start == "＝" { "=" } else { start };
    let right = &input[left.len()..];
    let rest = right.trim_start_matches(|c: char| c.is_alphabetic() || matches!(c, '.' | '．'));
    if rest.starts_with('(') {
        return Some((start, token, rest));
    }
    if right != rest
        || (!rest.is_empty()
            && !rest.starts_with([',', ';', ')', '+', '-', '*', '/', '^', '&', '=', '<', '>']))
    {
        return None;
    }
    Some((start, token, rest))
}

// Keep the workbook lookup lazy. Plain ASCII drafts and localized punctuation
// alone do not need to parse workbook.xml. Protect all scopes since the input
// can refer to a name qualified by another sheet. A malformed name list must
// not authorize rewriting a possible reference.
pub(super) struct FormulaNames<'a> {
    doc: &'a crate::model::Document,
    names: std::cell::OnceCell<Option<std::collections::HashSet<String>>>,
}

impl<'a> FormulaNames<'a> {
    pub(super) fn new(doc: &'a crate::model::Document) -> Self {
        Self { doc, names: Default::default() }
    }

    fn contains(&self, token: &str) -> bool {
        self.names.get_or_init(|| {
            crate::defined_names::list(self.doc).ok().map(|entries| {
                entries.into_iter().map(|entry| entry.key.name.to_lowercase()).collect()
            })
        }).as_ref().is_none_or(|names| names.contains(&token.to_lowercase()))
    }

    pub(super) fn suggestions(&self, input: &str, cursor: Option<State>) -> Vec<&'static str> {
        let options = suggestions(input, cursor);
        if !options.is_empty()
            && let Some((_, token, _)) = split(input, cursor)
            && !token.is_ascii() && self.contains(token)
        {
            return Vec::new();
        }
        options
    }

    pub(super) fn narrow(&self, input: &str) -> Option<String> {
        narrow_formula(input, |token| self.contains(token))
    }
}

fn suggestions(input: &str, cursor: Option<State>) -> Vec<&'static str> {
    let Some((start, token, _)) = split(input, cursor) else {
        return vec![];
    };
    if token.len() < 2
        || !start
            .trim_end()
            .ends_with(['=', '(', ',', ';', '+', '-', '*', '/', '^', '&', '<', '>'])
        || !matches!(scan(start), Some((_, true)))
    {
        return vec![];
    }
    let folded;
    let token = if token.is_ascii() {
        token
    } else if token.chars().all(|c| c.is_ascii() || matches!(c, 'Ａ'..='Ｚ' | 'ａ'..='ｚ' | '．')) {
        folded = token.chars().map(|c| {
            if c.is_ascii() { c } else { char::from_u32(c as u32 - 0xfee0).unwrap() }
        }).collect::<String>();
        if folded.len() < 2 {
            return vec![];
        }
        &folded
    } else {
        return japanese_functions(token).to_vec();
    };
    let mut names: Vec<_> = FUNCTION_GUIDES
        .iter()
        .map(|pair| pair.0)
        .filter(|name| {
            name.get(..token.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(token))
        })
        .collect();
    names.sort_unstable_by_key(|s| (s.len(), *s));
    // Preserve the established Tab shortcut when ROW and ROWS also match.
    if token.eq_ignore_ascii_case("ro") {
        if let Some(i) = names.iter().position(|name| *name == "ROUND") {
            names[..=i].rotate_right(1);
        }
    }
    names
}

pub(super) fn complete(input: &str, cursor: Option<State>, name: &str) -> Option<(String, usize)> {
    use unicode_segmentation::UnicodeSegmentation;
    let (start, _, rest) = split(input, cursor)?;
    let mut draft = format!("{start}{name}(");
    let no_args = FUNCTION_GUIDES.iter().any(|&(f, args)| f == name && args.is_empty());
    if no_args && (!rest.starts_with('(') || rest.starts_with("()")) {
        draft.push(')');
        let position = draft.graphemes(true).count();
        draft.push_str(rest.strip_prefix("()").unwrap_or(rest));
        return Some((draft, position));
    }
    let position = draft.graphemes(true).count();
    if let Some(args) = rest.strip_prefix('(') {
        draft.push_str(args);
    } else if !rest.is_empty() {
        draft.push(')');
        draft.push_str(rest);
    }
    Some((draft, position))
}

#[test]
fn argumentless_calls_leave_the_cursor_after_the_closing_parenthesis() {
    assert_eq!(suggestions("=tod", None), ["TODAY"]);
    assert_eq!(complete("=tod", None, "TODAY").unwrap(), ("=TODAY()".into(), 8));
    for expr in ["=INT(now)", "=INT(now())"] {
        let result = complete(expr, Some(State::Index(8)), "NOW").unwrap();
        assert_eq!(result, ("=INT(NOW())".into(), 10));
    }
    assert_eq!(hint("=now(").unwrap().0, "NOW  引数なし");
    assert_eq!(hint("=datedif(A1,B1,").unwrap().0, "DATEDIF  単位");
}

#[test]
fn completion_only_changes_an_unquoted_function_prefix() {
    assert_eq!(
        suggestions("=su", None),
        ["SUM", "SUMIF", "SUMIFS", "SUBTOTAL", "SUBSTITUTE", "SUMPRODUCT"]
    );
    assert_eq!(suggestions("=IF(A1, sumif", None), ["SUMIF", "SUMIFS"]);
    assert_eq!(
        complete("=IF(A1, sumif", None, "SUMIFS").unwrap().0,
        "=IF(A1, SUMIFS("
    );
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

#[test]
fn repair_nested_function_preserves_arguments_and_cursor() {
    use unicode_segmentation::UnicodeSegmentation;
    let left = "=IF(A1=\"👩‍💻\",su";
    let cursor = Some(State::Index(left.graphemes(true).count()));
    let input = format!("{left}mm(B1:B3),0)");
    assert_eq!(suggestions(&input, cursor)[0], "SUM");
    let (fixed, i) = complete(&input, cursor, "SUM").unwrap();
    assert_eq!(fixed, "=IF(A1=\"👩‍💻\",SUM(B1:B3),0)");
    assert_eq!(prefix(&fixed, i), "=IF(A1=\"👩‍💻\",SUM(");
    assert_eq!(
        complete(&format!("{left},0)"), cursor, "SUM").unwrap().0,
        "=IF(A1=\"👩‍💻\",SUM(),0)"
    );
    for suffix in ["1", "m2", "!A1", "_sales", "表"] {
        assert!(suggestions(&format!("{left}{suffix}"), cursor).is_empty());
    }
    assert!(suggestions(&input, Some(State::Selection { start: 0, end: 2 })).is_empty());
}

pub(super) fn reference_slot(input: &str, cursor: Option<State>) -> (&str, usize) {
    if !input.starts_with('=') {
        return ("", 0);
    }
    let (left, right) = match cursor {
        None => return (input, 0),
        Some(State::Index(i)) => (i, i),
        Some(State::Selection { start, end }) => (start.min(end), start.max(end)),
    };
    let before = prefix(input, left);
    let after = &input[prefix(input, right).len()..];
    let next = after.trim_start();
    if !next.is_empty()
        && !next.starts_with([
            ',', ';', ')', '+', '-', '*', '/', '^', '&', '=', '<', '>', ':', '%',
        ])
    {
        return ("", 0);
    }
    (before, after.len())
}

#[test]
fn japanese_terms_complete_only_at_formula_boundaries() {
    assert_eq!(suggestions("=合計", None)[0], "SUM");
    assert_eq!(suggestions("=IF(A1,ふりがな", None), ["PHONETIC"]);
    assert_eq!(complete("=今日", None, "TODAY").unwrap(), ("=TODAY()".into(), 8));
    assert_eq!(complete("=返済額(0,12,120)", Some(State::Index(4)), "PMT").unwrap().0, "=PMT(0,12,120)");
    for input in ["=売上合計", "=合", "=表[合計", "=合計!A1", "=IF(A1,\"合計", "=SUM(東京!合計"] {
        assert!(suggestions(input, None).is_empty(), "{input}");
    }
    assert_eq!(hint("=PMT(A1,A2,").unwrap().0, "PMT  現在価値");
    assert_eq!(hint("=NPV(A1,B1,C1,").unwrap().0, "NPV  値3");
    assert_eq!(hint("=STDEV.S(B1,C1,").unwrap().0, "STDEV.S  数値3");
}

#[test]
fn ime_shortcuts_fold_only_the_function_being_completed() {
    for input in ["＝合計", "＝ごうけい", "=Ｓｕ", "＝ＳＵＭ"] {
        assert_eq!(suggestions(input, None)[0], "SUM");
        assert_eq!(complete(input, None, "SUM").unwrap(), ("=SUM(".into(), 5));
    }
    assert_eq!(suggestions("=ceiling．ｍ", None), ["CEILING.MATH"]);
    let draft = r#"=IF(A1="＝ＡＢ",へいきん"#;
    assert_eq!(suggestions(draft, None)[0], "AVERAGE");
    assert_eq!(complete(draft, None, "AVERAGE").unwrap().0, r#"=IF(A1="＝ＡＢ",AVERAGE("#);
    for text in ["＝Ｓ", "＝メモ+合計", "＝商品名", "＝東京!合計", "ＳＵＭ"] {
        assert!(suggestions(text, None).is_empty(), "{text}");
    }
}

/// Convert an explicitly requested draft only. Keep strings, quoted sheet
/// names and bracketed references verbatim, including escaped delimiters.
fn narrow_formula(input: &str, defined: impl Fn(&str) -> bool) -> Option<String> {
    if !input.starts_with(['=', '＝']) || input.is_ascii() {
        return None;
    }
    fn narrow(c: char) -> char {
        match c {
            'Ａ'..='Ｚ' | 'ａ'..='ｚ' | '０'..='９' | '＝' | '＋' | '－' | '＊'
            | '／' | '％' | '＾' | '＆' | '＜' | '＞' | '（' | '）' | '，' | '．'
            | '：' | '；' | '＄' | '！' | '｛' | '｝' | '＃' | '＠' | '＿' =>
                char::from_u32(c as u32 - 0xfee0).unwrap(),
            '、' => ',',
            '。' => '.',
            '−' => '-',
            '　' => ' ',
            _ => c,
        }
    }
    let mut out = String::with_capacity(input.len());
    let mut chars = input.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let end = match c {
            '"' | '\'' | '＂' | '＇' => Some(c),
            '“' => Some('”'),
            '‘' => Some('’'),
            _ => None,
        };
        if let Some(end) = end {
            let delimiter = if matches!(c, '"' | '＂' | '“') { '"' } else { '\'' };
            out.push(delimiter);
            loop {
                let (_, ch) = chars.next()?;
                if ch == end {
                    out.push(delimiter);
                    if chars.next_if(|&(_, next)| next == end).is_none() {
                        break;
                    }
                    out.push(delimiter);
                } else {
                    if ch == delimiter {
                        out.push(delimiter);
                    }
                    out.push(ch);
                }
            }
        } else if c == '[' {
            let mut depth = 1;
            while depth > 0 {
                match chars.next()?.1 {
                    '[' => depth += 1,
                    ']' => depth -= 1,
                    '\'' => { chars.next()?; }
                    _ => {}
                }
            }
            let end = chars.peek().map_or(input.len(), |&(pos, _)| pos);
            out.push_str(&input[i..end]);
        } else if c.is_alphanumeric() || matches!(c, '_' | '＿' | '.' | '．' | '\\') {
            while chars.next_if(|&(_, ch)| {
                ch.is_alphanumeric() || matches!(ch, '_' | '＿' | '.' | '．' | '\\')
            }).is_some() {}
            let end = chars.peek().map_or(input.len(), |&(pos, _)| pos);
            let token = &input[i..end];
            // Unquoted sheet and table identifiers can contain full-width ASCII.
            if input[end..].starts_with(['!', '！', '['])
                || (token.chars().any(|ch| narrow(ch) != ch)
                    && !token.chars().all(|ch| matches!(narrow(ch), '0'..='9' | '.'))
                    && defined(token))
            {
                out.push_str(token);
            } else {
                out.extend(token.chars().map(narrow));
            }
        } else {
            out.push(narrow(c));
        }
    }
    (out != input).then_some(out)
}

#[test]
fn narrow_ime_formula_keeps_literals_and_qualified_references() {
    let narrow_formula = |input: &str| narrow_formula(input, |_| false);
    assert_eq!(narrow_formula("＝ＳＵＭ（＄Ａ＄１：Ａ３、１２。５）").unwrap(), "=SUM($A$1:A3,12.5)");
    assert_eq!(narrow_formula("＝ＩＦ（売上１！Ｂ２＞０，＂Ａ１、🦀＂，＇本社Ａ＇！Ｃ２）").unwrap(),
        r#"=IF(売上１!B2>0,"Ａ１、🦀",'本社Ａ'!C2)"#);
    assert_eq!(narrow_formula(r#"=SUM(表１[[#Data],[金額２]],'西''Ａ'!Ａ２)&"Ｘ""Ｙ""#).unwrap(),
        r#"=SUM(表１[[#Data],[金額２]],'西''Ａ'!A2)&"Ｘ""Ｙ""#);
    for input in ["Ａ１", "'＝Ａ１", "=A1", "＝Ａ１+＂未確定", "=表[列１", r#"="Ａ１""#] {
        assert!(narrow_formula(input).is_none(), "{input}");
    }
}

#[test]
fn names_win_over_ime_shortcuts_and_width_conversion() {
    use crate::model::{Document, Kind, XlsDefinedName};
    let mut doc = Document::new(Kind::Spreadsheet);
    for (name, scope) in [("合計", None), ("税率１", None), ("Ａ１", Some(0)), ("価格.Ｂ", None)] {
        doc.xls_defined_names.push(XlsDefinedName {
            name: name.into(), scope, formula: Some("42".into()), hidden: true,
        });
    }
    let names = FormulaNames::new(&doc);
    assert!(names.suggestions("=合計", None).is_empty());
    assert!(names.suggestions("=IF(1,合計", None).is_empty());
    assert_eq!(names.suggestions("=ごうけい", None)[0], "SUM");
    assert_eq!(names.narrow("＝ＳＵＭ（税率１、Ａ１、Ｂ２、価格.ｂ）").unwrap(),
        "=SUM(税率１,Ａ１,B2,価格.ｂ)");
    assert!(names.narrow("=税率１+Ａ１").is_none());
}
