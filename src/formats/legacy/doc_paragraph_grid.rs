use super::*;
use std::ops::Range;

const INVALID: &str = "doc の段落書式が不正です";
const GRID: u16 = 0x2447;
const HUGE_PAPX: u16 = 0x6646;
const TABLE_PROPS: u16 = 0x646b;
const IN_TABLE: u16 = 0x2416;
const ROW_MARK: u16 = 0x2417;
const MAX_PRC: usize = 0x3fa2;
const ALIGN: u16 = 0x2403;
const LOGICAL_ALIGN: u16 = 0x2461;
const BIDI: u16 = 0x2441;
const LOGICAL: u32 = 0x80;
const BEFORE: u16 = 0xa413;
const AFTER: u16 = 0xa414;
const LINE: u16 = 0x6412;
const BEFORE_LINES: u16 = 0x4458;
const AFTER_LINES: u16 = 0x4459;
const LEFT: u16 = 0x840f;
const RIGHT: u16 = 0x840e;
const FIRST: u16 = 0x8411;
const LOGICAL_LEFT: u16 = 0x845e;
const LOGICAL_RIGHT: u16 = 0x845d;
const LOGICAL_FIRST: u16 = 0x8460;
const LEFT_CHARS: u16 = 0x4456;
const RIGHT_CHARS: u16 = 0x4455;
const FIRST_CHARS: u16 = 0x4457;
const LOGICAL_INDENT: u32 = 1 << 16;
const ABSENT: u32 = u32::MAX;
const SINGLE: u32 = (1 << 16) | 240;
const MAX_SPACING: u32 = 0x7bc0;
const TABS_PAPX: u16 = 0xc60d;
const TABS_CLOSE: u16 = 0xc615;
const KINSOKU: u16 = 0x2433;
const WORD_WRAP: u16 = 0x2434;
const OUTLINE: u16 = 0x2640;
const OPTIONS: [u16; 24] = [
    GRID,
    0x2405,
    0x2406,
    0x2407,
    0x2431,
    0x240c,
    0x246d,
    ALIGN,
    BEFORE,
    AFTER,
    0x245b,
    0x245c,
    LINE,
    BEFORE_LINES,
    AFTER_LINES,
    LEFT,
    RIGHT,
    FIRST,
    LEFT_CHARS,
    RIGHT_CHARS,
    FIRST_CHARS,
    KINSOKU,
    WORD_WRAP,
    OUTLINE,
];
type Values = [u32; OPTIONS.len() + 1];
const DEFAULT_OPTIONS: Values = [
    1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, SINGLE, ABSENT, ABSENT, 0, 0, 0, ABSENT, ABSENT, ABSENT,
    ABSENT, ABSENT, 9, 0,
];

#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Overrides {
    values: Vec<(u16, u32)>,
    tabs: Vec<u8>,
    table_cells: Vec<u8>,
}

impl Overrides {
    pub(super) fn is_empty(&self) -> bool {
        self.values.is_empty() && self.tabs.is_empty() && self.table_cells.is_empty()
    }

    pub(super) fn table_row(
        height: Option<i16>,
        header: Option<bool>,
        cant_split: Option<bool>,
    ) -> Self {
        let mut values = Vec::new();
        if let Some(height) = height {
            values.push((0x9407, u32::from(height as u16)));
        }
        if let Some(header) = header {
            values.push((0x3404, u32::from(header)));
        }
        if let Some(cant_split) = cant_split {
            values.push((0x3466, u32::from(cant_split)));
        }
        Self {
            values,
            tabs: Vec::new(),
            table_cells: Vec::new(),
        }
    }

    pub(super) fn append_cell_layout(&mut self, index: u8, layout: TableCellLayout) {
        let end = index + 1;
        let mut record = |opcode: u16, data: &[u8]| {
            self.table_cells.extend(opcode.to_le_bytes());
            self.table_cells.extend_from_slice(data);
        };
        if let Some(direction) = layout.direction {
            let [low, high] = direction.to_le_bytes();
            record(0x7629, &[index, end, low, high]);
        }
        if let Some(vertical) = layout.vertical {
            record(0xd62c, &[3, index, end, vertical]);
        }
        if let Some(fit) = layout.fit_text {
            record(0xf636, &[index, end, u8::from(fit)]);
        }
        if let Some(no_wrap) = layout.no_wrap {
            record(0xd639, &[3, index, end, u8::from(no_wrap)]);
        }
        if let Some(width) = layout.width {
            let [kind, low, high] = width.binary();
            record(0xd635, &[5, index, end, kind, low, high]);
        }
        if let Some(CellShading::Rgb(shading)) = layout.shading {
            let mut data = [0; 13];
            data[..3].copy_from_slice(&[12, index, end]);
            data[3..].copy_from_slice(&shading);
            record(0xd62d, &data);
        }
        for (side, width) in layout.margins.into_iter().enumerate() {
            if let Some(width) = width {
                let [low, high] = width.to_le_bytes();
                record(0xd632, &[6, index, end, 1 << side, 3, low, high]);
            }
        }
    }

    pub(super) fn append_cell_borders(&mut self, index: u8, borders: [Option<[u8; 8]>; 6]) {
        for (side, border) in borders.into_iter().enumerate() {
            if let Some(border) = border {
                self.table_cells
                    .extend([0x2f, 0xd6, 11, index, index + 1, 1 << side]);
                self.table_cells.extend(border);
            }
        }
    }

    pub(super) fn table_records(&self) -> Result<Vec<u8>> {
        let mut records = Vec::new();
        replace_options(&[], self, &mut records)?;
        Ok(records)
    }

    pub(super) fn append_cell_merges(&mut self, start: u8, end: u8, vertical: Option<u8>) {
        if end > start + 1 {
            self.table_cells.extend([0x24, 0x56, start, end]);
        }
        if let Some(vertical) = vertical {
            self.table_cells.extend([0x2b, 0xd6, 2, start, vertical]);
        }
    }

    pub(super) fn append_omitted_widths(&mut self, widths: [Option<TableWidth>; 2]) {
        for (opcode, width) in [0xf617_u16, 0xf618].into_iter().zip(widths) {
            if let Some(width) = width {
                self.table_cells.extend(opcode.to_le_bytes());
                self.table_cells.extend(width.binary());
            }
        }
    }

    pub(super) fn append_table_placement(&mut self, placement: TablePlacement) {
        if let Some(alignment) = placement.alignment {
            self.values.push((0x548a, u32::from(alignment)));
        }
        if let Some(indent) = placement.indent {
            let [low, high] = indent.to_le_bytes();
            self.table_cells.extend([0x61, 0xf6, 3, low, high]);
        }
        if let Some(autofit) = placement.autofit {
            self.values.push((0x3615, u32::from(autofit)));
        }
        if let Some(width) = placement.width {
            self.table_cells.extend([0x14, 0xf6]);
            self.table_cells.extend(width.binary());
        }
    }
}
#[derive(Default)]
pub(super) struct PieceOptions {
    values: [Option<u32>; OPTIONS.len() + 1],
    tabs: Vec<TabChange>,
    in_table: Option<bool>,
    row_mark: Option<bool>,
    table_edges: Option<Vec<i16>>,
    row_borders: Option<Vec<u8>>,
    cell_borders: Vec<[[u8; 4]; 4]>,
    border_changes: Vec<CellBorderChange>,
    vertical_merges: BTreeMap<usize, u8>,
    horizontal_merges: BTreeMap<usize, u8>,
    row_layout: TableRowLayout,
    cell_layouts: BTreeMap<usize, TableCellLayout>,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct TableCellLayout {
    pub direction: Option<u16>,
    pub vertical: Option<u8>,
    pub fit_text: Option<bool>,
    pub no_wrap: Option<bool>,
    fixed_width: Option<bool>,
    pub margins: [Option<u16>; 4],
    pub shading: Option<CellShading>,
    pub width: Option<TableWidth>,
    pub definition_width: Option<TableWidth>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum TableWidth {
    Auto,
    Percent(u16),
    Twips(u16),
}

impl TableWidth {
    fn read(kind: u8, width: u16, max_percent: u16) -> Option<Self> {
        match (kind, width) {
            (0 | 1, _) => Some(Self::Auto),
            (2, 1..=30000) if width <= max_percent => Some(Self::Percent(width)),
            (3, 1..=31680) => Some(Self::Twips(width)),
            _ => None,
        }
    }

    fn binary(self) -> [u8; 3] {
        let (kind, width) = match self {
            Self::Auto => (1, 0),
            Self::Percent(width) => (2, width),
            Self::Twips(width) => (3, width),
        };
        let [low, high] = width.to_le_bytes();
        [kind, low, high]
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum CellShading {
    Indexed(u16),
    Rgb([u8; 10]),
}

impl TableCellLayout {
    pub(super) fn prevent_wrap(self) -> bool {
        self.no_wrap == Some(true) && self.fixed_width != Some(true)
    }

    fn apply(&mut self, piece: Self) {
        self.direction = piece.direction.or(self.direction);
        self.vertical = piece.vertical.or(self.vertical);
        self.fit_text = piece.fit_text.or(self.fit_text);
        self.no_wrap = piece.no_wrap.or(self.no_wrap);
        self.fixed_width = piece.fixed_width.or(self.fixed_width);
        self.shading = piece.shading.or(self.shading);
        self.width = piece.width.or(self.width);
        self.definition_width = piece.definition_width.or(self.definition_width);
        for (current, incoming) in self.margins.iter_mut().zip(piece.margins) {
            *current = incoming.or(*current);
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct TableRowLayout {
    pub height: Option<i16>,
    pub header: Option<bool>,
    cant_split: Option<bool>,
    cant_split_90: Option<bool>,
    pub margins: [Option<u16>; 4],
    pub spacing: Option<u16>,
    pub placement: TablePlacement,
    pub omitted_widths: [Option<TableWidth>; 2],
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct TablePlacement {
    pub alignment: Option<u16>,
    alignment_90: Option<u16>,
    pub indent: Option<i16>,
    pub autofit: Option<bool>,
    pub width: Option<TableWidth>,
}

impl TablePlacement {
    pub(super) fn justification(self) -> Option<u16> {
        self.alignment.or(self.alignment_90)
    }

    fn apply(self, piece: Self) -> Self {
        Self {
            alignment: piece.alignment.or(self.alignment),
            alignment_90: piece.alignment_90.or(self.alignment_90),
            indent: piece.indent.or(self.indent),
            autofit: piece.autofit.or(self.autofit),
            width: piece.width.or(self.width),
        }
    }
}

impl TableRowLayout {
    pub(super) fn prevent_split(self) -> bool {
        self.cant_split.or(self.cant_split_90).unwrap_or_default()
    }

    fn apply(self, piece: Self) -> Self {
        Self {
            height: piece.height.or(self.height),
            header: piece.header.or(self.header),
            cant_split: piece.cant_split.or(self.cant_split),
            cant_split_90: piece.cant_split_90.or(self.cant_split_90),
            margins: std::array::from_fn(|index| piece.margins[index].or(self.margins[index])),
            spacing: piece.spacing.or(self.spacing),
            placement: self.placement.apply(piece.placement),
            omitted_widths: std::array::from_fn(|i| piece.omitted_widths[i].or(self.omitted_widths[i])),
        }
    }
}

pub(super) struct CellBorderChange {
    pub first: usize,
    pub end: usize,
    pub edges: u8,
    pub border: Vec<u8>,
}
const DIRECTION: usize = OPTIONS.len();
const OUTLINE_INDEX: usize = DIRECTION - 1;

struct TabChange {
    delete: Vec<(i16, u16)>,
    add: Vec<(i16, u8)>,
}

impl TabChange {
    fn read(record: &[u8], close: bool) -> Result<Self> {
        let deleted = usize::from(*record.get(3).ok_or(INVALID)?);
        let add_at = 4 + deleted * if close { 4 } else { 2 };
        let added = usize::from(*record.get(add_at).ok_or(INVALID)?);
        let positions = add_at + 1;
        let descriptors = positions + added * 2;
        if deleted > 64 || added > 64 || record.len() != descriptors + added {
            return Err(INVALID.into());
        }
        let delete = (0..deleted)
            .map(|i| {
                let position = u16at(record, 4 + i * 2)? as i16;
                let radius = if close {
                    (u16at(record, 4 + (deleted + i) * 2)? as i16).max(25) as u16
                } else {
                    25
                };
                Ok((position, radius))
            })
            .collect::<Result<_>>()?;
        let add = (0..added)
            .map(|i| {
                Ok((
                    u16at(record, positions + i * 2)? as i16,
                    record[descriptors + i],
                ))
            })
            .collect::<Result<_>>()?;
        Ok(Self { delete, add })
    }

    fn apply(&self, tabs: &mut BTreeMap<i16, u8>) {
        tabs.retain(|position, _| {
            !self
                .delete
                .iter()
                .any(|&(center, radius)| position.abs_diff(center) <= radius)
        });
        tabs.extend(self.add.iter().copied());
    }
}

fn tab_stop(position: i16, descriptor: u8) -> Option<TabStop> {
    let alignment = match descriptor & 7 {
        0 | 6 => TabAlignment::Start,
        1 => TabAlignment::Center,
        2 => TabAlignment::End,
        3 => TabAlignment::Decimal,
        4 => TabAlignment::Bar,
        _ => return None,
    };
    let leader = match ((descriptor >> 3) & 7, alignment) {
        (_, TabAlignment::Bar) => None,
        (1, _) => Some(TabLeader::Dot),
        (2, _) => Some(TabLeader::Hyphen),
        (3, _) => Some(TabLeader::Underscore),
        (4, _) => Some(TabLeader::Heavy),
        (5, _) => Some(TabLeader::MiddleDot),
        _ => None,
    };
    Some(TabStop {
        position: f32::from(position) / 20.,
        alignment,
        leader,
    })
}

fn spacing_units(value: f32, units: f32) -> Result<u32> {
    let value = (value * units).round();
    if !(0.0..=MAX_SPACING as f32).contains(&value) {
        return Err("旧 DOC の段落間隔の範囲を超えています。".into());
    }
    Ok(value as u32)
}

fn indent_twips(points: f32) -> Result<u32> {
    let twips = (points * 20.).round();
    if !(-(MAX_SPACING as f32)..=MAX_SPACING as f32).contains(&twips) {
        return Err("旧 DOC のインデントの範囲を超えています。".into());
    }
    Ok(u32::from(twips as i16 as u16))
}

fn indent_chars(characters: Option<f32>) -> Result<u32> {
    let Some(characters) = characters else {
        return Ok(ABSENT);
    };
    let units = (characters * 100.).round();
    if !(i16::MIN as f32..=i16::MAX as f32).contains(&units) {
        return Err("旧 DOC の文字数インデントの範囲を超えています。".into());
    }
    Ok(u32::from(units as i16 as u16))
}

fn options(p: &Paragraph) -> Result<[u32; OPTIONS.len()]> {
    let line = match p.format.line {
        Some(ParagraphLineSpacing::Exact(points)) => {
            let amount = spacing_units(points, 20.)?;
            if amount == 0 {
                return Err("旧 DOC の固定行間は正の値が必要です。".into());
            }
            u32::from((-(amount as i16)) as u16)
        }
        Some(ParagraphLineSpacing::AtLeast(points)) => spacing_units(points, 20.)?,
        Some(ParagraphLineSpacing::Multiple(multiplier)) => {
            (1 << 16) | spacing_units(multiplier, 240.)?
        }
        None => SINGLE,
    };
    let line_units = |value: Option<u32>| match value {
        Some(value) if value <= MAX_SPACING => Ok(value),
        Some(_) => Err("旧 DOC の段落間隔の範囲を超えています。".to_string()),
        None => Ok(ABSENT),
    };
    let mut char_sides = [p.format.indent.left_chars, p.format.indent.right_chars];
    if p.format.word_right_to_left {
        char_sides.swap(0, 1);
    }
    Ok([
        u32::from(!p.format.ignore_document_grid),
        u32::from(p.format.pagination.keep_lines),
        u32::from(p.format.pagination.keep_next),
        u32::from(p.page_break_before),
        u32::from(p.format.pagination.widow_control),
        u32::from(p.format.suppress_line_numbers),
        u32::from(p.format.contextual_spacing),
        match p.format.alignment {
            ParagraphAlignment::Left => 0,
            ParagraphAlignment::Center => 1,
            ParagraphAlignment::Right => 2,
            ParagraphAlignment::Justify => 3,
            ParagraphAlignment::Distributed => 4,
        },
        spacing_units(p.format.before, 20.)?,
        spacing_units(p.format.after.unwrap_or(0.), 20.)?,
        u32::from(p.format.before_auto),
        u32::from(p.format.after_auto),
        line,
        line_units(p.format.before_lines)?,
        line_units(p.format.after_lines)?,
        indent_twips(p.format.indent.left)?,
        indent_twips(p.format.indent.right)?,
        indent_twips(p.format.indent.first_line)?,
        indent_chars(char_sides[0])?,
        indent_chars(char_sides[1])?,
        indent_chars(p.format.indent.first_line_chars)?,
        p.format.kinsoku.map_or(ABSENT, u32::from),
        p.format.word_wrap.map_or(ABSENT, u32::from),
        p.format
            .outline_level
            .filter(|&level| level < 9)
            .map_or(9, u32::from),
    ])
}

fn set_options(p: &mut Paragraph, values: Values) {
    let [
        snap,
        keep_lines,
        keep_next,
        page_break,
        widow_control,
        suppress_line_numbers,
        contextual_spacing,
        align,
        before,
        after,
        before_auto,
        after_auto,
        line,
        before_lines,
        after_lines,
        left,
        right,
        first,
        left_chars,
        right_chars,
        first_chars,
        kinsoku,
        word_wrap,
        outline,
        bidi,
    ] = values;
    p.format.ignore_document_grid = snap == 0;
    p.format.pagination = ParagraphPagination {
        keep_lines: keep_lines != 0,
        keep_next: keep_next != 0,
        widow_control: widow_control != 0,
    };
    p.page_break_before = page_break != 0;
    p.format.suppress_line_numbers = suppress_line_numbers != 0;
    p.format.contextual_spacing = contextual_spacing != 0;
    p.format.kinsoku = (kinsoku != ABSENT).then_some(kinsoku != 0);
    p.format.word_wrap = (word_wrap != ABSENT).then_some(word_wrap != 0);
    p.format.word_right_to_left = bidi != 0;
    p.format.outline_level = (outline < 9).then_some(outline as u8);
    let rtl = align & LOGICAL != 0 && bidi != 0;
    p.format.alignment = match (align & !LOGICAL, rtl) {
        (1, _) => ParagraphAlignment::Center,
        (4, _) => ParagraphAlignment::Distributed,
        (3 | 5..=9, _) => ParagraphAlignment::Justify,
        (2, false) | (0, true) => ParagraphAlignment::Right,
        _ => ParagraphAlignment::Left,
    };
    p.format.before = before as f32 / 20.;
    p.format.after = Some(after as f32 / 20.);
    p.format.before_auto = before_auto != 0;
    p.format.after_auto = after_auto != 0;
    p.format.before_lines = (before_lines != ABSENT).then_some(before_lines);
    p.format.after_lines = (after_lines != ABSENT).then_some(after_lines);
    let points = |value| (value as i16) as f32 / 20.;
    let mut sides = [0.; 2];
    for (side, value) in [left, right].into_iter().enumerate() {
        if value & LOGICAL_INDENT == 0 {
            sides[side] = points(value);
        }
    }
    for (side, value) in [left, right].into_iter().enumerate() {
        if value & LOGICAL_INDENT != 0 {
            sides[side ^ usize::from(bidi != 0)] = points(value);
        }
    }
    [p.format.indent.left, p.format.indent.right] = sides;
    p.format.indent.first_line = points(first);
    let chars = |value| (value != ABSENT).then_some((value as i16) as f32 / 100.);
    let mut char_sides = [chars(left_chars), chars(right_chars)];
    if bidi != 0 {
        char_sides.swap(0, 1);
    }
    [p.format.indent.left_chars, p.format.indent.right_chars] = char_sides;
    p.format.indent.first_line_chars = chars(first_chars);
    let amount = (line as i16) as f32;
    p.format.line = Some(if amount < 0. {
        ParagraphLineSpacing::Exact(-amount / 20.)
    } else if line >> 16 == 1 {
        ParagraphLineSpacing::Multiple(amount / 240.)
    } else {
        ParagraphLineSpacing::AtLeast(amount / 20.)
    });
}

pub(super) fn stage_options(before: &mut Paragraph, edited: &Paragraph) -> Result<Overrides> {
    let values = options(edited)?;
    let direction_changed = before.format.word_right_to_left != edited.format.word_right_to_left;
    let mut changes: Vec<_> = OPTIONS
        .into_iter()
        .zip(options(before)?.into_iter().zip(values))
        .filter_map(|(opcode, (old, new))| {
            (old != new || (direction_changed && matches!(opcode, ALIGN | LEFT | RIGHT)))
                .then_some((opcode, new))
        })
        .collect();
    let direction = u32::from(edited.format.word_right_to_left);
    if direction_changed {
        changes.push((BIDI, direction));
    }
    let mut effective = DEFAULT_OPTIONS;
    effective[..values.len()].copy_from_slice(&values);
    effective[DIRECTION] = direction;
    set_options(before, effective);
    Ok(Overrides {
        values: changes,
        tabs: tab_records(&before.format.tabs, &edited.format.tabs)?,
        table_cells: Vec::new(),
    })
}

fn tab_records(before: &[TabStop], after: &[TabStop]) -> Result<Vec<u8>> {
    if before == after {
        return Ok(Vec::new());
    }
    let position = |tab: &TabStop| -> Result<i16> {
        let twips = (tab.position * 20.).round();
        if !(-31680.0..=31680.).contains(&twips) {
            return Err("旧 DOC のタブ位置の範囲を超えています。".into());
        }
        Ok(twips as i16)
    };
    if before.len() > 64 || after.len() > 64 {
        return Err("旧 DOC のタブ位置は段落ごとに64個まで保存できます。".into());
    }
    let encode = |tabs: &[TabStop]| -> Result<BTreeMap<i16, u8>> {
        tabs.iter()
            .map(|tab| {
                let alignment = match tab.alignment {
                    TabAlignment::Start => 0,
                    TabAlignment::Center => 1,
                    TabAlignment::End => 2,
                    TabAlignment::Decimal => 3,
                    TabAlignment::Bar => 4,
                };
                let leader = match tab.leader {
                    None => 0,
                    Some(TabLeader::Dot) => 1,
                    Some(TabLeader::Hyphen) => 2,
                    Some(TabLeader::Underscore) => 3,
                    Some(TabLeader::Heavy) => 4,
                    Some(TabLeader::MiddleDot) => 5,
                };
                Ok((position(tab)?, alignment | (leader << 3)))
            })
            .collect()
    };
    let before = encode(before)?;
    let after = encode(after)?;
    let deleted: Vec<_> = before
        .iter()
        .filter(|(position, descriptor)| after.get(position) != Some(*descriptor))
        .map(|(&position, _)| position)
        .collect();
    // Deleting a DOC tab also deletes neighbors within 25 twips. Restore
    // those that the user retained, including any unchanged descriptor.
    let added: Vec<_> = after
        .iter()
        .filter(|(position, descriptor)| {
            before.get(position) != Some(*descriptor)
                || deleted
                    .iter()
                    .any(|deleted| position.abs_diff(*deleted) <= 25)
        })
        .map(|(&position, &descriptor)| (position, descriptor))
        .collect();
    let mut records = Vec::new();
    let combined = 2 + 2 * deleted.len() + 3 * added.len() <= u8::MAX as usize;
    let mut append = |deleted: &[i16], added: &[(i16, u8)]| {
        if deleted.is_empty() && added.is_empty() {
            return;
        }
        records.extend(TABS_PAPX.to_le_bytes());
        records.push((2 + 2 * deleted.len() + 3 * added.len()) as u8);
        records.push(deleted.len() as u8);
        records.extend(deleted.iter().copied().flat_map(i16::to_le_bytes));
        records.push(added.len() as u8);
        records.extend(
            added
                .iter()
                .flat_map(|&(position, _)| position.to_le_bytes()),
        );
        records.extend(added.iter().map(|&(_, descriptor)| descriptor));
    };
    if combined {
        append(&deleted, &added);
    } else {
        append(&deleted, &[]);
        append(&[], &added);
    }
    Ok(records)
}

struct Entry {
    range: Range<usize>,
    bx: [u8; 13],
    properties: Vec<u8>,
}

fn table<'a>(word: &[u8], table: &'a [u8], pair: usize) -> Result<Option<&'a [u8]>> {
    let size = u32at(word, pair + 4)? as usize;
    if size == 0 {
        return Ok(None);
    }
    let offset = u32at(word, pair)? as usize;
    table
        .get(offset..)
        .and_then(|bytes| bytes.get(..size))
        .filter(|bytes| bytes.len() >= 12 && (bytes.len() - 4).is_multiple_of(8))
        .map(Some)
        .ok_or(INVALID.into())
}

fn read_page(word: &[u8], pn: u32) -> Result<Vec<Entry>> {
    let page = word
        .get((pn & 0x003f_ffff) as usize * 512..)
        .and_then(|bytes| bytes.get(..512))
        .ok_or(INVALID)?;
    let count = usize::from(page[511]);
    if !(1..=29).contains(&count) {
        return Err(INVALID.into());
    }
    let index = (count + 1) * 4;
    (0..count)
        .map(|i| {
            let start = u32at(page, i * 4)? as usize;
            let end = u32at(page, (i + 1) * 4)? as usize;
            if start >= end {
                return Err(INVALID.into());
            }
            let bx: [u8; 13] = page[index + i * 13..index + (i + 1) * 13]
                .try_into()
                .unwrap();
            let offset = 2 * usize::from(bx[0]);
            let properties = if offset == 0 {
                Vec::new()
            } else {
                if offset < index + count * 13 {
                    return Err(INVALID.into());
                }
                let cb = usize::from(page[offset]);
                let (start, len) = if cb == 0 {
                    (offset + 2, 2 * usize::from(page[offset + 1]))
                } else {
                    (offset + 1, 2 * cb - 1)
                };
                page.get(start..511)
                    .and_then(|bytes| bytes.get(..len))
                    .filter(|bytes| bytes.len() >= 2)
                    .ok_or(INVALID)?
                    .to_vec()
            };
            Ok(Entry {
                range: start..end,
                bx,
                properties,
            })
        })
        .collect()
}

pub(super) fn records(
    mut properties: &[u8],
    mut visit: impl FnMut(u16, &[u8]) -> Result<()>,
) -> Result<()> {
    while !properties.is_empty() {
        let opcode = u16at(properties, 0)?;
        let size = if opcode == 0xd608 {
            usize::from(u16at(properties, 2)?) + 1
        } else if opcode == TABS_CLOSE && properties.get(2) == Some(&255) {
            let deleted = usize::from(*properties.get(3).ok_or(INVALID)?);
            let added = usize::from(*properties.get(4 + deleted * 4).ok_or(INVALID)?);
            3 + deleted * 4 + added * 3
        } else {
            doc_section_operand_length(opcode, properties)?
        };
        let record = properties.get(..2 + size).ok_or(INVALID)?;
        visit(opcode, record)?;
        properties = &properties[record.len()..];
    }
    Ok(())
}

fn prc<'a>(data: &'a [u8], record: &[u8]) -> Result<&'a [u8]> {
    let offset = u32at(record, 2)? as usize;
    let size = usize::from(u16at(data, offset)?);
    if size > MAX_PRC {
        return Err(INVALID.into());
    }
    data.get(offset + 2..)
        .and_then(|bytes| bytes.get(..size))
        .ok_or(INVALID.into())
}

fn set_cell_margins(margins: &mut [Option<u16>; 4], sides: u8, width: u16) {
    for (index, margin) in margins.iter_mut().enumerate() {
        if sides & (1 << index) != 0 {
            *margin = Some(width);
        }
    }
}

fn resolve_options(
    properties: &[u8],
    data: &[u8],
    budget: &mut usize,
    options: &mut PieceOptions,
) -> Result<()> {
    records(properties, |opcode, record| {
        match opcode {
            IN_TABLE => options.in_table = Some(record[2] != 0),
            ROW_MARK => options.row_mark = Some(record[2] != 0),
            0x9407 => options.row_layout.height = Some(u16at(record, 2)? as i16),
            0x3404 => options.row_layout.header = Some(record[2] == 1),
            0x3403 => options.row_layout.cant_split_90 = Some(record[2] == 1),
            0x3466 => options.row_layout.cant_split = Some(record[2] == 1),
            0x5400 | 0x548a => {
                let alignment = u16at(record, 2)?;
                if alignment <= 2 {
                    if opcode == 0x548a {
                        options.row_layout.placement.alignment = Some(alignment);
                    } else {
                        options.row_layout.placement.alignment_90 = Some(alignment);
                    }
                }
            }
            0x3615 => options.row_layout.placement.autofit = Some(record[2] == 1),
            0xf614 => {
                options.row_layout.placement.width =
                    TableWidth::read(record[2], u16at(record, 3)?, 30000);
            }
            0xf617 | 0xf618 => {
                options.row_layout.omitted_widths[usize::from(opcode == 0xf618)] =
                    TableWidth::read(record[2], u16at(record, 3)?, 5000);
            }
            0xf661 if record[2] == 3 => {
                options.row_layout.placement.indent = Some(u16at(record, 3)? as i16);
            }
            0xd608 => {
                let columns = usize::from(*record.get(4).ok_or(INVALID)?);
                if (1..=63).contains(&columns) && record.len() >= 5 + (columns + 1) * 2 {
                    let cells = 5 + (columns + 1) * 2;
                    options.table_edges = Some(
                        (0..=columns)
                            .map(|index| u16at(record, 5 + index * 2).map(|edge| edge as i16))
                            .collect::<Result<Vec<_>>>()?,
                    );
                    options.cell_borders = record[cells..]
                        .chunks_exact(20)
                        .take(columns)
                        .map(|cell| {
                            std::array::from_fn(|edge| {
                                cell[4 + edge * 4..8 + edge * 4].try_into().unwrap()
                            })
                        })
                        .collect();
                    options.border_changes.clear();
                    options.vertical_merges = record[cells..]
                        .chunks_exact(20)
                        .take(columns)
                        .enumerate()
                        .map(|(column, cell)| (column, (cell[0] >> 5) & 3))
                        .collect();
                    options.horizontal_merges = record[cells..]
                        .chunks_exact(20)
                        .take(columns)
                        .enumerate()
                        .map(|(column, cell)| (column, cell[0] & 3))
                        .collect();
                    options.cell_layouts = record[cells..]
                        .chunks_exact(20)
                        .take(columns)
                        .enumerate()
                        .map(|(column, cell)| {
                            let flags = u16::from_le_bytes([cell[0], cell[1]]);
                            (
                                column,
                                TableCellLayout {
                                    direction: Some((flags >> 2) & 7),
                                    vertical: Some(((flags >> 7) & 3) as u8),
                                    fixed_width: Some((flags >> 9) & 7 == 3),
                                    fit_text: Some(flags & 0x1000 != 0),
                                    no_wrap: Some(flags & 0x2000 != 0),
                                    margins: [None; 4],
                                    shading: None,
                                    width: None,
                                    definition_width: TableWidth::read(
                                        ((flags >> 9) & 7) as u8,
                                        u16::from_le_bytes([cell[2], cell[3]]),
                                        5000,
                                    )
                                    .filter(|width| *width != TableWidth::Auto),
                                },
                            )
                        })
                        .collect();
                }
            }
            0xd605 if record.len() == 27 => options.row_borders = Some(record[3..].to_vec()),
            0xd613 if record.len() == 51 => options.row_borders = Some(record[3..].to_vec()),
            0xd635 if record.len() == 8 => {
                if let Some(width) = TableWidth::read(record[5], u16at(record, 6)?, 5000) {
                    for column in usize::from(record[3])..usize::from(record[4]).min(63) {
                        let layout = options.cell_layouts.entry(column).or_default();
                        layout.width = Some(width);
                        layout.fixed_width = Some(matches!(width, TableWidth::Twips(_)));
                    }
                }
            }
            0xd609 => {
                for (column, pair) in record[3..].chunks_exact(2).take(63).enumerate() {
                    options.cell_layouts.entry(column).or_default().shading =
                        Some(CellShading::Indexed(u16::from_le_bytes([pair[0], pair[1]])));
                }
            }
            0xd612 | 0xd616 | 0xd60c | 0xd670..=0xd672 => {
                let start = match opcode {
                    0xd616 | 0xd671 => 22,
                    0xd60c | 0xd672 => 44,
                    _ => 0,
                };
                for (offset, shade) in record[3..]
                    .chunks_exact(10)
                    .take(22.min(63 - start))
                    .enumerate()
                {
                    options
                        .cell_layouts
                        .entry(start + offset)
                        .or_default()
                        .shading = Some(CellShading::Rgb(shade.try_into().unwrap()));
                }
            }
            0xd62d | 0xd62e if record.len() == 15 => {
                let shade = CellShading::Rgb(record[5..].try_into().unwrap());
                let step = if opcode == 0xd62e { 2 } else { 1 };
                for column in (usize::from(record[3])..usize::from(record[4]).min(63)).step_by(step)
                {
                    options.cell_layouts.entry(column).or_default().shading = Some(shade);
                }
            }
            0xd632..=0xd634 => {
                if let [6, first, end, edges, unit, low, high] = &record[2..] {
                    let width = u16::from_le_bytes([*low, *high]);
                    match (opcode, *first, *end, *edges, *unit) {
                        (0xd633, 0, 1, 15, 0 | 3 | 0x13) if width <= 15840 => {
                            options.row_layout.spacing = Some(if *unit == 0 { 0 } else { width });
                        }
                        (0xd634, 0, 1, _, 0 | 3) if width <= 31680 => {
                            set_cell_margins(
                                &mut options.row_layout.margins,
                                *edges,
                                if *unit == 0 { 0 } else { width },
                            );
                        }
                        (0xd632, _, _, _, 0 | 3) if width <= 31680 => {
                            for column in usize::from(*first)..usize::from(*end).min(63) {
                                set_cell_margins(
                                    &mut options.cell_layouts.entry(column).or_default().margins,
                                    *edges,
                                    if *unit == 0 { 0 } else { width },
                                );
                            }
                        }
                        _ => {}
                    }
                }
            }
            0x7629 | 0xd62c | 0xf636 | 0xd639 => {
                let (first, end, layout) = match (opcode, &record[2..]) {
                    (0x7629, [first, end, low, high]) => (
                        *first,
                        *end,
                        TableCellLayout {
                            direction: Some(u16::from_le_bytes([*low, *high])),
                            ..Default::default()
                        },
                    ),
                    (0xd62c, [3, first, end, vertical]) => (
                        *first,
                        *end,
                        TableCellLayout {
                            vertical: Some(*vertical),
                            ..Default::default()
                        },
                    ),
                    (0xf636, [first, end, fit]) => (
                        *first,
                        *end,
                        TableCellLayout {
                            fit_text: Some(*fit == 1),
                            ..Default::default()
                        },
                    ),
                    (0xd639, [3, first, end, nowrap]) => (
                        *first,
                        *end,
                        TableCellLayout {
                            no_wrap: Some(*nowrap == 1),
                            ..Default::default()
                        },
                    ),
                    _ => return Ok(()),
                };
                for column in usize::from(first)..usize::from(end).min(63) {
                    options
                        .cell_layouts
                        .entry(column)
                        .or_default()
                        .apply(layout);
                }
            }
            0xd62b if record.len() == 5 && matches!(record[4], 0 | 1 | 3) => {
                options
                    .vertical_merges
                    .insert(usize::from(record[3]), record[4]);
            }
            0x5624 | 0x5625 => {
                for column in usize::from(record[2])..usize::from(record[3]).min(63) {
                    let merge = if opcode == 0x5625 {
                        0
                    } else if column == usize::from(record[2]) {
                        2
                    } else {
                        1
                    };
                    options.horizontal_merges.insert(column, merge);
                }
            }
            0xd620 | 0xd62f if record.len() == if opcode == 0xd620 { 10 } else { 14 } => {
                options.border_changes.push(CellBorderChange {
                    first: usize::from(record[3]),
                    end: usize::from(record[4]),
                    edges: record[5],
                    border: record[6..].to_vec(),
                });
            }
            HUGE_PAPX | TABLE_PROPS => {
                *budget = budget.checked_sub(1).ok_or(INVALID)?;
                resolve_options(prc(data, record)?, data, budget, options)?;
            }
            TABS_PAPX | TABS_CLOSE => options
                .tabs
                .push(TabChange::read(record, opcode == TABS_CLOSE)?),
            ALIGN | LOGICAL_ALIGN => {
                if record[2] <= 9 {
                    options.values[7] = Some(
                        u32::from(record[2]) | if opcode == LOGICAL_ALIGN { LOGICAL } else { 0 },
                    );
                }
            }
            OUTLINE => {
                if record[2] <= 9 {
                    options.values[OUTLINE_INDEX] = Some(u32::from(record[2]));
                }
            }
            BIDI => options.values[DIRECTION] = Some(u32::from(record[2] != 0)),
            LEFT_CHARS | RIGHT_CHARS | FIRST_CHARS => {
                let index = match opcode {
                    LEFT_CHARS => 18,
                    RIGHT_CHARS => 19,
                    _ => 20,
                };
                options.values[index] = Some(u32::from(u16at(record, 2)?));
            }
            LEFT | RIGHT | FIRST | LOGICAL_LEFT | LOGICAL_RIGHT | LOGICAL_FIRST => {
                let index = match opcode {
                    LEFT | LOGICAL_LEFT => 15,
                    RIGHT | LOGICAL_RIGHT => 16,
                    _ => 17,
                };
                let raw = u16at(record, 2)?;
                if u32::from((raw as i16).unsigned_abs()) <= MAX_SPACING {
                    let flag = if matches!(opcode, LOGICAL_LEFT | LOGICAL_RIGHT) {
                        LOGICAL_INDENT
                    } else {
                        0
                    };
                    options.values[index] = Some(u32::from(raw) | flag);
                }
            }
            BEFORE | AFTER => {
                let amount = u32::from(u16at(record, 2)?);
                if amount <= MAX_SPACING {
                    options.values[if opcode == BEFORE { 8 } else { 9 }] = Some(amount);
                }
            }
            LINE => {
                let raw = u32at(record, 2)?;
                if u32::from((raw as i16).unsigned_abs()) <= MAX_SPACING && raw >> 16 <= 1 {
                    options.values[12] = Some(raw);
                }
            }
            BEFORE_LINES | AFTER_LINES => {
                let amount = u16at(record, 2)? as i16;
                if (-20..=MAX_SPACING as i16).contains(&amount) {
                    options.values[if opcode == BEFORE_LINES { 13 } else { 14 }] =
                        Some(amount.max(0) as u32);
                }
            }
            _ => {
                if let Some(i) = OPTIONS.iter().position(|&option| option == opcode) {
                    options.values[i] = Some(u32::from(record[2] != 0));
                }
            }
        }
        Ok(())
    })
}

pub(super) fn piece_options(prm: u16, groups: &[&[u8]], data: &[u8]) -> Result<PieceOptions> {
    let mut values = PieceOptions::default();
    if prm & 1 != 0 {
        let group = groups.get(usize::from(prm >> 1)).ok_or(INVALID)?;
        resolve_options(group, data, &mut 64, &mut values)?;
    } else {
        if let Some(opcode) = simple_paragraph_opcode(prm) {
            let value = u32::from(prm >> 8);
            if opcode == LOGICAL_ALIGN {
                values.values[7] = (value <= 9).then_some(value | LOGICAL);
            } else if opcode == OUTLINE {
                values.values[OUTLINE_INDEX] = (value <= 9).then_some(value);
            } else if opcode == IN_TABLE {
                values.in_table = Some(value != 0);
            } else if opcode == ROW_MARK {
                values.row_mark = Some(value != 0);
            } else {
                let index = OPTIONS.iter().position(|&option| option == opcode).unwrap();
                values.values[index] = Some(u32::from(value != 0));
            }
        }
    }
    Ok(values)
}

fn simple_paragraph_opcode(prm: u16) -> Option<u16> {
    Some(match (prm >> 1) & 0x7f {
        0x05 => LOGICAL_ALIGN,
        0x07 => 0x2405,
        0x08 => 0x2406,
        0x09 => 0x2407,
        0x0e => 0x240c,
        0x18 => IN_TABLE,
        0x19 => ROW_MARK,
        0x33 => 0x2431,
        0x35 => KINSOKU,
        0x36 => WORD_WRAP,
        0x78 => OUTLINE,
        _ => return None,
    })
}

#[test]
fn doc_row_mark_resolves_direct_and_piece_flags() {
    let properties = ParagraphProperties {
        paragraphs: vec![EffectiveParagraph {
            range: 20..30,
            style: EffectiveStyle::default(),
            style_index: 0,
            in_table: Some(true),
            row_mark: Some(true),
            table_edges: None,
            row_borders: None,
            cell_borders: Vec::new(),
            border_changes: Vec::new(),
            vertical_merges: BTreeMap::new(),
            horizontal_merges: BTreeMap::new(),
            row_layout: TableRowLayout::default(),
            cell_layouts: BTreeMap::new(),
        }],
        normal: EffectiveStyle::default(),
        styles: Vec::new(),
    };
    let is_row = |fc, piece| ParagraphProperties::is_table_row_mark(Some(&properties), fc, piece);
    assert!(is_row(20, None));
    assert!(!is_row(30, None));

    let clear_row = piece_options(0x19 << 1, &[], &[]).unwrap();
    assert!(!is_row(20, Some(&clear_row)));
    let group = [0x16, 0x24, 1, 0x17, 0x24, 1];
    let set_row = piece_options(1, &[&group], &[]).unwrap();
    assert!(is_row(30, Some(&set_row)));
}

pub(super) fn conflicting_piece_options(
    prm: u16,
    groups: &[&[u8]],
    data: &[u8],
    changes: &Overrides,
) -> Result<Overrides> {
    let existing = piece_options(prm, groups, data)?;
    let values = changes
        .values
        .iter()
        .copied()
        .filter(|&(opcode, desired)| {
            let current = match opcode {
                0x9407 => existing
                    .row_layout
                    .height
                    .map(|height| u32::from(height as u16)),
                0x3404 => existing.row_layout.header.map(u32::from),
                0x3466 => existing.row_layout.cant_split.map(u32::from),
                0x548a => existing.row_layout.placement.alignment.map(u32::from),
                0x3615 => existing.row_layout.placement.autofit.map(u32::from),
                BIDI => existing.values[DIRECTION],
                _ => existing.values[OPTIONS.iter().position(|&option| option == opcode).unwrap()],
            };
            current.is_some_and(|value| value != desired)
        })
        .collect();
    let tabs = if existing.tabs.is_empty() {
        Vec::new()
    } else {
        changes.tabs.clone()
    };
    let table_cells = if existing.cell_layouts.is_empty()
        && existing.border_changes.is_empty()
        && existing.row_layout.placement.indent.is_none()
        && existing.row_layout.placement.width.is_none()
    {
        Vec::new()
    } else {
        changes.table_cells.clone()
    };
    Ok(Overrides {
        values,
        tabs,
        table_cells,
    })
}

pub(super) fn updated_piece_group(
    prm: u16,
    groups: &[&[u8]],
    changes: &Overrides,
) -> Result<Vec<u8>> {
    let mut updated = Vec::new();
    if prm & 1 != 0 {
        let group = groups.get(usize::from(prm >> 1)).ok_or(INVALID)?;
        replace_options(group, changes, &mut updated)?;
    } else {
        let opcode = simple_paragraph_opcode(prm).ok_or(INVALID)?;
        let mut record = opcode.to_le_bytes().to_vec();
        record.push((prm >> 8) as u8);
        replace_options(&record, changes, &mut updated)?;
    }
    if updated.len() > MAX_PRC {
        return Err(INVALID.into());
    }
    Ok(updated)
}

fn replace_options(properties: &[u8], changes: &Overrides, output: &mut Vec<u8>) -> Result<()> {
    records(properties, |opcode, record| {
        if !changes.values.iter().any(|&(changed, _)| {
            changed == opcode
                || matches!(
                    (changed, opcode),
                    (ALIGN, LOGICAL_ALIGN)
                        | (LEFT, LOGICAL_LEFT)
                        | (RIGHT, LOGICAL_RIGHT)
                        | (FIRST, LOGICAL_FIRST)
                )
        }) {
            output.extend_from_slice(record);
        }
        Ok(())
    })?;
    for &(opcode, value) in &changes.values {
        if value == ABSENT {
            continue;
        }
        output.extend(opcode.to_le_bytes());
        let width = match opcode {
            LINE => 4,
            BEFORE | AFTER | BEFORE_LINES | AFTER_LINES | LEFT | RIGHT | FIRST | LEFT_CHARS
            | RIGHT_CHARS | FIRST_CHARS | 0x9407 | 0x548a => 2,
            _ => 1,
        };
        output.extend_from_slice(&value.to_le_bytes()[..width]);
    }
    output.extend_from_slice(&changes.tabs);
    output.extend_from_slice(&changes.table_cells);
    Ok(())
}

fn pack(entries: &[Entry]) -> Option<[u8; 512]> {
    let mut page = [0; 512];
    let index = (entries.len() + 1) * 4;
    let floor = index + entries.len() * 13;
    let mut tail = 511_usize;
    for (i, entry) in entries.iter().enumerate() {
        page[i * 4..i * 4 + 4].copy_from_slice(&(entry.range.start as u32).to_le_bytes());
        let offset = index + i * 13;
        page[offset..offset + 13].copy_from_slice(&entry.bx);
        if entry.properties.is_empty() {
            continue;
        }
        let len = entry.properties.len();
        let prefix = if len.is_multiple_of(2) { 2 } else { 1 };
        tail = tail.checked_sub(len + prefix)? & !1;
        if tail < floor {
            return None;
        }
        if prefix == 2 {
            page[tail + 1] = (len / 2) as u8;
        } else {
            page[tail] = len.div_ceil(2) as u8;
        }
        page[tail + prefix..tail + prefix + len].copy_from_slice(&entry.properties);
        page[offset] = (tail / 2) as u8;
    }
    page[index - 4..index].copy_from_slice(&(entries.last()?.range.end as u32).to_le_bytes());
    page[511] = entries.len() as u8;
    Some(page)
}

fn external_properties(group: &[u8], data: &mut Vec<u8>) -> Result<Vec<u8>> {
    if !(10..=MAX_PRC).contains(&group.len())
        || data.len() + group.len() + 2 > LEGACY_STREAM_LIMIT as usize
    {
        return Err(INVALID.into());
    }
    let mut pointer = vec![0, 0];
    pointer.extend(HUGE_PAPX.to_le_bytes());
    pointer.extend((data.len() as u32).to_le_bytes());
    // The original group can still be referenced by other paragraphs.
    data.extend((group.len() as u16).to_le_bytes());
    data.extend_from_slice(group);
    Ok(pointer)
}

fn apply_edits(
    entries: &mut [Entry],
    edits: &[(usize, Overrides)],
    data: &mut Vec<u8>,
) -> Result<usize> {
    let mut matched = 0;
    for entry in entries {
        let first = edits.partition_point(|(fc, _)| *fc < entry.range.start);
        let Some((_, changes)) = edits.get(first).filter(|(fc, _)| entry.range.contains(fc)) else {
            continue;
        };
        if edits
            .get(first + 1)
            .is_some_and(|(fc, _)| entry.range.contains(fc))
        {
            return Err(INVALID.into());
        }
        let mut updated = entry.properties.get(..2).unwrap_or(&[0, 0]).to_vec();
        let properties = entry.properties.get(2..).unwrap_or_default();
        if properties.starts_with(&HUGE_PAPX.to_le_bytes()) {
            if properties.len() != 6 || updated != [0, 0] {
                return Err(INVALID.into());
            }
            let mut group = Vec::new();
            replace_options(prc(data, properties)?, changes, &mut group)?;
            if group.len() < 10 {
                updated.extend(group);
            } else {
                updated = external_properties(&group, data)?;
            }
        } else {
            replace_options(properties, changes, &mut updated)?;
        }
        entry.properties = updated;
        if pack(std::slice::from_ref(entry)).is_none() {
            if entry.properties[..2] != [0, 0] {
                return Err("外部領域に移せない段落スタイルです。DOCX で保存してください。".into());
            }
            entry.properties = external_properties(&entry.properties[2..], data)?;
        }
        matched += 1;
    }
    Ok(matched)
}

fn append_pages(
    word: &mut Vec<u8>,
    positions: &mut Vec<u32>,
    pages: &mut Vec<u32>,
    mut pending: &[Entry],
) -> Result<()> {
    while !pending.is_empty() {
        let (length, page) = (1..=pending.len().min(29))
            .rev()
            .find_map(|length| pack(&pending[..length]).map(|page| (length, page)))
            .ok_or(INVALID)?;
        let aligned = word.len().next_multiple_of(512);
        let pn = u32::try_from(aligned / 512).map_err(|_| INVALID)?;
        if pn > 0x003f_ffff {
            return Err(INVALID.into());
        }
        word.resize(aligned, 0);
        word.extend(page);
        positions.push(pending[0].range.start as u32);
        pages.push(pn);
        pending = &pending[length..];
    }
    Ok(())
}

pub(super) struct InitialParagraphMark {
    pub unit: u16,
    pub in_table: bool,
    pub covered_cells: usize,
    pub row: Option<Vec<u8>>,
}

pub(super) fn append_initial_paragraph_table(
    word: &mut Vec<u8>,
    table: &mut Vec<u8>,
    pair: usize,
    text_offset: usize,
    paragraphs: &[Paragraph],
    marks: &[InitialParagraphMark],
    data: &mut Vec<u8>,
) -> Result<()> {
    const PARAGRAPHS_PER_PAGE: usize = 20;
    let mut entries = Vec::with_capacity(PARAGRAPHS_PER_PAGE);
    let mut positions = Vec::new();
    let mut pages = Vec::new();
    let mut start = text_offset;
    for (index, paragraph) in paragraphs.iter().enumerate() {
        let end = start + (paragraph.text.encode_utf16().count() + 1) * 2;
        let mut base = Paragraph {
            text: String::new(),
            style: Style::default(),
            format: ParagraphFormat::default(),
            page_break_before: false,
        };
        set_options(&mut base, DEFAULT_OPTIONS);
        let changes = stage_options(&mut base, paragraph)?;
        let mut properties = Vec::new();
        let mark = marks.get(index);
        if !changes.is_empty() || mark.is_some_and(|mark| mark.in_table) {
            properties.extend([0, 0]); // Normal style index.
            replace_options(&[], &changes, &mut properties)?;
            if mark.is_some_and(|mark| mark.in_table) {
                properties.extend([0x16, 0x24, 1]);
            }
        }
        entries.push(Entry {
            range: start..end,
            bx: [0; 13],
            properties,
        });
        start = end;
        for _ in 0..mark.map_or(0, |mark| mark.covered_cells) {
            entries.push(Entry {
                range: start..start + 2,
                bx: [0; 13],
                properties: vec![0, 0, 0x16, 0x24, 1],
            });
            start += 2;
        }
        if let Some(records) = mark.and_then(|mark| mark.row.as_ref()) {
            let mut properties = vec![0, 0, 0x16, 0x24, 1, 0x17, 0x24, 1];
            properties.extend_from_slice(records);
            let mut entry = Entry {
                range: start..start + 2,
                bx: [0; 13],
                properties,
            };
            if pack(std::slice::from_ref(&entry)).is_none() {
                entry.properties = external_properties(&entry.properties[2..], data)?;
            }
            entries.push(entry);
            start += 2;
        }
        if entries.len() >= PARAGRAPHS_PER_PAGE {
            append_pages(word, &mut positions, &mut pages, &entries)?;
            entries.clear();
        }
    }
    append_pages(word, &mut positions, &mut pages, &entries)?;
    if pages.is_empty() || word.len() > LEGACY_STREAM_LIMIT as usize {
        return Err(INVALID.into());
    }
    store_page_table(word, table, pair, positions, pages, start as u32)
}

pub(super) fn relocate(
    word: &mut Vec<u8>,
    bytes: &mut Vec<u8>,
    fib: usize,
    new_start: usize,
    paragraphs: impl FnOnce() -> Result<Vec<(usize, usize)>>,
) -> Result<()> {
    let pair = fib + 2 + 13 * 8;
    let Some(plc) = table(word, bytes, pair)? else {
        return Ok(());
    };
    let count = (plc.len() - 4) / 8;
    let mut entries = Vec::new();
    for index in 0..count {
        let pn = u32at(plc, (count + 1 + index) * 4)?;
        let page = read_page(word, pn)?;
        if page[0].range.start != u32at(plc, index * 4)? as usize
            || page.last().ok_or(INVALID)?.range.end != u32at(plc, (index + 1) * 4)? as usize
        {
            return Err(INVALID.into());
        }
        entries.extend(page);
    }
    let mut relocated = Vec::new();
    let mut start = new_start;
    for (old_end, new_end) in paragraphs()? {
        let index = entries
            .binary_search_by_key(&old_end, |entry| entry.range.end)
            .map_err(|_| INVALID)?;
        let entry = &entries[index];
        if new_end <= start {
            return Err(INVALID.into());
        }
        relocated.push(Entry {
            range: start..new_end,
            bx: entry.bx,
            properties: entry.properties.clone(),
        });
        start = new_end;
    }
    let mut positions = Vec::new();
    let mut pages = Vec::new();
    append_pages(word, &mut positions, &mut pages, &relocated)?;
    store_page_table(word, bytes, pair, positions, pages, start as u32)
}

fn store_page_table(
    word: &mut [u8],
    bytes: &mut Vec<u8>,
    pair: usize,
    mut positions: Vec<u32>,
    pages: Vec<u32>,
    last: u32,
) -> Result<()> {
    positions.push(last);
    let offset = u32::try_from(bytes.len()).map_err(|_| INVALID)?;
    let size = u32::try_from((positions.len() + pages.len()) * 4).map_err(|_| INVALID)?;
    bytes.extend(
        positions
            .into_iter()
            .chain(pages)
            .flat_map(u32::to_le_bytes),
    );
    word[pair..pair + 4].copy_from_slice(&offset.to_le_bytes());
    word[pair + 4..pair + 8].copy_from_slice(&size.to_le_bytes());
    Ok(())
}

pub(super) fn rewrite(
    word: &mut Vec<u8>,
    bytes: &mut Vec<u8>,
    fib: usize,
    edits: &[(usize, Overrides)],
    boundaries: &[usize],
    data: &mut Vec<u8>,
) -> Result<()> {
    if edits.is_empty() {
        return Ok(());
    }
    let (_, lw, _, _) = doc_fib(word)?;
    let pair = fib + 2 + 13 * 8;
    let mut positions = Vec::new();
    let mut pages = Vec::new();
    let mut matched = 0;
    let last = if let Some(plc) = table(word, bytes, pair)? {
        let count = (plc.len() - 4) / 8;
        for i in 0..count {
            let start = u32at(plc, i * 4)?;
            let end = u32at(plc, (i + 1) * 4)?;
            if start >= end {
                return Err(INVALID.into());
            }
            let pn = u32at(plc, (count + 1 + i) * 4)?;
            let first = edits.partition_point(|(fc, _)| *fc < start as usize);
            if edits.get(first).is_none_or(|(fc, _)| *fc >= end as usize) {
                positions.push(start);
                pages.push(pn);
                continue;
            }
            let mut entries = read_page(word, pn)?;
            if entries[0].range.start != start as usize
                || entries.last().unwrap().range.end != end as usize
            {
                return Err(INVALID.into());
            }
            matched += apply_edits(&mut entries, edits, data)?;
            append_pages(word, &mut positions, &mut pages, &entries)?;
        }
        u32at(plc, count * 4)?
    } else {
        let mut entries: Vec<_> = boundaries
            .windows(2)
            .map(|pair| Entry {
                range: pair[0]..pair[1],
                bx: [0; 13],
                properties: Vec::new(),
            })
            .collect();
        matched += apply_edits(&mut entries, edits, data)?;
        append_pages(word, &mut positions, &mut pages, &entries)?;
        u32::try_from(*boundaries.last().ok_or(INVALID)?).map_err(|_| INVALID)?
    };
    if matched != edits.len() {
        return Err(INVALID.into());
    }
    store_page_table(word, bytes, pair, positions, pages, last)?;
    let length = u32::try_from(word.len()).map_err(|_| INVALID)?;
    word[lw + 2..lw + 6].copy_from_slice(&length.to_le_bytes());
    Ok(())
}

pub(super) fn paragraph_marks(
    main: &[u16],
    range: Range<usize>,
    final_section: bool,
) -> impl Iterator<Item = usize> {
    let mut fields = DocFields::default();
    let marks = range
        .clone()
        .filter(move |&cp| fields.visible(main[cp].into()).is_some() && main[cp] == 13);
    let final_mark = if final_section {
        range.end.checked_sub(1).filter(|&cp| cp >= range.start)
    } else {
        Some(range.end)
    };
    marks.chain(final_mark)
}

#[derive(Clone)]
struct EffectiveStyle {
    values: Values,
    tabs: BTreeMap<i16, u8>,
}

impl Default for EffectiveStyle {
    fn default() -> Self {
        Self {
            values: DEFAULT_OPTIONS,
            tabs: BTreeMap::new(),
        }
    }
}

impl EffectiveStyle {
    fn apply(&mut self, overrides: PieceOptions) {
        for (value, source) in self.values.iter_mut().zip(overrides.values) {
            if let Some(source) = source {
                *value = source;
            }
        }
        for change in overrides.tabs {
            change.apply(&mut self.tabs);
        }
    }
}

struct StyleDefinition<'a> {
    parent: usize,
    name: String,
    properties: &'a [u8],
    character: &'a [u8],
    is_paragraph: bool,
}

fn paragraph_styles<'a>(
    word: &[u8],
    bytes: &'a [u8],
    fib_pairs: usize,
) -> Result<Vec<Option<StyleDefinition<'a>>>> {
    let offset = u32at(word, fib_pairs + 8)? as usize;
    let size = u32at(word, fib_pairs + 12)? as usize;
    if size == 0 {
        return Ok(Vec::new());
    }
    let sheet = bytes
        .get(offset..)
        .and_then(|bytes| bytes.get(..size))
        .ok_or(INVALID)?;
    let header_end = 2 + usize::from(u16at(sheet, 0)?);
    let header = sheet.get(2..header_end).ok_or(INVALID)?;
    let count = usize::from(u16at(header, 0)?);
    let base_len = usize::from(u16at(header, 2)?);
    if count > 4094 || base_len < 10 {
        return Err(INVALID.into());
    }
    let mut cursor = header_end;
    let mut styles = Vec::with_capacity(count);
    for _ in 0..count {
        let length = usize::from(u16at(sheet, cursor)?);
        cursor += 2;
        let style = sheet.get(cursor..cursor + length).ok_or(INVALID)?;
        cursor += length;
        if style.is_empty() {
            styles.push(None);
            continue;
        }
        let kind_parent = u16at(style, 2)?;
        let kind = kind_parent & 0xf;
        if !matches!(kind, 1 | 2) {
            styles.push(None);
            continue;
        }
        let name_len = usize::from(u16at(style, base_len)?);
        let upx = base_len + 4 + name_len * 2;
        let upx_size = usize::from(u16at(style, upx)?);
        let name = String::from_utf16_lossy(
            &style[base_len + 2..upx - 2]
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect::<Vec<_>>(),
        );
        let properties = style.get(upx + 2..upx + 2 + upx_size).ok_or(INVALID)?;
        let character = if kind == 1 {
            let chpx = (upx + 2 + upx_size).next_multiple_of(2);
            let size = usize::from(u16at(style, chpx)?);
            style.get(chpx + 2..chpx + 2 + size).ok_or(INVALID)?
        } else {
            properties
        };
        styles.push(Some(StyleDefinition {
            parent: usize::from(kind_parent >> 4),
            name: name.split(',').next().unwrap_or_default().to_owned(),
            properties: if kind == 2 || properties.is_empty() {
                &[]
            } else {
                properties.get(2..).ok_or(INVALID)?
            },
            character,
            is_paragraph: kind == 1,
        }));
    }
    Ok(styles)
}

fn effective_style(
    index: usize,
    styles: &[Option<StyleDefinition<'_>>],
    data: &[u8],
    cache: &mut BTreeMap<usize, EffectiveStyle>,
) -> Result<EffectiveStyle> {
    let mut cursor = index;
    let mut chain = Vec::new();
    let mut effective = loop {
        if let Some(style) = cache.get(&cursor) {
            break style.clone();
        }
        let Some(definition) = styles.get(cursor).and_then(Option::as_ref) else {
            break EffectiveStyle::default();
        };
        if chain.contains(&cursor) {
            return Err(INVALID.into());
        }
        chain.push(cursor);
        cursor = definition.parent;
    };
    for index in chain.into_iter().rev() {
        let definition = styles[index].as_ref().ok_or(INVALID)?;
        let mut overrides = PieceOptions::default();
        resolve_options(definition.properties, data, &mut 64, &mut overrides)?;
        effective.apply(overrides);
        cache.insert(index, effective.clone());
    }
    Ok(effective)
}

struct EffectiveParagraph {
    range: Range<usize>,
    style: EffectiveStyle,
    style_index: usize,
    in_table: Option<bool>,
    row_mark: Option<bool>,
    table_edges: Option<Vec<i16>>,
    row_borders: Option<Vec<u8>>,
    cell_borders: Vec<[[u8; 4]; 4]>,
    border_changes: Vec<CellBorderChange>,
    vertical_merges: BTreeMap<usize, u8>,
    horizontal_merges: BTreeMap<usize, u8>,
    row_layout: TableRowLayout,
    cell_layouts: BTreeMap<usize, TableCellLayout>,
}

struct ExportStyle {
    parent: usize,
    name: String,
    paragraph: Paragraph,
    character: super::doc_character_grid::RunProperties,
    is_paragraph: bool,
}

pub(super) struct ParagraphProperties {
    paragraphs: Vec<EffectiveParagraph>,
    normal: EffectiveStyle,
    styles: Vec<Option<ExportStyle>>,
}

impl ParagraphProperties {
    pub(super) fn style_id(index: usize) -> String {
        format!("LegacyDocStyle{index}")
    }

    pub(super) fn has_styles(&self) -> bool {
        self.styles.iter().any(Option::is_some)
    }

    pub(super) fn has_character_formatting(&self) -> bool {
        self.styles.iter().flatten().any(|style| {
            !style.is_paragraph
                || style.character != super::doc_character_grid::RunProperties::default()
        })
    }

    pub(super) fn is_character_style(&self, index: usize) -> bool {
        self.styles
            .get(index)
            .and_then(Option::as_ref)
            .is_some_and(|style| !style.is_paragraph)
    }

    pub(super) fn project_styles(
        &self,
        package: &mut Package,
        body: &mut Element,
        doc: &Document,
        fonts: &super::doc_character_grid::FontTable,
    ) -> Result<()> {
        use super::super::word_headers::{add_relation, content_type, relationships};
        const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
        let mut styles = Element::new("w:styles").with("xmlns:w", W);
        if self.has_character_formatting() && fonts.has_defaults() {
            let mut defaults = styles.new_child("docDefaults");
            let mut run_default = defaults.new_child("rPrDefault");
            if let Some(properties) =
                super::doc_character_grid::RunProperties::default().style_xml(fonts, true)?
            {
                run_default.push(properties);
                defaults.push(run_default);
                styles.push(defaults);
            }
        }
        let default = Paragraph {
            text: String::new(),
            format: ParagraphFormat::default(),
            style: Style::default(),
            page_break_before: false,
        };
        let mut inherited = BTreeMap::new();
        for (index, entry) in self.styles.iter().enumerate() {
            let Some(entry) = entry else { continue };
            let id = Self::style_id(index);
            let mut style = styles
                .new_child("style")
                .with(
                    "w:type",
                    if entry.is_paragraph {
                        "paragraph"
                    } else {
                        "character"
                    },
                )
                .with("w:styleId", &id);
            if index == 0 && entry.is_paragraph {
                style.set("w:default", "1");
            }
            style.push(style.new_child("name").with("w:val", &entry.name));
            let parent = self
                .styles
                .get(entry.parent)
                .and_then(Option::as_ref)
                .filter(|parent| parent.is_paragraph == entry.is_paragraph);
            if parent.is_some() {
                style.push(
                    style
                        .new_child("basedOn")
                        .with("w:val", &Self::style_id(entry.parent)),
                );
            }
            if entry.is_paragraph {
                let properties = docx::projected_paragraph_properties(
                    &entry.paragraph,
                    parent.map_or(&default, |p| &p.paragraph),
                    None,
                );
                if !properties.children.is_empty() {
                    style.push(properties);
                }
                inherited.insert(id, &entry.paragraph);
            }
            if let Some(properties) = entry.character.style_xml(fonts, false)? {
                style.push(properties);
            }
            styles.push(style);
        }
        let Content::Text(paragraphs) = &doc.content else {
            return Err(INVALID.into());
        };
        for (element, paragraph) in body
            .elements_mut()
            .filter(|e| e.local() == "p")
            .zip(paragraphs)
        {
            let Some(id) = &paragraph.format.paragraph_style_id else {
                continue;
            };
            let Some(base) = inherited.get(id) else {
                continue;
            };
            let mut properties = docx::projected_paragraph_properties(paragraph, base, Some(id));
            if let Some(mark) = element
                .child_ns("pPr", W)
                .and_then(|p| p.child_ns("rPr", W))
            {
                properties.push(mark.clone());
                docx::order_paragraph_properties(&mut properties);
            }
            element.remove_ns("pPr", W);
            element.children.insert(0, Node::Element(properties));
        }
        let path = "word/styles.xml";
        package.put(path, &styles);
        content_type(package, path, "styles")?;
        let mut rels = relationships(package)?;
        add_relation(&mut rels, "styles", path);
        package.put("word/_rels/document.xml.rels", &rels);
        Ok(())
    }
    fn at(&self, fc: usize) -> Option<&EffectiveParagraph> {
        let index = self
            .paragraphs
            .partition_point(|entry| entry.range.end <= fc);
        self.paragraphs
            .get(index)
            .filter(|entry| entry.range.contains(&fc))
    }

    pub(super) fn table_borders<'a>(
        properties: Option<&'a Self>,
        fc: usize,
        piece: &'a PieceOptions,
    ) -> (
        Option<&'a [u8]>,
        &'a [[[u8; 4]; 4]],
        impl Iterator<Item = &'a CellBorderChange>,
    ) {
        let direct = properties.and_then(|properties| properties.at(fc));
        let row = piece
            .row_borders
            .as_deref()
            .or_else(|| direct?.row_borders.as_deref());
        let cells = if piece.table_edges.is_some() {
            piece.cell_borders.as_slice()
        } else {
            direct
                .map(|entry| entry.cell_borders.as_slice())
                .unwrap_or_default()
        };
        let direct_changes = direct
            .filter(|_| piece.table_edges.is_none())
            .into_iter()
            .flat_map(|entry| &entry.border_changes);
        (row, cells, direct_changes.chain(&piece.border_changes))
    }

    pub(super) fn table_vertical_merges(
        properties: Option<&Self>,
        fc: usize,
        piece: &PieceOptions,
    ) -> BTreeMap<usize, u8> {
        let mut merges = if piece.table_edges.is_none() {
            properties
                .and_then(|properties| properties.at(fc))
                .map(|entry| entry.vertical_merges.clone())
                .unwrap_or_default()
        } else {
            BTreeMap::new()
        };
        merges.extend(
            piece
                .vertical_merges
                .iter()
                .map(|(&column, &merge)| (column, merge)),
        );
        merges
    }

    pub(super) fn table_horizontal_merges(
        properties: Option<&Self>,
        fc: usize,
        piece: &PieceOptions,
    ) -> BTreeMap<usize, u8> {
        let mut merges = if piece.table_edges.is_none() {
            properties
                .and_then(|properties| properties.at(fc))
                .map(|entry| entry.horizontal_merges.clone())
                .unwrap_or_default()
        } else {
            BTreeMap::new()
        };
        merges.extend(
            piece
                .horizontal_merges
                .iter()
                .map(|(&column, &merge)| (column, merge)),
        );
        merges
    }

    pub(super) fn table_row_layout(
        properties: Option<&Self>,
        fc: usize,
        piece: &PieceOptions,
    ) -> TableRowLayout {
        properties
            .and_then(|properties| properties.at(fc))
            .map(|entry| entry.row_layout)
            .unwrap_or_default()
            .apply(piece.row_layout)
    }

    pub(super) fn table_cell_layouts(
        properties: Option<&Self>,
        fc: usize,
        piece: &PieceOptions,
    ) -> BTreeMap<usize, TableCellLayout> {
        let mut layouts = if piece.table_edges.is_none() {
            properties
                .and_then(|properties| properties.at(fc))
                .map(|entry| entry.cell_layouts.clone())
                .unwrap_or_default()
        } else {
            BTreeMap::new()
        };
        for (&column, &layout) in &piece.cell_layouts {
            layouts.entry(column).or_default().apply(layout);
        }
        layouts
    }

    fn style_at(&self, fc: usize) -> &EffectiveStyle {
        self.at(fc).map_or(&self.normal, |entry| &entry.style)
    }

    pub(super) fn is_table_row_mark(
        properties: Option<&Self>,
        fc: usize,
        piece: Option<&PieceOptions>,
    ) -> bool {
        let direct = properties.and_then(|properties| properties.at(fc));
        let in_table = piece
            .and_then(|piece| piece.in_table)
            .or_else(|| direct.and_then(|entry| entry.in_table));
        let row_mark = piece
            .and_then(|piece| piece.row_mark)
            .or_else(|| direct.and_then(|entry| entry.row_mark));
        in_table != Some(false) && row_mark == Some(true)
    }

    pub(super) fn table_edges<'a>(
        properties: Option<&'a Self>,
        fc: usize,
        piece: &'a PieceOptions,
    ) -> Option<&'a [i16]> {
        piece.table_edges.as_deref().or_else(|| {
            properties
                .and_then(|properties| properties.at(fc))?
                .table_edges
                .as_deref()
        })
    }

    pub(super) fn is_in_table(properties: Option<&Self>, fc: usize, piece: &PieceOptions) -> bool {
        piece
            .in_table
            .or_else(|| {
                properties
                    .and_then(|properties| properties.at(fc))?
                    .in_table
            })
            .unwrap_or_default()
    }

    pub(super) fn read(word: &[u8], bytes: &[u8], data: &[u8], fib_pairs: usize) -> Result<Self> {
        let styles = paragraph_styles(word, bytes, fib_pairs)?;
        let mut cache = BTreeMap::new();
        let normal = effective_style(0, &styles, data, &mut cache)?;
        let export = styles
            .iter()
            .enumerate()
            .map(|(index, definition)| {
                let Some(definition) = definition else {
                    return Ok(None);
                };
                let effective = effective_style(index, &styles, data, &mut cache)?;
                let mut paragraph = Paragraph {
                    text: String::new(),
                    format: ParagraphFormat::default(),
                    style: Style::default(),
                    page_break_before: false,
                };
                set_options(&mut paragraph, effective.values);
                paragraph.format.tabs = effective
                    .tabs
                    .into_iter()
                    .filter_map(|(position, descriptor)| tab_stop(position, descriptor))
                    .collect();
                Ok(Some(ExportStyle {
                    parent: definition.parent,
                    name: definition.name.clone(),
                    paragraph,
                    character: super::doc_character_grid::RunProperties::read(
                        definition.character,
                    )?,
                    is_paragraph: definition.is_paragraph,
                }))
            })
            .collect::<Result<Vec<_>>>()?;
        let Some(plc) = table(word, bytes, fib_pairs + 13 * 8)? else {
            return Ok(Self {
                paragraphs: Vec::new(),
                normal,
                styles: export,
            });
        };
        let pages = (plc.len() - 4) / 8;
        let mut nondefault = Vec::new();
        for i in 0..pages {
            let pn = u32at(plc, (pages + 1 + i) * 4)?;
            for entry in read_page(word, pn)? {
                let index = if entry.properties.is_empty() {
                    0
                } else {
                    usize::from(u16at(&entry.properties, 0)?)
                };
                let mut style = effective_style(index, &styles, data, &mut cache)?;
                let mut overrides = PieceOptions::default();
                let mut remaining_references = 64;
                resolve_options(
                    entry.properties.get(2..).unwrap_or_default(),
                    data,
                    &mut remaining_references,
                    &mut overrides,
                )?;
                let mut overrides = overrides;
                let (in_table, row_mark) = (overrides.in_table, overrides.row_mark);
                let table_edges = overrides.table_edges.take();
                let row_borders = overrides.row_borders.take();
                let cell_borders = std::mem::take(&mut overrides.cell_borders);
                let border_changes = std::mem::take(&mut overrides.border_changes);
                let vertical_merges = std::mem::take(&mut overrides.vertical_merges);
                let horizontal_merges = std::mem::take(&mut overrides.horizontal_merges);
                let row_layout = overrides.row_layout;
                let cell_layouts = std::mem::take(&mut overrides.cell_layouts);
                style.apply(overrides);
                if index != 0
                    || style.values != normal.values
                    || style.tabs != normal.tabs
                    || in_table.is_some()
                    || row_mark.is_some()
                    || table_edges.is_some()
                    || row_borders.is_some()
                    || !border_changes.is_empty()
                    || !vertical_merges.is_empty()
                    || !horizontal_merges.is_empty()
                    || row_layout != TableRowLayout::default()
                    || !cell_layouts.is_empty()
                {
                    nondefault.push(EffectiveParagraph {
                        range: entry.range,
                        style,
                        style_index: index,
                        in_table,
                        row_mark,
                        table_edges,
                        row_borders,
                        cell_borders,
                        border_changes,
                        vertical_merges,
                        horizontal_merges,
                        row_layout,
                        cell_layouts,
                    });
                }
            }
        }
        nondefault.sort_unstable_by_key(|entry| entry.range.start);
        if nondefault
            .windows(2)
            .any(|pair| pair[0].range.end > pair[1].range.start)
        {
            return Err(INVALID.into());
        }
        Ok(Self {
            paragraphs: nondefault,
            normal,
            styles: export,
        })
    }

    pub(super) fn apply<'a>(
        properties: Option<&Self>,
        main: &[u16],
        range: Range<usize>,
        final_section: bool,
        paragraphs: &mut [Paragraph],
        locate: impl Fn(usize) -> Option<(usize, &'a PieceOptions)>,
    ) {
        for (paragraph, cp) in
            paragraphs
                .iter_mut()
                .zip(paragraph_marks(main, range, final_section))
        {
            if let Some((fc, overrides)) = locate(cp) {
                let base = properties.map(|properties| properties.style_at(fc));
                let index = properties
                    .and_then(|properties| properties.at(fc))
                    .map_or(0, |entry| entry.style_index);
                if let Some(properties) = properties {
                    if properties
                        .styles
                        .get(index)
                        .and_then(Option::as_ref)
                        .is_some_and(|style| style.is_paragraph)
                    {
                        paragraph.format.paragraph_style_id = Some(Self::style_id(index));
                    } else if properties.styles.first().is_some_and(Option::is_some) {
                        paragraph.format.paragraph_style_id = Some(Self::style_id(0));
                    }
                }
                let values = base.map_or(DEFAULT_OPTIONS, |entry| entry.values);
                set_options(
                    paragraph,
                    std::array::from_fn(|i| overrides.values[i].unwrap_or(values[i])),
                );
                if (1..=9).contains(&index) {
                    paragraph.format.outline_level = Some((index - 1) as u8);
                }
                if !overrides.tabs.is_empty() || base.is_some_and(|entry| !entry.tabs.is_empty()) {
                    let mut tabs = base.map_or_else(BTreeMap::new, |entry| entry.tabs.clone());
                    for change in &overrides.tabs {
                        change.apply(&mut tabs);
                    }
                    paragraph.format.tabs = tabs
                        .into_iter()
                        .filter_map(|(position, descriptor)| tab_stop(position, descriptor))
                        .collect();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Vec<u8>, Vec<u8>) {
        let mut word = vec![0; 1536];
        word[..2].copy_from_slice(&0xa5ec_u16.to_le_bytes());
        word[34..36].copy_from_slice(&22_u16.to_le_bytes());
        word[124..126].copy_from_slice(&34_u16.to_le_bytes());
        let first = b"A\x13hidden\r\x14B\x15";
        let second: Vec<_> = "甲\r乙\r".encode_utf16().collect();
        let count = (first.len() + second.len()) as u32;
        word[48..52].copy_from_slice(&count.to_le_bytes());
        word[512..512 + first.len()].copy_from_slice(first);
        for (i, unit) in second.iter().enumerate() {
            word[768 + i * 2..770 + i * 2].copy_from_slice(&unit.to_le_bytes());
        }
        let mut pieces: Vec<_> = [0_u32, first.len() as u32, count]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        for fc in [0x4000_0400_u32, 768] {
            pieces.extend([0, 0]);
            pieces.extend(fc.to_le_bytes());
            pieces.extend([0, 0]);
        }
        let mut table = vec![2];
        table.extend((pieces.len() as u32).to_le_bytes());
        table.extend(pieces);
        word[394..398].copy_from_slice(&(table.len() as u32).to_le_bytes());
        word[230..234].copy_from_slice(&(table.len() as u32).to_le_bytes());
        word[234..238].copy_from_slice(&12_u32.to_le_bytes());
        table.extend([512_u32, 776, 2].into_iter().flat_map(u32::to_le_bytes));
        let page = &mut word[1024..];
        for (i, fc) in [512_u32, 772, 776].into_iter().enumerate() {
            page[i * 4..i * 4 + 4].copy_from_slice(&fc.to_le_bytes());
        }
        page[12] = 250;
        page[500..510].copy_from_slice(&[0, 4, 0, 0, 0x05, 0x24, 1, 0x47, 0x24, 0]);
        page[511] = 2;
        (word, table)
    }

    #[test]
    fn doc_outline_projects_to_docx_and_pdf() {
        let (mut word, table) = fixture();
        let mut entries = read_page(&word, 2).unwrap();
        entries[1].properties = vec![0, 0, 0x40, 0x26, 2];
        word[1024..1536].copy_from_slice(&pack(&entries).unwrap());
        let doc = read_doc_streams(&word, &table, &[]).unwrap();
        let Content::Text(paragraphs) = &doc.content else {
            panic!()
        };
        assert_eq!(paragraphs[1].format.outline_level, Some(2));
        let mut engine = crate::layout::TextEngine::default();
        let pages = crate::layout::pages(&doc, &mut engine).unwrap();
        assert!(
            pages
                .iter()
                .flat_map(|page| &page.draws)
                .any(|draw| matches!(
                    draw, crate::layout::Draw::OutlineHeading { title, level: 2, .. } if title == "乙"
                ))
        );
        let projected = docx::write(&doc).unwrap();
        let reopened = docx::read(projected).unwrap();
        let Content::Text(paragraphs) = &reopened.content else {
            panic!()
        };
        assert_eq!(paragraphs[1].format.outline_level, Some(2));

        entries[1].properties = vec![1, 0, 0x40, 0x26, 9];
        word[1024..1536].copy_from_slice(&pack(&entries).unwrap());
        let doc = read_doc_streams(&word, &table, &[]).unwrap();
        let Content::Text(paragraphs) = &doc.content else {
            panic!()
        };
        assert_eq!(paragraphs[1].format.outline_level, Some(0));
        assert_eq!(
            piece_options(0x03f0, &[], &[]).unwrap().values[OUTLINE_INDEX],
            Some(3)
        );
    }

    #[test]
    fn legacy_paragraph_direction_survives_roundtrip_with_indents() {
        use std::io::Write;
        let (mut word, table) = fixture();
        let mut entries = read_page(&word, 2).unwrap();
        entries[1].properties = [
            0, 0, 0x41, 0x24, 1, // Right-to-left paragraph
            0x61, 0x24, 0, // Align to the leading edge
            0x0f, 0x84, 240, 0, // Left 12 pt
            0x0e, 0x84, 224, 1, // Right 24 pt
            0x56, 0x44, 100, 0, // One character on the leading side
        ]
        .into();
        word[1024..1536].copy_from_slice(&pack(&entries).unwrap());
        let path =
            std::env::temp_dir().join(format!("wxele-doc-direction-{}.doc", std::process::id()));
        let mut file = cfb::create(&path).unwrap();
        for (name, bytes) in [("/WordDocument", &word), ("/0Table", &table)] {
            file.create_stream(name).unwrap().write_all(bytes).unwrap();
        }
        file.flush().unwrap();
        drop(file);
        let result = (|| {
            let mut doc = super::super::super::open(&path)?;
            for (right_to_left, expected_sides, chars) in [
                (true, [12., 24.], [None, Some(1.)]),
                (false, [24., 12.], [Some(1.), None]),
                (true, [12., 24.], [None, Some(1.)]),
            ] {
                let Content::Text(paragraphs) = &mut doc.content else {
                    unreachable!()
                };
                paragraphs[1]
                    .format
                    .set_word_paragraph_direction(right_to_left);
                super::super::super::save(&mut doc, &path)?;
                doc = super::super::super::open(&path)?;
                let Content::Text(paragraphs) = &doc.content else {
                    unreachable!()
                };
                assert!(!paragraphs[0].format.word_right_to_left);
                let format = &paragraphs[1].format;
                assert_eq!(format.word_right_to_left, right_to_left);
                assert_eq!([format.indent.left, format.indent.right], expected_sides);
                assert_eq!([format.indent.left_chars, format.indent.right_chars], chars);
                assert_eq!(
                    format.alignment,
                    if right_to_left {
                        ParagraphAlignment::Right
                    } else {
                        ParagraphAlignment::Left
                    }
                );
            }
            Ok::<_, String>(())
        })();
        std::fs::remove_file(path).unwrap();
        result.unwrap();
    }

    #[test]
    fn legacy_paragraph_style_chain_resolves_before_direct_formatting() {
        let (mut word, mut table) = fixture();
        let mut sheet = vec![0; 20];
        sheet[0..2].copy_from_slice(&18_u16.to_le_bytes());
        sheet[2..4].copy_from_slice(&15_u16.to_le_bytes());
        sheet[4..6].copy_from_slice(&10_u16.to_le_bytes());
        let mut add_style = |id: u16, parent: u16, name: &str, properties: &[u8]| {
            let mut style = vec![0; 10];
            style[..2].copy_from_slice(&id.to_le_bytes());
            style[2..4].copy_from_slice(&((parent << 4) | 1).to_le_bytes());
            style[4..6].copy_from_slice(&2_u16.to_le_bytes());
            let name: Vec<_> = name.encode_utf16().collect();
            style.extend((name.len() as u16).to_le_bytes());
            style.extend(name.into_iter().flat_map(u16::to_le_bytes));
            style.extend([0, 0]);
            style.extend(((properties.len() + 2) as u16).to_le_bytes());
            style.extend(id.to_le_bytes());
            style.extend(properties);
            style.resize(style.len().next_multiple_of(2), 0);
            style.extend([0, 0]);
            let size = (style.len() as u16).to_le_bytes();
            style[6..8].copy_from_slice(&size);
            sheet.extend(size);
            sheet.extend(style);
        };
        add_style(0, 0xfff, "Normal", &[0x13, 0xa4, 240, 0]);
        add_style(
            1,
            0,
            "Heading 1",
            &[0x03, 0x24, 1, 0x07, 0x24, 1, 0x06, 0x24, 1],
        );
        sheet.extend([0; 26]);
        word[134..138].copy_from_slice(&(table.len() as u32).to_le_bytes());
        word[138..142].copy_from_slice(&(sheet.len() as u32).to_le_bytes());
        table.extend(&sheet);
        let mut entries = read_page(&word, 2).unwrap();
        entries[1].properties = vec![1, 0, 0x06, 0x24, 0];
        word[1024..1536].copy_from_slice(&pack(&entries).unwrap());

        let legacy = read_doc_streams(&word, &table, &[]).unwrap();
        let package = docx::write(&legacy).unwrap();
        let styles = package.get("word/styles.xml").unwrap();
        let heading = styles
            .elements()
            .find(|style| style.attr("w:styleId") == Some("LegacyDocStyle1"))
            .unwrap();
        assert_eq!(
            heading.child("name").unwrap().attr("w:val"),
            Some("Heading 1")
        );
        assert_eq!(
            heading.child("basedOn").unwrap().attr("w:val"),
            Some("LegacyDocStyle0")
        );
        let document = package.get("word/document.xml").unwrap();
        let second = document
            .child("body")
            .unwrap()
            .elements()
            .filter(|p| p.local() == "p")
            .nth(1)
            .unwrap();
        let direct = second.child("pPr").unwrap();
        assert!(direct.child("jc").is_none());
        assert!(direct.child("spacing").is_none());
        assert_eq!(direct.child("keepNext").unwrap().attr("w:val"), Some("0"));
        let doc = docx::read(package).unwrap();
        let Content::Text(paragraphs) = &doc.content else {
            panic!()
        };
        assert_eq!(paragraphs[0].format.before, 12.);
        assert_eq!(paragraphs[1].format.before, 12.);
        assert_eq!(paragraphs[1].format.alignment, ParagraphAlignment::Center);
        assert_eq!(
            paragraphs[1].format.paragraph_style_id.as_deref(),
            Some("LegacyDocStyle1")
        );
        assert!(paragraphs[1].page_break_before);
        assert!(!paragraphs[1].format.pagination.keep_next);
        let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
    }

    #[test]
    fn tab_delta_restores_only_the_retained_neighbor() {
        let stop = |position| TabStop {
            position,
            alignment: TabAlignment::Start,
            leader: None,
        };
        let before = [stop(100.), stop(101.), stop(150.)];
        let after = [stop(101.), stop(150.)];
        let delta = tab_records(&before, &after).unwrap();
        let change = TabChange::read(&delta, false).unwrap();
        assert_eq!(change.delete, [(2000, 25)]);
        assert_eq!(change.add, [(2020, 0)]);
        let mut original = BTreeMap::from([(2000, 0), (2020, 0), (3000, 0)]);
        change.apply(&mut original);
        assert_eq!(original, BTreeMap::from([(2020, 0), (3000, 0)]));
    }

    #[test]
    fn legacy_tabs_reach_docx_and_print_layout() {
        let (mut word, table) = fixture();
        let cached = word[512..530]
            .iter()
            .position(|&byte| byte == b'B')
            .unwrap();
        word[512 + cached] = b'\t';
        let baseline = read_doc_streams(&word, &table, &[]).unwrap();
        let mut entries = read_page(&word, 2).unwrap();
        let mut record = vec![0x0d, 0xc6, 17, 0, 5];
        for position in [1440_i16, 1800, 2200, 2600, 3000] {
            record.extend(position.to_le_bytes());
        }
        record.extend([8, 17, 26, 43, 4]);
        entries[0].properties.extend(record);
        word[1024..1536].copy_from_slice(&pack(&entries).unwrap());
        let legacy = read_doc_streams(&word, &table, &[]).unwrap();
        let doc = docx::read(docx::write(&legacy).unwrap()).unwrap();
        let Content::Text(paragraphs) = &doc.content else {
            panic!()
        };
        assert_eq!(doc.text(), "A\t甲\n乙");
        let tabs: Vec<_> = paragraphs[0]
            .format
            .tabs
            .iter()
            .map(|tab| (tab.position, tab.alignment, tab.leader))
            .collect();
        assert_eq!(
            tabs,
            [
                (72., TabAlignment::Start, Some(TabLeader::Dot)),
                (90., TabAlignment::Center, Some(TabLeader::Hyphen)),
                (110., TabAlignment::End, Some(TabLeader::Underscore)),
                (130., TabAlignment::Decimal, Some(TabLeader::MiddleDot)),
                (150., TabAlignment::Bar, None),
            ]
        );
        let x = |doc: &Document| {
            let pages =
                crate::layout::pages(doc, &mut crate::layout::TextEngine::default()).unwrap();
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    crate::layout::Draw::Glyph(g) if g.unicode == "甲" => Some(g.x),
                    _ => None,
                })
                .unwrap()
        };
        assert!(x(&doc) > x(&baseline) + 20.);
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("wxele-papx-tabs-{}.doc", std::process::id()));
        let mut file = cfb::create(&path).unwrap();
        file.create_stream("/WordDocument")
            .unwrap()
            .write_all(&word)
            .unwrap();
        file.create_stream("/0Table")
            .unwrap()
            .write_all(&table)
            .unwrap();
        file.flush().unwrap();
        drop(file);
        let result = (|| {
            let mut edited = super::super::super::open(&path)?;
            let original = std::fs::read(&path).unwrap();
            assert!(docx::set_paragraph_tabs(
                &mut edited,
                0..1,
                60.,
                Some((TabAlignment::Start, None))
            )?);
            assert!(docx::set_paragraph_tabs(&mut edited, 0..1, 60., None)?);
            super::super::super::save(&mut edited, &path)?;
            assert_eq!(std::fs::read(&path).unwrap(), original);
            assert!(docx::set_paragraph_tabs(&mut edited, 0..1, 72., None)?);
            assert!(docx::set_paragraph_tabs(
                &mut edited,
                0..1,
                90.,
                Some((TabAlignment::End, Some(TabLeader::Dot)))
            )?);
            assert!(docx::set_paragraph_tabs(
                &mut edited,
                0..1,
                48.,
                Some((TabAlignment::Start, Some(TabLeader::Hyphen)))
            )?);
            super::super::super::save(&mut edited, &path)?;
            let reopened = super::super::super::open(&path)?;
            let Content::Text(paragraphs) = &reopened.content else {
                panic!()
            };
            let tabs = &paragraphs[0].format.tabs;
            assert_eq!(tabs.len(), 5);
            assert_eq!(
                (tabs[0].position, tabs[0].leader),
                (48., Some(TabLeader::Hyphen))
            );
            assert_eq!(
                (tabs[1].position, tabs[1].alignment, tabs[1].leader),
                (90., TabAlignment::End, Some(TabLeader::Dot))
            );
            assert!(paragraphs[1].format.tabs.is_empty());
            assert!(x(&reopened) < x(&doc) - 20.);
            Ok::<_, String>(())
        })();
        std::fs::remove_file(path).unwrap();
        result.unwrap();
    }

    #[test]
    fn paragraph_end_piece_overrides_direct_options_in_print_layout() {
        let (mut word, mut table) = fixture();
        let end = u32at(&word, 48).unwrap();
        let split = end - 4;
        let mut plc: Vec<_> = [0, split, split + 2, end]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        for (fc, prm) in [(0x4000_0400_u32, 0x0112_u16), (768, 0x000e), (772, 1)] {
            plc.extend([0, 0]);
            plc.extend(fc.to_le_bytes());
            plc.extend(prm.to_le_bytes());
        }
        let group = [
            0x35, 0x08, 1, 0x47, 0x24, 0, 0x07, 0x24, 1, 0x61, 0x24, 0, 0x41, 0x24, 1, 0x33, 0x24,
            0, 0x34, 0x24, 1,
        ];
        let mut clx = vec![1];
        clx.extend((group.len() as u16).to_le_bytes());
        clx.extend(group);
        clx.push(2);
        clx.extend((plc.len() as u32).to_le_bytes());
        clx.extend(plc);
        word[390..394].copy_from_slice(&(table.len() as u32).to_le_bytes());
        word[394..398].copy_from_slice(&(clx.len() as u32).to_le_bytes());
        table.extend(clx);

        let doc = read_doc_streams(&word, &table, &[]).unwrap();
        let Content::Text(paragraphs) = &doc.content else {
            panic!()
        };
        assert_eq!(doc.text(), "AB甲\n乙");
        assert!(!paragraphs[0].format.pagination.keep_lines);
        assert!(!paragraphs[0].page_break_before);
        assert!(paragraphs[1].format.ignore_document_grid);
        assert!(paragraphs[1].page_break_before);
        assert_eq!(paragraphs[1].format.kinsoku, Some(false));
        assert_eq!(paragraphs[1].format.word_wrap, Some(true));
        assert_eq!(paragraphs[1].format.alignment, ParagraphAlignment::Right);
        let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        let glyph_x = |page: &crate::layout::Page| {
            page.draws
                .iter()
                .find_map(|draw| match draw {
                    crate::layout::Draw::Glyph(g) if g.unicode == "乙" => Some(g.x),
                    _ => None,
                })
                .unwrap()
        };
        let right_x = glyph_x(&pages[1]);

        use std::io::Write;
        let path =
            std::env::temp_dir().join(format!("wxele-piece-options-{}.doc", std::process::id()));
        let mut file = cfb::create(&path).unwrap();
        file.create_stream("/WordDocument")
            .unwrap()
            .write_all(&word)
            .unwrap();
        file.create_stream("/0Table")
            .unwrap()
            .write_all(&table)
            .unwrap();
        file.flush().unwrap();
        drop(file);
        let result = (|| {
            let mut doc = super::super::super::open(&path)?;
            let Content::Text(paragraphs) = &mut doc.content else {
                panic!()
            };
            paragraphs[0].format.pagination.keep_lines = true;
            paragraphs[0].format.contextual_spacing = true;
            paragraphs[1].page_break_before = false;
            paragraphs[1].format.alignment = ParagraphAlignment::Center;
            paragraphs[1].format.indent.right_chars = Some(2.);
            use docx::ParagraphLineBreaking::{Kinsoku, WordWrap};
            assert!(docx::set_paragraph_line_breaking(
                &mut doc,
                1..2,
                Kinsoku,
                Some(true)
            )?);
            assert!(docx::set_paragraph_line_breaking(
                &mut doc,
                1..2,
                WordWrap,
                Some(false)
            )?);
            super::super::super::save(&mut doc, &path)?;
            let reopened = super::super::super::open(&path)?;
            assert_eq!(reopened.text(), "AB甲\n乙");
            let pages = crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default())?;
            assert_eq!(pages.len(), 1);
            let center_x = glyph_x(&pages[0]);
            assert!(center_x > 100. && center_x < right_x - 100.);
            let Content::Text(paragraphs) = reopened.content else {
                panic!()
            };
            assert!(paragraphs[0].format.pagination.keep_lines);
            assert!(paragraphs[0].format.contextual_spacing);
            assert!(paragraphs[1].format.ignore_document_grid);
            assert!(!paragraphs[1].page_break_before);
            assert_eq!(paragraphs[1].format.alignment, ParagraphAlignment::Center);
            assert_eq!(paragraphs[1].format.indent.right_chars, Some(2.));
            assert_eq!(paragraphs[1].format.indent.left_chars, None);
            assert_eq!(paragraphs[1].format.kinsoku, Some(true));
            assert_eq!(paragraphs[1].format.word_wrap, Some(false));
            let word = stream(&path, "/WordDocument")?;
            let table = stream(&path, "/0Table")?;
            let DocPieceTable { groups, plc, count } = doc_piece_table(&word, &table, 124)?;
            assert_eq!(count, 5);
            assert_eq!(groups[0], group);
            assert_eq!(groups[1], [0x05, 0x24, 1]);
            assert_eq!(
                groups[2],
                [
                    0x35, 0x08, 1, 0x47, 0x24, 0, 0x41, 0x24, 1, 0x07, 0x24, 0, 0x03, 0x24, 1,
                    0x33, 0x24, 1, 0x34, 0x24, 0,
                ]
            );
            let prm = |i: usize| u16at(plc, (count + 1) * 4 + i * 8 + 6).unwrap();
            assert_eq!((prm(1), prm(2), prm(3), prm(4)), (0x000e, 3, 1, 5));
            let mut reset = super::super::super::open(&path)?;
            let Content::Text(paragraphs) = &mut reset.content else {
                panic!()
            };
            paragraphs[1].format.alignment = ParagraphAlignment::Distributed;
            assert!(docx::set_paragraph_line_breaking(
                &mut reset,
                1..2,
                Kinsoku,
                None
            )?);
            assert!(docx::set_paragraph_line_breaking(
                &mut reset,
                1..2,
                WordWrap,
                None
            )?);
            super::super::super::save(&mut reset, &path)?;
            let reopened = super::super::super::open(&path)?;
            let Content::Text(paragraphs) = reopened.content else {
                panic!()
            };
            assert_eq!(paragraphs[1].format.kinsoku, None);
            assert_eq!(
                paragraphs[1].format.alignment,
                ParagraphAlignment::Distributed
            );
            assert_eq!(paragraphs[1].format.word_wrap, None);
            Ok::<_, String>(())
        })();
        std::fs::remove_file(path).unwrap();
        result.unwrap();
    }

    #[test]
    fn external_paragraph_grid_save_keeps_the_shared_original_group() {
        use std::io::Write;
        let (mut word, bytes) = fixture();
        let page = &mut word[1024..];
        page[25] = 250;
        page[500..510].copy_from_slice(&[0, 4, 0, 0, 0x46, 0x66, 0, 0, 0, 0]);
        let data = [
            12, 0, 0x05, 0x24, 1, 0x31, 0x24, 1, 0x0c, 0x24, 0, 0x47, 0x24, 0,
        ];
        let path = std::env::temp_dir().join(format!("wxele-papx-data-{}.doc", std::process::id()));
        let mut file = cfb::create(&path).unwrap();
        for (name, content) in [
            ("/WordDocument", word.as_slice()),
            ("/0Table", bytes.as_slice()),
            ("/Data", data.as_slice()),
        ] {
            file.create_stream(name)
                .unwrap()
                .write_all(content)
                .unwrap();
        }
        file.flush().unwrap();
        drop(file);
        let result = (|| {
            let mut doc = super::super::super::open(&path)?;
            let Content::Text(paragraphs) = &mut doc.content else {
                panic!()
            };
            assert!(paragraphs.iter().all(|p| p.format.ignore_document_grid));
            paragraphs[0].format.ignore_document_grid = false;
            super::super::super::save(&mut doc, &path)?;
            let reopened = super::super::super::open(&path)?;
            let Content::Text(paragraphs) = reopened.content else {
                panic!()
            };
            assert!(!paragraphs[0].format.ignore_document_grid);
            assert!(paragraphs[1].format.ignore_document_grid);
            let saved = stream(&path, "/Data")?;
            assert_eq!(&saved[..data.len()], &data);
            assert_eq!(
                &saved[data.len()..],
                &[
                    12, 0, 0x05, 0x24, 1, 0x31, 0x24, 1, 0x0c, 0x24, 0, 0x47, 0x24, 1
                ]
            );
            Ok::<_, String>(())
        })();
        std::fs::remove_file(path).unwrap();
        result.unwrap();
    }

    #[test]
    fn growing_tab_properties_create_a_data_stream_and_keep_the_original_records() {
        use std::io::Write;
        let (mut word, table) = fixture();
        let mut entries = read_page(&word, 2).unwrap();
        let original = [0x05, 0x24, 0].repeat(156);
        entries[0].properties = [vec![0, 0], original.clone()].concat();
        word[1024..1536].copy_from_slice(&pack(&entries).unwrap());
        let path =
            std::env::temp_dir().join(format!("wxele-tabs-overflow-{}.doc", std::process::id()));
        let mut file = cfb::create(&path).unwrap();
        for (name, bytes) in [("/WordDocument", &word), ("/0Table", &table)] {
            file.create_stream(name).unwrap().write_all(bytes).unwrap();
        }
        file.flush().unwrap();
        drop(file);
        let result = (|| {
            let mut doc = super::super::super::open(&path)?;
            for i in 1..=10 {
                docx::set_paragraph_tabs(
                    &mut doc,
                    0..1,
                    24. * i as f32,
                    Some((TabAlignment::Start, None)),
                )?;
            }
            super::super::super::save(&mut doc, &path)?;
            let mut doc = super::super::super::open(&path)?;
            let Content::Text(paragraphs) = &doc.content else {
                panic!()
            };
            assert_eq!(paragraphs[0].format.tabs.len(), 10);
            assert!(paragraphs[1].format.tabs.is_empty());
            let data = stream(&path, "/Data")?;
            assert!(data[2..].starts_with(&original));
            docx::set_paragraph_tabs(&mut doc, 0..1, 24., None)?;
            super::super::super::save(&mut doc, &path)?;
            let reopened = super::super::super::open(&path)?;
            let Content::Text(paragraphs) = reopened.content else {
                panic!()
            };
            assert_eq!(paragraphs[0].format.tabs.len(), 9);
            assert_eq!(paragraphs[0].format.tabs[0].position, 48.);
            assert!(stream(&path, "/Data")?.starts_with(&data));
            Ok::<_, String>(())
        })();
        std::fs::remove_file(path).unwrap();
        result.unwrap();
    }

    #[test]
    fn paragraph_grid_recreates_missing_table_without_formatting_hidden_paragraphs() {
        use std::io::Write;
        let (mut word, bytes) = fixture();
        word[230..238].fill(0);
        let path = std::env::temp_dir().join(format!("wxele-no-papx-{}.doc", std::process::id()));
        let mut file = cfb::create(&path).unwrap();
        file.create_stream("/WordDocument")
            .unwrap()
            .write_all(&word)
            .unwrap();
        file.create_stream("/0Table")
            .unwrap()
            .write_all(&bytes)
            .unwrap();
        file.flush().unwrap();
        drop(file);
        let result = (|| {
            let mut doc = super::super::super::open(&path)?;
            let glyph_y = |doc: &Document| -> Result<f32> {
                let pages = crate::layout::pages(doc, &mut crate::layout::TextEngine::default())?;
                Ok(pages[0]
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        crate::layout::Draw::Glyph(g) if g.unicode == "乙" => Some(g.y),
                        _ => None,
                    })
                    .unwrap())
            };
            let original_y = glyph_y(&doc)?;
            let Content::Text(paragraphs) = &mut doc.content else {
                panic!()
            };
            paragraphs[0].format.ignore_document_grid = true;
            paragraphs[0].format.before = 6.;
            paragraphs[0].format.after = Some(18.);
            paragraphs[0].format.line = Some(ParagraphLineSpacing::Exact(22.));
            paragraphs[0].format.before_lines = Some(50);
            paragraphs[0].format.after_lines = Some(200);
            super::super::super::save(&mut doc, &path)?;
            let mut reopened = super::super::super::open(&path)?;
            assert_eq!(reopened.text(), "AB甲\n乙");
            let lines_y = glyph_y(&reopened)?;
            assert!(lines_y > original_y + 15.);
            let Content::Text(paragraphs) = &mut reopened.content else {
                panic!()
            };
            assert!(paragraphs[0].format.ignore_document_grid);
            assert_eq!(paragraphs[0].format.before, 6.);
            assert_eq!(paragraphs[0].format.after, Some(18.));
            assert_eq!(paragraphs[0].format.before_lines, Some(50));
            assert_eq!(paragraphs[0].format.after_lines, Some(200));
            assert_eq!(
                paragraphs[0].format.line,
                Some(ParagraphLineSpacing::Exact(22.))
            );
            assert!(!paragraphs[1].format.ignore_document_grid);
            assert_eq!(paragraphs[1].format.after, Some(0.));
            let word = stream(&path, "/WordDocument")?;
            let bytes = stream(&path, "/0Table")?;
            let plc = table(&word, &bytes, 230)?.unwrap();
            let entries = read_page(&word, u32at(plc, 8)?)?;
            assert_eq!(entries.len(), 3);
            assert_eq!(entries[0].range, 512..521);
            assert!(entries[0].properties.is_empty());
            assert_eq!(entries[1].range, 521..772);
            assert_eq!(
                entries[1].properties,
                [
                    0, 0, 0x47, 0x24, 0, 0x13, 0xa4, 120, 0, 0x14, 0xa4, 104, 1, 0x12, 0x64, 72,
                    254, 0, 0, 0x58, 0x44, 50, 0, 0x59, 0x44, 200, 0
                ]
            );
            assert_eq!(entries[2].range, 772..776);
            assert!(entries[2].properties.is_empty());
            paragraphs[0].format.before_lines = None;
            paragraphs[0].format.after_lines = None;
            super::super::super::save(&mut reopened, &path)?;
            let points = super::super::super::open(&path)?;
            assert!(glyph_y(&points)? < lines_y - 20.);
            let Content::Text(paragraphs) = points.content else {
                panic!()
            };
            assert_eq!(paragraphs[0].format.before_lines, None);
            assert_eq!(paragraphs[0].format.after_lines, None);
            assert_eq!(paragraphs[0].format.after, Some(18.));
            Ok::<_, String>(())
        })();
        std::fs::remove_file(path).unwrap();
        result.unwrap();
    }

    #[test]
    fn paragraph_grid_uses_the_visible_paragraph_mark_in_its_piece() {
        let (word, table) = fixture();
        let doc = read_doc_streams(&word, &table, &[]).unwrap();
        assert_eq!(doc.text(), "AB甲\n乙");
        let glyph_x = |page: &crate::layout::Page| {
            page.draws
                .iter()
                .find_map(|draw| match draw {
                    crate::layout::Draw::Glyph(g) if g.unicode == "乙" => Some(g.x),
                    _ => None,
                })
                .unwrap()
        };
        let base_pages =
            crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
        let base_x = glyph_x(&base_pages[0]);
        let reopened = docx::read(docx::write(&doc).unwrap()).unwrap();
        let Content::Text(paragraphs) = reopened.content else {
            panic!()
        };
        assert!(paragraphs[0].format.ignore_document_grid);
        assert!(paragraphs[0].format.pagination.keep_lines);
        assert!(!paragraphs[1].format.ignore_document_grid);

        use std::io::Write;
        let path = std::env::temp_dir().join(format!("wxele-papx-grid-{}.doc", std::process::id()));
        let mut file = cfb::create(&path).unwrap();
        file.create_stream("/WordDocument")
            .unwrap()
            .write_all(&word)
            .unwrap();
        file.create_stream("/0Table")
            .unwrap()
            .write_all(&table)
            .unwrap();
        file.flush().unwrap();
        drop(file);
        let result = (|| {
            let mut doc = super::super::super::open(&path)?;
            let Content::Text(paragraphs) = &mut doc.content else {
                panic!()
            };
            paragraphs[0].format.ignore_document_grid = false;
            paragraphs[1].format.ignore_document_grid = true;
            paragraphs[1].page_break_before = true;
            paragraphs[1].format.pagination.keep_next = true;
            paragraphs[1].format.pagination.widow_control = false;
            paragraphs[1].format.suppress_line_numbers = true;
            paragraphs[1].format.indent.left = 36.;
            paragraphs[1].format.indent.right = 12.;
            paragraphs[1].format.indent.first_line = -12.;
            super::super::super::save(&mut doc, &path)?;
            let reopened = super::super::super::open(&path)?;
            assert_eq!(reopened.text(), "AB甲\n乙");
            let pages = crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default())?;
            assert_eq!(pages.len(), 2);
            assert!((glyph_x(&pages[1]) - base_x - 24.).abs() < 0.01);
            let Content::Text(paragraphs) = reopened.content else {
                panic!()
            };
            assert!(!paragraphs[0].format.ignore_document_grid);
            assert!(paragraphs[1].format.ignore_document_grid);
            assert!(paragraphs[0].format.pagination.keep_lines);
            assert!(paragraphs[1].page_break_before);
            assert!(paragraphs[1].format.pagination.keep_next);
            assert!(!paragraphs[1].format.pagination.widow_control);
            assert!(paragraphs[1].format.suppress_line_numbers);
            assert_eq!(paragraphs[1].format.indent.left, 36.);
            assert_eq!(paragraphs[1].format.indent.right, 12.);
            assert_eq!(paragraphs[1].format.indent.first_line, -12.);
            let saved_word = stream(&path, "/WordDocument")?;
            let saved_table = stream(&path, "/0Table")?;
            let plc = super::table(&saved_word, &saved_table, 230)?.unwrap();
            let entries = read_page(&saved_word, u32at(plc, 8)?)?;
            assert_eq!(entries[0].properties, [0, 0, 0x05, 0x24, 1, 0x47, 0x24, 1]);
            let mut with_chars = super::super::super::open(&path)?;
            let Content::Text(paragraphs) = &mut with_chars.content else {
                panic!()
            };
            paragraphs[1].format.indent.left_chars = Some(3.);
            paragraphs[1].format.indent.right_chars = Some(1.25);
            paragraphs[1].format.indent.first_line_chars = Some(-0.5);
            let size = paragraphs[1].style.size;
            super::super::super::save(&mut with_chars, &path)?;
            let mut with_chars = super::super::super::open(&path)?;
            let pages =
                crate::layout::pages(&with_chars, &mut crate::layout::TextEngine::default())?;
            assert!((glyph_x(&pages[1]) - base_x - 2.5 * size).abs() < 0.01);
            let Content::Text(paragraphs) = &mut with_chars.content else {
                panic!()
            };
            let indent = &mut paragraphs[1].format.indent;
            assert_eq!(indent.right_chars, Some(1.25));
            indent.left_chars = None;
            indent.right_chars = None;
            indent.first_line_chars = None;
            super::super::super::save(&mut with_chars, &path)?;
            let points = super::super::super::open(&path)?;
            let pages = crate::layout::pages(&points, &mut crate::layout::TextEngine::default())?;
            assert!((glyph_x(&pages[1]) - base_x - 24.).abs() < 0.01);
            Ok::<_, String>(())
        })();
        std::fs::remove_file(path).unwrap();
        result.unwrap();
    }
}
