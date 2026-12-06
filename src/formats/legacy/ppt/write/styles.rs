use super::*;

struct Run<'a> {
    end: usize,
    properties: &'a [u8],
}

fn paragraph_properties(bytes: &[u8]) -> Option<usize> {
    // The first two bytes carry the paragraph indent level.
    Some(2 + paragraph_exception_size(bytes.get(2..)?)?)
}

fn paragraph_exception_size(bytes: &[u8]) -> Option<usize> {
    let mask = u32at(bytes, 0).ok()?;
    if mask & !0x003f_ffff != 0 {
        return None;
    }
    let mut size = 4
        + 2 * usize::from(mask & 0xf != 0)
        + 4 * usize::from(mask & (1 << 5) != 0)
        + 2 * (mask & 0xfdd0).count_ones() as usize;
    if mask & (1 << 20) != 0 {
        let tabs = u16at(bytes, size).ok()? as usize;
        size += 2 + tabs * 4;
    }
    size += 2 * (mask & 0x0021_0000).count_ones() as usize;
    size += 2 * usize::from(mask & 0x000e_0000 != 0);
    Some(size)
}

fn character_properties(bytes: &[u8]) -> Option<usize> {
    let mask = u32at(bytes, 0).ok()?;
    if mask & !0x00ef_ffff != 0 {
        return None;
    }
    Some(
        4 + 2 * usize::from(mask & 0x3eb7 != 0)
            + 2 * (mask & 0x00eb_0000).count_ones() as usize
            + 4 * usize::from(mask & (1 << 18) != 0),
    )
}

fn read_runs<'a>(
    bytes: &mut &'a [u8],
    total: usize,
    properties_size: fn(&[u8]) -> Option<usize>,
) -> Option<Vec<Run<'a>>> {
    let mut end = 0;
    let mut runs = Vec::new();
    while end < total {
        let count = u32at(bytes, 0).ok()? as usize;
        end = end.checked_add(count)?;
        if count == 0 || end > total {
            return None;
        }
        let properties = &bytes[4..];
        let (properties, tail) = properties.split_at_checked(properties_size(properties)?)?;
        *bytes = tail;
        runs.push(Run { end, properties });
    }
    Some(runs)
}

fn push_run<'a>(runs: &mut Vec<Run<'a>>, end: usize, properties: &'a [u8]) {
    if let Some(last) = runs.last_mut()
        && last.properties == properties
    {
        last.end = end;
    } else {
        runs.push(Run { end, properties });
    }
}

fn properties_at<'a>(runs: &[Run<'a>], position: usize) -> &'a [u8] {
    runs[runs.partition_point(|run| run.end <= position)].properties
}

#[derive(Clone, Copy, Default)]
pub(in crate::formats::legacy::ppt) struct BulletProperties {
    enabled: Option<bool>,
    character: Option<char>,
}

impl BulletProperties {
    pub(in crate::formats::legacy::ppt) fn resolve(self, inherited: Self) -> Option<char> {
        if self.enabled.or(inherited.enabled) == Some(true) {
            self.character.or(inherited.character)
        } else {
            None
        }
    }

    pub(in crate::formats::legacy::ppt) fn is_specified(self) -> bool {
        self.enabled.is_some() || self.character.is_some()
    }
}

// Both paragraph runs and master styles use TextPFException.
fn bullet_properties(bytes: &[u8]) -> BulletProperties {
    let mask = u32at(bytes, 0).unwrap_or(0);
    let enabled = (mask & 1 != 0)
        .then(|| u16at(bytes, 4).ok().map(|flags| flags & 1 != 0))
        .flatten();
    let character = (mask & 0x80 != 0)
        .then(|| u16at(bytes, 4 + 2 * usize::from(mask & 0xf != 0)).ok())
        .flatten()
        .and_then(|unit| char::from_u32(u32::from(unit)))
        .filter(|ch| !ch.is_control());
    BulletProperties { enabled, character }
}

#[derive(Clone, Copy, Default)]
pub(in crate::formats::legacy::ppt) struct MasterTextStyle {
    pub bullets: BulletProperties,
    pub emphasis: [Option<bool>; 3],
    pub size: Option<u32>,
    pub color: Option<[u8; 4]>,
    pub baseline: Option<i32>,
    pub typefaces: [Option<u16>; 2],
}

pub(super) const FONT_SIZE_MASK: u32 = 1 << 17;
pub(super) const TYPEFACE_MASK: u32 = 1 << 16;
pub(super) const EAST_ASIAN_TYPEFACE_MASK: u32 = 1 << 21;
pub(super) const FONT_COLOR_MASK: u32 = 1 << 18;
pub(super) const BASELINE_MASK: u32 = 1 << 19;

fn font_size_offset(mask: u32) -> usize {
    4 + 2 * usize::from(mask & 0x3eb7 != 0) + 2 * (mask & 0x00e1_0000).count_ones() as usize
}

fn typefaces(bytes: &[u8]) -> [Option<u16>; 2] {
    let mask = u32at(bytes, 0).unwrap_or_default();
    let mut offset = 4 + 2 * usize::from(mask & 0x3eb7 != 0);
    let [generic, east_asian, ansi] =
        [TYPEFACE_MASK, EAST_ASIAN_TYPEFACE_MASK, 1 << 22].map(|bit| {
            if mask & bit == 0 {
                return None;
            }
            let index = u16at(bytes, offset).ok();
            offset += 2;
            index.filter(|index| *index <= 0x0fff)
        });
    [ansi.or(generic), east_asian]
}

fn font_size(bytes: &[u8]) -> Option<u32> {
    let mask = u32at(bytes, 0).ok()?;
    if mask & FONT_SIZE_MASK == 0 {
        return None;
    }
    let size = u16at(bytes, font_size_offset(mask)).ok()?;
    (1..=4000).contains(&size).then_some(u32::from(size) * 100)
}

fn text_color(bytes: &[u8]) -> Option<[u8; 4]> {
    let mask = u32at(bytes, 0).ok()?;
    if mask & FONT_COLOR_MASK == 0 {
        return None;
    }
    let offset = font_size_offset(mask) + 2 * usize::from(mask & FONT_SIZE_MASK != 0);
    let color: [u8; 4] = bytes.get(offset..offset + 4)?.try_into().ok()?;
    matches!(color[3], 0..=7 | 0xfe).then_some(color)
}

fn baseline_shift(bytes: &[u8]) -> Option<i32> {
    let mask = u32at(bytes, 0).ok()?;
    if mask & BASELINE_MASK == 0 {
        return None;
    }
    let offset = font_size_offset(mask)
        + 2 * usize::from(mask & FONT_SIZE_MASK != 0)
        + 4 * usize::from(mask & FONT_COLOR_MASK != 0);
    let position = u16at(bytes, offset).ok()? as i16;
    (-100..=100)
        .contains(&position)
        .then_some(i32::from(position) * 1000)
}

fn emphasis_properties(bytes: &[u8]) -> [Option<bool>; 3] {
    let mask = u32at(bytes, 0).unwrap_or_default();
    let flags = u16at(bytes, 4).ok();
    [4u16, 1, 2].map(|bit| {
        flags
            .filter(|_| mask & u32::from(bit) != 0)
            .map(|flags| flags & bit != 0)
    })
}

pub(in crate::formats::legacy::ppt) const UNDERLINE: usize = 0;
pub(in crate::formats::legacy::ppt) const BOLD: usize = 1;
pub(in crate::formats::legacy::ppt) const ITALIC: usize = 2;

pub(in crate::formats::legacy::ppt) fn master_text_styles(
    bytes: &[u8],
    explicit_levels: bool,
) -> Option<[MasterTextStyle; 5]> {
    let count = u16at(bytes, 0).ok()?;
    if !(1..=5).contains(&count) {
        return None;
    }
    let mut levels = [MasterTextStyle::default(); 5];
    let mut bytes = &bytes[2..];
    for index in 0..count {
        let level = if explicit_levels {
            u16at(bytes, 0).ok()?
        } else {
            index
        };
        if explicit_levels {
            bytes = &bytes[2..];
        }
        let (pf, rest) = bytes.split_at_checked(paragraph_exception_size(bytes)?)?;
        let (cf, tail) = rest.split_at_checked(character_properties(rest)?)?;
        *levels.get_mut(usize::from(level))? = MasterTextStyle {
            bullets: bullet_properties(pf),
            emphasis: emphasis_properties(cf),
            size: font_size(cf),
            color: text_color(cf),
            baseline: baseline_shift(cf),
            typefaces: typefaces(cf),
        };
        bytes = tail;
    }
    Some(levels)
}

pub(in crate::formats::legacy::ppt) fn outline_paragraphs(
    bytes: &[u8],
    text: &str,
) -> Option<Vec<(u8, BulletProperties)>> {
    let total = text.encode_utf16().count();
    let runs = read_runs(&mut { bytes }, total + 1, paragraph_properties)
        .or_else(|| read_runs(&mut { bytes }, total, paragraph_properties))?;
    let mut start = 0;
    Some(
        text.split('\n')
            .map(|line| {
                let index = runs.partition_point(|run| run.end <= start);
                start += line.encode_utf16().count() + 1;
                let Some(run) = runs.get(index) else {
                    return (0, BulletProperties::default());
                };
                let level = u16at(run.properties, 0)
                    .ok()
                    .filter(|level| *level <= 4)
                    .unwrap_or(0) as u8;
                (level, bullet_properties(&run.properties[2..]))
            })
            .collect(),
    )
}

#[derive(Default)]
pub(in crate::formats::legacy::ppt) struct EmphasisRanges {
    pub flags: [Vec<(std::ops::Range<usize>, bool)>; 3],
    pub sizes: Vec<(std::ops::Range<usize>, u32)>,
    pub colors: Vec<(std::ops::Range<usize>, [u8; 4])>,
    pub baselines: Vec<(std::ops::Range<usize>, i32)>,
    pub typefaces: [Vec<(std::ops::Range<usize>, u16)>; 2],
}

fn push_text_range<T: PartialEq>(
    ranges: &mut Vec<(std::ops::Range<usize>, T)>,
    start: usize,
    end: usize,
    value: T,
) {
    if let Some((last, _)) = ranges
        .last_mut()
        .filter(|(last, style)| last.end == start && *style == value)
    {
        last.end = end;
    } else {
        ranges.push((start..end, value));
    }
}

pub(in crate::formats::legacy::ppt) fn outline_emphasis(
    bytes: &[u8],
    text: &str,
) -> Option<EmphasisRanges> {
    let total = text.encode_utf16().count();
    let mut bytes = bytes;
    let runs = (|| {
        let mut with_mark = bytes;
        read_runs(&mut with_mark, total + 1, paragraph_properties)?;
        let characters = read_runs(&mut with_mark, total + 1, character_properties)?;
        with_mark.is_empty().then_some(characters)
    })()
    .or_else(|| {
        read_runs(&mut bytes, total, paragraph_properties)?;
        let characters = read_runs(&mut bytes, total, character_properties)?;
        bytes.is_empty().then_some(characters)
    })?;
    let mut ranges = EmphasisRanges::default();
    let mut cp = 0;
    let mut runs = runs.iter().peekable();
    for (start, ch) in text.char_indices() {
        while runs.peek().is_some_and(|run| run.end <= cp) {
            runs.next();
        }
        let run = runs.peek()?;
        cp += ch.len_utf16();
        if cp > run.end {
            return None;
        }
        let end = start + ch.len_utf8();
        for (ranges, property) in ranges
            .flags
            .iter_mut()
            .zip(emphasis_properties(run.properties))
        {
            let Some(enabled) = property else { continue };
            push_text_range(ranges, start, end, enabled);
        }
        if let Some(size) = font_size(run.properties) {
            push_text_range(&mut ranges.sizes, start, end, size);
        }
        if let Some(color) = text_color(run.properties) {
            push_text_range(&mut ranges.colors, start, end, color);
        }
        if let Some(baseline) = baseline_shift(run.properties) {
            push_text_range(&mut ranges.baselines, start, end, baseline);
        }
        for (ranges, font) in ranges.typefaces.iter_mut().zip(typefaces(run.properties)) {
            if let Some(font) = font {
                push_text_range(ranges, start, end, font);
            }
        }
    }
    Some(ranges)
}

pub(super) fn rebase(mut bytes: &[u8], edit: &TextEdit, new_text: &[u16]) -> Option<Vec<u8>> {
    // The format counts the implicit final paragraph break in both arrays.
    let total = edit.old_len + 1;
    let paragraphs = read_runs(&mut bytes, total, paragraph_properties)?;
    let characters = read_runs(&mut bytes, total, character_properties)?;
    if !bytes.is_empty() {
        return None;
    }
    let mut new_paragraphs = Vec::new();
    let mut start = 0;
    let ends = new_text
        .iter()
        .enumerate()
        .filter_map(|(index, &unit)| (unit == 13).then_some(index + 1))
        .chain(std::iter::once(new_text.len() + 1));
    for end in ends {
        let source = if start < edit.prefix {
            start
        } else if start >= edit.new_suffix {
            edit.old_suffix + (start - edit.new_suffix)
        } else {
            edit.unchanged_paragraphs
                .binary_search_by_key(&start, |(_, new)| *new)
                .map_or(edit.prefix, |index| {
                    edit.unchanged_paragraphs[index].0.start
                })
        };
        push_run(&mut new_paragraphs, end, properties_at(&paragraphs, source));
        start = end;
    }
    let mut output = Vec::new();
    write_runs(&mut output, &new_paragraphs)?;
    write_runs(&mut output, &rebase_characters(&characters, edit))?;
    Some(output)
}

fn copy_runs<'a>(
    out: &mut Vec<Run<'a>>,
    runs: &[Run<'a>],
    start: usize,
    end: usize,
    target: usize,
) {
    if start == end {
        return;
    }
    for run in &runs[runs.partition_point(|run| run.end <= start)..] {
        push_run(out, target + (run.end.min(end) - start), run.properties);
        if run.end >= end {
            break;
        }
    }
}

fn rebase_characters<'a>(characters: &[Run<'a>], edit: &TextEdit) -> Vec<Run<'a>> {
    let mut output = Vec::new();
    copy_runs(&mut output, characters, 0, edit.prefix, 0);
    let (mut inherited_at, mut new_end) = (edit.prefix.saturating_sub(1), edit.prefix);
    for (old, new) in &edit.unchanged_paragraphs {
        if *new > new_end {
            let inherited = properties_at(characters, inherited_at);
            push_run(&mut output, *new, inherited);
        }
        copy_runs(&mut output, characters, old.start, old.end, *new);
        inherited_at = old.end;
        new_end = *new + old.len();
    }
    if edit.new_suffix > new_end {
        let inherited = properties_at(characters, inherited_at);
        push_run(&mut output, edit.new_suffix, inherited);
    }
    copy_runs(
        &mut output,
        characters,
        edit.old_suffix,
        edit.old_len + 1,
        edit.new_suffix,
    );
    output
}

fn write_runs(output: &mut Vec<u8>, runs: &[Run<'_>]) -> Option<()> {
    let mut previous = 0;
    for run in runs {
        write_run(output, run.end - previous, run.properties)?;
        previous = run.end;
    }
    Some(())
}

fn write_run(output: &mut Vec<u8>, count: usize, properties: &[u8]) -> Option<()> {
    output.extend(u32::try_from(count).ok()?.to_le_bytes());
    output.extend(properties);
    Some(())
}

const SPELL: u32 = 1;
const LANGUAGES: u32 = 0x6;
const EXTENSION: u32 = 1 << 5;
const BIDI: u32 = 1 << 6;
const SMART_TAG: u32 = 1 << 9;

fn special_properties(bytes: &[u8]) -> Option<usize> {
    let flags = u32at(bytes, 0).ok()?;
    if flags & !0x3ff != 0 {
        return None;
    }
    let mut size = 4
        + 2 * (flags & (SPELL | LANGUAGES | BIDI)).count_ones() as usize
        + 4 * usize::from(flags & EXTENSION != 0);
    if flags & SMART_TAG != 0 {
        let count = u32at(bytes, size).ok()? as usize;
        size = size.checked_add(4)?.checked_add(count.checked_mul(4)?)?;
    }
    Some(size)
}

fn language_properties(properties: &[u8]) -> Option<Vec<u8>> {
    let flags = u32at(properties, 0).ok()?;
    let start = 4 + 2 * usize::from(flags & SPELL != 0);
    let end = start + 2 * (flags & LANGUAGES).count_ones() as usize;
    let mut output = (flags & LANGUAGES).to_le_bytes().to_vec();
    output.extend(properties.get(start..end)?);
    Some(output)
}

pub(super) fn rebase_special(
    mut bytes: &[u8],
    edit: &TextEdit,
    stable_positions: bool,
) -> Option<Vec<u8>> {
    let runs = read_runs(&mut bytes, edit.old_len + 1, special_properties)?;
    if !bytes.is_empty() {
        return None;
    }
    let rebased = if stable_positions {
        runs
    } else {
        rebase_characters(&runs, edit)
    };
    let mut output = Vec::new();
    let mut write_span = |mut start, end, preserve| -> Option<()> {
        if start >= end {
            return Some(());
        }
        let first = rebased.partition_point(|run| run.end <= start);
        for run in &rebased[first..] {
            let stop = run.end.min(end);
            if preserve {
                write_run(&mut output, stop - start, run.properties)?;
            } else {
                // The changed text keeps its language, while spelling,
                // direction detection and smart tags must be recomputed.
                write_run(
                    &mut output,
                    stop - start,
                    &language_properties(run.properties)?,
                )?;
            }
            start = stop;
            if start == end {
                break;
            }
        }
        Some(())
    };
    let new_total = edit.new_suffix + (edit.old_len + 1 - edit.old_suffix);
    let mut current = 0;
    let unchanged = std::iter::once(0..edit.prefix)
        .chain(
            edit.unchanged_paragraphs
                .iter()
                .map(|(old, new)| *new..*new + old.len()),
        )
        .chain(std::iter::once(edit.new_suffix..new_total));
    for span in unchanged {
        write_span(current, span.start, false)?;
        write_span(span.start, span.end, true)?;
        current = span.end;
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn special_runs_keep_languages_and_reset_changed_proofing_results() {
        let japanese = [3, 0, 0, 0, 1, 0, 0x11, 4];
        let english = [0x66, 0, 0, 0, 9, 4, 0x11, 4, 0, 0, 1, 0, 0, 0x80];
        let japanese_language = [2, 0, 0, 0, 0x11, 4];
        let english_language = [6, 0, 0, 0, 9, 4, 0x11, 4];
        let mut source = Vec::new();
        write_run(&mut source, 2, &japanese).unwrap();
        write_run(&mut source, 3, &english).unwrap();
        let old: Vec<_> = "日本AB".encode_utf16().collect();
        for (value, stable, expected) in [
            (
                "日本🦀AB",
                false,
                vec![
                    (2, japanese.as_slice()),
                    (4, japanese_language.as_slice()),
                    (7, english.as_slice()),
                ],
            ),
            (
                "韓国CD",
                true,
                vec![
                    (2, japanese_language.as_slice()),
                    (4, english_language.as_slice()),
                    (5, english.as_slice()),
                ],
            ),
            ("AB", false, vec![(3, english.as_slice())]),
        ] {
            let new: Vec<_> = value.encode_utf16().collect();
            let result = rebase_special(&source, &TextEdit::between(&old, &new), stable).unwrap();
            let mut bytes = result.as_slice();
            let runs = read_runs(&mut bytes, new.len() + 1, special_properties).unwrap();
            assert_eq!(
                runs.iter()
                    .map(|run| (run.end, run.properties))
                    .collect::<Vec<_>>(),
                expected
            );
            assert!(bytes.is_empty());
        }
        assert!(
            rebase_special(
                &source[..source.len() - 1],
                &TextEdit::between(&old, &[]),
                false
            )
            .is_none()
        );
    }

    #[test]
    fn preserves_language_and_direction_metadata_of_an_unchanged_paragraph() {
        let plain = [0; 4];
        let japanese = [0x43, 0, 0, 0, 1, 0, 0x11, 4, 1, 0];
        let mut source = Vec::new();
        write_run(&mut source, 2, &plain).unwrap();
        write_run(&mut source, 5, &japanese).unwrap();
        write_run(&mut source, 2, &plain).unwrap();
        let old: Vec<_> = "a\r日本🦀\rb".encode_utf16().collect();
        for (value, stable, start) in [
            ("c\r日本🦀\rd", true, 2),
            ("前の段落\r日本🦀\r後の段落", false, 5),
        ] {
            let new: Vec<_> = value.encode_utf16().collect();
            let edit = TextEdit::between(&old, &new);
            let rewritten = rebase_special(&source, &edit, stable).unwrap();
            let mut bytes = rewritten.as_slice();
            let runs = read_runs(&mut bytes, new.len() + 1, special_properties).unwrap();
            assert_eq!(properties_at(&runs, start), japanese);
            assert_eq!(properties_at(&runs, start + 4), japanese);
            assert_eq!(properties_at(&runs, start + 5), plain);
            assert!(bytes.is_empty());
        }
    }

    #[test]
    fn preserves_style_of_unique_unchanged_paragraph_between_edits() {
        let old: Vec<_> = "a\r日本🦀\rb".encode_utf16().collect();
        let new: Vec<_> = "前の段落\r日本🦀\r後の段落".encode_utf16().collect();
        let left = [0, 0, 0, 8, 0, 0, 0, 0];
        let right = [0, 0, 0, 8, 0, 0, 2, 0];
        let plain = [0; 4];
        let bold = [1, 0, 0, 0, 1, 0];
        let mut source = Vec::new();
        for (count, properties) in [
            (2, left.as_slice()),
            (5, right.as_slice()),
            (2, left.as_slice()),
            (2, plain.as_slice()),
            (5, bold.as_slice()),
            (2, plain.as_slice()),
        ] {
            write_run(&mut source, count, properties).unwrap();
        }

        let edit = TextEdit::between(&old, &new);
        assert_eq!(edit.unchanged_range(2, 6), Some((5, 9)));
        let rewritten = rebase(&source, &edit, &new).unwrap();
        let mut bytes = rewritten.as_slice();
        let paragraphs = read_runs(&mut bytes, new.len() + 1, paragraph_properties).unwrap();
        let characters = read_runs(&mut bytes, new.len() + 1, character_properties).unwrap();
        assert_eq!(properties_at(&paragraphs, 5), right);
        assert_eq!(properties_at(&characters, 5), bold);
        assert_eq!(properties_at(&characters, 8), bold);
        assert_eq!(properties_at(&characters, 10), plain);
    }

    #[test]
    fn preserves_distinct_character_and_paragraph_runs_across_edits() {
        let mut source = Vec::new();
        let left = [0, 0, 0, 8, 0, 0, 0, 0]; // paragraph alignment mask and left
        let right = [0, 0, 0, 8, 0, 0, 2, 0];
        let bold = [1, 0, 0, 0, 1, 0];
        let plain = [0; 4];
        for (count, properties) in [
            (3u32, left.as_slice()),
            (3, right.as_slice()),
            (2, bold.as_slice()),
            (4, plain.as_slice()),
        ] {
            source.extend(count.to_le_bytes());
            source.extend(properties);
        }
        let old: Vec<_> = "AB\rCD".encode_utf16().collect();
        for (value, paragraph_runs, character_runs) in [
            (
                "A🦀B\rCD",
                vec![(5, left.as_slice()), (8, right.as_slice())],
                vec![(4, bold.as_slice()), (8, plain.as_slice())],
            ),
            (
                "CD",
                vec![(3, right.as_slice())],
                vec![(3, plain.as_slice())],
            ),
            (
                "ABCD",
                vec![(5, left.as_slice())],
                vec![(2, bold.as_slice()), (5, plain.as_slice())],
            ),
            (
                "AB\rX\rCD",
                vec![(3, left.as_slice()), (8, right.as_slice())],
                vec![(2, bold.as_slice()), (8, plain.as_slice())],
            ),
        ] {
            let new: Vec<_> = value.encode_utf16().collect();
            let result = rebase(&source, &TextEdit::between(&old, &new), &new).unwrap();
            let mut bytes = result.as_slice();
            let runs = read_runs(&mut bytes, new.len() + 1, paragraph_properties).unwrap();
            assert_eq!(
                runs.iter()
                    .map(|run| (run.end, run.properties))
                    .collect::<Vec<_>>(),
                paragraph_runs
            );
            let runs = read_runs(&mut bytes, new.len() + 1, character_properties).unwrap();
            assert_eq!(
                runs.iter()
                    .map(|run| (run.end, run.properties))
                    .collect::<Vec<_>>(),
                character_runs
            );
            assert!(bytes.is_empty());
        }
        assert!(
            rebase(
                &source[..source.len() - 1],
                &TextEdit::between(&old, &[]),
                &[]
            )
            .is_none()
        );
    }
}
