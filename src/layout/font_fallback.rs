use crate::model::Style;
use cosmic_text::{FontSystem, fontdb};
use std::collections::{BTreeSet, HashMap};
use ttf_parser::{
    Face, GlyphId, Tag,
    gsub::{SingleSubstitution, SubstitutionSubtable},
};
use unicode_normalization::{UnicodeNormalization, char::canonical_combining_class};
use unicode_script::{Script, UnicodeScript};
use unicode_segmentation::UnicodeSegmentation;

type ChoiceKey = (Option<fontdb::ID>, bool, bool, String);
type GlyphChoice = Option<(fontdb::ID, u16)>;
type VerticalGlyphKey = (fontdb::ID, u16, Option<(char, char)>);

#[derive(Clone, Copy)]
enum CjkPreference {
    Regional(&'static str),
    Mixed(Option<&'static str>),
    Unspecified,
}

pub(super) fn has_regional_cjk_preference(locale: &str) -> bool {
    locale_cjk_family(locale).is_some()
}

fn cjk_preference(text: &str, locale: &str) -> CjkPreference {
    let regional = locale_cjk_family(locale);
    let mut strong = None;
    let mut mixed = false;
    let mut han = false;
    let mut punctuation = false;
    for character in text.chars() {
        punctuation |= cjk_punctuation(character);
        han |= character.script() == Script::Han;
        if let Some(family) = strong_cjk_family(character) {
            mixed |= *strong.get_or_insert(family) != family;
        }
    }
    if mixed {
        return CjkPreference::Mixed(regional);
    }
    let family = strong.map(|family| bopomofo_regional_family(family, regional)).or_else(|| {
        regional
            .filter(|_| han || punctuation)
            .or(han.then_some("Noto Sans CJK SC"))
    });
    family.map_or(CjkPreference::Unspecified, CjkPreference::Regional)
}

fn bopomofo_regional_family(
    family: &'static str,
    regional: Option<&'static str>,
) -> &'static str {
    match (family, regional) {
        ("Noto Sans CJK TC", Some("Noto Sans CJK HK")) => "Noto Sans CJK HK",
        _ => family,
    }
}

fn locale_cjk_family(locale: &str) -> Option<&'static str> {
    let locale = locale.trim().split(['.', '@']).next().unwrap_or_default();
    let mut tags = locale.split(['-', '_']);
    match tags.next()?.to_ascii_lowercase().as_str() {
        "ja" => Some("Noto Sans CJK JP"),
        "ko" => Some("Noto Sans CJK KR"),
        "zh" => {
            let tags: Vec<_> = tags
                .take_while(|tag| tag.len() > 1)
                .map(str::to_ascii_lowercase)
                .collect();
            if tags.iter().any(|tag| tag == "hans") {
                Some("Noto Sans CJK SC")
            } else if tags.iter().any(|tag| matches!(tag.as_str(), "hk" | "mo")) {
                Some("Noto Sans CJK HK")
            } else if tags.iter().any(|tag| tag == "hant") {
                Some("Noto Sans CJK TC")
            } else {
                tags.iter().find_map(|tag| match tag.as_str() {
                    "tw" => Some("Noto Sans CJK TC"),
                    "cn" | "sg" => Some("Noto Sans CJK SC"),
                    _ => None,
                })
            }
        }
        _ => None,
    }
}

fn kana_length_mark(ch: char) -> bool {
    matches!(ch, '\u{30fc}' | '\u{ff70}')
}

fn strong_cjk_family(ch: char) -> Option<&'static str> {
    match ch.script() {
        Script::Hiragana | Script::Katakana => Some("Noto Sans CJK JP"),
        Script::Hangul => Some("Noto Sans CJK KR"),
        Script::Bopomofo => Some("Noto Sans CJK TC"),
        _ if kana_length_mark(ch) => Some("Noto Sans CJK JP"),
        _ => None,
    }
}

fn east_asian_character(ch: char) -> bool {
    matches!(
        ch.script(),
        Script::Han | Script::Hiragana | Script::Katakana | Script::Hangul | Script::Bopomofo
    ) || cjk_punctuation(ch)
        || kana_length_mark(ch)
}

fn ideographic_variation(cluster: &str) -> Option<(char, char)> {
    let mut characters = cluster.chars();
    let base = characters.next()?;
    let selector = characters.next()?;
    (base.script() == Script::Han
        && matches!(selector, '\u{fe00}'..='\u{fe0d}' | '\u{e0100}'..='\u{e01ef}')
        && characters.next().is_none())
    .then_some((base, selector))
}

fn cjk_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '\u{3000}'..='\u{303f}'
            | '\u{30fb}'
            | '\u{fe10}'..='\u{fe19}'
            | '\u{fe30}'..='\u{fe4f}'
            | '\u{fe50}'..='\u{fe6b}'
            | '\u{ff01}'..='\u{ff0f}'
            | '\u{ff1a}'..='\u{ff20}'
            | '\u{ff3b}'..='\u{ff40}'
            | '\u{ff5b}'..='\u{ff65}'
    )
}
#[derive(Default)]
pub(crate) struct ClusterFallback {
    pub(super) document_language: Option<String>,
    pub(super) ignore_style_language: bool,
    faces: usize,
    choices: HashMap<ChoiceKey, Option<String>>,
    coverage: HashMap<(fontdb::ID, String), bool>,
    vertical: HashMap<VerticalGlyphKey, GlyphChoice>,
}

fn vertical_substitute(face: &Face<'_>, original: GlyphId) -> Option<GlyphId> {
    let table = face.tables().gsub?;
    [b"vrt2", b"vert"].into_iter().find_map(|tag| {
        let feature = table.features.find(Tag::from_bytes(tag))?;
        let mut glyph = original;
        for index in feature.lookup_indices {
            let Some(lookup) = table.lookups.get(index) else {
                continue;
            };
            if let Some(replacement) = lookup
                .subtables
                .into_iter::<SubstitutionSubtable>()
                .find_map(|subtable| match subtable {
                    SubstitutionSubtable::Single(SingleSubstitution::Format1 {
                        coverage,
                        delta,
                    }) => coverage
                        .get(glyph)
                        .map(|_| GlyphId(glyph.0.wrapping_add_signed(delta))),
                    SubstitutionSubtable::Single(SingleSubstitution::Format2 {
                        coverage,
                        substitutes,
                    }) => substitutes.get(coverage.get(glyph)?),
                    _ => None,
                })
            {
                glyph = replacement;
            }
        }
        (glyph != original && glyph.0 > 0 && glyph.0 < face.number_of_glyphs()).then_some(glyph)
    })
}

impl ClusterFallback {
    fn refresh(&mut self, fonts: &FontSystem) {
        let count = fonts.db().faces().count();
        if self.faces != count {
            self.faces = count;
            self.choices.clear();
            self.coverage.clear();
            self.vertical.clear();
        }
    }

    pub(super) fn vertical_glyph(
        &mut self,
        fonts: &FontSystem,
        original: fontdb::ID,
        source_id: u16,
        punctuation: Option<(char, char)>,
    ) -> GlyphChoice {
        self.refresh(fonts);
        *self
            .vertical
            .entry((original, source_id, punctuation))
            .or_insert_with(|| {
                let db = fonts.db();
                let lookup = |id| {
                    let glyph = db
                        .with_face_data(id, |data, index| {
                            let face = Face::parse(data, index).ok()?;
                            let base = if id == original {
                                Some(GlyphId(source_id))
                            } else {
                                face.glyph_index(punctuation?.0)
                            };
                            base.and_then(|glyph| vertical_substitute(&face, glyph))
                                .or_else(|| face.glyph_index(punctuation?.1))
                        })
                        .flatten()?;
                    Some((id, glyph.0))
                };
                lookup(original).or_else(|| {
                    punctuation?;
                    let face = db.face(original)?;
                    let mut candidates: Vec<_> = db.faces().filter(|f| f.id != original).collect();
                    candidates.sort_by_key(|f| {
                        (f.style != face.style, f.weight.0.abs_diff(face.weight.0))
                    });
                    candidates.into_iter().find_map(|f| lookup(f.id))
                })
            })
    }

    fn query(fonts: &FontSystem, name: &str, style: &Style) -> Option<fontdb::ID> {
        fonts.db().query(&fontdb::Query {
            families: &[crate::font_assets::text_family(name)],
            weight: if style.bold {
                fontdb::Weight::BOLD
            } else {
                fontdb::Weight::NORMAL
            },
            style: if style.italic {
                fontdb::Style::Italic
            } else {
                fontdb::Style::Normal
            },
            ..Default::default()
        })
    }
    fn covers(&mut self, fonts: &FontSystem, id: fontdb::ID, normalized: &str) -> bool {
        let key = (id, normalized.to_owned());
        if let Some(value) = self.coverage.get(&key) {
            return *value;
        }
        let value = fonts
            .db()
            .with_face_data(id, |data, index| {
                let Ok(face) = ttf_parser::Face::parse(data, index) else {
                    return false;
                };
                if let Some((base, selector)) = ideographic_variation(normalized) {
                    return face.glyph_variation_index(base, selector).is_some();
                }
                normalized.chars().all(|c| {
                    face.glyph_index(c).is_some_and(|gid| {
                        // A remaining nonspacing mark must not introduce a spacing
                        // accent when canonical composition cannot consume it.
                        canonical_combining_class(c) == 0 || face.glyph_hor_advance(gid) == Some(0)
                    })
                })
            })
            .unwrap_or(false);
        self.coverage.insert(key, value);
        value
    }
    pub(crate) fn family(
        &mut self,
        fonts: &FontSystem,
        cluster: &str,
        style: &Style,
    ) -> Option<String> {
        const COLOR_EMOJI: &str = "Noto Color Emoji";
        if cluster.contains('\u{fe0e}') {
            return None;
        }
        if ideographic_variation(cluster).is_some() {
            self.refresh(fonts);
            let primary = Self::query(fonts, &style.font, style);
            let key = (primary, style.bold, style.italic, cluster.to_owned());
            if let Some(value) = self.choices.get(&key) {
                return value.clone();
            }
            let choice = if primary.is_some_and(|id| self.covers(fonts, id, cluster)) {
                None
            } else {
                let mut checked = BTreeSet::new();
                fonts
                    .db()
                    .faces()
                    .flat_map(|face| face.families.first())
                    .find_map(|(family, _)| {
                        let id = Self::query(fonts, family, style)?;
                        (Some(id) != primary
                            && checked.insert(id)
                            && self.covers(fonts, id, cluster))
                            .then(|| family.clone())
                    })
            };
            self.choices.insert(key, choice.clone());
            return choice;
        }
        let mut characters = cluster.chars();
        let regional_indicator = |c| ('\u{1f1e6}'..='\u{1f1ff}').contains(&c);
        let first = characters.next();
        let second = characters.next();
        let flag = first.is_some_and(regional_indicator)
            && second.is_some_and(regional_indicator)
            && characters.next().is_none();
        let keycap = first.is_some_and(|base| {
            matches!(base, '#' | '*' | '0'..='9')
                && matches!(
                    cluster.strip_prefix(base),
                    Some("\u{20e3}" | "\u{fe0f}\u{20e3}")
                )
        });
        // Unicode RGI subdivision flags: England, Scotland, and Wales.
        let subdivision_flag = matches!(
            cluster,
            "\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}"
                | "\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}"
                | "\u{1f3f4}\u{e0067}\u{e0062}\u{e0077}\u{e006c}\u{e0073}\u{e007f}"
        );
        let emoji_base = first.is_some_and(|c| {
            matches!(c, '🀄' | '🃏' | '\u{1f300}'..='\u{1faff}')
        });
        let pictograph = emoji_base && second.is_none();
        // These BMP symbols also take skin tones without an emoji selector.
        // Leave the unmodified text symbols in the document's own typeface.
        let toned_symbol = matches!(first, Some('☝' | '⛹' | '✊'..='✍'))
            && matches!(second, Some('\u{1f3fb}'..='\u{1f3ff}'));
        let emoji_sequence = toned_symbol
            || cluster.contains('\u{fe0f}')
            || (emoji_base
                && cluster
                    .chars()
                    .any(|c| c == '\u{200d}' || ('\u{1f3fb}'..='\u{1f3ff}').contains(&c)));
        if flag || keycap || subdivision_flag || pictograph || emoji_sequence {
            // Prefer a face that shapes the whole emoji sequence. Selectors and
            // joiners influence shaping but do not need standalone glyphs.
            self.refresh(fonts);
            if pictograph
                && Self::query(fonts, &style.font, style)
                    .is_some_and(|id| self.covers(fonts, id, cluster))
            {
                return None;
            }
            let components = cluster.replace(['\u{fe0f}', '\u{200d}'], "");
            return Self::query(fonts, COLOR_EMOJI, style)
                .filter(|&id| !components.is_empty() && self.covers(fonts, id, &components))
                .map(|_| COLOR_EMOJI.to_owned());
        }
        if cluster.is_ascii()
            || cluster.chars().any(|c| {
                c == '\u{200d}' || c == '\u{fe0f}' || (0x1f000..=0x1ffff).contains(&(c as u32))
            })
            || !cluster.nfd().any(|c| canonical_combining_class(c) > 0)
        {
            return None;
        }
        self.refresh(fonts);
        let normalized = cluster.nfc().collect::<String>();
        let primary = Self::query(fonts, &style.font, style);
        // A ready-made glyph does not need standalone combining marks. For
        // other spellings the shaper still needs coverage of their components.
        if cluster == normalized
            && cluster.chars().count() == 1
            && primary.is_some_and(|id| self.covers(fonts, id, cluster))
        {
            return None;
        }
        let key = (primary, style.bold, style.italic, cluster.to_owned());
        if let Some(value) = self.choices.get(&key) {
            return value.clone();
        }
        // Prefer coverage of canonical spellings and also check the actual
        // spelling, which can contain partially composed letters.
        let decomposed = normalized.nfd().collect::<String>();
        let mut covers_cluster = |id| {
            self.covers(fonts, id, &normalized)
                && (decomposed == normalized || self.covers(fonts, id, &decomposed))
                && (cluster == normalized || cluster == decomposed || self.covers(fonts, id, cluster))
        };
        if primary.is_some_and(&mut covers_cluster) {
            self.choices.insert(key, None);
            return None;
        }
        let mono = primary
            .and_then(|id| fonts.db().face(id))
            .is_some_and(|f| f.monospaced);
        let mut names = Vec::new();
        if mono {
            names.extend(
                [
                    "Consolas",
                    "Noto Sans Mono",
                    "DejaVu Sans Mono",
                    "Liberation Mono",
                    "Menlo",
                    "Courier New",
                ]
                .map(str::to_owned),
            );
        }
        names.extend(
            [
                // The portable font covers many combining sequences even when
                // the primary family cannot position the remaining marks.
                "DejaVu Sans",
                "Arial",
                "Segoe UI",
                "Noto Sans",
                "Liberation Sans",
                "Helvetica",
                "Tahoma",
            ]
            .map(str::to_owned),
        );
        let mut seen = BTreeSet::new();
        for name in fonts
            .db()
            .faces()
            .flat_map(|face| face.families.iter().map(|(name, _)| name))
        {
            if seen.insert(name.clone()) {
                names.push(name.clone());
            }
        }
        let result = names.into_iter().find(|name| {
            Self::query(fonts, name, style)
                .is_some_and(|id| Some(id) != primary && covers_cluster(id))
        });
        self.choices.insert(key, result.clone());
        result
    }
    pub(crate) fn ranges(
        &mut self,
        fonts: &FontSystem,
        text: &str,
        style: &Style,
    ) -> Vec<(std::ops::Range<usize>, String)> {
        self.ranges_with_styles(fonts, text, |_| style)
    }

    pub(crate) fn ranges_with_styles<'a>(
        &mut self,
        fonts: &FontSystem,
        text: &str,
        mut style_at: impl FnMut(usize) -> &'a Style,
    ) -> Vec<(std::ops::Range<usize>, String)> {
        let mut ranges = Vec::new();
        let mut offset = 0;
        let mut font_pairs = HashMap::new();
        let mut explicit_faces = HashMap::new();
        let mut refreshed = false;
        for line in text.split_inclusive(['\r', '\n', '\u{2028}', '\u{2029}']) {
            let locale = self.document_language.as_deref().unwrap_or(fonts.locale());
            let default = cjk_preference(line, locale);
            let default_region = locale_cjk_family(locale);
            let mut preferences = HashMap::new();
            let mut strong_families = line
                .char_indices()
                .filter_map(|(index, ch)| Some((index, strong_cjk_family(ch)?)))
                .peekable();
            let mut preceding_family = None;
            for (column, cluster) in line.grapheme_indices(true) {
                let start = offset + column;
                let style = style_at(start);
                // Spacing tone marks have Common script. Use the adjacent
                // syllable's coverage to decide whether they need fallback.
                let is_bopomofo = |ch: char| ch.script() == Script::Bopomofo;
                let syllable_letter = match cluster {
                    "ˉ" | "ˊ" | "ˇ" | "ˋ" => line[..column].chars().next_back(),
                    "˙" => line[column + cluster.len()..].chars().next(),
                    _ => None,
                }
                .filter(|&ch| is_bopomofo(ch));
                if let Some(name) = style.east_asian_font.as_deref()
                    && (syllable_letter.is_some() || cluster.chars().any(east_asian_character))
                {
                    let id = *explicit_faces
                        .entry((name, style.bold, style.italic))
                        .or_insert_with(|| Self::query(fonts, name, style));
                    if let Some(id) = id {
                        if !refreshed {
                            self.refresh(fonts);
                            refreshed = true;
                        }
                        if self.covers(fonts, id, cluster)
                            && let Some((family, _)) =
                                fonts.db().face(id).and_then(|face| face.families.first())
                        {
                            ranges.push((start..start + cluster.len(), family.clone()));
                            continue;
                        }
                    }
                }
                let language = if self.ignore_style_language {
                    None
                } else {
                    style.text_language.as_deref()
                };
                let (preference, region) = language.map_or((default, default_region), |tag| {
                    *preferences.entry(tag).or_insert_with(|| {
                        if let Some(region) = locale_cjk_family(tag) {
                            (cjk_preference(line, tag), Some(region))
                        } else {
                            (default, default_region)
                        }
                    })
                });
                let candidate = if let Some(letter) = syllable_letter {
                    strong_cjk_family(letter)
                } else {
                    match preference {
                        CjkPreference::Regional(name) => {
                            cluster.chars().any(east_asian_character).then_some(name)
                        }
                        CjkPreference::Mixed(ambiguous) => {
                            cluster.chars().find_map(strong_cjk_family).or_else(|| {
                                if !cluster.chars().any(east_asian_character) {
                                    return None;
                                }
                                ambiguous.or_else(|| {
                                    // Use the preceding script, or the first following
                                    // script when the line begins with ambiguous text.
                                    while strong_families
                                        .peek()
                                        .is_some_and(|&(index, _)| index < start - offset)
                                    {
                                        preceding_family =
                                            strong_families.next().map(|(_, name)| name);
                                    }
                                    preceding_family
                                        .or_else(|| strong_families.peek().map(|&(_, name)| name))
                                })
                            })
                        }
                        CjkPreference::Unspecified => None,
                    }
                };
                let candidate = candidate.map(|name| bopomofo_regional_family(name, region));
                let regional = candidate.and_then(|name| {
                    let pair = font_pairs
                        .entry((name, style.font.as_str(), style.bold, style.italic))
                        .or_insert_with(|| Self::regional_faces(fonts, name, style));
                    let (face, primary) = (*pair)?;
                    if !refreshed {
                        self.refresh(fonts);
                        refreshed = true;
                    }
                    let primary_covers = primary.is_some_and(|id| {
                        self.covers(fonts, id, cluster)
                            && syllable_letter.is_none_or(|letter| {
                                self.covers(fonts, id, letter.encode_utf8(&mut [0; 4]))
                            })
                    });
                    (!primary_covers && self.covers(fonts, face, cluster))
                        .then_some(name.to_owned())
                });
                if let Some(name) = regional.or_else(|| self.family(fonts, cluster, style)) {
                    ranges.push((start..start + cluster.len(), name));
                }
            }
            offset += line.len();
        }
        ranges
    }

    fn regional_faces(
        fonts: &FontSystem,
        name: &str,
        style: &Style,
    ) -> Option<(fontdb::ID, Option<fontdb::ID>)> {
        let face = fonts.db().face(Self::query(fonts, name, style)?)?;
        let path = match &face.source {
            fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => path,
            fontdb::Source::Binary(_) => return None,
        };
        if !crate::font_assets::paths().contains(path) {
            return None;
        }
        let primary = (style.font != "sans-serif")
            .then(|| Self::query(fonts, &style.font, style))
            .flatten();
        Some((face.id, primary))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the release fonts directory"]
    fn packaged_combining_fallback_covers_the_original_vietnamese_cluster() {
        use crate::layout::{Draw, TextEngine};

        let mut engine = TextEngine::with_locale("ja-JP".into());
        let style = Style {
            font: "Carlito".into(),
            ..Style::default()
        };
        for spelling in [
            "Tiếng Việt",
            "Tiê\u{0301}ng Viê\u{0323}t",
            "Tié\u{0302}ng Viẹ\u{0302}t",
            "Tie\u{0302}\u{0301}ng Vie\u{0323}\u{0302}t",
        ] {
            let (draws, _) = engine.shape(spelling, &style, 0., 0., 120., 18.);
            let glyphs: Vec<_> = draws
                .into_iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph),
                    _ => None,
                })
                .collect();
            assert!(!glyphs.is_empty());
            assert!(
                glyphs.iter().all(|glyph| glyph.id != 0),
                "missing glyph when shaping {spelling:?}"
            );
            assert_eq!(
                glyphs
                    .iter()
                    .map(|glyph| glyph.unicode.as_str())
                    .collect::<String>(),
                spelling
            );
            if spelling == "Tiếng Việt" {
                for glyph in glyphs {
                    let face = engine.fonts.db().face(glyph.font).unwrap();
                    assert!(
                        face.families.iter().any(|(name, _)| name == "Carlito"),
                        "{} uses {:?}",
                        glyph.unicode,
                        face.families,
                    );
                }
            }
        }
    }

    #[test]
    #[ignore = "requires the release fonts directory"]
    fn packaged_cjk_axis_labels_use_the_workbook_chart_style_in_preview_and_print() {
        use crate::formats::xlsx;
        use crate::layout::{self, Draw, PrintScope, TextEngine};
        use crate::model::{Content, Document, Kind};

        let mut book = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut book.content else {
            unreachable!();
        };
        let sheet = &mut sheets[0];
        sheet.ensure_cell(1, 1).input = "骨".into();
        sheet.ensure_cell(1, 2).input = "12".into();
        sheet.ensure_cell(2, 1).input = "海".into();
        sheet.ensure_cell(2, 2).input = "14".into();
        sheet.charts.push(
            serde_json::from_value(serde_json::json!({
                "title": "売上", "kind": "棒", "range": "A1:B2"
            }))
            .unwrap(),
        );
        book.recalculate();
        let mut package = xlsx::write(&book).unwrap();
        let xml = package
            .parts
            .iter_mut()
            .find(|(part, _)| part.starts_with("xl/charts/") && part.ends_with(".xml"))
            .map(|(_, xml)| xml)
            .unwrap();
        let original = std::str::from_utf8(xml).unwrap();
        assert!(original.contains("</c:catAx>"));
        *xml = original
            .replace(
                "</c:catAx>",
                r#"<c:txPr><a:bodyPr/><a:lstStyle><a:lvl1pPr><a:defRPr lang="zh-TW"/></a:lvl1pPr></a:lstStyle><a:p><a:pPr><a:defRPr sz="1000"/></a:pPr></a:p></c:txPr></c:catAx>"#,
            )
            .replace(
                "</c:chartSpace>",
                r#"<c:txPr><a:bodyPr/><a:p><a:pPr><a:defRPr lang="ja-JP"/></a:pPr></a:p></c:txPr></c:chartSpace>"#,
            )
            .into_bytes();
        let mut book = xlsx::read(package).unwrap();
        book.recalculate();
        let Content::Sheets(sheets) = &book.content else {
            unreachable!();
        };
        let mut engine = TextEngine::default();
        let surface =
            layout::chart_surface(&sheets[0], &sheets[0].charts[0], &mut engine, 400., 300.);
        let print = layout::print_pages_for(
            &book,
            &mut engine,
            PrintScope::Chart { sheet: 0, chart: 0 },
        )
        .unwrap();
        assert_eq!(print.len(), 1);
        for page in [&surface, &print[0]] {
            let label = page
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == "骨" => Some(glyph),
                    _ => None,
                })
                .expect("the category axis draws 骨");
            let face = engine.fonts.db().face(label.font).unwrap();
            assert_eq!(face.families[0].0, "Noto Sans CJK TC");
        }
    }

    #[test]
    #[ignore = "requires the release fonts directory"]
    fn packaged_cjk_is_used_by_print_shaping() {
        use crate::layout::{Draw, TextEngine};
        let mut engine = TextEngine::default();
        let (_, db) = engine.fonts.into_locale_and_db();
        engine.fonts = FontSystem::new_with_locale_and_db("en-US".into(), db);
        for (generic, expected) in [
            ("  Sans-Serif ", "DejaVu Sans"),
            ("SERIF", "Liberation Serif"),
            ("Monospace", "Liberation Mono"),
        ] {
            let style = Style {
                font: generic.into(),
                ..Style::default()
            };
            let (draws, _) = engine.shape("Latin 42", &style, 0., 0., 150., 18.);
            assert!(!draws.is_empty());
            for draw in draws {
                let Draw::Glyph(glyph) = draw else {
                    panic!("expected a glyph");
                };
                let face = engine.fonts.db().face(glyph.font).unwrap();
                assert!(face.families.iter().any(|(name, _)| name == expected));
            }
        }
        let mut portable = fontdb::Database::new();
        crate::font_assets::load_portable_fonts(&mut portable);
        let carlito = crate::font_assets::query_named_face(
            &portable,
            "calibri",
            fontdb::Query {
                weight: fontdb::Weight::BOLD,
                style: fontdb::Style::Italic,
                ..Default::default()
            },
        )
        .and_then(|id| portable.face(id))
        .expect("packaged Calibri fallback");
        assert_eq!(carlito.families[0].0, "Carlito");
        assert_eq!(carlito.weight, fontdb::Weight::BOLD);
        assert_eq!(carlito.style, fontdb::Style::Italic);
        for (requested, fallback) in [
            ("arial", "Liberation Sans"),
            ("times new roman", "Liberation Serif"),
            ("courier new", "Liberation Mono"),
        ] {
            let face = crate::font_assets::query_named_face(
                &portable,
                requested,
                fontdb::Query {
                    weight: fontdb::Weight::BOLD,
                    style: fontdb::Style::Italic,
                    ..Default::default()
                },
            )
            .and_then(|id| portable.face(id))
            .expect("packaged metric-compatible fallback");
            assert_eq!(face.families[0].0, fallback);
            assert_eq!(face.weight, fontdb::Weight::BOLD);
            assert_eq!(face.style, fontdb::Style::Italic);
        }
        for (name, expected) in [
            ("yu gothic", "Noto Sans CJK JP"),
            ("游ゴシック", "Noto Sans CJK JP"),
            ("@MS PGothic", "Noto Sans CJK JP"),
            ("メイリオ", "Noto Sans CJK JP"),
            ("yu mincho", "Noto Serif CJK JP"),
            ("ＭＳ 明朝", "Noto Serif CJK JP"),
            ("宋体", "Noto Serif CJK SC"),
            ("Microsoft YaHei", "Noto Sans CJK SC"),
            ("細明體", "Noto Serif CJK TC"),
            ("PMingLiU", "Noto Serif CJK TC"),
            ("MingLiU_HKSCS", "Noto Serif CJK HK"),
            ("微軟正黑體", "Noto Sans CJK TC"),
            ("바탕", "Noto Serif CJK KR"),
            ("Malgun Gothic", "Noto Sans CJK KR"),
        ] {
            for weight in [fontdb::Weight::NORMAL, fontdb::Weight::BOLD] {
                let face = crate::font_assets::query_named_face(
                    &portable,
                    name,
                    fontdb::Query {
                        weight,
                        ..Default::default()
                    },
                )
                .and_then(|id| portable.face(id))
                .expect("packaged CJK fallback");
                assert!(face.families.iter().any(|(name, _)| name == expected));
                assert_eq!(face.weight, weight);
            }
        }
        if crate::font_assets::canonical_family("Calibri") == Some("Carlito") {
            let style = Style {
                font: "Calibri".into(),
                ..Style::default()
            };
            let (draws, _) = engine.shape("1200", &style, 0., 0., 100., 18.);
            assert_eq!(draws.len(), 4);
            for draw in draws {
                let Draw::Glyph(glyph) = draw else {
                    panic!("expected a shaped digit")
                };
                let face = engine.fonts.db().face(glyph.font).unwrap();
                assert!(face.families.iter().any(|(name, _)| name == "Carlito"));
            }
        }
        let variation = "葛\u{e0100}";
        let style = Style {
            font: "DejaVu Sans".into(),
            text_language: Some("ja-JP".into()),
            ..Style::default()
        };
        assert_eq!(
            ClusterFallback::default().ranges(&engine.fonts, variation, &style),
            vec![(0..variation.len(), "Noto Sans CJK JP".into())]
        );
        let (draws, _) = engine.shape(variation, &style, 0., 0., 100., 18.);
        let [Draw::Glyph(glyph)] = draws.as_slice() else {
            panic!("expected one glyph for the ideographic variation sequence");
        };
        assert_eq!(glyph.unicode, variation);
        engine
            .fonts
            .db()
            .with_face_data(glyph.font, |data, index| {
                let face = Face::parse(data, index).unwrap();
                assert_eq!(
                    Some(GlyphId(glyph.id)),
                    face.glyph_variation_index('葛', '\u{e0100}')
                );
                assert_ne!(Some(GlyphId(glyph.id)), face.glyph_index('葛'));
            })
            .unwrap();
        let mixed = "見出し\r\n한국어 漢字\n中文";
        let ranges = ClusterFallback::default().ranges(&engine.fonts, mixed, &Style::default());
        assert_eq!(
            ranges
                .iter()
                .map(|(range, name)| (&mixed[range.clone()], name.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("見", "Noto Sans CJK JP"),
                ("出", "Noto Sans CJK JP"),
                ("し", "Noto Sans CJK JP"),
                ("한", "Noto Sans CJK KR"),
                ("국", "Noto Sans CJK KR"),
                ("어", "Noto Sans CJK KR"),
                ("漢", "Noto Sans CJK KR"),
                ("字", "Noto Sans CJK KR"),
                ("中", "Noto Sans CJK SC"),
                ("文", "Noto Sans CJK SC"),
            ]
        );
        let text = "前かな日 한글韓。";
        let families = ClusterFallback::default()
            .ranges(&engine.fonts, text, &Style::default())
            .into_iter()
            .map(|(range, name)| (&text[range], name))
            .collect::<HashMap<_, _>>();
        for symbol in ["前", "日"] {
            assert_eq!(families[symbol], "Noto Sans CJK JP");
        }
        for symbol in ["韓", "。"] {
            assert_eq!(families[symbol], "Noto Sans CJK KR");
        }
        for (locale, ambiguous) in [("ja-JP", "Noto Sans CJK JP"), ("ko-KR", "Noto Sans CJK KR")] {
            let text = "ヘッダー 한국어 漢字。";
            let mut fallback = ClusterFallback {
                document_language: Some(locale.into()),
                ..Default::default()
            };
            let families = fallback
                .ranges(&engine.fonts, text, &Style::default())
                .into_iter()
                .map(|(range, name)| (&text[range], name))
                .collect::<HashMap<_, _>>();
            assert_eq!(families["ー"], "Noto Sans CJK JP");
            assert_eq!(families["한"], "Noto Sans CJK KR");
            assert_eq!(families["漢"], ambiguous);
            assert_eq!(families["。"], ambiguous);
        }
        for (text, explicit, expected, bold) in [
            (
                "「日本語の見出し。」",
                "sans-serif",
                "Noto Sans CJK JP",
                true,
            ),
            ("（한국어 漢字）", "sans-serif", "Noto Sans CJK KR", false),
            (
                "日本語の見出し",
                "noto sans cjk tc",
                "Noto Sans CJK TC",
                false,
            ),
        ] {
            let style = Style {
                font: explicit.into(),
                bold,
                ..Default::default()
            };
            let (draws, _) = engine.shape(text, &style, 0., 0., 400., 18.);
            let mut seen = String::new();
            for glyph in draws.iter().filter_map(|draw| match draw {
                Draw::Glyph(glyph) if !glyph.unicode.trim().is_empty() => Some(glyph),
                _ => None,
            }) {
                let face = engine.fonts.db().face(glyph.font).unwrap();
                assert!(
                    face.families.iter().any(|(name, _)| name == expected),
                    "{face:?}"
                );
                let path = match &face.source {
                    fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => path,
                    other => panic!("expected a packaged file: {other:?}"),
                };
                assert!(
                    crate::font_assets::paths().contains(path),
                    "{}",
                    path.display()
                );
                seen.push_str(&glyph.unicode);
            }
            assert_eq!(seen, text.replace(' ', ""));
        }
        let runs = [crate::header_footer::Run {
            text: "月次売上集計".into(),
            style: Style::default(),
            script: 0,
            shadow: false,
            outline: false,
        }];
        for (locale, expected) in [
            ("ja-JP", "Noto Sans CJK JP"),
            ("zh-Hans", "Noto Sans CJK SC"),
        ] {
            engine.set_document_language(Some(locale));
            let (draws, _) =
                crate::header_footer::render(&mut engine, &runs, 200., cosmic_text::Align::Center);
            let glyphs: Vec<_> = draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph),
                    _ => None,
                })
                .collect();
            assert_eq!(glyphs.len(), 6);
            assert!(glyphs.iter().all(|glyph| {
                engine
                    .fonts
                    .db()
                    .face(glyph.font)
                    .unwrap()
                    .families
                    .iter()
                    .any(|(name, _)| name == expected)
            }));
        }
        engine.set_document_language(None);
        let clusters = [
            "é",
            "e\u{301}",
            "q\u{301}\u{323}",
            "❤️",
            "✈️",
            "🀄",
            "🃏",
            "👩‍💻",
            "👍🏽",
            "☝🏽",
            "✌🏿",
            "⛹🏻",
            "🇯🇵",
            "👨‍👩‍👧‍👦",
            "1\u{fe0f}\u{20e3}",
            "#\u{20e3}",
            "\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}",
            "\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}",
            "\u{1f3f4}\u{e0067}\u{e0062}\u{e0077}\u{e006c}\u{e0073}\u{e007f}",
        ];
        for extension in ["xlsx", "xls"] {
            let mut book = crate::model::Document::new(crate::model::Kind::Spreadsheet);
            let crate::model::Content::Sheets(sheets) = &mut book.content else {
                unreachable!()
            };
            sheets[0].ensure_cell(1, 1).input = clusters.join(" ");
            let cell = sheets[0].ensure_cell(2, 1);
            cell.input = "👩‍💻東京".into();
            cell.original_input = Some(cell.input.clone());
            cell.show_phonetic = true;
            cell.phonetic_text = Some("とうきょう".into());
            let start = "👩‍💻".encode_utf16().count();
            cell.phonetic_runs.push(crate::model::PhoneticRun {
                start,
                end: start + 2,
                text: "とうきょう".into(),
            });
            sheets[0].heights.insert(2, 30.);
            sheets[0].widths.insert(1, 530.);
            sheets[0].widths.insert(2, 8.);
            sheets[0].print.range = "A1:B2".into();
            sheets[0].print.paper = "Letter".into();
            sheets[0].print.margin = 20.;
            let workbook_path =
                std::env::temp_dir().join(format!("wxele-packaged-emoji-{}.{extension}", std::process::id()));
            crate::formats::save(&mut book, &workbook_path).unwrap();
            let book = crate::formats::open(&workbook_path);
            std::fs::remove_file(workbook_path).unwrap();
            let book = book.unwrap();
            let pages = crate::layout::pages(&book, &mut engine).unwrap();
            assert_eq!(pages.len(), 1);
            let glyphs: Vec<_> = pages[0]
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph),
                    _ => None,
                })
                .collect();
            let printed = glyphs.iter().map(|glyph| glyph.unicode.as_str()).collect::<String>();
            assert!(printed.starts_with(&clusters.join(" ")), "{extension}: {printed}");
            assert!(printed.contains("👩‍💻東京"), "{extension}: {printed}");
            assert!(printed.contains("とうきょう"), "{extension}: {printed}");
            let parent = glyphs.iter().find(|glyph| glyph.unicode == "東").unwrap();
            let reading = glyphs.iter().find(|glyph| glyph.unicode == "と").unwrap();
            assert!(reading.y < parent.y, "{extension}: ruby baseline");
            assert!(reading.size < parent.size, "{extension}: ruby font size");
            let path =
                std::env::temp_dir().join(format!("wxele-packaged-emoji-{}-{extension}.pdf", std::process::id()));
            let result = crate::pdf::export(&pages, &mut engine, &path);
            let bytes = std::fs::read(&path);
            let _ = std::fs::remove_file(&path);
            assert_eq!(result.unwrap(), 0);
            let bytes = bytes.unwrap();
            let pdf = String::from_utf8_lossy(&bytes);
            for cluster in clusters.into_iter().chain(["東", "京", "と", "う", "き", "ょ"]) {
                let hex: String = cluster
                    .encode_utf16()
                    .map(|unit| format!("{unit:04X}"))
                    .collect();
                assert!(pdf.contains(&format!("> <{hex}>")), "{cluster}");
            }
        }
        for (locale, expected) in [
            ("ja-JP", "Noto Sans CJK JP"),
            ("zh-Hans-CN", "Noto Sans CJK SC"),
            ("zh-Hant-TW", "Noto Sans CJK TC"),
            ("zh-Hant-HK", "Noto Sans CJK HK"),
            ("ko-KR", "Noto Sans CJK KR"),
        ] {
            let (_, db) = engine.fonts.into_locale_and_db();
            engine.fonts = FontSystem::new_with_locale_and_db(locale.into(), db);
            let ranges =
                ClusterFallback::default().ranges(&engine.fonts, "漢字", &Style::default());
            assert_eq!(
                ranges,
                vec![(0..3, expected.into()), (3..6, expected.into())],
                "{locale}"
            );
            let latin_style = Style {
                font: "Carlito".into(),
                ..Style::default()
            };
            assert_eq!(
                ClusterFallback::default().ranges(&engine.fonts, "A漢字1", &latin_style),
                vec![(1..4, expected.into()), (4..7, expected.into())],
                "{locale}"
            );
            let specified_style = Style {
                font: "Noto Sans CJK JP".into(),
                ..Style::default()
            };
            assert!(
                ClusterFallback::default()
                    .ranges(&engine.fonts, "A漢字1", &specified_style)
                    .is_empty(),
                "{locale}"
            );
        }
        let latin_style = Style {
            font: "Carlito".into(),
            ..Style::default()
        };
        assert_eq!(
            ClusterFallback::default().ranges(&engine.fonts, "Aかな 한글漢字", &latin_style),
            vec![
                (1..4, "Noto Sans CJK JP".into()),
                (4..7, "Noto Sans CJK JP".into()),
                (8..11, "Noto Sans CJK KR".into()),
                (11..14, "Noto Sans CJK KR".into()),
                (14..17, "Noto Sans CJK KR".into()),
                (17..20, "Noto Sans CJK KR".into()),
            ]
        );
        assert_eq!(
            ClusterFallback::default().ranges(&engine.fonts, "A漢ㄏㄢˋ", &latin_style),
            vec![
                (1..4, "Noto Sans CJK TC".into()),
                (4..7, "Noto Sans CJK TC".into()),
                (7..10, "Noto Sans CJK TC".into()),
                (10..12, "Noto Sans CJK TC".into()),
            ]
        );
        assert_eq!(
            ClusterFallback::default().ranges(&engine.fonts, "ˋA ˙ㄇㄚ", &latin_style),
            vec![
                (4..6, "Noto Sans CJK TC".into()),
                (6..9, "Noto Sans CJK TC".into()),
                (9..12, "Noto Sans CJK TC".into()),
            ]
        );
        let mut book = crate::model::Document::new(crate::model::Kind::Spreadsheet);
        let crate::model::Content::Sheets(sheets) = &mut book.content else {
            unreachable!()
        };
        let cell = sheets[0].ensure_cell(1, 1);
        cell.input = "漢字".into();
        cell.style = latin_style;
        cell.original_input = Some(cell.input.clone());
        cell.phonetic_text = Some("かんじ".into());
        cell.phonetic_runs.push(crate::model::PhoneticRun {
            start: 0,
            end: 2,
            text: "かんじ".into(),
        });
        cell.show_phonetic = true;
        book.recalculate();
        book.package = Some(std::sync::Arc::new(crate::formats::Package {
            parts: [
                ("_rels/.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="core" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="/metadata/properties.xml"/></Relationships>"#.to_vec()),
                ("metadata/properties.xml".into(), br#"<p:coreProperties xmlns:p="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:d="http://purl.org/dc/elements/1.1/"><d:language>ja-JP</d:language></p:coreProperties>"#.to_vec()),
            ].into(),
        }));
        let rendered_family = |book: &crate::model::Document, engine: &mut TextEngine| {
            let pages = crate::layout::pages(book, engine).unwrap();
            pages
                .iter()
                .flat_map(|page| &page.draws)
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == "漢" => Some(
                        engine.fonts.db().face(glyph.font).unwrap().families[0]
                            .0
                            .clone(),
                    ),
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(rendered_family(&book, &mut engine), "Noto Sans CJK JP");
        assert!(engine.fallback.document_language.is_none());

        let mut chart: crate::model::Chart = serde_json::from_value(serde_json::json!({
            "title": "骨字", "kind": "棒", "range": "A1:B2"
        }))
        .unwrap();
        chart.source_xml = Some(std::sync::Arc::new(
            br#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"
                     xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
                 <c:lang val="ja-JP"/>
                 <c:txPr><a:bodyPr/><a:p><a:pPr><a:defRPr lang="zh-Hant-HK"/></a:pPr></a:p></c:txPr>
               </c:chartSpace>"#
                .to_vec(),
        ));
        let crate::model::Content::Sheets(sheets) = &book.content else {
            unreachable!()
        };
        let chart_family = |chart: &crate::model::Chart, engine: &mut TextEngine| {
            let page = crate::layout::chart_surface(&sheets[0], chart, engine, 400., 300.);
            page.draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == "骨" => Some(
                        engine.fonts.db().face(glyph.font).unwrap().families[0]
                            .0
                            .clone(),
                    ),
                    _ => None,
                })
                .unwrap()
        };
        engine.set_document_language(Some("ja-JP"));
        assert_eq!(chart_family(&chart, &mut engine), "Noto Sans CJK HK");
        assert_eq!(engine.fallback.document_language.as_deref(), Some("ja-JP"));
        let xml = std::str::from_utf8(chart.source_xml.as_ref().unwrap()).unwrap()
            .replace(r#"<c:lang val="ja-JP"/>"#, r#"<c:chart><c:title><c:txPr><a:bodyPr/><a:p><a:pPr><a:defRPr lang="zh-Hans-CN"/></a:pPr></a:p></c:txPr></c:title></c:chart>"#);
        chart.source_xml = Some(std::sync::Arc::new(xml.into_bytes()));
        assert_eq!(chart_family(&chart, &mut engine), "Noto Sans CJK SC");
        assert!(engine.chart_text_languages.heading.is_none());
        assert_eq!(engine.fallback.document_language.as_deref(), Some("ja-JP"));
        chart.category_labels.title = "海".into();
        let xml = std::str::from_utf8(chart.source_xml.as_ref().unwrap()).unwrap()
            .replace("</c:chart>", r#"<c:plotArea><c:barChart><c:axId val="10"/></c:barChart><c:catAx><c:axId val="10"/><c:title><c:txPr><a:bodyPr/><a:p><a:pPr><a:defRPr lang="zh-Hant-TW"/></a:pPr></a:p></c:txPr></c:title></c:catAx></c:plotArea></c:chart>"#);
        chart.source_xml = Some(std::sync::Arc::new(xml.into_bytes()));
        let surface = crate::layout::chart_surface(&sheets[0], &chart, &mut engine, 400., 300.);
        let axis = surface
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "海" => Some(glyph.font),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            engine.fonts.db().face(axis).unwrap().families[0].0,
            "Noto Sans CJK TC"
        );
        assert_eq!(chart_family(&chart, &mut engine), "Noto Sans CJK SC");
        let xml = std::str::from_utf8(chart.source_xml.as_ref().unwrap()).unwrap()
            .replace("</c:chart>", r#"<c:legend><c:txPr><a:bodyPr/><a:p><a:pPr><a:defRPr lang="ko-KR"/></a:pPr></a:p></c:txPr></c:legend></c:chart>"#);
        chart.source_xml = Some(std::sync::Arc::new(xml.into_bytes()));
        let mut legend = crate::layout::Page {
            width: 400.,
            height: 300.,
            label: String::new(),
            draws: Vec::new(),
        };
        engine.with_chart_language(&chart, |engine| {
            crate::layout::draw_legend(
                &mut legend,
                &chart,
                engine,
                [0., 0., 360., 60.],
                &[("令".into(), [68, 114, 196, 255])],
                &[0],
                None,
            );
        });
        let legend_font = legend
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "令" => Some(glyph.font),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            engine.fonts.db().face(legend_font).unwrap().families[0].0,
            "Noto Sans CJK KR"
        );
        assert_eq!(engine.fallback.document_language.as_deref(), Some("ja-JP"));
        engine.set_document_language(None);
        let explicit_faces = Style {
            font: "Carlito".into(),
            east_asian_font: Some("Noto Sans CJK JP".into()),
            text_language: Some("zh-Hant-TW".into()),
            ..Style::default()
        };
        assert_eq!(
            engine
                .fallback
                .ranges(&engine.fonts, "A骨", &explicit_faces),
            vec![(1..4, "Noto Sans CJK JP".into())]
        );
        let tagged = Style {
            text_language: Some("zh-Hant-TW".into()),
            ..Style::default()
        };
        let select = |engine: &mut TextEngine| {
            engine.fallback.ranges(&engine.fonts, "骨", &tagged)[0]
                .1
                .clone()
        };
        assert_eq!(select(&mut engine), "Noto Sans CJK TC");
        engine.explicit_locale = true;
        engine.fallback.ignore_style_language = true;
        assert_eq!(select(&mut engine), "Noto Sans CJK KR");
        assert_eq!(chart_family(&chart, &mut engine), "Noto Sans CJK KR");
        assert_eq!(rendered_family(&book, &mut engine), "Noto Sans CJK KR");
    }

    #[test]
    fn regional_cjk_uses_script_evidence_before_the_locale() {
        let cjk_regional_family = |text, locale| match cjk_preference(text, locale) {
            CjkPreference::Regional(name) => Some(name),
            _ => None,
        };
        assert_eq!(
            cjk_regional_family("日本語の見出し", "zh-CN"),
            Some("Noto Sans CJK JP")
        );
        assert_eq!(
            cjk_regional_family("한국어 漢字", "ja"),
            Some("Noto Sans CJK KR")
        );
        assert_eq!(
            cjk_regional_family("東京 中文", "en-US"),
            Some("Noto Sans CJK SC")
        );
        assert_eq!(cjk_regional_family("かな 한국어", "ja"), None);
        assert_eq!(
            cjk_regional_family("漢字ㄏㄢˋㄗˋ", "ja-JP"),
            Some("Noto Sans CJK TC")
        );
        assert_eq!(strong_cjk_family('ㄋ'), Some("Noto Sans CJK TC"));
        assert!(matches!(
            cjk_preference("かな ㄓㄨˋ 한글", "en-US"),
            CjkPreference::Mixed(None)
        ));
        for (locale, region) in [
            ("ja_JP.UTF-8", "JP"),
            ("ko-KR", "KR"),
            ("zh-CN", "SC"),
            ("zh-Hant-CN", "TC"),
            ("zh-TW", "TC"),
            ("zh-HK", "HK"),
            ("zh-Hant-HK", "HK"),
            ("zh-Hans-HK", "SC"),
            ("zh-HK-u-nu-hanidec", "HK"),
            ("zh-TW-x-hans", "TC"),
            ("zh-CN-x-hk", "SC"),
        ] {
            assert_eq!(
                cjk_regional_family("漢字", locale),
                Some(format!("Noto Sans CJK {region}").as_str())
            );
        }
        assert_eq!(cjk_regional_family("漢字", "zh"), Some("Noto Sans CJK SC"));
        assert_eq!(
            cjk_regional_family("漢字 ㄏㄢˋ", "zh-HK"),
            Some("Noto Sans CJK HK")
        );
        assert!(!has_regional_cjk_preference("en-US"));
        assert_eq!(
            cjk_regional_family("1・10", "ja-JP"),
            Some("Noto Sans CJK JP")
        );
        assert_eq!(cjk_regional_family("1·10", "ja-JP"), None);
        assert_eq!(
            cjk_regional_family("︵12︶", "ja-JP"),
            Some("Noto Sans CJK JP")
        );
        assert_eq!(
            cjk_regional_family("12﹐34", "zh-HK"),
            Some("Noto Sans CJK HK")
        );
    }

    #[test]
    fn flag_pairs_prefer_the_color_emoji_font() {
        let font = std::env::var_os("WXELE_TEST_EMOJI_FONT");
        let has_fixture = font.is_some();
        let fonts = FontSystem::new_with_fonts(font.map(|path| fontdb::Source::File(path.into())));
        let style = Style::default();
        let mut fallback = ClusterFallback::default();
        let family = fallback.family(&fonts, "🇯🇵", &style);
        if has_fixture || ClusterFallback::query(&fonts, "Noto Color Emoji", &style).is_some() {
            assert_eq!(family.as_deref(), Some("Noto Color Emoji"));
            for sequence in [
                "❤️", "✈️", "👩‍💻", "👨‍👩‍👧‍👦", "👍🏽", "☝🏽", "⛹🏻", "✊🏽", "✋🏼", "✌🏿", "✍🏾",
            ]
            {
                assert_eq!(
                    fallback.family(&fonts, sequence, &style).as_deref(),
                    Some("Noto Color Emoji"),
                    "{sequence}"
                );
            }
        } else {
            assert_eq!(family, None);
        }
        assert_eq!(fallback.family(&fonts, "🇯", &style), None);
        for symbol in ["☝", "⛹", "✊", "✋", "✌", "✍"] {
            assert_eq!(fallback.family(&fonts, symbol, &style), None, "{symbol}");
        }
        let missing_family = Style {
            font: "wxele test missing family".into(),
            ..style
        };
        assert_eq!(
            fallback.family(&fonts, "🦀", &missing_family).as_deref(),
            family.as_deref()
        );
        for symbol in ["🀄", "🃏"] {
            assert_eq!(
                fallback.family(&fonts, symbol, &missing_family).as_deref(),
                family.as_deref(),
                "{symbol}"
            );
        }
        assert_eq!(fallback.family(&fonts, "🦀\u{fe0e}", &missing_family), None);
    }

    #[test]
    fn canonical_clusters_use_a_complete_face_without_changing_supported_text() {
        let fonts = FontSystem::new();
        let style = Style {
            font: "Yu Gothic".into(),
            ..Default::default()
        };
        let Some(primary) = ClusterFallback::query(&fonts, &style.font, &style).filter(|&id| {
            fonts.db().face(id).is_some_and(|face| {
                face.families
                    .iter()
                    .any(|(family, _)| family.eq_ignore_ascii_case(&style.font))
            })
        }) else {
            return; // This platform need not have the Windows fixture font.
        };
        let mut fallback = ClusterFallback::default();
        assert_eq!(fallback.family(&fonts, "A", &style), None);
        assert_eq!(fallback.family(&fonts, "日本語", &style), None);
        assert_eq!(fallback.family(&fonts, "👩‍💻", &style), None);
        for cluster in ["ế", "ệ"] {
            if fallback.covers(&fonts, primary, cluster) {
                continue;
            }
            let name = fallback
                .family(&fonts, cluster, &style)
                .expect("a complete Vietnamese face");
            let decomposed = cluster.nfd().collect::<String>();
            assert_eq!(
                fallback.family(&fonts, &decomposed, &style),
                Some(name.clone())
            );
            let replacement = ClusterFallback::query(&fonts, &name, &style).unwrap();
            assert!(fallback.covers(&fonts, replacement, cluster));
            let supported = Style {
                font: name,
                ..style.clone()
            };
            assert_eq!(fallback.family(&fonts, cluster, &supported), None);
        }
    }
}
