use super::*;
use std::io::Cursor;

mod office_art;
mod styles;
pub(super) use styles::{
    BOLD, BulletProperties, EmphasisRanges, ITALIC, MasterTextStyle, UNDERLINE, master_text_styles,
    outline_emphasis, outline_paragraphs,
};

const DOCUMENT_STREAM: &str = "/PowerPoint Document";
const USER_STREAM: &str = "/Current User";
const STREAM_LIMIT: u64 = 128 * 1024 * 1024;
pub(super) const STYLE_TEXT_PROP: u16 = 0x0fa1;

fn read_stream(file: &mut cfb::CompoundFile<Cursor<Vec<u8>>>, name: &str) -> Result<Vec<u8>> {
    let mut stream = file.open_stream(name).map_err(|e| e.to_string())?;
    if stream.len() > STREAM_LIMIT {
        return Err("ppt のストリームが大きすぎます".into());
    }
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn append(bytes: &mut Vec<u8>, kind: u16, options: u16, data: &[u8]) -> Result<()> {
    let size = u32::try_from(data.len()).map_err(|_| "ppt レコードが大きすぎます")?;
    bytes.extend(options.to_le_bytes());
    bytes.extend(kind.to_le_bytes());
    bytes.extend(size.to_le_bytes());
    bytes.extend(data);
    Ok(())
}

fn persist_directory(entries: &BTreeMap<u32, u32>) -> Result<Vec<u8>> {
    const MAX_START: u32 = 0xF_FFFE;
    const MAX_COUNT: u32 = 0xFFF;
    let mut directory = Vec::new();
    let mut remaining = entries.iter().peekable();
    while let Some((&start, &offset)) = remaining.next() {
        if !(1..=MAX_START).contains(&start) {
            return Err("ppt の永続 ID の範囲が不正です".into());
        }
        let header = directory.len();
        directory.extend([0; 4]);
        directory.extend(offset.to_le_bytes());
        let mut count = 1;
        while count < MAX_COUNT
            && let Some((&id, &offset)) = remaining.peek().copied()
            && id == start + count
            && id <= MAX_START + 1
        {
            remaining.next();
            directory.extend(offset.to_le_bytes());
            count += 1;
        }
        directory[header..header + 4].copy_from_slice(&(start | (count << 20)).to_le_bytes());
    }
    Ok(directory)
}

fn document_atom(existing: Option<&[u8]>, units: [u32; 2]) -> Result<Vec<u8>> {
    if units.iter().any(|unit| !(0x240..=0x7e00).contains(unit)) {
        return Err("旧 ppt のスライド寸法が範囲外です".into());
    }
    let mut data = if let Some(data) = existing {
        if data.len() < 36 {
            return Err("ppt の文書設定レコードが切れています".into());
        }
        data.to_vec()
    } else {
        let mut data = vec![0; 40];
        // US Letter notes and handouts, with a 1:1 OLE preview.
        for (field, value) in data[8..24].chunks_exact_mut(4).zip([4896u32, 6336, 1, 1]) {
            field.copy_from_slice(&value.to_le_bytes());
        }
        data[DOCUMENT_FIRST_SLIDE_NUMBER].copy_from_slice(&1u16.to_le_bytes());
        data
    };
    data[..4].copy_from_slice(&units[0].to_le_bytes());
    data[4..8].copy_from_slice(&units[1].to_le_bytes());
    data[34..36].copy_from_slice(&6u16.to_le_bytes()); // SS_Custom
    Ok(data)
}

fn append_edit(
    bytes: &mut Vec<u8>,
    user: &mut Vec<u8>,
    entries: &BTreeMap<u32, u32>,
    mut edit: [u8; 28],
) -> Result<()> {
    let directory = persist_directory(entries)?;
    if bytes.len() as u64 + directory.len() as u64 + 44 > STREAM_LIMIT {
        return Err("ppt のストリームが大きすぎます".into());
    }
    let previous = if user.is_empty() {
        0
    } else {
        u32at(Record::at(user, 0, CURRENT_USER)?.data, 8)?
    };
    let directory_offset = bytes.len() as u32;
    edit[8..12].copy_from_slice(&previous.to_le_bytes());
    edit[12..16].copy_from_slice(&directory_offset.to_le_bytes());
    append(bytes, PERSIST_DIRECTORY, 0, &directory)?;
    let current = bytes.len() as u32;
    append(bytes, USER_EDIT, 0, &edit)?;
    if user.is_empty() {
        let name = GENERATED_CURRENT_USER;
        let mut data = Vec::new();
        data.extend(20u32.to_le_bytes());
        data.extend(0xe391_c05fu32.to_le_bytes());
        data.extend(current.to_le_bytes());
        data.extend((name.len() as u16).to_le_bytes());
        data.extend(0x03f4u16.to_le_bytes());
        data.extend([3, 0, 0, 0]);
        data.extend(name);
        data.extend(8u32.to_le_bytes());
        append(user, CURRENT_USER, 0, &data)?;
    } else {
        user[16..20].copy_from_slice(&current.to_le_bytes());
    }
    Ok(())
}

struct Replacement {
    bytes: Vec<u8>,
    applied: bool,
}

impl Replacement {
    fn new(value: &str) -> Result<Self> {
        if value.contains(['\0', '\r', '\u{b}']) {
            return Err("ppt の本文に保存できない制御文字があります".into());
        }
        Ok(Self {
            bytes: value
                .replace('\n', "\r")
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect(),
            applied: false,
        })
    }
}

#[derive(Default)]
struct TextChanges {
    boxes: BTreeMap<usize, Replacement>,
    next_box: usize,
}

impl TextChanges {
    fn target(&mut self) -> Option<&mut Replacement> {
        let index = self.next_box;
        self.next_box += 1;
        self.boxes.get_mut(&index)
    }

    fn validate(&self) -> Result<()> {
        if self.boxes.values().any(|value| !value.applied) {
            return Err("旧 ppt に編集対象の文字欄がありません。PPTX で保存してください".into());
        }
        Ok(())
    }

    fn add_body<'a>(
        &mut self,
        fields: impl Iterator<Item = (usize, &'a (u32, String))> + Clone,
        old: &str,
        new: &str,
    ) -> Result<()> {
        let mut bodies: Vec<_> = fields
            .clone()
            .filter(|(_, (_, value))| !value.is_empty())
            .collect();
        if bodies.is_empty() {
            let mut empty = fields.clone();
            let field = empty
                .next()
                .ok_or("旧 ppt に編集対象の文字欄がありません。PPTX で保存してください")?;
            let field = if empty.next().is_none() {
                field
            } else {
                // TextTypeEnum distinguishes slide body placeholders from
                // freeform text and notes, even when all fields are empty.
                let mut placeholders =
                    fields.filter(|(_, (kind, _))| matches!(*kind, 1 | 5 | 7 | 8));
                match (placeholders.next(), placeholders.next()) {
                    (Some(placeholder), None) => placeholder,
                    _ => return Err(
                        "旧 ppt の空欄が複数あり、入力先を特定できません。PPTX で保存してください"
                            .into(),
                    ),
                }
            };
            bodies.push(field);
        }
        for (index, value) in body_replacements(&bodies, old, new)? {
            self.boxes.insert(index, Replacement::new(&value)?);
        }
        Ok(())
    }

    fn for_slide(text: &TextBodies, old: &Slide, new: &Slide) -> Result<Self> {
        let mut changes = Self::default();
        let fields = text.visible();
        let is_title = |kind| matches!(kind, 0 | 6);
        let title = fields
            .clone()
            .find(|(_, (kind, value))| is_title(*kind) && !value.is_empty())
            .or_else(|| fields.clone().find(|(_, (kind, _))| is_title(*kind)))
            .map(|(index, _)| index);
        let missing = "旧 ppt に編集対象の文字欄がありません。PPTX で保存してください";
        if old.title != new.title {
            changes
                .boxes
                .insert(title.ok_or(missing)?, Replacement::new(&new.title)?);
        }
        if old.body != new.body {
            let fields = fields.filter(|(index, (kind, value))| {
                Some(*index) != title && (!is_title(*kind) || !value.is_empty())
            });
            changes.add_body(fields, &old.body, &new.body)?;
        }
        Ok(changes)
    }
}

fn body_replacements(
    bodies: &[(usize, &(u32, String))],
    old: &str,
    new: &str,
) -> Result<Vec<(usize, String)>> {
    if let [(index, _)] = bodies {
        return Ok(vec![(*index, new.into())]);
    }
    if new.is_empty() {
        return Ok(bodies
            .iter()
            .map(|(index, _)| (*index, String::new()))
            .collect());
    }
    let old_units: Vec<_> = old.encode_utf16().collect();
    let new_units: Vec<_> = new.encode_utf16().collect();
    let edit = TextEdit::between(&old_units, &new_units);
    let mut start = 0;
    for (index, (_, value)) in bodies {
        let end = start + value.encode_utf16().count();
        if start <= edit.prefix && edit.old_suffix <= end {
            let new_end = edit.new_suffix + (end - edit.old_suffix);
            let replacement =
                String::from_utf16(&new_units[start..new_end]).map_err(|e| e.to_string())?;
            return Ok(vec![(*index, replacement)]);
        }
        start = end + 1; // The newline between text boxes is a display separator.
    }
    if old.bytes().filter(|&byte| byte == b'\n').count()
        == new.bytes().filter(|&byte| byte == b'\n').count()
    {
        let mut lines = new.split('\n');
        let mut changes = Vec::new();
        for (index, (_, old_value)) in bodies {
            let count = old_value.bytes().filter(|&byte| byte == b'\n').count() + 1;
            let value = lines.by_ref().take(count).collect::<Vec<_>>().join("\n");
            if value.is_empty() {
                return Err(
                    "旧 ppt の欄を空にすると区切りが変わります。PPTX で保存してください".into(),
                );
            }
            if value != *old_value {
                changes.push((*index, value));
            }
        }
        return Ok(changes);
    }
    Err("旧 ppt の複数の文字欄の区切りを特定できません。PPTX で保存してください".into())
}

fn text_units(data: &[u8]) -> impl Iterator<Item = u16> + '_ {
    data.chunks_exact(2)
        .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn position_class(unit: u16) -> u16 {
    match unit {
        0xd800..=0xdbff => 0xd800,
        0xdc00..=0xdfff => 0xdc00,
        0..=31 | 0x2028 | 0x2029 => unit,
        _ => u16::MAX,
    }
}

struct TextEdit {
    prefix: usize,
    old_suffix: usize,
    new_suffix: usize,
    old_len: usize,
    unchanged_paragraphs: Vec<(std::ops::Range<usize>, usize)>,
}

fn unique_paragraph_offsets(text: &[u16]) -> HashMap<&[u16], Option<usize>> {
    let mut unique = HashMap::new();
    let mut offset = 0;
    for paragraph in text.split_inclusive(|&unit| unit == 13) {
        unique
            .entry(paragraph)
            .and_modify(|position| *position = None)
            .or_insert(Some(offset));
        offset += paragraph.len();
    }
    unique
}

impl TextEdit {
    fn between(old: &[u16], new: &[u16]) -> Self {
        let mut prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let low_surrogate = |unit: &u16| (0xdc00..=0xdfff).contains(unit);
        if prefix > 0
            && (old.get(prefix).is_some_and(low_surrogate)
                || new.get(prefix).is_some_and(low_surrogate))
        {
            prefix -= 1;
        }
        let mut suffix = old[prefix..]
            .iter()
            .rev()
            .zip(new[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        if suffix > 0 && low_surrogate(&old[old.len() - suffix]) {
            suffix -= 1;
        }
        let old_suffix = old.len() - suffix;
        let new_suffix = new.len() - suffix;
        let mut unchanged_paragraphs = Vec::new();
        if old[prefix..old_suffix].contains(&13) && new[prefix..new_suffix].contains(&13) {
            let new_paragraphs = unique_paragraph_offsets(new);
            for (paragraph, old_start) in unique_paragraph_offsets(old) {
                let (Some(old_start), Some(new_start)) =
                    (old_start, new_paragraphs.get(paragraph).copied().flatten())
                else {
                    continue;
                };
                let old_end = old_start + paragraph.len();
                if old_start >= prefix
                    && old_end <= old_suffix
                    && new_start >= prefix
                    && new_start + paragraph.len() <= new_suffix
                {
                    unchanged_paragraphs.push((old_start..old_end, new_start));
                }
            }
            unchanged_paragraphs.sort_unstable_by_key(|(old, _)| old.start);
            if unchanged_paragraphs
                .windows(2)
                .any(|pair| pair[0].1 + pair[0].0.len() > pair[1].1)
            {
                unchanged_paragraphs.clear();
            }
        }
        Self {
            prefix,
            old_suffix,
            new_suffix,
            old_len: old.len(),
            unchanged_paragraphs,
        }
    }

    fn unchanged_range(&self, start: usize, end: usize) -> Option<(usize, usize)> {
        if start >= end || end > self.old_len {
            None
        } else if end <= self.prefix {
            Some((start, end))
        } else if start >= self.old_suffix {
            Some((
                self.new_suffix + (start - self.old_suffix),
                self.new_suffix + (end - self.old_suffix),
            ))
        } else {
            let index = self
                .unchanged_paragraphs
                .partition_point(|(old, _)| old.end <= start);
            self.unchanged_paragraphs
                .get(index)
                .filter(|(old, _)| start >= old.start && end <= old.end)
                .map(|(old, new)| (new + (start - old.start), new + (end - old.start)))
        }
    }

    fn rebase_range_record(&self, data: &[u8]) -> Result<Option<Vec<u8>>> {
        let start = u32at(data, 0)? as usize;
        let end = u32at(data, 4)? as usize;
        Ok(self.unchanged_range(start, end).map(|(start, end)| {
            let mut data = data.to_vec();
            data[..4].copy_from_slice(&(start as u32).to_le_bytes());
            data[4..8].copy_from_slice(&(end as u32).to_le_bytes());
            data
        }))
    }
}

fn rewrite_body(mut records: &[u8], replacement: &[u8], output: &mut Vec<u8>) -> Result<()> {
    const TEXT_RULER: u16 = 0x0fa6;
    const TEXT_BOOKMARK: u16 = 0x0fa7;
    const TEXT_SPECIAL_INFO: u16 = 0x0faa;
    const INTERACTIVE_INFO: u16 = 0x0ff2;
    const TEXT_INTERACTIVE_RANGE: u16 = 0x0fdf;
    let mut original = Vec::new();
    let mut metadata = Vec::new();
    while !records.is_empty() {
        let record = Record::take(&mut records)?;
        match record.kind {
            TEXT_CHARS => original.extend(text_units(record.data)),
            TEXT_BYTES => original.extend(record.data.iter().copied().map(u16::from)),
            _ => metadata.push(record),
        }
    }
    let edited: Vec<_> = text_units(replacement).collect();
    let stable_positions = original
        .iter()
        .copied()
        .map(position_class)
        .eq(edited.iter().copied().map(position_class));
    if !replacement.is_empty() {
        append(output, TEXT_CHARS, 0, replacement)?;
    }
    let edit = TextEdit::between(&original, &edited);
    let mut metadata = metadata.into_iter().peekable();
    while let Some(record) = metadata.next() {
        if is_text_field(record.kind) {
            let position = u32at(record.data, 0)? as usize;
            let position = if stable_positions {
                original
                    .get(position)
                    .filter(|unit| edited.get(position) == Some(*unit))
                    .map(|_| position)
            } else {
                edit.unchanged_range(position, position.saturating_add(1))
                    .map(|(start, _)| start)
            };
            if let Some(position) = position {
                let mut data = record.data.to_vec();
                data[..4].copy_from_slice(&(position as u32).to_le_bytes());
                append(output, record.kind, record.options, &data)?;
            }
        } else if record.kind == TEXT_SPECIAL_INFO {
            if let Some(data) = styles::rebase_special(record.data, &edit, stable_positions) {
                append(output, record.kind, record.options, &data)?;
            } else if stable_positions {
                append(output, record.kind, record.options, record.data)?;
            }
        } else if stable_positions || record.kind == TEXT_RULER {
            append(output, record.kind, record.options, record.data)?;
        } else if record.kind == STYLE_TEXT_PROP {
            if let Some(data) = styles::rebase(record.data, &edit, &edited) {
                append(output, record.kind, record.options, &data)?;
            }
        } else if record.kind == TEXT_BOOKMARK && record.data.len() == 12 {
            if let Some(data) = edit.rebase_range_record(record.data)? {
                append(output, record.kind, record.options, &data)?;
            }
        } else if record.kind == INTERACTIVE_INFO
            && let Some(anchor) = metadata.next_if(|anchor| {
                anchor.kind == TEXT_INTERACTIVE_RANGE && anchor.options >> 4 == record.options >> 4
            })
        {
            if let Some(data) = edit.rebase_range_record(anchor.data)? {
                append(output, record.kind, record.options, record.data)?;
                append(output, anchor.kind, anchor.options, &data)?;
            }
        }
    }
    Ok(())
}

fn is_text_field(kind: u16) -> bool {
    // Slide number, date/time, generic date, header, footer and RTF date.
    matches!(kind, 0x0fd8 | 0x0ff7..=0x0ffa | 0x1015)
}

fn rewrite_text(mut records: &[u8], changes: &mut TextChanges) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    while !records.is_empty() {
        let record = Record::take(&mut records)?;
        append(&mut output, record.kind, record.options, record.data)?;
        if record.kind != TEXT_HEADER {
            continue;
        }
        let Some(target) = changes.target() else {
            continue;
        };
        if target.applied {
            return Err(
                "旧 ppt の編集対象が複数の文字欄に分かれています。PPTX で保存してください".into(),
            );
        }
        target.applied = true;
        let start = records;
        while !records.is_empty() {
            let mut next = records;
            if Record::take(&mut next)?.kind == TEXT_HEADER {
                break;
            }
            records = next;
        }
        rewrite_body(
            &start[..start.len() - records.len()],
            &target.bytes,
            &mut output,
        )?;
    }
    Ok(output)
}

fn rewrite_drawing(mut records: &[u8], changes: &mut TextChanges, depth: usize) -> Result<Vec<u8>> {
    if depth > 64 {
        return Err("ppt の図形の入れ子が深すぎます".into());
    }
    let mut output = Vec::new();
    while !records.is_empty() {
        let record = Record::take(&mut records)?;
        if record.kind == CLIENT_TEXTBOX {
            let data = rewrite_text(record.data, changes)?;
            append(&mut output, record.kind, record.options, &data)?;
        } else if record.container() {
            let data = rewrite_drawing(record.data, changes, depth + 1)?;
            append(&mut output, record.kind, record.options, &data)?;
        } else {
            append(&mut output, record.kind, record.options, record.data)?;
        }
    }
    Ok(output)
}

fn rewrite_object_text(mut records: &[u8], changes: &mut TextChanges) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    while !records.is_empty() {
        let record = Record::take(&mut records)?;
        if record.kind == DRAWING {
            let data = rewrite_drawing(record.data, changes, 0)?;
            append(&mut output, record.kind, record.options, &data)?;
        } else {
            append(&mut output, record.kind, record.options, record.data)?;
        }
    }
    Ok(output)
}

fn rewrite_notes(records: &[u8], text: &TextBodies, old: &str, value: &str) -> Result<Vec<u8>> {
    let mut changes = TextChanges::default();
    changes.add_body(
        text.visible().filter(|(_, (kind, _))| *kind == 2),
        old,
        value,
    )?;
    let data = rewrite_object_text(records, &mut changes)?;
    changes.validate()?;
    Ok(data)
}

fn slides(document: &Document) -> &[Slide] {
    match &document.content {
        Content::Slides(slides) => slides,
        _ => unreachable!("PPT save requires a presentation"),
    }
}

fn append_slide_reference(
    output: &mut Vec<u8>,
    persist_id: u32,
    slide_id: u32,
    placeholder_count: u32,
    non_outline_data: bool,
) -> Result<()> {
    if !(1..=0xf_fffe).contains(&persist_id) || placeholder_count > 8 {
        return Err("ppt のスライド参照が範囲外です".into());
    }
    let mut data = [0; 20];
    data[..4].copy_from_slice(&persist_id.to_le_bytes());
    data[4] = u8::from(non_outline_data) << 2;
    data[8..12].copy_from_slice(&placeholder_count.to_le_bytes());
    data[12..16].copy_from_slice(&slide_id.to_le_bytes());
    append(output, SLIDE_PERSIST, 0, &data)
}

fn rewrite_slide_list(
    records: &[u8],
    order: &[u32],
    text: &mut HashMap<u32, TextChanges>,
) -> Result<Vec<u8>> {
    let mut tail = records;
    let mut boundaries = Vec::new();
    while !tail.is_empty() {
        let offset = records.len() - tail.len();
        let record = Record::take(&mut tail)?;
        if record.kind == SLIDE_PERSIST {
            boundaries.push((
                u32at(record.data, 12)?,
                offset,
                records.len() - tail.len(),
                record,
            ));
        }
    }
    let mut groups = HashMap::new();
    for (index, &(id, _, body, record)) in boundaries.iter().enumerate() {
        let end = boundaries
            .get(index + 1)
            .map_or(records.len(), |entry| entry.1);
        if groups.insert(id, (record, &records[body..end])).is_some() {
            return Err("ppt のスライド ID が重複しています".into());
        }
    }
    let prefix = boundaries.first().map_or(records.len(), |entry| entry.1);
    let mut output = records[..prefix].to_vec();
    for id in order {
        let (persist, body) = groups
            .remove(id)
            .ok_or("ppt の並べ替え対象が見つかりません")?;
        append(&mut output, SLIDE_PERSIST, persist.options, persist.data)?;
        if let Some(changes) = text.get_mut(id) {
            output.extend(rewrite_text(body, changes)?);
        } else {
            output.extend(body);
        }
    }
    Ok(output)
}

fn rewrite_notes_list(mut records: &[u8], removed: &HashSet<u32>) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    while !records.is_empty() {
        let record = Record::take(&mut records)?;
        if record.kind != SLIDE_PERSIST || !removed.contains(&u32at(record.data, 0)?) {
            append(&mut output, record.kind, record.options, record.data)?;
        }
    }
    Ok(output)
}

fn rewrite_named_shows(mut records: &[u8], removed: &HashSet<u32>) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    while !records.is_empty() {
        let show = Record::take(&mut records)?;
        if show.kind != NAMED_SHOW {
            append(&mut output, show.kind, show.options, show.data)?;
            continue;
        }
        let mut children = show.data;
        let mut updated = Vec::new();
        while !children.is_empty() {
            let item = Record::take(&mut children)?;
            if item.kind == NAMED_SHOW_SLIDES {
                if !item.data.len().is_multiple_of(4) {
                    return Err("ppt のユーザー設定のスライド一覧が不正です".into());
                }
                let slides: Vec<u8> = item
                    .data
                    .chunks_exact(4)
                    .filter(|id| !removed.contains(&u32::from_le_bytes((*id).try_into().unwrap())))
                    .flatten()
                    .copied()
                    .collect();
                if !slides.is_empty() {
                    append(&mut updated, item.kind, item.options, &slides)?;
                }
            } else {
                append(&mut updated, item.kind, item.options, item.data)?;
            }
        }
        append(&mut output, show.kind, show.options, &updated)?;
    }
    Ok(output)
}

fn set_first_slide_number(data: &mut [u8], number: i32) -> Result<()> {
    let number = u16::try_from(number)
        .ok()
        .filter(|&number| number < 10_000)
        .ok_or("旧 ppt のスライド開始番号が範囲外です")?;
    data.get_mut(DOCUMENT_FIRST_SLIDE_NUMBER)
        .ok_or("PPT の DocumentAtom にスライド開始番号がありません")?
        .copy_from_slice(&number.to_le_bytes());
    Ok(())
}

fn rewrite_document(
    mut records: &[u8],
    (units, right_to_left, first_number): (Option<[u32; 2]>, Option<bool>, Option<i32>),
    order: Option<&[u32]>,
    text: &mut HashMap<u32, TextChanges>,
    print: Option<&PrintSettings>,
    (removed_notes, removed_slides): (&HashSet<u32>, &HashSet<u32>),
    retained_indices: Option<&[usize]>,
) -> Result<Vec<u8>> {
    let show_edit = if let Some(retained) = retained_indices {
        prepare_slide_show_edit(
            records,
            retained,
            order.ok_or("ppt のスライド一覧がありません")?,
        )?
    } else {
        SlideShowEdit::default()
    };
    let mut output = Vec::new();
    let mut pending_print = print;
    let mut print_insertion = None;
    while !records.is_empty() {
        let record = Record::take(&mut records)?;
        if matches!(record.kind, ROUND_TRIP_TABLE_STYLES | END_DOCUMENT)
            && print_insertion.is_none()
        {
            print_insertion = Some(output.len());
        }
        if record.kind == DOCUMENT_ATOM
            && (units.is_some() || right_to_left.is_some() || first_number.is_some())
        {
            let mut data = match units {
                Some(units) => document_atom(Some(record.data), units)?,
                None => record.data.to_vec(),
            };
            if let Some(right_to_left) = right_to_left {
                *data
                    .get_mut(DOCUMENT_RIGHT_TO_LEFT)
                    .ok_or("PPT の DocumentAtom に並び方向がありません")? = u8::from(right_to_left);
            }
            if let Some(number) = first_number {
                set_first_slide_number(&mut data, number)?;
            }
            append(&mut output, record.kind, record.options, &data)?;
        } else if record.kind == SLIDE_LIST
            && record.options == 0xf
            && let Some(order) = order
        {
            let data = rewrite_slide_list(record.data, order, text)?;
            append(&mut output, record.kind, record.options, &data)?;
        } else if record.kind == SLIDE_LIST && record.options == 0x2f && !removed_notes.is_empty() {
            let notes = rewrite_notes_list(record.data, removed_notes)?;
            if !notes.is_empty() {
                append(&mut output, record.kind, record.options, &notes)?;
            }
        } else if record.kind == NAMED_SHOWS
            && (!removed_slides.is_empty() || !show_edit.added_show.is_empty())
        {
            let mut data = rewrite_named_shows(record.data, removed_slides)?;
            data.extend(&show_edit.added_show);
            append(&mut output, record.kind, record.options, &data)?;
        } else if record.kind == SLIDE_SHOW_DOC_INFO
            && let Some(data) = &show_edit.settings
        {
            append(&mut output, record.kind, record.options, data)?;
            if !show_edit.has_named_shows && !show_edit.added_show.is_empty() {
                append(&mut output, NAMED_SHOWS, 0xf, &show_edit.added_show)?;
            }
        } else if record.kind == PRINT_OPTIONS
            && let Some(settings) = pending_print.take()
        {
            append_print_options(&mut output, print_option_bytes(record)?, settings)?;
        } else {
            append(&mut output, record.kind, record.options, record.data)?;
        }
    }
    if let Some(settings) = pending_print {
        let trailing = output.split_off(print_insertion.unwrap_or(output.len()));
        append_print_options(&mut output, [0, 2, 0, 0, 0], settings)?;
        output.extend(trailing);
    }
    Ok(output)
}

#[derive(Default)]
struct SlideShowEdit {
    settings: Option<Vec<u8>>,
    added_show: Vec<u8>,
    has_named_shows: bool,
}

fn prepare_slide_show_edit(
    mut records: &[u8],
    retained: &[usize],
    order: &[u32],
) -> Result<SlideShowEdit> {
    let mut info = None;
    let mut shows = None;
    while !records.is_empty() {
        let record = Record::take(&mut records)?;
        match record.kind {
            SLIDE_SHOW_DOC_INFO => info = Some(record.data),
            NAMED_SHOWS => shows = Some(record.data),
            _ => {}
        }
    }
    let Some(record) = info else {
        return Ok(SlideShowEdit::default());
    };
    let (data, selected) = rewrite_slide_show_range(record, retained)?;
    if selected.is_empty() {
        return Ok(SlideShowEdit {
            settings: Some(data),
            ..Default::default()
        });
    }
    make_range_named_show(data, &selected, order, shows)
}

fn make_range_named_show(
    mut info: Vec<u8>,
    positions: &[usize],
    order: &[u32],
    shows: Option<&[u8]>,
) -> Result<SlideShowEdit> {
    let mut names = HashSet::new();
    let mut records = shows.unwrap_or_default();
    while !records.is_empty() {
        let show = Record::take(&mut records)?;
        if show.kind == NAMED_SHOW {
            let mut children = show.data;
            let first = Record::take(&mut children)?;
            if first.kind != C_STRING || !first.data.len().is_multiple_of(2) {
                return Err("ppt のユーザー設定のスライドショー名が不正です".into());
            }
            names.insert(show_name(first.data).to_lowercase());
        }
    }
    let name = (1..=names.len() + 1)
        .map(|i| format!("Wxele range {i}"))
        .find(|name| !names.contains(&name.to_lowercase()))
        .ok_or("ppt のスライドショーに名前を付けられません")?;
    let name_data: Vec<_> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let ids: Vec<_> = positions
        .iter()
        .flat_map(|&position| order[position - 1].to_le_bytes())
        .collect();
    let mut show = Vec::new();
    append(&mut show, C_STRING, 0, &name_data)?;
    append(&mut show, NAMED_SHOW_SLIDES, 0, &ids)?;
    let mut generated = Vec::new();
    append(&mut generated, NAMED_SHOW, 0xf, &show)?;
    info[12..76].fill(0);
    info[12..12 + name_data.len()].copy_from_slice(&name_data);
    let flags = (u16at(&info, 76)? & !4) | 8;
    info[76..78].copy_from_slice(&flags.to_le_bytes());
    Ok(SlideShowEdit {
        settings: Some(info),
        added_show: generated,
        has_named_shows: shows.is_some(),
    })
}

fn rewrite_slide_show_range(record: &[u8], retained: &[usize]) -> Result<(Vec<u8>, Vec<usize>)> {
    if record.len() != 80 {
        return Err("ppt のスライドショー設定レコードが不正です".into());
    }
    let mut data = record.to_vec();
    if u16at(record, 76)? & 4 == 0 {
        return Ok((data, Vec::new()));
    }
    let first = usize::from(u16at(record, 8)?);
    let last = usize::from(u16at(record, 10)?);
    if first == 0 || first > last || last > i16::MAX as usize {
        return Err("ppt のスライドショー範囲が不正です".into());
    }
    let included: Vec<_> = retained
        .iter()
        .enumerate()
        .filter(|&(_, &index)| (first - 1..last).contains(&index))
        .map(|(index, _)| index + 1)
        .collect();
    let (start, end) = if let (Some(&start), Some(&end)) = (included.first(), included.last()) {
        if end - start + 1 != included.len() {
            return Ok((data, included));
        }
        (start, end)
    } else {
        // If the entire range was removed, keep a one-slide show using the
        // following survivor in the old order, or the nearest preceding one.
        let index = retained
            .iter()
            .enumerate()
            .min_by_key(|&(_, &index)| (index < last, index.abs_diff(last)))
            .ok_or("ppt に再生できるスライドがありません")?
            .0
            + 1;
        (index, index)
    };
    for (offset, index) in [(8, start), (10, end)] {
        let value = i16::try_from(index).map_err(|_| "ppt のスライドショー範囲が大きすぎます")?;
        data[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }
    Ok((data, Vec::new()))
}

fn append_print_options(
    output: &mut Vec<u8>,
    mut data: [u8; 5],
    settings: &PrintSettings,
) -> Result<()> {
    let old_mode = PRINT_MODES.get(usize::from(data[0])).copied().flatten();
    if old_mode.unwrap_or_default() != settings.slide_handout {
        data[0] = PRINT_MODES
            .iter()
            .position(|mode| *mode == Some(settings.slide_handout))
            .unwrap() as u8;
    }
    if settings.slide_print_color != print_color(data[1]) {
        data[1] = PRINT_COLORS
            .iter()
            .position(|&color| color == settings.slide_print_color)
            .unwrap() as u8;
    }
    data[2] = u8::from(settings.slide_print_hidden);
    data[3] = u8::from(settings.slide_print_fit);
    data[4] = u8::from(settings.slide_print_frame);
    append(output, PRINT_OPTIONS, 0, &data)
}

fn supported_print_settings(mut base: PrintSettings, requested: &PrintSettings) -> PrintSettings {
    base.slide_handout = requested.slide_handout;
    base.slide_print_hidden = requested.slide_print_hidden;
    base.slide_print_fit = requested.slide_print_fit;
    base.slide_print_color = requested.slide_print_color;
    base.slide_print_frame = requested.slide_print_frame;
    base
}

fn rewrite_visibility(records: &[u8], hidden: bool) -> Result<Vec<u8>> {
    let mut children = records;
    let mut transition = None;
    let mut slide_atom_end = None;
    while !children.is_empty() {
        let offset = records.len() - children.len();
        let record = Record::take(&mut children)?;
        if record.kind == SLIDE_SHOW_INFO {
            if record.data.len() != 16 || transition.replace(offset + 8 + 10).is_some() {
                return Err("ppt の画面切り替えレコードが不正です".into());
            }
        } else if record.kind == SLIDE_ATOM {
            slide_atom_end = Some(records.len() - children.len());
        }
    }
    if let Some(offset) = transition {
        let mut output = records.to_vec();
        output[offset] = (output[offset] & !4) | (u8::from(hidden) << 2);
        Ok(output)
    } else {
        let offset = slide_atom_end.ok_or("ppt にスライド設定レコードがありません")?;
        let mut output = records[..offset].to_vec();
        let mut transition = [0; 16];
        // No effect, with manual advance enabled.
        transition[10] = 1 | (u8::from(hidden) << 2);
        append(&mut output, SLIDE_SHOW_INFO, 0, &transition)?;
        output.extend(&records[offset..]);
        Ok(output)
    }
}

fn append_object(
    bytes: &mut Vec<u8>,
    entries: &mut BTreeMap<u32, u32>,
    (id, offset): (u32, usize),
    kind: u16,
    edit: impl FnOnce(&[u8]) -> Result<Vec<u8>>,
) -> Result<()> {
    let record = Record::at(bytes, offset, kind)?;
    let data = edit(record.data)?;
    if data == record.data {
        return Ok(());
    }
    entries.insert(id, bytes.len() as u32);
    append(bytes, kind, record.options, &data)?;
    if bytes.len() as u64 > STREAM_LIMIT {
        return Err("ppt のストリームが大きすぎます".into());
    }
    Ok(())
}

fn update_streams(
    bytes: &mut Vec<u8>,
    user: &mut Vec<u8>,
    original: Presentation,
    doc: &Document,
) -> Result<(bool, Document)> {
    let old_slides = slides(&original.document);
    let new_slides = slides(doc);
    let unsupported = "旧 ppt では既存スライドの並べ替え・削除、寸法、表示・非表示、既存の単色背景、タイトル・本文・ノートと一部の印刷設定を保存できます。他の変更は PPTX で保存してください";
    let supported_print = supported_print_settings(original.document.print.clone(), &doc.print);
    if new_slides.is_empty() && !old_slides.is_empty()
        || new_slides.len() > old_slides.len()
        || doc.print != supported_print
    {
        return Err(unsupported.into());
    }
    let print_changed = supported_print != original.document.print;
    let mut indices: HashMap<_, _> = old_slides
        .iter()
        .enumerate()
        .map(|(index, slide)| (slide.legacy_ppt_id, index))
        .collect();
    let mut matches = Vec::with_capacity(new_slides.len());
    let mut order = Vec::with_capacity(new_slides.len());
    let mut text = HashMap::new();
    for new in new_slides {
        let id = new.legacy_ppt_id.ok_or(unsupported)?;
        let index = indices.remove(&Some(id)).ok_or(unsupported)?;
        let old = &old_slides[index];
        let mut expected = old.clone();
        expected.set_body(new.body.clone());
        let preserves_box_count =
            expected.legacy_body_box_starts.len() == old.legacy_body_box_starts.len();
        let same_text_layout = |reference: &Slide| {
            reference.legacy_body_line_flows == new.legacy_body_line_flows
                && reference.legacy_text_bounds == new.legacy_text_bounds
                && reference.legacy_text_rotations == new.legacy_text_rotations
                && reference.legacy_text_insets == new.legacy_text_insets
                && reference.legacy_text_alignment == new.legacy_text_alignment
                && reference.legacy_text_no_wrap == new.legacy_text_no_wrap
                && reference.legacy_text_font_scales == new.legacy_text_font_scales
                && reference.legacy_body_box_starts == new.legacy_body_box_starts
        };
        if old.legacy_shapes != new.legacy_shapes
            || old.legacy_gradient != new.legacy_gradient
            || old.legacy_text_flow != new.legacy_text_flow
            || !(same_text_layout(old) || preserves_box_count && same_text_layout(&expected))
        {
            return Err(unsupported.into());
        }
        if old.inherited_background != new.inherited_background
            || old.background != new.background
                && new.background.is_none()
                && old.inherited_background.is_none()
        {
            return Err(
                "継承できる単色背景がない旧 ppt の背景解除は PPTX で保存してください".into(),
            );
        }
        if old.title != new.title || old.body != new.body {
            text.insert(
                id,
                TextChanges::for_slide(&original.slide_text[index], old, new)?,
            );
        }
        matches.push(index);
        order.push(id);
    }
    let order_changed = matches.iter().copied().ne(0..old_slides.len());
    let rewrite_list = !text.is_empty() || order_changed;
    let removed_slides = indices.keys().copied().flatten().collect();
    let removed_notes: HashSet<_> = indices
        .values()
        .filter_map(|&index| {
            original.note_objects[index]
                .as_ref()
                .map(|note| note.persist.0)
        })
        .collect();

    let mut entries = BTreeMap::new();
    let mut saved_size = original.document.slide_size;
    let mut changed_units = None;
    if doc.slide_size != saved_size {
        let size = doc.slide_size.validate()?;
        let units = [size.width, size.height].map(|emu| (emu * 2 + 1587) / 3175);
        saved_size = SlideSize {
            width: master_units_to_emu(units[0]),
            height: master_units_to_emu(units[1]),
        };
        if saved_size != original.document.slide_size {
            changed_units = Some(units);
        }
    }
    let changed_direction = (doc.slide_right_to_left != original.document.slide_right_to_left)
        .then_some(doc.slide_right_to_left);
    let changed_number = doc
        .slide_first_number
        .filter(|&number| Some(number) != original.document.slide_first_number);
    if changed_units.is_some()
        || changed_direction.is_some()
        || changed_number.is_some()
        || rewrite_list
        || print_changed
    {
        append_object(
            bytes,
            &mut entries,
            original.document_object,
            DOCUMENT,
            |data| {
                rewrite_document(
                    data,
                    (changed_units, changed_direction, changed_number),
                    rewrite_list.then_some(order.as_slice()),
                    &mut text,
                    print_changed.then_some(&doc.print),
                    (&removed_notes, &removed_slides),
                    order_changed.then_some(matches.as_slice()),
                )
            },
        )?;
    }
    for (&i, new) in matches.iter().zip(new_slides) {
        let old = &old_slides[i];
        let changes = text.get_mut(&new.legacy_ppt_id.ok_or(unsupported)?);
        let background_changed = old.background != new.background;
        if old.hidden != new.hidden || changes.is_some() || background_changed {
            append_object(
                bytes,
                &mut entries,
                original.slide_objects[i],
                SLIDE,
                |records| {
                    let data = if let Some(changes) = changes {
                        let data = rewrite_object_text(records, changes)?;
                        changes.validate()?;
                        data
                    } else {
                        records.to_vec()
                    };
                    let data = if background_changed {
                        super::background::edit(&data, new.background)?
                    } else {
                        data
                    };
                    if old.hidden != new.hidden {
                        rewrite_visibility(&data, new.hidden)
                    } else {
                        Ok(data)
                    }
                },
            )?;
        }
        if old.notes != new.notes {
            let target = original.note_objects[i]
                .as_ref()
                .ok_or("新しい発表者ノートは PPTX で保存してください")?;
            append_object(bytes, &mut entries, target.persist, NOTES, |data| {
                rewrite_notes(data, &target.text, &old.notes, &new.notes)
            })?;
        }
    }
    if entries.is_empty() {
        return Ok((false, original.document));
    }
    let previous = u32at(Record::at(user, 0, CURRENT_USER)?.data, 8)?;
    let mut edit: [u8; 28] = Record::at(bytes, previous as usize, USER_EDIT)?
        .data
        .try_into()
        .map_err(|_| "この ppt の編集履歴には書き込めません")?;
    let last_slide = u32at(&edit, 0)?;
    if indices.contains_key(&Some(last_slide)) {
        edit[..4].copy_from_slice(&order[0].to_le_bytes());
    }
    append_edit(bytes, user, &entries, edit)?;

    let reopened = parse(bytes, user)?.document;
    if reopened.slide_size != saved_size
        || reopened.slide_right_to_left != doc.slide_right_to_left
        || reopened.slide_first_number
            != doc.slide_first_number.or(original.document.slide_first_number)
        || slides(&reopened).iter().zip(new_slides).zip(&matches).any(
            |((saved, requested), &old)| !matches_saved_slide(saved, requested, &old_slides[old]),
        )
        || slides(&reopened).len() != new_slides.len()
        || reopened.print != doc.print
    {
        return Err("ppt の変更を正しく書き戻せませんでした".into());
    }
    Ok((true, reopened))
}

fn matches_saved_slide(saved: &Slide, requested: &Slide, old: &Slide) -> bool {
    if saved == requested {
        return true;
    }
    let title_transition = old.title.is_empty() != requested.title.is_empty();
    let body_transition = old.body.is_empty() != requested.body.is_empty();
    if !title_transition && !body_transition {
        return false;
    }

    fn unchanged_parts_match<T: PartialEq>(
        saved: &[T],
        requested: &[T],
        default: T,
        title_transition: bool,
        body_transition: bool,
    ) -> bool {
        let title_matches = title_transition
            || saved.first().unwrap_or(&default) == requested.first().unwrap_or(&default);
        let body_matches = body_transition
            || (1..saved.len().max(requested.len()))
                .all(|i| saved.get(i).unwrap_or(&default) == requested.get(i).unwrap_or(&default));
        title_matches && body_matches
    }

    let mut expected = requested.clone();
    // An empty text box does not contribute its geometry or styles to the
    // logical slide. On an empty/nonempty transition, compare only the
    // unaffected section and accept the metadata read from the existing box.
    macro_rules! reconcile {
        ($field:ident, $default:expr) => {
            if !unchanged_parts_match(
                &saved.$field,
                &requested.$field,
                $default,
                title_transition,
                body_transition,
            ) {
                return false;
            }
            expected.$field.clone_from(&saved.$field);
        };
    }
    reconcile!(legacy_text_bounds, None);
    reconcile!(legacy_text_rotations, 0);
    reconcile!(legacy_text_insets, [None; 4]);
    reconcile!(legacy_text_alignment, 0);
    reconcile!(legacy_text_no_wrap, false);
    reconcile!(legacy_text_font_scales, 1_000_000);
    if title_transition {
        expected.legacy_text_flow[0] = saved.legacy_text_flow[0];
        expected.legacy_text_underlines[0].clone_from(&saved.legacy_text_underlines[0]);
        expected.legacy_text_emphasis[0].clone_from(&saved.legacy_text_emphasis[0]);
    }
    if body_transition {
        expected.legacy_text_underlines[1].clone_from(&saved.legacy_text_underlines[1]);
        expected.legacy_text_emphasis[1].clone_from(&saved.legacy_text_emphasis[1]);
        expected.legacy_text_flow[1] = saved.legacy_text_flow[1];
        expected
            .legacy_body_box_starts
            .clone_from(&saved.legacy_body_box_starts);
        expected
            .legacy_body_line_flows
            .clone_from(&saved.legacy_body_line_flows);
        expected
            .legacy_outline_levels
            .clone_from(&saved.legacy_outline_levels);
        expected
            .legacy_outline_bullets
            .clone_from(&saved.legacy_outline_bullets);
    }
    &expected == saved
}

fn open_source(doc: &Document) -> Result<(&Path, cfb::CompoundFile<Cursor<Vec<u8>>>)> {
    let source = doc
        .path
        .as_deref()
        .filter(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("ppt"))
        })
        .ok_or("旧 ppt で保存するには元の PPT ファイルが必要です")?;
    if doc.source_stamp.is_none() || !crate::formats::source_matches(doc, source) {
        return Err(
            "元の PPT ファイルが変更されたか見つかりません。PPTX で保存してください".into(),
        );
    }
    let original = std::fs::read(source).map_err(|e| e.to_string())?;
    let file = cfb::CompoundFile::open(Cursor::new(original)).map_err(|e| e.to_string())?;
    Ok((source, file))
}

pub(in crate::formats) fn validate_update(doc: &Document) -> Result<()> {
    let (source, mut file) = open_source(doc)?;
    update_presentation(&mut file, doc)?;
    if !crate::formats::source_matches(doc, source) {
        return Err("検証中に元の PPT ファイルが変更されました".into());
    }
    Ok(())
}

pub(in crate::formats) fn save(doc: &mut Document, path: &Path) -> Result<()> {
    let modern = doc
        .path
        .as_deref()
        .and_then(Path::extension)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pptx"));
    if modern || doc.path.is_none() && doc.package.is_none() {
        let detached;
        let source = if modern {
            detached = prepare_modern_export(doc)?;
            &detached
        } else {
            &*doc
        };
        let (bytes, reopened) = new_presentation(source)?;
        crate::formats::write_document_bytes(doc, path, &bytes)?;
        doc.content = reopened.content;
        doc.slide_size = reopened.slide_size;
        doc.slide_first_number = reopened.slide_first_number;
        doc.legacy_ppt_generated = reopened.legacy_ppt_generated;
        doc.package = None;
        return Ok(());
    }
    let (source, mut file) = open_source(doc)?;
    let (updated, bytes, user, reopened) = update_presentation(&mut file, doc)?;
    if updated {
        for (name, data) in [(DOCUMENT_STREAM, bytes), (USER_STREAM, user)] {
            file.create_stream(name)
                .and_then(|mut stream| stream.write_all(&data))
                .map_err(|e| e.to_string())?;
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    if !crate::formats::source_matches(doc, source) {
        return Err("保存中に元の PPT ファイルが変更されました".into());
    }
    crate::formats::write_document_bytes(doc, path, &file.into_inner().into_inner())?;
    doc.content = reopened.content;
    doc.slide_size = reopened.slide_size;
    doc.slide_first_number = reopened.slide_first_number;
    doc.legacy_ppt_shows = reopened.legacy_ppt_shows;
    doc.legacy_ppt_generated = reopened.legacy_ppt_generated;
    Ok(())
}

fn update_presentation(
    file: &mut cfb::CompoundFile<Cursor<Vec<u8>>>,
    doc: &Document,
) -> Result<(bool, Vec<u8>, Vec<u8>, Document)> {
    let mut bytes = read_stream(file, DOCUMENT_STREAM)?;
    let mut user = read_stream(file, USER_STREAM)?;
    let original = parse(&bytes, &user)?;
    let vertical = doc.print.slide_handout_vertical;
    let owned_order = has_vertical_handout_order(file)?;
    set_vertical_handout_order(file, owned_order, vertical)?;
    let has_paper = write_print_paper(file, &doc.print)?;
    let native = native_print_document(doc);
    if original.document.legacy_ppt_generated
        && file.walk().count() == 3 + usize::from(vertical) + usize::from(has_paper)
        && let Some((bytes, user, reopened)) =
            rebuild_generated_presentation(&bytes, &user, &original.document, &native)?
    {
        return Ok((true, bytes, user, reopened));
    }
    let (updated, reopened) = update_streams(&mut bytes, &mut user, original, &native)?;
    Ok((updated, bytes, user, reopened))
}

fn rebuild_generated_presentation(
    bytes: &[u8],
    user: &[u8],
    original: &Document,
    requested: &Document,
) -> Result<Option<(Vec<u8>, Vec<u8>, Document)>> {
    // Prefer an incremental edit for text, visibility, page setup and order.
    // Only rebuild for new slides or edits to the actual text frames and runs.
    let existing: HashMap<_, _> = slides(original)
        .iter()
        .filter_map(|slide| Some((slide.legacy_ppt_id?, slide)))
        .collect();
    let needs_rebuild = slides(requested).iter().any(|new| {
        let Some(old) = new.legacy_ppt_id.and_then(|id| existing.get(&id).copied()) else {
            return true;
        };
        if old == new {
            return false;
        }
        let mut expected = old.clone();
        expected.set_title(new.title.clone());
        expected.set_body(new.body.clone());
        expected.notes.clone_from(&new.notes);
        expected.background = new.background;
        expected.hidden = new.hidden;
        *new != expected
    });
    if !needs_rebuild {
        return Ok(None);
    }
    let detach = |slide: &mut Slide| {
        slide.inherited_background = None;
        slide.legacy_ppt_id = None;
    };
    let mut clean = original.clone();
    let Some(original_ids) = slides(original)
        .iter()
        .map(|slide| slide.legacy_ppt_id)
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(None);
    };
    let Content::Slides(slides) = &mut clean.content else {
        unreachable!()
    };
    slides.iter_mut().for_each(detach);
    let Ok((baseline, baseline_user, _)) = new_streams_for_ids(&clean, &original_ids) else {
        return Ok(None);
    };
    let (document_id, entries) = current_document(bytes, user)?;
    let (baseline_id, baseline_entries) = current_document(&baseline, &baseline_user)?;
    if document_id != baseline_id || entries.len() != baseline_entries.len() {
        return Ok(None);
    }
    for (id, offset) in entries {
        let Some(&baseline_offset) = baseline_entries.get(&id) else {
            return Ok(None);
        };
        let mut current_tail = &bytes[offset..];
        let mut baseline_tail = &baseline[baseline_offset..];
        let actual = Record::take(&mut current_tail)?;
        let expected = Record::take(&mut baseline_tail)?;
        if (actual.kind, actual.options, actual.data)
            != (expected.kind, expected.options, expected.data)
        {
            return Ok(None);
        }
    }
    let mut expanded = requested.clone();
    expanded.slide_first_number = requested.slide_first_number.or(original.slide_first_number);
    let Content::Slides(new_slides) = &mut expanded.content else {
        unreachable!()
    };
    let mut remaining = existing;
    let used_ids: HashSet<_> = original_ids.into_iter().collect();
    let mut unused_ids = (256..=0x7fff_ffff).filter(|id| !used_ids.contains(id));
    let mut slide_ids = Vec::with_capacity(new_slides.len());
    for new in new_slides {
        let Some(id) = new.legacy_ppt_id else {
            if new.inherited_background == Some([255; 3]) {
                new.inherited_background = None;
            }
            slide_ids.push(
                unused_ids.next().ok_or("旧 PPT のスライドIDを割り当てられません")?,
            );
            continue;
        };
        let Some(old) = remaining.remove(&id) else {
            return Ok(None);
        };
        if new.inherited_background != old.inherited_background {
            return Ok(None);
        }
        detach(new);
        slide_ids.push(id);
    }
    new_streams_for_ids(&expanded, &slide_ids).map(Some)
}

fn prepare_modern_export(doc: &Document) -> Result<Document> {
    use crate::formats::pptx;
    let unsupported =
        "この PPTX には旧 ppt で保持できない書式や機能があります。PPTX で保存してください";
    let package = doc.package.as_deref().ok_or(unsupported)?;
    let detach = |mut document: Document| -> Result<Document> {
        document.package = None;
        let Content::Slides(slides) = &mut document.content else {
            unreachable!("PPT save requires a presentation")
        };
        for slide in slides {
            if slide
                .inherited_background
                .is_some_and(|color| color != [255; 3])
            {
                return Err(unsupported.into());
            }
            slide.inherited_background = None;
            if let Some(part) = slide.source_part.take() {
                pptx::project_legacy_export_frames(
                    slide,
                    &package.get(&part)?,
                    document.slide_size,
                );
            }
        }
        Ok(document)
    };
    let loaded = pptx::read(package.clone())?;
    let parts = slides(&loaded)
        .iter()
        .map(|slide| slide.source_part.clone())
        .collect::<Vec<_>>();
    let mut original = detach(loaded)?;
    if let Content::Slides(slides) = &mut original.content {
        for slide in slides {
            slide.legacy_text_font_scales.clear();
        }
    }
    let mut canonical = pptx::write(&original)?;
    for part in &parts {
        let Some(part) = part else { continue };
        if !canonical.parts.contains_key(part)
            || package.parts.get(part) == canonical.parts.get(part)
        {
            continue;
        }
        let mut root = canonical.get(part)?;
        pptx::restore_legacy_export_frame_properties(
            &mut root,
            &package.get(part)?,
            original.slide_size,
        );
        canonical.put(part, &root);
    }
    // Detect formatting, drawings and relationships outside the projected fields.
    if canonical.parts != package.parts {
        return Err(unsupported.into());
    }
    let mut export = detach(doc.clone())?;
    if let Content::Slides(slides) = &mut export.content {
        for slide in slides {
            bake_legacy_font_sizes(slide)?;
            round_legacy_baseline_offsets(slide)?;
        }
    }
    Ok(export)
}

fn bake_legacy_font_sizes(slide: &mut Slide) -> Result<()> {
    let scales = std::mem::take(&mut slide.legacy_text_font_scales);
    for (part, (text, default_size)) in [(&slide.title, 3200), (&slide.body, 2000)]
        .into_iter()
        .enumerate()
    {
        let sizes = &mut slide.legacy_text_emphasis[part].font_sizes;
        if sizes
            .iter()
            .any(|(_, size)| !(100..=400_000).contains(size))
        {
            return Err("旧 PPT で保存できない文字サイズです".into());
        }
        if scales.is_empty() && sizes.iter().all(|(_, size)| size % 100 == 0) {
            continue;
        }
        let mut output: Vec<(std::ops::Range<usize>, u32)> = Vec::new();
        let mut line = 0;
        for (byte, ch) in text.char_indices() {
            let scale_index = if part == 0 { 0 } else { line + 1 };
            let scale = scales.get(scale_index).copied().unwrap_or(1_000_000);
            if ch == '\n' {
                line += 1;
                if part == 1 && slide.legacy_body_box_starts.binary_search(&line).is_ok() {
                    continue;
                }
            }
            let size = sizes
                .get(sizes.partition_point(|(range, _)| range.end <= byte))
                .filter(|(range, _)| range.contains(&byte))
                .map_or(default_size, |(_, size)| *size);
            let points = (u64::from(size) * u64::from(scale) + 50_000_000) / 100_000_000;
            let size = points.clamp(1, 4000) as u32 * 100;
            if size == default_size {
                continue;
            }
            let end = byte + ch.len_utf8();
            if let Some((previous, _)) = output
                .last_mut()
                .filter(|(range, value)| range.end == byte && *value == size)
            {
                previous.end = end;
            } else {
                output.push((byte..end, size));
            }
        }
        *sizes = output;
    }
    Ok(())
}

fn round_legacy_baseline_offsets(slide: &mut Slide) -> Result<()> {
    for emphasis in &mut slide.legacy_text_emphasis {
        let offsets = &mut emphasis.baseline_shifts;
        if offsets
            .iter()
            .any(|(_, value)| !(-100_000..=100_000).contains(value))
        {
            return Err(
                "旧 PPT の上付き・下付き文字の位置は −100% から 100% の範囲で指定してください"
                    .into(),
            );
        }
        if offsets.iter().all(|(_, value)| value % 1000 == 0) {
            continue;
        }
        let mut rounded: Vec<(std::ops::Range<usize>, i32)> = Vec::with_capacity(offsets.len());
        for (range, value) in offsets.drain(..) {
            let value = (value.abs() + 500) / 1000 * 1000 * value.signum();
            if value == 0 {
                continue;
            }
            if let Some((previous, _)) = rounded
                .last_mut()
                .filter(|(previous, existing)| previous.end == range.start && *existing == value)
            {
                previous.end = range.end;
            } else {
                rounded.push((range, value));
            }
        }
        *offsets = rounded;
    }
    Ok(())
}

fn new_presentation(doc: &Document) -> Result<(Vec<u8>, Document)> {
    let (bytes, user, reopened) = new_streams(&native_print_document(doc))?;
    let mut file =
        cfb::CompoundFile::create_with_version(cfb::Version::V3, Cursor::new(Vec::new()))
            .map_err(|e| e.to_string())?;
    for (name, data) in [(DOCUMENT_STREAM, bytes), (USER_STREAM, user)] {
        file.create_stream(name)
            .and_then(|mut stream| stream.write_all(&data))
            .map_err(|e| e.to_string())?;
    }
    set_vertical_handout_order(&mut file, false, doc.print.slide_handout_vertical)?;
    write_print_paper(&mut file, &doc.print)?;
    file.flush().map_err(|e| e.to_string())?;
    Ok((file.into_inner().into_inner(), reopened))
}

fn native_print_document(doc: &Document) -> std::borrow::Cow<'_, Document> {
    let default_paper = PrintPaper::from(&Document::new(Kind::Presentation).print);
    if !doc.print.slide_handout_vertical && PrintPaper::from(&doc.print) == default_paper {
        return std::borrow::Cow::Borrowed(doc);
    }
    let mut native = doc.clone();
    default_paper.apply(&mut native.print);
    native.print.slide_handout_vertical = false;
    std::borrow::Cow::Owned(native)
}

fn write_print_paper(
    file: &mut cfb::CompoundFile<Cursor<Vec<u8>>>,
    print: &PrintSettings,
) -> Result<bool> {
    let paper = PrintPaper::from(print);
    let existing = read_print_paper(file)?;
    if paper == PrintPaper::from(&Document::new(Kind::Presentation).print) {
        if existing.is_some() {
            file.remove_stream(PRINT_PAPER_STREAM)
                .map_err(|e| e.to_string())?;
        }
        return Ok(false);
    }
    if !paper.is_valid() {
        return Err("旧 PPT の印刷用紙または余白が不正です".into());
    }
    if existing.as_ref() == Some(&paper) {
        return Ok(true);
    }
    if existing.is_none() && file.exists(PRINT_PAPER_STREAM) {
        return Err("旧 PPT 内に同名のストリームがあるため、印刷用紙設定を保存できません".into());
    }
    let data = serde_json::to_vec(&paper).map_err(|e| e.to_string())?;
    if data.len() + PRINT_PAPER_SIGNATURE.len() > PRINT_PAPER_MAX_BYTES {
        return Err("旧 PPT の印刷用紙設定が大きすぎます".into());
    }
    file.create_stream(PRINT_PAPER_STREAM)
        .and_then(|mut stream| {
            stream.write_all(PRINT_PAPER_SIGNATURE)?;
            stream.write_all(&data)
        })
        .map_err(|e| e.to_string())?;
    Ok(true)
}

fn set_vertical_handout_order(
    file: &mut cfb::CompoundFile<Cursor<Vec<u8>>>,
    owned: bool,
    vertical: bool,
) -> Result<()> {
    if vertical == owned {
        return Ok(());
    }
    if vertical {
        if file.exists(HANDOUT_ORDER_STREAM) {
            return Err(
                "旧 PPT 内に同名のストリームがあるため、配布資料の順序を保存できません".into(),
            );
        }
        file.create_new_stream(HANDOUT_ORDER_STREAM)
            .and_then(|mut stream| stream.write_all(VERTICAL_HANDOUT_ORDER))
            .map_err(|e| e.to_string())
    } else {
        file.remove_stream(HANDOUT_ORDER_STREAM)
            .map_err(|e| e.to_string())
    }
}

fn font_indices(input: &[Slide]) -> Result<BTreeMap<&str, u16>> {
    let mut names: std::collections::BTreeSet<_> = input
        .iter()
        .flat_map(|slide| &slide.legacy_text_emphasis)
        .flat_map(|style| &style.typefaces)
        .flatten()
        .map(|(_, name)| name.as_str())
        .collect();
    if names.is_empty() {
        return Ok(BTreeMap::new());
    }
    names.remove("Arial");
    if names.len() > 128 {
        return Err("旧 PPT の書体数の上限を超えています。PPTX で保存してください".into());
    }
    if names.iter().any(|name| {
        name.is_empty() || name.chars().any(char::is_control) || name.encode_utf16().count() > 31
    }) {
        return Err("旧 PPT に保存できない書体名があります。PPTX で保存してください".into());
    }
    let mut fonts = BTreeMap::from([("Arial", 0)]);
    fonts.extend(
        names
            .into_iter()
            .enumerate()
            .map(|(index, name)| (name, (index + 1) as u16)),
    );
    Ok(fonts)
}

fn append_fonts(output: &mut Vec<u8>, fonts: &BTreeMap<&str, u16>) -> Result<()> {
    if fonts.is_empty() {
        return Ok(());
    }
    let mut entries: Vec<_> = fonts.iter().map(|(&name, &id)| (id, name)).collect();
    entries.sort_unstable();
    let mut collection = Vec::new();
    for (id, name) in entries {
        let mut font = [0; 68];
        for (target, unit) in font[..64].chunks_exact_mut(2).zip(name.encode_utf16()) {
            target.copy_from_slice(&unit.to_le_bytes());
        }
        font[64] = 1; // DEFAULT_CHARSET follows the selected typeface.
        append(&mut collection, FONT_ENTITY, id << 4, &font)?;
    }
    append(output, FONT_COLLECTION, 0xf, &collection)
}

fn new_streams(doc: &Document) -> Result<(Vec<u8>, Vec<u8>, Document)> {
    let ids: Vec<_> = (256..).take(slides(doc).len()).collect();
    new_streams_for_ids(doc, &ids)
}

fn new_streams_for_ids(doc: &Document, slide_ids: &[u32]) -> Result<(Vec<u8>, Vec<u8>, Document)> {
    use office_art::{
        Drawing, NOTES_SIZE, TextFrame, master_placeholders, notes_placeholders, title_box,
    };
    const MASTER_ID: u32 = 0x8000_0000;
    let input = slides(doc);
    let unsupported = "このプレゼンテーションには旧 ppt の新規保存に未対応の内容があります。PPTX で保存してください";
    if input.is_empty()
        || input.len() > (0xffe - 2) / 2
        || doc.legacy_ppt_shows.is_some()
        || input.len() != slide_ids.len()
        || slide_ids.iter().any(|id| !(256..=0x7fff_ffff).contains(id))
        || slide_ids.iter().copied().collect::<HashSet<_>>().len() != slide_ids.len()
    {
        return Err(unsupported.into());
    }
    let default_print = Document::new(Kind::Presentation).print;
    if doc.print != supported_print_settings(default_print, &doc.print) {
        return Err("旧 ppt で保存できない印刷設定が含まれます。PPTX で保存してください".into());
    }
    let size = doc.slide_size.validate()?;
    let units = [size.width, size.height].map(|emu| (emu * 2 + 1587) / 3175);
    let saved_size = SlideSize {
        width: master_units_to_emu(units[0]),
        height: master_units_to_emu(units[1]),
    };
    let [width, height] = units.map(|value| value as i16);
    let bounds = |title| {
        let [x, y, w, h] = crate::slides::legacy_default_text_anchor(units[0], units[1], title);
        [x, y, x + w, y + h].map(|value| value as i16)
    };
    let title_bounds = bounds(true);
    let body_bounds = bounds(false);
    let fonts = font_indices(input)?;
    let frame_edges = |anchor: [i32; 4]| -> Result<[i16; 4]> {
        let [x, y, w, h] = anchor.map(i64::from);
        let [left, top, right, bottom] = [x, y, x + w, y + h].map(i16::try_from);
        match (left, top, right, bottom) {
            (Ok(left), Ok(top), Ok(right), Ok(bottom)) if w > 0 && h > 0 => {
                Ok([left, top, right, bottom])
            }
            _ => Err("旧 ppt で保存できないテキスト枠の位置または寸法です".into()),
        }
    };
    let mut shapes = vec![master_placeholders(
        title_bounds,
        body_bounds,
        width,
        height,
    )?];
    let mut slide_frames = Vec::with_capacity(input.len());
    for slide in input {
        let line_offsets: Vec<_> = std::iter::once(0)
            .chain(slide.body.match_indices('\n').map(|(byte, _)| byte + 1))
            .collect();
        let lines = line_offsets.len();
        let title_anchor = slide.legacy_text_bounds.first().copied().flatten();
        let rotation = |index: usize| {
            slide
                .legacy_text_rotations
                .get(index)
                .copied()
                .unwrap_or(0)
        };
        let title_rotation = rotation(0);
        let insets = |index| {
            slide.legacy_text_insets.get(index).copied().unwrap_or_default()
        };
        let text_options = |index| {
            (
                slide
                    .legacy_text_alignment
                    .get(index)
                    .copied()
                    .unwrap_or_default(),
                slide
                    .legacy_text_no_wrap
                    .get(index)
                    .copied()
                    .unwrap_or_default(),
            )
        };
        let starts = match slide.legacy_body_box_starts.as_slice() {
            [] => &[0][..],
            starts
                if starts[0] == 0
                    && starts.last().is_some_and(|&last| last < lines)
                    && starts.windows(2).all(|pair| pair[0] < pair[1]) =>
            {
                starts
            }
            _ => return Err(unsupported.into()),
        };
        if slide.inherited_background.is_some()
            || slide.legacy_gradient.is_some()
            || !slide.legacy_shapes.is_empty()
            || slide.legacy_text_flow.iter().any(|&flow| flow > 2)
            || (!slide.legacy_body_line_flows.is_empty()
                && (slide.legacy_body_line_flows.len() != lines
                    || slide.legacy_body_line_flows.iter().any(|&flow| flow > 2)))
            || slide.legacy_text_bounds.len() > lines + 1
            || slide.legacy_text_rotations.len() > lines + 1
            || (title_rotation != 0 && title_anchor.is_none())
            || slide.legacy_text_insets.len() > lines + 1
            || slide.legacy_text_alignment.len() > lines + 1
            || slide.legacy_text_alignment.iter().any(|&value| value > 5)
            || slide.legacy_text_no_wrap.len() > lines + 1
            || !slide.legacy_text_font_scales.is_empty()
            || slide.source_part.is_some()
            || slide.legacy_ppt_id.is_some()
        {
            return Err(unsupported.into());
        }
        let title = title_anchor
            .map(frame_edges)
            .transpose()?
            .unwrap_or(title_bounds);
        let anchor_from_edges = |edges: [i16; 4]| {
            let [left, top, right, bottom] = edges.map(i32::from);
            Some([left, top, right - left, bottom - top])
        };
        let (alignment, no_wrap) = text_options(0);
        let mut slide_shapes = vec![title_box(
            TextFrame {
                bounds: title,
                rotation: title_rotation,
                flow: slide.legacy_text_flow[0],
                insets: insets(0),
                alignment,
                no_wrap,
            },
            slide,
            &fonts,
        )?];
        let mut rotations = vec![if slide.title.is_empty() {
            0
        } else {
            title_rotation
        }];
        let mut anchors = vec![if slide.title.is_empty() {
            None
        } else {
            anchor_from_edges(title)
        }];
        let line_anchor = |line| slide.legacy_text_bounds.get(line + 1).copied().flatten();
        let line_flow = |line| {
            slide
                .legacy_body_line_flows
                .get(line)
                .copied()
                .unwrap_or(slide.legacy_text_flow[1])
        };
        let mut body_flows = Vec::with_capacity(lines);
        let mut saved_insets = vec![if slide.title.is_empty() {
            [None; 4]
        } else {
            insets(0)
        }];
        let mut saved_options = vec![if slide.title.is_empty() {
            (0, false)
        } else {
            (alignment, no_wrap)
        }];
        for (index, &start) in starts.iter().enumerate() {
            let end = starts.get(index + 1).copied().unwrap_or(lines);
            let anchor = line_anchor(start);
            let angle = rotation(start + 1);
            let flow = line_flow(start);
            let margins = insets(start + 1);
            let (alignment, no_wrap) = text_options(start + 1);
            let text_end = line_offsets
                .get(end)
                .map_or(slide.body.len(), |offset| offset - 1);
            let text = line_offsets[start]..text_end;
            if (start..end).any(|line| {
                line_anchor(line) != anchor
                    || rotation(line + 1) != angle
                    || line_flow(line) != flow
                    || insets(line + 1) != margins
                    || text_options(line + 1) != (alignment, no_wrap)
            })
                || (angle != 0 && anchor.is_none())
                || (starts.len() > 1 && (anchor.is_none() || text.is_empty()))
            {
                return Err(unsupported.into());
            }
            let body = anchor
                .map(frame_edges)
                .transpose()?
                .unwrap_or(body_bounds);
            slide_shapes.push(office_art::body_box(
                TextFrame {
                    bounds: body,
                    rotation: angle,
                    flow,
                    insets: margins,
                    alignment,
                    no_wrap,
                },
                slide,
                &fonts,
                start..end,
                text,
            )?);
            anchors.extend(std::iter::repeat_n(anchor_from_edges(body), end - start));
            rotations.extend(std::iter::repeat_n(angle, end - start));
            body_flows.extend(std::iter::repeat_n(flow, end - start));
            saved_insets.extend(std::iter::repeat_n(margins, end - start));
            saved_options.extend(std::iter::repeat_n((alignment, no_wrap), end - start));
        }
        if slide.body.is_empty() {
            anchors.truncate(1);
            rotations.truncate(1);
            body_flows.clear();
            saved_insets.truncate(1);
            saved_options.truncate(1);
        }
        if anchors.iter().all(Option::is_none) {
            anchors.clear();
        }
        if rotations.iter().all(|&angle| angle == 0) {
            rotations.clear();
        }
        if saved_insets.iter().flatten().all(Option::is_none) {
            saved_insets.clear();
        }
        shapes.push(slide_shapes);
        let expected_starts = if slide.body.is_empty() { &[][..] } else { starts };
        slide_frames.push((
            anchors,
            expected_starts,
            rotations,
            body_flows,
            saved_insets,
            saved_options,
        ));
    }
    let notes_start = shapes.len();
    shapes.push(notes_placeholders(true, "")?);
    for slide in input {
        shapes.push(notes_placeholders(false, &slide.notes)?);
    }
    let notes_master_persist = notes_start as u32 + 2;
    let drawings: Vec<_> = shapes
        .iter()
        .enumerate()
        .map(|(index, shapes)| Drawing {
            id: index as u16 + 1,
            bounds: if index < notes_start {
                [0, 0, i32::from(width), i32::from(height)]
            } else {
                [0, 0, i32::from(NOTES_SIZE[0]), i32::from(NOTES_SIZE[1])]
            },
            background: index
                .checked_sub(1)
                .and_then(|i| input.get(i))
                .and_then(|slide| slide.background)
                .unwrap_or([255; 3]),
            shapes,
        })
        .collect();
    let mut document = Vec::new();
    let mut atom = document_atom(None, units)?;
    atom[24..28].copy_from_slice(&notes_master_persist.to_le_bytes());
    atom[DOCUMENT_RIGHT_TO_LEFT] = u8::from(doc.slide_right_to_left);
    if let Some(number) = doc.slide_first_number {
        set_first_slide_number(&mut atom, number)?;
    }
    append(&mut document, DOCUMENT_ATOM, 1, &atom)?;
    let mut text_defaults = Vec::new();
    append_fonts(&mut text_defaults, &fonts)?;
    append(&mut text_defaults, 0x0fa9, 0, &0u32.to_le_bytes())?;
    // Tx_TYPE_OTHER with no paragraph-level overrides.
    append(&mut text_defaults, 0x0fa3, 4 << 4, &0u16.to_le_bytes())?;
    append(&mut document, DOCUMENT_TEXT_INFO, 0xf, &text_defaults)?;
    office_art::append_group(&mut document, &drawings)?;
    let mut masters = Vec::new();
    append_slide_reference(&mut masters, 2, MASTER_ID, 0, false)?;
    append(&mut document, SLIDE_LIST, 0x1f, &masters)?;
    let mut list = Vec::new();
    for (index, &id) in slide_ids.iter().enumerate() {
        append_slide_reference(&mut list, index as u32 + 3, id, 0, true)?;
    }
    append(&mut document, SLIDE_LIST, 0xf, &list)?;
    let mut notes_list = Vec::new();
    for (index, &id) in slide_ids.iter().enumerate() {
        append_slide_reference(
            &mut notes_list,
            notes_master_persist + 1 + index as u32,
            id,
            0,
            false,
        )?;
    }
    append(&mut document, SLIDE_LIST, 0x2f, &notes_list)?;
    if doc.print != PrintSettings::default() {
        append_print_options(&mut document, [0, 2, 0, 0, 0], &doc.print)?;
    }
    append(&mut document, END_DOCUMENT, 0, &[])?;

    let mut bytes = Vec::new();
    let mut user = Vec::new();
    let mut entries = BTreeMap::from([(1, 0)]);
    append(&mut bytes, DOCUMENT, 0xf, &document)?;
    let scheme = [
        [255, 255, 255, 0],
        [0, 0, 0, 0],
        [128, 128, 128, 0],
        [0, 0, 0, 0],
        [255, 255, 255, 0],
        [0, 102, 204, 0],
        [0, 128, 0, 0],
        [128, 0, 128, 0],
    ]
    .concat();
    for (index, drawing) in drawings.iter().enumerate() {
        let mut records = Vec::new();
        entries.insert(index as u32 + 2, bytes.len() as u32);
        if index >= notes_start {
            let owner = if index == notes_start {
                0
            } else {
                slide_ids[index - notes_start - 1]
            };
            let mut atom = [0; 8];
            atom[..4].copy_from_slice(&owner.to_le_bytes());
            append(&mut records, NOTES_ATOM, 1, &atom)?;
            drawing.append(&mut records)?;
            append(&mut records, 0x07f0, 0x10, &scheme)?;
            append(&mut bytes, NOTES, 0xf, &records)?;
            continue;
        }
        let mut atom = [0; 24];
        if index == 0 {
            atom[0] = 1; // SL_TitleBody
            atom[4..9].copy_from_slice(&[1, 2, 7, 9, 8]);
        } else {
            atom[0] = 0x10; // SL_Blank, with independent text boxes.
            atom[12..16].copy_from_slice(&MASTER_ID.to_le_bytes());
            atom[16..20].copy_from_slice(&slide_ids[index - 1].to_le_bytes());
            atom[20] = if input[index - 1].background.is_none() {
                6
            } else {
                2
            };
        }
        append(&mut records, SLIDE_ATOM, 2, &atom)?;
        if index != 0 && input[index - 1].hidden {
            records = rewrite_visibility(&records, true)?;
        }
        drawing.append(&mut records)?;
        // Even slides using the master's scheme must carry a scheme atom.
        append(&mut records, 0x07f0, 0x10, &scheme)?;
        append(
            &mut bytes,
            if index == 0 { MAIN_MASTER } else { SLIDE },
            0xf,
            &records,
        )?;
    }
    let mut edit = [0; 28];
    edit[..4].copy_from_slice(&slide_ids[0].to_le_bytes());
    edit[7] = 3;
    edit[16..20].copy_from_slice(&1u32.to_le_bytes());
    edit[20..24].copy_from_slice(&(drawings.len() as u32 + 2).to_le_bytes());
    edit[24..26].copy_from_slice(&1u16.to_le_bytes());
    append_edit(&mut bytes, &mut user, &entries, edit)?;
    let reopened = parse(&bytes, &user)?.document;
    if reopened.slide_size != saved_size
        || reopened.slide_right_to_left != doc.slide_right_to_left
        || reopened.slide_first_number != Some(doc.slide_first_number.unwrap_or(1))
        || reopened.print != doc.print
        || slides(&reopened).len() != input.len()
        || slides(&reopened)
            .iter()
            .zip(input.iter().zip(slide_ids).zip(slide_frames))
            .any(|(saved, ((original, &id), (anchors, starts, rotations, body_flows, insets, options)))| {
                let title_flow = if original.title.is_empty() {
                    0
                } else {
                    original.legacy_text_flow[0]
                };
                let body_flow = body_flows
                    .first()
                    .copied()
                    .filter(|first| body_flows.iter().all(|flow| flow == first))
                    .unwrap_or(0);
                let (mut alignment, mut no_wrap): (Vec<_>, Vec<_>) = options.into_iter().unzip();
                if alignment.iter().all(|&value| value == 0) {
                    alignment.clear();
                }
                if !no_wrap.contains(&true) {
                    no_wrap.clear();
                }
                saved.legacy_ppt_id != Some(id)
                    || saved.title != original.title
                    || saved.body != original.body
                    || saved.notes != original.notes
                    || saved.legacy_outline_levels != original.legacy_outline_levels
                    || saved.legacy_outline_bullets != original.legacy_outline_bullets
                    || saved.legacy_text_underlines != original.legacy_text_underlines
                    || saved.legacy_text_emphasis != original.legacy_text_emphasis
                    || saved.background != original.background
                    || saved.hidden != original.hidden
                    || saved.legacy_text_bounds != anchors
                    || saved.legacy_body_box_starts != starts
                    || saved.legacy_text_rotations != rotations
                    || saved.legacy_text_flow != [title_flow, body_flow]
                    || saved.legacy_body_line_flows != body_flows
                    || saved.legacy_text_insets != insets
                    || saved.legacy_text_alignment != alignment
                    || saved.legacy_text_no_wrap != no_wrap
            })
    {
        return Err("新規 ppt の保存内容を検証できませんでした".into());
    }
    Ok((bytes, user, reopened))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_ppt_keeps_custom_text_frames_when_adding_slides() {
        let mut document = Document::new(Kind::Presentation);
        let Content::Slides(slides) = &mut document.content else {
            unreachable!()
        };
        slides[0].title = "見出し".into();
        slides[0].body = "第一段落\n第二段落 🦀\n第三段落".into();
        let title = Some([-64, 480, 2600, 500]);
        let first_body = Some([430, 1500, 3600, 700]);
        let second_body = Some([650, 2350, 3700, 1000]);
        let bounds = [title, first_body, second_body, second_body];
        let rotations = [18 << 16, 0, 90 << 16, 90 << 16];
        let first_insets = [None, Some(36_000), Some(72_000), Some(108_000)];
        let second_insets = [Some(144_000), None, Some(0), None];
        let margins = [
            [Some(0), None, None, None],
            first_insets,
            second_insets,
            second_insets,
        ];
        let underline_start = slides[0].body.find('🦀').unwrap();
        let underline = underline_start..underline_start + '🦀'.len_utf8();
        slides[0].legacy_text_underlines[1] = vec![underline.clone()];
        slides[0].legacy_outline_levels = vec![0, 1, 2];
        slides[0].legacy_outline_bullets = vec![None, Some('◆'), None];
        slides[0].legacy_body_box_starts = vec![0, 1];
        slides[0].legacy_text_flow = [1, 0];
        slides[0].legacy_body_line_flows = vec![2, 1, 1];
        slides[0].legacy_text_bounds = bounds.to_vec();
        slides[0].legacy_text_rotations = rotations.to_vec();
        slides[0].legacy_text_insets = margins.to_vec();
        slides[0].legacy_text_alignment = vec![4, 0, 2, 2];
        slides[0].legacy_text_no_wrap = vec![true, false, true, true];
        slides[0].legacy_text_emphasis[0].baseline_shifts = vec![(0.."見".len(), 400)];
        slides[0].legacy_text_emphasis[1].baseline_shifts = vec![
            (0.."第一".len(), 31_700),
            ("第一".len().."第一段".len(), 32_400),
            (underline.clone(), -24_500),
        ];
        let text_frames = |doc: &Document| {
            crate::formats::pptx::slide_text(doc, &self::slides(doc)[0], &mut Default::default())
                .boxes
                .into_iter()
                .map(|frame| {
                    (
                        frame.bounds,
                        frame.rotation,
                        frame.wrap,
                        frame.vertical_anchor,
                        frame.center_text_block,
                    )
                })
                .collect::<Vec<_>>()
        };
        let preview = text_frames(&document);
        assert_eq!(preview.len(), 3);
        let path =
            std::env::temp_dir().join(format!("wxele-ppt-frames-{}.ppt", std::process::id()));
        let modern = path.with_extension("pptx");
        let result = (|| -> Result<()> {
            crate::formats::save(&mut document, &modern)?;
            let mut converted = crate::formats::open(&modern)?;
            let part = self::slides(&converted)[0].source_part.clone().unwrap();
            let package = std::sync::Arc::make_mut(converted.package.as_mut().unwrap());
            let mut root = package.get(&part)?;
            let mut shapes = root
                .child_mut("cSld").unwrap()
                .child_mut("spTree").unwrap()
                .elements_mut()
                .filter(|node| node.local() == "sp");
            let title_shape = shapes.next().unwrap();
            let title_properties = title_shape
                .child_mut("txBody")
                .unwrap()
                .child_mut("bodyPr")
                .unwrap();
            title_properties.set("anchorCtr", "true");
            title_properties.push(crate::formats::xml::Element::new("a:noAutofit"));
            let body_shape = shapes.next().unwrap();
            let body_properties = body_shape
                .child_mut("txBody")
                .unwrap()
                .child_mut("bodyPr")
                .unwrap();
            body_properties.set("anchor", "t");
            body_properties.set("anchorCtr", "false");
            body_properties.set("wrap", "square");
            body_properties.push(
                crate::formats::xml::Element::new("a:normAutofit").with("fontScale", "75000"),
            );
            let transform = body_shape.child_mut("spPr").unwrap().child_mut("xfrm").unwrap();
            transform.child_mut("off").unwrap().set("x", "682865");
            transform.child_mut("ext").unwrap().set("cx", "5715240");
            let second_body_shape = shapes.next().unwrap();
            second_body_shape
                .child_mut("txBody")
                .unwrap()
                .child_mut("bodyPr")
                .unwrap()
                .push(crate::formats::xml::Element::new("a:normAutofit"));
            drop(shapes);
            package.put(&part, &root);
            package.write(&modern)?;
            let mut converted = crate::formats::open(&modern)?;
            crate::formats::save(&mut converted, &path)?;
            let mut reopened = crate::formats::open(&path)?;
            let Content::Slides(slides) = &mut reopened.content else {
                unreachable!()
            };
            assert_eq!(slides[0].legacy_text_bounds, bounds);
            let mut added = slides[0].clone();
            added.legacy_ppt_id = None;
            slides.push(added);
            crate::formats::save(&mut reopened, &path)?;
            let reopened = crate::formats::open(&path)?;
            assert_eq!(text_frames(&reopened), preview);
            assert_eq!(self::slides(&reopened).len(), 2);
            for slide in self::slides(&reopened) {
                assert_eq!(slide.legacy_text_bounds, bounds);
                assert_eq!(slide.legacy_text_rotations, rotations);
                assert_eq!(slide.legacy_text_insets, margins);
                assert_eq!(slide.legacy_text_alignment, [4, 0, 2, 2]);
                assert_eq!(slide.legacy_text_no_wrap, [true, false, true, true]);
                assert_eq!(slide.legacy_text_flow, [1, 0]);
                assert_eq!(slide.legacy_body_line_flows, [2, 1, 1]);
                assert_eq!(slide.legacy_body_box_starts, [0, 1]);
                assert_eq!(slide.legacy_text_underlines[1], [underline.clone()]);
                assert_eq!(slide.legacy_outline_levels, [0, 1, 2]);
                assert_eq!(slide.legacy_outline_bullets, [None, Some('◆'), None]);
                assert!(slide.legacy_text_emphasis[0].baseline_shifts.is_empty());
                assert!(slide.legacy_text_emphasis[0].font_sizes.is_empty());
                assert_eq!(
                    slide.legacy_text_emphasis[1].baseline_shifts,
                    [(0.."第一段".len(), 32_000), (underline.clone(), -25_000)]
                );
                assert_eq!(
                    slide.legacy_text_emphasis[1].font_sizes,
                    [(0.."第一段落".len(), 1500)]
                );
            }
            Ok(())
        })();
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(modern);
        result.unwrap();
    }

    #[test]
    fn rebuilding_refuses_a_modified_unmodeled_color_scheme() {
        let doc = Document::new(Kind::Presentation);
        let (mut bytes, user, _) = new_streams(&doc).unwrap();
        let original = parse(&bytes, &user).unwrap();
        let offset = original.slide_objects[0].1;
        let slide = Record::at(&bytes, offset, SLIDE).unwrap();
        // The final atom is the slide's color scheme. Change the last accent,
        // which is outside the editable model but must not be overwritten.
        let accent = offset + 8 + slide.data.len() - 4;
        bytes[accent] ^= 1;
        let original = parse(&bytes, &user).unwrap().document;
        assert!(original.legacy_ppt_generated);
        let mut requested = original.clone();
        let Content::Slides(items) = &mut requested.content else { panic!() };
        let mut added = items[0].clone();
        added.legacy_ppt_id = None;
        items.push(added);
        assert!(rebuild_generated_presentation(&bytes, &user, &original, &requested)
            .unwrap()
            .is_none());
    }

    #[test]
    fn generated_ppt_rewrites_frames_and_emphasis_without_losing_notes() {
        let mut doc = Document::new(Kind::Presentation);
        let Content::Slides(items) = &mut doc.content else { panic!() };
        items[0].title = "月報 👩‍💻".into();
        items[0].body = "中文 한국어 Tiếng Việt".into();
        items[0].notes = "発表者メモ".into();
        let path = std::env::temp_dir().join(format!("wxele-ppt-reframe-{}.ppt", std::process::id()));
        let result = (|| -> Result<()> {
            crate::formats::save(&mut doc, &path)?;
            let Content::Slides(items) = &mut doc.content else { panic!() };
            let first = &mut items[0];
            first.legacy_text_bounds[0] = Some([345, 240, 3800, 650]);
            first.legacy_text_emphasis[0].regular.push(0.."月報".len());
            first.legacy_text_emphasis[1].bold.push(0.."中文".len());
            let expected = first.clone();
            crate::formats::validate_presentation_update(&doc)?;
            crate::formats::save(&mut doc, &path)?;
            let reopened = crate::formats::open(&path)?;
            assert_eq!(slides(&reopened), &[expected]);
            let saved = std::fs::read(&path).unwrap();
            let Content::Slides(items) = &mut doc.content else { panic!() };
            items[0].legacy_text_bounds[0] = Some([0, 0, 100_000, 100]);
            assert!(crate::formats::save(&mut doc, &path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), saved);
            Ok(())
        })();
        let _ = std::fs::remove_file(path);
        result.unwrap();
    }

    #[test]
    fn generated_ppt_saves_added_slides_after_an_earlier_text_edit() {
        use crate::model::Kind;
        let mut document = Document::new(Kind::Presentation);
        let Content::Slides(slides) = &mut document.content else {
            unreachable!()
        };
        slides[0].notes = "元の発表者ノート 🦀".into();
        let mut added = slides[0].clone();
        added.title = "追加したスライド".into();
        added.notes = "追加したノート 👩‍💻".into();
        let path =
            std::env::temp_dir().join(format!("wxele-ppt-append-{}.ppt", std::process::id()));
        let result = (|| -> Result<()> {
            crate::formats::save(&mut document, &path)?;
            let Content::Slides(slides) = &mut document.content else {
                unreachable!()
            };
            slides[0].title.push_str(" 追記");
            crate::formats::save(&mut document, &path)?;
            let first = self::slides(&document)[0].clone();
            let Content::Slides(slides) = &mut document.content else {
                unreachable!()
            };
            slides.push(added);
            crate::formats::validate_presentation_update(&document)?;
            crate::formats::save(&mut document, &path)?;
            let reopened = crate::formats::open(&path)?;
            let slides = self::slides(&reopened);
            assert_eq!(slides.len(), 2);
            assert_eq!(slides[0], first);
            assert_eq!(slides[1].legacy_ppt_id, Some(257));
            assert_eq!(slides[1].notes, "追加したノート 👩‍💻");
            let Content::Slides(slides) = &mut document.content else {
                unreachable!()
            };
            let blank = self::slides(&Document::new(Kind::Presentation))[0].clone();
            let mut inserted = blank.clone();
            inserted.title = "先頭へ挿入したスライド".into();
            inserted.notes = "挿入したノート".into();
            slides.insert(0, inserted);
            slides.swap(1, 2);
            crate::formats::validate_presentation_update(&document)?;
            crate::formats::save(&mut document, &path)?;
            let mut reopened = crate::formats::open(&path)?;
            let Content::Slides(slides) = &mut reopened.content else {
                unreachable!()
            };
            assert_eq!(slides[0].legacy_ppt_id, Some(258));
            assert_eq!(slides[0].notes, "挿入したノート");
            assert_eq!(slides[1].legacy_ppt_id, Some(257));
            assert_eq!(slides[1].notes, "追加したノート 👩‍💻");
            assert_eq!(slides[2], first);
            slides.insert(1, blank);
            crate::formats::save(&mut reopened, &path)?;
            let reopened = crate::formats::open(&path)?;
            assert_eq!(
                self::slides(&reopened)
                    .iter()
                    .map(|slide| slide.legacy_ppt_id.unwrap())
                    .collect::<Vec<_>>(),
                [258, 259, 257, 256]
            );
            Ok(())
        })();
        let _ = std::fs::remove_file(path);
        result.unwrap();
    }

    #[test]
    fn plain_pptx_can_be_saved_as_ppt_without_overwriting_source() {
        use crate::layout::{Draw, PrintScope, print_pages_for};
        use crate::model::Kind;
        let mut document = Document::new(Kind::Presentation);
        document.slide_first_number = Some(9);
        let Content::Slides(slides) = &mut document.content else {
            unreachable!()
        };
        slides[0].title = "日本語 中文 한국어 Tiếng Việt 👩‍💻".into();
        slides[0].body = "本文\n次の段落".into();
        slides[0].notes = "発表者ノート 🦀".into();
        let source =
            std::env::temp_dir().join(format!("wxele-convert-ppt-{}.pptx", std::process::id()));
        let destination = source.with_extension("ppt");
        let result = (|| -> Result<()> {
            crate::formats::save(&mut document, &source)?;
            let original = std::fs::read(&source).map_err(|error| error.to_string())?;
            let mut reopened = crate::formats::open(&source)?;
            assert_eq!(reopened.slide_first_number, Some(9));
            let mut unsupported = reopened.clone();
            std::sync::Arc::make_mut(unsupported.package.as_mut().unwrap())
                .parts
                .insert("ppt/retained-extra.xml".into(), b"<unmodeled/>".to_vec());
            std::fs::write(&destination, b"original destination")
                .map_err(|error| error.to_string())?;
            assert!(crate::formats::save(&mut unsupported, &destination).is_err());
            assert_eq!(
                std::fs::read(&destination).unwrap(),
                b"original destination"
            );
            let Content::Slides(slides) = &mut reopened.content else {
                unreachable!()
            };
            slides[0].title.push_str(" 追記");
            let expected = slides[0].clone();
            crate::formats::save(&mut reopened, &destination)?;
            assert!(reopened.package.is_none());
            let mut legacy = crate::formats::open(&destination)?;
            assert_eq!(legacy.slide_first_number, Some(9));
            let saved = &super::slides(&legacy)[0];
            assert_eq!(
                (&saved.title, &saved.body, &saved.notes),
                (&expected.title, &expected.body, &expected.notes)
            );
            legacy.slide_first_number = Some(0);
            crate::formats::save(&mut legacy, &destination)?;
            let mut legacy = crate::formats::open(&destination)?;
            assert_eq!(legacy.slide_first_number, Some(0));
            legacy.print.slide_handout = crate::slides::Handout::Outline;
            let pages = print_pages_for(&legacy, &mut Default::default(), PrintScope::Workbook)?;
            let heading = format!("0. {}", expected.title);
            assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
                matches!(draw, Draw::OutlineHeading { title, .. } if title == &heading)
            }));
            let package = crate::formats::pptx::write(&legacy)?;
            assert_eq!(crate::formats::pptx::read(package)?.slide_first_number, Some(0));
            assert_eq!(std::fs::read(&source).unwrap(), original);
            Ok(())
        })();
        let _ = std::fs::remove_file(source);
        let _ = std::fs::remove_file(destination);
        result.unwrap();
    }

    #[test]
    fn new_ppt_saves_reopens_and_updates_unicode_slides() {
        use crate::model::Kind;
        let mut doc = Document::new(Kind::Presentation);
        let Content::Slides(slides) = &mut doc.content else {
            unreachable!()
        };
        slides[0].title = "日本語 中文 한국어 Tiếng Việt 👩‍💻".into();
        slides[0].body = "第一段\n第二段 🦀".into();
        let mut second = slides[0].clone();
        slides[0].notes = "発表者ノート\n中文 한국어 Tiếng Việt 👩‍💻".into();
        second.title = "第2枚".into();
        second.hidden = true;
        second.background = Some([240, 230, 210]);
        slides.push(second);
        doc.print.slide_handout = Handout::SpeakerNotes;
        doc.print.slide_print_hidden = true;
        doc.slide_size = SlideSize::from_mm("253.4", "143.6").unwrap();
        let requested_size = doc.slide_size;
        let path = std::env::temp_dir().join(format!("wxele-new-ppt-{}.ppt", std::process::id()));
        let pdf_path = path.with_extension("pdf");
        let result = (|| -> Result<()> {
            let mut engine = crate::layout::TextEngine::default();
            let before = crate::layout::pages(&doc, &mut engine)?;
            crate::formats::save(&mut doc, &path)?;
            let (_, mut compound) = open_source(&doc)?;
            let stream = read_stream(&mut compound, DOCUMENT_STREAM)?;
            let user = read_stream(&mut compound, USER_STREAM)?;
            let presentation = parse(&stream, &user)?;
            let document = Record::at(&stream, presentation.document_object.1, DOCUMENT)?;
            let mut records = document.data;
            assert_eq!(Record::take(&mut records)?.kind, DOCUMENT_ATOM);
            let defaults = Record::take(&mut records)?;
            assert_eq!(defaults.kind, DOCUMENT_TEXT_INFO);
            let mut defaults = defaults.data;
            assert_eq!(Record::take(&mut defaults)?.kind, 0x0fa9);
            assert_eq!(Record::take(&mut defaults)?.kind, 0x0fa3);
            assert!(defaults.is_empty());
            for (_, offset) in presentation.slide_objects {
                let mut children = Record::at(&stream, offset, SLIDE)?.data;
                let mut scheme = None;
                while !children.is_empty() {
                    let record = Record::take(&mut children)?;
                    if record.kind == 0x07f0 {
                        assert!(scheme.replace(record).is_none());
                    }
                }
                let scheme = scheme.expect("slide color scheme");
                assert_eq!(scheme.options, 0x10);
                assert_eq!(scheme.data.len(), 32);
            }
            let mut reopened = crate::formats::open(&path)?;
            assert_eq!(super::slides(&reopened), super::slides(&doc));
            assert_eq!(reopened.slide_size, doc.slide_size);
            assert!(reopened.slide_size.width.abs_diff(requested_size.width) <= 794);
            assert!(reopened.slide_size.height.abs_diff(requested_size.height) <= 794);
            let after = crate::layout::pages(&reopened, &mut engine)?;
            let [width, height] = reopened.slide_size.points()?;
            assert_eq!([after[0].width, after[0].height], [width, height]);
            let position = |page: &crate::layout::Page, character| {
                page.draws
                    .iter()
                    .find_map(|draw| match draw {
                        crate::layout::Draw::Glyph(glyph) if glyph.unicode == character => {
                            Some([glyph.x, glyph.y])
                        }
                        _ => None,
                    })
                    .unwrap()
            };
            for character in ["日", "第"] {
                let old = position(&before[0], character);
                let new = position(&after[0], character);
                assert!(
                    old.into_iter()
                        .zip(new)
                        .all(|(a, b)| (a - b).abs() <= 0.125),
                    "{character}: {old:?} → {new:?}"
                );
            }
            let Content::Slides(slides) = &mut reopened.content else {
                unreachable!()
            };
            assert_eq!(slides[0].legacy_ppt_id, Some(256));
            assert_eq!(slides[1].legacy_ppt_id, Some(257));
            assert_eq!(slides[0].notes, "発表者ノート\n中文 한국어 Tiếng Việt 👩‍💻");
            slides[0].title.push_str(" 追記");
            slides[1].notes = "空欄から追記 🦀".into();
            crate::formats::save(&mut reopened, &path)?;
            let saved = crate::formats::open(&path)?;
            assert_eq!(super::slides(&saved), super::slides(&reopened));
            assert_eq!(saved.print.slide_handout, Handout::SpeakerNotes);
            let pages = crate::layout::print_pages_for(
                &saved,
                &mut engine,
                crate::layout::PrintScope::Workbook,
            )?;
            assert_eq!(pages.len(), 2);
            // These characters occur only in the notes, never on the slides.
            for (page, character) in pages.iter().zip(['表', '欄']) {
                assert!(page.draws.iter().any(|draw| matches!(
                    draw,
                    crate::layout::Draw::Glyph(glyph)
                        if glyph.unicode.contains(character)
                )));
            }
            crate::pdf::export(&pages, &mut engine, &pdf_path)?;
            let pdf = std::fs::read(&pdf_path).map_err(|error| error.to_string())?;
            assert!(pdf.starts_with(b"%PDF-"));
            Ok(())
        })();
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&pdf_path);
        result.unwrap();
    }

    #[test]
    fn keeps_bookmark_identifier_and_shifts_range_after_a_text_edit() {
        let original = Replacement::new("前\n日本🦀").unwrap();
        let replacement = Replacement::new("改訂した前\n日本🦀").unwrap();
        let mut records = Vec::new();
        append(&mut records, TEXT_CHARS, 0, &original.bytes).unwrap();
        let bookmark: Vec<_> = [2u32, 6, 42]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        append(&mut records, 0x0fa7, 0, &bookmark).unwrap();

        let mut rewritten = Vec::new();
        rewrite_body(&records, &replacement.bytes, &mut rewritten).unwrap();
        let mut tail = rewritten.as_slice();
        assert_eq!(Record::take(&mut tail).unwrap().data, replacement.bytes);
        let anchor = Record::take(&mut tail).unwrap();
        assert_eq!(anchor.kind, 0x0fa7);
        assert_eq!(u32at(anchor.data, 0).unwrap(), 6);
        assert_eq!(u32at(anchor.data, 4).unwrap(), 10);
        assert_eq!(u32at(anchor.data, 8).unwrap(), 42);
    }

    #[test]
    fn keeps_link_on_unchanged_paragraph_between_length_changing_edits() {
        let replacement = Replacement::new("前の段落\n日本🦀\n後の段落").unwrap();
        let original = Replacement::new("a\n日本🦀\nb").unwrap();
        let mut records = Vec::new();
        append(&mut records, TEXT_CHARS, 0, &original.bytes).unwrap();
        for (kind, options, data) in [
            (0x0ff2, 0xf, vec![]),
            (
                0x0fdf,
                0,
                [2u32, 6].into_iter().flat_map(u32::to_le_bytes).collect(),
            ),
        ] {
            append(&mut records, kind, options, &data).unwrap();
        }

        let mut rewritten = Vec::new();
        rewrite_body(&records, &replacement.bytes, &mut rewritten).unwrap();
        let mut tail = rewritten.as_slice();
        assert_eq!(Record::take(&mut tail).unwrap().data, replacement.bytes);
        assert_eq!(Record::take(&mut tail).unwrap().kind, 0x0ff2);
        let anchor = Record::take(&mut tail).unwrap();
        assert_eq!(anchor.kind, 0x0fdf);
        assert_eq!(u32at(anchor.data, 0).unwrap(), 5);
        assert_eq!(u32at(anchor.data, 4).unwrap(), 9);
    }

    #[test]
    fn empty_slide_body_uses_the_unique_body_placeholder() {
        let doc = Document::new(crate::model::Kind::Presentation);
        let mut old = slides(&doc)[0].clone();
        old.title.clear();
        old.set_body(String::new());
        let mut new = old.clone();
        new.set_body("本文 🦀".into());

        let parse_text = |mut records: &[u8]| -> Result<TextBodies> {
            let mut text = TextBodies::default();
            while !records.is_empty() {
                text.add(Record::take(&mut records)?)?;
            }
            Ok(text)
        };
        let make_empty_fields = |kinds: [u32; 4]| -> Result<Vec<u8>> {
            let mut records = Vec::new();
            for kind in kinds {
                append(&mut records, TEXT_HEADER, 0, &kind.to_le_bytes())?;
            }
            Ok(records)
        };

        let empty = make_empty_fields([0, 4, 5, 4]).unwrap();
        let mut changes = TextChanges::for_slide(&parse_text(&empty).unwrap(), &old, &new).unwrap();
        let rewritten = rewrite_text(&empty, &mut changes).unwrap();
        changes.validate().unwrap();
        assert_eq!(
            parse_text(&rewritten).unwrap().bodies,
            [
                (0, String::new()),
                (4, String::new()),
                (5, new.body.clone()),
                (4, String::new())
            ],
        );

        for kinds in [[0, 1, 7, 4], [0, 4, 4, 4]] {
            let empty = make_empty_fields(kinds).unwrap();
            assert!(TextChanges::for_slide(&parse_text(&empty).unwrap(), &old, &new).is_err());
        }
    }

    #[test]
    fn existing_styled_empty_title_survives_becoming_visible_and_empty_again() {
        fn style_title(mut input: &[u8]) -> Result<Vec<u8>> {
            let mut output = Vec::new();
            while !input.is_empty() {
                let record = Record::take(&mut input)?;
                if record.kind == 0xf004 {
                    let mut children = record.data;
                    let mut title = false;
                    while !children.is_empty() {
                        let child = Record::take(&mut children)?;
                        if child.kind == CLIENT_TEXTBOX {
                            let header = Record::at(child.data, 0, TEXT_HEADER)?;
                            title = u32at(header.data, 0)? == 0;
                        }
                    }
                    if title {
                        let mut props = record.data.to_vec();
                        let options: Vec<u8> = [(4u16, 18u32 << 16), (0x87, 2), (0x88, 2)]
                            .into_iter()
                            .flat_map(|(id, value)| {
                                id.to_le_bytes().into_iter().chain(value.to_le_bytes())
                            })
                            .collect();
                        append(&mut props, 0xf121, 0x33, &options)?;
                        append(&mut output, record.kind, record.options, &props)?;
                        continue;
                    }
                }
                if record.container() {
                    append(
                        &mut output,
                        record.kind,
                        record.options,
                        &style_title(record.data)?,
                    )?;
                } else {
                    append(&mut output, record.kind, record.options, record.data)?;
                }
            }
            Ok(output)
        }

        let mut doc = Document::new(crate::model::Kind::Presentation);
        let Content::Slides(slides) = &mut doc.content else {
            unreachable!()
        };
        slides[0].title.clear();
        slides[0].set_body("既存の本文".into());
        let (mut bytes, mut user, _) = new_streams(&doc).unwrap();
        let source = parse(&bytes, &user).unwrap();
        let mut entries = BTreeMap::new();
        append_object(
            &mut bytes,
            &mut entries,
            source.slide_objects[0],
            SLIDE,
            style_title,
        )
        .unwrap();
        let previous = u32at(&user, 16).unwrap() as usize;
        let edit = Record::at(&bytes, previous, USER_EDIT)
            .unwrap()
            .data
            .try_into()
            .unwrap();
        append_edit(&mut bytes, &mut user, &entries, edit).unwrap();

        for title in ["題名 🦀", ""] {
            let source = parse(&bytes, &user).unwrap();
            let mut requested = source.document.clone();
            let Content::Slides(new_slides) = &mut requested.content else {
                unreachable!()
            };
            new_slides[0].title = title.into();
            let (changed, saved) =
                update_streams(&mut bytes, &mut user, source, &requested).unwrap();
            assert!(changed);
            let slide = &super::slides(&saved)[0];
            assert_eq!(slide.title, title);
            assert_eq!(slide.body, "既存の本文");
            if !title.is_empty() {
                assert_eq!(slide.legacy_text_rotations[0], 18 << 16);
                assert_eq!(slide.legacy_text_alignment[0], 2);
                assert_eq!(slide.legacy_text_flow[0], 2);
            }
        }
    }

    #[test]
    fn new_ppt_keeps_empty_text_boxes_editable() {
        use crate::model::Kind;
        let mut doc = Document::new(Kind::Presentation);
        let path = std::env::temp_dir().join(format!("wxele-empty-ppt-{}.ppt", std::process::id()));
        let set_text = |doc: &mut Document, title: &str, body: &str| {
            let Content::Slides(slides) = &mut doc.content else {
                unreachable!()
            };
            slides[0].title = title.into();
            slides[0].set_body(body.into());
        };
        let result = (|| -> Result<()> {
            for (title, body) in [
                ("", ""),
                ("題名 🦀", "本文\n次の段落"),
                ("", "本文\n次の段落"),
                ("", ""),
            ] {
                set_text(&mut doc, title, body);
                crate::formats::save(&mut doc, &path)?;
                let reopened = crate::formats::open(&path)?;
                assert_eq!(slides(&reopened), slides(&doc));
                assert_eq!(slides(&reopened)[0].title, title);
                assert_eq!(slides(&reopened)[0].body, body);
            }
            Ok(())
        })();
        let _ = std::fs::remove_file(&path);
        result.unwrap();
    }

    #[test]
    fn new_ppt_rejects_invalid_notes_before_touching_destination() {
        use crate::model::Kind;
        let mut doc = Document::new(Kind::Presentation);
        let Content::Slides(slides) = &mut doc.content else {
            unreachable!()
        };
        slides[0].notes = "発表者\0ノート".into();
        let path =
            std::env::temp_dir().join(format!("wxele-new-ppt-notes-{}.ppt", std::process::id()));
        std::fs::write(&path, b"original").unwrap();
        let result = crate::formats::save(&mut doc, &path);
        let destination = std::fs::read(&path);
        let _ = std::fs::remove_file(&path);
        assert!(result.is_err());
        assert_eq!(destination.unwrap(), b"original");
        assert!(doc.path.is_none());
    }

    #[test]
    fn new_ppt_reports_invalid_paper_without_overwriting_destination() {
        let mut doc = Document::new(crate::model::Kind::Presentation);
        doc.print.paper = "無効な用紙".into();
        let path = std::env::temp_dir().join(format!("wxele-new-ppt-paper-{}.ppt", new_chart_id()));
        std::fs::write(&path, b"original").unwrap();
        let result = crate::formats::save(&mut doc, &path);
        let destination = std::fs::read(&path);
        let _ = std::fs::remove_file(&path);
        assert!(result.unwrap_err().contains("用紙または余白"));
        assert_eq!(destination.unwrap(), b"original");
        assert!(doc.path.is_none());
    }

    #[test]
    fn new_list_references_keep_persist_ids_distinct_from_slide_ids() {
        let mut records = Vec::new();
        append_slide_reference(&mut records, 2, 0x8000_0000, 0, false).unwrap();
        append_slide_reference(&mut records, 3, 256, 2, true).unwrap();
        assert!(append_slide_reference(&mut records, 4, 257, 9, false).is_err());
        let reordered =
            rewrite_slide_list(&records, &[256, 0x8000_0000], &mut HashMap::new()).unwrap();
        let mut tail = reordered.as_slice();
        for (persist, slide, texts) in [(3, 256, 2), (2, 0x8000_0000, 0)] {
            let record = Record::take(&mut tail).unwrap();
            assert_eq!(record.kind, SLIDE_PERSIST);
            assert_eq!(record.options, 0);
            assert_eq!(record.data.len(), 20);
            assert_eq!(u32at(record.data, 0).unwrap(), persist);
            assert_eq!(u32at(record.data, 8).unwrap(), texts);
            assert_eq!(u32at(record.data, 12).unwrap(), slide);
        }
        assert!(tail.is_empty());
    }

    #[test]
    fn document_atom_creates_defaults_and_preserves_other_fields_on_resize() {
        let mut original = document_atom(None, [5760, 3240]).unwrap();
        assert_eq!(original.len(), 40);
        let fields = [5760, 3240, 4896, 6336, 1, 1, 0, 0];
        for (i, expected) in fields.into_iter().enumerate() {
            assert_eq!(u32at(&original, i * 4).unwrap(), expected);
        }
        assert_eq!(u16at(&original, 32).unwrap(), 1);
        assert_eq!(u16at(&original, 34).unwrap(), 6);
        original[24..28].copy_from_slice(&17u32.to_le_bytes());
        original[38] = 1;
        let resized = document_atom(Some(&original), [4320, 5760]).unwrap();
        assert_eq!(u32at(&resized, 0).unwrap(), 4320);
        assert_eq!(u32at(&resized, 4).unwrap(), 5760);
        assert_eq!(resized[8..], original[8..]);
        assert!(document_atom(None, [575, 5760]).is_err());
        assert!(document_atom(None, [5760, 0x7e01]).is_err());
    }

    #[test]
    fn persist_directory_splits_runs_at_gaps_and_count_limit() {
        let entries = (1u32..=4096)
            .chain([4098, 4099])
            .map(|id| (id, id * 8))
            .collect::<BTreeMap<_, _>>();
        let payload = persist_directory(&entries).unwrap();
        let mut bytes = vec![0; 4100 * 8];
        let mut edit = [0; 28];
        edit[7] = 3;
        edit[16..20].copy_from_slice(&1u32.to_le_bytes());
        edit[20..24].copy_from_slice(&4100u32.to_le_bytes());
        let mut user = Vec::new();
        append_edit(&mut bytes, &mut user, &entries, edit).unwrap();
        let first_user = Record::at(&user, 0, CURRENT_USER).unwrap().data;
        assert_eq!(u32at(first_user, 0).unwrap(), 20);
        assert_eq!(u16at(first_user, 14).unwrap(), 0x03f4);
        assert_eq!(&first_user[20..25], b"wxele");
        assert_eq!(u32at(first_user, 25).unwrap(), 8);
        let first = u32at(first_user, 8).unwrap();
        let updated_offset = bytes.len() as u32;
        append(&mut bytes, DOCUMENT, 0xf, &[]).unwrap();
        append_edit(
            &mut bytes,
            &mut user,
            &BTreeMap::from([(1, updated_offset)]),
            edit,
        )
        .unwrap();
        let latest = u32at(&user, 16).unwrap() as usize;
        assert_eq!(
            u32at(Record::at(&bytes, latest, USER_EDIT).unwrap().data, 8).unwrap(),
            first
        );

        assert_eq!(u32at(&payload, 0).unwrap(), (4095 << 20) | 1);
        assert_eq!(u32at(&payload, (4095 + 1) * 4).unwrap(), (1 << 20) | 4096);
        assert_eq!(u32at(&payload, (4095 + 3) * 4).unwrap(), (2 << 20) | 4098);
        let (document, directory) = current_document(&bytes, &user).unwrap();
        assert_eq!(document, 1);
        assert_eq!(directory.len(), entries.len());
        for (id, offset) in entries {
            let offset = if id == 1 { updated_offset } else { offset };
            assert_eq!(directory[&id], offset as usize);
        }
        assert!(persist_directory(&BTreeMap::from([(0xF_FFFF, 0)])).is_err());
    }

    #[test]
    fn split_slide_range_uses_only_the_original_slides_in_a_named_show() {
        let mut atom = [0; 80];
        atom[8..10].copy_from_slice(&1u16.to_le_bytes());
        atom[10..12].copy_from_slice(&2u16.to_le_bytes());
        atom[76..78].copy_from_slice(&5u16.to_le_bytes());
        let mut original_show = Vec::new();
        let original_name: Vec<_> = "WXELE RANGE 1"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        append(&mut original_show, C_STRING, 0, &original_name).unwrap();
        let mut original_shows = Vec::new();
        append(&mut original_shows, NAMED_SHOW, 0xf, &original_show).unwrap();
        for already_has_shows in [false, true] {
            let mut input = Vec::new();
            append(&mut input, SLIDE_SHOW_DOC_INFO, 1, &atom).unwrap();
            if already_has_shows {
                append(&mut input, NAMED_SHOWS, 0xf, &original_shows).unwrap();
            }
            append(&mut input, END_DOCUMENT, 0, &[]).unwrap();
            let output = rewrite_document(
                &input,
                (None, None, None),
                Some(&[256, 258, 257]),
                &mut HashMap::new(),
                None,
                (&HashSet::new(), &HashSet::new()),
                Some(&[0, 2, 1]),
            )
            .unwrap();
            let mut records = output.as_slice();
            let settings = Record::take(&mut records).unwrap();
            assert_eq!(u16at(settings.data, 76).unwrap(), 9);
            let selected: Vec<_> = text_units(&settings.data[12..76])
                .take_while(|&unit| unit != 0)
                .collect();
            assert_eq!(
                String::from_utf16(&selected).unwrap(),
                if already_has_shows {
                    "Wxele range 2"
                } else {
                    "Wxele range 1"
                }
            );
            let mut shows = Record::take(&mut records).unwrap().data;
            if already_has_shows {
                assert_eq!(Record::take(&mut shows).unwrap().data, original_show);
            }
            let mut generated = Record::take(&mut shows).unwrap().data;
            assert!(shows.is_empty());
            let name = Record::take(&mut generated).unwrap();
            assert_eq!(text_units(name.data).collect::<Vec<_>>(), selected);
            let slides = Record::take(&mut generated).unwrap();
            assert_eq!(slides.kind, NAMED_SHOW_SLIDES);
            assert_eq!(
                slides.data,
                [256u32.to_le_bytes(), 257u32.to_le_bytes()].concat()
            );
        }
    }

    #[test]
    fn print_edit_preserves_unmodeled_bytes_and_inserts_before_document_end() {
        let settings = PrintSettings {
            slide_print_hidden: true,
            slide_print_frame: true,
            ..Default::default()
        };
        for previous in [
            None,
            Some([1, 1, 0, 1, 0]),
            Some([6, 1, 0, 1, 0]),
            Some([9, 0, 0, 1, 0]),
        ] {
            let settings = PrintSettings {
                slide_handout: previous
                    .and_then(|data| PRINT_MODES[usize::from(data[0])])
                    .unwrap_or_default(),
                slide_print_color: previous
                    .map(|data| print_color(data[1]))
                    .unwrap_or_default(),
                ..settings.clone()
            };
            let mut input = Vec::new();
            if let Some(data) = previous {
                append(&mut input, PRINT_OPTIONS, 0, &data).unwrap();
            }
            append(&mut input, ROUND_TRIP_TABLE_STYLES, 0, &[42]).unwrap();
            append(&mut input, END_DOCUMENT, 0, &[]).unwrap();
            let output = rewrite_document(
                &input,
                (None, None, None),
                None,
                &mut HashMap::new(),
                Some(&settings),
                (&HashSet::new(), &HashSet::new()),
                None,
            )
            .unwrap();
            let mut records = output.as_slice();
            let print = Record::take(&mut records).unwrap();
            assert_eq!(print.kind, PRINT_OPTIONS);
            let [mode, color, ..] = previous.unwrap_or([0, 2, 0, 0, 0]);
            assert_eq!(print.data, [mode, color, 1, 1, 1]);
            assert_eq!(Record::take(&mut records).unwrap().data, [42]);
            assert_eq!(Record::take(&mut records).unwrap().kind, END_DOCUMENT);
            assert!(records.is_empty());
        }
    }

    #[test]
    fn replacement_preserves_metadata_only_where_positions_still_apply() {
        let mut original = Vec::new();
        append(&mut original, TEXT_BYTES, 0, b"AB*\rCD").unwrap();
        // One paragraph formatting record per paragraph, one character run.
        let mut styles = Vec::new();
        for len in [4u32, 3] {
            styles.extend(len.to_le_bytes());
            styles.extend([0; 6]);
        }
        styles.extend(7u32.to_le_bytes());
        styles.extend([0; 4]);
        append(&mut original, 0x0fa1, 0, &styles).unwrap();
        let field = 2u32.to_le_bytes();
        append(&mut original, 0x0fd8, 0, &field).unwrap();
        let link_range = [0, 0, 0, 0, 2, 0, 0, 0];
        append(&mut original, 0x0fdf, 0, &link_range).unwrap();
        let ruler = [0; 4];
        append(&mut original, 0x0fa6, 0, &ruler).unwrap();

        for (value, keep_style, keep_field) in [
            ("日本*\n語文", true, true),
            ("日本語\n語文", true, false),
            ("日本語文語文", false, false),
            ("🦀*\n語文", false, false),
            ("🦀*\nCD", false, true),
            ("長さを変更\n日本語", false, false),
        ] {
            let replacement = Replacement::new(value).unwrap();
            let mut rewritten = Vec::new();
            rewrite_body(&original, &replacement.bytes, &mut rewritten).unwrap();
            let mut records = rewritten.as_slice();
            let text = Record::take(&mut records).unwrap();
            assert_eq!(text.kind, TEXT_CHARS);
            assert_eq!(text.data, replacement.bytes);
            let mut metadata = BTreeMap::new();
            while !records.is_empty() {
                let record = Record::take(&mut records).unwrap();
                metadata.insert(record.kind, record.data);
            }
            let written_styles = metadata.get(&0x0fa1).unwrap();
            if keep_style {
                assert_eq!(*written_styles, styles);
            }
            assert_eq!(
                metadata.get(&0x0fd8).copied(),
                keep_field.then_some(field.as_slice())
            );
            assert_eq!(
                metadata.get(&0x0fdf).copied(),
                keep_style.then_some(link_range.as_slice())
            );
            assert_eq!(metadata.get(&0x0fa6).copied(), Some(ruler.as_slice()));
        }
    }

    #[test]
    fn insertion_and_deletion_shift_complete_link_pairs_and_fields() {
        let mut body = Vec::new();
        append(&mut body, TEXT_BYTES, 0, b"AB * link").unwrap();
        append(&mut body, 0x0fd8, 0, &3u32.to_le_bytes()).unwrap();
        for (instance, start, end) in [(0u16, 0u32, 2u32), (1, 5, 9)] {
            let mut action = Vec::new();
            append(&mut action, 0x0ff3, 0, &[0; 16]).unwrap();
            append(&mut body, 0x0ff2, 0xf | instance << 4, &action).unwrap();
            let anchor = [start.to_le_bytes(), end.to_le_bytes()].concat();
            append(&mut body, 0x0fdf, instance << 4, &anchor).unwrap();
        }
        for (edited, field, links) in [
            ("AB 🦀* link", 5, vec![(0, 0, 2), (1, 7, 11)]),
            ("AB * link!", 3, vec![(0, 0, 2), (1, 5, 9)]),
            ("* link", 0, vec![(1, 2, 6)]),
            ("AB * li🦀nk", 3, vec![(0, 0, 2)]),
        ] {
            let replacement = Replacement::new(edited).unwrap();
            let mut rewritten = Vec::new();
            rewrite_body(&body, &replacement.bytes, &mut rewritten).unwrap();
            let mut records = rewritten.as_slice();
            assert_eq!(Record::take(&mut records).unwrap().kind, TEXT_CHARS);
            let field_atom = Record::take(&mut records).unwrap();
            assert_eq!(field_atom.kind, 0x0fd8);
            assert_eq!(u32at(field_atom.data, 0).unwrap(), field);
            for (instance, start, end) in links {
                let action = Record::take(&mut records).unwrap();
                let anchor = Record::take(&mut records).unwrap();
                assert_eq!((action.kind, action.options), (0x0ff2, 0xf | instance << 4));
                assert_eq!((anchor.kind, anchor.options), (0x0fdf, instance << 4));
                assert_eq!(u32at(anchor.data, 0).unwrap(), start);
                assert_eq!(u32at(anchor.data, 4).unwrap(), end);
            }
            assert!(records.is_empty());
        }
    }

    #[test]
    fn canonical_pptx_emphasis_round_trips_through_native_ppt() {
        let mut document = Document::new(Kind::Presentation);
        let Content::Slides(slides) = &mut document.content else {
            unreachable!()
        };
        let slide = &mut slides[0];
        slide.title = "表😀紙".into();
        slide.body = "A字B\n太字".into();
        slide.legacy_text_emphasis[0].regular.push(3..7);
        slide.legacy_text_emphasis[0].italic.push(3..7);
        slide.legacy_text_emphasis[0].font_sizes.push((3..7, 4200));
        slide.legacy_text_emphasis[0].typefaces[0].push((0..10, "Liberation Serif".into()));
        slide.legacy_text_emphasis[0].typefaces[1].push((0..10, "Ｎｏｔｏ 明朝".into()));
        slide.legacy_text_emphasis[0]
            .baseline_shifts
            .push((3..7, 30_000));
        slide.legacy_text_emphasis[0]
            .text_colors
            .push((3..7, [180, 30, 67]));
        slide.legacy_text_underlines[1].push(1..4);
        slide.legacy_text_emphasis[1].bold.extend([1..4, 6..12]);
        slide.legacy_text_emphasis[1].italic.push(1..4);
        slide.legacy_text_emphasis[1].typefaces[0].push((1..4, "Arial".into()));
        slide.legacy_text_emphasis[1].typefaces[1].push((1..4, "Noto Sans CJK JP".into()));
        slide.legacy_text_emphasis[1]
            .baseline_shifts
            .push((1..4, -25_000));
        slide.legacy_text_emphasis[1]
            .text_colors
            .push((1..4, [24, 111, 160]));
        slide.legacy_text_emphasis[1]
            .font_sizes
            .extend([(1..4, 1500), (6..12, 2400)]);
        let modern = crate::formats::pptx::write(&document).unwrap();
        let loaded = crate::formats::pptx::read(modern.clone()).unwrap();
        let detached = prepare_modern_export(&loaded).unwrap();
        let (_, _, reopened) = new_streams(&detached).unwrap();
        assert_eq!(
            super::slides(&reopened)[0].legacy_text_emphasis,
            super::slides(&loaded)[0].legacy_text_emphasis
        );
        assert_eq!(
            super::slides(&reopened)[0].legacy_text_underlines,
            super::slides(&loaded)[0].legacy_text_underlines
        );
        let mut converted = reopened;
        let Content::Slides(slides) = &mut converted.content else {
            unreachable!()
        };
        slides[0].legacy_ppt_id = None;
        let package = crate::formats::pptx::write(&converted).unwrap();
        let geometry = |package: &crate::formats::Package| {
            let root = package.get("ppt/slides/wxele-slide1.xml").unwrap();
            let mut transforms = Vec::new();
            root.all("xfrm", &mut transforms);
            transforms
                .into_iter()
                .filter_map(|transform| {
                    let (offset, extents) = (transform.child("off")?, transform.child("ext")?);
                    Some(
                        [
                            offset.attr("x")?,
                            offset.attr("y")?,
                            extents.attr("cx")?,
                            extents.attr("cy")?,
                        ]
                        .map(str::to_owned),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(geometry(&package), geometry(&modern));
        let round_trip = crate::formats::pptx::read(package).unwrap();
        let original = &super::slides(&loaded)[0];
        let restored = &super::slides(&round_trip)[0];
        assert_eq!(
            (
                &restored.title,
                &restored.body,
                &restored.legacy_text_emphasis,
                &restored.legacy_text_underlines
            ),
            (
                &original.title,
                &original.body,
                &original.legacy_text_emphasis,
                &original.legacy_text_underlines
            )
        );
        let mut fractional = detached;
        let Content::Slides(slides) = &mut fractional.content else {
            unreachable!()
        };
        slides[0].legacy_text_emphasis[0].font_sizes[0].1 = 4250;
        assert!(
            new_streams(&fractional)
                .unwrap_err()
                .contains("整数ポイント")
        );
    }
}
