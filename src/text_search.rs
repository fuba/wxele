use std::{borrow::Cow, ops::Range};
use unicode_normalization::{UnicodeNormalization, is_nfc};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

fn complete_graphemes(text: &str, range: &Range<usize>) -> bool {
    [range.start, range.end].into_iter().all(|offset| {
        GraphemeCursor::new(offset, text.len(), true)
            .is_boundary(text, 0)
            .unwrap_or(false)
    })
}

pub(crate) struct Search<'a> {
    needle: Cow<'a, str>,
    canonical: bool,
    whole: bool,
    ignore_width: bool,
    caseless: Option<regex::Regex>,
    wildcard: Option<regex::Regex>,
}

impl<'a> Search<'a> {
    pub(crate) fn new(needle: &'a str, canonical: bool) -> Self {
        let needle = if canonical && !is_nfc(needle) {
            Cow::Owned(needle.nfc().collect())
        } else {
            Cow::Borrowed(needle)
        };
        Self { needle, canonical, whole: false, ignore_width: false, caseless: None, wildcard: None }
    }

    pub(crate) fn ignore_width(mut self, enabled: bool) -> Self {
        if enabled {
            self.ignore_width = true;
            self.needle = Cow::Owned(Self::fold_width(&self.needle).collect());
        }
        self
    }

    // Restrict compatibility decomposition to width variants. NFKC over
    // the entire paragraph would also turn ① into 1 and ㍿ into 株式会社.
    fn fold_width(text: &str) -> impl Iterator<Item = char> + '_ {
        text.chars().map(|ch| match ch {
            '！'..='～' => char::from_u32(ch as u32 - 0xfee0).unwrap(),
            '　' => ' ',
            '｡'..='ﾟ' | '￠'..='￦' => std::iter::once(ch).nfkc().next().unwrap(),
            _ => ch,
        }).nfc()
    }

    pub(crate) fn whole_cell(mut self, enabled: bool) -> Self {
        self.whole = enabled;
        self
    }

    // Compile once per search, after normalizing the literal query.
    pub(crate) fn sheet_options(
        self, width: bool, whole: bool, ignore_case: bool, wildcards: bool,
    ) -> Result<Self, regex::Error> {
        let mut search = self.ignore_width(width).whole_cell(whole);
        if wildcards {
            // Frame each grapheme so that ? cannot split a combining sequence
            // or a joined emoji. Only the two wildcard operators emit regex.
            let mut pattern = String::new();
            if whole {
                pattern.push_str(r"\A");
            }
            let mut chars = search.needle.graphemes(true).peekable();
            while let Some(cluster) = chars.next() {
                match cluster {
                    "*" => {
                        pattern.push_str(r"(?:\x00[^\x00\x02]*\x02)*");
                        while chars.next_if_eq(&"*").is_some() {}
                    }
                    "?" => pattern.push_str(r"\x00[^\x00\x02]*\x02"),
                    literal => {
                        let literal = if literal == "~" {
                            chars.next_if(|c| matches!(*c, "*" | "?" | "~")).unwrap_or("~")
                        } else {
                            literal
                        };
                        let mut framed = String::new();
                        Self::frame(&mut framed, literal.chars());
                        pattern.push_str(&regex::escape(&framed));
                    }
                }
            }
            if whole {
                pattern.push_str(r"\z");
            }
            search.wildcard = Some(regex::RegexBuilder::new(&pattern)
                .case_insensitive(ignore_case)
                .build()?);
        } else if ignore_case {
            search.caseless = Some(regex::RegexBuilder::new(&regex::escape(&search.needle))
                .case_insensitive(true)
                .build()?);
        }
        Ok(search)
    }

    fn frame(out: &mut String, chars: impl Iterator<Item = char>) {
        out.push('\0');
        for c in chars {
            if c <= '\x02' {
                out.push('\x01');
                out.push((b'0' + c as u8) as char);
            } else {
                out.push(c);
            }
        }
        out.push('\x02');
    }

    fn wildcard_ranges(&self, pattern: &regex::Regex, text: &str, first: bool) -> Vec<Range<usize>> {
        let mut framed = String::with_capacity(text.len());
        let mut offsets = Vec::new();
        for (start, cluster) in text.grapheme_indices(true) {
            offsets.push((framed.len(), start));
            if self.ignore_width {
                Self::frame(&mut framed, Self::fold_width(cluster));
            } else {
                Self::frame(&mut framed, cluster.nfc());
            }
        }
        offsets.push((framed.len(), text.len()));
        let original = |i| offsets.binary_search_by_key(&i, |p| p.0).ok().map(|n| offsets[n].1);
        pattern.find_iter(&framed)
            .filter(|m| !m.is_empty())
            .take(if first { 1 } else { usize::MAX })
            .filter_map(|m| Some(original(m.start())?..original(m.end())?))
            .collect()
    }

    fn matches<'b>(&'b self, text: &'b str) -> impl Iterator<Item = (usize, &'b str)> + 'b {
        let exact = self.caseless.is_none().then(|| text.match_indices(self.needle.as_ref()));
        exact.into_iter().flatten().chain(self.caseless.iter().flat_map(move |pattern| {
            pattern.find_iter(text).map(|m| (m.start(), m.as_str()))
        }))
    }

    fn equals(&self, text: &str) -> bool {
        if let Some(pattern) = &self.caseless {
            let normalized: Cow<'_, str> = if self.ignore_width {
                Cow::Owned(Self::fold_width(text).collect())
            } else if self.canonical && !is_nfc(text) {
                Cow::Owned(text.nfc().collect())
            } else {
                Cow::Borrowed(text)
            };
            return pattern.find(&normalized)
                .is_some_and(|m| m.start() == 0 && m.end() == normalized.len());
        }
        if self.ignore_width {
            return Self::fold_width(text).eq(self.needle.chars());
        }
        text == self.needle || (self.canonical && text.nfc().eq(self.needle.chars()))
    }

    pub(crate) fn replace(&self, text: &str, replacement: &str) -> Option<String> {
        self.replace_with_ranges(text, replacement)
            .map(|(value, _)| value)
    }

    pub(crate) fn replace_with_ranges(
        &self,
        text: &str,
        replacement: &str,
    ) -> Option<(String, Vec<Range<usize>>)> {
        let mut ranges = self.ranges(text);
        ranges.retain(|range| text[range.clone()] != *replacement);
        if ranges.is_empty() {
            return None;
        }
        let mut result = String::new();
        let mut copied = 0;
        for range in &ranges {
            result.push_str(&text[copied..range.start]);
            result.push_str(replacement);
            copied = range.end;
        }
        result.push_str(&text[copied..]);
        Some((result, ranges))
    }

    pub(crate) fn ranges(&self, text: &str) -> Vec<Range<usize>> {
        if self.needle.is_empty() {
            return Vec::new();
        }
        if let Some(pattern) = &self.wildcard {
            return self.wildcard_ranges(pattern, text, false);
        }
        if self.whole {
            return self.equals(text).then_some(0..text.len()).into_iter().collect();
        }
        let complete = |range: &Range<usize>| !self.canonical || complete_graphemes(text, range);
        if !self.ignore_width && (!self.canonical || is_nfc(text)) {
            return self.matches(text)
                .map(|(start, value)| start..start + value.len())
                .filter(complete)
                .collect();
        }
        let mut normalized = String::with_capacity(text.len());
        let mut changes = Vec::new();
        for (start, cluster) in text.grapheme_indices(true) {
            let normalized_start = normalized.len();
            if self.ignore_width {
                normalized.extend(Self::fold_width(cluster));
            } else {
                normalized.extend(cluster.nfc());
            }
            if normalized[normalized_start..] != *cluster {
                changes.push((
                    normalized_start..normalized.len(),
                    start..start + cluster.len(),
                ));
            }
        }
        // A boundary within a rewritten cluster may have no equivalent byte
        // position in the source. Avoid selecting or deleting unrelated marks.
        let source_offset = |offset| {
            let next = changes.partition_point(|(range, _)| range.end <= offset);
            if changes
                .get(next)
                .is_some_and(|(range, _)| offset > range.start)
            {
                return None;
            }
            Some(if next == 0 {
                offset
            } else {
                let (normalized, original) = &changes[next - 1];
                original.end + offset - normalized.end
            })
        };
        self.matches(&normalized)
            .filter_map(|(start, value)| {
                Some(source_offset(start)?..source_offset(start + value.len())?)
            })
            .filter(complete)
            .collect()
    }

    pub(crate) fn contains(&self, text: &str) -> bool {
        if self.needle.is_empty() {
            return false;
        }
        if let Some(pattern) = &self.wildcard {
            return !self.wildcard_ranges(pattern, text, true).is_empty();
        }
        if self.whole {
            return self.equals(text);
        }
        if !self.ignore_width && (!self.canonical || is_nfc(text)) {
            return self.matches(text)
                .any(|(start, value)| {
                    !self.canonical || complete_graphemes(text, &(start..start + value.len()))
                });
        }
        !self.ranges(text).is_empty()
    }
}

#[test]
fn caseless_sheet_literals_keep_unicode_source_offsets() {
    let search = Search::new("a.+é", true).sheet_options(true, false, true, false).unwrap();
    let text = "👩‍💻 Ａ．＋E\u{301} Axyé a.+é 葛\u{e0100}";
    assert_eq!(search.replace(text, "品").unwrap(), "👩‍💻 品 Axyé 品 葛\u{e0100}");
    let whole = Search::new("σ", true).sheet_options(false, true, true, false).unwrap();
    assert!(whole.contains("ς"));
    assert!(!whole.contains("Σ2"));
    let search = Search::new("s", true).sheet_options(false, false, true, false).unwrap();
    assert_eq!(search.replace("ſS商品", "s").unwrap(), "ss商品");
}

#[test]
fn canonical_search_preserves_emoji_and_ideographic_variation_sequences() {
    for suffix in ["", "か\u{3099}"] {
        let text = format!("👩‍💻 👩 葛\u{e0100} 葛 🇯🇵 {suffix}");
        assert_eq!(
            Search::new("👩", true).replace(&text, "人").unwrap(),
            format!("👩‍💻 人 葛\u{e0100} 葛 🇯🇵 {suffix}")
        );
        assert_eq!(Search::new("葛", true).ranges(&text).len(), 1);
        assert!(Search::new("🇯", true).ranges(&text).is_empty());
        assert_eq!(Search::new("🇯🇵", true).ranges(&text).len(), 1);
        assert_eq!(Search::new("👩", false).ranges(&text).len(), 2);
    }
}

#[test]
fn width_matching_preserves_unrelated_compatibility_chars_and_graphemes() {
    let fold = |query| Search::new(query, true).ignore_width(true);
    assert!(!Search::new("ABC", true).contains("ＡＢＣ"));
    assert!(!fold("株式会社").contains("㍿"));
    assert!(!fold("1").contains("①"));
    assert!(!fold("ｶ").contains("ガ"));
    assert!(!fold("👩").contains("👩‍💻"));
    assert!(fold("ﾊﾟﾝ").whole_cell(true).contains("パン"));
    assert_eq!(fold("Ａ ガ").replace("①A　ｶﾞ👩‍💻Ａ ガ㍿", "本").unwrap(), "①本👩‍💻本㍿");
}

#[test]
fn sheet_wildcards_use_source_graphemes_and_literal_replacements() {
    let query = |q, whole| Search::new(q, true).sheet_options(true, whole, true, true).unwrap();
    let search = query("店?-?", false);
    assert_eq!(search.replace("a店👩‍💻-ｶﾞ 店e\u{301}-Z", "$1").unwrap(), "a$1 $1");
    assert!(query("Ａ**?Z", true).contains("a\n👩‍💻z"));
    assert!(!query("A?Z", true).contains("a\n👩‍💻z"));
    assert!(query("~*~?~~", true).contains("*?~"));
    assert!(!query("?", false).contains(""));
    assert_eq!(query("*", false).replace("東京\n大阪", "x").unwrap(), "x");
    assert_eq!(query("?", false).replace("\0\x01\x02", "x").unwrap(), "xxx");
    assert!(!query("a.+", false).contains("abc"));
}
