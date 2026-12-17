use super::*;
use crate::ui_abi::ToolbarIcon as IconKind;
use crate::ui_abi::{FileCommand, FilePrintLabel, PrintButton, PrintField, PrintGroup, PrintToggle};
use crate::ui_abi::{
    HomeFormat, HomeFormatGroup, RUBY_APPLY, RUBY_EDIT_BASE, RUBY_EDIT_READING, RUBY_NEXT,
    RUBY_PREVIOUS,
};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout as widget_layout, renderer, widget::Tree};
use iced::widget::{column, row, tooltip};

const RIBBON_FIELD_TEXT_SIZE: u32 = crate::ui_abi::RIBBON_FIELD_TEXT_SIZE as u32;
const RIBBON_FIELD_PADDING: [u16; 2] = [
    crate::ui_abi::RIBBON_FIELD_PADDING[0] as u16,
    crate::ui_abi::RIBBON_FIELD_PADDING[1] as u16,
];

#[derive(Clone, PartialEq)]
struct HeadingChoice {
    paragraph: usize,
    label: String,
}

impl std::fmt::Display for HeadingChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

enum SheetCellSample {
    Ruby {
        cell: Box<Cell>,
        right_to_left: bool,
        document_language: Option<String>,
    },
    Formatted {
        sheet: Box<Sheet>,
        cell_size: iced::Size,
        document_language: Option<String>,
    },
}

impl canvas::Program<Message> for SheetCellSample {
    type State = std::cell::RefCell<Option<TextEngine>>;

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        if bounds.width < 1. || bounds.height < 1. {
            return Vec::new();
        }
        let mut engine = state.borrow_mut();
        let engine = engine.get_or_insert_with(TextEngine::default);
        let draws = match self {
            Self::Ruby {
                cell,
                right_to_left,
                document_language,
            } => {
                engine.set_document_language(document_language.as_deref());
                crate::cells::ruby_preview_draws(
                    cell,
                    engine,
                    [bounds.width, bounds.height],
                    *right_to_left,
                )
            }
            Self::Formatted {
                sheet,
                cell_size,
                document_language,
            } => {
                if cell_size.width <= 0. || cell_size.height <= 0. {
                    return Vec::new();
                }
                let fit = (bounds.width / cell_size.width)
                    .min(bounds.height / cell_size.height)
                    .min(1.);
                let x = (bounds.width - cell_size.width * fit) / 2.;
                let y = (bounds.height - cell_size.height * fit) / 2.;
                engine.set_document_language(document_language.as_deref());
                crate::cells::viewport_sheet_draws(
                    sheet,
                    &[(1, 0., cell_size.height)],
                    &[(1, 0., cell_size.width)],
                    engine,
                    4. / 3.,
                    &Default::default(),
                )
                .into_iter()
                .map(|draw| layout::transform_draw(draw, fit, x, y))
                .collect()
            }
        };
        let page = layout::Page {
            width: bounds.width,
            height: bounds.height,
            draws,
            label: String::new(),
        };
        let (width, height, pixels) = engine.raster_transparent(&page, 2.);
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        frame.draw_image(
            Rectangle::new(Point::ORIGIN, bounds.size()),
            &image::Handle::from_rgba(width, height, pixels),
        );
        vec![frame.into_geometry()]
    }
}

fn sheet_ruby_preview_parent(
    cell: &Cell,
    start: usize,
    end: usize,
) -> Option<(&str, Vec<CellTextRun>)> {
    let base = cell.input.strip_prefix('\'').unwrap_or(&cell.input);
    let byte_at = |offset| {
        let mut units = 0;
        for (byte, ch) in base.char_indices() {
            if units == offset {
                return Some(byte);
            }
            units += ch.len_utf16();
        }
        (units == offset).then_some(base.len())
    };
    let start = byte_at(start)?;
    let end = byte_at(end)?;
    let parent = base.get(start..end).filter(|text| !text.is_empty())?;
    let runs = cell
        .current_rich_text(base)
        .unwrap_or_default()
        .iter()
        .filter_map(|run| {
            let from = start.max(run.range.start);
            let to = end.min(run.range.end);
            (from < to).then(|| CellTextRun {
                range: from - start..to - start,
                ..run.clone()
            })
        })
        .collect();
    Some((parent, runs))
}

fn sheet_ruby_sample(
    cell: &Cell,
    style: &Style,
    (parent, rich_text_runs): (&str, Vec<CellTextRun>),
    range: (usize, usize),
    reading: &str,
    defaults: Option<&SheetPhoneticDefaults>,
) -> (Cell, f32, bool) {
    let input = format!("'{parent}");
    let formatted = (|| {
        if !cell.has_current_phonetic() || reading.is_empty() {
            return None;
        }
        let base = cell.input.strip_prefix('\'').unwrap_or(&cell.input);
        let runs = cell.effective_phonetic_runs(base);
        let (start, end) = range;
        let mut formatted = cell.clone();
        formatted.style = style.clone();
        formatted.phonetic_runs = runs
            .iter()
            .filter(|run| run.end <= start || end <= run.start)
            .cloned()
            .collect();
        formatted.phonetic_runs.push(PhoneticRun {
            start,
            end,
            text: reading.into(),
        });
        formatted.phonetic_runs.sort_by_key(|run| run.start);
        formatted.phonetic_text = Some(
            formatted
                .phonetic_runs
                .iter()
                .map(|run| run.text.as_str())
                .collect(),
        );
        Some(formatted)
    })();
    let font = cell
        .phonetic_font
        .clone()
        .or_else(|| formatted.as_ref().map(Cell::default_phonetic_font));
    let mut sample = Cell {
        original_input: Some(input.clone()),
        input,
        display: parent.into(),
        value_type: 2,
        style: style.clone(),
        rich_text_runs,
        phonetic_runs: (!reading.is_empty())
            .then(|| PhoneticRun {
                start: 0,
                end: parent.encode_utf16().count(),
                text: reading.into(),
            })
            .into_iter()
            .collect(),
        phonetic_text: (!reading.is_empty()).then(|| reading.into()),
        phonetic_font: font,
        phonetic_type: cell.phonetic_type,
        phonetic_alignment: cell.phonetic_alignment,
        show_phonetic: true,
        ..Cell::default()
    };
    let parent_size = formatted.as_ref().unwrap_or(&sample).phonetic_parent_size();
    let mut previewing_print_size = cell.phonetic_font.is_some();
    if !cell.has_current_phonetic() && let Some(defaults) = defaults {
        defaults.apply_to_new_reading(&mut sample);
        previewing_print_size = sample.phonetic_font.is_some();
    }
    (sample, parent_size, previewing_print_size)
}

#[test]
fn ruby_preview_retains_partial_parent_formatting_after_supplementary_characters() {
    let mut cell = Cell {
        input: "🦀日本橋".into(),
        original_input: Some("🦀日本橋".into()),
        rich_text_runs: vec![CellTextRun {
            range: "🦀".len().."🦀日本".len(),
            size: Some(22.),
            color: Some([17, 104, 166]),
            ..Default::default()
        }],
        ..Default::default()
    };
    let (parent, runs) = sheet_ruby_preview_parent(&cell, 3, 5).unwrap();
    assert_eq!(parent, "本橋");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].range, 0.."本".len());
    assert_eq!(runs[0].size, Some(22.));
    assert_eq!(runs[0].color, Some([17, 104, 166]));
    assert!(sheet_ruby_preview_parent(&cell, 1, 5).is_none());

    cell.style.size = 30.;
    cell.rich_text_runs[0].size = Some(6.);
    cell.phonetic_text = Some("にほん".into());
    cell.phonetic_runs.push(PhoneticRun {
        start: 2,
        end: 4,
        text: "にほん".into(),
    });
    assert!(sheet_phonetic_edit_range(&cell, "本橋", "").is_err());
    assert_eq!(sheet_phonetic_edit_range(&cell, "日本", ""), Ok((2, 4)));
    assert_eq!(sheet_phonetic_edit_range(&cell, "橋", ""), Ok((4, 5)));
    let parent = sheet_ruby_preview_parent(&cell, 4, 5).unwrap();
    let (sample, parent_size, print_size) =
        sheet_ruby_sample(&cell, &cell.style, parent, (4, 5), "はし", None);
    assert!(!print_size);
    assert_eq!(sample.default_phonetic_font().size, 7.5);
    assert!(cell.default_phonetic_font().size < 3.);
    assert_eq!(
        sample.phonetic_font.as_ref().unwrap().size,
        cell.default_phonetic_font().size
    );
    let compact = crate::cells::compact_phonetic_font_for_parent(&sample, parent_size).unwrap();
    assert!((compact.size - 6. * 0.38).abs() < 0.001);
    cell.phonetic_font = Some(Style {
        size: 14.,
        ..cell.default_phonetic_font()
    });
    let parent = sheet_ruby_preview_parent(&cell, 4, 5).unwrap();
    let (sample, parent_size, print_size) =
        sheet_ruby_sample(&cell, &cell.style, parent, (4, 5), "はし", None);
    assert!(print_size);
    assert_eq!(sample.phonetic_font.as_ref().unwrap().size, 14.);
    let compact = crate::cells::compact_phonetic_font_for_parent(&sample, parent_size).unwrap();
    assert!((compact.size - 6. * 0.38).abs() < 0.001);

    cell.phonetic_text = None;
    cell.phonetic_font = None;
    let defaults = SheetPhoneticDefaults {
        font: Some(Style {
            size: 11.,
            ..Style::default()
        }),
        flags: 6,
    };
    let parent = sheet_ruby_preview_parent(&cell, 4, 5).unwrap();
    let (sample, _, print_size) =
        sheet_ruby_sample(&cell, &cell.style, parent, (4, 5), "はし", Some(&defaults));
    assert!(print_size);
    assert_eq!(sample.phonetic_font.as_ref().unwrap().size, 11.);

    cell.original_input = None;
    assert!(sheet_ruby_preview_parent(&cell, 3, 5).unwrap().1.is_empty());
}

fn valid_ruby_drafts(reading: &str, base: &str) -> bool {
    use crate::formats::word_selection::valid_ruby_text;
    valid_ruby_text(reading) && (base.is_empty() || valid_ruby_text(base))
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CellBorderWidth(u8);

#[derive(Clone, Copy, PartialEq, Eq)]
struct CategoryAlignmentChoice(Option<ChartCategoryAlignment>);

#[derive(Clone, PartialEq, Eq)]
struct PrintFeedChoice<T>(T, String);

impl<T> std::fmt::Display for PrintFeedChoice<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}

impl std::fmt::Display for CategoryAlignmentChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.0 {
            None => "既定の揃え",
            Some(ChartCategoryAlignment::Left) => "左揃え",
            Some(ChartCategoryAlignment::Center) => "中央揃え",
            Some(ChartCategoryAlignment::Right) => "右揃え",
        })
    }
}

impl std::fmt::Display for CellBorderWidth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} pt", f32::from(self.0) / 8.)
    }
}

pub(super) const CHART_HEADER_SLOTS: [&str; 6] = [
    "ヘッダー左",
    "ヘッダー中央",
    "ヘッダー右",
    "フッター左",
    "フッター中央",
    "フッター右",
];

const WORD_SHADING_PATTERNS: [(&str, &str); 36] = [
    ("模様なし", "clear"),
    ("5%", "pct5"),
    ("10%", "pct10"),
    ("12.5%", "pct12"),
    ("15%", "pct15"),
    ("20%", "pct20"),
    ("25%", "pct25"),
    ("30%", "pct30"),
    ("35%", "pct35"),
    ("37.5%", "pct37"),
    ("40%", "pct40"),
    ("45%", "pct45"),
    ("50%", "pct50"),
    ("55%", "pct55"),
    ("60%", "pct60"),
    ("62.5%", "pct62"),
    ("65%", "pct65"),
    ("70%", "pct70"),
    ("75%", "pct75"),
    ("80%", "pct80"),
    ("85%", "pct85"),
    ("87.5%", "pct87"),
    ("90%", "pct90"),
    ("95%", "pct95"),
    ("横縞", "horzStripe"),
    ("縦縞", "vertStripe"),
    ("斜め縞", "diagStripe"),
    ("逆斜め縞", "reverseDiagStripe"),
    ("格子", "horzCross"),
    ("斜め格子", "diagCross"),
    ("細い横縞", "thinHorzStripe"),
    ("細い縦縞", "thinVertStripe"),
    ("細い斜め縞", "thinDiagStripe"),
    ("細い逆斜め縞", "thinReverseDiagStripe"),
    ("細い格子", "thinHorzCross"),
    ("細い斜め格子", "thinDiagCross"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
struct GridlineColor(Option<[u8; 3]>);

impl std::fmt::Display for GridlineColor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Some([r, g, b]) => write!(f, "#{r:02X}{g:02X}{b:02X}"),
            None => f.write_str("自動"),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct RangeFormatting<'a> {
    horizontal: Option<&'a str>,
    vertical: Option<&'a str>,
    wrap: Option<bool>,
    shrink: Option<bool>,
    shrink_setting: Option<bool>,
    justify_last_line: Option<bool>,
    reading_order: Option<CellReadingOrder>,
    rotation: Option<u16>,
    indent: Option<u8>,
    fill: Option<CellFillChoice>,
    fill_colors: [Option<[u8; 3]>; 2],
    font: [Option<bool>; 4],
    underline: Option<&'a str>,
    cell_script: Option<crate::model::CellTextScript>,
    font_family: Option<&'a str>,
    font_size: Option<f32>,
    font_color: Option<[u8; 3]>,
    pub(super) number_format: Option<&'a str>,
    pub(super) appearance: Option<CellAppearance>,
}

fn font_toggles(style: &Style) -> [bool; 4] {
    [
        style.bold,
        style.italic,
        style.underline != "none",
        style.strike,
    ]
}

impl App {
    pub(super) fn selection_formatting<'a>(
        &self,
        sheet: &'a Sheet,
        area: (u32, u32, u32, u32),
        default: &'a Style,
    ) -> Option<RangeFormatting<'a>> {
        let visible = self.filtered_sheet_rows(sheet);
        let mut ranges = std::iter::once(area).chain(self.extra_areas.iter().copied())
            .filter_map(|rect| range_formatting_visible(sheet, rect, default, visible.as_deref()));
        let mut common = ranges.next()?;
        for other in ranges {
            macro_rules! intersect {
                ($($field:ident),*) => {
                    $(if common.$field != other.$field { common.$field = None; })*
                };
            }
            intersect!(horizontal, vertical, wrap, shrink, shrink_setting, justify_last_line,
                reading_order, rotation, indent, fill, underline, cell_script, font_family,
                font_size, font_color, number_format, appearance);
            for (state, next) in common.font.iter_mut().zip(other.font) {
                if *state != next { *state = None; }
            }
            for (color, next) in common.fill_colors.iter_mut().zip(other.fill_colors) {
                if *color != next { *color = None; }
            }
        }
        Some(common)
    }
}

#[cfg(test)]
fn range_formatting<'a>(
    sheet: &'a Sheet,
    area: (u32, u32, u32, u32),
    default: &'a Style,
) -> Option<RangeFormatting<'a>> {
    range_formatting_visible(sheet, area, default, None)
}

fn range_formatting_visible<'a>(
    sheet: &'a Sheet,
    (r1, c1, r2, c2): (u32, u32, u32, u32),
    default: &'a Style,
    visible: Option<&std::collections::BTreeSet<u32>>,
) -> Option<RangeFormatting<'a>> {
    let allowed = |r: u32| visible.is_none_or(|rows| rows.contains(&r));
    let r1 = crate::cells::format_rows(r1, r2, visible).next()?;
    let row_count = visible.map_or(r2 - r1 + 1, |rows| rows.range(r1..=r2).count() as u32);
    let area = u64::from(row_count) * u64::from(c2 - c1 + 1);
    let sparse = area > MAX_CELL_FORMAT_RANGE;
    let row_styles = sheet.row_styles.range(r1..=r2).filter(|(r, _)| allowed(**r));
    let column_styles = sheet.column_styles.range(c1..=c2);
    let inherits_rows = row_styles.clone().next().is_some();
    let inherits_columns = column_styles.clone().next().is_some();
    if sparse && sheet.cells.len() as u64 > MAX_CELL_FORMAT_RANGE {
        return None;
    }
    let effective_style = |r, c| sheet.cell_style(r, c).unwrap_or(default);
    let merged_targets = if sparse {
        None
    } else {
        crate::cells::merged_format_targets(sheet, (r1, c1, r2, c2), visible)
    };
    let anchor = merged_targets
        .as_ref()
        .and_then(|targets| targets.first().copied())
        .map_or_else(
            || {
                let (r, c) = if sparse {
                    sheet
                        .merged_area_at(r1, c1)
                        .map_or((r1, c1), |m| (m.0, m.1))
                } else {
                    (r1, c1)
                };
                effective_style(r, c)
            },
            |(r, c)| effective_style(r, c),
        );
    let mut formatting = RangeFormatting {
        horizontal: Some(&anchor.horizontal),
        vertical: Some(&anchor.vertical),
        wrap: Some(anchor.wrap),
        shrink: Some(anchor.shrink_to_fit && !anchor.wrap),
        shrink_setting: Some(anchor.shrink_to_fit),
        justify_last_line: Some(anchor.justify_last_line),
        reading_order: Some(anchor.reading_order),
        rotation: Some(anchor.text_rotation),
        indent: Some(anchor.indent),
        fill: Some(CellFillChoice::from_style(anchor)),
        fill_colors: cell_fill_colors(anchor).map(Some),
        font: font_toggles(anchor).map(Some),
        underline: Some(&anchor.underline),
        cell_script: Some(anchor.cell_script),
        font_family: Some(&anchor.font),
        font_size: Some(anchor.size),
        font_color: Some(anchor.color),
        number_format: Some(&anchor.number_format),
        appearance: CellAppearance::ALL
            .into_iter()
            .find(|preset| preset.matches(anchor)),
    };
    let mut observe = |style: &Style| {
        formatting.horizontal = formatting
            .horizontal
            .filter(|value| *value == style.horizontal);
        formatting.vertical = formatting.vertical.filter(|value| *value == style.vertical);
        formatting.wrap = formatting.wrap.filter(|value| *value == style.wrap);
        formatting.shrink = formatting
            .shrink
            .filter(|value| *value == (style.shrink_to_fit && !style.wrap));
        formatting.shrink_setting = formatting
            .shrink_setting
            .filter(|value| *value == style.shrink_to_fit);
        formatting.justify_last_line = formatting
            .justify_last_line
            .filter(|value| *value == style.justify_last_line);
        formatting.reading_order = formatting
            .reading_order
            .filter(|value| *value == style.reading_order);
        formatting.rotation = formatting
            .rotation
            .filter(|value| *value == style.text_rotation);
        formatting.indent = formatting.indent.filter(|value| *value == style.indent);
        formatting.fill = formatting
            .fill
            .filter(|fill| *fill == CellFillChoice::from_style(style));
        for (common, color) in formatting
            .fill_colors
            .iter_mut()
            .zip(cell_fill_colors(style))
        {
            *common = common.filter(|value| *value == color);
        }
        for (common, value) in formatting.font.iter_mut().zip(font_toggles(style)) {
            *common = common.filter(|common| *common == value);
        }
        formatting.underline = formatting.underline.filter(|kind| *kind == style.underline);
        formatting.cell_script = formatting
            .cell_script
            .filter(|script| *script == style.cell_script);
        formatting.font_family = formatting.font_family.filter(|name| *name == style.font);
        formatting.font_size = formatting.font_size.filter(|size| *size == style.size);
        formatting.font_color = formatting.font_color.filter(|color| *color == style.color);
        formatting.number_format = formatting
            .number_format
            .filter(|code| *code == style.number_format);
        formatting.appearance = formatting.appearance.filter(|preset| preset.matches(style));
        formatting.horizontal.is_some()
            || formatting.vertical.is_some()
            || formatting.wrap.is_some()
            || formatting.shrink.is_some()
            || formatting.shrink_setting.is_some()
            || formatting.justify_last_line.is_some()
            || formatting.reading_order.is_some()
            || formatting.rotation.is_some()
            || formatting.indent.is_some()
            || formatting.fill.is_some()
            || formatting.fill_colors.iter().any(Option::is_some)
            || formatting.font.iter().any(Option::is_some)
            || formatting.underline.is_some()
            || formatting.cell_script.is_some()
            || formatting.font_family.is_some()
            || formatting.font_size.is_some()
            || formatting.font_color.is_some()
            || formatting.number_format.is_some()
            || formatting.appearance.is_some()
    };
    if let Some(targets) = merged_targets {
        for (r, c) in targets {
            if !observe(effective_style(r, c)) {
                break;
            }
        }
    } else if sparse {
        let columns = c2 - c1 + 1;
        let unstyled_rows = row_count - row_styles.clone().count() as u32;
        let unstyled_columns = columns - column_styles.clone().count() as u32;
        let mut row_overrides = std::collections::BTreeMap::<u32, u32>::new();
        let mut column_overrides = std::collections::BTreeMap::<u32, u32>::new();
        let mut default_overrides = 0;
        let mut cover = |r, c| {
            if sheet.row_styles.contains_key(&r) {
                *row_overrides.entry(r).or_default() += 1;
            } else if sheet.column_styles.contains_key(&c) {
                *column_overrides.entry(c).or_default() += 1;
            } else {
                default_overrides += 1;
            }
        };
        // Observe each merge's anchor and exclude its covered coordinates from inheritance.
        let mut covered = std::collections::BTreeSet::new();
        let mut merge_budget = MAX_CELL_FORMAT_RANGE;
        for (top, left, bottom, right) in
            sheet.merges.iter().filter_map(|reference| range(reference))
        {
            let (first_row, first_column) = (top.max(r1), left.max(c1));
            let (last_row, last_column) = (bottom.min(r2), right.min(c2));
            if first_row > last_row || first_column > last_column {
                continue;
            }
            let count = visible.map_or(last_row - first_row + 1, |rows| {
                rows.range(first_row..=last_row).count() as u32
            });
            if count == 0 {
                continue;
            }
            if allowed(top) && !observe(effective_style(top, left)) {
                return Some(formatting);
            }
            merge_budget = merge_budget.checked_sub(
                u64::from(count) * u64::from(last_column - first_column + 1),
            )?;
            for r in crate::cells::format_rows(first_row, last_row, visible) {
                for c in first_column..=last_column {
                    if covered.insert((r, c)) {
                        cover(r, c);
                    }
                }
            }
        }
        for (address, cell) in &sheet.cells {
            if let Some((r, c)) = parse_address(address)
                && allowed(r) && (r1..=r2).contains(&r)
                && (c1..=c2).contains(&c)
                && !covered.contains(&(r, c))
            {
                if !observe(&cell.style) {
                    return Some(formatting);
                }
                cover(r, c);
            }
        }
        // Row styles take precedence over column styles for unoccupied cells.
        for (&row, style) in row_styles {
            if row_overrides.get(&row).copied().unwrap_or(0) < columns && !observe(style) {
                return Some(formatting);
            }
        }
        for (&column, style) in column_styles {
            if column_overrides.get(&column).copied().unwrap_or(0) < unstyled_rows
                && !observe(style)
            {
                return Some(formatting);
            }
        }
        if u64::from(unstyled_rows) * u64::from(unstyled_columns) > default_overrides {
            observe(default);
        }
    } else if (sheet.cells.len() as u64) < area && !inherits_rows && !inherits_columns {
        observe(default);
        for (address, cell) in &sheet.cells {
            if parse_address(address)
                .is_some_and(|(r, c)| allowed(r) && (r1..=r2).contains(&r) && (c1..=c2).contains(&c))
                && !observe(&cell.style)
            {
                break;
            }
        }
    } else {
        'rows: for r in crate::cells::format_rows(r1, r2, visible) {
            for c in c1..=c2 {
                if !observe(effective_style(r, c)) {
                    break 'rows;
                }
            }
        }
    }
    Some(formatting)
}

impl App {
    fn drawing_size_fields(&self) -> Element<'_, Message> {
        let editable = !self.doc().read_only;
        let field = |label: &'static str, value: &str, change: fn(String) -> Message| {
            row![
                text(label).size(13),
                text_input("自動", value)
                    .on_input_maybe(editable.then_some(change))
                    .on_submit_maybe(editable.then_some(Message::ApplyDrawingSize))
                    .size(14).padding(4).width(72),
            ].spacing(4).align_y(iced::Alignment::Center)
        };
        column![
            row![
                text_input("左上セル", &self.chart_position)
                    .on_input_maybe(editable.then_some(Message::ChartPosition))
                    .size(13).padding(4).width(104),
                hint(
                    button(text("サイズ適用").size(13)).padding([3, 8])
                        .on_press_maybe(editable.then_some(Message::ApplyDrawingSize)),
                    "幅と高さを確定（Enter）。mm・cm・in・pt に対応。片方を空欄にすると縦横比を維持します。",
                ),
            ].spacing(6).align_y(iced::Alignment::Center),
            row![
                field("幅", &self.chart_width, Message::ChartWidth),
                field("高さ", &self.chart_height, Message::ChartHeight),
            ].spacing(6),
        ].spacing(4).into()
    }

    fn name_controls(&self) -> Element<'_, Message> {
        use crate::ui_abi::{
            NAMES_CONTEXT, NAMES_EDITABLE, NAMES_OPEN, NAMES_SELECTED, NAMES_VALID, NameControl::*,
        };
        let draft = &self.name_editor;
        let state = (u32::from(draft.visible) * NAMES_OPEN)
            | (u32::from(!self.doc().read_only) * NAMES_EDITABLE)
            | (u32::from(self.name_editor_selected()) * NAMES_SELECTED)
            | (u32::from(!draft.name.trim().is_empty() && !draft.formula.trim().is_empty())
                * NAMES_VALID)
            | (u32::from(self.name_editor_context()) * NAMES_CONTEXT);
        let enabled = |item| ui_runtime::name_control_state(item, state) & 2 != 0;
        let command = |item, message| {
            described_command(
                ui_runtime::name_button(item),
                enabled(item).then_some(message),
            )
            .style(|_, status| command_style(status, false))
        };
        if !draft.visible {
            return command(Open, Message::NamesOpen).into();
        }
        let field = |item, value, on_input: fn(String) -> Message| {
            let spec = ui_runtime::name_field(item);
            text_input(&spec.label, value)
                .on_input_maybe(enabled(item).then_some(on_input))
                .on_submit_maybe(enabled(Apply).then_some(Message::NameApply))
                .size(spec.text_size)
                .padding(spec.padding)
                .width(spec.width)
        };
        let choice = ui_runtime::name_field(Choice);
        let scope = ui_runtime::name_field(Scope);
        let list = pick_list(
            if enabled(Choice) {
                self.name_choices()
            } else {
                vec![]
            },
            draft.choice.as_ref(),
            Message::NameChoice,
        )
        .placeholder(choice.label.clone())
        .text_size(choice.text_size)
        .padding(choice.padding)
        .width(choice.width);
        let scopes = pick_list(
            if enabled(Scope) {
                self.name_scopes()
            } else {
                vec![draft.scope.clone()]
            },
            Some(&draft.scope),
            Message::NameScopeDraft,
        )
        .text_size(scope.text_size)
        .padding(scope.padding)
        .width(scope.width);
        let hidden = checkbox(draft.hidden)
            .label(ui_runtime::name_button(Hidden).label.clone())
            .on_toggle_maybe(enabled(Hidden).then_some(Message::NameHidden))
            .text_size(ui_runtime::name_field(Name).text_size);
        column![
            row![
                list,
                field(Name, &draft.name, Message::NameDraft),
                scopes,
                command(New, Message::NameNew),
                command(Close, Message::NamesClose)
            ]
            .spacing(4)
            .align_y(iced::Alignment::Center),
            row![
                field(Formula, &draft.formula, Message::NameFormulaDraft),
                hidden,
                command(Selection, Message::NameSelection),
                command(Apply, Message::NameApply),
                command(Remove, Message::NameRemove)
            ]
            .spacing(4)
            .align_y(iced::Alignment::Center),
        ]
        .spacing(1)
        .into()
    }
    pub(super) fn cell_font_shortcut(&self, key: crate::ui_abi::Shortcut) -> Message {
        use crate::ui_abi::{HomeFormat, Shortcut};
        let (item, index, toggle) = match key {
            Shortcut::CellBold => (HomeFormat::Bold, 0, Message::Bold),
            Shortcut::CellItalic => (HomeFormat::Italic, 1, Message::Italic),
            Shortcut::CellUnderline => (HomeFormat::Underline, 2, Message::Underline),
            _ => return Message::Noop,
        };
        let Content::Sheets(sheets) = &self.doc().content else { return Message::Noop };
        let default = Cell::default().style;
        let format = self.selection_formatting(&sheets[self.sheet], self.selected_range(), &default);
        if format.is_some_and(|f| f.font[index].is_none()) {
            Message::EnableCellFontStyle(item)
        } else {
            toggle
        }
    }

    fn home_format_command(
        &self,
        item: crate::ui_abi::HomeFormat,
        states: ui_runtime::HomeFormatStates,
        colors: [Option<[u8; 3]>; 2],
        narrow: bool,
    ) -> Element<'static, Message> {
        use crate::ui_abi::HomeFormat::*;
        let (enabled, selected, mixed) = states.button(item);
        let spec = ui_runtime::home_format_button(item);
        let message = match item {
            Bold | Italic | Underline | Strike if mixed => Message::EnableCellFontStyle(item),
            Bold => Message::Bold,
            Italic => Message::Italic,
            Underline => Message::Underline,
            Strike => Message::Strike,
            Fill => Message::ToggleCellPalette(CellPalette::Fill),
            TextColor => Message::ToggleCellPalette(CellPalette::Text),
            Borders => Message::ToggleCellPalette(CellPalette::Borders),
            Superscript | Subscript | Baseline if self.doc().kind() == Kind::Spreadsheet => {
                use crate::model::CellTextScript;
                Message::HomeCellScript(match item {
                    Superscript => CellTextScript::Superscript,
                    Subscript => CellTextScript::Subscript,
                    _ => CellTextScript::Baseline,
                })
            }
            Superscript | Subscript | Baseline => {
                let script = match item {
                    Superscript => "superscript",
                    Subscript => "subscript",
                    _ => "baseline",
                };
                Message::WordCharacterFormat(formats::word_headers::Format::Script(script))
            }
            AlignLeft => Message::CellHorizontal("left".into()),
            AlignCenter => Message::CellHorizontal("center".into()),
            AlignRight => Message::CellHorizontal("right".into()),
            AlignTop => Message::CellVertical("top".into()),
            AlignMiddle => Message::CellVertical("center".into()),
            AlignBottom => Message::CellVertical("bottom".into()),
            Wrap => Message::HomeCellWrap(!selected),
            Shrink => Message::HomeCellShrink(!selected),
            MergeCells | UnmergeCells => Message::Merge,
        };
        let swatch = match item {
            Fill => colors[0],
            TextColor => colors[1],
            _ => None,
        };
        let action = enabled.then_some(message);
        let control = if self.doc().kind() == Kind::Spreadsheet {
            let label = if narrow {
                match item {
                    AlignLeft => "左",
                    AlignRight => "右",
                    AlignTop => "上",
                    AlignMiddle => "中段",
                    AlignBottom => "下",
                    Superscript => "上付",
                    Subscript => "下付",
                    Baseline => "標準",
                    Wrap => "折返し",
                    Shrink => "縮小",
                    MergeCells => "結合",
                    UnmergeCells => "解除",
                    _ => &spec.label,
                }
            } else {
                &spec.label
            };
            sheet_home_button(&spec.raster, label, action, swatch)
        } else {
            described_command_with_swatch(spec, &spec.label, action, swatch)
        };
        hint(
            control.style(move |_, status| selection_command_style(status, selected, mixed)),
            if mixed {
                "設定が混在しています。選択範囲全体で有効にします"
            } else {
                &spec.label
            },
        )
    }

    fn word_decorations(&self) -> Option<Element<'_, Message>> {
        use crate::ui_abi::WordDecoration;
        use formats::word_headers::Format;
        use ui_runtime::word_decoration_control;

        let (enabled, mut items) = ui_runtime::ribbon_word_decorations(
            self.doc().kind(),
            self.doc().kind() == Kind::Document && self.word_text_selection().is_some(),
            self.doc().read_only,
        );
        let first = items.next()?;
        let group = word_decoration_control(WordDecoration::Group);
        let mut controls = row![]
            .spacing(group.column_gap)
            .align_y(iced::Alignment::Center);
        for item in std::iter::once(first).chain(items) {
            let control = word_decoration_control(item);
            let label = control.label.as_str();
            match item {
                WordDecoration::DoubleStrike
                | WordDecoration::ClearDoubleStrike
                | WordDecoration::HorizontalInVertical
                | WordDecoration::ClearHorizontalInVertical => {
                    let format = match item {
                        WordDecoration::DoubleStrike => Format::DoubleStrike(true),
                        WordDecoration::ClearDoubleStrike => Format::DoubleStrike(false),
                        WordDecoration::HorizontalInVertical => Format::HorizontalInVertical(true),
                        _ => Format::HorizontalInVertical(false),
                    };
                    controls = controls.push(hint(
                        button(raster_icon_caption(
                            control
                                .raster
                                .as_ref()
                                .expect("Word decoration button icon"),
                            label,
                            control.icon_size.into(),
                            control.text_size as f32,
                        ))
                        .width(control.width)
                        .height(control.height)
                        .padding(control.padding)
                        .on_press_maybe(enabled.then_some(Message::WordCharacterFormat(format)))
                        .style(|_, status| command_style(status, false)),
                        label,
                    ));
                }
                WordDecoration::Highlight
                | WordDecoration::UnderlineColor
                | WordDecoration::UnderlineStyle => {
                    if enabled {
                        let options = ui_runtime::word_decoration_options(item);
                        let selected = if item == WordDecoration::UnderlineStyle {
                            self.word_editor
                                .selected_underline(self.editor.cursor())
                                .and_then(|style| {
                                    options
                                        .iter()
                                        .find(|option| option.underline_style() == Some(style))
                                })
                        } else {
                            None
                        };
                        controls = controls.push(
                            pick_list(
                                options.iter().collect::<Vec<_>>(),
                                selected,
                                |option| Message::WordCharacterFormat(option.format()),
                            )
                            .placeholder(label)
                            .text_size(control.text_size)
                            .padding(control.padding)
                            .width(control.width),
                        );
                    } else {
                        controls = controls.push(
                            container(
                                text(label)
                                    .size(control.text_size)
                                    .color(Color::from_rgb8(110, 118, 128)),
                            )
                            .padding(control.padding)
                            .width(control.width),
                        );
                    }
                }
                WordDecoration::Position | WordDecoration::CharacterSpacing => {
                    let (draft, on_input, apply, hint_item): (
                        &str,
                        fn(String) -> Message,
                        Message,
                        WordDecoration,
                    ) = if item == WordDecoration::Position {
                        (
                            &self.word_position,
                            Message::WordPositionDraft,
                            Message::ApplyWordPosition,
                            WordDecoration::PositionHint,
                        )
                    } else {
                        (
                            &self.word_character_spacing,
                            Message::WordCharacterSpacingDraft,
                            Message::ApplyWordCharacterSpacing,
                            WordDecoration::CharacterSpacingHint,
                        )
                    };
                    let mut field = text_input(label, draft)
                        .size(control.text_size)
                        .padding(control.padding)
                        .width(control.width);
                    if enabled {
                        field = field.on_input(on_input).on_submit(apply);
                    }
                    controls =
                        controls.push(hint(field, &word_decoration_control(hint_item).label));
                }
                WordDecoration::Group
                | WordDecoration::PositionHint
                | WordDecoration::CharacterSpacingHint => unreachable!(),
            }
        }
        Some(captioned_group_with_metrics(
            &group.label,
            container(controls)
                .height(group.height)
                .align_y(iced::Alignment::Center),
            group.text_size,
            group.padding[0].into(),
        ))
    }

    fn sheet_phonetic_size_field(
        &self,
        common: Option<f32>,
        has_readings: bool,
        enabled: bool,
        caption: bool,
        on_submit: Option<Message>,
    ) -> Element<'static, Message> {
        let spec = ui_runtime::sheet_ruby_field(crate::ui_abi::SheetRubyControl::Size);
        let dirty = self.sheet_phonetic_font_drafts_dirty[0];
        let placeholder = if common.is_none() && has_readings {
            "混在"
        } else if caption {
            "—"
        } else {
            &spec.label
        };
        let value = if dirty {
            self.sheet_phonetic_size.clone()
        } else {
            common.map(|size| size.to_string()).unwrap_or_default()
        };
        let input = hint(
            text_input(placeholder, &value)
                .width(if caption { 56 } else { spec.width })
                .size(spec.text_size)
                .padding(spec.padding)
                .on_input_maybe(enabled.then_some(Message::SheetPhoneticSizeDraft))
                .on_submit_maybe(on_submit),
            &spec.hint,
        );
        if caption {
            column![input, text(spec.label.as_str()).size(12)]
                .spacing(6)
                .align_x(iced::Alignment::Center)
                .into()
        } else {
            input
        }
    }

    fn sheet_phonetic_group<'a>(&'a self, sheet: &'a Sheet) -> Element<'a, Message> {
        use crate::ui_abi::{self, SheetRubyControl as R};
        #[derive(Clone, PartialEq, Eq)]
        struct ReadingChoice {
            label: String,
            start: usize,
            end: usize,
        }
        impl std::fmt::Display for ReadingChoice {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                use unicode_segmentation::UnicodeSegmentation;
                if let Some((end, _)) = self.label.grapheme_indices(true).nth(11) {
                    return write!(f, "{}…", &self.label[..end]);
                }
                f.write_str(&self.label)
            }
        }

        let cell = sheet.cell(self.selected.0, self.selected.1);
        let (has_phonetics, all_visible, [previous, next], visibility_mixed) =
            self.sheet_phonetic_ribbon_state(sheet);
        let cell_with_reading = cell.filter(|cell| cell.has_current_phonetic());
        let text_cell = cell.filter(|cell| cell.value_type == 2 && !cell.input.starts_with('='));
        let preview_range = text_cell.map(|cell| {
            sheet_phonetic_edit_range(
                cell,
                &self.sheet_phonetic_base,
                &self.sheet_phonetic_occurrence,
            )
        });
        let preview_parent = text_cell.zip(preview_range.and_then(Result::ok)).and_then(
            |(cell, (start, end))| {
                sheet_ruby_preview_parent(cell, start, end).map(|parent| (parent, (start, end)))
            },
        );
        let existing = cell_with_reading
            .filter(|cell| cell.phonetic_runs.len() > 1)
            .map(|cell| {
                let base = cell.input.strip_prefix('\'').unwrap_or(&cell.input);
                let runs =
                    cell.phonetic_runs_for(base, cell.phonetic_text.as_deref().unwrap_or_default());
                (base, runs)
            })
            .filter(|(_, runs)| runs.len() > 1);
        let state = [
            (!self.doc().read_only, ui_abi::SHEET_RUBY_EDITABLE),
            (previous, ui_abi::SHEET_RUBY_CAN_MOVE_PREVIOUS),
            (next, ui_abi::SHEET_RUBY_CAN_MOVE_NEXT),
            (text_cell.is_some(), ui_abi::SHEET_RUBY_TEXT_CELL),
            (cell_with_reading.is_some(), ui_abi::SHEET_RUBY_HAS_READING),
            (existing.is_some(), ui_abi::SHEET_RUBY_MULTIPLE_READINGS),
            (has_phonetics, ui_abi::SHEET_RUBY_HAS_RANGE_READINGS),
            (
                preview_parent.is_some() && valid_sheet_phonetic_reading(&self.sheet_phonetic_draft),
                ui_abi::SHEET_RUBY_HAS_DRAFT,
            ),
        ]
        .into_iter()
        .filter_map(|(active, flag)| active.then_some(flag))
        .fold(0, |state, flag| state | flag);
        let controls = ui_runtime::sheet_ruby_controls(state)
            .chain(ui_runtime::sheet_ruby_controls(state | ui_abi::SHEET_RUBY_NAVIGATION))
            .collect::<Vec<_>>();
        let apply = controls
            .iter()
            .any(|control| matches!(control, (R::Apply, true)))
            .then_some(Message::SubmitSheetPhonetic);
        let inputs =
            row![]
                .spacing(2)
                .align_y(iced::Alignment::Center)
                .extend(controls.into_iter().map(|(item, enabled)| match item {
                    R::Base | R::Occurrence | R::Reading => {
                        let spec = ui_runtime::sheet_ruby_field(item);
                        let (value, message): (&str, fn(String) -> Message) = match item {
                            R::Base => (&self.sheet_phonetic_base, Message::SheetPhoneticBaseDraft),
                            R::Occurrence => (
                                &self.sheet_phonetic_occurrence,
                                Message::SheetPhoneticOccurrenceDraft,
                            ),
                            R::Reading => (&self.sheet_phonetic_draft, Message::SheetPhoneticDraft),
                            _ => unreachable!(),
                        };
                        let mut input = text_input(&spec.label, value)
                            .size(spec.text_size)
                            .padding(spec.padding)
                            .width(spec.width)
                            .on_input_maybe(enabled.then_some(message));
                        if matches!(item, R::Reading) {
                            input = input
                                .id("ribbon-phonetic-reading")
                                .on_submit_maybe(apply.clone());
                        }
                        hint(input, spec.hint.as_str())
                    }
                    R::Show | R::Apply | R::Remove | R::PreviousCell | R::NextCell | R::SetDefault => {
                        let spec = ui_runtime::sheet_ruby_button(item);
                        let mixed = matches!(item, R::Show) && visibility_mixed;
                        let (message, active, tooltip) = match item {
                            R::Show => (
                                Message::SheetShowPhonetics(!all_visible),
                                all_visible,
                                if mixed {
                                    "表示と非表示が混在しています。押すとすべて表示します"
                                } else {
                                    spec.label.as_str()
                                },
                            ),
                            R::Apply => (Message::SubmitSheetPhonetic, false, spec.label.as_str()),
                            R::Remove => (
                                Message::RemoveSheetPhonetic,
                                false,
                                ui_runtime::sheet_ruby_field(item).hint.as_str(),
                            ),
                            R::PreviousCell | R::NextCell => (
                                Message::NavigateSheetPhonetic(matches!(item, R::NextCell)),
                                false,
                                ui_runtime::sheet_ruby_field(item).hint.as_str(),
                            ),
                            R::SetDefault => (
                                Message::SetSheetPhoneticDefault,
                                false,
                                "選択セルのルビ書式を、このシートで次に追加する読みに使います",
                            ),
                            _ => unreachable!(),
                        };
                        hint(
                            described_command_with_swatch(
                                spec,
                                if mixed { "混在" } else { &spec.label },
                                enabled.then_some(message),
                                None,
                            )
                            .style(move |_, status| selection_command_style(status, active, mixed)),
                            tooltip,
                        )
                    }
                    _ => unreachable!("formatting control in the reading row"),
                }));
        let mut common_alignment = None;
        let mut common_type = None;
        let mut common_size = None;
        let mut common_font = None;
        let mut common_color = None;
        for (index, cell) in self.selected_phonetic_cells(sheet).enumerate() {
            let alignment = cell
                .phonetic_alignment
                .unwrap_or(PhoneticAlignment::Center);
            let kind = cell.phonetic_type.unwrap_or(PhoneticType::NoConversion);
            let Style {
                size, font, color, ..
            } = self.sheet_phonetic_font_for(cell, false);
            if index == 0 {
                common_alignment = Some(alignment);
                common_type = Some(kind);
                common_size = Some(size);
                common_font = Some(font);
                common_color = Some(color);
            } else {
                common_alignment = common_alignment.filter(|&value| value == alignment);
                common_type = common_type.filter(|&value| value == kind);
                common_size = common_size.filter(|&value| value == size);
                common_font = common_font.filter(|value| *value == font);
                common_color = common_color.filter(|&value| value == color);
            }
        }
        let common_fields = [
            common_size.map(|size| size.to_string()),
            common_font,
            common_color.map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}")),
        ];
        let draft_fields = [
            self.sheet_phonetic_size.as_str(),
            self.sheet_phonetic_font.as_str(),
            self.sheet_phonetic_color.as_str(),
        ];
        let format_controls = ui_runtime::sheet_ruby_controls(state | ui_abi::SHEET_RUBY_FORMATTING);
        let formatting = row![].spacing(2).align_y(iced::Alignment::Center).extend(
            format_controls.map(
                |(item, enabled)| match item {
                    R::Alignment => {
                        let values = [
                            PhoneticAlignment::NoControl,
                            PhoneticAlignment::Left,
                            PhoneticAlignment::Center,
                            PhoneticAlignment::Distributed,
                        ];
                        let labels = ui_runtime::sheet_ruby_options(item);
                        let spec = ui_runtime::sheet_ruby_field(item);
                        let selected = common_alignment.or(self.sheet_phonetic_alignment_draft).map(|value| {
                            labels[values
                                .iter()
                                .position(|&option| option == value)
                                .unwrap_or(0)]
                        });
                        let options = if enabled { labels.as_slice() } else { &[] };
                        pick_list(options.to_vec(), selected, move |label| {
                            let index = labels
                                .iter()
                                .position(|&option| option == label)
                                .expect("known ruby alignment");
                            Message::SheetPhoneticAlignment(values[index])
                        })
                        .placeholder(if has_phonetics { "配置混在" } else { &spec.label })
                        .width(spec.width)
                        .text_size(spec.text_size)
                        .padding(spec.padding)
                        .style(toolbar_picker)
                        .into()
                    }
                    R::TextKind => {
                        let values = [
                            PhoneticType::NoConversion,
                            PhoneticType::Hiragana,
                            PhoneticType::FullWidthKatakana,
                            PhoneticType::HalfWidthKatakana,
                        ];
                        let labels = ui_runtime::sheet_ruby_options(item);
                        let spec = ui_runtime::sheet_ruby_field(item);
                        let selected = common_type.or(self.sheet_phonetic_type_draft).map(|value| {
                            labels[values
                                .iter()
                                .position(|&option| option == value)
                                .unwrap_or(0)]
                        });
                        let options = if enabled { labels.as_slice() } else { &[] };
                        pick_list(options.to_vec(), selected, move |label| {
                            let index = labels
                                .iter()
                                .position(|&option| option == label)
                                .expect("known ruby script");
                            Message::SheetPhoneticType(values[index])
                        })
                        .placeholder(if has_phonetics { "文字種混在" } else { &spec.label })
                        .width(spec.width)
                        .text_size(spec.text_size)
                        .padding(spec.padding)
                        .style(toolbar_picker)
                        .into()
                    }
                    R::Size => self.sheet_phonetic_size_field(
                        common_size,
                        has_phonetics,
                        enabled,
                        false,
                        if enabled && has_phonetics {
                            Some(Message::ApplySheetPhoneticSize)
                        } else {
                            apply.clone()
                        },
                    ),
                    R::Font | R::Color => {
                        let spec = ui_runtime::sheet_ruby_field(item);
                        let (index, on_input, on_submit): (usize, fn(String) -> Message, Message) =
                            match item {
                                R::Font => (
                                    1,
                                    Message::SheetPhoneticFontDraft,
                                    Message::ApplySheetPhoneticFont,
                                ),
                                R::Color => (
                                    2,
                                    Message::SheetPhoneticColorDraft,
                                    Message::ApplySheetPhoneticColor,
                                ),
                                _ => unreachable!(),
                            };
                        let label = match item {
                            R::Font => "読みのフォント名。Enter で適用",
                            R::Color => "読みの文字色（#RRGGBB）。Enter で適用",
                            _ => unreachable!(),
                        };
                        let dirty = self.sheet_phonetic_font_drafts_dirty[index];
                        let common = common_fields[index].as_deref();
                        let value = if dirty { draft_fields[index] } else { common.unwrap_or_default() };
                        let placeholder = if common.is_none() && has_phonetics { "混在" } else { &spec.label };
                        hint(
                            text_input(placeholder, value)
                                .width(spec.width)
                                .size(spec.text_size)
                                .padding(spec.padding)
                                .on_input_maybe(enabled.then_some(on_input))
                                .on_submit_maybe(if enabled && dirty {
                                    if has_phonetics {
                                        Some(on_submit)
                                    } else {
                                        apply.clone()
                                    }
                                } else {
                                    None
                                }),
                            label,
                        )
                    }
                    R::Emphasis => {
                        use PhoneticEmphasis::*;
                        let commands = [
                            (Bold, IconKind::Bold),
                            (Italic, IconKind::Italic),
                            (Underline, IconKind::Underline),
                            (DoubleUnderline, IconKind::DoubleUnderline),
                            (Strike, IconKind::Strike),
                        ];
                        let mut active = commands.map(|_| has_phonetics);
                        let mut any_active = commands.map(|_| false);
                        let labels = ui_runtime::sheet_ruby_emphasis_labels();
                        if !has_phonetics && let Some(cell) = text_cell {
                            let font = self.sheet_phonetic_emphasis_draft.as_ref().or_else(|| {
                                sheet.phonetic_defaults.as_ref()?.font.as_ref()
                            });
                            active = commands.map(|(emphasis, _)| {
                                font.map_or_else(
                                    || emphasis.active(cell),
                                    |font| emphasis.active_font(font),
                                )
                            });
                        }
                        for cell in self.selected_phonetic_cells(sheet) {
                            for (index, &(emphasis, _)) in commands.iter().enumerate() {
                                let on = emphasis.active(cell);
                                active[index] &= on;
                                any_active[index] |= on;
                            }
                        }
                        row![]
                            .spacing(2)
                            .extend(commands.into_iter().enumerate().map(
                                |(index, (emphasis, icon))| {
                                    let label = labels[index].as_str();
                                    let selected = active[index];
                                    let mixed = enabled && any_active[index] && !selected;
                                    hint(
                                        command_toggle_button(
                                            icon,
                                            label,
                                            enabled.then_some(Message::ToggleSheetPhonetic(emphasis)),
                                            selected,
                                        )
                                        .style(move |_, status| {
                                            selection_command_style(status, selected, mixed)
                                        }),
                                        if mixed {
                                            "読みの書式が混在しています。選択範囲の読みで有効にします"
                                        } else {
                                            label
                                        },
                                    )
                                },
                            ))
                            .into()
                    }
                    R::ResetFormat => {
                        let spec = ui_runtime::sheet_ruby_button(item);
                        hint(
                            described_command(
                                spec,
                                enabled.then_some(Message::ResetSheetPhoneticFont),
                            )
                            .style(|_, status| command_style(status, false)),
                            &spec.label,
                        )
                    }
                    R::ChooseReading => {
                        let spec = ui_runtime::sheet_ruby_field(item);
                        let current = existing.as_ref().and_then(|(base, _)| {
                            sheet_phonetic_range(
                                base,
                                &self.sheet_phonetic_base,
                                &self.sheet_phonetic_occurrence,
                            )
                        });
                        let choices: Vec<_> = existing
                            .into_iter()
                            .filter(|_| enabled)
                            .flat_map(|(base, runs)| {
                                let utf16: Vec<_> = base.encode_utf16().collect();
                                runs.iter().enumerate().filter_map(move |(index, run)| {
                                    let parent =
                                        String::from_utf16(utf16.get(run.start..run.end)?).ok()?;
                                    Some(ReadingChoice {
                                        label: format!("{}. {}（{}）", index + 1, parent, run.text),
                                        start: run.start,
                                        end: run.end,
                                    })
                                })
                            })
                            .collect();
                        let selected = choices
                            .iter()
                            .find(|choice| Some((choice.start, choice.end)) == current)
                            .cloned();
                        let reading_label = selected.as_ref().map(|choice| choice.label.clone());
                        let picker = pick_list(choices, selected, |choice: ReadingChoice| {
                            Message::SelectSheetPhonetic(choice.start, choice.end)
                        })
                        .placeholder(&spec.label)
                        .width(spec.width)
                        .text_size(spec.text_size)
                        .padding(spec.padding)
                        .style(toolbar_picker);
                        match reading_label {
                            Some(label) => widget::tooltip(
                                picker,
                                container(text(label).size(RIBBON_FIELD_TEXT_SIZE))
                                    .max_width(420)
                                    .padding([4, 7])
                                    .style(container::rounded_box),
                                widget::tooltip::Position::Top,
                            )
                            .into(),
                            None => picker.into(),
                        }
                    }
                    _ => unreachable!("reading control in the formatting row"),
                },
            ),
        );
        let preview_spec = ui_runtime::sheet_ruby_preview();
        let preview = {
            let displayed_cell = sheet.display_cell(self.selected.0, self.selected.1);
            let fill = displayed_cell
                .filter(|_| preview_parent.is_some())
                .map(|cell| cell.style.fill.unwrap_or([255; 3]));
            let sample: Element<'_, Message> = match (text_cell, preview_parent) {
                (Some(cell), Some((parent, range))) => {
                    let displayed_cell = displayed_cell.unwrap_or(cell);
                    let (mut sample, parent_size, mut previewing_print_size) = sheet_ruby_sample(
                        cell,
                        &displayed_cell.style,
                        parent,
                        range,
                        &self.sheet_phonetic_draft,
                        sheet.phonetic_defaults.as_ref(),
                    );
                    if !has_phonetics {
                        sample.phonetic_alignment =
                            self.sheet_phonetic_alignment_draft.or(sample.phonetic_alignment);
                        sample.phonetic_type = self.sheet_phonetic_type_draft.or(sample.phonetic_type);
                        if let Some(draft) = &self.sheet_phonetic_emphasis_draft {
                            apply_phonetic_emphasis_draft(&mut sample, draft);
                        }
                    }
                    if (cell_with_reading.is_some() || !has_phonetics)
                        && self.sheet_phonetic_font_drafts_dirty
                            .iter()
                            .any(|&dirty| dirty)
                    {
                        let default = sample.default_phonetic_font();
                        let reading_style = sample.phonetic_font.get_or_insert(default);
                        if self.sheet_phonetic_font_drafts_dirty[0]
                            && let Some(size) = if self.sheet_phonetic_size.trim().is_empty() {
                                cell_with_reading.map(|cell| cell.default_phonetic_font().size)
                            } else {
                                sheet_phonetic_font_size(&self.sheet_phonetic_size, self.is_legacy_xls())
                            }
                        {
                            reading_style.size = size;
                            previewing_print_size = true;
                        }
                        if self.sheet_phonetic_font_drafts_dirty[1]
                            && let Some(family) = sheet_phonetic_font_family(
                                &self.sheet_phonetic_font,
                                self.is_legacy_xls(),
                            )
                        {
                            reading_style.font = family.to_owned();
                        }
                        if self.sheet_phonetic_font_drafts_dirty[2]
                            && let Some(Some(color)) = parse_shape_color(&self.sheet_phonetic_color)
                        {
                            reading_style.color = color;
                        }
                    }
                    let hint_text = if previewing_print_size {
                        Some(preview_spec.print_size_hint.as_str())
                    } else if let Some(font) =
                        crate::cells::compact_phonetic_font_for_parent(&sample, parent_size)
                    {
                        sample.phonetic_font = Some(font);
                        Some(preview_spec.compact_hint.as_str())
                    } else {
                        None
                    };
                    let canvas = canvas(SheetCellSample::Ruby {
                        cell: Box::new(sample),
                        right_to_left: sheet.right_to_left,
                        document_language: self.doc().package.as_deref()
                            .and_then(formats::Package::document_language),
                    })
                        .width(Length::Fill)
                        .height(Length::Fill);
                    if let Some(label) = hint_text {
                        hint(canvas, label)
                    } else {
                        canvas.into()
                    }
                }
                (Some(_), None) => {
                    let label = preview_spec.invalid_parent.as_str();
                    let message = text(label).size(preview_spec.text_size);
                    match preview_range.and_then(Result::err) {
                        Some(detail) => hint(message, detail),
                        None => message.into(),
                    }
                }
                (None, _) => text(preview_spec.missing_cell.as_str())
                    .size(preview_spec.text_size)
                    .into(),
            };
            container(sample)
                .padding(preview_spec.padding)
                .width(preview_spec.width)
                .height(preview_spec.height)
                .align_x(iced::Alignment::Center)
                .align_y(iced::alignment::Vertical::Center)
                .clip(true)
                .style(move |theme| {
                    let mut style = container::rounded_box(theme);
                    if let Some([r, g, b]) = fill {
                        style.background = Some(Color::from_rgb8(r, g, b).into());
                    }
                    style
                })
        };
        group(
            preview_spec.label.as_str(),
            row![
                command(IconKind::MoveUp, "閉じる", Message::CloseSheetPhonetics),
                preview,
                column![inputs, formatting].spacing(preview_spec.row_gap)
            ]
            .align_y(iced::Alignment::Center)
            .spacing(preview_spec.preview_gap),
        )
    }

    fn word_ruby_group(&self) -> Option<Element<'_, Message>> {
        use crate::ui_abi::WordRubyControl as R;
        if self.doc().kind() != Kind::Document || self.doc().read_only {
            return None;
        }
        let cursor = self.editor.cursor();
        let state = ui_runtime::ruby_controls(
            true,
            self.word_editor.can_select_new_ruby(cursor),
            self.word_editor.ruby_at(cursor).is_some(),
            valid_ruby_drafts(&self.word_ruby, &self.word_ruby_base),
            self.word_editor.adjacent_ruby(cursor, false).is_some(),
            self.word_editor.adjacent_ruby(cursor, true).is_some(),
        );
        let apply = (state & RUBY_APPLY != 0).then_some(Message::SubmitWordRuby);
        let reading_spec = ui_runtime::word_ruby_field(R::Reading, false);
        let mut reading = text_input(&reading_spec.label, &self.word_ruby)
            .id("ribbon-word-ruby-reading")
            .size(reading_spec.text_size)
            .padding(reading_spec.padding)
            .width(reading_spec.width);
        if state & RUBY_EDIT_READING != 0 {
            reading = reading
                .on_input(Message::WordRubyDraft)
                .on_submit_maybe(apply.clone());
        }
        let base_spec = ui_runtime::word_ruby_field(R::Base, false);
        let mut base = text_input(&base_spec.label, &self.word_ruby_base)
            .size(base_spec.text_size)
            .padding(base_spec.padding)
            .width(base_spec.width);
        if state & RUBY_EDIT_BASE != 0 {
            base = base
                .on_input(Message::WordRubyBaseDraft)
                .on_submit_maybe(apply.clone());
        }
        let alignment = self.word_editor.ruby_alignment_at(cursor);
        Some(home_group(
            &ui_runtime::word_ruby_field(R::Group, false).label,
            row![
                word_ruby_command(
                    R::Focus,
                    false,
                    (state & RUBY_EDIT_READING != 0).then_some(Message::FocusWordRuby)
                ),
                column![reading, base].spacing(2),
                word_ruby_command(R::Apply, false, apply),
                word_ruby_command(
                    R::Remove,
                    false,
                    (state & RUBY_EDIT_BASE != 0).then_some(Message::RemoveWordRuby)
                ),
                word_ruby_command(
                    R::Previous,
                    false,
                    (state & RUBY_PREVIOUS != 0).then_some(Message::NavigateWordRuby(false))
                ),
                word_ruby_command(
                    R::Next,
                    false,
                    (state & RUBY_NEXT != 0).then_some(Message::NavigateWordRuby(true))
                ),
                word_ruby_alignment_picker(self.doc(), alignment, false),
                word_ruby_size_picker(
                    self.word_editor.ruby_size_at(cursor),
                    alignment.is_some(),
                    false
                ),
            ]
            .spacing(3)
            .align_y(iced::Alignment::Center),
        ))
    }

    fn shape_guide_group(&self, shape: &Shape) -> Option<Element<'_, Message>> {
        let guides = self.shape_adjustment_guides(shape);
        let (selected, default) = self.selected_shape_guide(&guides)?;
        let value = self.shape_guide_value(shape, selected, default).to_string();
        let mut draft = text_input("値", self.shape_guide_draft.as_deref().unwrap_or(&value))
            .size(11)
            .padding(4)
            .width(76);
        if !self.doc().read_only {
            draft = draft
                .on_input(Message::ShapeGuideDraft)
                .on_submit(Message::ApplyShapeGuide);
        }
        Some(group(
            "図形の調整値",
            row![
                pick_list(
                    guides.iter().map(|&(key, _)| key).collect::<Vec<_>>(),
                    Some(selected),
                    Message::ShapeGuideChoice
                )
                .text_size(11)
                .padding(4),
                draft,
                command_toggle(
                    IconKind::Sheet,
                    "適用",
                    (!self.doc().read_only && self.shape_guide_draft.is_some())
                        .then_some(Message::ApplyShapeGuide),
                    false
                ),
            ]
            .spacing(4),
        ))
    }

    fn shape_line_end_controls(shape: &Shape) -> Element<'static, Message> {
        const ENDS: [(&str, &str); 6] = [
            ("なし", "none"),
            ("三角", "triangle"),
            ("開いた矢印", "arrow"),
            ("くぼみ付き矢印", "stealth"),
            ("ひし形", "diamond"),
            ("楕円", "oval"),
        ];
        let controls = |tail: bool, label: &'static str| {
            let end = shape.line_ends[usize::from(tail)].as_ref();
            let kind = end.map_or("none", |end| end.kind.as_str());
            let picker = pick_list(
                ENDS.map(|(label, _)| label),
                ENDS.iter()
                    .find(|(_, key)| *key == kind)
                    .map(|(label, _)| *label),
                move |label| {
                    Message::ShapeLineEnd(
                        tail,
                        LineEndEdit::Kind(
                            ENDS.iter()
                                .find(|(name, _)| *name == label)
                                .map_or("none", |(_, key)| *key),
                        ),
                    )
                },
            )
            .placeholder("元の種類")
            .text_size(11)
            .padding(4);
            let mut fields = column![row![text(label).size(9), picker].spacing(4)].spacing(3);
            if let Some(end) = end.filter(|end| end.kind != "none") {
                let size = |length: bool, current: &str| {
                    let labels = if length {
                        ["短い", "標準長", "長い"]
                    } else {
                        ["狭い", "標準幅", "広い"]
                    };
                    let classes = ["sm", "med", "lg"];
                    pick_list(
                        labels,
                        classes
                            .iter()
                            .position(|class| *class == current)
                            .map(|i| labels[i]),
                        move |label| {
                            let class = labels
                                .iter()
                                .position(|option| *option == label)
                                .map_or("med", |i| classes[i]);
                            Message::ShapeLineEnd(
                                tail,
                                if length {
                                    LineEndEdit::Length(class)
                                } else {
                                    LineEndEdit::Width(class)
                                },
                            )
                        },
                    )
                    .placeholder(if length { "元の長さ" } else { "元の幅" })
                    .text_size(11)
                    .padding(4)
                };
                fields =
                    fields.push(row![size(false, &end.width), size(true, &end.length)].spacing(3));
            }
            fields
        };
        group(
            "線の端点",
            row![controls(false, "始点"), controls(true, "終点")].spacing(4),
        )
    }
    fn shape_stroke_controls(&self, stroke: &ShapeStroke) -> Element<'_, Message> {
        let style = stroke.style;
        let cap = match style.cap {
            None => "線端 既定",
            Some(StrokeCap::Flat) => "平端",
            Some(StrokeCap::Round) => "丸端",
            Some(StrokeCap::Square) => "角端",
        };
        let join = match style.join {
            None => "接合 既定",
            Some(StrokeJoin::Miter) => "マイター",
            Some(StrokeJoin::Round) => "丸接合",
            Some(StrokeJoin::Bevel) => "面取り",
        };
        let mut controls = row![
            pick_list(
                ["線端 既定", "平端", "丸端", "角端"],
                Some(cap),
                |cap| {
                    Message::ShapeStrokeCap(match cap {
                        "平端" => Some(StrokeCap::Flat),
                        "丸端" => Some(StrokeCap::Round),
                        "角端" => Some(StrokeCap::Square),
                        _ => None,
                    })
                }
            )
            .text_size(11)
            .padding(4),
            pick_list(
                ["接合 既定", "マイター", "丸接合", "面取り"],
                Some(join),
                |join| Message::ShapeStrokeJoin(match join {
                    "マイター" => Some(StrokeJoin::Miter),
                    "丸接合" => Some(StrokeJoin::Round),
                    "面取り" => Some(StrokeJoin::Bevel),
                    _ => None,
                })
            )
            .text_size(11)
            .padding(4)
        ]
        .spacing(4);
        if (stroke.width * 12700.).round() > 0. {
            let choices = series::MARKER_DASHES
                .iter()
                .filter(|(_, preset)| !preset.is_empty() && !preset.starts_with("sys"));
            let selected = choices.clone().find_map(|(label, preset)| {
                (crate::shapes::preset_line_dash(preset, stroke.width) == stroke.dash)
                    .then_some(*label)
            });
            controls = controls.push(
                pick_list(
                    choices.map(|(label, _)| *label).collect::<Vec<_>>(),
                    selected,
                    |label| {
                        let preset = series::MARKER_DASHES
                            .iter()
                            .find(|(name, _)| *name == label)
                            .map_or("solid", |(_, preset)| *preset);
                        Message::ShapeStrokeDash(preset)
                    },
                )
                .placeholder("カスタム破線")
                .text_size(11)
                .padding(4),
            );
        }
        let mut details = row![].spacing(4);
        if matches!(style.join, None | Some(StrokeJoin::Miter)) {
            let saved = style
                .miter_limit
                .map(|limit| limit.to_string())
                .unwrap_or_default();
            details = details
                .push(
                    text_input("既定", self.shape_miter_draft.as_deref().unwrap_or(&saved))
                        .on_input(Message::ShapeMiterDraft)
                        .on_submit(Message::ApplyShapeMiter)
                        .width(55)
                        .size(11)
                        .padding(4),
                )
                .push(compact(IconKind::Save, "角制限", Message::ApplyShapeMiter));
        }
        if (stroke.width * 12700.).round() > 0. {
            let pairs: Vec<_> = stroke
                .dash
                .chunks_exact(2)
                .map(|pair| {
                    [pair[0], pair[1]]
                        .map(|length| (length / stroke.width * 100_000.).round() as u32)
                })
                .collect();
            let saved = series::custom_marker_dash_text(&pairs);
            details = details
                .push(hint(
                    text_input(
                        "400:300,100:200",
                        self.shape_dash_draft.as_deref().unwrap_or(&saved),
                    )
                    .on_input(Message::ShapeDashDraft)
                    .on_submit(Message::ApplyShapeDash)
                    .width(106)
                    .size(11)
                    .padding(4),
                    "カスタム破線（線:隙間、線幅に対する百分率）",
                ))
                .push(compact(IconKind::Save, "破線適用", Message::ApplyShapeDash));
        }
        group("線種 / 線端 / 接合", column![controls, details].spacing(3))
    }
    pub(super) fn refresh_word_editor(&mut self) {
        self.word_editor = super::word_editor::Settings::read(self.doc()).unwrap_or_default();
    }
    pub(super) fn sync_paragraph_format(&mut self) {
        if let Some(index) = self.document_paragraph_index()
            && let Content::Text(paragraphs) = &self.doc().content
            && !self.word_editor.matches_paragraph_style(
                self.editor.cursor().position.line,
                &paragraphs[index].style,
            )
        {
            self.refresh_word_editor();
        }
        if let Some(index) = self.document_paragraph_index()
            && let Content::Text(paragraphs) = &self.doc().content
        {
            let paragraph = &paragraphs[index];
            let character = self.word_ribbon_style(&paragraph.style);
            let font = character.font.clone();
            let size = character.size.to_string();
            let format = &paragraph.format;
            let before = format
                .before_lines
                .filter(|_| !format.before_auto)
                .map_or_else(
                    || format.before.to_string(),
                    |lines| (lines as f32 / 100.).to_string(),
                );
            let after = format
                .after_lines
                .filter(|_| !format.after_auto)
                .map_or_else(
                    || {
                        format
                            .after
                            .unwrap_or(if paragraph.text.is_empty() {
                                0.
                            } else {
                                paragraph.style.size * 0.35
                            })
                            .to_string()
                    },
                    |lines| (lines as f32 / 100.).to_string(),
                );
            let spacing_units = [
                (format.before_auto, format.before_lines),
                (format.after_auto, format.after_lines),
            ]
            .map(|(automatic, lines)| {
                if automatic {
                    "自動"
                } else if lines.is_some() {
                    "行"
                } else {
                    "pt"
                }
            });
            let (rule, line) = match paragraph.format.line {
                None => ("倍数", 1.),
                Some(ParagraphLineSpacing::Multiple(n)) => ("倍数", n),
                Some(ParagraphLineSpacing::Exact(n)) => ("固定 pt", n),
                Some(ParagraphLineSpacing::AtLeast(n)) => ("最小 pt", n),
            };
            let indent = paragraph.format.indent;
            let points = indent.points(paragraph.style.size);
            let unit = |chars: Option<f32>, pt| {
                if self.paragraph_indent_unit == "文字" {
                    chars
                        .filter(|n| *n != 0.)
                        .unwrap_or(pt / paragraph.style.size.max(0.1))
                } else {
                    pt
                }
            };
            let left = unit(indent.left_chars, points.left).to_string();
            let right = unit(indent.right_chars, points.right).to_string();
            let first = unit(indent.first_line_chars, points.first_line).to_string();
            let range = self.document_paragraph_range();
            let shading_matches = range.clone().is_none_or(|range| {
                paragraphs[range].iter().all(|paragraph| {
                    paragraph.format.word_shading == format.word_shading
                        && paragraph.format.word_shading_pattern == format.word_shading_pattern
                })
            });
            let shading = match (
                shading_matches,
                format.word_shading,
                format.word_shading_pattern,
            ) {
                (true, Some([r, g, b]), _) => format!("#{r:02X}{g:02X}{b:02X}"),
                (true, None, None) => "なし".into(),
                _ => String::new(),
            };
            let border_drafts = ParagraphBorderField::ALL.map(|field| {
                let mut values = range.clone().into_iter().flat_map(|range| {
                    paragraphs[range]
                        .iter()
                        .filter_map(|paragraph| paragraph.format.word_borders.as_ref())
                        .flat_map(|borders| borders.iter_edges().enumerate())
                        .filter(|(index, _)| field.supports_edge(*index))
                        .filter_map(|(_, edge)| edge.as_ref())
                        .map(|(edge, space)| field.text(edge, *space))
                });
                values.next().map(|first| {
                    if values.all(|value| value == first) {
                        first
                    } else {
                        String::new()
                    }
                })
            });
            let mut foregrounds = range.into_iter().flat_map(|range| {
                paragraphs[range].iter().filter_map(|paragraph| {
                    paragraph
                        .format
                        .word_shading_pattern
                        .map(|(_, color)| color)
                })
            });
            let foreground = foregrounds
                .next()
                .filter(|first| foregrounds.all(|color| color == *first))
                .map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}"))
                .unwrap_or_default();
            self.paragraph_before = before;
            self.paragraph_shading_draft = shading;
            self.paragraph_pattern_color_draft = foreground;
            self.paragraph_border_drafts = border_drafts;
            self.paragraph_left = left;
            self.paragraph_right = right;
            self.paragraph_first = first;
            self.paragraph_after = after;
            self.paragraph_line = line.to_string();
            self.paragraph_rule = rule;
            self.paragraph_spacing_dirty = [false; 3];
            self.paragraph_spacing_units = spacing_units;
            self.font_name = font;
            self.font_size = size;
        }
    }
    fn word_ribbon_style<'a>(&'a self, fallback: &'a Style) -> &'a Style {
        let cursor = self.editor.cursor();
        let selection = cursor.selection.filter(|anchor| *anchor != cursor.position);
        if selection.is_none()
            && let Some(style) = &self.word_typing_style
        {
            return style;
        }
        let position = selection
            .filter(|anchor| {
                (anchor.line, anchor.column) < (cursor.position.line, cursor.position.column)
            })
            .unwrap_or(cursor.position);
        self.word_editor
            .style_at(
                position.line,
                position.column,
                selection.is_none() && self.word_editor.ruby_at(cursor).is_none(),
            )
            .unwrap_or(fallback)
    }
    pub(super) fn document_paragraph_index(&self) -> Option<usize> {
        self.document_paragraph_position().map(|(index, _)| index)
    }

    /// Paragraph index and logical line within it (after manual breaks).
    pub(super) fn document_paragraph_position(&self) -> Option<(usize, usize)> {
        let Content::Text(paragraphs) = &self.doc().content else {
            return None;
        };
        let mut line = self.editor.cursor().position.line;
        for (index, paragraph) in paragraphs.iter().enumerate() {
            let lines = paragraph.text.bytes().filter(|ch| *ch == b'\n').count() + 1;
            if line < lines {
                return Some((index, line));
            }
            line -= lines;
        }
        paragraphs.len().checked_sub(1).map(|index| (index, line))
    }
    fn picture_luminance_controls(&self) -> Element<'_, Message> {
        group(
            "明るさ・コントラスト",
            text_input("-100〜100, -100〜100", &self.picture_luminance)
                .size(14)
                .padding(3)
                .width(200)
                .on_input(Message::PictureLuminanceDraft)
                .on_submit(Message::ApplyPictureLuminance),
        )
    }

    fn sheet_print_targets(&self) -> ui_runtime::PrintTargetControls {
        ui_runtime::print_target_controls(
            self.on_chart_sheet(),
            self.selected_chart.is_some()
                || self.selected_group_chart().is_some()
                || self.print_target == PrintTarget::SelectedChart,
            self.print_target,
        )
    }

    fn sheet_print_scope_picker(
        &self,
        targets: ui_runtime::PrintTargetControls,
        compact: bool,
        scope_width: Option<u32>,
    ) -> widget::Row<'_, Message> {
        #[derive(Clone, PartialEq)]
        enum Choice {
            Sheet(String, bool),
            All,
            Invert,
            Active,
        }
        impl std::fmt::Display for Choice {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                match self {
                    Self::Sheet(name, selected) => write!(f, "{} {name}", if *selected { "✓" } else { "□" }),
                    Self::All => f.write_str("すべて選択"),
                    Self::Invert => f.write_str("選択を反転"),
                    Self::Active => f.write_str("現在のシートのみ"),
                }
            }
        }
        let sheet_menu = targets.sheet_menu.then(|| {
            let Content::Sheets(sheets) = &self.doc().content else {
                unreachable!("sheet print controls")
            };
            let choices = [Choice::All, Choice::Invert, Choice::Active].into_iter()
                .chain(sheets.iter().filter(|sheet| sheet.visibility.visible())
                    .map(|sheet| Choice::Sheet(sheet.name.clone(), self.print_sheet_names.contains(&sheet.name))))
                .chain(
                    self.print_sheet_names
                        .iter()
                        .filter(|name| {
                            !sheets
                                .iter()
                                .any(|sheet| sheet.visibility.visible() && &sheet.name == *name)
                        })
                        .map(|name| Choice::Sheet(name.clone(), true)),
                )
                .collect::<Vec<_>>();
            let menu = ui_runtime::print_field(if compact {
                PrintField::SheetMenuCompact
            } else {
                PrintField::SheetMenu
            });
            pick_list(choices, None::<Choice>, |choice| match choice {
                Choice::Sheet(name, _) => Message::TogglePrintSheet(name),
                Choice::All => Message::AllPrintSheets,
                Choice::Invert => Message::InvertPrintSheets,
                Choice::Active => Message::OnlyActivePrintSheet,
            })
            .placeholder(
                menu.label
                    .replace("{count}", &self.print_sheet_names.len().to_string()),
            )
            .text_size(menu.text_size)
            .padding(menu.padding)
            .width(menu.width)
            .into()
        });
        let scope = ui_runtime::print_field(if compact {
            PrintField::SheetScopeCompact
        } else {
            PrintField::SheetScope
        });
        row![
            pick_list(targets.options, Some(targets.current), Message::PrintTarget)
                .text_size(scope.text_size)
                .padding(scope.padding)
                .style(toolbar_picker)
                .width(scope_width.unwrap_or(scope.width))
        ]
        .extend(sheet_menu)
        .spacing(4)
        .align_y(iced::Alignment::Center)
    }

    fn sheet_print_target_controls(&self) -> Element<'_, Message> {
        let targets = self.sheet_print_targets();
        let can_ignore_area = targets.ignore_area;
        column![
            self.sheet_print_scope_picker(targets, false, None),
            self.print_copy_controls()
                .push(self.ignore_print_area_checkbox(can_ignore_area))
        ]
        .spacing(5)
        .into()
    }
    fn print_copy_controls(&self) -> widget::Row<'_, Message> {
        let copies = ui_runtime::print_field(PrintField::Copies);
        let editable = !self.doc().read_only;
        row![
            text(&copies.label).size(copies.height),
            described_print_input(copies, "1", &self.print_copies_draft)
                .on_input_maybe(editable.then_some(Message::PrintCopiesDraft))
                .on_submit_maybe(editable.then_some(Message::ApplyPrintCopies)),
            described_command(
                ui_runtime::print_button(PrintButton::ApplySettings),
                editable.then_some(Message::ApplyPrintCopies),
            ),
        ]
        .spacing(4)
        .align_y(iced::Alignment::Center)
    }
    fn ignore_print_area_checkbox<'a>(&self, available: bool) -> widget::Checkbox<'a, Message> {
        print_checkbox(PrintToggle::IgnoreArea, available && self.ignore_print_area)
            .on_toggle_maybe(available.then_some(Message::IgnorePrintArea))
    }
    fn sheet_print_resolution_controls(&self) -> Element<'_, Message> {
        let editable = !self.doc().read_only;
        let field = |axis: usize, item| {
            let spec = ui_runtime::print_field(item);
            row![
                text(&spec.label).size(spec.height),
                described_print_input(
                    spec,
                    ui_runtime::file_print_label(FilePrintLabel::AutomaticResolution),
                    &self.print_dpi_draft[axis],
                )
                    .on_input_maybe(
                        editable.then_some(move |value| Message::PrintDpiDraft(axis, value))
                    )
                    .on_submit_maybe(editable.then_some(Message::ApplyPrintDpi)),
            ]
            .spacing(4)
            .align_y(iced::Alignment::Center)
        };
        row![
            column![
                field(0, PrintField::HorizontalDpi),
                field(1, PrintField::VerticalDpi)
            ]
            .spacing(3),
            described_command(
                ui_runtime::print_button(PrintButton::ApplySettings),
                editable.then_some(Message::ApplyPrintDpi),
            ),
        ]
        .spacing(4)
        .align_y(iced::Alignment::Center)
        .into()
    }
    fn print_feed_controls(settings: &PrintSettings, chart: bool) -> Element<'static, Message> {
        let source_style = ui_runtime::print_field(PrintField::PaperSource);
        let duplex_style = ui_runtime::print_field(PrintField::Duplex);
        let mut sources: Vec<_> = ui_runtime::print_feed_options(PrintField::PaperSource)
            .iter()
            .map(|(id, label)| PrintFeedChoice((*id != 0).then_some(*id as i16), label.clone()))
            .collect();
        let source = sources
            .iter()
            .find(|choice| choice.0 == settings.paper_source)
            .cloned()
            .unwrap_or_else(|| {
                let id = settings.paper_source.expect("default tray in Wasm");
                let label = ui_runtime::file_print_label(FilePrintLabel::CustomTray)
                    .replace("{id}", &id.to_string());
                let source = PrintFeedChoice(Some(id), label);
                sources.push(source.clone());
                source
            });
        let duplex: Vec<_> = ui_runtime::print_feed_options(PrintField::Duplex)
            .iter()
            .map(|(code, label)| {
                let value = match code {
                    0 => None,
                    1 => Some(PrintDuplex::SingleSided),
                    2 => Some(PrintDuplex::LongEdge),
                    3 => Some(PrintDuplex::ShortEdge),
                    _ => unreachable!("print duplex code"),
                };
                PrintFeedChoice(value, label.clone())
            })
            .collect();
        let selected_duplex = duplex.iter().find(|choice| choice.0 == settings.duplex).cloned();
        column![
            pick_list(sources, Some(source), move |choice| {
                if chart {
                    Message::ChartPrintSetup(ChartPrintOption::PaperSource(choice.0))
                } else {
                    Message::SheetPrintPaperSource(choice.0)
                }
            })
            .text_size(source_style.text_size)
            .padding(source_style.padding)
            .width(source_style.width)
            .style(toolbar_picker),
            pick_list(duplex, selected_duplex, move |choice| {
                if chart {
                    Message::ChartPrintSetup(ChartPrintOption::Duplex(choice.0))
                } else {
                    Message::SheetPrintDuplex(choice.0)
                }
            })
            .text_size(duplex_style.text_size)
            .padding(duplex_style.padding)
            .width(duplex_style.width)
            .style(toolbar_picker),
        ]
        .spacing(3)
        .into()
    }
    fn slide_print_target_controls(&self) -> Element<'_, Message> {
        let names = formats::pptx::saved_show_names(self.doc());
        let has_saved_show =
            !names.is_empty() || formats::pptx::has_saved_show_selection(self.doc());
        let target = column![
            row![
                pick_list(
                    ui_runtime::slide_print_target_options(has_saved_show),
                    Some(self.slide_print_target),
                    Message::SlidePrintTarget
                )
                .text_size(RIBBON_FIELD_TEXT_SIZE)
                .padding(RIBBON_FIELD_PADDING)
                .width(172),
                print_checkbox(PrintToggle::IncludeHiddenSlides, self.include_hidden_slides)
                    .on_toggle(Message::IncludeHiddenSlides)
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center)
        ]
        .spacing(3);
        let target = if self.slide_print_target == SlidePrintTarget::Range {
            target.push(
                print_input(PrintField::SlideRange, &self.slide_print_range)
                    .on_input(Message::SlidePrintRange),
            )
        } else if self.slide_print_target == SlidePrintTarget::SavedShow {
            if names.is_empty() {
                target
            } else {
                let show = ui_runtime::print_field(PrintField::SlideShow);
                target.push(
                    row![
                        pick_list(names, self.slide_print_show.clone(), |name| {
                            Message::SlidePrintShow(Some(name))
                        })
                        .placeholder(&show.label)
                        .text_size(RIBBON_FIELD_TEXT_SIZE)
                        .padding(RIBBON_FIELD_PADDING)
                        .width(172),
                        described_command(
                            ui_runtime::print_button(PrintButton::DefaultSlideShow),
                            Some(Message::SlidePrintShow(None)),
                        ),
                    ]
                    .spacing(6)
                    .align_y(iced::Alignment::Center),
                )
            }
        } else {
            target
        };
        row![target, self.print_copy_controls()].spacing(6).into()
    }
    fn chart_paint_controls(&self, target: ChartPaintTarget) -> Element<'_, Message> {
        let editable = !self.doc().read_only;
        let (drafts, dash, custom_dash) = self.chart_paint_drafts_for(target);
        type ChartPaintCommands = (
            &'static str,
            Message,
            Message,
            fn(usize, String) -> Message,
            fn(&'static str) -> Message,
            fn(String) -> Message,
        );
        let (title, apply, reset, paint_message, dash_message, custom_message): ChartPaintCommands =
            match target {
                ChartPaintTarget::Legend => (
                    "凡例の背景と枠線",
                    Message::ApplyLegendPaint,
                    Message::ResetLegendPaint,
                    Message::LegendPaintDraft,
                    Message::LegendLineDash,
                    Message::LegendCustomDash,
                ),
                ChartPaintTarget::Plot => (
                    "プロット領域の背景と枠線",
                    Message::ApplyPlotPaint,
                    Message::ResetPlotPaint,
                    Message::PlotPaintDraft,
                    Message::PlotLineDash,
                    Message::PlotCustomDash,
                ),
                ChartPaintTarget::Area => (
                    "グラフ全体の背景と枠線",
                    Message::ApplyAreaPaint,
                    Message::ResetAreaPaint,
                    Message::AreaPaintDraft,
                    Message::AreaLineDash,
                    Message::AreaCustomDash,
                ),
            };
        let field = |label, placeholder, index: usize| {
            row![
                text(label).size(9),
                text_input(placeholder, drafts[index].as_str())
                    .on_input_maybe(editable.then_some(move |value| paint_message(index, value)))
                    .on_submit_maybe(editable.then_some(apply.clone()))
                    .size(10)
                    .padding(3)
                    .width(84),
            ]
            .spacing(3)
            .align_y(iced::Alignment::Center)
        };
        group(
            title,
            row![
                column![
                    field("背景", "#RRGGBBAA", 0),
                    field("枠線", "#RRGGBBAA", 1),
                    field("線幅", "pt", 2),
                ]
                .spacing(2),
                column![
                    text("線種").size(9),
                    pick_list(
                        series::MARKER_DASHES
                            .iter()
                            .filter(|&&(label, _)| editable || label == dash)
                            .map(|&(label, _)| label)
                            .collect::<Vec<_>>(),
                        Some(dash),
                        dash_message,
                    )
                    .text_size(10)
                    .padding(3)
                    .width(100),
                ]
                .spacing(2)
                .extend((dash == series::CUSTOM_MARKER_DASH).then(|| {
                    text_input("400:300,100:200", custom_dash)
                        .on_input_maybe(editable.then_some(custom_message))
                        .on_submit_maybe(editable.then_some(apply.clone()))
                        .size(10)
                        .padding(3)
                        .width(100)
                        .into()
                })),
                column![
                    command_toggle(
                        IconKind::Save,
                        "適用",
                        editable.then_some(apply.clone()),
                        false
                    ),
                    command_toggle(IconKind::Undo, "戻す", Some(reset), false),
                ]
                .spacing(2),
            ]
            .spacing(4),
        )
    }

    fn chart_background_gradient_controls(&self, target: usize) -> Element<'_, Message> {
        let editable = !self.doc().read_only;
        let drafts = &self.chart_background_gradient_drafts[target];
        let apply = Message::ApplyChartBackgroundGradient(target);
        let field = |index: usize| {
            let spec = ui_runtime::chart_gradient_spec(3 + index);
            let input = text_input(&spec.label, &drafts[index])
                .on_input_maybe(editable.then_some(move |value| {
                    Message::ChartBackgroundGradientDraft(target, index, value)
                }))
                .on_submit_maybe(editable.then_some(apply.clone()))
                .size(spec.text_size)
                .padding(spec.padding)
                .width(spec.width);
            if spec.hint.is_empty() {
                input.into()
            } else {
                hint(input, &spec.hint)
            }
        };
        group(
            &ui_runtime::chart_gradient_spec(target).label,
            row![
                column![field(0), row![field(1), field(2)].spacing(3),].spacing(2),
                command_toggle(
                    IconKind::Save,
                    &ui_runtime::chart_gradient_spec(6).label,
                    editable.then_some(apply),
                    false
                ),
            ]
            .spacing(4),
        )
    }

    fn chart_shadow_controls(
        &self,
        chart: &Chart,
        target: ChartPaintTarget,
    ) -> Element<'_, Message> {
        let title = match target {
            ChartPaintTarget::Area => "グラフ全体の影",
            ChartPaintTarget::Plot => "プロット領域の影",
            ChartPaintTarget::Legend => "凡例の影",
        };
        let editable = !self.doc().read_only;
        let shadow = target.shadow(chart);
        let draft = &self.chart_shadow_drafts[target.index()];
        let geometry = shadow
            .map(|shadow| {
                let [x, y] = shadow.offset;
                format!(
                    "{:.2}, {:.2}, {:.2}",
                    y.atan2(x).to_degrees().rem_euclid(360.),
                    x.hypot(y),
                    shadow.blur
                )
            })
            .unwrap_or_default();
        let color = shadow
            .map(|shadow| {
                let [r, g, b, a] = shadow.color;
                format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
            })
            .unwrap_or_default();
        let apply = editable.then_some(Message::ApplyChartShadow(target, false));
        group(
            title,
            row![
                column![
                    text_input("方向°, 距離pt, ぼかしpt", draft.geometry.as_deref().unwrap_or(&geometry))
                        .on_input_maybe(editable.then_some(move |value| Message::ChartShadowGeometry(target, value)))
                        .on_submit_maybe(apply.clone()).width(135).size(10).padding(3),
                    text_input("#RRGGBBAA", draft.color.as_deref().unwrap_or(&color))
                        .on_input_maybe(editable.then_some(move |value| Message::ChartShadowColor(target, value)))
                        .on_submit_maybe(apply.clone()).width(135).size(10).padding(3),
                    checkbox(draft.rotate.unwrap_or_else(|| shadow.is_none_or(|shadow| shadow.rotate_with_shape)))
                        .label("図形と一緒に回転").size(13).text_size(10)
                        .on_toggle_maybe(editable.then_some(move |value| Message::ChartShadowRotation(target, value))),
                ].spacing(2),
                column![
                    command_toggle(IconKind::Save, "適用", apply, false),
                    command_toggle(IconKind::Undo, "解除", (editable && shadow.is_some()).then_some(Message::ApplyChartShadow(target, true)), false),
                ].spacing(2),
            ].spacing(4),
        )
    }

    fn plot_layout_controls(&self) -> Element<'_, Message> {
        use IconKind::{Save, Undo};
        group(
            "プロット領域（左・上・幅・高さ %）",
            column![
                row![
                    pick_list(
                        ["内側", "外側"],
                        Some(if self.plot_layout_inner {
                            "内側"
                        } else {
                            "外側"
                        }),
                        |target| Message::PlotLayoutTarget(target == "内側")
                    )
                    .text_size(10)
                    .padding(3),
                    text_input("20, 15, 65, 70", self.plot_layout_draft.as_str())
                        .on_input_maybe((!self.doc().read_only).then_some(Message::PlotLayoutDraft))
                        .on_submit_maybe(
                            (!self.doc().read_only).then_some(Message::ApplyPlotLayout)
                        )
                        .size(10)
                        .padding(3)
                        .width(110),
                ]
                .spacing(3),
                row![
                    command_toggle(
                        Save,
                        "適用",
                        (!self.doc().read_only).then_some(Message::ApplyPlotLayout),
                        false
                    ),
                    command_toggle(
                        Undo,
                        "自動",
                        (!self.doc().read_only).then_some(Message::AutoPlotLayout),
                        false
                    ),
                ]
                .spacing(3),
            ]
            .spacing(2),
        )
    }

    fn pie_legend_control(&self, chart: &Chart) -> Option<Element<'_, Message>> {
        if !chart.series_legend || !matches!(chart.kind.as_str(), "円" | "ドーナツ") {
            return None;
        }
        let index = self.pie_legend_point(chart);
        let editable = !self.doc().read_only;
        let visible = index
            .is_some_and(|index| !formats::hidden_legend_entries(chart, true).contains(&index));
        Some(group(
            "凡例項目",
            column![
                small_field_editable(
                    editable,
                    "点番号",
                    &self.pie_label_point,
                    Message::PieLabelPointDraft,
                    45.
                ),
                checkbox(visible)
                    .label("凡例に表示")
                    .text_size(10)
                    .on_toggle_maybe(
                        (editable && index.is_some()).then_some(Message::ChartPointLegendVisible)
                    ),
            ]
            .spacing(4),
        ))
    }

    fn series_legend_control(&self, chart: &Chart) -> Option<Element<'_, Message>> {
        let index = self.chart_series_index;
        (chart.series_legend
            && !matches!(chart.kind.as_str(), "円" | "ドーナツ")
            && index < chart.series.len())
        .then(|| {
            let visible = !formats::hidden_legend_entries(chart, false).contains(&(index as u32));
            group(
                "選択系列",
                checkbox(visible)
                    .label("凡例に表示")
                    .text_size(10)
                    .on_toggle_maybe(
                        (!self.doc().read_only).then_some(Message::ChartSeriesLegendVisible),
                    ),
            )
        })
    }

    fn legend_text_controls(&self) -> Element<'_, Message> {
        group(
            "凡例の文字",
            row![
                column![
                    row![
                        text_input("フォント", &self.legend_font)
                            .on_input(Message::LegendFontDraft)
                            .size(11)
                            .padding(3)
                            .width(135),
                        text_input("pt", &self.legend_size)
                            .on_input(Message::LegendSizeDraft)
                            .size(11)
                            .padding(3)
                            .width(40)
                    ]
                    .spacing(3),
                    row![
                        checkbox(self.legend_bold)
                            .label("太字")
                            .text_size(10)
                            .on_toggle(Message::LegendBoldDraft),
                        checkbox(self.legend_italic)
                            .label("斜体")
                            .text_size(10)
                            .on_toggle(Message::LegendItalicDraft),
                        text_input("#RRGGBB", &self.legend_color)
                            .on_input(Message::LegendColorDraft)
                            .size(10)
                            .padding(3)
                            .width(78)
                    ]
                    .spacing(4)
                ]
                .spacing(4),
                column![
                    compact(IconKind::Save, "適用", Message::ApplyLegendText),
                    compact(IconKind::Undo, "戻す", Message::ResetLegendText)
                ]
            ]
            .spacing(5),
        )
    }
    pub(super) fn visible_ribbon_tabs(&self) -> u32 {
        ui_runtime::ribbon_visibility(
            self.doc().kind(),
            self.selected_chart.is_some(),
            self.selected_picture.is_some(),
            self.selected_shape.is_some() || self.selected_group.is_some(),
            self.on_chart_sheet(),
        )
    }

    pub(super) fn ribbon_view(&self, pane: crate::ui_abi::WorkspacePane) -> Element<'_, Message> {
        use crate::ui_abi::{
            HeaderItem, RIBBON_HEADER_COMPACT_PREVIEW, RIBBON_HEADER_SHEET_SCOPE,
            RIBBON_HEADER_SPLIT_TABS, RIBBON_HEADER_WRAP, RIBBON_REGION_COMMANDS,
            RIBBON_REGION_DIVIDER, RIBBON_REGION_HEADER, WorkspacePane,
        };
        let preview = pane == WorkspacePane::PrintPreview;
        let kind = self.doc().kind();
        let multiple_documents = self.tabs.len() > 1;
        let (header_flags, regions) = ui_runtime::ribbon_regions(
            preview,
            self.ribbon_collapsed,
            kind,
            self.preview_viewport.width,
            multiple_documents,
        );
        let split_tabs = header_flags & RIBBON_HEADER_SPLIT_TABS != 0;
        let compact = (header_flags & RIBBON_HEADER_COMPACT_PREVIEW != 0)
            .then(ui_runtime::preview_compact_widths);
        let chart_sheet = self.on_chart_sheet();
        let accent = match kind {
            Kind::Spreadsheet => Color::from_rgb8(24, 104, 69),
            Kind::Document => Color::from_rgb8(35, 91, 155),
            Kind::Presentation => Color::from_rgb8(166, 66, 40),
        };
        let visible = if preview {
            0
        } else {
            self.visible_ribbon_tabs()
        };
        let active_tab = ui_runtime::ribbon_active_tab(self.ribbon_tab, visible, chart_sheet);
        let appearance = ui_runtime::ribbon_tab_appearance(active_tab, self.ribbon_collapsed);
        let compact_sheet = !preview && matches!(kind, Kind::Spreadsheet);
        let mut strip = ui_runtime::ribbon_strip();
        if compact_sheet {
            strip.height = SHEET_HEADER_HEIGHT + 4;
        }
        let header_command = |item, action| header_command(item, action, compact_sheet);
        let tab_strip = move |size: iced::Size| {
            let overflow = ui_runtime::ribbon_tab_viewport(visible, size.width);
            let mut tabs = row![]
                .spacing(strip.spacing)
                .align_y(iced::Alignment::Center);
            for index in ui_runtime::ribbon_tab_order(visible) {
                let spec = ui_runtime::ribbon_tab(index);
                let tab_bit = 1 << index;
                let active = appearance.selected & tab_bit != 0;
                let tinted = appearance.tinted & tab_bit != 0;
                let surface = appearance.surface & tab_bit != 0;
                let width = u32::from(spec.width);
                let caption: Element<'_, Message> = if compact_sheet {
                    container(text(spec.label.as_str()).size(f32::from(spec.text_size)))
                        .center(Length::Fill)
                        .into()
                } else {
                    raster_icon_caption(
                        ui_runtime::ribbon_tab_raster(index, tinted.then_some(kind)),
                        &spec.label,
                        spec.icon_size.into(),
                        spec.text_size.into(),
                    )
                };
                let tab = hint(
                        column![
                            button(caption)
                            .on_press(Message::RibbonTab(&spec.name))
                            .height(if compact_sheet { SHEET_HEADER_HEIGHT } else { u32::from(spec.height) })
                            .width(width)
                            .padding(spec.padding)
                            .style(move |_, status| {
                                let mut style = toolbar_button(status);
                                if tinted {
                                    style.text_color = accent;
                                    if status == button::Status::Active {
                                        style.background = if surface {
                                            Some(RIBBON_SURFACE.into())
                                        } else {
                                            Some(accent.scale_alpha(0.10).into())
                                        };
                                    }
                                }
                                style
                            }),
                            container(widget::Space::new().height(u32::from(spec.underline)))
                                .width(Length::Fill)
                                .style(move |_| container::Style::default()
                                    .background(if active { accent } else { Color::TRANSPARENT }))
                        ]
                        .width(width),
                        &spec.name,
                    );
                tabs = tabs.push(if overflow.is_some() {
                    Element::new(WholeRibbonTab(tab))
                } else {
                    tab
                });
            }
            let Some((scrollbar_width, children)) = overflow else {
                return tabs.into();
            };
            use crate::ui_abi::{RIBBON_TAB_LIST, RIBBON_TAB_NEXT, RIBBON_TAB_PREVIOUS};
            let mut list = Some(
                scrollable(tabs)
                    .id(RIBBON_TABS_SCROLL)
                    .direction(scrollable::Direction::Horizontal(
                        scrollable::Scrollbar::new()
                            .width(scrollbar_width)
                            .scroller_width(scrollbar_width),
                    ))
                    .spacing(0)
                    .width(Length::Fill)
                    .height(strip.height),
            );
            row(children.map(|child| match child {
                RIBBON_TAB_LIST => widget::mouse_area(list.take().expect("one ribbon tab list"))
                    .on_scroll(Message::ScrollRibbonTabWheel)
                    .into(),
                RIBBON_TAB_PREVIOUS | RIBBON_TAB_NEXT => {
                    let forward = child == RIBBON_TAB_NEXT;
                    let (icon, label) = if forward {
                        (IconKind::MoveRight, "右のタブ")
                    } else {
                        (IconKind::MoveLeft, "左のタブ")
                    };
                    ribbon_scroll_button(
                        icon,
                        label,
                        Message::ScrollRibbonTabs { visible, forward },
                    )
                }
                _ => unreachable!("unknown ribbon tab viewport child"),
            }))
            .align_y(iced::Alignment::Center)
            .width(Length::Fill)
            .into()
        };
        let slides = match &self.doc().content {
            Content::Slides(slides) => Some(slides),
            _ => None,
        };
        let page_count = self.pages.len();
        let page_number = if page_count == 0 {
            0
        } else {
            self.page_index + 1
        };
        let (navigation_number, navigation_count) = if self.preview_page_selection.is_empty() {
            (page_number, page_count)
        } else {
            (
                self.selection_index(self.page_index).unwrap_or(0) + 1,
                self.preview_page_selection.len(),
            )
        };
        let mut header = row![].spacing(2).align_y(iced::Alignment::Center);
        let preview_navigation = |item, action| {
            if let Some(widths) = &compact {
                use crate::ui_abi::PreviewLabel;
                let spec = ui_runtime::header_button(item);
                let caption = match item {
                    HeaderItem::PreviousPage => PreviewLabel::CompactPrevious,
                    HeaderItem::NextPage => PreviewLabel::CompactNext,
                    HeaderItem::Edit => PreviewLabel::CompactEdit,
                    _ => unreachable!("preview navigation command"),
                };
                hint(
                    button(raster_icon_caption(
                        &spec.raster,
                        ui_runtime::preview_label(kind, caption),
                        spec.icon_size.into(),
                        12.,
                    ))
                    .width(widths.navigation)
                    .height(u32::from(spec.height))
                    .padding(spec.padding.map(u16::from))
                    .on_press_maybe(action)
                    .style(|_, status| command_style(status, false)),
                    &spec.tooltip,
                )
            } else {
                header_command(item, action)
            }
        };
        // Keep the sheet picker before variable-width navigation while
        // selecting sheets. Page count and sheet labels change on every pick.
        let pin_sheet_menu = header_flags & RIBBON_HEADER_SHEET_SCOPE != 0
            && self.print_target == PrintTarget::ChosenSheets;
        let print_scope = || {
            let targets = self.sheet_print_targets();
            let can_ignore_area = targets.ignore_area;
            let width = compact.as_ref().map(|widths| widths.sheet_scope);
            let mut scope = row![self.sheet_print_scope_picker(targets, true, width)]
                .spacing(4)
                .align_y(iced::Alignment::Center);
            if can_ignore_area {
                scope = scope.push(hint(
                    self.ignore_print_area_checkbox(true).label("範囲を無視"),
                    "今回の印刷・PDF 出力だけ、保存済みの印刷範囲を無視します",
                ));
            }
            scope
        };
        for (item, enabled) in ui_runtime::ribbon_header(
            preview,
            slides.is_some(),
            self.ribbon_collapsed,
            multiple_documents,
            self.doc().read_only,
            navigation_number,
            navigation_count,
        ) {
            if split_tabs && matches!(item, HeaderItem::Tabs | HeaderItem::Divider) {
                continue;
            }
            let control: Element<'_, Message> = match item {
                HeaderItem::Open => header_command(item, Some(Message::Open)),
                HeaderItem::Save => header_command(item, enabled.then_some(Message::Save)),
                HeaderItem::Undo => header_command(item, enabled.then_some(Message::Undo)),
                HeaderItem::Redo => header_command(item, enabled.then_some(Message::Redo)),
                HeaderItem::Preview => header_command(item, Some(Message::Preview)),
                HeaderItem::Divider => toolbar_divider(18),
                HeaderItem::Tabs => container(widget::responsive(tab_strip))
                    .height(strip.height)
                    .width(Length::Fill)
                    .into(),
                HeaderItem::Documents => {
                    let choices = self
                        .tabs
                        .iter()
                        .enumerate()
                        .map(|(i, t)| {
                            let same_title_parents =
                                self.tabs.iter().enumerate().filter_map(|(other, tab)| {
                                    (other != i && tab.doc.title == t.doc.title)
                                        .then(|| tab.doc.path.as_deref()?.parent())
                                        .flatten()
                                });
                            let label = document_picker_label(
                                &t.doc.title,
                                t.doc.path.as_deref(),
                                same_title_parents,
                            );
                            super::slide_picker::PickerOption {
                                index: i,
                                label: format!(
                                    "{}: {}{}",
                                    i + 1,
                                    label,
                                    if t.doc.dirty { " *" } else { "" }
                                ),
                            }
                        })
                        .collect::<Vec<_>>();
                    let selected = choices.get(self.active).cloned();
                    let doc = self.doc();
                    let location = doc.path.as_ref().map_or_else(
                        || doc.title.clone(),
                        |path| path.to_string_lossy().into_owned(),
                    );
                    let label = selected
                        .as_ref()
                        .map(ToString::to_string)
                        .unwrap_or_default();
                    let picker = super::slide_picker::CompactPicker {
                        inner: pick_list(
                            choices,
                            selected.map(|choice| choice.without_caption()),
                            |choice| Message::Switch(choice.index),
                        )
                        .text_size(16)
                        .padding([6, 8])
                        .style(toolbar_picker)
                        .width(112)
                        .on_open(Message::DocumentPickerOpen(true))
                        .on_close(Message::DocumentPickerOpen(false))
                        .text_shaping(iced::advanced::text::Shaping::Advanced)
                        .into(),
                        label,
                        selected: true,
                        text_size: 16,
                        horizontal_padding: 8.,
                        menu_width: 440.,
                    };
                    let tooltip: Element<'_, Message> = if self.document_picker_open {
                        widget::Space::new().width(0).height(0).into()
                    } else {
                        container(text(location).size(13))
                            .max_width(420)
                            .padding([6, 9])
                            .style(container::rounded_box)
                            .into()
                    };
                    widget::tooltip(
                        Element::new(picker),
                        tooltip,
                        widget::tooltip::Position::Left,
                    )
                    .padding(0)
                    .into()
                }
                HeaderItem::PreviousPage => {
                    preview_navigation(item, enabled.then_some(Message::Page(-1)))
                }
                HeaderItem::PageCounter if page_count == 1 => text("1 / 1")
                    .size(ui_runtime::preview_toolbar(self.doc().kind(), 0).counter_size)
                    .into(),
                HeaderItem::PageCounter if page_count > 1 => {
                    use crate::ui_abi::PreviewLabel;
                    let kind = self.doc().kind();
                    let locations = self.preview_locations();
                    let toolbar = ui_runtime::preview_toolbar(kind, locations.len());
                    let counter = format!("/ {page_count}");
                    let mut navigation = row![
                        hint(
                            text_input(
                                ui_runtime::preview_label(kind, PreviewLabel::PageInput),
                                &self.preview_page_draft
                            )
                            .on_input(Message::PreviewPageDraft)
                            .on_submit(Message::ApplyPreviewPage)
                            .size(toolbar.text_size)
                            .padding([4, 6])
                            .width(compact.as_ref().map_or(toolbar.page_width, |widths| {
                                widths.page_number
                            })),
                            ui_runtime::preview_label(kind, PreviewLabel::PageHint),
                        ),
                        text(counter).size(toolbar.counter_size),
                    ]
                    .spacing(toolbar.spacing)
                    .align_y(iced::Alignment::Center);
                    if toolbar.show_locations {
                        let location_label = if kind == Kind::Spreadsheet {
                            self.preview_page_label()
                        } else {
                            None
                        }
                        .unwrap_or_else(|| ui_runtime::preview_label(kind, PreviewLabel::Location));
                        navigation = navigation.push(hint(
                            container(
                                pick_list(locations, None::<PreviewLocation>, |location| {
                                    Message::GoToPreviewPage(location.index)
                                })
                                .placeholder(location_label)
                                .text_size(toolbar.text_size)
                                .padding([4, 6])
                                .style(toolbar_picker)
                                .width(Length::Shrink),
                            )
                            .max_width(toolbar.location_limit),
                            location_label,
                        ));
                    }
                    navigation.into()
                }

                HeaderItem::PageCounter => text(ui_runtime::preview_label(
                    self.doc().kind(),
                    crate::ui_abi::PreviewLabel::EmptyCounter,
                ))
                .size(ui_runtime::preview_toolbar(self.doc().kind(), 0).counter_size)
                .into(),
                HeaderItem::NextPage => {
                    preview_navigation(item, enabled.then_some(Message::Page(1)))
                }
                HeaderItem::PreviewZoom => {
                    let kind = self.doc().kind();
                    let toolbar = ui_runtime::preview_toolbar(kind, 0);
                    pick_list(
                        PreviewZoom::choices(),
                        Some(self.preview_zoom),
                        Message::PreviewZoom,
                    )
                    .text_size(toolbar.text_size)
                    .padding([4, 6])
                    .style(toolbar_picker)
                    .width(compact.as_ref().map_or(toolbar.zoom_width, |widths| widths.zoom))
                    .into()
                }
                HeaderItem::Edit => preview_navigation(item, Some(Message::Preview)),
                HeaderItem::Slides => {
                    let choices = slides
                        .expect("presentation header")
                        .iter()
                        .enumerate()
                        .map(|(i, slide)| ui_runtime::slide_option(i, slide))
                        .collect::<Vec<_>>();
                    let selected = choices.get(self.slide).cloned();
                    let picker = ui_runtime::slide_picker();
                    let label = selected
                        .as_ref()
                        .map_or_else(|| picker.placeholder.clone(), ToString::to_string);
                    let has_selection = selected.is_some();
                    Element::new(super::slide_picker::CompactPicker {
                        inner: pick_list(
                            choices,
                            selected.map(|choice| choice.without_caption()),
                            |option| Message::SlideChoice(option.index),
                        )
                        .text_size(picker.text_size)
                        .padding(picker.padding.map(f32::from))
                        .style(toolbar_picker)
                        .width(picker.width)
                        .text_shaping(iced::advanced::text::Shaping::Advanced)
                        .into(),
                        label: label
                            .split(['\r', '\n'])
                            .next()
                            .unwrap_or_default()
                            .to_owned(),
                        selected: has_selection,
                        text_size: picker.text_size,
                        horizontal_padding: picker.padding[1].into(),
                        menu_width: picker.menu_width,
                    })
                }
                HeaderItem::Collapse if compact_sheet && active_tab == "ホーム" => {
                    let label = if self.single_row_home { "2段表示" } else { "1段表示" };
                    row![
                        hint(
                            button(text(label).size(13))
                                .height(SHEET_HEADER_HEIGHT)
                                .padding([6, 8])
                                .style(|_, status| toolbar_button(status))
                                .on_press(Message::ToggleSingleRowHome),
                            "ホームの段数を切り替えます",
                        ),
                        header_command(item, Some(Message::ToggleRibbon)),
                    ].align_y(iced::Alignment::Center).into()
                }
                HeaderItem::Expand | HeaderItem::Collapse => {
                    header_command(item, Some(Message::ToggleRibbon))
                }
                HeaderItem::PreviewActions => {
                    use crate::ui_abi::PreviewLabel;
                    let [can_output, show_page_range, can_clear_page_range] =
                        ui_runtime::preview_output_state(
                            page_count,
                            !self.print_pages_draft.is_empty()
                                || !self.preview_page_selection.is_empty(),
                        );
                    let mut actions = row![
                        command_toggle(
                            IconKind::Print,
                            "印刷",
                            can_output.then_some(Message::Print),
                            false
                        ),
                        command_toggle(
                            IconKind::Pdf,
                            "PDF 出力",
                            can_output.then_some(if self.preview_pdf_is_handout() {
                                Message::ExportHandout
                            } else {
                                Message::Export
                            }),
                            false
                        ),
                    ]
                    .spacing(2)
                    .align_y(iced::Alignment::Center);
                    let preview_input = |field, value: &str, width: Option<u32>| {
                        let input = print_input(field, value);
                        if let Some(width) = width {
                            input.width(width)
                        } else {
                            input
                        }
                    };
                    actions = actions.push(hint(
                        preview_input(
                            PrintField::OutputLocale,
                            &self.output_locale_draft,
                            compact.as_ref().map(|widths| widths.locale),
                        )
                        .on_input(Message::OutputLocaleDraft)
                        .on_submit(Message::ApplyOutputLocale),
                        &ui_runtime::print_field(PrintField::OutputLocale).hint,
                    ));
                    if pin_sheet_menu {
                        actions = actions.push(print_scope());
                    }
                    if show_page_range {
                        let kind = self.doc().kind();
                        let label = ui_runtime::preview_label(kind, PreviewLabel::OutputPages);
                        use crate::printing::PageOption;
                        let choices = [
                            (PreviewLabel::BothPages, PageOption::Both),
                            (PreviewLabel::OddPages, PageOption::Odd),
                            (PreviewLabel::EvenPages, PageOption::Even),
                            (PreviewLabel::TogglePageOrder, PageOption::ToggleReverse),
                            (PreviewLabel::ExcludeCurrentPage, PageOption::ExcludeCurrent),
                            (PreviewLabel::FromCurrentPage, PageOption::FromCurrent),
                            (PreviewLabel::ThroughCurrentPage, PageOption::ThroughCurrent),
                        ]
                        .map(|(id, option)| (ui_runtime::preview_label(kind, id), option));
                        let menu = pick_list(
                            choices.map(|(name, _)| name),
                            None::<&str>,
                            move |name| {
                                let (_, option) = choices
                                    .iter()
                                    .find(|(item, _)| *item == name)
                                    .expect("selected output page option");
                                Message::ChangeOutputPages(*option)
                            },
                        )
                        .placeholder(label)
                        .width(compact.as_ref().map_or_else(
                            || ui_runtime::print_field(PrintField::OutputPages).width,
                            |widths| widths.output_pages,
                        ))
                        .padding([2, 3])
                        .text_size(13);
                        let output_pages = column![
                            hint(
                                preview_input(
                                    PrintField::OutputPages,
                                    &self.print_pages_draft,
                                    compact.as_ref().map(|widths| widths.output_pages),
                                )
                                .on_input(Message::PrintPagesDraft)
                                .on_submit(Message::ApplyPrintPages),
                                ui_runtime::preview_label(kind, PreviewLabel::OutputPagesHint),
                            ),
                            menu,
                        ]
                        .spacing(2)
                        .align_x(iced::Alignment::Center);
                        actions = actions.push(output_pages);
                        let (icon, caption, action, help) = if can_clear_page_range {
                            (IconKind::Erase, "解除", Message::ClearPrintPages, PreviewLabel::ClearOutputPagesHint)
                        } else {
                            (
                                IconKind::Sheet,
                                ui_runtime::preview_label(kind, PreviewLabel::CurrentOutputPage),
                                Message::SelectCurrentPrintPage,
                                PreviewLabel::CurrentOutputPageHint,
                            )
                        };
                        actions = actions.push(hint(
                            command_toggle_button(icon, caption, Some(action), false),
                            ui_runtime::preview_label(kind, help),
                        ));
                    }
                    actions.into()
                }
            };
            header = header.push(control);
        }
        if header_flags & RIBBON_HEADER_SHEET_SCOPE != 0 {
            if !pin_sheet_menu {
                header = header.push(print_scope());
            }
            let selection = self.print_target == PrintTarget::Selection;
            if selection {
                use super::PreviewScale;
                let picker = pick_list(
                    [PreviewScale::Sheet, PreviewScale::Actual, PreviewScale::Width, PreviewScale::Page],
                    Some(self.selection_scale),
                    Message::PreviewScale,
                )
                .text_size(ui_runtime::preview_toolbar(kind, 0).text_size)
                .padding([4, 6])
                .width(126)
                .style(toolbar_picker);
                let label = hint(
                    text("選択倍率").size(13),
                    "選択範囲だけの印刷・PDF倍率です。シートの印刷設定は変更しません",
                );
                header = header.push(
                    row![widget::Space::new().width(6), label, picker]
                        .spacing(4)
                        .align_y(iced::Alignment::Center),
                );
            }
            if let Some(index) = self.preview_setup_sheet()
                && let Content::Sheets(sheets) = &self.doc().content
            {
                use super::PreviewScale;
                let settings = self.preview_settings(&sheets[index].print);
                let active = if settings.fit_width {
                    match settings.fit_pages.unwrap_or([1, 0]) {
                        [1, 0] => Some(PreviewScale::Width),
                        [1, 1] => Some(PreviewScale::Page),
                        _ => None,
                    }
                } else {
                    (settings.scale == 1.).then_some(PreviewScale::Actual)
                };
                let picker = pick_list(
                    [PreviewScale::Actual, PreviewScale::Width, PreviewScale::Page],
                    active,
                    Message::PreviewScale,
                )
                .placeholder("印刷倍率")
                .text_size(ui_runtime::preview_toolbar(kind, 0).text_size)
                .padding([4, 6])
                .width(126)
                .style(toolbar_picker);
                if !selection {
                    header = header.push(
                        row![widget::Space::new().width(6), text("印刷倍率").size(13), picker]
                            .spacing(4)
                            .align_y(iced::Alignment::Center),
                    );
                }
                header = header.push(
                    print_checkbox(PrintToggle::Landscape, settings.landscape)
                        .on_toggle(Message::PreviewLandscape),
                );
                let stock = if settings.custom_paper.is_some() {
                    "ユーザー定義".to_owned()
                } else {
                    settings.paper.clone()
                };
                header = header.push(
                    row![
                        text("用紙").size(13),
                        print_paper_picker(stock, None, true, Message::PreviewPaper),
                    ]
                    .spacing(4)
                    .align_y(iced::Alignment::Center),
                );
                let margins = settings.page_margins();
                let presets = super::PreviewMargin::OPTIONS;
                let selected = presets.iter().copied().find(|p| p.matches(margins));
                let picker = pick_list(presets, selected, Message::PreviewMargin)
                    .placeholder("個別設定")
                    .text_size(ui_runtime::preview_toolbar(kind, 0).text_size)
                    .padding([4, 6])
                    .width(108)
                    .style(toolbar_picker);
                header = header.push(
                    row![
                        hint(text("印刷余白").size(13), "標準・狭い・広いはヘッダーとフッターの位置も変更します。mm 指定は上下左右のみ変更します"),
                        picker
                    ]
                        .spacing(4)
                        .align_y(iced::Alignment::Center),
                );
                header = header.push(
                    row![
                        print_checkbox(PrintToggle::CenterHorizontal, settings.center_horizontal)
                            .on_toggle(Message::PreviewCenterHorizontal),
                        print_checkbox(PrintToggle::CenterVertical, settings.center_vertical)
                            .on_toggle(Message::PreviewCenterVertical),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                );
                if !selection && let Ok(titles) = formats::xlsx::print_title_settings(
                    &sheets[index], sheets, self.doc().package.as_deref(),
                ) {
                    for (column, label, current) in [
                        (false, "繰り返し行", &titles.repeat_rows),
                        (true, "繰り返し列", &titles.repeat_columns),
                    ] {
                        let mut options = vec!["なし".to_owned()];
                        for end in 1..=5 {
                            let region = if column {
                                PrintRegion::Columns(1, end)
                            } else {
                                PrintRegion::Rows(1, end)
                            };
                            options.push(region.reference(false));
                        }
                        if index == self.sheet {
                            let (r, c, z, d) = self.selected_range();
                            let selected = if column {
                                PrintRegion::Columns(c, d)
                            } else {
                                PrintRegion::Rows(r, z)
                            }.reference(false);
                            if !options.contains(&selected) {
                                options.push(selected);
                            }
                        }
                        let frozen = Self::frozen_title_band(&sheets[index], column);
                        let frozen_option = frozen.as_ref().map(|band| format!("固定 {band}"));
                        if let Some(label) = &frozen_option {
                            options.insert(1, label.clone());
                        }
                        let active = if current.is_empty() { options[0].clone() } else { current.clone() };
                        let picker = pick_list(options, Some(active), move |value: String| {
                            if frozen_option.as_ref() == Some(&value) {
                                return Message::PreviewFrozenTitles(column);
                            }
                            Message::PreviewTitles(column, if value == "なし" { String::new() } else { value })
                        })
                        .text_size(ui_runtime::preview_toolbar(kind, 0).text_size)
                        .padding([4, 6])
                        .width(106)
                        .style(toolbar_picker);
                        header = header.push(
                            row![widget::Space::new().width(8), text(label).size(13), picker]
                                .spacing(4)
                                .align_y(iced::Alignment::Center),
                        );
                    }
                }
                header = header.push(
                    print_checkbox(PrintToggle::MarginGuides, self.preview_margin_guides)
                        .on_toggle(Message::PreviewMarginGuides),
                );
            }
            if selection {
                let (top, left, bottom, right) = self.selected_range();
                for (column, label, limit) in [
                    (false, "繰り返し行", bottom - top),
                    (true, "繰り返し列", right - left),
                ] {
                    let unit = if column { "列" } else { "行" };
                    let mut options = vec!["なし".to_owned()];
                    options.extend((1..=limit.min(5)).map(|n| format!("先頭{n}{unit}")));
                    let current = options.get(self.selection_titles[usize::from(column)] as usize).cloned();
                    let counts = options.clone();
                    let picker = pick_list(options, current, move |value: String| {
                        let count = counts.iter().position(|s| s == &value).unwrap_or(0);
                        Message::SelectionTitles(column, count as u8)
                    })
                    .text_size(ui_runtime::preview_toolbar(kind, 0).text_size)
                    .padding([4, 6])
                    .width(106)
                    .style(toolbar_picker);
                    header = header.push(
                        row![widget::Space::new().width(8), text(label).size(13), picker]
                            .spacing(4)
                            .align_y(iced::Alignment::Center),
                    );
                }
            }
        }
        let header: Element<'_, Message> = if split_tabs {
            column![
                header.wrap().vertical_spacing(4),
                container(widget::responsive(tab_strip))
                    .height(strip.height)
                    .width(Length::Fill),
            ]
            .width(Length::Fill)
            .into()
        } else if header_flags & RIBBON_HEADER_WRAP != 0 {
            header.wrap().vertical_spacing(4).into()
        } else {
            header.into()
        };
        let mut header = Some(header);
        let mut ribbon = column![];
        for region in regions.into_iter().take_while(|&region| region != 0) {
            let child: Element<'_, Message> = match region {
                RIBBON_REGION_HEADER => container(header.take().expect("one ribbon header"))
                    .padding([0, 4])
                    .width(Length::Fill)
                    .style(move |_| {
                        container::Style::default().background(Color {
                            a: 1.,
                            r: 0.94 + accent.r * 0.06,
                            g: 0.94 + accent.g * 0.06,
                            b: 0.94 + accent.b * 0.06,
                        })
                    })
                    .into(),
                RIBBON_REGION_COMMANDS => {
                    let single_data = compact_sheet && self.single_row_home && active_tab == "データ"
                        && self.data_page == crate::ui_abi::DataPage::Edit
                        && !self.name_editor.visible;
                    let layout = ui_runtime::ribbon_layout_for_mode(
                        active_tab, kind, self.drawing_details,
                        if active_tab == "データ" { single_data } else { self.single_row_home },
                    );
                    let single_drawing = self.single_row_home && layout.can_expand
                        && active_tab != "グラフの系列";
                    if single_drawing && !self.drawing_details {
                        ribbon = ribbon.push(
                            container(self.single_row_drawing_controls(active_tab))
                                .height(layout.height)
                                .align_y(iced::Alignment::Center)
                                .padding([0, 6])
                                .width(Length::Fill)
                                .style(|_| container::Style::default().background(RIBBON_SURFACE)),
                        );
                        continue;
                    }
                    let controls = if layout.home {
                        self.home_controls(header_flags & crate::ui_abi::RIBBON_COMPACT_SHEET_HOME != 0)
                    } else {
                        self.ribbon_controls(active_tab, single_data)
                    };
                    let scrollbar = |[width, thumb]: [u32; 2]| {
                        scrollable::Scrollbar::new()
                            .width(width)
                            .scroller_width(thumb)
                    };
                    let horizontal = scrollbar(layout.horizontal);
                    let direction = if layout.vertical[0] == 0 {
                        scrollable::Direction::Horizontal(horizontal)
                    } else {
                        scrollable::Direction::Both {
                            horizontal,
                            vertical: scrollbar(layout.vertical),
                        }
                    };
                    // Scrollbars overlay the content in iced.
                    let controls = scrollable(container(controls).padding(iced::Padding {
                        right: layout.padding[0].into(),
                        bottom: layout.padding[1].into(),
                        ..iced::Padding::ZERO
                    }))
                    .id(RIBBON_COMMANDS_SCROLL)
                    .width(Length::Fill)
                    .height(Length::Shrink)
                    .direction(direction);
                    use crate::ui_abi::{RIBBON_TAB_LIST, RIBBON_TAB_NEXT, RIBBON_TAB_PREVIOUS};
                    let controls: Element<'_, Message> = if layout.horizontal_wheel {
                        widget::mouse_area(controls)
                            .on_scroll(Message::ScrollRibbonWheel)
                            .into()
                    } else {
                        controls.into()
                    };
                    if layout.home && compact_sheet {
                        // Match the contextual drawing strip even when the font's
                        // natural line height rounds down by one logical pixel.
                        let height = if self.single_row_home {
                            crate::ui_abi::SINGLE_ROW_DRAW_HEIGHT
                        } else {
                            crate::ui_abi::SHEET_COMMAND_HEIGHT
                        };
                        ribbon = ribbon.push(
                            container(controls)
                                .height(u32::from(height))
                                .align_y(iced::Alignment::Center)
                                .padding([3, 6])
                                .width(Length::Fill)
                                .style(|_| container::Style::default().background(RIBBON_SURFACE)),
                        );
                        continue;
                    }
                    if active_tab == "データ"
                        && self.data_page != crate::ui_abi::DataPage::Pivot
                        && self.preview_viewport.width >= 1024.
                        && !self.name_editor.visible
                    {
                        ribbon = ribbon.push(
                            container(controls)
                                .padding(iced::Padding::ZERO.left(37))
                                .height(layout.height)
                                .width(Length::Fill)
                                .style(|_| container::Style::default().background(RIBBON_SURFACE)),
                        );
                        continue;
                    }
                    let mut controls = Some(controls);
                    let children = layout.children.map(|child| match child {
                        RIBBON_TAB_PREVIOUS => ribbon_scroll_button(
                            IconKind::MoveLeft,
                            "左のコマンド",
                            Message::ScrollRibbon(-1.),
                        ),
                        RIBBON_TAB_LIST => {
                            let list = container(controls.take().expect("one ribbon command list"))
                                .width(Length::Fill)
                                .max_height(layout.height);
                            if layout.fixed_height {
                                list.height(layout.height).into()
                            } else {
                                list.into()
                            }
                        }
                        RIBBON_TAB_NEXT => ribbon_scroll_button(
                            IconKind::MoveRight,
                            "右のコマンド",
                            Message::ScrollRibbon(1.),
                        ),
                        _ => unreachable!("unknown ribbon command child"),
                    });
                    let mut commands = row(children).align_y(iced::Alignment::Center);
                    if layout.can_expand {
                        // Keep the toggle under the pointer while the ribbon opens.
                        let toggle: Element<'_, Message> = if single_drawing {
                            sheet_home_button(ui_runtime::toolbar_icon(IconKind::MoveUp), "1段表示",
                                Some(Message::ToggleDrawingDetails), None).into()
                        } else {
                            command(
                                if self.drawing_details { IconKind::MoveUp } else { IconKind::MoveDown },
                                if self.drawing_details { "標準" } else { "詳細" },
                                Message::ToggleDrawingDetails,
                            )
                        };
                        let toggle_height = if single_drawing {
                            crate::ui_abi::SINGLE_ROW_DRAW_HEIGHT
                        } else {
                            crate::ui_abi::SHEET_COMMAND_HEIGHT
                        };
                        commands = commands.push(
                            container(container(toggle)
                                .height(u32::from(toggle_height))
                                .align_y(iced::Alignment::Center))
                            .height(layout.height),
                        );
                    }
                    container(commands)
                        .padding([0, 3])
                        .width(Length::Fill)
                        .style(|_| container::Style::default().background(RIBBON_SURFACE))
                        .into()
                }
                RIBBON_REGION_DIVIDER => widget::rule::horizontal(1)
                    .style(|_| widget::rule::Style {
                        color: Color::from_rgb8(211, 216, 222),
                        radius: 0.into(),
                        fill_mode: widget::rule::FillMode::Full,
                        snap: true,
                    })
                    .into(),
                _ => unreachable!("unknown ribbon region"),
            };
            ribbon = ribbon.push(child);
        }
        ribbon.into()
    }
    fn word_header_controls(&self) -> Element<'_, Message> {
        use crate::ui_abi::WordRubyControl as R;
        use IconKind::*;
        use formats::word_headers::{Edit, Field};
        let view = match formats::word_headers::view_at(
            self.doc(),
            self.word_header_target(),
            self.word_header_paragraph,
            self.word_header_section,
        ) {
            Ok(view) => view,
            Err(error) => return text(error).size(11).into(),
        };
        let line_break_command = |icon, label, edit, selected| {
            command_toggle(
                icon,
                label,
                (!self.doc().read_only).then_some(Message::WordHeaderEdit(edit)),
                selected,
            )
        };
        let mut groups = row![
            group(
                "セクション / 種類 / 段落",
                row![
                    pick_list(
                        (1..=view.section_count)
                            .map(|i| i.to_string())
                            .collect::<Vec<_>>(),
                        Some((self.word_header_section + 1).to_string()),
                        Message::WordHeaderSection,
                    )
                    .width(48)
                    .padding([2, 4])
                    .text_size(11),
                    pick_list(
                        vec!["通常".to_string(), "先頭".into(), "偶数".into()],
                        Some(self.header_variant.to_string()),
                        Message::HeaderVariant
                    )
                    .width(88)
                    .padding([2, 4])
                    .text_size(11),
                    pick_list(
                        (1..=view.paragraphs.len())
                            .map(|i| i.to_string())
                            .collect::<Vec<_>>(),
                        Some((self.word_header_paragraph + 1).to_string()),
                        Message::WordHeaderParagraph
                    )
                    .width(48)
                    .padding([2, 4])
                    .text_size(11)
                ]
                .spacing(3)
                .align_y(iced::Alignment::Center)
            ),
            group(
                "ヘッダーとフッターの設定",
                header_variant_commands(self.header_edit_footer, view.first, view.even).extend(
                    view.linked_to_previous.map(|linked| {
                        compact_selected(
                            Copy,
                            "前とリンク",
                            Message::WordHeaderLink(!linked),
                            linked,
                        )
                    })
                )
            ),
            group(
                if self.header_edit_footer {
                    "フッター"
                } else {
                    "ヘッダー"
                },
                text_editor(&self.header_editor)
                    .id("print-header-editor")
                    .on_action(Message::HeaderEditor)
                    .size(11)
                    .padding(3)
                    .width(300)
                    .height(48)
            ),
            group(&ui_runtime::word_ruby_field(R::Group, true).label, {
                let state = ui_runtime::ruby_controls(
                    !self.doc().read_only,
                    !self.doc().read_only
                        && self.word_header_ruby_alignment.is_none()
                        && self.can_insert_word_header_ruby(),
                    self.word_header_ruby_alignment.is_some(),
                    valid_ruby_drafts(&self.word_header_ruby, &self.word_header_ruby_base),
                    false,
                    false,
                );
                let apply = (state & RUBY_APPLY != 0).then_some(Message::SubmitWordHeaderRuby);
                let base_spec = ui_runtime::word_ruby_field(R::Base, true);
                let mut base = text_input(&base_spec.label, &self.word_header_ruby_base)
                    .size(base_spec.text_size)
                    .padding(base_spec.padding)
                    .width(base_spec.width);
                if state & RUBY_EDIT_BASE != 0 {
                    base = base
                        .on_input(Message::WordHeaderRubyBaseDraft)
                        .on_submit_maybe(apply.clone());
                }
                let reading_spec = ui_runtime::word_ruby_field(R::Reading, true);
                let mut reading = text_input(&reading_spec.label, &self.word_header_ruby)
                    .id("ribbon-word-header-ruby-reading")
                    .size(reading_spec.text_size)
                    .padding(reading_spec.padding)
                    .width(reading_spec.width);
                if state & RUBY_EDIT_READING != 0 {
                    reading = reading
                        .on_input(Message::WordHeaderRubyDraft)
                        .on_submit_maybe(apply.clone());
                }
                row![
                    word_ruby_command(
                        R::Focus,
                        true,
                        (state & RUBY_EDIT_READING != 0).then_some(Message::FocusWordHeaderRuby)
                    ),
                    reading,
                    base,
                    word_ruby_command(R::Apply, true, apply),
                    word_ruby_command(
                        R::Remove,
                        true,
                        (state & RUBY_EDIT_BASE != 0).then_some(Message::RemoveWordHeaderRuby)
                    ),
                    word_ruby_alignment_picker(
                        self.doc(),
                        self.word_header_ruby_alignment
                            .filter(|_| state & RUBY_EDIT_BASE != 0),
                        true,
                    ),
                    word_ruby_size_picker(
                        self.word_header_ruby_size,
                        self.word_header_ruby_alignment.is_some() && !self.doc().read_only,
                        true
                    ),
                ]
                .spacing(2)
            }),
            group(
                "段落",
                row![
                    command(
                        Add,
                        "段落を追加",
                        Message::WordHeaderEdit(Edit::AddParagraph)
                    ),
                    command(
                        Remove,
                        "段落を削除",
                        Message::WordHeaderEdit(Edit::DeleteParagraph)
                    )
                ]
                .spacing(2)
            ),
            group(
                "現在の段落の書式",
                column![
                    row![
                        text_input("フォント", &self.header_font)
                            .on_input(Message::HeaderFontDraft)
                            .on_submit(Message::HeaderFontApply)
                            .size(11)
                            .padding(3)
                            .width(135),
                        compact(Save, "字体適用", Message::HeaderFontApply),
                        small_field("pt", &self.header_size, Message::HeaderSizeDraft, 35.),
                        compact(Save, "サイズ適用", Message::HeaderSizeApply)
                    ]
                    .spacing(3),
                    row![
                        compact(Bold, "太字", Message::HeaderCode("&B")),
                        compact(Italic, "斜体", Message::HeaderCode("&I")),
                        compact(Underline, "下線", Message::HeaderCode("&U")),
                        compact(Strike, "取消線", Message::HeaderCode("&S")),
                        text_input("#RRGGBB", &self.header_color)
                            .on_input(Message::HeaderColorDraft)
                            .on_submit(Message::HeaderColorApply)
                            .size(11)
                            .padding(3)
                            .width(75),
                        compact(Fill, "文字色", Message::HeaderColorApply)
                    ]
                    .spacing(2)
                ]
                .spacing(3)
            ),
            group(
                "段落の配置",
                row![
                    compact(AlignLeft, "左", Message::HeaderCode("&L")),
                    compact(AlignCenter, "中央", Message::HeaderCode("&C")),
                    compact(AlignRight, "右", Message::HeaderCode("&R")),
                    line_break_command(
                        AlignJustify,
                        "両端揃え",
                        Edit::Align(ParagraphAlignment::Justify),
                        view.alignment == ParagraphAlignment::Justify
                    ),
                    line_break_command(
                        AlignJustify,
                        "均等割り付け",
                        Edit::Align(ParagraphAlignment::Distributed),
                        view.alignment == ParagraphAlignment::Distributed
                    ),
                ]
                .spacing(2)
            ),
            group(
                "選択位置へ差し込み",
                row![
                    command(Sheet, "ページ番号", Message::WordHeaderField(Field::Page)),
                    command(Sheet, "総ページ数", Message::WordHeaderField(Field::Total)),
                    command(
                        Sheet,
                        "セクション内のページ数",
                        Message::WordHeaderField(Field::SectionTotal)
                    ),
                    command(
                        Sheet,
                        "ページ/総数",
                        Message::WordHeaderField(Field::PageAndTotal)
                    )
                ]
                .spacing(2)
            ),
            group(
                "折り返し",
                row![
                    line_break_command(
                        AlignLeft,
                        "単語単位",
                        Edit::WordWrap(Some(true)),
                        view.word_wrap == Some(true)
                    ),
                    line_break_command(
                        AlignJustify,
                        "文字単位",
                        Edit::WordWrap(Some(false)),
                        view.word_wrap == Some(false)
                    ),
                    line_break_command(
                        Undo,
                        "継承",
                        Edit::WordWrap(None),
                        view.word_wrap.is_none()
                    ),
                ]
                .spacing(2)
            ),
            group(
                "禁則処理",
                row![
                    line_break_command(
                        AlignLeft,
                        "有効",
                        Edit::Kinsoku(Some(true)),
                        view.kinsoku == Some(true)
                    ),
                    line_break_command(
                        AlignJustify,
                        "無効",
                        Edit::Kinsoku(Some(false)),
                        view.kinsoku == Some(false)
                    ),
                    line_break_command(Undo, "継承", Edit::Kinsoku(None), view.kinsoku.is_none()),
                ]
                .spacing(2)
            ),
            group(
                "印刷",
                row![
                    command(Preview, "プレビュー", Message::Preview),
                    command(Pdf, "PDF 出力", Message::Export)
                ]
                .spacing(2)
            )
        ];
        if let Some(current) = view.cell_text_direction {
            use formats::docx_tables::CellTextDirection;
            let controls = [
                (CellTextDirection::Horizontal, AlignLeft, "横書き"),
                (CellTextDirection::Vertical, AlignRight, "縦書き"),
                (CellTextDirection::Clockwise, MoveDown, "右回転"),
                (CellTextDirection::Counterclockwise, MoveUp, "左回転"),
            ]
            .into_iter()
            .map(|(direction, icon, label)| {
                line_break_command(
                    icon,
                    label,
                    Edit::CellTextDirection(direction),
                    current == direction,
                )
            });
            groups = groups.push(group("セルの文字方向", row(controls).spacing(2)));
        }
        if let Some(enabled) = view.cell_fit_text {
            groups = groups.push(group(
                "セル内の文字",
                line_break_command(
                    AutoFitWidth,
                    "セル内に収める",
                    Edit::CellFitText(!enabled),
                    enabled,
                ),
            ));
        }
        groups.spacing(10).align_y(iced::Alignment::Start).into()
    }
    fn extended_bar_controls(&self) -> Element<'_, Message> {
        let Some(draft) = &self.extended_bar else {
            return text("編集する拡張データバーを選択").size(11).into();
        };
        let color = |label, i: usize| {
            row![
                text(label).size(10),
                text_input("#RRGGBB", &draft.colors[i])
                    .on_input(move |value| Message::ExtendedBarColor(i, value))
                    .size(11)
                    .padding(3)
                    .width(72)
            ]
            .spacing(5)
            .align_y(iced::Alignment::Center)
        };
        let axis = match draft.axis {
            DataBarAxis::Automatic => "自動",
            DataBarAxis::Midpoint => "中央",
            DataBarAxis::None => "軸なし",
        };
        let direction = match draft.direction {
            None => "シートに従う",
            Some(false) => "左から右",
            Some(true) => "右から左",
        };
        let limit = |i: usize, label| {
            let threshold = &draft.limits[i];
            let kinds = [
                (if i == 0 { "autoMin" } else { "autoMax" }, "自動"),
                (
                    if i == 0 { "min" } else { "max" },
                    if i == 0 { "最小値" } else { "最大値" },
                ),
                ("num", "数値"),
                ("percent", "割合"),
                ("percentile", "パーセンタイル"),
                ("formula", "数式"),
            ];
            let selected = kinds
                .iter()
                .find(|(kind, _)| *kind == threshold.kind)
                .map(|(_, label)| *label);
            let uses_value = matches!(
                threshold.kind.as_str(),
                "num" | "percent" | "percentile" | "formula"
            );
            group(
                label,
                column![
                    pick_list(kinds.map(|(_, label)| label), selected, move |label| {
                        let kind = kinds.iter().find(|(_, name)| *name == label).unwrap().0;
                        Message::ExtendedBarLimit(i, true, kind.into())
                    })
                    .text_size(11)
                    .padding(3)
                    .width(112),
                    text_input("値", &threshold.value)
                        .on_input_maybe(
                            uses_value
                                .then_some(move |value| Message::ExtendedBarLimit(i, false, value))
                        )
                        .size(11)
                        .padding(3)
                        .width(112),
                ]
                .spacing(3),
            )
        };
        row![
            group("塗り色", column![color("正", 0), color("負", 1)].spacing(3)),
            group("枠線", column![color("正", 2), color("負", 3)].spacing(3)),
            group(
                "ゼロ軸",
                column![
                    pick_list(["自動", "中央", "軸なし"], Some(axis), |s| {
                        Message::ExtendedBarAxis(match s {
                            "中央" => DataBarAxis::Midpoint,
                            "軸なし" => DataBarAxis::None,
                            _ => DataBarAxis::Automatic,
                        })
                    })
                    .text_size(11)
                    .padding(3)
                    .width(90),
                    color("色", 4)
                ]
                .spacing(3)
            ),
            group(
                "方向・表示",
                column![
                    pick_list(
                        ["シートに従う", "左から右", "右から左"],
                        Some(direction),
                        |s| {
                            Message::ExtendedBarDirection(match s {
                                "左から右" => Some(false),
                                "右から左" => Some(true),
                                _ => None,
                            })
                        }
                    )
                    .text_size(11)
                    .padding(3)
                    .width(120),
                    row![
                        checkbox(draft.gradient)
                            .label("グラデーション")
                            .text_size(10)
                            .size(12)
                            .on_toggle(Message::ExtendedBarGradient),
                        checkbox(draft.show_value)
                            .label("値を表示")
                            .text_size(10)
                            .size(12)
                            .on_toggle(Message::ExtendedBarShowValue),
                    ]
                    .spacing(4),
                ]
                .spacing(3)
            ),
            limit(0, "最短側のしきい値"),
            limit(1, "最長側のしきい値"),
            group(
                "長さ %",
                column![
                    text_input("最短", &draft.lengths[0])
                        .on_input(|value| Message::ExtendedBarLength(0, value))
                        .size(11)
                        .padding(3)
                        .width(54),
                    text_input("最長", &draft.lengths[1])
                        .on_input(|value| Message::ExtendedBarLength(1, value))
                        .size(11)
                        .padding(3)
                        .width(54),
                ]
                .spacing(3)
            ),
        ]
        .spacing(5)
        .into()
    }

    fn icon_set_controls(&self) -> Element<'_, Message> {
        let config = &self.conditional_icons;
        let mut controls = row![group(
            "アイコンセット",
            column![
                pick_list(
                    formats::conditional::ICON_SETS.map(|(name, _, _)| name),
                    Some(config.name),
                    Message::ConditionalIconSet,
                )
                .text_size(11)
                .padding(3)
                .width(145),
                row![
                    checkbox(config.reverse)
                        .label("逆順")
                        .text_size(10)
                        .size(12)
                        .on_toggle(Message::ConditionalIconReverse),
                    checkbox(config.show_value)
                        .label("値を表示")
                        .text_size(10)
                        .size(12)
                        .on_toggle(Message::ConditionalIconShowValue)
                ]
                .spacing(4)
            ]
            .spacing(3),
        )]
        .spacing(5);
        let kinds = [
            ("num", "数値"),
            ("percent", "割合"),
            ("percentile", "パーセンタイル"),
            ("formula", "数式"),
            ("min", "最小値"),
            ("max", "最大値"),
        ];
        for (i, (cut, inclusive)) in config.cuts.iter().enumerate() {
            let label = ["第2段階", "第3段階", "第4段階", "第5段階"][i];
            let selected = kinds
                .iter()
                .find(|(kind, _)| *kind == cut.kind)
                .map(|(_, label)| *label);
            controls = controls.push(group(
                label,
                column![
                    pick_list(kinds.map(|(_, label)| label), selected, move |label| {
                        let kind = kinds.iter().find(|(_, value)| *value == label).unwrap().0;
                        Message::ConditionalIconCut(i, true, kind.into())
                    })
                    .text_size(10)
                    .padding(3)
                    .width(95),
                    row![
                        text_input("値", &cut.value)
                            .on_input(move |value| Message::ConditionalIconCut(i, false, value))
                            .size(10)
                            .padding(3)
                            .width(65),
                        checkbox(*inclusive)
                            .label("≧")
                            .size(12)
                            .text_size(10)
                            .on_toggle(move |value| Message::ConditionalIconInclusive(i, value)),
                    ]
                    .spacing(3)
                    .align_y(iced::Alignment::Center)
                ]
                .spacing(3),
            ));
        }
        controls.into()
    }

    fn cell_fill_controls(&self, format: Option<RangeFormatting<'_>>) -> Element<'_, Message> {
        let longest_label = CellFillChoice::OPTIONS
            .iter()
            .map(|choice| choice.label().chars().count())
            .max()
            .unwrap_or(0);
        let layout = ui_runtime::sheet_fill_picker(longest_label);
        let fill = format.and_then(|format| format.fill);
        let has_gradient = matches!(
            fill,
            Some(CellFillChoice::Gradient | CellFillChoice::PathGradient)
        );
        let detail_editable = fill.is_some() && !self.doc().read_only;
        let common = format
            .filter(|_| fill.is_some())
            .map_or([None; 2], |format| format.fill_colors);
        let colors = common.map(|color| color.map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}")));
        let color = |index: usize| {
            self.cell_fill_color_drafts[index]
                .as_deref()
                .or(colors[index].as_deref())
                .unwrap_or("")
        };
        let placeholder = |index: usize| {
            if fill.is_some() && common[index].is_none() {
                "混在"
            } else {
                "#RRGGBB"
            }
        };
        group(
            "塗りつぶし",
            column![
                row![
                    pick_list(CellFillChoice::OPTIONS, fill, Message::CellFillPattern)
                        .placeholder(if format.is_some() { "混在" } else { "—" })
                        .text_size(layout.picker_text)
                        .padding(layout.padding)
                        .width(layout.picker_width)
                        .style(toolbar_picker),
                ]
                .extend((fill == Some(CellFillChoice::Gradient)).then(|| {
                    tooltip(
                        text_input("角度", &self.cell_gradient_angle)
                            .on_input(Message::CellGradientAngleDraft)
                            .on_submit(Message::ApplyCellGradientAngle)
                            .size(layout.field_text)
                            .padding(layout.padding)
                            .width(layout.angle_width),
                        text("角度（度）を入力して Enter").size(11),
                        tooltip::Position::Bottom,
                    )
                    .into()
                }))
                .extend((fill == Some(CellFillChoice::PathGradient)).then(|| {
                    tooltip(
                        text_input("25,25,75,75", &self.cell_gradient_path)
                            .on_input(Message::CellGradientPathDraft)
                            .on_submit(Message::ApplyCellGradientPath)
                            .size(layout.field_text)
                            .padding(layout.padding)
                            .width(layout.path_width),
                        text("内側の矩形を左・上・右・下の順に % で入力して Enter").size(11),
                        tooltip::Position::Bottom,
                    )
                    .into()
                }))
                .spacing(4)
                .align_y(iced::Alignment::Center),
                row![
                    column![
                        text(if has_gradient { "開始色" } else { "前景" }).size(layout.caption_text),
                        text_input(placeholder(0), color(0))
                            .on_input_maybe(
                                (detail_editable
                                    && (has_gradient
                                        || matches!(fill, Some(CellFillChoice::Stripes(_)))))
                                .then_some(|value| Message::CellFillColorDraft(false, value))
                            )
                            .on_submit_maybe(
                                detail_editable.then_some(Message::ApplyCellFillColor(false))
                            )
                            .size(layout.field_text)
                            .padding(layout.padding)
                            .width(layout.color_width)
                    ],
                    column![
                        text(if has_gradient { "終了色" } else { "背景" }).size(layout.caption_text),
                        text_input(placeholder(1), color(1))
                            .on_input_maybe(
                                detail_editable
                                    .then_some(|value| Message::CellFillColorDraft(true, value))
                            )
                            .on_submit_maybe(
                                detail_editable.then_some(Message::ApplyCellFillColor(true))
                            )
                            .size(layout.field_text)
                            .padding(layout.padding)
                            .width(layout.color_width)
                    ],
                ]
                .spacing(4)
            ]
            .extend(has_gradient.then(|| {
                tooltip(
                    text_input("中間色 50%:#RRGGBB", &self.cell_gradient_stops)
                        .on_input(Message::CellGradientStopsDraft)
                        .on_submit(Message::ApplyCellGradientStops)
                        .size(layout.field_text)
                        .padding(layout.padding)
                        .width(layout.picker_width),
                    text("位置%:色をカンマで区切り Enter。空欄で中間色を削除").size(11),
                    tooltip::Position::Bottom,
                )
                .into()
            }))
            .spacing(2),
        )
    }

    fn chart_title_input(&self, editable: bool) -> Element<'_, Message> {
        use crate::ui_abi::ChartSourceControl as C;
        row![
            chart_title_editor(
                &self.chart_title_editor,
                C::Title,
                editable.then_some(Message::ChartTitleEditor),
            ),
            compact_toggle(
                IconKind::Save,
                &ui_runtime::chart_source_spec(C::ApplyTitle).label,
                editable.then_some(Message::ApplyChartTitle),
                false
            ),
        ]
        .spacing(3)
        .align_y(iced::Alignment::Center)
        .into()
    }

    fn chart_up_down_style_controls(&self) -> Element<'_, Message> {
        use IconKind::Save;
        let editable = !self.doc().read_only;
        let dash_choices = || {
            series::MARKER_DASHES
                .iter()
                .map(|&(label, _)| label)
                .collect::<Vec<_>>()
        };
        group(
            "上下バーの書式",
            column![
                row![
                    text("間隔 %").size(9),
                    hint(
                        text_input("間隔 %", &self.chart_gap_width)
                            .on_input_maybe(editable.then_some(Message::ChartGapDraft))
                            .on_submit_maybe(editable.then_some(Message::ApplyUpDownStyle))
                            .size(11)
                            .padding(3)
                            .width(49),
                        "バーの間隔を幅に対する割合（0〜500%）で指定します。",
                    ),
                    text("上昇色").size(9),
                    hint(
                        text_input("上昇色", &self.chart_up_down_fills[0])
                            .on_input_maybe(
                                editable.then_some(|value| Message::ChartUpDownFillDraft(0, value))
                            )
                            .on_submit_maybe(editable.then_some(Message::ApplyUpDownStyle))
                            .size(11)
                            .padding(3)
                            .width(92),
                        "上昇色を #RRGGBB または #RRGGBBAA で指定します。空欄は自動です。",
                    ),
                    text("下降色").size(9),
                    hint(
                        text_input("下降色", &self.chart_up_down_fills[1])
                            .on_input_maybe(
                                editable.then_some(|value| Message::ChartUpDownFillDraft(1, value))
                            )
                            .on_submit_maybe(editable.then_some(Message::ApplyUpDownStyle))
                            .size(11)
                            .padding(3)
                            .width(92),
                        "下降色を #RRGGBB または #RRGGBBAA で指定します。空欄は自動です。",
                    ),
                    text("上昇線種").size(9),
                    pick_list(
                        dash_choices(),
                        Some(self.chart_up_down_dashes[0]),
                        |value| Message::ChartUpDownDashDraft(0, value)
                    )
                    .text_size(11)
                    .padding(3)
                    .width(92),
                    text("下降線種").size(9),
                    pick_list(
                        dash_choices(),
                        Some(self.chart_up_down_dashes[1]),
                        |value| Message::ChartUpDownDashDraft(1, value)
                    )
                    .text_size(11)
                    .padding(3)
                    .width(92),
                ]
                .spacing(3)
                .align_y(iced::Alignment::Center)
                .extend(
                    self.chart_up_down_dashes
                        .iter()
                        .enumerate()
                        .filter(|&(_, &dash)| dash == series::CUSTOM_MARKER_DASH)
                        .map(|(index, _)| {
                            hint(
                                text_input(
                                    ["上昇 400:300", "下降 400:300"][index],
                                    &self.chart_up_down_custom_dashes[index],
                                )
                                .on_input_maybe(editable.then_some(move |value| {
                                    Message::ChartUpDownCustomDashDraft(index, value)
                                }))
                                .on_submit_maybe(editable.then_some(Message::ApplyUpDownStyle))
                                .size(11)
                                .padding(3)
                                .width(112),
                                ["上昇バー", "下降バー"][index],
                            )
                        })
                ),
                row![
                    text("上昇線 pt").size(9),
                    hint(
                        text_input("自動", &self.chart_up_down_widths[0])
                            .on_input_maybe(
                                editable
                                    .then_some(|value| Message::ChartUpDownWidthDraft(0, value))
                            )
                            .on_submit_maybe(editable.then_some(Message::ApplyUpDownStyle))
                            .size(11)
                            .padding(3)
                            .width(49),
                        "上昇バーの輪郭線幅です。空欄は自動です。",
                    ),
                    text("下降線 pt").size(9),
                    hint(
                        text_input("自動", &self.chart_up_down_widths[1])
                            .on_input_maybe(
                                editable
                                    .then_some(|value| Message::ChartUpDownWidthDraft(1, value))
                            )
                            .on_submit_maybe(editable.then_some(Message::ApplyUpDownStyle))
                            .size(11)
                            .padding(3)
                            .width(49),
                        "下降バーの輪郭線幅です。空欄は自動です。",
                    ),
                    text("上昇線色").size(9),
                    hint(
                        text_input("自動", &self.chart_up_down_line_colors[0])
                            .on_input_maybe(
                                editable.then_some(|value| Message::ChartUpDownLineColorDraft(
                                    0, value
                                ))
                            )
                            .on_submit_maybe(editable.then_some(Message::ApplyUpDownStyle))
                            .size(11)
                            .padding(3)
                            .width(92),
                        "#RRGGBB または #RRGGBBAA。空欄は自動、透明度 00 は線なしです。",
                    ),
                    text("下降線色").size(9),
                    hint(
                        text_input("自動", &self.chart_up_down_line_colors[1])
                            .on_input_maybe(
                                editable.then_some(|value| Message::ChartUpDownLineColorDraft(
                                    1, value
                                ))
                            )
                            .on_submit_maybe(editable.then_some(Message::ApplyUpDownStyle))
                            .size(11)
                            .padding(3)
                            .width(92),
                        "#RRGGBB または #RRGGBBAA。空欄は自動、透明度 00 は線なしです。",
                    ),
                    compact_toggle(
                        Save,
                        "適用",
                        editable.then_some(Message::ApplyUpDownStyle),
                        false
                    ),
                ]
                .spacing(3)
                .align_y(iced::Alignment::Center)
            ]
            .spacing(3),
        )
    }

    fn chart_line_overlay_style_controls(
        &self,
        chart: &Chart,
        drop: bool,
    ) -> Option<Element<'_, Message>> {
        use IconKind::Save;
        let (style, label, color, width, apply) = if drop {
            (
                &chart.drop_lines,
                "降下線の書式",
                &self.chart_drop_line_color,
                &self.chart_drop_line_width,
                Message::ApplyChartDropLineStyle,
            )
        } else {
            (
                &chart.high_low_lines,
                "高低線の書式",
                &self.chart_high_low_color,
                &self.chart_high_low_width,
                Message::ApplyChartHighLowStyle,
            )
        };
        if style.is_none() || (chart.kind != "折れ線" && !(drop && chart.kind == "面")) {
            return None;
        }
        let apply = (!self.doc().read_only).then_some(apply);
        let slot = usize::from(drop);
        let dash = self.chart_overlay_dashes[slot];
        Some(group(
            label,
            row![
                hint(
                    text_input("色（自動）", color)
                        .on_input_maybe(apply.as_ref().map(|_| move |value| {
                            if drop {
                                Message::ChartDropLineColor(value)
                            } else {
                                Message::ChartHighLowColor(value)
                            }
                        }))
                        .on_submit_maybe(apply.clone())
                        .size(11)
                        .padding(3)
                        .width(93),
                    "色を #RRGGBB または #RRGGBBAA で指定します。空欄は自動です。",
                ),
                hint(
                    text_input("幅 pt", width)
                        .on_input_maybe(apply.as_ref().map(|_| move |value| {
                            if drop {
                                Message::ChartDropLineWidth(value)
                            } else {
                                Message::ChartHighLowWidth(value)
                            }
                        }))
                        .on_submit_maybe(apply.clone())
                        .size(11)
                        .padding(3)
                        .width(46),
                    "線幅をポイントで指定します。空欄は自動です。",
                ),
                pick_list(
                    series::MARKER_DASHES
                        .iter()
                        .map(|&(label, _)| label)
                        .collect::<Vec<_>>(),
                    Some(dash),
                    move |value| Message::ChartOverlayDash(drop, value),
                )
                .text_size(11)
                .padding(3)
                .width(105),
            ]
            .spacing(3)
            .align_y(iced::Alignment::Center)
            .extend((dash == series::CUSTOM_MARKER_DASH).then(|| {
                hint(
                    text_input("400:300,100:200", &self.chart_overlay_custom_dashes[slot])
                        .on_input_maybe(
                            apply
                                .as_ref()
                                .map(|_| move |value| Message::ChartOverlayCustomDash(drop, value)),
                        )
                        .on_submit_maybe(apply.clone())
                        .size(11)
                        .padding(3)
                        .width(116),
                    "線と隙間を線幅に対する百分率で指定します。",
                )
            }))
            .push(compact_toggle(Save, "線を適用", apply, false)),
        ))
    }

    fn chart_grouping_controls(&self, chart: &Chart) -> Vec<Element<'_, Message>> {
        use IconKind::{Save, Undo};
        let mut groups = Vec::with_capacity(2);
        if matches!(chart.kind.as_str(), "折れ線" | "面") {
            let choices = ["標準", "積み上げ", "100%積み上げ"];
            let selected = match chart.grouping {
                BarGrouping::Clustered => choices[0],
                BarGrouping::Stacked => choices[1],
                BarGrouping::PercentStacked => choices[2],
            };
            groups.push(group(
                if chart.kind == "面" {
                    "面グラフの種類"
                } else {
                    "折れ線の種類"
                },
                pick_list(choices, Some(selected), |choice| {
                    Message::ChartGrouping(match choice {
                        "積み上げ" => BarGrouping::Stacked,
                        "100%積み上げ" => BarGrouping::PercentStacked,
                        _ => BarGrouping::Clustered,
                    })
                })
                .text_size(11)
                .padding(4)
                .width(120),
            ));
        }
        if matches!(chart.kind.as_str(), "棒" | "横棒") {
            groups.push(group(
                "棒の配置",
                column![
                    pick_list(
                        vec![
                            BarGrouping::Clustered,
                            BarGrouping::Stacked,
                            BarGrouping::PercentStacked,
                        ],
                        Some(chart.grouping),
                        Message::ChartGrouping,
                    )
                    .text_size(11)
                    .padding(4)
                    .width(130),
                    checkbox(chart.bar_vary_colors)
                        .label("棒ごとに色を変える")
                        .size(13)
                        .text_size(10)
                        .on_toggle_maybe(
                            (!self.doc().read_only && chart.series.len() <= 1)
                                .then_some(Message::ChartBarVaryColors)
                        ),
                ]
                .spacing(3),
            ));
            groups.push(group(
                "棒の間隔 / 重なり",
                row![
                    column![
                        small_field("間隔 %", &self.chart_gap_width, Message::ChartGapDraft, 45.),
                        small_field(
                            "重なり %",
                            &self.chart_overlap,
                            Message::ChartOverlapDraft,
                            45.
                        )
                    ]
                    .spacing(4),
                    column![
                        compact(Save, "適用", Message::ApplyBarLayout),
                        compact(Undo, "戻す", Message::ResetBarLayout)
                    ]
                ]
                .spacing(5),
            ));
        }
        groups
    }

    fn chart_data_visibility_controls(&self, chart: &Chart) -> Element<'_, Message> {
        let editable = !self.doc().read_only;
        let include_hidden = checkbox(!chart.pie.visible_only)
            .label("非表示行・列を含める")
            .size(15)
            .text_size(12)
            .on_toggle_maybe(editable.then_some(Message::ChartIncludeHidden));
        let mut controls = column![].spacing(3);
        if chart.kind == "バブル" {
            let options = ["点を除外", "ゼロとして描く"];
            let selected = options[usize::from(chart.blank_mode == ChartBlankMode::Zero)];
            let choices = if editable { options.to_vec() } else { vec![selected] };
            controls = controls.push(hint(
                pick_list(choices, Some(selected), move |label| {
                    Message::ChartBlankMode(if label == options[1] {
                        ChartBlankMode::Zero
                    } else {
                        ChartBlankMode::Gap
                    })
                })
                .text_size(13)
                .padding(3)
                .width(110),
                "X値・Y値が空白の点の扱いです。大きさが空白の点は表示しません。",
            ));
        } else if matches!(chart.kind.as_str(), "折れ線" | "面" | "散布図" | "レーダー") {
            let mut modes = vec![ChartBlankMode::Gap, ChartBlankMode::Zero];
            if matches!(chart.kind.as_str(), "折れ線" | "レーダー")
                || chart.kind == "散布図"
                    && formats::scatter_style(chart)
                        .as_deref()
                        .is_some_and(formats::scatter_style_has_lines)
            {
                modes.push(ChartBlankMode::Span);
            }
            let selected = if modes.contains(&chart.blank_mode) {
                chart.blank_mode
            } else {
                ChartBlankMode::Gap
            };
            modes.retain(|mode| editable || *mode == selected);
            controls = controls.push(
                pick_list(modes, Some(selected), Message::ChartBlankMode)
                    .text_size(13)
                    .padding(3)
                    .width(110),
            );
        }
        if matches!(chart.kind.as_str(), "折れ線" | "散布図" | "バブル" | "レーダー") {
            controls = controls.push(
                checkbox(chart.na_as_blank)
                    .label("#N/A を空白扱い")
                    .size(15)
                    .text_size(12)
                    .on_toggle_maybe(editable.then_some(Message::ChartNaAsBlank)),
            );
        }
        if chart.kind == "バブル" {
            captioned_group_with_metrics("空白・非表示", controls.push(include_hidden), 13, 3)
        } else {
            group("空白セルと非表示データ", controls.push(include_hidden))
        }
    }

    fn chart_category_tick_controls(&self, chart: &Chart) -> Vec<Element<'_, Message>> {
        use IconKind::Save;
        let mut groups = Vec::with_capacity(7);
        if !matches!(chart.kind.as_str(), "散布図" | "バブル") {
            let mut position = row![
                pick_list(
                    [
                        AxisLabelPosition::NextTo,
                        AxisLabelPosition::Low,
                        AxisLabelPosition::High,
                    ],
                    Some(chart.category_labels.position),
                    Message::ChartCategoryLabelPosition,
                )
                .text_size(11)
                .padding(3)
                .width(105)
            ]
            .spacing(4);
            if !chart.category_labels.date_axis && !self.doc().read_only {
                position = position.push(
                    pick_list(
                        [
                            None,
                            Some(ChartCategoryAlignment::Left),
                            Some(ChartCategoryAlignment::Center),
                            Some(ChartCategoryAlignment::Right),
                        ]
                        .map(CategoryAlignmentChoice),
                        Some(CategoryAlignmentChoice(chart.category_labels.alignment)),
                        |choice| Message::ChartCategoryLabelAlignment(choice.0),
                    )
                    .text_size(11)
                    .padding(3)
                    .width(92),
                );
            }
            let mut visibility = row![
                checkbox(chart.category_labels.visible)
                    .label("表示")
                    .on_toggle(Message::ChartCategoryLabelVisible)
                    .text_size(11)
            ]
            .spacing(8);
            if !chart.category_labels.date_axis
                && !self.doc().read_only
                && let Some(show_all) = chart.category_labels.show_all_levels
            {
                visibility = visibility.push(
                    checkbox(show_all)
                        .label("上位ラベルも表示")
                        .on_toggle(Message::ChartCategoryLabelLevels)
                        .text_size(11),
                );
            }
            groups.push(group(
                "項目ラベル",
                column![
                    visibility,
                    position,
                    row![
                        text("軸との距離 %").size(11),
                        text_input("既定", &self.chart_category_label_offset)
                            .on_input(Message::ChartCategoryLabelOffsetDraft)
                            .on_submit(Message::ApplyChartCategoryLabelOffset)
                            .size(11)
                            .padding(3)
                            .width(52),
                        compact(Save, "適用", Message::ApplyChartCategoryLabelOffset),
                    ]
                    .spacing(4)
                    .align_y(iced::Alignment::Center),
                ]
                .spacing(4),
            ));
        }
        if !matches!(chart.kind.as_str(), "散布図" | "バブル")
            && (!chart.category_labels.date_axis
                || matches!(chart.kind.as_str(), "棒" | "横棒" | "折れ線" | "面"))
            && !self.doc().read_only
        {
            let mut major = column![
                pick_list(
                    [
                        AxisTickMark::None,
                        AxisTickMark::Inside,
                        AxisTickMark::Outside,
                        AxisTickMark::Cross,
                    ],
                    Some(chart.category_labels.major_tick.unwrap_or_default()),
                    Message::ChartCategoryMajorTick,
                )
                .text_size(11)
                .padding(3)
                .width(105),
            ]
            .spacing(3);
            if !chart.category_labels.date_axis {
                major = major.push(
                    row![
                        text_input("既定", &self.chart_category_tick_interval)
                            .on_input(Message::ChartCategoryTickIntervalDraft)
                            .on_submit(Message::ApplyChartCategoryTickInterval)
                            .size(11)
                            .padding(3)
                            .width(68),
                        compact(Save, "適用", Message::ApplyChartCategoryTickInterval),
                    ]
                    .spacing(3)
                    .align_y(iced::Alignment::Center),
                );
            }
            groups.push(group("項目軸の主目盛線", major));
            groups.push(group(
                "項目軸の補助目盛線",
                pick_list(
                    [
                        AxisTickMark::None,
                        AxisTickMark::Inside,
                        AxisTickMark::Outside,
                        AxisTickMark::Cross,
                    ],
                    Some(chart.category_labels.minor_tick.unwrap_or_default()),
                    Message::ChartCategoryMinorTick,
                )
                .text_size(11)
                .padding(3)
                .width(105),
            ));
            groups.push(group(
                "項目軸のグリッド線",
                column![
                    checkbox(chart.category_labels.gridlines[0])
                        .label("主グリッド線")
                        .on_toggle(|enabled| Message::ChartCategoryGridlines {
                            minor: false,
                            enabled
                        })
                        .text_size(11),
                    checkbox(chart.category_labels.gridlines[1])
                        .label("補助グリッド線")
                        .on_toggle(|enabled| Message::ChartCategoryGridlines {
                            minor: true,
                            enabled
                        })
                        .text_size(11),
                ]
                .spacing(8),
            ));
            if !chart.category_labels.date_axis {
                groups.push(group(
                    "項目軸の配置",
                    pick_list(
                        ["項目の中央", "項目の間"],
                        Some(if chart.category_ticks_between() {
                            "項目の間"
                        } else {
                            "項目の中央"
                        }),
                        |label| Message::ChartCategoryTicksBetween(label == "項目の間"),
                    )
                    .text_size(11)
                    .padding(3)
                    .width(98),
                ));
                groups.push(group(
                    "項目ラベルの間隔",
                    row![
                        text_input("自動", &self.chart_category_label_interval)
                            .on_input(Message::ChartCategoryLabelIntervalDraft)
                            .on_submit(Message::ApplyChartCategoryLabelInterval)
                            .size(11)
                            .padding(3)
                            .width(68),
                        compact(Save, "適用", Message::ApplyChartCategoryLabelInterval),
                    ]
                    .spacing(3)
                    .align_y(iced::Alignment::Center),
                ));
            }
        }
        groups.push(group(
            "数値ラベル位置",
            pick_list(
                [
                    AxisLabelPosition::NextTo,
                    AxisLabelPosition::Low,
                    AxisLabelPosition::High,
                ],
                Some(chart.axis_display.position),
                Message::ChartAxisLabelPosition,
            )
            .text_size(11)
            .padding(3)
            .width(105),
        ));
        groups
    }

    fn chart_category_axis_controls(&self, chart: &Chart) -> [Element<'_, Message>; 2] {
        let date = chart.category_labels.date_axis;
        [
            group(
                "数値軸の交差位置",
                column![
                    text_input(
                        if date {
                            "自動 / 最小 / 最大 / 日付"
                        } else {
                            "自動 / 最小 / 最大 / 項目番号"
                        },
                        &self.chart_value_axis_crossing,
                    )
                    .on_input(Message::ChartValueAxisCrossingDraft)
                    .on_submit(Message::ApplyChartValueAxisCrossing)
                    .size(11)
                    .padding(3)
                    .width(110),
                    compact(IconKind::Save, "適用", Message::ApplyChartValueAxisCrossing),
                ]
                .spacing(3),
            ),
            group(
                "項目軸の種類",
                pick_list(
                    ["文字軸", "日付軸"],
                    Some(if date { "日付軸" } else { "文字軸" }),
                    |label| Message::ChartCategoryDateAxis(label == "日付軸"),
                )
                .text_size(11)
                .padding(3)
                .width(100),
            ),
        ]
    }

    fn chart_date_axis_controls(&self, chart: &Chart) -> Vec<Element<'_, Message>> {
        use IconKind::Save;
        let mut groups = Vec::with_capacity(5);
        groups.push(group(
            "日付軸の基準単位",
            pick_list(
                [
                    DateAxisBaseUnit::Automatic,
                    DateAxisBaseUnit::Days,
                    DateAxisBaseUnit::Months,
                    DateAxisBaseUnit::Years,
                ],
                Some(chart.category_labels.date_base_unit),
                Message::ChartDateBaseUnit,
            )
            .text_size(11)
            .padding(3)
            .width(72),
        ));
        groups.push(group(
            "日付軸（空欄で自動）",
            row![
                column![
                    small_field(
                        "最小日",
                        &self.chart_date_bounds_draft[0],
                        |text| Message::ChartDateBoundDraft {
                            maximum: false,
                            text
                        },
                        100.,
                    ),
                    small_field(
                        "最大日",
                        &self.chart_date_bounds_draft[1],
                        |text| Message::ChartDateBoundDraft {
                            maximum: true,
                            text
                        },
                        100.,
                    ),
                ]
                .spacing(5),
                command(Save, "適用", Message::ApplyChartDateBounds),
            ]
            .spacing(4),
        ));
        groups.push(self.chart_date_format_controls());
        for (minor, title) in [
            (false, "日付軸の主目盛間隔"),
            (true, "日付軸の補助目盛間隔"),
        ] {
            let (amount, unit) = &self.chart_date_interval_drafts[usize::from(minor)];
            groups.push(group(
                title,
                row![
                    text_input("既定", amount)
                        .on_input(move |text| Message::ChartDateIntervalDraft { minor, text })
                        .on_submit(Message::ApplyChartDateInterval(minor))
                        .size(11)
                        .padding(3)
                        .width(54),
                    pick_list(["日", "月", "年"], Some(*unit), move |unit| {
                        Message::ChartDateIntervalUnit { minor, unit }
                    })
                    .text_size(11)
                    .padding(3),
                    compact(Save, "適用", Message::ApplyChartDateInterval(minor)),
                ]
                .spacing(3)
                .align_y(iced::Alignment::Center),
            ));
        }
        groups
    }

    fn chart_date_format_controls(&self) -> Element<'_, Message> {
        let (format, linked) = &self.chart_date_format_draft;
        group(
            "日付軸の表示形式",
            column![
                text_input("yyyy-mm-dd", format)
                    .on_input(Message::ChartDateFormatDraft)
                    .on_submit(Message::ApplyChartDateFormat)
                    .size(11)
                    .padding(3)
                    .width(122),
                row![
                    compact_selected(
                        IconKind::Copy,
                        "セル書式と連動",
                        Message::ChartDateFormatLinkedDraft(!linked),
                        *linked
                    ),
                    compact(IconKind::Save, "適用", Message::ApplyChartDateFormat),
                ]
                .spacing(3),
            ]
            .spacing(3),
        )
    }

    fn bubble_display_controls(&self, chart: &Chart) -> Option<Element<'_, Message>> {
        use IconKind::Save;
        formats::bubble_options(chart).map(|(_, by_area, negative)| {
            let [
                editable,
                _area_selected,
                diameter_selected,
                negative_selected,
            ] = ui_runtime::chart_bubble_states(!self.doc().read_only, by_area, negative);
            let spec = ui_runtime::chart_bubble_spec;
            let scale = spec(1);
            let apply = editable.then_some(Message::ApplyBubbleScale);
            let area = spec(3).label.as_str();
            let diameter = spec(4).label.as_str();
            let selected = if diameter_selected { diameter } else { area };
            let options = if editable { vec![area, diameter] } else { vec![selected] };
            captioned_group_with_metrics(
                &spec(0).label,
                row![
                    column![
                        text_input(&scale.label, &self.bubble_scale_draft)
                            .on_input_maybe(editable.then_some(Message::BubbleScaleDraft))
                            .on_submit_maybe(apply.clone())
                            .size(13)
                            .padding([3, 5])
                            .width(scale.width),
                        pick_list(options, Some(selected), move |choice| {
                            Message::BubbleArea(choice == area)
                        })
                        .text_size(13)
                        .padding([3, 5])
                        .width(scale.width),
                        checkbox(negative_selected)
                            .label(spec(5).label.as_str())
                            .size(14)
                            .text_size(12)
                            .on_toggle_maybe(editable.then_some(Message::BubbleShowNegative)),
                    ].spacing(3),
                    compact_toggle(Save, &spec(2).label, apply, false),
                ]
                .spacing(4)
                .align_y(iced::Alignment::Center),
                13,
                3,
            )
        })
    }

    fn scatter_display_picker(&self, show_placeholder: bool) -> Element<'_, Message> {
        let spec = ui_runtime::chart_scatter_field();
        let choices = ui_runtime::chart_scatter_styles()
            .iter()
            .map(|(label, _)| label.as_str())
            .collect::<Vec<_>>();
        let picker = pick_list(
            choices,
            self.scatter_display_style,
            Message::ScatterDisplayStyle,
        )
        .text_size(spec.text_size)
        .padding(spec.padding)
        .width(spec.width);
        if show_placeholder {
            picker.placeholder(&spec.hint).into()
        } else {
            picker.into()
        }
    }

    fn additional_chart_source_controls(&self) -> Option<Element<'_, Message>> {
        let choices = self.additional_chart_source_choices();
        if choices.is_empty() {
            return None;
        }
        let target = self.additional_chart_sources.target.clone();
        let selected = choices
            .iter()
            .find(|choice| target.as_ref() == Some(&choice.target))
            .cloned();
        let editable = !self.doc().read_only;
        let apply = target
            .clone()
            .filter(|_| editable)
            .map(Message::ApplyChartAdditionalSource);
        let field = |index: usize, label| {
            text_input(label, &self.additional_chart_sources.ranges[index])
                .on_input_maybe(target.clone().filter(|_| editable).map(move |target| {
                    move |value| Message::ChartAdditionalSourceRange(target.clone(), index, value)
                }))
                .on_submit_maybe(apply.clone())
                .size(11)
                .padding(3)
                .width(185)
        };
        Some(group(
            "追加系列の項目と値",
            row![
                pick_list(choices, selected, |choice: chart_sources::Choice| {
                    Message::ChartAdditionalSourceChoice(choice.target)
                })
                .placeholder("追加系列を選択")
                .text_size(11)
                .padding(3)
                .width(155),
                column![field(0, "項目の範囲 / 名前"), field(1, "値の範囲 / 名前")].spacing(3),
                compact_toggle(IconKind::Save, "範囲適用", apply, false),
            ]
            .spacing(4),
        ))
    }

    fn chart_series_source_controls(&self) -> Option<Element<'_, Message>> {
        let Content::Sheets(sheets) = &self.doc().content else {
            return None;
        };
        let sheet = sheets.get(self.sheet)?;
        let chart = sheet.charts.get(self.selected_chart?)?;
        if !matches!(
            chart.kind.as_str(),
            "棒" | "横棒" | "折れ線" | "面" | "レーダー" | "散布図" | "バブル" | "円" | "ドーナツ"
        ) {
            return None;
        }
        let pie = matches!(chart.kind.as_str(), "円" | "ドーナツ");
        let source_index = if pie {
            self.pie_edit_ring
        } else {
            self.chart_series_index
        };
        let choices: Vec<String> = if pie {
            std::iter::once(chart.pie.series_name.as_deref().unwrap_or("系列1"))
                .chain(
                    chart
                        .pie
                        .doughnut_rings
                        .iter()
                        .map(|ring| ring.name.as_str()),
                )
                .enumerate()
                .map(|(index, name)| {
                    format!(
                        "{}: {}",
                        index + 1,
                        name.lines().collect::<Vec<_>>().join(" ")
                    )
                })
                .collect()
        } else if chart.series.is_empty() {
            vec!["1: 系列1".into()]
        } else {
            chart
                .series
                .iter()
                .take(64)
                .enumerate()
                .map(|(index, series)| {
                    format!(
                        "{}: {}",
                        index + 1,
                        series.name.lines().collect::<Vec<_>>().join(" ")
                    )
                })
                .collect()
        };
        let selected = choices.get(source_index).cloned();
        let editable = selected.is_some() && !self.doc().read_only;
        let apply = editable.then_some(Message::ApplyScatterSeriesRanges);
        let bubble = chart.kind == "バブル";
        let selector = group(
            "編集する系列",
            pick_list(choices, selected, Message::ChartSeriesChoice)
                .text_size(14)
                .padding([4, 6])
                .width(if bubble { 144 } else { 175 }),
        );
        let field = |index: usize, label, placeholder| {
            series_reference_field(
                label,
                text_input(placeholder, &self.scatter_series_ranges[index])
                    .on_input_maybe(
                        editable.then_some(move |value| Message::ScatterSeriesRange(index, value)),
                    )
                    .on_submit_maybe(apply.clone()),
                bubble,
            )
        };
        let numeric = matches!(chart.kind.as_str(), "散布図" | "バブル");
        let mut controls = row![selector].spacing(4);
        let references = formats::referenced_series_ranges(chart, sheet, source_index);
        let automatic = references.as_ref().is_some_and(|(ranges, hierarchical)| {
            !numeric
                && !matches!(chart.kind.as_str(), "円" | "ドーナツ")
                && (ranges[0].is_empty()
                    || (!hierarchical
                        && formats::charts::can_use_automatic_categories(chart, source_index)))
        });
        if numeric || references.is_some() {
            let category = if automatic {
                field(0, "項目", "範囲 / 名前・空欄で自動連番")
            } else {
                field(
                    0,
                    if numeric { "X" } else { "項目" },
                    if numeric {
                        "X範囲 / 名前"
                    } else {
                        "項目の範囲 / 名前"
                    },
                )
            };
            let values = field(
                1,
                if numeric { "Y" } else { "値" },
                if numeric { "Y範囲 / 名前" } else { "値の範囲 / 名前" },
            );
            let mut inputs = column![category, values].spacing(3);
            if bubble {
                inputs = inputs.push(series_reference_field(
                    "サイズ",
                    text_input("範囲 / 名前", &self.bubble_size_range)
                        .on_input_maybe(editable.then_some(Message::BubbleSizeRange))
                        .on_submit_maybe(apply.clone()),
                    true,
                ));
            }
            let fields = row![
                inputs,
                compact_toggle(IconKind::Save, "範囲を適用", apply, false),
            ]
            .spacing(4)
            .align_y(iced::Alignment::Center);
            if bubble {
                controls = controls
                    .push(captioned_group_with_metrics("X・Y・サイズの参照範囲", fields, 13, 3))
                    .push(self.chart_data_visibility_controls(chart))
                    .extend(self.bubble_display_controls(chart));
            } else {
                let label = if numeric { "X・Yの参照範囲" } else { "項目と値の参照範囲" };
                controls = controls.push(group(label, fields));
            }
        }
        Some(controls.into())
    }

    fn grouped_scatter_series_controls(&self, chart: &Chart) -> Element<'_, Message> {
        let choices = chart
            .series
            .iter()
            .enumerate()
            .map(|(index, series)| format!("{}: {}", index + 1, series.name))
            .collect::<Vec<_>>();
        let selected = choices.get(self.chart_series_index).cloned();
        let count = choices.len();
        let editable = selected.is_some() && !self.doc().read_only;
        let apply = editable.then_some(Message::ApplyScatterSeriesRanges);
        let bubble = chart.kind == "バブル";
        let field = |index: usize, label, placeholder| {
            series_reference_field(
                label,
                text_input(placeholder, &self.scatter_series_ranges[index])
                    .on_input_maybe(
                        editable.then_some(move |value| Message::ScatterSeriesRange(index, value)),
                    )
                    .on_submit_maybe(apply.clone()),
                bubble,
            )
        };
        group(
            if bubble {
                "バブルの系列と範囲"
            } else {
                "散布図の系列と範囲"
            },
            row![
                column![field(0, "X", "範囲 / 名前"), field(1, "Y", "範囲 / 名前"),]
                    .extend(bubble.then(|| {
                        series_reference_field(
                            "サイズ",
                            text_input("範囲 / 名前", &self.bubble_size_range)
                                .on_input_maybe(editable.then_some(Message::BubbleSizeRange))
                                .on_submit_maybe(apply.clone()),
                            bubble,
                        )
                        .into()
                    }))
                    .spacing(3),
                column![
                    row![
                        pick_list(choices, selected, Message::ChartSeriesChoice)
                            .text_size(14)
                            .padding([4, 6])
                            .width(175),
                        compact_toggle(
                            IconKind::Add,
                            "系列を追加",
                            (editable && count < 64).then_some(Message::AddChartSeries),
                            false
                        ),
                        compact_toggle(
                            IconKind::Remove,
                            "系列を削除",
                            (editable && count > 1).then_some(Message::DeleteChartSeries),
                            false
                        ),
                    ]
                    .spacing(2)
                    .align_y(iced::Alignment::Center),
                    row![
                        compact_toggle(
                            IconKind::MoveUp,
                            "前へ",
                            (editable && self.chart_series_index > 0)
                                .then_some(Message::MoveChartSeries(true)),
                            false
                        ),
                        compact_toggle(
                            IconKind::MoveDown,
                            "後へ",
                            (editable && self.chart_series_index + 1 < count)
                                .then_some(Message::MoveChartSeries(false)),
                            false
                        ),
                        compact_toggle(IconKind::Save, "範囲を適用", apply, false),
                    ]
                    .spacing(2),
                ]
                .spacing(2),
            ]
            .spacing(4),
        )
    }

    fn scatter_point_marker_controls(&self) -> Element<'_, Message> {
        use IconKind::Save;
        group(
            "データ点のマーカー",
            column![
                row![
                    small_field(
                        "点番号",
                        &self.scatter_point,
                        Message::ScatterPointDraft,
                        43.
                    ),
                    pick_list(
                        ["系列に従う"]
                            .into_iter()
                            .chain(series::MARKER_SHAPES.iter().map(|entry| entry.0))
                            .collect::<Vec<_>>(),
                        Some(self.scatter_point_shape),
                        Message::ScatterPointShape,
                    )
                    .text_size(10)
                    .padding(3)
                    .width(94),
                    small_field(
                        "サイズ",
                        &self.scatter_point_size,
                        Message::ScatterPointSize,
                        45.
                    ),
                    hint(
                        small_field(
                            "塗り色",
                            &self.scatter_point_paint[0],
                            |value| Message::ScatterPointPaint(0, value),
                            80.
                        ),
                        "#RRGGBB または #RRGGBBAA。空欄で系列に従う。"
                    ),
                    hint(
                        small_field(
                            "枠線色",
                            &self.scatter_point_paint[1],
                            |value| Message::ScatterPointPaint(1, value),
                            80.
                        ),
                        "#RRGGBB または #RRGGBBAA。空欄で系列に従う。"
                    ),
                ]
                .spacing(4)
                .align_y(iced::Alignment::Center),
                row![
                    hint(
                        small_field(
                            "枠線幅 pt",
                            &self.scatter_point_width,
                            Message::ScatterPointWidth,
                            52.
                        ),
                        "空欄で系列に従う。"
                    ),
                    pick_list(
                        ["系列に従う"]
                            .into_iter()
                            .chain(series::MARKER_DASHES.iter().map(|entry| entry.0))
                            .collect::<Vec<_>>(),
                        Some(self.scatter_point_dash),
                        Message::ScatterPointDash
                    )
                    .text_size(10)
                    .padding(3)
                    .width(94),
                    small_field(
                        "カスタム破線",
                        &self.scatter_point_custom_dash,
                        Message::ScatterPointCustomDash,
                        85.
                    ),
                    compact(Save, "適用", Message::ApplyScatterPointMarker),
                ]
                .spacing(4)
                .align_y(iced::Alignment::Center),
            ]
            .spacing(3),
        )
    }

    fn chart_bar_point_controls(&self, bubble: bool) -> [Element<'_, Message>; 2] {
        let spec = ui_runtime::chart_filled_point_spec(bubble);
        let [index, fill, stroke, width, dash] = &spec.fields;
        let editable = !self.doc().read_only;
        let apply = || {
            hint(
                described_command(&spec.apply, editable.then_some(Message::ApplyChartBarPointFill))
                    .style(|_, status| command_style(status, false)),
                &spec.apply.label,
            )
        };
        [
            {
                group(
                &spec.headings[0],
                row![
                    hint(
                        described_print_input(index, &index.label, &self.chart_bar_point_index)
                            .on_input_maybe(editable.then_some(Message::ChartBarPointIndex)),
                        &index.hint,
                    ),
                    hint(
                        described_print_input(fill, &fill.label, &self.chart_bar_point_color)
                            .on_input_maybe(editable.then_some(Message::ChartBarPointColor))
                            .on_submit_maybe(editable.then_some(Message::ApplyChartBarPointFill)),
                        &fill.hint,
                    ),
                    gradient_series_field(0, &self.chart_bar_point_gradient[0], |value| Message::ChartBarPointGradient(0, value), editable.then_some(Message::ApplyChartBarPointFill)),
                    gradient_series_field(1, &self.chart_bar_point_gradient[1], |value| Message::ChartBarPointGradient(1, value), editable.then_some(Message::ApplyChartBarPointFill)),
                    gradient_series_field(2, &self.chart_bar_point_gradient[2], |value| Message::ChartBarPointGradient(2, value), editable.then_some(Message::ApplyChartBarPointFill)),
                    apply(),
                ].spacing(4).align_y(iced::Alignment::Center),
            )
            },
            {
                group(
                &spec.headings[1],
                row![
                    hint(
                        described_print_input(stroke, &stroke.label, &self.chart_bar_point_outline[0])
                            .on_input_maybe(editable.then_some(|value| Message::ChartBarPointOutline(0, value)))
                            .on_submit_maybe(editable.then_some(Message::ApplyChartBarPointFill)),
                        &stroke.hint,
                    ),
                    described_print_input(width, &width.label, &self.chart_bar_point_outline[1])
                        .on_input_maybe(editable.then_some(|value| Message::ChartBarPointOutline(1, value)))
                        .on_submit_maybe(editable.then_some(Message::ApplyChartBarPointFill)),
                    pick_list(
                        std::iter::once(series::INHERIT_POINT_DASH)
                            .chain(series::MARKER_DASHES.iter().map(|&(label, _)| label)).collect::<Vec<_>>(),
                        Some(self.chart_bar_point_dash),
                        Message::ChartBarPointDash,
                    ).text_size(spec.dash_picker.text_size)
                        .padding(spec.dash_picker.padding)
                        .width(spec.dash_picker.width),
                ].spacing(4).align_y(iced::Alignment::Center)
                    .extend((self.chart_bar_point_dash == series::CUSTOM_MARKER_DASH).then(|| {
                        described_print_input(dash, &dash.label, &self.chart_bar_point_outline[2])
                            .on_input_maybe(editable.then_some(|value| Message::ChartBarPointOutline(2, value)))
                            .on_submit_maybe(editable.then_some(Message::ApplyChartBarPointFill))
                            .into()
                    }))
                    .push(apply()),
            )
            },
        ]
    }

    fn pie_explosion_control(&self, point: bool, current: &str) -> widget::Row<'_, Message> {
        use IconKind::Save;
        let (caption, tip) = if point {
            ("点を切り離す", "点の切り離し率（%）。空欄で系列の値に戻す")
        } else {
            ("系列を切り離す", "系列全体の切り離し率（%）")
        };
        row![
            hint(
                text_input(
                    if point { "系列値" } else { "%" },
                    self.pie_explosion_input[usize::from(point)]
                        .as_deref()
                        .unwrap_or(current)
                )
                .on_input(move |value| Message::PieExplosionDraft(point, value))
                .on_submit(Message::ApplyPieExplosion(point))
                .size(10)
                .padding(3)
                .width(54),
                tip,
            ),
            compact(Save, caption, Message::ApplyPieExplosion(point)),
        ]
        .spacing(3)
        .align_y(iced::Alignment::Center)
    }

    fn pie_ring_name_controls(&self, chart: &Chart) -> Element<'_, Message> {
        let ring = self
            .pie_edit_ring
            .checked_sub(1)
            .and_then(|index| chart.pie.doughnut_rings.get(index));
        let name = ring.map_or_else(
            || {
                chart
                    .pie
                    .series_name_cell
                    .as_deref()
                    .or(chart.pie.series_name.as_deref())
                    .unwrap_or("系列1")
            },
            |ring| ring.name_cell.as_deref().unwrap_or(&ring.name),
        );
        group(
            "系列名",
            row![
                text_input(
                    "系列名またはセル番地",
                    self.pie_ring_name_input.as_deref().unwrap_or(name)
                )
                .on_input(Message::PieRingNameDraft)
                .on_submit(Message::ApplyPieRingName(false))
                .size(10)
                .padding(3)
                .width(125),
                compact(IconKind::Save, "名前適用", Message::ApplyPieRingName(false)),
                hint(
                    compact(
                        IconKind::Sheet,
                        "セルリンク",
                        Message::ApplyPieRingName(true)
                    ),
                    "A1 または 'シート名'!A1 を入力してリンク"
                ),
            ]
            .spacing(3)
            .align_y(iced::Alignment::Center),
        )
    }

    fn pie_ring_range_controls(
        &self,
        member: &GroupedSheetChart,
        owner: &Sheet,
    ) -> Element<'_, Message> {
        let chart = &member.chart;
        let doughnut = chart.kind == "ドーナツ";
        let current = if self.pie_edit_ring == 0 {
            Some(chart.range.as_str())
        } else {
            chart
                .pie
                .doughnut_rings
                .get(self.pie_edit_ring - 1)
                .and_then(|ring| ring.range.as_deref())
        };
        let source = member
            .series_sources
            .get(self.pie_edit_ring)
            .and_then(Option::as_ref);
        let paired = source.and_then(|source| {
            let categories = source.categories.as_ref()?;
            let values = source.values.as_ref()?;
            let (first, left, last, last_category_col) = categories.area;
            let (value_first, right, value_last, last_value_col) = values.area;
            (categories.sheet.eq_ignore_ascii_case(&values.sheet)
                && (first, last) == (value_first, value_last)
                && left == last_category_col
                && right == last_value_col
                && left <= right)
                .then(|| {
                    let area = format!("{}:{}", address(first, left), address(last, right));
                    if owner.name.eq_ignore_ascii_case(&values.sheet) {
                        area
                    } else {
                        format!("'{}'!{area}", values.sheet.replace('\'', "''"))
                    }
                })
        });
        group(
            if doughnut {
                "リングのデータ範囲"
            } else {
                "データ範囲"
            },
            row![
                hint(
                    text_input(
                        "A1:B6",
                        self.pie_ring_range_input
                            .as_deref()
                            .or(paired.as_deref())
                            .or(current.filter(|_| source.is_none()))
                            .unwrap_or_default()
                    )
                    .on_input(Message::PieRingRangeDraft)
                    .on_submit(Message::ApplyPieRingRange)
                    .size(10)
                    .padding(3)
                    .width(86),
                    "A1:B6 または 'シート名'!A1:B6 でカテゴリ列と値列を指定",
                ),
                compact(IconKind::Save, "範囲適用", Message::ApplyPieRingRange),
            ]
            .extend(doughnut.then(|| {
                hint(
                    compact(IconKind::Add, "リング追加", Message::AddPieRing),
                    "範囲欄に入力したデータを外側のリングとして追加",
                )
            }))
            .spacing(3)
            .align_y(iced::Alignment::Center),
        )
    }

    fn pie_ring_order_controls(&self, chart: &Chart) -> Element<'_, Message> {
        row![
            command_toggle(
                IconKind::MoveLeft,
                "内側へ",
                (self.pie_edit_ring > 0).then_some(Message::MovePieRing(false)),
                false
            ),
            command_toggle(
                IconKind::MoveRight,
                "外側へ",
                (self.pie_edit_ring < chart.pie.doughnut_rings.len())
                    .then_some(Message::MovePieRing(true)),
                false
            ),
            command_toggle(
                IconKind::Remove,
                "リング削除",
                Some(Message::RemovePieRing),
                false
            ),
        ]
        .spacing(3)
        .into()
    }

    fn pie_label_controls(&self, label: &crate::model::PieLabel) -> Element<'_, Message> {
        let bold = label.text_style.as_ref().is_some_and(|style| style.bold);
        let italic = label.text_style.as_ref().is_some_and(|style| style.italic);
        const SEPARATORS: [(&str, Option<&str>); 6] = [
            ("自動", None),
            ("改行", Some("\n")),
            ("カンマ", Some(", ")),
            ("スラッシュ", Some(" / ")),
            ("空白", Some(" ")),
            ("区切りなし", Some("")),
        ];
        let separator_choice = SEPARATORS
            .iter()
            .find_map(|&(name, value)| (value == label.separator.as_deref()).then_some(name));
        const NUMBER_FORMATS: [(&str, Option<&str>, bool); 7] = [
            ("書式自動", None, false),
            ("元のセル", Some("General"), true),
            ("整数", Some("0"), false),
            ("小数2桁", Some("0.00"), false),
            ("桁区切り", Some("#,##0"), false),
            ("百分率", Some("0%"), false),
            ("百分率・小数1桁", Some("0.0%"), false),
        ];
        let number_format = NUMBER_FORMATS.iter().find_map(|&(name, code, linked)| {
            (linked == label.number_format_source_linked
                && (linked || code == label.number_format.as_deref()))
            .then_some(name)
        });
        use PieLabelPosition::{Auto, Center, Inside, Outside};
        group(
            "データラベル",
            column![
                row![
                    checkbox(!label.hidden && label.category)
                        .label("カテゴリ")
                        .size(13)
                        .text_size(10)
                        .on_toggle(|value| Message::ChartPieLabel(PieLabelChange::Category(value))),
                    checkbox(!label.hidden && label.series_name)
                        .label("系列名")
                        .size(13)
                        .text_size(10)
                        .on_toggle(|value| Message::ChartPieLabel(PieLabelChange::SeriesName(
                            value
                        ))),
                    checkbox(!label.hidden && label.value)
                        .label("値")
                        .size(13)
                        .text_size(10)
                        .on_toggle(|value| Message::ChartPieLabel(PieLabelChange::Value(value))),
                    checkbox(!label.hidden && label.percent)
                        .label("割合")
                        .size(13)
                        .text_size(10)
                        .on_toggle(|value| Message::ChartPieLabel(PieLabelChange::Percent(value))),
                    checkbox(label.legend_key)
                        .label("凡例キー")
                        .size(13)
                        .text_size(10)
                        .on_toggle(|value| Message::ChartPieLabel(PieLabelChange::LegendKey(
                            value
                        ))),
                ]
                .spacing(5),
                row![
                    pick_list(
                        [Auto, Center, Inside, Outside],
                        Some(label.position),
                        |value| Message::ChartPieLabel(PieLabelChange::Position(value))
                    )
                    .text_size(10)
                    .padding([2, 5])
                    .width(95),
                    hint(
                        pick_list(
                            SEPARATORS.map(|(name, _)| name),
                            separator_choice,
                            |choice| Message::ChartPieLabel(PieLabelChange::Separator(
                                SEPARATORS
                                    .iter()
                                    .find(|(name, _)| *name == choice)
                                    .and_then(|(_, value)| *value)
                            ))
                        )
                        .placeholder("独自の区切り")
                        .text_size(10)
                        .padding([2, 5])
                        .width(96),
                        "データラベルの区切り"
                    ),
                    hint(
                        pick_list(
                            NUMBER_FORMATS.map(|(name, _, _)| name),
                            number_format,
                            |choice| {
                                let &(_, code, linked) = NUMBER_FORMATS
                                    .iter()
                                    .find(|(name, _, _)| *name == choice)
                                    .expect("a listed number format");
                                Message::ChartPieLabel(PieLabelChange::NumberFormat(code, linked))
                            }
                        )
                        .placeholder("独自の表示形式")
                        .text_size(10)
                        .padding([2, 5])
                        .width(112),
                        "データラベルの表示形式"
                    ),
                    checkbox(label.leader_lines)
                        .label("引き出し線")
                        .size(13)
                        .text_size(10)
                        .on_toggle(|value| Message::ChartPieLabel(PieLabelChange::LeaderLines(
                            value
                        ))),
                    compact_selected(
                        IconKind::Bold,
                        "太字",
                        Message::ChartPieLabel(PieLabelChange::Bold(!bold)),
                        bold
                    ),
                    compact_selected(
                        IconKind::Italic,
                        "斜体",
                        Message::ChartPieLabel(PieLabelChange::Italic(!italic)),
                        italic
                    ),
                ]
                .spacing(5),
            ]
            .spacing(4),
        )
    }

    fn pie_label_text_controls(&self, label: &crate::model::PieLabel) -> Element<'_, Message> {
        let text_style = label.text_style.clone().unwrap_or_default();
        let [r, g, b] = text_style.color;
        let size = (text_style.size_hundredths as f64 / 100.).to_string();
        let color = format!("#{r:02X}{g:02X}{b:02X}");
        let fill = label.fill.filter(|rgba| rgba[3] != 0).map_or_else(
            || "なし".to_owned(),
            |[r, g, b, _]| format!("#{r:02X}{g:02X}{b:02X}"),
        );
        let outline = label
            .outline
            .as_ref()
            .map(|line| line.color.unwrap_or([0, 0, 0, 255]))
            .filter(|rgba| rgba[3] != 0)
            .map_or_else(
                || "なし".to_owned(),
                |[r, g, b, _]| format!("#{r:02X}{g:02X}{b:02X}"),
            );
        let text_field = |field: usize, value: &str, caption: &'static str, width| {
            row![
                text_input(
                    caption,
                    self.pie_label_text_input[field].as_deref().unwrap_or(value)
                )
                .on_input(move |value| Message::PieLabelTextDraft(field, value))
                .on_submit(Message::ApplyPieLabelText(field))
                .size(13)
                .padding([3, 5])
                .width(width),
                compact(IconKind::Save, caption, Message::ApplyPieLabelText(field)),
            ]
            .spacing(2)
            .align_y(iced::Alignment::Center)
        };
        let line = label.outline.as_ref().map(|line| &line.outline);
        let line_width = line.and_then(|line| line.width_emu).map_or_else(
            || "0.75".into(),
            |width| (f64::from(width) / 12_700.).to_string(),
        );
        let dash = line.and_then(|line| {
            if line.custom_dash.is_some() {
                return None;
            }
            let preset = line.preset_dash.as_deref().unwrap_or("solid");
            series::MARKER_DASHES
                .iter()
                .find_map(|&(label, code)| (code == preset).then_some(label))
        });
        group(
            "ラベルの書式",
            column![
                row![
                    text_field(0, &text_style.font, "フォント", 135),
                    text_field(1, &size, "サイズ", 48),
                    text_field(2, &color, "文字色", 80),
                ]
                .spacing(5)
                .align_y(iced::Alignment::Center),
                row![
                    text_field(3, &fill, "背景色", 80),
                    text_field(4, &outline, "枠線色", 80),
                    text_field(5, &line_width, "枠線幅", 52),
                    pick_list(
                        series::MARKER_DASHES
                            .iter()
                            .filter_map(|&(label, code)| (!code.is_empty()).then_some(label))
                            .collect::<Vec<_>>(),
                        dash,
                        |label| Message::ChartPieLabel(PieLabelChange::OutlineDash(
                            series::MARKER_DASHES
                                .iter()
                                .find(|&&(name, _)| name == label)
                                .unwrap()
                                .1
                        ))
                    )
                    .placeholder("枠線種")
                    .text_size(13)
                    .padding([3, 5]),
                ]
                .spacing(5)
                .align_y(iced::Alignment::Center),
            ]
            .spacing(2),
        )
    }

    fn pie_custom_label_controls(
        &self,
        labels: &crate::model::PieLabels,
        explosion: Option<&str>,
    ) -> Element<'_, Message> {
        let point = self
            .pie_label_point
            .trim()
            .parse::<u32>()
            .ok()
            .and_then(|point| point.checked_sub(1))
            .and_then(|point| labels.points.get(&point));
        let point_text = point
            .and_then(|label| {
                label
                    .custom_text_reference
                    .as_deref()
                    .or(label.custom_text.as_deref())
            })
            .unwrap_or_default();
        let current_position = point.map_or_else(String::new, |point| {
            format_pie_label_position(point.manual_position)
        });
        let text_controls = row![
            hint(
                text_input("点番号", &self.pie_label_point)
                    .on_input(Message::PieLabelPointDraft)
                    .size(13)
                    .padding([3, 5])
                    .width(52),
                "系列の先頭から数えたデータ点番号（1から）",
            ),
            text_input(
                "ラベルの文言",
                self.pie_label_custom_input.as_deref().unwrap_or(point_text)
            )
            .on_input(Message::PieLabelCustomDraft)
            .on_submit(Message::ApplyPieLabelCustom(false))
            .size(13)
            .padding([3, 5])
            .width(150),
            compact(IconKind::Save, "適用", Message::ApplyPieLabelCustom(false)),
            hint(
                compact(IconKind::Sheet, "セルリンク", Message::LinkPieLabelCell),
                "A1 または 'シート名'!A1 を入力してリンク",
            ),
            compact(
                IconKind::Undo,
                "自動に戻す",
                Message::ApplyPieLabelCustom(true)
            ),
        ]
        .spacing(3)
        .align_y(iced::Alignment::Center);
        column![
            text_controls,
            row![
                hint(
                    text_input(
                        "左%, 上%",
                        self.pie_label_position_input
                            .as_deref()
                            .unwrap_or(&current_position)
                    )
                    .on_input(Message::PieLabelPositionDraft)
                    .on_submit(Message::ApplyPieLabelPosition(false))
                    .size(13)
                    .padding([3, 5])
                    .width(150),
                    "25%, 55% はグラフの左端・上端基準。+5%, −10% は自動位置から移動。片方だけ指定する場合はもう片方を「自動」にします",
                ),
                compact(
                    IconKind::Save,
                    "位置適用",
                    Message::ApplyPieLabelPosition(false)
                ),
                compact(
                    IconKind::Undo,
                    "位置を戻す",
                    Message::ApplyPieLabelPosition(true)
                ),
                checkbox(!point.unwrap_or(&labels.default).hidden)
                    .label("このラベルを表示")
                    .size(15)
                    .text_size(13)
                    .on_toggle(Message::PieLabelPointVisible),
            ]
            .extend(explosion.map(|value| self.pie_explosion_control(true, value).into()))
            .spacing(5)
            .align_y(iced::Alignment::Center),
        ]
        .spacing(3)
        .into()
    }

    fn pie_leader_controls(&self, chart: &Chart) -> Element<'_, Message> {
        let style = self
            .pie_edit_ring
            .checked_sub(1)
            .and_then(|index| chart.pie.doughnut_rings.get(index))
            .map_or(&chart.pie.labels.leader_style, |ring| {
                &ring.labels.leader_style
            });
        let custom = style
            .outline
            .custom_dash
            .as_deref()
            .map(series::custom_marker_dash_text)
            .unwrap_or_default();
        let color = style.color.map_or_else(
            || "#696969".into(),
            |[r, g, b, a]| {
                if a == 0 {
                    "なし".into()
                } else {
                    format!("#{r:02X}{g:02X}{b:02X}")
                }
            },
        );
        let width = style
            .outline
            .width_emu
            .map_or(0.65, |value| f64::from(value) / 12700.)
            .to_string();
        let dash = if style.outline.custom_dash.is_some() {
            series::CUSTOM_MARKER_DASH
        } else {
            series::MARKER_DASHES
                .iter()
                .find(|(_, code)| *code == style.outline.preset_dash.as_deref().unwrap_or("solid"))
                .map_or(series::KEEP_MARKER_DASH, |(name, _)| *name)
        };
        group(
            "引き出し線の書式",
            column![
                row![
                    text_input(
                        "#RRGGBB",
                        self.pie_leader_input[0].as_deref().unwrap_or(&color)
                    )
                    .on_input(|value| Message::PieLeaderDraft(0, value))
                    .on_submit(Message::ApplyPieLeader(0))
                    .size(11)
                    .padding(3)
                    .width(74),
                    compact(IconKind::Fill, "色を適用", Message::ApplyPieLeader(0)),
                    text_input(
                        "幅 pt",
                        self.pie_leader_input[1].as_deref().unwrap_or(&width)
                    )
                    .on_input(|value| Message::PieLeaderDraft(1, value))
                    .on_submit(Message::ApplyPieLeader(1))
                    .size(11)
                    .padding(3)
                    .width(48),
                    compact(IconKind::Save, "幅を適用", Message::ApplyPieLeader(1)),
                ]
                .spacing(3),
                row![
                    pick_list(
                        series::MARKER_DASHES
                            .iter()
                            .filter(|(_, code)| !code.is_empty())
                            .map(|(name, _)| *name)
                            .collect::<Vec<_>>(),
                        Some(dash),
                        Message::PieLeaderDash,
                    )
                    .text_size(10)
                    .padding([2, 5])
                    .width(125),
                    text_input(
                        "線:間隔 %",
                        self.pie_leader_input[2].as_deref().unwrap_or(&custom)
                    )
                    .on_input(|value| Message::PieLeaderDraft(2, value))
                    .on_submit(Message::ApplyPieLeader(2))
                    .size(11)
                    .padding(3)
                    .width(120),
                    compact(IconKind::Save, "破線を適用", Message::ApplyPieLeader(2)),
                ]
                .spacing(3),
            ]
            .spacing(3),
        )
    }

    fn grouped_pie_explosion_controls(&self, chart: &Chart) -> Element<'_, Message> {
        let ring = self
            .pie_edit_ring
            .checked_sub(1)
            .and_then(|index| chart.pie.doughnut_rings.get(index));
        let value = ring
            .map_or(chart.pie.explosion, |ring| ring.explosion)
            .to_string();
        let points = ring.map_or(&chart.pie.point_explosions, |ring| &ring.point_explosions);
        let point = self
            .pie_label_point
            .trim()
            .parse::<u32>()
            .ok()
            .and_then(|point| point.checked_sub(1))
            .and_then(|point| points.get(&point))
            .map(|value| value.to_string())
            .unwrap_or_default();
        let mut controls = column![].spacing(3);
        if !chart.pie.doughnut_rings.is_empty() {
            controls = controls.push(
                pick_list(
                    (1..=chart.pie.doughnut_rings.len() + 1).collect::<Vec<_>>(),
                    Some(self.pie_edit_ring + 1),
                    |ring| Message::PieEditRing(ring - 1),
                )
                .text_size(10)
                .padding(3)
                .width(65),
            );
        }
        group(
            "扇形の切り離し",
            controls
                .push(self.pie_explosion_control(false, &value))
                .push(
                    row![
                        small_field(
                            "点番号",
                            &self.pie_label_point,
                            Message::PieLabelPointDraft,
                            45.
                        ),
                        self.pie_explosion_control(true, &point),
                    ]
                    .spacing(3),
                ),
        )
    }

    fn pie_geometry_group(&self, doughnut: bool) -> Element<'_, Message> {
        use crate::ui_abi::ChartSourceControl as C;
        let field = |control, value: &str, message: fn(String) -> Message| {
            let spec = ui_runtime::chart_source_spec(control);
            row![
                text(&spec.label).size(13),
                text_input("", value)
                    .on_input(message)
                    .size(spec.text_size)
                    .padding(spec.padding)
                    .width(spec.width),
            ]
            .spacing(5)
            .align_y(iced::Alignment::Center)
        };
        group(
            &ui_runtime::chart_source_spec(C::PieGeometry).label,
            column![field(
                C::FirstSliceAngle,
                &self.chart_pie_angle,
                Message::ChartPieAngle,
            )]
            .spacing(5)
            .extend(doughnut.then(|| field(C::HoleSize, &self.chart_hole, Message::ChartHole).into())),
        )
    }

    fn grouped_category_series_ranges(&self) -> Element<'_, Message> {
        let field = |index: usize, label| {
            text_input(label, self.scatter_series_ranges[index].as_str())
                .on_input(move |value| Message::ScatterSeriesRange(index, value))
                .on_submit(Message::ApplyScatterSeriesRanges)
                .size(11)
                .padding(3)
                .width(160)
        };
        group(
            "項目と値の参照範囲",
            row![
                column![field(0, "項目の範囲 / 名前"), field(1, "値の範囲 / 名前")].spacing(3),
                command_toggle(
                    IconKind::Save,
                    "範囲適用",
                    Some(Message::ApplyScatterSeriesRanges),
                    false
                ),
            ]
            .spacing(4),
        )
    }

    fn grouped_filled_series_style_controls(&self, bar: bool) -> Element<'_, Message> {
        let apply = Message::ApplyChartSeries;
        let field = |label, draft, edit: fn(String) -> Message, width| {
            text_input(label, draft)
                .on_input(edit)
                .on_submit(apply.clone())
                .size(11)
                .padding(3)
                .width(width)
        };
        group(
            "系列の塗りと輪郭線",
            column![
                row![
                    field(
                        "系列名",
                        &self.chart_series_name,
                        Message::ChartSeriesName,
                        110
                    ),
                    field(
                        "名前の参照セル",
                        &self.chart_series_name_cell,
                        Message::ChartSeriesNameCell,
                        110
                    ),
                    field(
                        "塗り色",
                        &self.chart_series_color,
                        Message::ChartSeriesColor,
                        80
                    ),
                    command_toggle(IconKind::Save, "適用", Some(apply.clone()), false),
                ]
                .spacing(3),
                row![
                    gradient_series_field(
                        0,
                        &self.chart_series_gradient_stops,
                        Message::ChartSeriesGradientStops,
                        Some(apply.clone())
                    ),
                    gradient_series_field(
                        1,
                        &self.chart_series_gradient_angle,
                        Message::ChartSeriesGradientAngle,
                        Some(apply.clone())
                    ),
                    gradient_series_field(
                        2,
                        &self.chart_series_gradient_center,
                        Message::ChartSeriesGradientCenter,
                        Some(apply.clone())
                    ),
                ]
                .spacing(3),
                row![
                    field(
                        "輪郭線色",
                        &self.chart_series_outline_color,
                        Message::ChartSeriesOutlineColor,
                        75
                    ),
                    field(
                        "線幅 pt",
                        &self.chart_line_width,
                        Message::ChartLineWidth,
                        52
                    ),
                    pick_list(
                        series::MARKER_DASHES
                            .iter()
                            .map(|&(label, _)| label)
                            .collect::<Vec<_>>(),
                        Some(self.chart_line_dash),
                        Message::ChartLineDash
                    )
                    .text_size(11)
                    .padding(3)
                    .width(100),
                ]
                .spacing(3)
                .extend(
                    (self.chart_line_dash == series::CUSTOM_MARKER_DASH).then(|| {
                        field(
                            "400:300,100:200",
                            &self.chart_line_custom_dash,
                            Message::ChartLineCustomDash,
                            110,
                        )
                        .into()
                    })
                )
                .extend(bar.then(|| {
                    field(
                        "負の値の色",
                        &self.chart_series_negative_fill,
                        Message::ChartSeriesNegativeFill,
                        75,
                    )
                    .into()
                })),
            ]
            .spacing(3),
        )
    }

    fn grouped_line_series_style_controls(&self) -> Element<'_, Message> {
        let editable = !self.doc().read_only;
        let apply = editable.then_some(Message::ApplyChartSeries);
        let field = |label, draft, edit: fn(String) -> Message, width| {
            text_input(label, draft)
                .on_input_maybe(editable.then_some(edit))
                .on_submit_maybe(apply.clone())
                .size(11)
                .padding(3)
                .width(width)
        };
        group(
            "系列名・線・マーカー",
            column![
                row![
                    field(
                        "系列名",
                        &self.chart_series_name,
                        Message::ChartSeriesName,
                        130
                    ),
                    field(
                        "名前の参照セル",
                        &self.chart_series_name_cell,
                        Message::ChartSeriesNameCell,
                        130
                    ),
                    checkbox(self.chart_series_smooth)
                        .label("滑らかな線")
                        .size(13)
                        .text_size(10)
                        .on_toggle_maybe(editable.then_some(Message::ChartSeriesSmooth)),
                    command_toggle(IconKind::Save, "適用", apply.clone(), false),
                ]
                .spacing(3),
                row![
                    field(
                        "線色",
                        &self.chart_series_color,
                        Message::ChartSeriesColor,
                        80
                    ),
                    field(
                        "線幅 pt",
                        &self.chart_line_width,
                        Message::ChartLineWidth,
                        55
                    ),
                    pick_list(
                        series::MARKER_DASHES
                            .iter()
                            .map(|&(label, _)| label)
                            .collect::<Vec<_>>(),
                        Some(self.chart_line_dash),
                        Message::ChartLineDash
                    )
                    .text_size(11)
                    .padding(3)
                    .width(100),
                ]
                .spacing(3)
                .extend(
                    (self.chart_line_dash == series::CUSTOM_MARKER_DASH).then(|| {
                        field(
                            "400:300,100:200",
                            &self.chart_line_custom_dash,
                            Message::ChartLineCustomDash,
                            110,
                        )
                        .into()
                    })
                ),
                row![
                    pick_list(
                        series::MARKER_SHAPES
                            .iter()
                            .map(|&(label, _)| label)
                            .collect::<Vec<_>>(),
                        Some(self.chart_marker_choice),
                        Message::ChartMarkerChoice
                    )
                    .text_size(11)
                    .padding(3)
                    .width(90),
                    field(
                        "大きさ",
                        &self.chart_marker_size,
                        Message::ChartMarkerSize,
                        50
                    ),
                    field(
                        "塗り色",
                        &self.chart_marker_fill,
                        Message::ChartMarkerFill,
                        75
                    ),
                    field(
                        "枠線色",
                        &self.chart_marker_stroke,
                        Message::ChartMarkerStroke,
                        75
                    ),
                ]
                .spacing(3),
            ]
            .spacing(3),
        )
    }

    fn shape_run_controls(&self) -> Option<Element<'_, Message>> {
        use IconKind::{Bold, Fill, Italic, Save, Strike, Underline};

        let style = self.selected_group_text_style()?;
        let editable = !self.doc().read_only;
        let size = style.size.to_string();
        let [r, g, b] = style.color;
        let color = format!("#{r:02X}{g:02X}{b:02X}");
        Some(group(
            "文字書式",
            row![
                command_toggle(
                    Bold,
                    "太字",
                    editable.then_some(Message::ToggleGroupTextStyle(false)),
                    style.bold
                ),
                command_toggle(
                    Italic,
                    "斜体",
                    editable.then_some(Message::ToggleGroupTextStyle(true)),
                    style.italic
                ),
                pick_list(
                    ["下線なし", "一重下線", "二重下線", "単語に下線"],
                    Some(match style.underline.as_str() {
                        "single" => "一重下線",
                        "double" => "二重下線",
                        "words" => "単語に下線",
                        _ => "下線なし",
                    }),
                    |label| Message::GroupTextUnderline(match label {
                        "一重下線" => "single",
                        "二重下線" => "double",
                        "単語に下線" => "words",
                        _ => "none",
                    }),
                )
                .text_size(11)
                .padding(3)
                .width(86),
                command_toggle(
                    Strike,
                    "取消線",
                    editable.then_some(Message::ToggleGroupStrike),
                    style.strike
                ),
                text_input(
                    "フォント",
                    self.group_text_font.as_deref().unwrap_or(&style.font)
                )
                .on_input(|value| Message::GroupTextPaintDraft(true, value))
                .on_submit(Message::ApplyGroupTextPaint(true))
                .size(11)
                .padding(3)
                .width(103),
                command_toggle(
                    Save,
                    "字体適用",
                    editable.then_some(Message::ApplyGroupTextPaint(true)),
                    false
                ),
                text_input("文字色", self.group_text_color.as_deref().unwrap_or(&color))
                    .on_input(|value| Message::GroupTextPaintDraft(false, value))
                    .on_submit(Message::ApplyGroupTextPaint(false))
                    .size(11)
                    .padding(3)
                    .width(67),
                command_toggle(
                    Fill,
                    "文字色適用",
                    editable.then_some(Message::ApplyGroupTextPaint(false)),
                    false
                ),
                text_input("pt", self.group_text_size.as_deref().unwrap_or(&size))
                    .on_input(Message::GroupTextSizeDraft)
                    .on_submit(Message::ApplyGroupTextSize)
                    .size(11)
                    .padding(3)
                    .width(43),
                command_toggle(
                    Save,
                    "サイズ適用",
                    editable.then_some(Message::ApplyGroupTextSize),
                    false
                ),
                row![].extend(self.selected_group_text_run().map(|run| {
                    let value = self
                        .group_text_spacing
                        .clone()
                        .unwrap_or_else(|| run.spacing.to_string());
                    let highlight = self.group_text_highlight.clone().unwrap_or_else(|| {
                        run.highlight
                            .map(|[r, g, b, _]| format!("#{r:02X}{g:02X}{b:02X}"))
                            .unwrap_or_else(|| "なし".into())
                    });
                    let underline = self.group_underline_color.clone().unwrap_or_else(|| {
                        run.underline_color
                            .map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}"))
                            .unwrap_or_else(|| "文字色".into())
                    });
                    row![
                        text_input("字間 pt", &value)
                            .on_input_maybe(editable.then_some(Message::GroupTextSpacingDraft))
                            .on_submit_maybe(editable.then_some(Message::ApplyGroupTextSpacing))
                            .size(11)
                            .padding(3)
                            .width(58),
                        command_toggle(
                            Save,
                            "字間適用",
                            editable.then_some(Message::ApplyGroupTextSpacing),
                            false,
                        ),
                        pick_list(
                            ["通常", "上付き", "下付き"],
                            self.selected_group_text_run().map(|run| {
                                if run.baseline_ratio > 0. {
                                    "上付き"
                                } else if run.baseline_ratio < 0. {
                                    "下付き"
                                } else {
                                    "通常"
                                }
                            }),
                            |position| Message::GroupTextBaseline(match position {
                                "上付き" => 30_000,
                                "下付き" => -25_000,
                                _ => 0,
                            }),
                        )
                        .text_size(11)
                        .padding(3)
                        .width(65),
                        text_input("蛍光ペン", &highlight)
                            .on_input_maybe(editable.then_some(Message::GroupTextHighlightDraft))
                            .on_submit_maybe(editable.then_some(Message::ApplyGroupTextHighlight))
                            .size(11)
                            .padding(3)
                            .width(70),
                        command_toggle(
                            Fill,
                            "蛍光ペン適用",
                            editable.then_some(Message::ApplyGroupTextHighlight),
                            false,
                        ),
                        text_input("下線色", &underline)
                            .on_input_maybe(editable.then_some(Message::GroupUnderlineColorDraft))
                            .on_submit_maybe(editable.then_some(Message::ApplyGroupUnderlineColor))
                            .size(11)
                            .padding(3)
                            .width(70),
                        command_toggle(
                            Underline,
                            "下線色適用",
                            editable.then_some(Message::ApplyGroupUnderlineColor),
                            false,
                        ),
                    ]
                    .spacing(3)
                    .into()
                })),
            ]
            .spacing(3)
            .align_y(iced::Alignment::Center),
        ))
    }

    fn shape_paragraph_controls(
        &self,
        paragraph: &Paragraph,
        supports_kinsoku: bool,
    ) -> Vec<Element<'_, Message>> {
        use IconKind::{AlignJustify, AlignLeft, Save};
        let mut controls = Vec::new();
        let spacing =
            self.group_line_spacing
                .clone()
                .unwrap_or_else(|| match paragraph.format.line {
                    Some(ParagraphLineSpacing::Multiple(value)) => value.to_string(),
                    Some(
                        ParagraphLineSpacing::Exact(value) | ParagraphLineSpacing::AtLeast(value),
                    ) => format!("{value}pt"),
                    None => String::new(),
                });
        let editable = !self.doc().read_only;
        if supports_kinsoku {
            let enabled = paragraph.format.kinsoku != Some(false);
            controls.push(group(
                "禁則処理",
                row![
                    command_toggle(
                        AlignLeft,
                        "有効",
                        editable.then_some(Message::ShapeParagraphKinsoku(true)),
                        enabled
                    ),
                    command_toggle(
                        AlignJustify,
                        "無効",
                        editable.then_some(Message::ShapeParagraphKinsoku(false)),
                        !enabled
                    ),
                ]
                .spacing(2),
            ));
        }
        controls.push(group(
            "段落の行間",
            row![
                text_input("1.5 / 20pt", &spacing)
                    .on_input_maybe(editable.then_some(Message::GroupLineSpacingDraft))
                    .on_submit_maybe(editable.then_some(Message::ApplyGroupLineSpacing))
                    .size(11)
                    .padding(3)
                    .width(78),
                command_toggle(
                    Save,
                    "適用",
                    editable.then_some(Message::ApplyGroupLineSpacing),
                    false
                ),
            ]
            .spacing(3),
        ));
        let mut fields = row![].spacing(3).align_y(iced::Alignment::Center);
        for (side, label) in ["前", "後"].into_iter().enumerate() {
            let value =
                self.group_paragraph_spacing[side]
                    .clone()
                    .unwrap_or_else(|| match paragraph.format.drawing_spacing[side] {
                        Some(DrawingTextMeasure::Points(points)) => format!("{points}pt"),
                        Some(DrawingTextMeasure::Ratio(ratio)) => format!("{}%", ratio * 100.),
                        None => String::new(),
                    });
            fields =
                fields.push(text(label).size(10)).push(
                    text_input("pt / %", &value)
                        .on_input_maybe(editable.then_some(move |value| {
                            Message::GroupParagraphSpacingDraft(side, value)
                        }))
                        .on_submit_maybe(editable.then_some(Message::ApplyGroupParagraphSpacing))
                        .size(11)
                        .padding(3)
                        .width(56),
                );
        }
        controls.push(group(
            "段落の間隔",
            fields.push(command_toggle(
                Save,
                "適用",
                editable.then_some(Message::ApplyGroupParagraphSpacing),
                false,
            )),
        ));
        let indent = paragraph.format.indent;
        let mut fields = row![].spacing(3).align_y(iced::Alignment::Center);
        for (field, (label, current)) in ["左", "右", "先頭行"]
            .into_iter()
            .zip([indent.left, indent.right, indent.first_line])
            .enumerate()
        {
            let value = self.group_paragraph_indents[field]
                .clone()
                .unwrap_or_else(|| current.to_string());
            fields =
                fields.push(text(label).size(10)).push(
                    text_input("pt", &value)
                        .on_input_maybe(editable.then_some(move |value| {
                            Message::GroupParagraphIndentDraft(field, value)
                        }))
                        .on_submit_maybe(editable.then_some(Message::ApplyGroupParagraphIndents))
                        .size(11)
                        .padding(3)
                        .width(44),
                );
        }
        controls.push(group(
            "段落のインデント",
            fields.push(command_toggle(
                Save,
                "適用",
                editable.then_some(Message::ApplyGroupParagraphIndents),
                false,
            )),
        ));
        let tabs = self.shape_tabs.clone().unwrap_or_else(|| {
            paragraph
                .format
                .tabs
                .iter()
                .map(|tab| {
                    let alignment = match tab.alignment {
                        TabAlignment::Start => "左",
                        TabAlignment::Center => "中央",
                        TabAlignment::End => "右",
                        TabAlignment::Decimal => "小数点",
                        TabAlignment::Bar => "左",
                    };
                    format!("{}:{alignment}", tab.position)
                })
                .collect::<Vec<_>>()
                .join(",")
        });
        controls.push(group(
            "タブ位置 pt",
            row![
                text_input("12:左,36:中央", &tabs)
                    .on_input_maybe(editable.then_some(Message::ShapeTabsDraft))
                    .on_submit_maybe(editable.then_some(Message::ApplyShapeTabs))
                    .size(11)
                    .padding(3)
                    .width(114),
                command_toggle(
                    Save,
                    "適用",
                    editable.then_some(Message::ApplyShapeTabs),
                    false
                ),
            ]
            .spacing(3),
        ));
        let interval = self.shape_tab_interval.clone().unwrap_or_else(|| {
            paragraph
                .format
                .drawing_tab_interval
                .map(|value| value.to_string())
                .unwrap_or_default()
        });
        controls.push(group(
            "既定タブ間隔 pt",
            row![
                text_input("36", &interval)
                    .on_input_maybe(editable.then_some(Message::ShapeTabIntervalDraft))
                    .on_submit_maybe(editable.then_some(Message::ApplyShapeTabInterval))
                    .size(11)
                    .padding(3)
                    .width(54),
                command_toggle(
                    Save,
                    "適用",
                    editable.then_some(Message::ApplyShapeTabInterval),
                    false
                ),
            ]
            .spacing(3),
        ));
        let list = match &paragraph.format.drawing_bullet {
            Some(DrawingBullet::Marker {
                numbering: Some(_), ..
            }) => Some("番号付き"),
            Some(DrawingBullet::Marker { .. }) => Some("箇条書き"),
            Some(DrawingBullet::Image { .. }) => None,
            _ => Some("リストなし"),
        };
        controls.push(group(
            "リスト",
            pick_list(
                ["リストなし", "箇条書き", "番号付き"],
                list,
                Message::GroupParagraphBullet,
            )
            .placeholder("画像の箇条書き")
            .text_size(11)
            .padding(3)
            .width(108),
        ));
        if editable {
            controls.push(group(
                "リストの階層",
                pick_list(
                    (1_u8..=9).collect::<Vec<_>>(),
                    Some(paragraph.format.drawing_list_level + 1),
                    |level| Message::ShapeListLevel(level - 1),
                )
                .text_size(11)
                .padding(3)
                .width(54),
            ));
        }
        if editable
            && let Some(DrawingBullet::Image { size, .. }) = &paragraph.format.drawing_bullet
        {
            let sizes = [
                ("25%", 25),
                ("50%", 50),
                ("75%", 75),
                ("100%", 100),
                ("125%", 125),
                ("150%", 150),
                ("200%", 200),
                ("300%", 300),
                ("400%", 400),
            ];
            let selected = sizes.iter().find_map(|&(label, percent)| {
                (*size == Some(DrawingTextMeasure::Ratio(f32::from(percent) / 100.)))
                    .then_some(label)
            });
            let current = match size {
                Some(DrawingTextMeasure::Points(points)) => format!("{points} pt"),
                Some(DrawingTextMeasure::Ratio(ratio)) => format!("{:.3}%", ratio * 100.),
                None => String::new(),
            };
            controls.push(group(
                "画像のサイズ",
                row![
                    pick_list(sizes.map(|(label, _)| label), selected, move |label| {
                        Message::ShapePictureBulletSize(
                            sizes.iter().find(|&&(name, _)| name == label).unwrap().1,
                        )
                    })
                    .placeholder("倍率")
                    .text_size(11)
                    .padding(3)
                    .width(70),
                    text_input(
                        "pt / %",
                        self.shape_picture_bullet_size
                            .as_deref()
                            .unwrap_or(&current)
                    )
                    .on_input(Message::ShapePictureBulletSizeDraft)
                    .on_submit(Message::ApplyShapePictureBulletSize)
                    .size(11)
                    .padding(3)
                    .width(84),
                    command_toggle(
                        Save,
                        "適用",
                        Some(Message::ApplyShapePictureBulletSize),
                        false
                    ),
                ]
                .spacing(3),
            ));
        }
        if let Some(DrawingBullet::Marker {
            numbering: Some(numbering),
            ..
        }) = &paragraph.format.drawing_bullet
        {
            let schemes = [
                ("1.", "arabicPeriod"),
                ("1)", "arabicParenR"),
                ("(1)", "arabicParenBoth"),
                ("A.", "alphaUcPeriod"),
                ("a.", "alphaLcPeriod"),
                ("I.", "romanUcPeriod"),
                ("i.", "romanLcPeriod"),
                ("一、二、三", "ea1JpnKorPlain"),
                ("１、２、３", "arabicDbPlain"),
                ("①、②、③", "circleNumDbPlain"),
                ("๑. ๒. ๓.", "thaiNumPeriod"),
                ("१. २. ३.", "hindiNumPeriod"),
            ];
            let selected = schemes
                .iter()
                .find_map(|&(label, scheme)| (scheme == numbering.scheme).then_some(label));
            controls.push(group(
                "番号の書式",
                pick_list(schemes.map(|(label, _)| label), selected, move |label| {
                    Message::ShapeNumberScheme(
                        schemes.iter().find(|&&(name, _)| name == label).unwrap().1,
                    )
                })
                .placeholder("既存の書式")
                .text_size(11)
                .padding(3)
                .width(100),
            ));
            let start = self.shape_number_start.clone().unwrap_or_else(|| {
                numbering
                    .start
                    .map(|value| value.to_string())
                    .unwrap_or_default()
            });
            controls.push(group(
                "開始番号",
                row![
                    text_input("連番", &start)
                        .on_input_maybe(editable.then_some(Message::ShapeNumberStartDraft))
                        .on_submit_maybe(editable.then_some(Message::ApplyShapeNumberStart))
                        .size(11)
                        .padding(3)
                        .width(54),
                    command_toggle(
                        Save,
                        "適用",
                        editable.then_some(Message::ApplyShapeNumberStart),
                        false
                    ),
                ]
                .spacing(3),
            ));
        }
        controls
    }

    fn shape_text_rotation_controls(&self, shape: &Shape) -> Element<'_, Message> {
        let editable = !self.doc().read_only && !shape.text.is_empty();
        column![
            pick_list(
                [
                    ShapeTextDirection::Horizontal,
                    ShapeTextDirection::Vertical,
                    ShapeTextDirection::Stacked,
                    ShapeTextDirection::StackedRightToLeft,
                    ShapeTextDirection::Clockwise,
                    ShapeTextDirection::Counterclockwise,
                ],
                Some(ShapeTextDirection::of(shape)),
                Message::ShapeTextDirection,
            )
            .text_size(11)
            .padding(3)
            .width(90),
            row![
                text_input("文字角度°", &self.shape_text_rotation)
                    .on_input_maybe(editable.then_some(Message::ShapeTextRotationDraft))
                    .on_submit_maybe(editable.then_some(Message::ApplyShapeTextRotation))
                    .size(11)
                    .padding(3)
                    .width(80),
                command_toggle(
                    IconKind::Save,
                    "適用",
                    editable.then_some(Message::ApplyShapeTextRotation),
                    false
                ),
            ]
            .spacing(3),
            checkbox(shape.text_upright)
                .label("図形の回転に追従しない")
                .size(13)
                .text_size(10)
                .on_toggle_maybe(editable.then_some(|_| Message::ToggleShapeTextUpright)),
        ]
        .spacing(3)
        .into()
    }

    fn chart_trendline_controls(&self, chart: &Chart) -> Option<Element<'_, Message>> {
        use crate::ui_abi::{
            TRENDLINE_CUSTOM_DASH, TRENDLINE_EDITABLE, TRENDLINE_HAS_LABEL, TRENDLINE_SELECTED,
            TrendlineControl as Control,
        };
        use series::TrendlineField as Field;
        let draft = &self.chart_trendline;
        let kind = series::TRENDLINE_TYPES
            .iter()
            .position(|kind| *kind == draft.kind)?;
        let state = (u32::from(!self.doc().read_only && series::chart_supports_trendlines(chart))
            * TRENDLINE_EDITABLE)
            | (u32::from(draft.index.is_some()) * TRENDLINE_SELECTED)
            | (u32::from(draft.dash == series::CUSTOM_MARKER_DASH) * TRENDLINE_CUSTOM_DASH)
            | (u32::from(draft.show_equation || draft.show_r_squared) * TRENDLINE_HAS_LABEL);
        let visible = ui_runtime::chart_trendline_controls(kind as u32, state);
        let has = |item: Control| visible & item.bit() != 0;
        if !has(Control::Group) {
            return None;
        }
        let meta = self.current_chart_series()?;
        let choices = series::trendline_choices(&meta.trendlines);
        let selected = choices
            .iter()
            .find(|choice| choice.index == draft.index)
            .cloned();
        let spec = ui_runtime::chart_trendline_spec;
        let field = |item, value: &str, id| {
            let control = spec(item);
            hint(
                text_input(&control.label, value)
                    .on_input(move |value| Message::ChartTrendlineDraft(id, value))
                    .on_submit(Message::ApplyChartTrendline)
                    .size(control.text_size)
                    .padding(control.padding)
                    .width(control.width),
                &control.hint,
            )
        };
        let count = [Control::Order, Control::Period]
            .into_iter()
            .find(|&item| has(item));
        let curve = spec(Control::Curve);
        let kind = spec(Control::Kind);
        let dash = spec(Control::Dash);
        Some(group(
            &spec(Control::Group).label,
            row![
                column![
                    row![
                        pick_list(choices, selected, Message::ChartTrendlineSelect)
                            .width(curve.width)
                            .text_size(curve.text_size)
                            .padding(curve.padding),
                        command_toggle(
                            IconKind::Save,
                            &spec(Control::Apply).label,
                            has(Control::Apply).then_some(Message::ApplyChartTrendline),
                            false
                        ),
                        command_toggle(
                            IconKind::Remove,
                            &spec(Control::Remove).label,
                            has(Control::Remove).then_some(Message::RemoveChartTrendline),
                            false
                        ),
                    ]
                    .spacing(3),
                    row![
                        pick_list(
                            series::TRENDLINE_TYPES,
                            Some(draft.kind),
                            Message::ChartTrendlineType
                        )
                        .text_size(kind.text_size)
                        .padding(kind.padding),
                        field(Control::Name, &draft.name, Field::Name),
                    ]
                    .spacing(3)
                    .extend(count.map(|item| field(
                        item,
                        &draft.count,
                        Field::Count
                    ))),
                    row![]
                        .spacing(3)
                        .extend(has(Control::Forward).then(|| field(
                            Control::Forward,
                            &draft.forward,
                            Field::Forward
                        )))
                        .extend(has(Control::Backward).then(|| field(
                            Control::Backward,
                            &draft.backward,
                            Field::Backward
                        )))
                        .extend(has(Control::Intercept).then(|| field(
                            Control::Intercept,
                            &draft.intercept,
                            Field::Intercept
                        ))),
                ]
                .spacing(3),
                column![
                    row![
                        field(Control::Color, &draft.color, Field::Color),
                        field(Control::Width, &draft.width, Field::Width),
                    ]
                    .spacing(3),
                    row![
                        pick_list(
                            series::MARKER_DASHES
                                .iter()
                                .map(|&(label, _)| label)
                                .collect::<Vec<_>>(),
                            Some(draft.dash),
                            Message::ChartTrendlineDash,
                        )
                        .text_size(dash.text_size)
                        .padding(dash.padding)
                    ]
                    .spacing(3)
                    .extend(has(Control::CustomDash).then(|| {
                        field(Control::CustomDash, &draft.custom_dash, Field::CustomDash)
                    })),
                    row![]
                        .spacing(4)
                        .extend(has(Control::Equation).then(|| {
                            checkbox(draft.show_equation)
                                .label(&spec(Control::Equation).label)
                                .size(13)
                                .text_size(10)
                                .on_toggle(Message::ChartTrendlineShowEquation)
                                .into()
                        }))
                        .extend(has(Control::RSquared).then(|| {
                            checkbox(draft.show_r_squared)
                                .label(&spec(Control::RSquared).label)
                                .size(13)
                                .text_size(10)
                                .on_toggle(Message::ChartTrendlineShowRSquared)
                                .into()
                        }))
                        .extend(has(Control::LabelLayout).then(|| {
                            field(
                                Control::LabelLayout,
                                &draft.label_layout,
                                Field::LabelLayout,
                            )
                        }))
                        .extend(has(Control::LabelNumberFormat).then(|| {
                            field(
                                Control::LabelNumberFormat,
                                &draft.label_number_format,
                                Field::LabelNumberFormat,
                            )
                        })),
                ]
                .spacing(3)
            ]
            .spacing(8),
        ))
    }

    fn chart_error_bar_controls(&self, chart: &Chart) -> Option<Element<'_, Message>> {
        let scatter = matches!(chart.kind.as_str(), "散布図" | "バブル");
        if !(scatter
            || (matches!(chart.kind.as_str(), "折れ線" | "棒" | "横棒" | "面")
                && chart.grouping == BarGrouping::Clustered))
            || self.doc().read_only
            || self.current_chart_series().is_none()
        {
            return None;
        }
        let draft = &self.chart_error_bars[usize::from(scatter && self.chart_error_x)];
        let custom = draft.mode == series::ERROR_MODES[3];
        let field = |side: usize, label: &str| {
            text_input(label, &draft.amounts[side])
                .on_input(move |text| Message::ChartErrorAmount(side, text))
                .on_submit(Message::ApplyChartSeries)
                .size(11)
                .padding(3)
                .width(if custom { 125 } else { 70 })
        };
        Some(group(
            "誤差範囲",
            column![
                row![
                    pick_list(
                        series::ERROR_MODES,
                        Some(draft.mode),
                        Message::ChartErrorMode
                    )
                    .text_size(11)
                    .padding(3),
                    command_toggle(
                        IconKind::Save,
                        "適用",
                        Some(Message::ApplyChartSeries),
                        false
                    ),
                ]
                .spacing(3)
                .extend(scatter.then(|| {
                    pick_list(
                        ["Y 軸", "X 軸"],
                        Some(if self.chart_error_x { "X 軸" } else { "Y 軸" }),
                        |axis| Message::ChartErrorAxis(axis == "X 軸"),
                    )
                    .text_size(11)
                    .padding(3)
                    .into()
                })),
                row![].extend((draft.mode != series::ERROR_MODES[0]).then(|| {
                    row![
                        pick_list(
                            series::ERROR_DIRECTIONS,
                            Some(draft.direction),
                            Message::ChartErrorDirection
                        )
                        .text_size(11)
                        .padding(3),
                        checkbox(draft.caps)
                            .label("先端線")
                            .size(13)
                            .text_size(10)
                            .on_toggle(Message::ChartErrorCaps),
                    ]
                    .spacing(3)
                    .into()
                })),
                row![]
                    .extend(
                        match draft.mode {
                            "固定値" => Some("固定値"),
                            "割合" => Some("%"),
                            "ユーザー設定" => Some("正側 A1:A5 / {1,2}"),
                            "標準偏差" => Some("倍率"),
                            _ => None,
                        }
                        .map(|label| field(0, label).into())
                    )
                    .extend(custom.then(|| field(1, "負側 A1:A5 / {1,2}").into()))
                    .spacing(3),
            ]
            .spacing(3),
        ))
    }

    fn scatter_axis_line_controls(&self, axis: usize, label: &'static str) -> Element<'_, Message> {
        use IconKind::Save;
        group(
            label,
            column![
                row![
                    small_field(
                        "色",
                        &self.scatter_axis_line[axis][0],
                        move |value| Message::ScatterAxisLineDraft(axis, 0, value),
                        82.
                    ),
                    small_field(
                        "幅 pt",
                        &self.scatter_axis_line[axis][1],
                        move |value| Message::ScatterAxisLineDraft(axis, 1, value),
                        52.
                    ),
                ]
                .spacing(4),
                row![
                    pick_list(
                        series::MARKER_DASHES
                            .iter()
                            .map(|&(label, _)| label)
                            .collect::<Vec<_>>(),
                        Some(self.scatter_axis_line_dash[axis]),
                        move |dash| Message::ScatterAxisLineDash(axis, dash),
                    )
                    .text_size(10)
                    .padding(2)
                    .width(95),
                    small_field(
                        "破線",
                        &self.scatter_axis_line[axis][2],
                        move |value| Message::ScatterAxisLineDraft(axis, 2, value),
                        72.
                    ),
                    compact(Save, "適用", Message::ApplyScatterAxisLine(axis)),
                ]
                .spacing(4)
                .align_y(iced::Alignment::Center),
            ]
            .spacing(3),
        )
    }

    fn scatter_x_axis_controls(&self) -> Element<'_, Message> {
        use IconKind::{Borders, Copy, Save, SheetHeadings};
        let apply = (!self.doc().read_only).then_some(Message::ApplyScatterXAxis);
        let tick_mark = |index: usize, label| {
            let mark = self.scatter_x_tick_marks[index].unwrap_or_default();
            let control: Element<'_, Message> = if self.doc().read_only {
                text(mark.to_string()).size(11).into()
            } else {
                pick_list(
                    [
                        AxisTickMark::None,
                        AxisTickMark::Inside,
                        AxisTickMark::Outside,
                        AxisTickMark::Cross,
                    ],
                    Some(mark),
                    move |mark| Message::ScatterXTickMarkDraft(index, mark),
                )
                .text_size(11)
                .padding([1, 4])
                .width(70)
                .style(toolbar_picker)
                .into()
            };
            row![text(label).size(10).width(44), control]
                .spacing(2)
                .align_y(iced::Alignment::Center)
        };
        group(
            "X軸（空欄で自動）",
            row![
                column![
                    small_field(
                        "最小",
                        &self.scatter_x_axis[0],
                        |value| Message::ScatterXAxisDraft(0, value),
                        72.
                    ),
                    small_field(
                        "最大",
                        &self.scatter_x_axis[1],
                        |value| Message::ScatterXAxisDraft(1, value),
                        72.
                    ),
                ]
                .spacing(4),
                column![
                    small_field(
                        "対数の底",
                        &self.scatter_x_axis[2],
                        |value| Message::ScatterXAxisDraft(2, value),
                        54.
                    ),
                    hint(
                        small_field(
                            "主単位",
                            &self.scatter_x_axis[3],
                            |value| Message::ScatterXAxisDraft(3, value),
                            54.
                        ),
                        "主目盛の間隔。対数軸では指数の差。空欄で自動。"
                    ),
                ]
                .spacing(4),
                column![
                    hint(
                        small_field(
                            "表示形式",
                            &self.scatter_x_axis[4],
                            |value| Message::ScatterXAxisDraft(4, value),
                            84.
                        ),
                        "連動を解除したときに使う表示形式。空欄で General。"
                    ),
                    hint(
                        small_field(
                            "補助単位",
                            &self.scatter_x_axis[5],
                            |value| Message::ScatterXAxisDraft(5, value),
                            84.
                        ),
                        "補助目盛の間隔。対数軸では指数の差。空欄で自動。"
                    ),
                ]
                .spacing(4),
                column![
                    compact_toggle(
                        Borders,
                        "主グリッド線",
                        apply.as_ref().map(|_| Message::ScatterXGridlineDraft(
                            0,
                            !self.scatter_x_gridlines[0]
                        )),
                        self.scatter_x_gridlines[0]
                    ),
                    compact_toggle(
                        Borders,
                        "補助グリッド線",
                        apply.as_ref().map(|_| Message::ScatterXGridlineDraft(
                            1,
                            !self.scatter_x_gridlines[1]
                        )),
                        self.scatter_x_gridlines[1]
                    ),
                ]
                .spacing(2),
                column![tick_mark(0, "主目盛線"), tick_mark(1, "補助目盛線")].spacing(4),
                column![
                    compact_toggle(
                        SheetHeadings,
                        "X軸ラベル",
                        apply.as_ref().map(|_| {
                            Message::ScatterXLabelVisibleDraft(!self.scatter_x_labels.0)
                        }),
                        self.scatter_x_labels.0
                    ),
                    if self.doc().read_only {
                        Element::from(text(self.scatter_x_labels.1.to_string()).size(11))
                    } else {
                        Element::from(
                            pick_list(
                                [
                                    AxisLabelPosition::NextTo,
                                    AxisLabelPosition::Low,
                                    AxisLabelPosition::High,
                                ],
                                Some(self.scatter_x_labels.1),
                                Message::ScatterXLabelPositionDraft,
                            )
                            .text_size(11)
                            .padding([1, 4])
                            .width(90)
                            .style(toolbar_picker),
                        )
                    },
                ]
                .spacing(2),
                hint(
                    small_field(
                        "X軸上の交差位置",
                        &self.scatter_x_crossing,
                        Message::ScatterXCrossingDraft,
                        74.
                    ),
                    "自動・最小・最大・数値を指定します。"
                ),
                compact_toggle(
                    Copy,
                    "セル書式と連動",
                    apply
                        .as_ref()
                        .map(|_| Message::ScatterXFormatLinkedDraft(!self.scatter_x_format_linked)),
                    self.scatter_x_format_linked
                ),
                compact_toggle(Save, "X軸を適用", apply, false),
            ]
            .spacing(4)
            .align_y(iced::Alignment::Center),
        )
    }

    fn chart_axis_format_controls(&self, chart: &Chart) -> [Element<'_, Message>; 2] {
        let scatter = matches!(chart.kind.as_str(), "散布図" | "バブル");
        let editable = !self.doc().read_only;
        let crossing = editable.then_some(Message::ApplyChartCrossing);
        let format = editable.then_some(Message::ApplyChartAxisFormat);
        [
            group(
                if scatter {
                    "Y軸上の交差位置"
                } else {
                    "項目軸の交差位置"
                },
                column![
                    text_input("自動 / 最小 / 最大 / 数値", &self.chart_crossing)
                        .on_input_maybe(editable.then_some(Message::ChartCrossingDraft))
                        .on_submit_maybe(crossing.clone())
                        .size(11)
                        .padding(3)
                        .width(100),
                    compact_toggle(IconKind::Save, "適用", crossing, false),
                ]
                .spacing(3),
            ),
            group(
                if scatter {
                    "Y軸の表示形式"
                } else {
                    "数値軸の表示形式"
                },
                column![
                    text_input("General", &self.chart_axis_format)
                        .on_input_maybe(editable.then_some(Message::ChartAxisFormatDraft))
                        .on_submit_maybe(format.clone())
                        .size(11)
                        .padding(3)
                        .width(122),
                    row![
                        checkbox(self.chart_axis_format_linked)
                            .label("セル書式と連動")
                            .size(13)
                            .text_size(10)
                            .on_toggle_maybe(
                                editable.then_some(Message::ChartAxisFormatLinkedDraft)
                            ),
                        compact_toggle(IconKind::Save, "適用", format, false),
                    ]
                    .spacing(3),
                ]
                .spacing(3),
            ),
        ]
    }

    fn chart_scale_controls(&self, chart: &Chart, secondary: bool) -> Element<'_, Message> {
        let editable = !self.doc().read_only;
        let apply = editable.then_some(if secondary {
            Message::ApplySecondaryChartScale
        } else {
            Message::ApplyChartScale
        });
        let inputs = if secondary {
            self.secondary_chart_scale.each_ref().map(String::as_str)
        } else {
            [
                self.chart_minimum.as_str(),
                self.chart_maximum.as_str(),
                self.chart_log_base.as_str(),
                "",
                "",
            ]
        };
        let field = |label, index: usize| {
            text_input(label, inputs[index])
                .on_input_maybe(editable.then_some(move |value| {
                    if secondary {
                        Message::SecondaryChartScaleDraft(index, value)
                    } else {
                        match index {
                            0 => Message::ChartMinimumDraft(value),
                            1 => Message::ChartMaximumDraft(value),
                            _ => Message::ChartLogBaseDraft(value),
                        }
                    }
                }))
                .on_submit_maybe(apply.clone())
                .size(11)
                .padding(3)
                .width(80)
        };
        group(
            if secondary {
                "第2数値軸"
            } else if matches!(chart.kind.as_str(), "散布図" | "バブル") {
                "Y軸の範囲"
            } else {
                "数値軸の範囲"
            },
            row![
                column![field("最小 / 自動", 0), field("最大 / 自動", 1),].spacing(3),
                column![field("対数の底", 2), text("空欄は線形軸").size(9),].spacing(3),
            ]
            .extend(secondary.then(|| {
                Element::from(
                    column![field("主目盛 / 自動", 3), field("補助目盛 / 自動", 4)].spacing(3),
                )
            }))
            .extend(secondary.then(|| {
                Element::from(
                    column![
                        text_input("表示形式 / General", &self.secondary_chart_format.0)
                            .on_input_maybe(editable.then_some(Message::SecondaryChartFormatDraft))
                            .on_submit_maybe(apply.clone())
                            .size(11)
                            .padding(3)
                            .width(128),
                        checkbox(self.secondary_chart_format.1)
                            .label("セル書式と連動")
                            .size(13)
                            .text_size(10)
                            .on_toggle_maybe(
                                editable.then_some(Message::SecondaryChartFormatLinkedDraft)
                            ),
                    ]
                    .spacing(3),
                )
            }))
            .extend(secondary.then(|| {
                let toggle = |index, label| {
                    checkbox(self.secondary_chart_gridlines[index])
                        .label(label)
                        .size(13)
                        .text_size(10)
                        .on_toggle_maybe(editable.then_some(move |value| {
                            Message::SecondaryChartGridlineDraft(index, value)
                        }))
                };
                Element::from(column![toggle(0, "主目盛線"), toggle(1, "補助目盛線")].spacing(3))
            }))
            .extend(secondary.then(|| {
                Element::from(
                    column![
                        checkbox(self.secondary_chart_labels.0)
                            .label("目盛ラベル")
                            .size(13)
                            .text_size(10)
                            .on_toggle_maybe(
                                editable.then_some(Message::SecondaryChartLabelsDraft)
                            ),
                        pick_list(
                            [
                                AxisLabelPosition::NextTo,
                                AxisLabelPosition::Low,
                                AxisLabelPosition::High
                            ],
                            Some(self.secondary_chart_labels.1),
                            Message::SecondaryChartLabelPositionDraft
                        )
                        .text_size(11)
                        .padding(3)
                        .width(100),
                    ]
                    .spacing(3),
                )
            }))
            .extend(secondary.then(|| {
                let tick = |index: usize| {
                    pick_list(
                        [
                            AxisTickMark::None,
                            AxisTickMark::Inside,
                            AxisTickMark::Outside,
                            AxisTickMark::Cross,
                        ],
                        Some(self.secondary_chart_ticks[index]),
                        move |mark| Message::SecondaryChartTickDraft(index, mark),
                    )
                    .text_size(11)
                    .padding(3)
                    .width(62)
                };
                Element::from(
                    column![
                        row![text("主目盛").size(10), tick(0)].spacing(3),
                        row![text("補助目盛").size(10), tick(1)].spacing(3),
                        checkbox(self.secondary_chart_reversed)
                            .label("値の順序を逆にする")
                            .size(13)
                            .text_size(10)
                            .on_toggle_maybe(
                                editable.then_some(Message::SecondaryChartReverseDraft)
                            ),
                    ]
                    .spacing(3),
                )
            }))
            .extend(secondary.then(|| {
                Element::from(
                    column![
                        row![
                            checkbox(self.secondary_chart_side.1)
                                .label("軸を表示")
                                .size(13)
                                .text_size(10)
                                .on_toggle_maybe(
                                    editable.then_some(Message::SecondaryChartVisibleDraft)
                                ),
                            checkbox(self.secondary_chart_side.0)
                                .label("右側に配置")
                                .size(13)
                                .text_size(10)
                                .on_toggle_maybe(
                                    editable.then_some(Message::SecondaryChartSideDraft)
                                ),
                        ]
                        .spacing(3),
                    ]
                    .spacing(3),
                )
            }))
            .extend(secondary.then(|| {
                Element::from(
                    column![
                        row![
                            text("交差位置").size(10),
                            text_input("自動", &self.secondary_chart_crossing)
                                .on_input_maybe(
                                    editable.then_some(Message::SecondaryChartCrossingDraft)
                                )
                                .on_submit_maybe(apply.clone())
                                .size(11)
                                .padding(3)
                                .width(68),
                        ]
                        .spacing(3)
                        .align_y(iced::Alignment::Center),
                        text_input("表示単位 / なし", &self.secondary_chart_display_unit.0)
                            .on_input_maybe(
                                editable.then_some(Message::SecondaryChartDisplayUnitDraft)
                            )
                            .on_submit_maybe(apply.clone())
                            .size(11)
                            .padding(3)
                            .width(120),
                        checkbox(self.secondary_chart_display_unit.1)
                            .label("単位ラベルを表示")
                            .size(13)
                            .text_size(10)
                            .on_toggle_maybe(
                                editable.then_some(Message::SecondaryChartDisplayUnitLabelDraft)
                            ),
                    ]
                    .spacing(3),
                )
            }))
            .extend(secondary.then(|| {
                let spec = ui_runtime::chart_axis_label_ribbon();
                let [angle, size, font, color] = &spec.inputs;
                let [editable, angle_enabled, angle_visible] =
                    ui_runtime::chart_axis_label_states(editable, self.secondary_chart_label_stacked);
                let angle_value = if angle_visible {
                    &self.secondary_chart_label_rotation
                } else {
                    ""
                };
                group(
                    spec.title.as_str(),
                    column![
                        row![
                            hint(
                                text_input(&angle.label, angle_value)
                                    .on_input_maybe(
                                        angle_enabled.then_some(Message::SecondaryChartLabelRotationDraft)
                                    )
                                    .on_submit_maybe(if angle_enabled { apply.clone() } else { None })
                                    .size(angle.text_size)
                                    .padding(angle.padding)
                                    .width(angle.width),
                                &spec.angle_hint,
                            ),
                            checkbox(self.secondary_chart_label_stacked)
                                .label(spec.toggles[0].as_str())
                                .size(spec.checkbox_size)
                                .text_size(angle.text_size)
                                .on_toggle_maybe(editable.then_some(Message::SecondaryChartLabelStackedDraft)),
                            text_input(&size.label, &self.secondary_chart_label_size)
                                .on_input_maybe(editable.then_some(Message::SecondaryChartLabelSizeDraft))
                                .on_submit_maybe(apply.clone())
                                .size(size.text_size)
                                .padding(size.padding)
                                .width(size.width),
                            checkbox(self.secondary_chart_label_emphasis[0])
                                .label(spec.toggles[1].as_str())
                                .size(spec.checkbox_size)
                                .text_size(angle.text_size)
                                .on_toggle_maybe(editable.then_some(|value| {
                                    Message::SecondaryChartLabelEmphasisDraft(false, value)
                                })),
                            checkbox(self.secondary_chart_label_emphasis[1])
                                .label(spec.toggles[2].as_str())
                                .size(spec.checkbox_size)
                                .text_size(angle.text_size)
                                .on_toggle_maybe(editable.then_some(|value| {
                                    Message::SecondaryChartLabelEmphasisDraft(true, value)
                                })),
                        ]
                        .spacing(spec.spacing[0])
                        .align_y(iced::Alignment::Center),
                        row![
                            text_input(&color.label, &self.secondary_chart_label_color)
                                .on_input_maybe(
                                    editable.then_some(Message::SecondaryChartLabelColorDraft)
                                )
                                .on_submit_maybe(apply.clone())
                                .size(color.text_size)
                                .padding(color.padding)
                                .width(color.width),
                            text_input(&font.label, &self.secondary_chart_label_font)
                                .on_input_maybe(
                                    editable.then_some(Message::SecondaryChartLabelFontDraft)
                                )
                                .on_submit_maybe(apply.clone())
                                .size(font.text_size)
                                .padding(font.padding)
                                .width(font.width),
                        ]
                        .spacing(spec.spacing[0]),
                    ]
                    .spacing(spec.spacing[1]),
                )
            }))
            .push(command_toggle(IconKind::Save, "軸を適用", apply, false))
            .extend(secondary.then(|| {
                command_toggle(
                    IconKind::TextFormat,
                    "文字書式を既定に",
                    editable.then_some(Message::ResetSecondaryChartLabelFormat),
                    false,
                )
            }))
            .spacing(4),
        )
    }

    fn chart_value_tick_controls(&self, chart: &Chart) -> [Element<'_, Message>; 4] {
        use crate::ui_abi::{
            CHART_UNIT_CHECKED, CHART_UNIT_EDIT, CHART_UNIT_EDIT_NAME, CHART_UNIT_TOGGLE,
            ChartDisplayUnitControl as Unit,
        };
        let editable = !self.doc().read_only;
        let numeric_x = matches!(chart.kind.as_str(), "散布図" | "バブル");
        let displays = [chart.scatter_x_display.as_ref(), Some(&chart.axis_display)];
        let rows = ui_runtime::chart_display_unit_rows(
            numeric_x,
            editable,
            displays.map(|display| display.is_some_and(|d| d.display_unit.is_some())),
            displays.map(|display| {
                display
                    .is_some_and(|d| d.display_unit_label.is_some() && !d.display_unit_label_hidden)
            }),
        );
        let spec = ui_runtime::chart_display_unit_spec;
        let tick = |minor| {
            let selected = chart.axis_display.tick_marks[usize::from(minor)].unwrap_or_default();
            pick_list(
                [
                    AxisTickMark::None,
                    AxisTickMark::Inside,
                    AxisTickMark::Outside,
                    AxisTickMark::Cross,
                ]
                .into_iter()
                .filter(|mark| editable || *mark == selected)
                .collect::<Vec<_>>(),
                Some(selected),
                move |mark| Message::ChartAxisTickMark(minor, mark),
            )
            .text_size(11)
            .padding(3)
            .width(72)
        };
        let unit =
            |label: &'static str, draft: &str, edit: fn(String) -> Message, apply: Message| {
                group(
                    label,
                    column![
                        text_input("自動", draft)
                            .on_input_maybe(editable.then_some(edit))
                            .on_submit_maybe(editable.then_some(apply.clone()))
                            .size(11)
                            .padding(3)
                            .width(72),
                        compact_toggle(IconKind::Save, "適用", editable.then_some(apply), false),
                    ]
                    .spacing(3),
                )
            };
        [
            group(
                if matches!(chart.kind.as_str(), "散布図" | "バブル") {
                    "Y軸の目盛線"
                } else {
                    "数値軸の目盛線"
                },
                column![
                    row![text("主").size(10).width(24), tick(false)]
                        .align_y(iced::Alignment::Center),
                    row![text("補助").size(10).width(24), tick(true)]
                        .align_y(iced::Alignment::Center),
                ]
                .spacing(4),
            ),
            hint(
                unit(
                    "主単位 / 自動",
                    &self.chart_major_unit,
                    Message::ChartMajorUnitDraft,
                    Message::ApplyChartMajorUnit,
                ),
                "対数軸では指数の差。空欄で自動。",
            ),
            hint(
                unit(
                    "補助単位 / 自動",
                    &self.chart_minor_unit,
                    Message::ChartMinorUnitDraft,
                    Message::ApplyChartMinorUnit,
                ),
                "対数軸では指数の差。空欄で自動。",
            ),
            hint(
                group(
                    spec(Unit::Group).label.as_str(),
                    column(rows.map(|(axis, state)| {
                        let apply = Message::ApplyChartDisplayUnit(axis);
                        let editable = state & CHART_UNIT_EDIT != 0;
                        let label_editable = state & CHART_UNIT_EDIT_NAME != 0;
                        let apply_label = Message::ApplyChartDisplayUnitLabel(axis);
                        let unit = spec(Unit::Unit);
                        let name = spec(Unit::Name);
                        let toggle = spec(Unit::ShowName);
                        let mut controls = row![];
                        if numeric_x {
                            let axis = spec(if axis == 0 { Unit::XAxis } else { Unit::YAxis });
                            controls = controls.push(
                                text(axis.label.as_str())
                                    .size(axis.text_size)
                                    .width(axis.width),
                            );
                        }
                        controls
                            .extend([
                                text_input(&unit.label, &self.chart_display_unit_drafts[axis])
                                    .size(unit.text_size)
                                    .padding(unit.padding)
                                    .width(unit.width)
                                    .on_input_maybe(editable.then_some(move |text| {
                                        Message::ChartDisplayUnitDraft(axis, text)
                                    }))
                                    .on_submit_maybe(editable.then_some(apply.clone()))
                                    .into(),
                                compact_toggle(
                                    IconKind::Save,
                                    spec(Unit::Apply).label.as_str(),
                                    editable.then_some(apply),
                                    false,
                                ),
                                checkbox(state & CHART_UNIT_CHECKED != 0)
                                    .label(toggle.label.as_str())
                                    .text_size(toggle.text_size)
                                    .on_toggle_maybe((state & CHART_UNIT_TOGGLE != 0).then_some(
                                        move |visible| {
                                            Message::ChartDisplayUnitLabelVisible(axis, visible)
                                        },
                                    ))
                                    .into(),
                                text_input(
                                    &name.label,
                                    &self.chart_display_unit_label_drafts[axis],
                                )
                                .size(name.text_size)
                                .padding(name.padding)
                                .width(name.width)
                                .on_input_maybe(label_editable.then_some(move |text| {
                                    Message::ChartDisplayUnitLabelDraft(axis, text)
                                }))
                                .on_submit_maybe(label_editable.then_some(apply_label.clone()))
                                .into(),
                                compact_toggle(
                                    IconKind::Save,
                                    spec(Unit::ApplyName).label.as_str(),
                                    label_editable.then_some(apply_label),
                                    false,
                                ),
                            ])
                            .spacing(3)
                            .align_y(iced::Alignment::Center)
                            .into()
                    }))
                    .spacing(3),
                ),
                spec(Unit::Group).hint.as_str(),
            ),
        ]
    }

    fn chart_axis_display_controls(&self, chart: &Chart) -> [Element<'_, Message>; 3] {
        let editable = !self.doc().read_only;
        let [category, value] = if matches!(chart.kind.as_str(), "散布図" | "バブル") {
            ["X軸", "Y軸"]
        } else {
            ["項目軸", "数値軸"]
        };
        [
            group(
                "軸の順序",
                column![
                    checkbox(chart.axes.category_reversed)
                        .label(format!("{category}を逆順"))
                        .on_toggle_maybe(editable.then_some(Message::ChartCategoryReverse))
                        .text_size(11),
                    checkbox(chart.axes.value_reversed)
                        .label(format!("{value}を逆順"))
                        .on_toggle_maybe(editable.then_some(Message::ChartValueReverse))
                        .text_size(11),
                ]
                .spacing(8),
            ),
            group(
                "軸本体",
                column![
                    checkbox(!chart.category_labels.axis_hidden)
                        .label(category)
                        .on_toggle_maybe(editable.then_some(|visible| Message::ChartAxisVisible {
                            category: true,
                            visible
                        }))
                        .text_size(10),
                    checkbox(!chart.axis_display.axis_hidden)
                        .label(value)
                        .on_toggle_maybe(editable.then_some(|visible| Message::ChartAxisVisible {
                            category: false,
                            visible
                        }))
                        .text_size(10),
                ]
                .spacing(4),
            ),
            group(
                if matches!(chart.kind.as_str(), "散布図" | "バブル") {
                    "Y軸の表示"
                } else {
                    "数値軸の表示"
                },
                column![
                    checkbox(chart.axis_display.labels)
                        .label("目盛ラベル")
                        .on_toggle_maybe(editable.then_some(Message::ChartAxisLabels))
                        .text_size(11),
                    checkbox(chart.axis_display.gridlines)
                        .label("主グリッド線")
                        .on_toggle_maybe(editable.then_some(Message::ChartAxisGridlines))
                        .text_size(11),
                    checkbox(chart.axis_display.minor_gridlines)
                        .label("補助グリッド線")
                        .on_toggle_maybe(editable.then_some(Message::ChartAxisMinorGridlines))
                        .text_size(11),
                ]
                .spacing(8),
            ),
        ]
    }

    fn chart_axis_label_controls(&self, chart: &Chart) -> Element<'_, Message> {
        use IconKind::Save;
        let editable = !self.doc().read_only;
        let apply = editable.then_some(Message::ApplyChartAxisLabelFormat);
        let spec = ui_runtime::chart_axis_label_ribbon();
        let [angle_field, size_field, font_field, color_field] = &spec.inputs;
        let rotation = |axis: usize, label| {
            let angle = self.chart_axis_label_rotations[axis].as_str();
            let stacked = self.chart_axis_labels_stacked[axis];
            let [editable, angle_enabled, angle_visible] =
                ui_runtime::chart_axis_label_states(editable, stacked);
            row![
                text(label).size(angle_field.text_size).width(spec.axis_width),
                hint(
                    text_input(&angle_field.label, if angle_visible { angle } else { "" })
                        .on_input_maybe(angle_enabled.then_some(move |value| {
                            Message::ChartAxisLabelRotationDraft(axis, value)
                        }))
                        .on_submit_maybe(angle_enabled.then_some(Message::ApplyChartAxisLabelFormat))
                        .size(angle_field.text_size)
                        .padding(angle_field.padding)
                        .width(angle_field.width),
                    &spec.angle_hint,
                ),
                checkbox(stacked)
                    .label(spec.toggles[0].as_str())
                    .size(spec.checkbox_size)
                    .text_size(angle_field.text_size)
                    .on_toggle_maybe(editable.then_some(move |enabled| {
                        Message::ChartAxisLabelStackedDraft(axis, enabled)
                    })),
                text_input(&size_field.label, self.chart_axis_label_sizes[axis].as_str())
                    .on_input_maybe(
                        editable.then_some(move |value| Message::ChartAxisLabelSizeDraft(axis, value))
                    )
                    .on_submit_maybe(apply.clone())
                    .size(size_field.text_size)
                    .padding(size_field.padding)
                    .width(size_field.width),
                text_input(&font_field.label, self.chart_axis_label_fonts[axis].as_str())
                    .on_input_maybe(editable.then_some(move |value| {
                        Message::ChartAxisLabelPaintDraft(axis, false, value)
                    }))
                    .on_submit_maybe(apply.clone())
                    .size(font_field.text_size)
                    .padding(font_field.padding)
                    .width(font_field.width),
                text_input(&color_field.label, self.chart_axis_label_colors[axis].as_str())
                    .on_input_maybe(editable.then_some(move |value| {
                        Message::ChartAxisLabelPaintDraft(axis, true, value)
                    }))
                    .on_submit_maybe(apply.clone())
                    .size(color_field.text_size)
                    .padding(color_field.padding)
                    .width(color_field.width),
                checkbox(self.chart_axis_label_emphasis[axis][0])
                    .label(spec.toggles[1].as_str())
                    .size(spec.checkbox_size)
                    .text_size(angle_field.text_size)
                    .on_toggle_maybe(editable.then_some(move |value| {
                        Message::ChartAxisLabelEmphasisDraft(axis, false, value)
                    })),
                checkbox(self.chart_axis_label_emphasis[axis][1])
                    .label(spec.toggles[2].as_str())
                    .size(spec.checkbox_size)
                    .text_size(angle_field.text_size)
                    .on_toggle_maybe(editable.then_some(move |value| {
                        Message::ChartAxisLabelEmphasisDraft(axis, true, value)
                    })),
            ]
            .spacing(spec.spacing[0])
            .align_y(iced::Alignment::Center)
        };
        let labels = if matches!(chart.kind.as_str(), "散布図" | "バブル") {
            &spec.axis_labels[2..]
        } else {
            &spec.axis_labels[..2]
        };
        container(group(
            spec.title.as_str(),
            row![
                column![rotation(0, labels[0].as_str()), rotation(1, labels[1].as_str())]
                    .spacing(spec.spacing[1]),
                compact_toggle(Save, "適用", apply.clone(), false),
            ]
            .spacing(spec.spacing[2]),
        ))
        .id(RIBBON_CHART_AXIS_LABELS)
        .into()
    }

    fn chart_axis_title_controls(&self, chart: &Chart) -> Vec<Element<'_, Message>> {
        let editable = !self.doc().read_only;
        let (axis_names, position_labels) = if matches!(chart.kind.as_str(), "散布図" | "バブル")
        {
            (["X軸", "Y軸"], ["X軸タイトル位置 %", "Y軸タイトル位置 %"])
        } else {
            (
                ["項目軸", "数値軸"],
                ["項目軸タイトル位置 %", "数値軸タイトル位置 %"],
            )
        };
        let axis_title = |index: usize| {
            let apply = editable.then_some(Message::ApplyChartAxisTitle(index));
            row![
                text(axis_names[index]).size(RIBBON_FIELD_TEXT_SIZE).width(48),
                chart_title_editor(
                    &self.chart_axis_title_editors[index],
                    crate::ui_abi::ChartSourceControl::AxisTitle,
                    editable.then_some(move |action| Message::ChartAxisTitleEditor(index, action)),
                ),
                compact_toggle(IconKind::Save, "適用", apply, false),
            ]
            .spacing(3)
            .align_y(iced::Alignment::Center)
        };
        let mut controls = vec![
            group(
                "軸タイトル（=セル）",
                column![axis_title(0), axis_title(1)].spacing(3),
            ),
            self.chart_title_layout_controls(chart, ChartTitleTarget::Category, position_labels[0]),
            self.chart_title_layout_controls(chart, ChartTitleTarget::Value, position_labels[1]),
        ];
        if chart
            .shared_axis_series
            .iter()
            .any(|series| series.secondary_axis.is_some())
        {
            controls.push(group(
                "第2数値軸タイトル",
                row![
                    chart_title_editor(
                        &self.secondary_chart_title_editor,
                        crate::ui_abi::ChartSourceControl::AxisTitle,
                        editable.then_some(Message::SecondaryChartTitleEditor),
                    ),
                    compact_toggle(
                        IconKind::Save,
                        "適用",
                        editable.then_some(Message::ApplySecondaryChartScale),
                        false,
                    ),
                ]
                .spacing(3)
                .align_y(iced::Alignment::Center),
            ));
            controls.push(self.chart_title_layout_controls(
                chart,
                ChartTitleTarget::SecondaryValue,
                "第2数値軸タイトル位置 %",
            ));
        }
        if chart.secondary_category_axis().is_some() {
            controls.push(group(
                "第2項目軸タイトル",
                row![
                    chart_title_editor(
                        &self.secondary_category_title_editor,
                        crate::ui_abi::ChartSourceControl::AxisTitle,
                        editable.then_some(Message::SecondaryCategoryTitleEditor),
                    ),
                    compact_toggle(
                        IconKind::Save,
                        "適用",
                        editable.then_some(Message::ApplySecondaryCategoryTitle),
                        false,
                    ),
                ]
                .spacing(3)
                .align_y(iced::Alignment::Center),
            ));
            controls.push(self.chart_title_layout_controls(
                chart,
                ChartTitleTarget::SecondaryCategory,
                "第2項目軸タイトル位置 %",
            ));
            if let Some(draft) = self.secondary_chart_category_crossing.as_deref() {
                let apply = editable.then_some(Message::ApplySecondaryChartScale);
                controls.push(group(
                    "第2項目軸との交点",
                    row![
                        text_input("自動", draft)
                            .on_input_maybe(
                                editable.then_some(Message::SecondaryChartCategoryCrossingDraft)
                            )
                            .on_submit_maybe(apply.clone())
                            .size(RIBBON_FIELD_TEXT_SIZE)
                            .padding(3)
                            .width(80),
                        compact_toggle(IconKind::Save, "適用", apply, false),
                    ]
                    .spacing(3)
                    .align_y(iced::Alignment::Center),
                ));
            }
        }
        controls
    }

    fn chart_title_layout_controls(
        &self,
        chart: &Chart,
        target: ChartTitleTarget,
        label: &'static str,
    ) -> Element<'_, Message> {
        use IconKind::Save;
        let (has_title, _, overlay) = target.layout(chart);
        let editable = !self.doc().read_only && has_title;
        let apply = Message::ApplyChartTitlePosition(target);
        let coordinate =
            |axis: usize, placeholder| {
                hint(
                    text_input(
                        placeholder,
                        self.chart_title_position_drafts[target as usize][axis].as_str(),
                    )
                    .on_input_maybe(editable.then_some(move |value| {
                        Message::ChartTitlePositionDraft(target, axis, value)
                    }))
                    .on_submit(apply.clone())
                    .size(11)
                    .padding(3)
                    .width(67),
                    "端からの位置は 25、既定位置からの移動は ~-25。空欄で自動。",
                )
            };
        group(
            label,
            column![
                row![coordinate(0, "横 / 自動"), coordinate(1, "縦 / 自動")].spacing(3),
                row![
                    checkbox(overlay)
                        .label("重ね表示")
                        .text_size(10)
                        .size(13)
                        .on_toggle_maybe(
                            editable
                                .then_some(move |value| Message::ChartTitleOverlay(target, value))
                        ),
                    command_toggle(Save, "適用", editable.then_some(apply), false),
                ]
                .spacing(4)
                .align_y(iced::Alignment::Center),
            ]
            .spacing(2),
        )
    }

    fn single_row_drawing_controls(&self, tab: &str) -> Element<'_, Message> {
        use crate::ui_abi::ChartSourceControl as C;
        use IconKind::*;
        let editable = !self.doc().read_only;
        let action = |icon, label, message| {
            sheet_home_button(ui_runtime::toolbar_icon(icon), label, editable.then_some(message), None)
        };
        let mut controls = row![].spacing(5).align_y(iced::Alignment::Center);
        if tab == "画像の書式" {
            controls = controls
                .push(action(FlipHorizontal, "左右反転", Message::FlipPicture(true)))
                .push(action(FlipVertical, "上下反転", Message::FlipPicture(false)))
                .push(action(Picture, "グレー", Message::TogglePictureGrayscale))
                .push(separator())
                .push(action(Remove, "画像削除", Message::RemovePicture));
        } else if tab == "図形の書式" {
            let group = self.selected_group.is_some();
            if !group && self.selected_shape_model().is_some() {
                controls = controls.push(
                    pick_list(
                        crate::shapes::PRESETS.iter().map(|(name, _)| name.to_string()).collect::<Vec<_>>(),
                        Some(self.shape_kind.clone()), Message::ShapeKind,
                    ).text_size(14).padding(6).width(154)
                ).push(action(Bold, "太字", Message::ShapeBold)).push(separator());
            }
            controls = controls
                .push(action(FlipHorizontal, "左右反転", Message::FlipShape(true)))
                .push(action(FlipVertical, "上下反転", Message::FlipShape(false)))
                .push(separator())
                .push(if group {
                    action(Remove, "グループ削除", Message::RemoveDrawingGroup)
                } else {
                    action(Remove, "図形削除", Message::RemoveShape)
                });
        } else if let Some(selection) = self.selected_chart_print_target() {
            let plan = ui_runtime::chart_source_plan(
                crate::ui_abi::ChartSourceKind::Other, selection.1, self.doc().read_only,
            );
            controls = controls
                .push(chart_title_editor(&self.chart_title_editor, C::Title,
                    plan.editable.then_some(Message::ChartTitleEditor)))
                .push(sheet_home_button(ui_runtime::toolbar_icon(Save), "タイトル適用",
                    plan.editable.then_some(Message::ApplyChartTitle), None))
                .push(separator())
                .push(text_input(&plan.range.label, &self.chart_data_range)
                    .on_input_maybe(plan.editable.then_some(Message::ChartRangeDraft))
                    .on_submit_maybe(plan.editable.then_some(Message::ApplyChartRange))
                    .size(14).padding(6).width(180))
                .push(sheet_home_button(ui_runtime::toolbar_icon(Save), "範囲を適用",
                    plan.editable.then_some(Message::ApplyChartRange), None))
                .push(sheet_home_button(ui_runtime::toolbar_icon(Undo), "入力を戻す",
                    Some(Message::ResetChartDrafts), None));
            controls = controls.push(sheet_home_button(ui_runtime::toolbar_icon(Copy),
                "図をコピー", Some(Message::CopyChartPicture), None));
            if !self.on_chart_sheet() {
                controls = controls.push(separator())
                    .push(sheet_home_button(ui_runtime::toolbar_icon(Preview), "印刷確認",
                        Some(Message::PreviewTarget(PrintTarget::SelectedChart)), None))
                    .push(action(Remove, "グラフ削除", Message::RemoveChart));
            }
        }
        controls.push(widget::Space::new().width(Length::Fill))
            .push(sheet_home_button(ui_runtime::toolbar_icon(MoveDown), "詳細",
                Some(Message::ToggleDrawingDetails), None))
            .into()
    }

    fn ribbon_controls(&self, active_tab: &'static str, single_data: bool) -> Element<'_, Message> {
        use crate::ui_abi::{ChartSourceControl as C, ChartSourceKind as K};
        use IconKind::*;
        // A tall settings group should not push neighboring commands below the viewport.
        let mut groups = row![].spacing(4).align_y(iced::Alignment::Start);
        let mut grouped_chart_series = None;
        if matches!(self.ribbon_tab, "グラフの書式" | "図形の書式")
            && let Content::Sheets(sheets) = &self.doc().content
            && let Some(selection) = self.selected_chart_print_target()
            && let Some(chart) = sheets[self.sheet].chart_for_print(selection)
        {
            let kind = match chart.kind.as_str() {
                "散布図" => K::Scatter,
                "バブル" => K::Bubble,
                "円" => K::Pie,
                "ドーナツ" => K::Doughnut,
                "棒" | "横棒" | "折れ線" | "面" | "レーダー" => K::Cartesian,
                _ => K::Other,
            };
            let plan = ui_runtime::chart_source_plan(kind, selection.1, self.doc().read_only);
            let range_field = plan.range;
            let editable = plan.editable;
            let title = self.chart_title_input(editable);
            let range = row![
                text_input(&range_field.label, &self.chart_data_range)
                    .on_input_maybe(editable.then_some(Message::ChartRangeDraft))
                    .on_submit_maybe(editable.then_some(Message::ApplyChartRange))
                    .size(range_field.text_size)
                    .padding(range_field.padding)
                    .width(range_field.width),
                compact_toggle(
                    Save,
                    &ui_runtime::chart_source_spec(C::ApplyRange).label,
                    editable.then_some(Message::ApplyChartRange),
                    false,
                )
            ]
            .spacing(3)
            .align_y(iced::Alignment::Center);
            let reset = command(
                Undo,
                &ui_runtime::chart_source_spec(C::Reset).label,
                Message::ResetChartDrafts,
            );
            let labels = plan.axis_labels.then(|| compact_toggle(
                Chart,
                &ui_runtime::chart_source_spec(C::AxisLabels).label,
                Some(Message::RevealChartAxisLabels),
                false,
            ));
            let source: Element<'_, Message> = if self.drawing_details {
                row![column![title, range], column![reset].extend(labels)].into()
            } else {
                row![title, range, reset].extend(labels).into()
            };
            groups = groups.push(group(&ui_runtime::chart_source_spec(C::Group).label,
                row![source, command_toggle(Copy, "図をコピー", Some(Message::CopyChartPicture), false)]
                    .spacing(4).align_y(iced::Alignment::Start),
            ));
            if let Some(doughnut) = plan.pie_geometry {
                groups = groups.push(separator()).push(self.pie_geometry_group(doughnut));
            }
            grouped_chart_series = plan.grouped_series.then_some(chart);
        }
        let chart_print_ribbon = ui_runtime::embedded_chart_print_ribbon(
            active_tab,
            self.selected_chart_print_target().is_some(),
            self.on_chart_sheet(),
            self.doc().read_only,
        );
        let chart_print = chart_print_ribbon.and_then(|_| self.selected_chart_print_state());
        if let (Some((labels, editable)), Some((print, [tray_linked, duplex_linked], print_size))) =
            (chart_print_ribbon, &chart_print)
        {
            groups = groups.push(separator()).push(group(
                &labels.size_group,
                row![
                    command(
                        Preview,
                        &labels.preview,
                        Message::PreviewTarget(PrintTarget::SelectedChart)
                    ),
                    chart_print_size_buttons(Some(*print_size), editable, |size| {
                        Message::ChartPrintSetup(ChartPrintOption::Size(size))
                    })
                ]
                .spacing(4),
            ));
            groups = groups.push(separator()).push(group(
                &labels.paper_group,
                column![
                    print_paper_picker(
                        if print.automatic_paper {
                            labels.inherited_paper.clone()
                        } else if print.custom_paper.is_some() {
                            labels.custom_paper.clone()
                        } else {
                            print.paper.clone()
                        },
                        None,
                        editable,
                        |paper| Message::ChartPrintSetup(ChartPrintOption::Paper(paper))
                    ),
                    row![
                        print_checkbox(PrintToggle::Landscape, print.landscape).on_toggle_maybe(
                            editable.then_some(|value| {
                                Message::ChartPrintSetup(ChartPrintOption::Landscape(value))
                            })
                        ),
                        print_checkbox(PrintToggle::Monochrome, print.black_and_white)
                            .on_toggle_maybe(editable.then_some(|value| {
                                Message::ChartPrintSetup(ChartPrintOption::Monochrome(value))
                            })),
                        print_checkbox(PrintToggle::Draft, print.draft).on_toggle_maybe(
                            editable.then_some(|value| {
                                Message::ChartPrintSetup(ChartPrintOption::Draft(value))
                            })
                        ),
                    ]
                    .spacing(7),
                    row![
                        print_checkbox(PrintToggle::CenterHorizontal, print.center_horizontal)
                            .on_toggle_maybe(editable.then_some(|value| {
                                Message::ChartPrintSetup(ChartPrintOption::CenterHorizontal(value))
                            })),
                        print_checkbox(PrintToggle::CenterVertical, print.center_vertical)
                            .on_toggle_maybe(editable.then_some(|value| {
                                Message::ChartPrintSetup(ChartPrintOption::CenterVertical(value))
                            })),
                    ]
                    .spacing(7),
                ]
                .spacing(5),
            ));
            if editable {
                groups = groups.push(separator()).push(group(
                    &labels.feed_group,
                    row![
                        Self::print_feed_controls(print, true),
                        column![
                            command_toggle(
                                IconKind::Sheet,
                                if *tray_linked {
                                    &labels.tray_linked
                                } else {
                                    &labels.link_tray
                                },
                                (!*tray_linked).then_some(Message::ChartPrintSetup(
                                    ChartPrintOption::InheritSheetPaperSource
                                )),
                                *tray_linked,
                            ),
                            command_toggle(
                                IconKind::Sheet,
                                if *duplex_linked {
                                    &labels.duplex_linked
                                } else {
                                    &labels.link_duplex
                                },
                                (!*duplex_linked).then_some(Message::ChartPrintSetup(
                                    ChartPrintOption::InheritSheetDuplex
                                )),
                                *duplex_linked,
                            )
                        ]
                        .spacing(2),
                        compact(
                            IconKind::Sheet,
                            &labels.reset_feed,
                            Message::ChartPrintSetup(
                                ChartPrintOption::InheritSheetFeed
                            ),
                        )
                    ]
                    .spacing(4)
                    .align_y(iced::Alignment::Center),
                ));
            }
        }
        if active_tab == "グラフの系列"
            && let Some(controls) = self.chart_series_source_controls()
        {
            groups = groups.push(controls);
        }
        if matches!(self.ribbon_tab, "グラフの書式" | "グラフの系列")
            && self.selected_chart_print_target().is_some()
            && (!self.on_chart_sheet() || self.ribbon_tab == "グラフの系列")
        {
            let mut actions = row![].spacing(5);
            if self.ribbon_tab == "グラフの系列" {
                actions = actions.push(command_toggle(
                    Copy, "図をコピー", Some(Message::CopyChartPicture), false,
                ));
            }
            if !self.on_chart_sheet() {
                actions = actions.push(command_toggle(
                    Remove, "グラフ削除",
                    (!self.doc().read_only).then_some(Message::RemoveChart), false,
                ));
            }
            groups = groups.push(separator()).push(captioned_group_with_metrics(
                "グラフ", actions, 13, 3,
            ));
        }
        if let Some(chart) = grouped_chart_series {
            groups = groups
                .push(separator())
                .push(self.grouped_scatter_series_controls(chart));
        }
        if self.ribbon_tab == "グラフの書式"
            && let Content::Sheets(ss) = &self.doc().content
            && let Some(chart) = self
                .selected_chart
                .and_then(|i| ss[self.sheet].charts.get(i))
        {
            groups = groups
                .push(legend_controls(
                    chart,
                    &self.legend_layout_draft,
                    !self.doc().read_only,
                ))
                .extend(self.pie_legend_control(chart))
                .push(self.legend_text_controls())
                .push(self.chart_paint_controls(ChartPaintTarget::Legend))
                .push(self.chart_background_gradient_controls(2))
                .push(self.chart_paint_controls(ChartPaintTarget::Plot))
                .push(self.chart_paint_controls(ChartPaintTarget::Area))
                .push(self.chart_background_gradient_controls(0))
                .push(self.chart_background_gradient_controls(1))
                .push(self.chart_shadow_controls(chart, ChartPaintTarget::Area))
                .push(self.chart_shadow_controls(chart, ChartPaintTarget::Plot))
                .push(self.chart_shadow_controls(chart, ChartPaintTarget::Legend))
                .push(self.plot_layout_controls())
                .push(separator());
        }
        match active_tab {
            "ヘッダー/フッター" if self.doc().kind() == Kind::Document => {
                return self.word_header_controls();
            }
            "ヘッダー/フッター" => {
                let s = self.settings();
                let editable = !self.doc().read_only;
                let header_size = ui_runtime::print_field(PrintField::HeaderSize);
                let variants = s.header_footer_variants.as_ref();
                groups = groups
                    .push(group(
                        "編集対象",
                        row![
                            pick_list(
                                vec!["通常".to_string(), "先頭".into(), "偶数".into()],
                                Some(self.header_variant.to_string()),
                                Message::HeaderVariant
                            )
                            .width(100)
                            .padding(RIBBON_FIELD_PADDING)
                            .text_size(RIBBON_FIELD_TEXT_SIZE),
                            header_variant_commands(
                                self.header_edit_footer,
                                variants.is_some_and(|v| v.different_first),
                                variants.is_some_and(|v| v.different_odd_even),
                            )
                        ]
                        .spacing(4)
                        .align_y(iced::Alignment::Center),
                    ))
                    .push(group(
                        if self.header_edit_footer {
                            "フッター"
                        } else {
                            "ヘッダー"
                        },
                        text_editor(&self.header_editor)
                            .id("print-header-editor")
                            .on_action(Message::HeaderEditor)
                            .size(RIBBON_FIELD_TEXT_SIZE)
                            .padding(RIBBON_FIELD_PADDING)
                            .width(300)
                            .height(crate::ui_abi::RIBBON_COMMAND_HEIGHT as u32),
                    ))
                    .push(group(
                        "フォント / 末尾に追加",
                        row![
                            print_input(PrintField::HeaderFont, &self.header_font)
                                .on_input_maybe(editable.then_some(Message::HeaderFontDraft))
                                .on_submit_maybe(editable.then_some(Message::HeaderFontApply)),
                            compact(Save, "字体適用", Message::HeaderFontApply),
                            row![
                                text(&header_size.label).size(header_size.height),
                                described_print_input(header_size, "", &self.header_size)
                                    .on_input_maybe(
                                        editable.then_some(Message::HeaderSizeDraft)
                                    )
                                    .on_submit_maybe(
                                        editable.then_some(Message::HeaderSizeApply)
                                    ),
                            ]
                            .spacing(5)
                            .align_y(iced::Alignment::Center),
                            compact(Save, "サイズ適用", Message::HeaderSizeApply)
                        ]
                        .spacing(4),
                    ))
                    .push(group(
                        "文字の装飾 / 末尾に追加",
                        row![
                            compact(Bold, "太字", Message::HeaderCode("&B")),
                            compact(Italic, "斜体", Message::HeaderCode("&I")),
                            compact(Underline, "下線", Message::HeaderCode("&U")),
                            compact(Strike, "取消線", Message::HeaderCode("&S")),
                            compact_toggle(
                                DoubleUnderline,
                                "二重下線",
                                (!self.doc().read_only).then_some(Message::HeaderCode("&E")),
                                false
                            ),
                            compact_toggle(
                                TextSuperscript,
                                "上付き",
                                (!self.doc().read_only).then_some(Message::HeaderCode("&X")),
                                false
                            ),
                            compact_toggle(
                                TextSubscript,
                                "下付き",
                                (!self.doc().read_only).then_some(Message::HeaderCode("&Y")),
                                false
                            ),
                            compact_toggle(
                                TextShadow,
                                "影",
                                (!self.doc().read_only).then_some(Message::HeaderCode("&H")),
                                false
                            ),
                            compact_toggle(
                                TextOutline,
                                "輪郭",
                                (!self.doc().read_only).then_some(Message::HeaderCode("&O")),
                                false
                            ),
                        ]
                        .spacing(2),
                    ))
                    .push(group(
                        "文字色 / 末尾に追加",
                        row![
                            print_input(PrintField::HeaderColor, &self.header_color)
                                .on_input_maybe(editable.then_some(Message::HeaderColorDraft))
                                .on_submit_maybe(editable.then_some(Message::HeaderColorApply)),
                            compact(Fill, "文字色", Message::HeaderColorApply)
                        ]
                        .spacing(2),
                    ))
                    .push(group(
                        "位置 / 末尾に追加",
                        row![
                            compact(AlignLeft, "左", Message::HeaderCode("&L")),
                            compact(AlignCenter, "中央", Message::HeaderCode("&C")),
                            compact(AlignRight, "右", Message::HeaderCode("&R"))
                        ]
                        .spacing(2),
                    ))
                    .push(group(
                        "差し込み / 末尾に追加",
                        row![
                            compact(Sheet, "日付", Message::HeaderCode("&D")),
                            compact(Preview, "時刻", Message::HeaderCode("&T")),
                            compact(Sheet, "ページ数", Message::HeaderCode("&P / &N")),
                            compact(Sheet, "シート名", Message::HeaderCode("&A")),
                            compact(Open, "文書名", Message::HeaderCode("&F")),
                            compact_toggle(
                                Open,
                                "保存先",
                                (!self.doc().read_only).then_some(Message::HeaderCode("&Z")),
                                false
                            ),
                        ]
                        .spacing(2),
                    ))
                    .push(group(
                        if self.header_variant == "通常" {
                            "印刷画像"
                        } else {
                            "印刷画像（保存は XLSX）"
                        },
                        column![
                            text_input("PNG / JPEG のパス", &self.picture_path)
                                .on_input_maybe(editable.then_some(Message::PicturePath))
                                .size(RIBBON_FIELD_TEXT_SIZE)
                                .padding(RIBBON_FIELD_PADDING)
                                .width(190),
                            row![].spacing(2).extend(
                                [
                                    (Picture, "左画像", Message::InsertHeaderPicture(0)),
                                    (Picture, "中央画像", Message::InsertHeaderPicture(1)),
                                    (Picture, "右画像", Message::InsertHeaderPicture(2)),
                                    (Remove, "左を削除", Message::RemoveHeaderPicture(0)),
                                    (Remove, "中央を削除", Message::RemoveHeaderPicture(1)),
                                    (Remove, "右を削除", Message::RemoveHeaderPicture(2)),
                                ]
                                .into_iter()
                                .map(|(icon, label, message)| {
                                    compact_toggle(icon, label, editable.then_some(message), false)
                                })
                            )
                        ]
                        .spacing(2),
                    ))
                    .push(group(
                        "印刷時の追従",
                        row![
                            compact_selected(
                                Expand,
                                "文書と拡縮",
                                Message::HeaderScaleWithDoc(!s.header_scale_with_doc),
                                s.header_scale_with_doc,
                            ),
                            compact_selected(
                                Borders,
                                "余白に合わせる",
                                Message::HeaderAlignWithMargins(!s.header_align_with_margins),
                                s.header_align_with_margins,
                            )
                        ]
                        .spacing(6),
                    ))
                    .push(group(
                        "印刷",
                        row![
                            command(Preview, "プレビュー", Message::Preview),
                            command(Pdf, "PDF 出力", Message::Export)
                        ]
                        .spacing(2),
                    ));
            }

            "グラフの系列" => {
                if let Some(controls) = self.additional_chart_source_controls() {
                    groups = groups.push(controls).push(separator());
                }
                if let Content::Sheets(sheets) = &self.doc().content
                    && let Some(chart) = self
                        .selected_chart_print_target()
                        .and_then(|selection| sheets.get(self.sheet)?.chart_for_print(selection))
                    && matches!(
                        chart.kind.as_str(),
                        "棒" | "横棒"
                            | "折れ線"
                            | "面"
                            | "散布図"
                            | "バブル"
                            | "円"
                            | "ドーナツ"
                            | "レーダー"
                    )
                {
                    let apply = (!self.doc().read_only).then_some(Message::ApplyChartLabelRange);
                    let mut choices = vec![series::ChartLabelSeriesChoice {
                        target: None,
                        name: "選択中の系列".into(),
                    }];
                    let name = |index: usize, source: &str| {
                        if source.trim().is_empty() {
                            format!("系列 {}", index + 1)
                        } else {
                            format!("{}. {}", index + 1, source)
                        }
                    };
                    let primary = |(index, source): (usize, &str)| series::ChartLabelSeriesChoice {
                        target: Some(ChartLabelTarget::Primary(index)),
                        name: name(index, source),
                    };
                    if !chart.pie.doughnut_rings.is_empty() && chart.kind == "ドーナツ" {
                        choices.extend(
                            std::iter::once(chart.pie.series_name.as_deref().unwrap_or(""))
                                .chain(
                                    chart
                                        .pie
                                        .doughnut_rings
                                        .iter()
                                        .map(|ring| ring.name.as_str()),
                                )
                                .enumerate()
                                .map(primary),
                        );
                    } else if chart.series.len() > 1 {
                        choices.extend(
                            chart
                                .series
                                .iter()
                                .map(|series| series.name.as_str())
                                .enumerate()
                                .map(primary),
                        );
                    }
                    choices.extend(chart.shared_axis_series.iter().filter_map(|member| {
                        let id = member.source_id?;
                        Some(series::ChartLabelSeriesChoice {
                            target: Some(ChartLabelTarget::Additional(id)),
                            name: format!("{} / {}", member.kind, member.series.name),
                        })
                    }));
                    let selected = choices
                        .iter()
                        .find(|choice| choice.target == self.chart_label_target)
                        .cloned();
                    let target = (choices.len() > 1).then(|| {
                        pick_list(choices, selected, |choice| {
                            Message::ChartLabelSeriesTarget(choice.target)
                        })
                        .text_size(11)
                        .padding(3)
                        .width(150)
                    });
                    if let Some((series, kind)) = self.cartesian_label_series(chart) {
                        use crate::ui_abi::ChartSourceControl as C;
                        use SeriesLabelChange as Change;
                        let options = series
                            .data_labels
                            .as_ref()
                            .map(|labels| &labels.default)
                            .filter(|label| !label.hidden);
                        let editable = !self.doc().read_only;
                        let numeric_x = matches!(kind, "散布図" | "バブル");
                        let toggle = |field, active, change: fn(bool) -> Change| {
                            let spec = ui_runtime::chart_source_spec(field);
                            checkbox(active)
                                .label(spec.label.as_str())
                                .size(spec.height)
                                .text_size(spec.text_size)
                                .on_toggle_maybe(editable.then_some(move |show| {
                                    Message::ChartSeriesLabel(change(show))
                                }))
                        };
                        let spec = ui_runtime::chart_source_spec(C::SeriesLabels);
                        groups = groups.push(group(
                            &spec.label,
                            column![
                                toggle(
                                    if numeric_x { C::LabelYValue } else { C::LabelValue },
                                    options.is_some_and(|label| label.value),
                                    Change::Value,
                                ),
                                toggle(
                                    if numeric_x { C::LabelXValue } else { C::LabelCategory },
                                    options.is_some_and(|label| label.category),
                                    Change::Category,
                                ),
                                toggle(
                                    C::LabelSeriesName,
                                    options.is_some_and(|label| label.series_name),
                                    Change::SeriesName,
                                ),
                            ]
                            .extend((kind == "バブル").then(|| {
                                toggle(
                                    C::LabelBubbleSize,
                                    options.is_some_and(|label| label.bubble_size),
                                    Change::BubbleSize,
                                )
                                .into()
                            }))
                            .spacing(2)
                            .width(spec.width),
                        ));
                    }
                    groups = groups.push(group(
                        "データラベルのセル範囲",
                        row![]
                            .extend(target.map(Element::from))
                            .push(
                                text_input("C2:C10（空欄で解除）", &self.chart_label_range)
                                    .on_input_maybe(
                                        apply.as_ref().map(|_| Message::ChartLabelRange),
                                    )
                                    .on_submit_maybe(apply.clone())
                                    .size(11)
                                    .padding(3)
                                    .width(160),
                            )
                            .push(compact_toggle(
                                Sheet,
                                "選択セルを取り込む",
                                self.chart_label_range_from_selection()
                                    .map(Message::ChartLabelRange),
                                false,
                            ))
                            .push(compact_toggle(Save, "範囲適用", apply, false))
                            .push(compact_toggle(
                                Undo,
                                "入力を戻す",
                                (!self.doc().read_only
                                    && self.chart_label_range != self.saved_chart_label_range())
                                .then_some(Message::ResetChartLabelRange),
                                false,
                            ))
                            .spacing(3),
                    ));
                    if chart.kind == "レーダー" {
                        let mut options =
                            vec![RadarStyle::Standard, RadarStyle::Marker, RadarStyle::Filled];
                        options
                            .retain(|style| !self.doc().read_only || *style == chart.radar_style);
                        groups = groups.push(group(
                            "レーダーの種類",
                            pick_list(options, Some(chart.radar_style), Message::RadarDisplayStyle)
                                .text_size(11)
                                .padding(3)
                                .width(110),
                        ));
                    }
                }
                if let Content::Sheets(sheets) = &self.doc().content
                    && let Some(chart) = self
                        .selected_chart
                        .and_then(|index| sheets[self.sheet].charts.get(index))
                    && chart.kind == "散布図"
                {
                    groups = groups.push(self.chart_data_visibility_controls(chart));
                    let choices = chart
                        .series
                        .iter()
                        .enumerate()
                        .map(|(index, series)| {
                            format!(
                                "{}: {}",
                                index + 1,
                                series.name.lines().collect::<Vec<_>>().join(" ")
                            )
                        })
                        .collect::<Vec<_>>();
                    let selected = choices.get(self.chart_series_index).cloned();
                    let choices_count = choices.len();
                    let has_series = selected.is_some();
                    let editable = !self.doc().read_only && has_series;
                    groups = groups
                        .push(legend_controls(
                            chart,
                            &self.legend_layout_draft,
                            !self.doc().read_only,
                        ))
                        .extend(self.series_legend_control(chart))
                        .push(self.chart_paint_controls(ChartPaintTarget::Legend))
                        .push(self.chart_background_gradient_controls(2))
                        .push(group(
                            "散布図の系列構成",
                            row![
                                compact_toggle(
                                    Add,
                                    "系列を追加",
                                    (editable && choices_count < 64)
                                        .then_some(Message::AddChartSeries),
                                    false
                                ),
                                compact_toggle(
                                    Remove,
                                    "系列を削除",
                                    (editable && choices_count > 1)
                                        .then_some(Message::DeleteChartSeries),
                                    false
                                ),
                                compact_toggle(
                                    MoveUp,
                                    "前へ",
                                    (editable && self.chart_series_index > 0)
                                        .then_some(Message::MoveChartSeries(true)),
                                    false
                                ),
                                compact_toggle(
                                    MoveDown,
                                    "後へ",
                                    (editable && self.chart_series_index + 1 < choices_count)
                                        .then_some(Message::MoveChartSeries(false)),
                                    false
                                ),
                                self.scatter_display_picker(true),
                            ]
                            .spacing(4)
                            .align_y(iced::Alignment::Center),
                        ));
                    if editable {
                        groups = groups.push(self.scatter_point_marker_controls());
                    }
                    groups = groups
                        .extend(self.chart_error_bar_controls(chart))
                        .extend(self.chart_trendline_controls(chart));
                    if has_series {
                        let apply = editable.then_some(Message::ApplyChartSeries);
                        groups = groups.push(group(
                            "散布図の系列書式",
                            column![
                                row![
                                    small_field(
                                        "名前",
                                        &self.chart_series_name,
                                        Message::ChartSeriesName,
                                        110.
                                    ),
                                    hint(
                                        small_field(
                                            "名前の参照",
                                            &self.chart_series_name_cell,
                                            Message::ChartSeriesNameCell,
                                            140.
                                        ),
                                        "B1 または 'シート名'!B1。空欄で固定名。"
                                    ),
                                    small_field(
                                        "線色",
                                        &self.chart_series_color,
                                        Message::ChartSeriesColor,
                                        88.
                                    ),
                                    small_field(
                                        "幅 pt",
                                        &self.chart_line_width,
                                        Message::ChartLineWidth,
                                        45.
                                    ),
                                    pick_list(
                                        series::MARKER_DASHES
                                            .iter()
                                            .map(|&(label, _)| label)
                                            .collect::<Vec<_>>(),
                                        Some(self.chart_line_dash),
                                        Message::ChartLineDash
                                    )
                                    .text_size(11)
                                    .padding(3)
                                    .width(105),
                                ]
                                .spacing(4)
                                .align_y(iced::Alignment::Center)
                                .extend(
                                    (self.chart_line_dash == series::CUSTOM_MARKER_DASH).then(
                                        || {
                                            text_input(
                                                "400:300,100:200",
                                                &self.chart_line_custom_dash,
                                            )
                                            .on_input_maybe(
                                                editable.then_some(Message::ChartLineCustomDash),
                                            )
                                            .on_submit_maybe(apply.clone())
                                            .size(11)
                                            .padding(3)
                                            .width(116)
                                            .into()
                                        }
                                    )
                                ),
                                row![
                                    text("マーカー").size(9),
                                    pick_list(
                                        series::MARKER_SHAPES
                                            .iter()
                                            .map(|&(label, _)| label)
                                            .collect::<Vec<_>>(),
                                        Some(self.chart_marker_choice),
                                        Message::ChartMarkerChoice
                                    )
                                    .text_size(11)
                                    .padding(3)
                                    .width(95),
                                    small_field(
                                        "大きさ pt",
                                        &self.chart_marker_size,
                                        Message::ChartMarkerSize,
                                        44.
                                    ),
                                    small_field(
                                        "塗り",
                                        &self.chart_marker_fill,
                                        Message::ChartMarkerFill,
                                        88.
                                    ),
                                    small_field(
                                        "輪郭色",
                                        &self.chart_marker_stroke,
                                        Message::ChartMarkerStroke,
                                        88.
                                    ),
                                    compact_toggle(Save, "書式を適用", apply, false),
                                ]
                                .spacing(4)
                                .align_y(iced::Alignment::Center),
                            ]
                            .spacing(3),
                        ));
                    }
                }
                if let Content::Sheets(ss) = &self.doc().content
                    && let Some(chart) = self
                        .selected_chart
                        .and_then(|i| ss[self.sheet].charts.get(i))
                    && self.current_chart_series().is_some()
                    && chart.kind != "散布図"
                {
                    groups = groups
                        .push(legend_controls(
                            chart,
                            &self.legend_layout_draft,
                            !self.doc().read_only,
                        ))
                        .push(self.legend_text_controls())
                        .push(self.chart_paint_controls(ChartPaintTarget::Legend))
                        .push(self.chart_background_gradient_controls(2))
                        .push(separator());
                    groups = groups.extend(self.chart_grouping_controls(chart));
                    groups = groups
                        .extend(self.series_legend_control(chart))
                        .push(if matches!(chart.kind.as_str(), "折れ線" | "面" | "レーダー") {
                            let (modes, blank_mode) = if matches!(chart.kind.as_str(), "折れ線" | "レーダー") {
                                (vec![ChartBlankMode::Gap, ChartBlankMode::Zero, ChartBlankMode::Span], chart.blank_mode)
                            } else if chart.grouping == BarGrouping::Clustered {
                                (vec![ChartBlankMode::Gap, ChartBlankMode::Zero], if chart.blank_mode == ChartBlankMode::Zero { ChartBlankMode::Zero } else { ChartBlankMode::Gap })
                            } else {
                                (vec![ChartBlankMode::Zero], ChartBlankMode::Zero)
                            };
                            group(
                                "空白セル",
                                column![pick_list(
                                    modes,
                                    Some(blank_mode),
                                    Message::ChartBlankMode,
                                ).text_size(11).padding(3).width(110),
                                checkbox(chart.na_as_blank)
                                    .label("#N/A を空白扱い")
                                    .size(13).text_size(10)
                                    .on_toggle_maybe((!self.doc().read_only).then_some(Message::ChartNaAsBlank)),
                                ].spacing(3),
                            )
                        } else {
                            widget::Space::new().width(0).into()
                        })
                        .push(if chart.kind == "折れ線" {
                            let controls = column![
                                row![
                                    small_field("線幅 pt", &self.chart_line_width, Message::ChartLineWidth, 45.),
                                    checkbox(self.chart_series_smooth)
                                        .label("平滑線")
                                        .size(13).text_size(10)
                                        .on_toggle_maybe((!self.doc().read_only).then_some(Message::ChartSeriesSmooth)),
                                ].spacing(6).align_y(iced::Alignment::Center),
                                row![
                                    pick_list(
                                        series::MARKER_DASHES.iter().map(|&(label, _)| label).collect::<Vec<_>>(),
                                        Some(self.chart_line_dash),
                                        Message::ChartLineDash,
                                    ).text_size(11).padding(3).width(118),
                                    compact_toggle(
                                        Chart,
                                        "高低線",
                                        (!self.doc().read_only).then_some(Message::ChartHighLowLines(chart.high_low_lines.is_none())),
                                        chart.high_low_lines.is_some(),
                                    ),
                                    compact_toggle(
                                        Chart,
                                        "降下線",
                                        (!self.doc().read_only).then_some(Message::ChartDropLines(chart.drop_lines.is_none())),
                                        chart.drop_lines.is_some(),
                                    ),
                                    compact_toggle(
                                        Chart,
                                        "上下バー",
                                        (!self.doc().read_only).then_some(Message::ChartUpDownBars(chart.up_down_bars.is_none())),
                                        chart.up_down_bars.is_some(),
                                    ),
                                ].spacing(6).align_y(iced::Alignment::Center)
                            ].spacing(3);
                            group(
                                "系列の線",
                                row![controls].spacing(6).align_y(iced::Alignment::Center)
                                    .extend((self.chart_line_dash == series::CUSTOM_MARKER_DASH).then(|| {
                                        hint(
                                            text_input("400:300,100:200", &self.chart_line_custom_dash)
                                                .on_input(Message::ChartLineCustomDash)
                                                .on_submit(Message::ApplyChartSeries)
                                                .size(11).padding(4).width(142),
                                            "線:隙間を線幅に対する百分率で指定します。",
                                        )
                                    })),
                            )
                        } else if chart.kind == "レーダー" && chart.radar_style != RadarStyle::Filled {
                            let editable = !self.doc().read_only;
                            let apply = editable.then_some(Message::ApplyChartSeries);
                            let choices = series::MARKER_DASHES.iter()
                                .map(|&(label, _)| label)
                                .filter(|&label| editable || label == self.chart_line_dash)
                                .collect::<Vec<_>>();
                            group(
                                "系列の線",
                                row![
                                    text_input("線幅 pt", &self.chart_line_width)
                                        .on_input_maybe(editable.then_some(Message::ChartLineWidth))
                                        .on_submit_maybe(apply.clone())
                                        .size(11).padding(3).width(60),
                                    pick_list(choices, Some(self.chart_line_dash), Message::ChartLineDash)
                                        .text_size(11).padding(3).width(118),
                                    compact_toggle(Save, "書式を適用", apply.clone(), false),
                                ]
                                .extend((self.chart_line_dash == series::CUSTOM_MARKER_DASH).then(|| {
                                    hint(
                                        text_input("400:300,100:200", &self.chart_line_custom_dash)
                                            .on_input_maybe(editable.then_some(Message::ChartLineCustomDash))
                                            .on_submit_maybe(apply)
                                            .size(11).padding(4).width(142),
                                        "線:隙間を線幅に対する百分率で指定します。",
                                    )
                                }))
                                .spacing(4).align_y(iced::Alignment::Center),
                            )
                        } else {
                            widget::Space::new().width(0).into()
                        })
                        .extend(self.chart_error_bar_controls(chart))
                        .extend(self.chart_trendline_controls(chart))
                        .extend(matches!(chart.kind.as_str(), "棒" | "横棒").then(|| {
                            let editable = !self.doc().read_only;
                            group(
                                "負の値の塗り",
                                row![
                                    hint(
                                        text_input("色（系列）", &self.chart_series_negative_fill)
                                            .on_input_maybe(editable.then_some(Message::ChartSeriesNegativeFill))
                                            .on_submit_maybe(editable.then_some(Message::ApplyChartSeries))
                                            .size(11).padding(3).width(94),
                                        "負の値に使う色を #RRGGBB または #RRGGBBAA で指定します。空欄は系列の塗りです。",
                                    ),
                                    compact_toggle(Save, "適用", editable.then_some(Message::ApplyChartSeries), false),
                                ].spacing(4).align_y(iced::Alignment::Center),
                            )
                        }))
                        .extend(matches!(chart.kind.as_str(), "棒" | "横棒" | "バブル").then(|| self.chart_bar_point_controls(chart.kind == "バブル")).into_iter().flatten())
                        .extend((matches!(chart.kind.as_str(), "面" | "棒" | "横棒" | "バブル")
                            || chart.kind == "レーダー" && chart.radar_style == RadarStyle::Filled).then(|| {
                            let editable = !self.doc().read_only;
                            group(
                                "系列のグラデーション",
                                row![
                                    gradient_series_field(0, &self.chart_series_gradient_stops, Message::ChartSeriesGradientStops, editable.then_some(Message::ApplyChartSeries)),
                                    gradient_series_field(1, &self.chart_series_gradient_angle, Message::ChartSeriesGradientAngle, editable.then_some(Message::ApplyChartSeries)),
                                    gradient_series_field(2, &self.chart_series_gradient_center, Message::ChartSeriesGradientCenter, editable.then_some(Message::ApplyChartSeries)),
                                    compact_toggle(Save, "塗りを適用", editable.then_some(Message::ApplyChartSeries), false),
                                ].spacing(4).align_y(iced::Alignment::Center),
                            )
                        }))
                        .extend((matches!(chart.kind.as_str(), "面" | "棒" | "横棒" | "バブル")
                            || chart.kind == "レーダー" && chart.radar_style == RadarStyle::Filled).then(|| {
                            let editable = !self.doc().read_only;
                            group(
                                "系列の輪郭線",
                                row![
                                    if chart.kind == "面" {
                                        compact_toggle(
                                            Chart, "降下線",
                                            editable.then_some(Message::ChartDropLines(chart.drop_lines.is_none())),
                                            chart.drop_lines.is_some(),
                                        )
                                    } else {
                                        widget::Space::new().width(0).into()
                                    },
                                    hint(
                                        text_input("線色（自動）", &self.chart_series_outline_color)
                                            .on_input_maybe(editable.then_some(Message::ChartSeriesOutlineColor))
                                            .on_submit_maybe(editable.then_some(Message::ApplyChartSeries))
                                            .size(11).padding(3).width(94),
                                        "#RRGGBB または #RRGGBBAA。透明度 00 は線なしです。",
                                    ),
                                    small_field("幅 pt", &self.chart_line_width, Message::ChartLineWidth, 45.),
                                    pick_list(
                                        series::MARKER_DASHES.iter().map(|&(label, _)| label).collect::<Vec<_>>(),
                                        Some(self.chart_line_dash),
                                        Message::ChartLineDash,
                                    ).text_size(11).padding(3).width(105),
                                ].spacing(4).align_y(iced::Alignment::Center)
                                    .extend((self.chart_line_dash == series::CUSTOM_MARKER_DASH).then(|| {
                                        hint(
                                            text_input("400:300,100:200", &self.chart_line_custom_dash)
                                                .on_input_maybe(editable.then_some(Message::ChartLineCustomDash))
                                                .on_submit_maybe(editable.then_some(Message::ApplyChartSeries))
                                                .size(11).padding(3).width(116),
                                            "線と隙間を線幅に対する百分率で指定します。",
                                        )
                                    }))
                                    .push(compact_toggle(Save, "線を適用", editable.then_some(Message::ApplyChartSeries), false)),
                            )
                        }))
                        .extend([false, true].into_iter().filter_map(|drop| self.chart_line_overlay_style_controls(chart, drop)))
                        .extend((chart.kind == "折れ線" && chart.up_down_bars.is_some()).then(|| self.chart_up_down_style_controls()))
                        .push(if chart.kind == "折れ線" || chart.kind == "レーダー" && chart.radar_style != RadarStyle::Filled {
                            group(
                                "マーカー（色は空欄で系列色）",
                                row![
                                    column![
                                        pick_list(
                                            series::MARKER_SHAPES
                                                .iter()
                                                .map(|&(label, _)| label)
                                                .collect::<Vec<_>>(),
                                            Some(self.chart_marker_choice),
                                            Message::ChartMarkerChoice,
                                        )
                                        .text_size(11)
                                        .padding(3)
                                        .width(105),
                                        small_field(
                                            "サイズ pt",
                                            &self.chart_marker_size,
                                            Message::ChartMarkerSize,
                                            45.
                                        )
                                    ]
                                    .spacing(3),
                                    column![
                                        small_field(
                                            "塗り",
                                            &self.chart_marker_fill,
                                            Message::ChartMarkerFill,
                                            82.
                                        ),
                                        small_field(
                                            "輪郭",
                                            &self.chart_marker_stroke,
                                            Message::ChartMarkerStroke,
                                            82.
                                        )
                                    ]
                                    .spacing(3),
                                    column![
                                        small_field(
                                            "輪郭幅 pt",
                                            &self.chart_marker_width,
                                            Message::ChartMarkerWidth,
                                            45.
                                        ),
                                        pick_list(
                                            series::MARKER_DASHES
                                                .iter()
                                                .map(|&(label, _)| label)
                                                .collect::<Vec<_>>(),
                                            Some(self.chart_marker_dash),
                                            Message::ChartMarkerDash,
                                        )
                                        .text_size(11)
                                        .padding(3)
                                        .width(118)
                                    ]
                                    .spacing(3)
                                ]
                                .spacing(6)
                                .align_y(iced::Alignment::Center)
                                .extend((self.chart_marker_dash == series::CUSTOM_MARKER_DASH).then(|| {
                                    hint(
                                        text_input("400:300,100:200", &self.chart_marker_custom_dash)
                                            .on_input(Message::ChartMarkerCustomDash)
                                            .on_submit(Message::ApplyChartSeries)
                                            .size(11).padding(4).width(142),
                                        "線:隙間を輪郭幅に対する百分率で指定します。空欄は実線です。",
                                    )
                                })),
                            )
                        } else {
                            widget::Space::new().width(0).into()
                        })
                        .push(separator())
                        .push(group(
                            "系列名 / 参照セル（空欄なら固定名）",
                            column![
                                text_input("固定の系列名", &self.chart_series_name)
                                    .on_input(Message::ChartSeriesName)
                                    .size(11)
                                    .padding(3)
                                    .width(220),
                                text_input("B1 または 'シート名'!B1", &self.chart_series_name_cell)
                                    .on_input(Message::ChartSeriesNameCell)
                                    .size(11)
                                    .padding(3)
                                    .width(220)
                            ]
                            .spacing(3),
                        ))
                        .push(separator())
                        .extend((chart.kind == "バブル").then(|| self.chart_error_bar_controls(chart)).flatten())
                        .extend(self.current_chart_series().filter(|series| series.range.is_some()).map(|_| group(
                            "項目列〜数値列 / 最大1万行",
                            text_input("範囲 A2:C5", &self.chart_series_range)
                                .on_input(Message::ChartSeriesRange)
                                .size(11).padding(4).width(165),
                        )))
                        .push(separator())
                        .push(group(
                            "色 #RRGGBB / #RRGGBBAA",
                            text_input("色と不透明度", &self.chart_series_color)
                                .on_input(Message::ChartSeriesColor)
                                .size(11)
                                .padding(4)
                                .width(155),
                        ))
                        .push(group(
                            "系列の変更",
                            row![
                                command(Save, "系列を適用", Message::ApplyChartSeries),
                                command(Undo, "入力を戻す", Message::ResetChartSeries)
                            ],
                        ))
                        .push(separator())
                        .push(group(
                            "系列の構成",
                            row![
                                command_toggle(Add, "系列を追加",
                                    (!self.doc().read_only && chart.series.len() < 64)
                                        .then_some(Message::AddChartSeries), false),
                                command(Remove, "系列を削除", Message::DeleteChartSeries),
                                command(MoveUp, "前へ", Message::MoveChartSeries(true)),
                                command(MoveDown, "後ろへ", Message::MoveChartSeries(false))
                            ]
                            .spacing(2),
                        ));
                } else if self.selected_group_chart().is_none() {
                    let pie = matches!(&self.doc().content, Content::Sheets(sheets)
                        if self.selected_chart.and_then(|index| sheets[self.sheet].charts.get(index))
                            .is_some_and(|chart| matches!(chart.kind.as_str(), "円" | "ドーナツ")));
                    groups = groups.push(group(
                        "系列",
                        text(if pie {
                            "円・ドーナツの書式は「グラフの書式」で編集します"
                        } else {
                            "この種類の系列編集は未対応です"
                        })
                        .size(11),
                    ));
                }
            }
            "ファイル" => {
                use crate::ui_abi::FileGroup;
                let kind = self.doc().kind();
                let buttons = |item| {
                    row![]
                        .spacing(2)
                        .extend(ui_runtime::ribbon_file_commands(kind, item).map(|action| {
                            let spec = ui_runtime::file_button(action);
                            hint(
                                button(raster_icon_caption(
                                    ui_runtime::file_button_raster(action),
                                    &spec.label,
                                    spec.icon_size,
                                    spec.text_size,
                                ))
                                .width(spec.width)
                                .height(spec.height)
                                .padding(spec.padding)
                                .on_press_maybe(
                                    (!matches!(action, crate::ui_abi::FileCommand::Save)
                                        || !self.doc().read_only
                                        || self.entering_save_path)
                                        .then_some(Message::FileRibbon(action)),
                                )
                                .style(|_, status| command_style(status, false)),
                                &spec.label,
                            )
                        }))
                };
                for item in ui_runtime::ribbon_file(kind, self.entering_save_path) {
                    let control = match item {
                        FileGroup::Create => file_group("新規作成", buttons(item)),
                        FileGroup::Separator => toolbar_divider(96),
                        FileGroup::Storage => file_group("ファイル", row![
                            buttons(item),
                            hint(
                                command_toggle(
                                    IconKind::Undo,
                                    "前の版",
                                    self.doc().path.as_ref().map(|_| Message::OpenPreviousVersion),
                                    false,
                                ),
                                "上書きする直前のファイルを読み取り専用で開きます",
                            ),
                            (kind == Kind::Spreadsheet && !self.on_chart_sheet()).then(|| {
                                let filtered = self.filter_active && !self.filter.is_empty();
                                row![
                                    hint(
                                        command(IconKind::Save, if filtered { "抽出CSV" } else { "CSV" }, Message::ExportTable("csv")),
                                        if filtered { "絞り込みに一致した行だけをCSVに出力。全行を出力するには絞り込みを解除" } else { "現在のシート全体をCSVに出力" },
                                    ),
                                    hint(
                                        command(IconKind::Save, if filtered { "抽出TSV" } else { "TSV" }, Message::ExportTable("tsv")),
                                        if filtered { "絞り込みに一致した行だけをTSVに出力。全行を出力するには絞り込みを解除" } else { "現在のシート全体をTSVに出力" },
                                    )
                                ].spacing(2)
                            })
                        ].spacing(2)),
                        FileGroup::SheetTarget => row![
                            file_group(
                                &ui_runtime::print_field(PrintField::SheetScope).label,
                                self.sheet_print_target_controls(),
                            ),
                            toolbar_divider(96),
                            file_group(
                                ui_runtime::file_print_label(FilePrintLabel::Resolution),
                                self.sheet_print_resolution_controls(),
                            ),
                        ]
                        .extend((!self.doc().read_only).then(|| {
                            file_group(
                                ui_runtime::file_print_label(FilePrintLabel::Feed),
                                Self::print_feed_controls(self.settings(), false),
                            )
                        }))
                        .spacing(4)
                        .align_y(iced::Alignment::Center)
                        .into(),
                        FileGroup::DocumentTarget => file_group("印刷対象", text("文書全体").size(13)),
                        FileGroup::SlideTarget => file_group(
                            &ui_runtime::print_field(PrintField::SlideScope).label,
                            self.slide_print_target_controls(),
                        ),
                        FileGroup::Pages => {
                            let pages = file_group(
                                "印刷・PDF のページ",
                                column![
                                    print_input(PrintField::OutputPages, &self.print_pages_draft)
                                        .on_input(Message::PrintPagesDraft)
                                        .on_submit(Message::ApplyPrintPages),
                                    text(&ui_runtime::print_field(PrintField::OutputPages).hint)
                                        .size(12)
                                ]
                                .spacing(3),
                            );
                            #[cfg(windows)]
                            {
                                pages
                            }
                            #[cfg(not(windows))]
                            {
                                row![
                                    pages,
                                    toolbar_divider(96),
                                    file_group(
                                        "プリンター",
                                        row![
                                            pick_list(
                                                self.print_destinations.as_slice(),
                                                Some(
                                                    self.print_destination
                                                        .as_deref()
                                                        .unwrap_or(DEFAULT_PRINT_DESTINATION)
                                                        .to_owned()
                                                ),
                                                Message::PrintDestination,
                                            )
                                            .text_size(13)
                                            .padding(4)
                                            .width(155),
                                            text_input(
                                                "プリンター名",
                                                &self.print_destination_draft
                                            )
                                            .on_input(Message::PrintDestinationDraft)
                                            .on_submit(Message::ApplyPrintDestination)
                                            .size(13)
                                            .padding(4)
                                            .width(120),
                                            command_toggle(
                                                IconKind::Redo,
                                                "一覧更新",
                                                (!self.loading_print_destinations)
                                                    .then_some(Message::RefreshPrintDestinations),
                                                false,
                                            ),
                                            text(if self.print_destination_missing {
                                                "一覧にありません"
                                            } else {
                                                ""
                                            })
                                            .size(12),
                                        ]
                                        .spacing(4)
                                        .align_y(iced::Alignment::Center)
                                    ),
                                ]
                                .spacing(4)
                                .align_y(iced::Alignment::Center)
                                .into()
                            }
                        }
                        FileGroup::Output | FileGroup::SlideOutput => {
                            let label = if kind == Kind::Spreadsheet
                                && self.filter_active && !self.filter.is_empty()
                            {
                                match self.print_target {
                                    PrintTarget::CurrentSheet | PrintTarget::Selection =>
                                        "印刷・PDF（絞り込み中）",
                                    PrintTarget::Workbook | PrintTarget::ChosenSheets =>
                                        "印刷・PDF（各表を絞り込み）",
                                    PrintTarget::SelectedChart => "グラフの出力",
                                }
                            } else {
                                "出力"
                            };
                            file_group(label, buttons(item))
                        }
                        FileGroup::Path => file_group(
                            "保存先 / ファイル",
                            column![
                                text_input("ファイルのフルパス", &self.path)
                                    .id("file-path")
                                    .on_input(Message::Path)
                                    .on_submit(Message::FileRibbon(ui_runtime::file_path_submit(
                                        self.entering_save_path
                                    )))
                                    .size(14)
                                    .padding(5)
                                    .width(330),
                                text(if self.entering_save_path {
                                    "Enter で保存"
                                } else {
                                    "パスを指定して開く・保存"
                                })
                                .size(12)
                                .color(Color::from_rgb8(110, 120, 130)),
                                self.entering_save_path
                                    .then(|| button(text("キャンセル").size(13))
                                        .on_press(Message::CancelSaveAs))
                            ]
                            .spacing(6),
                        ),
                    };
                    groups = groups.push(control);
                }
            }
            "段落の書式" => {
                let line_breaking_enabled =
                    !self.doc().read_only && self.document_paragraph_range().is_some();
                let labels = ui_runtime::word_outline_labels();
                let current = self.document_paragraph_range().and_then(|range| {
                    let Content::Text(paragraphs) = &self.doc().content else { return None };
                    let mut levels = paragraphs[range].iter().map(|p| p.format.outline_level);
                    let level = levels.next()?;
                    if !levels.all(|value| value == level) { return None; }
                    labels.get(level.map_or(0, |n| usize::from(n) + 1)).copied()
                });
                groups = groups
                    .push(group(
                        "見出し階層",
                        row![pick_list(labels, current, move |label| {
                            let index = labels.iter().position(|&value| value == label).unwrap();
                            Message::ParagraphOutline((index as u8).checked_sub(1))
                        })
                        .placeholder("混在")
                        .text_size(16)
                        .padding(5)
                        .width(108)]
                        .height(60)
                        .align_y(iced::Alignment::Center),
                    ))
                    .push(separator())
                    .push(group(
                        "箇条書き・段落番号",
                        row![{
                            let labels = ui_runtime::word_list_labels();
                            pick_list(labels, None::<&'static str>, move |label| {
                                let i = labels.iter().position(|&v| v == label).unwrap();
                                Message::WordList(formats::docx::lists::ACTIONS[i])
                            })
                            .placeholder("リストの設定")
                            .text_size(15)
                            .padding(5)
                            .width(170)
                        }]
                        .height(60)
                        .align_y(iced::Alignment::Center),
                    ))
                    .push(separator());
                let choices = self.word_style_choices.borrow_mut().get(self.doc());
                if !choices.is_empty() && line_breaking_enabled {
                    let current = self.document_paragraph_range().and_then(|range| {
                        let Content::Text(ps) = &self.doc().content else { return None };
                        let mut ids = ps[range].iter().map(|p| p.format.paragraph_style_id.as_deref());
                        let first = ids.next()?;
                        if !ids.all(|id| id == first) { return None; }
                        choices.iter().find(|s| first.map_or(s.default, |id| id == s.id)).cloned()
                    });
                    groups = groups.push(group("段落スタイル", column![
                        pick_list(choices, current, Message::WordParagraphStyle)
                            .placeholder("スタイルを選択").text_size(15).padding(5).width(168),
                        checkbox(self.keep_word_direct_format).label("直接書式を保持")
                            .text_size(13).on_toggle(Message::KeepWordDirectFormat),
                    ].spacing(4))).push(separator());
                }
                groups = groups
                    .push(group(
                        "折り返し",
                        row![
                            command_toggle(
                                AlignLeft,
                                "単語単位",
                                line_breaking_enabled
                                    .then_some(Message::ParagraphWordWrap(Some(true))),
                                false
                            ),
                            command_toggle(
                                AlignJustify,
                                "文字単位",
                                line_breaking_enabled
                                    .then_some(Message::ParagraphWordWrap(Some(false))),
                                false
                            ),
                            command_toggle(
                                Undo,
                                "スタイルに従う",
                                line_breaking_enabled.then_some(Message::ParagraphWordWrap(None)),
                                false
                            ),
                        ]
                        .spacing(2),
                    ))
                    .push(separator())
                    .push(group(
                        "禁則処理",
                        row![
                            command_toggle(
                                AlignLeft,
                                "有効",
                                line_breaking_enabled
                                    .then_some(Message::ParagraphKinsoku(Some(true))),
                                false
                            ),
                            command_toggle(
                                AlignJustify,
                                "無効",
                                line_breaking_enabled
                                    .then_some(Message::ParagraphKinsoku(Some(false))),
                                false
                            ),
                            command_toggle(
                                Undo,
                                "スタイルに従う",
                                line_breaking_enabled.then_some(Message::ParagraphKinsoku(None)),
                                false
                            ),
                        ]
                        .spacing(2),
                    ))
                    .push(separator());
                let snap_to_grid = self.document_paragraph_range().and_then(|range| {
                    let Content::Text(paragraphs) = &self.doc().content else {
                        return None;
                    };
                    Some(
                        paragraphs[range]
                            .iter()
                            .all(|paragraph| !paragraph.format.ignore_document_grid),
                    )
                });
                let mut border_details = row![].spacing(4);
                for field in ParagraphBorderField::ALL {
                    let (placeholder, width) = match field {
                        ParagraphBorderField::Color => ("#RRGGBB", 74),
                        _ => ("混在", 49),
                    };
                    let draft = &self.paragraph_border_drafts[field as usize];
                    let input = text_input(
                        if draft.is_some() {
                            placeholder
                        } else {
                            "対象なし"
                        },
                        draft.as_deref().unwrap_or_default(),
                    )
                    .size(10)
                    .padding(3)
                    .width(width);
                    let input = if draft.is_some() {
                        input
                            .on_input(move |value| Message::ParagraphBorderFieldDraft(field, value))
                            .on_submit(Message::ApplyParagraphBorderField(field))
                    } else {
                        input
                    };
                    border_details = border_details.push(
                        column![text(field.label()).size(8), input,]
                            .align_x(iced::Alignment::Center),
                    );
                }
                let border_line = self.document_paragraph_range().and_then(|range| {
                    let Content::Text(paragraphs) = &self.doc().content else {
                        return None;
                    };
                    let mut styles = paragraphs[range]
                        .iter()
                        .filter_map(|paragraph| paragraph.format.word_borders.as_ref())
                        .flat_map(|borders| borders.iter_edges().flatten())
                        .map(|(edge, _)| edge.style.as_str());
                    let first = styles.next()?;
                    styles
                        .all(|style| style == first)
                        .then(|| {
                            formats::PageBorderLine::PARAGRAPH_STYLES
                                .iter()
                                .copied()
                                .find(|line| line.xml() == first)
                        })
                        .flatten()
                });
                let selected_pattern = self.document_paragraph_range().and_then(|range| {
                    let Content::Text(paragraphs) = &self.doc().content else {
                        return None;
                    };
                    let mut formats = paragraphs[range].iter().map(|paragraph| &paragraph.format);
                    let first = formats.next()?;
                    let kind = first.word_shading_pattern_kind.as_deref();
                    if !formats.all(|format| {
                        format.word_shading_pattern_kind.as_deref() == kind
                            && format.word_shading_pattern.is_some()
                                == first.word_shading_pattern.is_some()
                    }) {
                        return None;
                    }
                    let kind = match (kind, first.word_shading_pattern.is_some()) {
                        (Some(kind), _) => kind,
                        (None, false) => "clear",
                        _ => return None,
                    };
                    WORD_SHADING_PATTERNS
                        .iter()
                        .find(|(_, code)| *code == kind)
                        .map(|(label, _)| *label)
                });
                groups = groups
                    .push(group(
                        "段落前後 / 行間",
                        row![
                            column![
                                row![
                                    text("前").size(10),
                                    text_input(
                                        self.paragraph_spacing_units[0],
                                        &self.paragraph_before
                                    )
                                    .size(11)
                                    .padding(3)
                                    .width(52)
                                    .on_input_maybe(
                                        (self.paragraph_spacing_units[0] != "自動")
                                            .then_some(Message::ParagraphBeforeDraft)
                                    )
                                    .on_submit(Message::ApplyParagraphSpacing),
                                    pick_list(
                                        ["pt", "行", "自動"],
                                        Some(self.paragraph_spacing_units[0]),
                                        |unit| Message::ParagraphSpacingUnit(0, unit)
                                    )
                                    .text_size(10)
                                    .padding(3)
                                    .width(58),
                                    text("後").size(10),
                                    text_input(
                                        self.paragraph_spacing_units[1],
                                        &self.paragraph_after
                                    )
                                    .size(11)
                                    .padding(3)
                                    .width(52)
                                    .on_input_maybe(
                                        (self.paragraph_spacing_units[1] != "自動")
                                            .then_some(Message::ParagraphAfterDraft)
                                    )
                                    .on_submit(Message::ApplyParagraphSpacing),
                                    pick_list(
                                        ["pt", "行", "自動"],
                                        Some(self.paragraph_spacing_units[1]),
                                        |unit| Message::ParagraphSpacingUnit(1, unit)
                                    )
                                    .text_size(10)
                                    .padding(3)
                                    .width(58),
                                ]
                                .spacing(4)
                                .align_y(iced::Alignment::Center),
                                row![
                                    pick_list(
                                        ["1行", "1.5行", "2行", "倍数", "固定 pt", "最小 pt"],
                                        Some(self.paragraph_rule),
                                        Message::ParagraphLineRule
                                    )
                                    .text_size(11)
                                    .padding(3)
                                    .width(90),
                                    text_input("行間", &self.paragraph_line)
                                        .size(11)
                                        .padding(3)
                                        .width(58)
                                        .on_input(Message::ParagraphLineDraft)
                                        .on_submit(Message::ApplyParagraphSpacing)
                                ]
                                .spacing(4)
                            ]
                            .spacing(4),
                            command(Save, "適用", Message::ApplyParagraphSpacing),
                            hint(
                                command_toggle(
                                    SheetHeadings,
                                    "行グリッド",
                                    snap_to_grid
                                        .filter(|_| !self.doc().read_only)
                                        .map(|snap| Message::ParagraphSnapToGrid(!snap)),
                                    snap_to_grid == Some(true),
                                ),
                                "選択した段落をセクションの行グリッドに合わせます。",
                            ),
                            hint(
                                command_toggle(
                                    AlignJustify,
                                    "文字揃え",
                                    (!self.doc().read_only && self.word_text_selection().is_some())
                                        .then_some(Message::WordCharacterSnapToGrid(true)),
                                    false,
                                ),
                                "選択した文字をセクションの文字グリッドに合わせます。",
                            ),
                            hint(
                                command_toggle(
                                    AlignLeft,
                                    "文字解除",
                                    (!self.doc().read_only && self.word_text_selection().is_some())
                                        .then_some(Message::WordCharacterSnapToGrid(false)),
                                    false,
                                ),
                                "選択した文字をセクションの文字グリッドから外します。",
                            ),
                        ]
                        .spacing(5),
                    ))
                    .push(separator())
                    .push(group(
                        "インデント",
                        row![
                            column![
                                row![
                                    text("左").size(10),
                                    text_input("pt", &self.paragraph_left)
                                        .size(11)
                                        .padding(3)
                                        .width(48)
                                        .on_input(|v| Message::ParagraphIndentDraft(false, v))
                                        .on_submit(Message::ApplyParagraphIndent)
                                ]
                                .spacing(4),
                                row![
                                    text("右").size(10),
                                    text_input("pt", &self.paragraph_right)
                                        .size(11)
                                        .padding(3)
                                        .width(48)
                                        .on_input(|v| Message::ParagraphIndentDraft(true, v))
                                        .on_submit(Message::ApplyParagraphIndent)
                                ]
                                .spacing(4)
                            ]
                            .spacing(4),
                            column![
                                row![
                                    text("先頭").size(10),
                                    text_input("pt", &self.paragraph_first)
                                        .size(11)
                                        .padding(3)
                                        .width(48)
                                        .on_input(Message::ParagraphFirstIndentDraft)
                                        .on_submit(Message::ApplyParagraphIndent)
                                ]
                                .spacing(4),
                                pick_list(
                                    ["pt", "文字"],
                                    Some(self.paragraph_indent_unit),
                                    Message::ParagraphIndentUnit
                                )
                                .text_size(10)
                                .padding(2)
                                .width(78)
                            ]
                            .spacing(4),
                            command(Save, "適用", Message::ApplyParagraphIndent)
                        ]
                        .spacing(4),
                    ))
                    .push(separator())
                    .push(group(
                        "段落背景",
                        row![
                            text_input("混在・模様", &self.paragraph_shading_draft)
                                .size(10)
                                .padding(3)
                                .width(100)
                                .on_input(Message::ParagraphShadingDraft)
                                .on_submit(Message::ApplyParagraphShading),
                            command(Fill, "適用", Message::ApplyParagraphShading),
                            pick_list(
                                WORD_SHADING_PATTERNS.map(|(label, _)| label),
                                selected_pattern,
                                |label| Message::ParagraphShadingPattern(
                                    WORD_SHADING_PATTERNS
                                        .iter()
                                        .find(|(name, _)| *name == label)
                                        .unwrap()
                                        .1
                                ),
                            )
                            .placeholder("模様混在")
                            .width(105)
                            .text_size(10)
                            .padding(3),
                            column![
                                text("模様色").size(8),
                                text_input("#RRGGBB", &self.paragraph_pattern_color_draft)
                                    .size(10)
                                    .padding(3)
                                    .width(79)
                                    .on_input(Message::ParagraphPatternColorDraft)
                                    .on_submit(Message::ApplyParagraphPatternColor),
                            ]
                            .align_x(iced::Alignment::Center),
                        ]
                        .spacing(3)
                        .align_y(iced::Alignment::Center),
                    ))
                    .push(separator())
                    .push(group(
                        "段落罫線",
                        row![
                            command(
                                OuterBorders,
                                "外枠",
                                Message::ParagraphBorders(ParagraphBorderPreset::Box)
                            ),
                            command(
                                BottomBorder,
                                "下罫線",
                                Message::ParagraphBorders(ParagraphBorderPreset::Bottom)
                            ),
                            command(
                                BetweenBorder,
                                "段落間",
                                Message::ParagraphBorders(ParagraphBorderPreset::Between)
                            ),
                            command_toggle(
                                InsideBorder,
                                "内側",
                                (!self.doc().read_only
                                    && self.document_paragraph_range().is_some())
                                .then_some(Message::ToggleParagraphBar),
                                self.paragraph_bar_selected(),
                            ),
                            command(
                                NoBorders,
                                "なし",
                                Message::ParagraphBorders(ParagraphBorderPreset::None)
                            ),
                            pick_list(
                                formats::PageBorderLine::PARAGRAPH_STYLES,
                                border_line,
                                Message::ParagraphBorderLine,
                            )
                            .placeholder("線種")
                            .width(82)
                            .text_size(10)
                            .padding(3),
                        ]
                        .spacing(3)
                        .align_y(iced::Alignment::Center),
                    ))
                    .push(separator())
                    .push(group("罫線の詳細", border_details));
            }
            "セルの書式" => {
                if let Content::Sheets(ss) = &self.doc().content {
                    use crate::sheet_edit::Axis;
                    use crate::ui_abi::CellLayoutPicker;
                    let dimensions = ui_runtime::sheet_dimension_spec();
                    let (can_resize, can_apply) = ui_runtime::sheet_dimension_state(
                        self.doc().read_only,
                        self.on_chart_sheet(),
                        self.cell_size_drafts.each_ref().map(Option::is_some),
                    );
                    let resize_allowed = |axis| can_resize && ss[self.sheet].can_format_dimension(axis);
                    let size_field = |axis: Axis, points: Option<f32>| {
                        let can_resize = resize_allowed(axis);
                        let index = usize::from(axis == Axis::Column);
                        let value = points.map(|points| points.to_string());
                        let draft = if let Some(value) = &value {
                            self.cell_size_drafts[index].as_deref().unwrap_or(value)
                        } else {
                            &self.default_size_drafts[index]
                        };
                        row![
                            text(&dimensions.labels[index]).size(dimensions.label_size),
                            text_input("", draft)
                                .size(dimensions.field.text_size)
                                .padding(dimensions.field.padding)
                                .width(dimensions.field.width)
                                .on_input_maybe(can_resize.then_some(move |value| {
                                    if points.is_some() {
                                        Message::CellSizeDraft(axis, value)
                                    } else {
                                        Message::DefaultSizeDraft(axis, value)
                                    }
                                }))
                                .on_submit_maybe(if points.is_some() {
                                    (can_resize && can_apply[index]).then_some(Message::ApplyCellSize(axis))
                                } else {
                                    can_resize.then_some(Message::ApplyDefaultSize(axis))
                                })
                        ]
                        .spacing(dimensions.spacing)
                        .align_y(iced::Alignment::Center)
                    };
                    let sheet = &ss[self.sheet];
                    let (top, left, bottom, right) = self.selected_range();
                    let default = Cell::default().style;
                    let format = self.selection_formatting(sheet, (top, left, bottom, right), &default);
                    let editable = format.is_some() && !self.doc().read_only && !self.on_chart_sheet();
                    let common_code = format.and_then(|format| format.number_format);
                    let mixed_code = format.is_some() && common_code.is_none();
                    let number_code = if self.number_format_draft_dirty {
                        self.number_format_draft.as_str()
                    } else {
                        common_code.unwrap_or("")
                    };
                    let (preview, color) =
                        if common_code.is_none() && !self.number_format_draft_dirty {
                            (String::new(), [30, 48, 58])
                        } else {
                            self.number_format_preview(number_code)
                        };
                    let mut graphemes = unicode_segmentation::UnicodeSegmentation::graphemes(
                        preview.as_str(),
                        true,
                    );
                    let mut preview: String = graphemes.by_ref().take(30).collect();
                    if graphemes.next().is_some() {
                        preview.push('…');
                    }
                    let horizontal = format.and_then(|format| format.horizontal);
                    let horizontal_button = |icon, label, value: &'static str| {
                        let selected = horizontal == Some(value)
                            || (value == "general" && horizontal == Some(""));
                        command_toggle(
                            icon,
                            label,
                            editable.then(|| Message::CellHorizontal(value.into())),
                            selected,
                        )
                    };
                    let placeholder = if format.is_some() { "混在" } else { "—" };
                    let labels = ui_runtime::cell_underline_labels();
                    let underline = format
                        .and_then(|format| format.underline)
                        .and_then(|kind| {
                            crate::ui_abi::CELL_UNDERLINES
                                .iter()
                                .position(|&value| value == kind)
                        })
                        .map(|index| &labels[index]);
                    let underline_control: Element<'_, Message> = if editable {
                        pick_list(labels.as_slice(), underline.cloned(), |label| {
                            Message::CellUnderline(
                                labels
                                    .iter()
                                    .position(|option| option == &label)
                                    .expect("selected a listed underline style"),
                            )
                        })
                        .placeholder(placeholder)
                        .text_size(RIBBON_FIELD_TEXT_SIZE)
                        .padding(RIBBON_FIELD_PADDING)
                        .width(120)
                        .into()
                    } else {
                        text(underline.map_or(placeholder, String::as_str))
                            .size(RIBBON_FIELD_TEXT_SIZE)
                            .into()
                    };
                    let rotation = format.and_then(|format| format.rotation);
                    let degrees = rotation.and_then(ui_runtime::cell_layout_rotation_degrees);
                    let current_angle = degrees.map(|angle| angle.to_string()).unwrap_or_default();
                    let angle = self
                        .cell_rotation_draft
                        .as_deref()
                        .unwrap_or(&current_angle);
                    let angle_spec = &ui_runtime::cell_layout_picker(CellLayoutPicker::Angle).0;
                    let mut angle_input = text_input(&angle_spec.label, angle)
                        .size(angle_spec.text_size)
                        .padding(angle_spec.padding)
                        .width(angle_spec.width);
                    if editable {
                        angle_input = angle_input
                            .on_input(Message::CellRotationDraft)
                            .on_submit(Message::CellRotation(angle.to_owned()));
                    }
                    let fit_label = |label: &str, value: Option<bool>| match (format, value) {
                        (Some(_), None) => format!("{label}（混在）"),
                        _ => label.to_string(),
                    };
                    let dimension_commands = self.dimension_command_mask(sheet, self.selected);
                    let (row, column) = self.selected;
                    let (row, column, last_row, last_column) = sheet
                        .merged_area_at(row, column)
                        .unwrap_or((row, column, row, column));
                    let cell_size = iced::Size::new(
                        sheet.column_span_width(column, last_column + 1) * (4. / 3.),
                        sheet.row_span_height(row, last_row + 1) * (4. / 3.),
                    );
                    let cell = sheet
                        .display_cell(row, column)
                        .cloned()
                        .unwrap_or_else(|| sheet.blank_cell(row, column));
                    let source_address = address(row, column);
                    let mut sample_sheet = Box::new(crate::model::Sheet::new(""));
                    sample_sheet.show_gridlines = false;
                    sample_sheet.show_zeros = sheet.show_zeros;
                    sample_sheet.show_formulas = sheet.show_formulas;
                    sample_sheet.extended_sheet_lock = sheet.cells_protected();
                    sample_sheet.right_to_left = sheet.right_to_left;
                    sample_sheet.date_system = sheet.date_system;
                    sample_sheet.cells.insert(address(1, 1), cell);
                    if let Some(bar) = sheet.conditional_bars.get(&source_address) {
                        std::sync::Arc::make_mut(&mut sample_sheet.conditional_bars)
                            .insert(address(1, 1), bar.clone());
                    }
                    if let Some(icon) = sheet.conditional_icons.get(&source_address) {
                        std::sync::Arc::make_mut(&mut sample_sheet.conditional_icons)
                            .insert(address(1, 1), *icon);
                    }
                    let sample = canvas(SheetCellSample::Formatted {
                        sheet: sample_sheet,
                        cell_size,
                        document_language: self.doc().package.as_deref()
                            .and_then(formats::Package::document_language),
                    })
                    .width(144)
                    .height(44);
                    let vertical = ui_runtime::cell_layout_picker(CellLayoutPicker::Vertical);
                    let indent = ui_runtime::cell_layout_picker(CellLayoutPicker::Indent);
                    let indent_selection = format
                        .and_then(|format| format.indent)
                        .map(|level| level.to_string());
                    let reading = ui_runtime::cell_layout_picker(CellLayoutPicker::ReadingOrder);
                    let rotation_picker =
                        ui_runtime::cell_layout_picker(CellLayoutPicker::Rotation);
                    let vertical_selection =
                        format.and_then(|format| format.vertical).map(|value| {
                            let index = match value {
                                "top" => 0,
                                "center" => 1,
                                "justify" => 3,
                                "distributed" => 4,
                                _ => 2,
                            };
                            vertical.1[index].clone()
                        });
                    let reading_selection = format
                        .and_then(|format| format.reading_order)
                        .map(|order| reading.1[order as usize].clone());
                    let rotation_selection = if rotation == Some(255) {
                        rotation_picker.1.last().cloned()
                    } else {
                        degrees.map(|angle| format!("{angle}°"))
                    };
                    groups = groups
                        .push(group(
                            "横位置",
                            row![
                                horizontal_button(AlignLeft, "左揃え", "left"),
                                horizontal_button(AlignCenter, "中央", "center"),
                                horizontal_button(AlignRight, "右揃え", "right"),
                                horizontal_button(AlignLeft, "標準", "general"),
                                horizontal_button(AlignJustify, "両端揃え", "justify"),
                                horizontal_button(AlignJustify, "均等割付", "distributed"),
                                horizontal_button(AlignCenter, "範囲中央", "centerContinuous"),
                                horizontal_button(Copy, "繰り返し", "fill")
                            ]
                            .spacing(2),
                        ))
                        .push(separator())
                        .push(group(
                            &indent.0.label,
                            cell_layout_picker_control(
                                indent,
                                indent_selection,
                                placeholder,
                                editable,
                                |label| Message::CellIndent(label.parse().expect("listed indent")),
                            ),
                        ))
                        .push(separator())
                        .push(group(
                            &vertical.0.label,
                            cell_layout_picker_control(
                                vertical, vertical_selection, placeholder, editable,
                                Message::CellVertical,
                            ),
                        ))
                        .push(separator())
                        .push(group(
                            &reading.0.label,
                            cell_layout_picker_control(
                                reading, reading_selection, placeholder, editable,
                                |label| {
                                    let index = reading.1.iter().position(|choice| choice == &label)
                                        .expect("selected a listed reading order");
                                    Message::CellReadingOrder(CellReadingOrder::from_code(index as u8))
                                },
                            ),
                        ))
                        .push(separator())
                        .push(group(
                            "アクティブセル",
                            container(sample).style(|_| container::Style {
                                background: Some(Color::WHITE.into()),
                                border: iced::Border {
                                    color: Color::from_rgb8(195, 208, 201),
                                    width: 1.,
                                    ..Default::default()
                                },
                                ..Default::default()
                            }),
                        ))
                        .push(separator())
                        .push(group("下線", underline_control))
                        .push(separator())
                        .push(self.cell_fill_controls(format))
                        .push(separator())
                        .push(group(
                            "ユーザー定義の表示形式",
                            row![
                                column![
                                    text_input(
                                        if mixed_code {
                                            "混在"
                                        } else {
                                            "表示形式コード"
                                        },
                                        number_code
                                    )
                                    .id("number-format-code")
                                    .on_input_maybe(editable.then_some(Message::NumberFormatDraft))
                                    .on_submit_maybe(
                                        (editable && self.number_format_draft_dirty)
                                            .then_some(Message::ApplyNumberFormat)
                                    )
                                    .size(RIBBON_FIELD_TEXT_SIZE)
                                    .padding(RIBBON_FIELD_PADDING)
                                    .width(245),
                                    container(
                                        text(preview)
                                            .size(13)
                                            .line_height(widget::text::LineHeight::Absolute(16.into()))
                                            .color(Color::from_rgb8(color[0], color[1], color[2]))
                                    )
                                    .padding(1)
                                    .height(34)
                                    .clip(true)
                                    .style(move |_| {
                                        container::Style::default().background(
                                            if color.iter().map(|c| *c as u32).sum::<u32>() > 600 {
                                                Color::from_rgb8(60, 65, 70)
                                            } else {
                                                Color::TRANSPARENT
                                            },
                                        )
                                    })
                                ]
                                .spacing(5)
                                .width(245),
                                row![
                                    compact_toggle(
                                        Save,
                                        "適用",
                                        (editable && self.number_format_draft_dirty)
                                            .then_some(Message::ApplyNumberFormat),
                                        false
                                    ),
                                    compact_toggle(
                                        Undo,
                                        "入力を戻す",
                                        self.number_format_draft_dirty
                                            .then_some(Message::ResetNumberFormat),
                                        false
                                    )
                                ]
                                .spacing(4)
                            ]
                            .spacing(5),
                        ))
                        .push(separator())
                        .push(group(
                            "文字の収め方",
                            column![
                                checkbox(format.and_then(|format| format.wrap).unwrap_or(false))
                                    .width(Length::Fill)
                                    .label(fit_label(
                                        "折り返して全体を表示",
                                        format.and_then(|format| format.wrap)
                                    ))
                                    .text_size(11)
                                    .size(14)
                                    .on_toggle_maybe(editable.then_some(Message::CellWrap)),
                                checkbox(
                                    format
                                        .and_then(|format| format.shrink_setting)
                                        .unwrap_or(false)
                                )
                                .width(Length::Fill)
                                .label(fit_label(
                                    "縮小して全体を表示",
                                    format.and_then(|format| format.shrink_setting)
                                ))
                                .text_size(11)
                                .size(14)
                                .on_toggle_maybe(editable.then_some(Message::CellShrink)),
                                checkbox(
                                    format
                                        .and_then(|format| format.justify_last_line)
                                        .unwrap_or(false)
                                )
                                .width(Length::Fill)
                                .label(fit_label(
                                    "最終行も両端に揃える",
                                    format.and_then(|format| format.justify_last_line)
                                ))
                                .text_size(11)
                                .size(14)
                                .on_toggle_maybe(
                                    (editable
                                        && matches!(horizontal, Some("justify" | "distributed")))
                                    .then_some(Message::CellJustifyLastLine)
                                )
                            ]
                            .spacing(3)
                            .width(184),
                        ))
                        .push(separator())
                        .push(group(
                            "罫線",
                            row![
                                column![]
                                    .extend(cell_border_fields(
                                        &self.border_style,
                                        &self.border_color
                                    ))
                                    .spacing(4)
                            ]
                            .extend(cell_border_commands())
                            .spacing(2),
                        ))
                        .push(separator())
                        .push(group(
                            &rotation_picker.0.label,
                            row![
                                cell_layout_picker_control(
                                    rotation_picker, rotation_selection, placeholder, editable,
                                    Message::CellRotation,
                                ),
                                angle_input,
                                text("°").size(RIBBON_FIELD_TEXT_SIZE)
                            ]
                            .spacing(5)
                            .align_y(iced::Alignment::Center),
                        ))
                        .push(separator())
                        .push(group(
                            &dimensions.group,
                            row![
                                column![
                                    size_field(
                                        Axis::Column,
                                        Some(
                                            sheet
                                                .widths
                                                .get(&self.selected.1)
                                                .copied()
                                                .unwrap_or(sheet.default_column_width)
                                        ),
                                    ),
                                    size_field(
                                        Axis::Row,
                                        Some(
                                            sheet
                                                .heights
                                                .get(&self.selected.0)
                                                .copied()
                                                .unwrap_or(sheet.default_row_height)
                                        ),
                                    )
                                ]
                                .spacing(2),
                                command_toggle(
                                    AutoFit,
                                    &dimensions.autofit[0],
                                    resize_allowed(Axis::Row).then_some(Message::AutoFitRows),
                                    false
                                ),
                                command_toggle(
                                    AutoFitWidth,
                                    &dimensions.autofit[1],
                                    resize_allowed(Axis::Column).then_some(Message::AutoFitColumns),
                                    false
                                )
                            ]
                            .spacing(4)
                            .align_y(iced::Alignment::Center),
                        ))
                        .push(separator())
                        .push(group(
                            &dimensions.defaults,
                            column![size_field(Axis::Row, None), size_field(Axis::Column, None),]
                                .spacing(2),
                        ))
                        .push(separator())
                        .push(group(
                            "行・列",
                            row![]
                                .spacing(4)
                                .extend(ui_runtime::dimension_groups().iter().map(|items| {
                                    use crate::ui_abi::DimensionCommand::*;
                                    column![]
                                        .extend(items.iter().map(|&item| {
                                            let message = match item {
                                                InsertRows => Message::EditRows(false),
                                                FormulaRows => Message::InsertWithFormulas(Axis::Row),
                                                FormulaColumns => Message::InsertWithFormulas(Axis::Column),
                                                DeleteRows => Message::EditRows(true),
                                                InsertColumns => Message::EditColumns(false),
                                                DeleteColumns => Message::EditColumns(true),
                                                GroupRows => {
                                                    Message::SetDimensionGroup(Axis::Row, true)
                                                }
                                                UngroupRows => {
                                                    Message::SetDimensionGroup(Axis::Row, false)
                                                }
                                                GroupColumns => {
                                                    Message::SetDimensionGroup(Axis::Column, true)
                                                }
                                                UngroupColumns => {
                                                    Message::SetDimensionGroup(Axis::Column, false)
                                                }
                                                ToggleRows => {
                                                    Message::ToggleDimensionGroup(Axis::Row, None)
                                                }
                                                ToggleColumns => Message::ToggleDimensionGroup(
                                                    Axis::Column,
                                                    None,
                                                ),
                                                HideRows => {
                                                    Message::SetDimensionHidden(Axis::Row, true)
                                                }
                                                ShowRows => {
                                                    Message::SetDimensionHidden(Axis::Row, false)
                                                }
                                                HideColumns => {
                                                    Message::SetDimensionHidden(Axis::Column, true)
                                                }
                                                ShowColumns => {
                                                    Message::SetDimensionHidden(Axis::Column, false)
                                                }
                                            };
                                            let spec = ui_runtime::dimension_button(item);
                                            hint(
                                                described_command(
                                                    spec,
                                                    (dimension_commands & (1 << item as u8) != 0)
                                                        .then_some(message),
                                                )
                                                .style(|_, status| command_style(status, false)),
                                                match item {
                                                    FormulaRows => "直上の行の数式と書式を引き継いで行を挿入",
                                                    FormulaColumns => "左隣の列の数式と書式を引き継いで列を挿入",
                                                    _ => &spec.label,
                                                },
                                            )
                                        }))
                                        .into()
                                })),
                        ));
                }
            }
            "条件付き書式" => {
                if let Content::Sheets(ss) = &self.doc().content {
                    let order = extended_bar::rule_order(&ss[self.sheet]);
                    let choices = order
                        .iter()
                        .enumerate()
                        .map(|(i, (_, r))| {
                            format!(
                                "{}: {} · {}",
                                i + 1,
                                r.range,
                                match r.kind.as_str() {
                                    "cellIs" => "セルの値",
                                    "expression" => "数式",
                                    "containsText" => "文字を含む",
                                    "notContainsText" => "文字を含まない",
                                    "beginsWith" => "先頭の文字",
                                    "endsWith" => "末尾の文字",
                                    "duplicateValues" => "重複値",
                                    "uniqueValues" => "一意の値",
                                    "containsBlanks" => "空白",
                                    "notContainsBlanks" => "空白以外",
                                    "containsErrors" => "エラー値",
                                    "notContainsErrors" => "エラー値以外",
                                    "top10" =>
                                        if r.bottom {
                                            "下位の値"
                                        } else {
                                            "上位の値"
                                        },
                                    "aboveAverage" =>
                                        if r.std_dev != 0 {
                                            if r.above_average {
                                                "標準偏差より上"
                                            } else {
                                                "標準偏差より下"
                                            }
                                        } else if r.equal_average {
                                            if r.above_average {
                                                "平均以上"
                                            } else {
                                                "平均以下"
                                            }
                                        } else if r.above_average {
                                            "平均より上"
                                        } else {
                                            "平均より下"
                                        },
                                    "colorScale" => "カラースケール",
                                    "dataBar" if r.extended_data_bar.is_some() => "拡張データバー",
                                    "dataBar" => "データバー",
                                    "iconSet" => "アイコンセット",
                                    _ => "その他の条件",
                                }
                            )
                        })
                        .collect::<Vec<_>>();
                    let selected = self
                        .conditional_selected
                        .and_then(|index| order.iter().position(|&(i, _)| i == index))
                        .and_then(|i| choices.get(i))
                        .cloned();
                    let mut visual_controls = row![].spacing(6);
                    let path_gradient =
                        self.conditional_fill_pattern == CellFillChoice::PathGradient;
                    let icon_set = self.conditional_kind == "アイコンセット";
                    let extended_bar = self.conditional_kind == "拡張データバー";
                    let rule_selected = selected.is_some() && !self.doc().read_only;
                    let gradient = matches!(
                        self.conditional_fill_pattern,
                        CellFillChoice::Gradient | CellFillChoice::PathGradient
                    ) && !icon_set
                        && !extended_bar
                        && !matches!(
                            self.conditional_kind.as_str(),
                            "2色スケール" | "3色スケール" | "データバー"
                        );
                    if gradient {
                        visual_controls = visual_controls.push(group(
                            "グラデーション",
                            column![
                                if path_gradient {
                                    row![
                                        text("左・上・右・下 %").size(9),
                                        text_input("25,25,75,75", &self.conditional_gradient_path)
                                            .on_input(Message::ConditionalGradientPath)
                                            .size(10)
                                            .padding(3)
                                            .width(85),
                                    ]
                                    .spacing(4)
                                } else {
                                    row![
                                        text("角度 °").size(9),
                                        text_input("0", &self.conditional_gradient_angle)
                                            .on_input(Message::ConditionalGradientAngle)
                                            .size(10)
                                            .padding(3)
                                            .width(50),
                                    ]
                                    .spacing(4)
                                },
                                text_input("中間色 50%:#RRGGBB", &self.conditional_gradient_stops)
                                    .on_input(Message::ConditionalGradientStops)
                                    .size(10)
                                    .padding(3)
                                    .width(142),
                            ]
                            .spacing(4),
                        ));
                    }
                    if matches!(
                        self.conditional_kind.as_str(),
                        "2色スケール" | "3色スケール" | "データバー"
                    ) {
                        for i in [0usize, 1, 2] {
                            if i == 1 && self.conditional_kind != "3色スケール" {
                                continue;
                            }
                            let t = &self.conditional_thresholds[i];
                            let label = match t.kind.as_str() {
                                "min" => "最小値",
                                "max" => "最大値",
                                "num" => "数値",
                                "percent" => "割合",
                                "percentile" => "パーセンタイル",
                                "formula" => "数式",
                                _ => "未対応",
                            };
                            let automatic = matches!(t.kind.as_str(), "min" | "max");
                            let input = text_input(
                                if automatic { "自動" } else { "値・数式" },
                                if automatic { "" } else { &t.value },
                            )
                            .size(11)
                            .padding(3)
                            .width(65);
                            let input = if automatic {
                                input
                            } else {
                                input.on_input(move |v| Message::ConditionalThreshold(i, false, v))
                            };
                            let mut fields = row![input].spacing(3);
                            if self.conditional_kind != "データバー" && i > 0 {
                                fields = fields.push(
                                    text_input(
                                        "#RRGGBB",
                                        if i == 1 {
                                            &self.conditional_mid_color
                                        } else {
                                            &self.conditional_end_color
                                        },
                                    )
                                    .on_input(move |v| Message::ConditionalScaleColor(i == 1, v))
                                    .size(11)
                                    .padding(3)
                                    .width(80),
                                );
                            }
                            visual_controls = visual_controls.push(group(
                                match i {
                                    0 => "最小しきい値",
                                    1 => "中間しきい値",
                                    _ => "最大しきい値",
                                },
                                column![
                                    pick_list(
                                        vec![
                                            "最小値".to_string(),
                                            "最大値".into(),
                                            "数値".into(),
                                            "割合".into(),
                                            "パーセンタイル".into(),
                                            "数式".into()
                                        ],
                                        Some(label.to_string()),
                                        move |v| Message::ConditionalThreshold(i, true, v)
                                    )
                                    .text_size(11)
                                    .padding(3)
                                    .width(
                                        if i > 0 && self.conditional_kind != "データバー" {
                                            148
                                        } else {
                                            110
                                        }
                                    ),
                                    fields
                                ]
                                .spacing(4),
                            ));
                        }
                        if self.conditional_kind == "データバー" {
                            visual_controls = visual_controls.push(group(
                                "バーの表示",
                                column![
                                    checkbox(self.conditional_show_value)
                                        .label("セルの値も表示")
                                        .size(13)
                                        .text_size(10)
                                        .on_toggle(Message::ConditionalShowValue),
                                    row![
                                        text("最短/最長 %").size(9),
                                        text_input("10", &self.conditional_min_length)
                                            .on_input(|v| Message::ConditionalBarLength(false, v))
                                            .size(11)
                                            .padding(3)
                                            .width(35),
                                        text_input("90", &self.conditional_max_length)
                                            .on_input(|v| Message::ConditionalBarLength(true, v))
                                            .size(11)
                                            .padding(3)
                                            .width(35)
                                    ]
                                    .spacing(4)
                                ]
                                .spacing(5),
                            ));
                        }
                    }
                    if !icon_set
                        && !extended_bar
                        && !matches!(
                            self.conditional_kind.as_str(),
                            "2色スケール" | "3色スケール" | "データバー"
                        )
                    {
                        let mut body = column![
                            pick_list(
                                vec![
                                    "保持".to_string(),
                                    "四辺".into(),
                                    "左".into(),
                                    "右".into(),
                                    "上".into(),
                                    "下".into(),
                                    "右下がり斜線".into(),
                                    "右上がり斜線".into(),
                                    "両斜線".into(),
                                    "四辺の色のみ".into(),
                                    "基本辺の条件を解除".into()
                                ],
                                Some(self.conditional_border_mode.clone()),
                                Message::ConditionalBorderMode
                            )
                            .text_size(10)
                            .padding(3)
                            .width(175),
                            checkbox(self.conditional_outline_borders)
                                .label("外枠だけ（XLS）")
                                .text_size(10)
                                .size(13)
                                .on_toggle(Message::ConditionalOutlineBorders)
                        ]
                        .spacing(4);
                        if !matches!(
                            self.conditional_border_mode.as_str(),
                            "保持" | "基本辺の条件を解除"
                        ) {
                            body = body.push(
                                row![
                                    pick_list(
                                        vec![
                                            "実線（細）".to_string(),
                                            "実線（中）".into(),
                                            "実線（太）".into(),
                                            "二重線".into(),
                                            "破線".into(),
                                            "点線".into(),
                                            "一点鎖線".into(),
                                            "線なし".into()
                                        ],
                                        Some(self.conditional_border_style.clone()),
                                        Message::ConditionalBorderStyle
                                    )
                                    .text_size(10)
                                    .padding(3)
                                    .width(95),
                                    text_input("#RRGGBB", &self.conditional_border_color)
                                        .on_input(Message::ConditionalBorderColor)
                                        .size(10)
                                        .padding(3)
                                        .width(76)
                                ]
                                .spacing(4),
                            );
                        } else {
                            body = body.push(
                                text(if self.conditional_border_mode == "保持" {
                                    "現在の罫線条件を保つ"
                                } else {
                                    "通常のセル罫線に戻す"
                                })
                                .size(9),
                            );
                        }
                        visual_controls = visual_controls.push(group("条件の罫線", body));
                        let font_flags = row![].spacing(4).extend(
                            ["太字", "斜体", "取消線"].into_iter().enumerate().map(
                                |(index, label)| {
                                    column![
                                        text(label).size(9),
                                        pick_list(
                                            ConditionalFontToggle::ALL,
                                            Some(ConditionalFontToggle::from_value(
                                                self.conditional_font_toggles[index]
                                            )),
                                            move |value| Message::ConditionalFontToggle(
                                                index, value
                                            ),
                                        )
                                        .text_size(10)
                                        .padding(3)
                                        .width(70),
                                    ]
                                    .spacing(2)
                                    .into()
                                },
                            ),
                        );
                        let underline = CONDITIONAL_UNDERLINES
                            .iter()
                            .find(|(_, value)| *value == self.conditional_font_underline.as_deref())
                            .map(|(label, _)| (*label).to_owned());
                        visual_controls = visual_controls.push(group(
                            "条件の文字書式",
                            column![
                                font_flags,
                                row![
                                    text("下線").size(9),
                                    pick_list(
                                        CONDITIONAL_UNDERLINES.map(|(label, _)| label.to_owned()),
                                        underline,
                                        Message::ConditionalFontUnderline,
                                    )
                                    .text_size(10)
                                    .padding(3)
                                    .width(77),
                                    text_input("文字色 #RRGGBB", &self.conditional_font_color)
                                        .on_input(Message::ConditionalFontColor)
                                        .size(10)
                                        .padding(3)
                                        .width(105),
                                ]
                                .spacing(4)
                                .align_y(iced::Alignment::Center),
                            ]
                            .spacing(3),
                        ));
                        visual_controls = visual_controls.push(group(
                            "条件の表示形式",
                            hint(
                                text_input("空欄で変更なし", &self.conditional_number_format)
                                    .on_input(Message::ConditionalNumberFormat)
                                    .size(11)
                                    .padding(3)
                                    .width(130),
                                "例 0.00、0.0%、0.0\" 個\"。ルールの追加または更新で適用します。",
                            ),
                        ));
                    }
                    if icon_set {
                        visual_controls = visual_controls.push(self.icon_set_controls());
                    }
                    if extended_bar {
                        visual_controls = visual_controls.push(self.extended_bar_controls());
                    }
                    let condition_value: Element<'_, Message> = if matches!(
                        self.conditional_kind.as_str(),
                        "2色スケール"
                            | "3色スケール"
                            | "データバー"
                            | "アイコンセット"
                            | "拡張データバー"
                    ) {
                        text("数値に応じて可視化").size(10).into()
                    } else if matches!(
                        self.conditional_kind.as_str(),
                        "平均より上" | "平均以上" | "平均より下" | "平均以下"
                    ) {
                        text("範囲内の数値を比較").size(10).into()
                    } else if matches!(
                        self.conditional_kind.as_str(),
                        "空白" | "空白以外" | "エラー値" | "エラー値以外"
                    ) {
                        widget::Space::new().into()
                    } else if matches!(
                        self.conditional_kind.as_str(),
                        "指定値の間" | "指定値の間にない"
                    ) {
                        row![
                            text_input("値・数式 1", &self.conditional_value)
                                .on_input(Message::ConditionalValue)
                                .size(11)
                                .padding(3)
                                .width(87),
                            text_input("値・数式 2", &self.conditional_second_value)
                                .on_input(Message::ConditionalSecondValue)
                                .size(11)
                                .padding(3)
                                .width(87),
                        ]
                        .spacing(3)
                        .into()
                    } else {
                        text_input(
                            if self.conditional_kind.starts_with("標準偏差") {
                                "標準偏差の倍数"
                            } else {
                                "値・数式・文字・順位"
                            },
                            &self.conditional_value,
                        )
                        .on_input(Message::ConditionalValue)
                        .size(11)
                        .padding(3)
                        .width(135)
                        .into()
                    };
                    groups = groups
                        .push(group(
                            "ルール",
                            column![
                                pick_list(choices, selected, Message::ConditionalChoice)
                                    .placeholder("ルールを選択")
                                    .text_size(11)
                                    .padding(4)
                                    .width(195),
                                checkbox(self.conditional_stop)
                                    .label("条件を満たす場合は停止")
                                    .text_size(10)
                                    .size(13)
                                    .on_toggle_maybe(
                                        (!extended_bar).then_some(Message::ConditionalStop)
                                    )
                            ]
                            .spacing(5),
                        ))
                        .push(separator())
                        .push(group(
                            "適用範囲",
                            row![
                                text_input("A1:C10", &self.conditional_range)
                                    .on_input(Message::ConditionalRange)
                                    .size(11)
                                    .padding(4)
                                    .width(100),
                                command(Merge, "選択範囲", Message::ConditionalUseSelection)
                            ]
                            .spacing(3),
                        ))
                        .push(separator())
                        .push(group(
                            "条件",
                            column![
                                pick_list(
                                    vec![
                                        "数値より大きい".to_string(),
                                        "数値より小さい".into(),
                                        "値と等しい".into(),
                                        "値と異なる".into(),
                                        "数値以上".into(),
                                        "数値以下".into(),
                                        "指定値の間".into(),
                                        "指定値の間にない".into(),
                                        "数式".into(),
                                        "文字を含む".into(),
                                        "文字を含まない".into(),
                                        "先頭の文字".into(),
                                        "末尾の文字".into(),
                                        "重複する値".into(),
                                        "一意の値".into(),
                                        "空白".into(),
                                        "空白以外".into(),
                                        "エラー値".into(),
                                        "エラー値以外".into(),
                                        "上位の値".into(),
                                        "平均より上".into(),
                                        "平均以上".into(),
                                        "平均より下".into(),
                                        "平均以下".into(),
                                        "標準偏差より上".into(),
                                        "標準偏差より下".into(),
                                        "2色スケール".into(),
                                        "3色スケール".into(),
                                        "データバー".into(),
                                        "アイコンセット".into(),
                                        "拡張データバー".into()
                                    ],
                                    Some(self.conditional_kind.clone()),
                                    Message::ConditionalKind
                                )
                                .text_size(11)
                                .padding(3)
                                .width(135),
                                condition_value
                            ]
                            .spacing(4),
                        ))
                        .push(separator())
                        .extend((!icon_set && !extended_bar).then(|| {
                            group(
                                if self.conditional_kind == "データバー" {
                                    "バーの色"
                                } else if matches!(
                                    self.conditional_kind.as_str(),
                                    "2色スケール" | "3色スケール"
                                ) {
                                    "最小色"
                                } else if gradient {
                                    "開始色"
                                } else if matches!(
                                    self.conditional_fill_pattern,
                                    CellFillChoice::Stripes(_)
                                ) {
                                    "前景色"
                                } else {
                                    "塗り色"
                                },
                                column![
                                    text_input("#RRGGBB", &self.conditional_color)
                                        .on_input(Message::ConditionalColor)
                                        .size(11)
                                        .padding(4)
                                        .width(90),
                                    text(
                                        if matches!(
                                            self.conditional_kind.as_str(),
                                            "2色スケール" | "3色スケール" | "データバー"
                                        ) {
                                            "指定色で可視化"
                                        } else if gradient {
                                            "詳細は右側"
                                        } else {
                                            "なし：元の塗りを保持"
                                        }
                                    )
                                    .size(9)
                                ]
                                .extend(
                                    (!matches!(
                                        self.conditional_kind.as_str(),
                                        "2色スケール" | "3色スケール" | "データバー"
                                    ))
                                    .then(|| {
                                        pick_list(
                                            CellFillChoice::OPTIONS,
                                            Some(self.conditional_fill_pattern),
                                            Message::ConditionalFillPattern,
                                        )
                                        .text_size(10)
                                        .padding(3)
                                        .width(102)
                                        .into()
                                    }),
                                )
                                .extend(
                                    ((gradient
                                        || matches!(
                                            self.conditional_fill_pattern,
                                            CellFillChoice::Stripes(_)
                                        ))
                                        && !matches!(
                                            self.conditional_kind.as_str(),
                                            "2色スケール" | "3色スケール" | "データバー"
                                        ))
                                    .then(|| {
                                        row![
                                            text(if gradient { "終了色" } else { "背景" }).size(9),
                                            text_input(
                                                "#RRGGBB",
                                                &self.conditional_fill_background
                                            )
                                            .on_input(Message::ConditionalFillBackground)
                                            .size(10)
                                            .padding(3)
                                            .width(66),
                                        ]
                                        .spacing(4)
                                        .into()
                                    }),
                                )
                                .spacing(5),
                            )
                        }))
                        .push(separator())
                        .push(visual_controls)
                        .push(separator())
                        .push(group(
                            "編集",
                            row![
                                command(Add, "新規追加", Message::AddConditional),
                                command(Save, "更新", Message::UpdateConditional),
                                command_toggle(
                                    Remove,
                                    "削除",
                                    rule_selected.then_some(Message::RemoveConditional),
                                    false
                                ),
                                command_toggle(
                                    SortUp,
                                    "優先度 上",
                                    rule_selected.then_some(Message::MoveConditional(true)),
                                    false
                                ),
                                command_toggle(
                                    SortDown,
                                    "優先度 下",
                                    rule_selected.then_some(Message::MoveConditional(false)),
                                    false
                                )
                            ]
                            .spacing(2),
                        ));
                }
            }
            "ページ レイアウト" => {
                let s = self.settings();
                use crate::ui_abi::SectionGroup as G;
                if self.doc().kind() == Kind::Presentation {
                    let mut slide_groups = row![].spacing(8).align_y(iced::Alignment::Center);
                    for item in ui_runtime::ribbon_sections(Kind::Presentation, []) {
                        let control = match item {
                            G::SlideSize => group(
                                "スライド寸法 mm",
                                row![
                                    column![
                                        small_field(
                                            "幅",
                                            &self.slide_width,
                                            Message::SlideWidthDraft,
                                            75.
                                        ),
                                        small_field(
                                            "高さ",
                                            &self.slide_height,
                                            Message::SlideHeightDraft,
                                            75.
                                        )
                                    ]
                                    .spacing(3),
                                    command(Save, "寸法適用", Message::ApplySlideSize),
                                    column![
                                        text("既存図形の座標は維持").size(9),
                                        text("用紙設定とは別").size(9)
                                    ]
                                    .spacing(4)
                                ]
                                .spacing(5),
                            ),
                            G::SlidePaper => {
                                let editable = !self.doc().read_only;
                                let apply = ui_runtime::print_button(PrintButton::PaperDimensions);
                                group(
                                    "スライドの印刷用紙",
                                    row![
                                        column![
                                            print_paper_picker(
                                                s.paper.clone(),
                                                None,
                                                editable,
                                                Message::Paper,
                                            ),
                                            print_checkbox(PrintToggle::Landscape, s.landscape)
                                                .on_toggle_maybe(
                                                    editable.then_some(Message::Landscape)
                                                ),
                                        ]
                                        .spacing(4),
                                        column![
                                            paper_dimension_field(
                                                PrintField::PaperWidth,
                                                &self.paper_width,
                                                editable
                                            ),
                                            paper_dimension_field(
                                                PrintField::PaperHeight,
                                                &self.paper_height,
                                                editable
                                            ),
                                        ]
                                        .spacing(4),
                                        hint(
                                            described_command(
                                                apply,
                                                editable.then_some(Message::ApplyPaperDimensions)
                                            ),
                                            &apply.label,
                                        ),
                                    ]
                                    .spacing(5)
                                    .align_y(iced::Alignment::Center),
                                )
                            }
                            G::SlideMargins => {
                                let editable = !self.doc().read_only;
                                let m = s.page_margins();
                                let uniform =
                                    ([m.right, m.top, m.bottom] == [m.left; 3]).then_some(m.left);
                                let field = |side, item, points| {
                                    let draft = self.margin_drafts[usize::from(side)].as_deref();
                                    margin_side_field(side, item, draft, points, editable)
                                };
                                group(
                                    "余白 pt",
                                    row![
                                        all_margins_field(
                                            editable,
                                            self.all_margins_draft.as_deref(),
                                            uniform
                                        ),
                                        column![
                                            field(0, PrintField::MarginLeft, m.left),
                                            field(1, PrintField::MarginRight, m.right),
                                        ]
                                        .spacing(4),
                                        column![
                                            field(2, PrintField::MarginTop, m.top),
                                            field(3, PrintField::MarginBottom, m.bottom),
                                        ]
                                        .spacing(4),
                                    ]
                                    .spacing(8)
                                    .align_y(iced::Alignment::Center),
                                )
                            }
                            G::SlidePrint => group(
                                &ui_runtime::print_group(PrintGroup::Output).label,
                                row![
                                    slide_output_button(FileCommand::Preview, Message::Preview),
                                    slide_output_button(FileCommand::Print, Message::Print)
                                ]
                                .spacing(3),
                            ),
                            G::SlidePdf => group(
                                "PDF",
                                row![
                                    slide_output_button(FileCommand::SlidePdf, Message::Export),
                                    slide_output_button(
                                        FileCommand::HandoutPdf,
                                        Message::ExportHandout
                                    )
                                ]
                                .spacing(2),
                            ),
                            G::SlideTarget => group("出力対象", self.slide_print_target_controls()),
                            G::SlideHandout => {
                                use crate::ui_abi::SlideHandoutButton as Button;
                                let controls = ui_runtime::slide_handout_controls(
                                    self.doc().read_only,
                                    s.slide_handout,
                                    s.slide_print_frame,
                                    s.slide_print_hidden,
                                    s.slide_print_fit,
                                    s.slide_handout_vertical,
                                    self.doc().slide_right_to_left,
                                );
                                let layouts = ui_runtime::slide_handout_layouts();
                                let layouts = pick_list(
                                    layouts,
                                    layouts
                                        .iter()
                                        .find(|option| option.value == s.slide_handout),
                                    |option| Message::SlideHandout(option.value),
                                )
                                .text_size(controls.text_size)
                                .padding(controls.padding)
                                .width(controls.layout_width);
                                let colors = ui_runtime::slide_handout_colors();
                                let colors = pick_list(
                                    colors,
                                    colors
                                        .iter()
                                        .find(|option| option.value == s.slide_print_color),
                                    |option| Message::SlidePrintColor(option.value),
                                )
                                .text_size(controls.text_size)
                                .padding(controls.padding);
                                group(
                                    "配布資料の配置",
                                    row![layouts]
                                        .extend(controls.buttons().map(
                                            |(item, enabled, selected)| {
                                                let message = match item {
                                                    Button::Frame => {
                                                        Message::SlidePrintFrame(!selected)
                                                    }
                                                    Button::Hidden => {
                                                        Message::SlidePrintHidden(!selected)
                                                    }
                                                    Button::Fit => {
                                                        Message::SlidePrintFit(!selected)
                                                    }
                                                    Button::Vertical => {
                                                        Message::SlideHandoutVertical(!selected)
                                                    }
                                                    Button::RightToLeft => {
                                                        Message::SlideRightToLeft(!selected)
                                                    }
                                                };
                                                let spec = ui_runtime::slide_handout_button(item);
                                                described_command(spec, enabled.then_some(message))
                                                    .style(move |_, status| {
                                                        command_style(status, selected)
                                                    })
                                                    .into()
                                            },
                                        ))
                                        .push(colors)
                                        .spacing(controls.spacing)
                                        .align_y(iced::Alignment::Center),
                                )
                            }
                            _ => unreachable!("presentation layout group"),
                        };
                        slide_groups = slide_groups.push(control);
                        if matches!(
                            item,
                            G::SlideSize | G::SlidePaper | G::SlideMargins | G::SlidePrint
                        ) {
                            slide_groups = slide_groups.push(separator());
                        }
                    }
                    return slide_groups.into();
                }
                if let Some(index) = self.document_paragraph_index() {
                    let interval = formats::word_headers::default_tab_interval(self.doc()).ok();
                    let number = formats::docx::section_page_number(self.doc(), index).ok();
                    let alignment = formats::docx::section_page_alignment(self.doc(), index).ok();
                    let gutter = formats::docx::section_gutter(self.doc(), index).ok();
                    let available = [
                        Some(G::LineNumbers),
                        interval.map(|_| G::TabInterval),
                        Some(G::TabStops),
                        Some(G::SectionBreak),
                        number.map(|_| G::PageNumber),
                        alignment.map(|_| G::PageAlignment),
                        gutter.map(|_| G::Gutter),
                        Some(G::Columns),
                    ]
                    .into_iter()
                    .flatten();
                    for item in ui_runtime::ribbon_sections(Kind::Document, available) {
                        match item {
                            G::LineNumbers => {
                                use formats::docx::LineNumberMode::{
                                    Continuous, Off, Page, Section,
                                };
                                let settings =
                                    formats::docx::section_line_number_settings(self.doc(), index)
                                        .ok()
                                        .flatten();
                                let mode = settings.map_or(Off, |(_, mode, _)| mode);
                                let mut controls = row![
                                    pick_list(
                                        [Off, Continuous, Page, Section],
                                        Some(mode),
                                        Message::SectionLineNumbers
                                    )
                                    .text_size(10)
                                    .padding(4)
                                    .width(120)
                                ]
                                .spacing(5)
                                .align_y(iced::Alignment::Center);
                                if let Some((end, mode, base)) = settings
                                    && mode != Off
                                {
                                    let values = self
                                        .line_number_draft
                                        .as_ref()
                                        .filter(|draft| {
                                            draft.matches(&self.tabs[self.active].id, end, base)
                                        })
                                        .map_or_else(
                                            || base.inputs(),
                                            |draft| draft.inputs.clone(),
                                        );
                                    controls =
                                        controls
                                            .push(
                                                column![
                                                    row![
                                                        small_field(
                                                            "開始",
                                                            &values[0],
                                                            |value| Message::SectionLineNumberDraft(
                                                                0, value
                                                            ),
                                                            54.
                                                        ),
                                                        small_field(
                                                            "間隔",
                                                            &values[1],
                                                            |value| Message::SectionLineNumberDraft(
                                                                1, value
                                                            ),
                                                            48.
                                                        )
                                                    ]
                                                    .spacing(5),
                                                    row![
                                        text("距離 pt").size(10),
                                        text_input("自動", &values[2])
                                            .on_input(|value| Message::SectionLineNumberDraft(
                                                2, value
                                            ))
                                            .on_submit(Message::ApplySectionLineNumberDetails)
                                            .size(11)
                                            .padding(3)
                                            .width(60),
                                    ]
                                                    .spacing(5)
                                                    .align_y(iced::Alignment::Center),
                                                ]
                                                .spacing(3),
                                            )
                                            .push(command(
                                                Save,
                                                "適用",
                                                Message::ApplySectionLineNumberDetails,
                                            ));
                                }
                                groups = groups.push(group("行番号", controls)).push(separator());
                            }
                            G::TabInterval => {
                                let interval = interval.expect("available default tab interval");
                                let current = interval.to_string();
                                let input =
                                    self.word_tab_interval_draft.as_deref().unwrap_or(&current);
                                groups = groups
                                    .push(group(
                                        "既定タブ間隔 pt",
                                        row![
                                            text_input("36", input)
                                                .size(11)
                                                .padding(3)
                                                .width(64)
                                                .on_input(Message::WordTabIntervalDraft)
                                                .on_submit(Message::ApplyWordTabInterval),
                                            command(Save, "適用", Message::ApplyWordTabInterval),
                                        ]
                                        .spacing(3)
                                        .align_y(iced::Alignment::Center),
                                    ))
                                    .push(separator());
                            }
                            G::TabStops => {
                                let mut positions = match &self.doc().content {
                                    Content::Text(paragraphs) => paragraphs[self
                                        .document_paragraph_range()
                                        .unwrap_or(index..index + 1)]
                                    .iter()
                                    .flat_map(|paragraph| &paragraph.format.tabs)
                                    .map(|tab| tab.position)
                                    .collect::<Vec<_>>(),
                                    _ => Vec::new(),
                                };
                                positions.sort_by(f32::total_cmp);
                                positions.dedup();
                                let positions = positions
                                    .into_iter()
                                    .map(|position| position.to_string())
                                    .collect::<Vec<_>>();
                                groups = groups
                                    .push(group(
                                        "段落のタブ位置 pt",
                                        row![
                                            pick_list(
                                                positions,
                                                None::<String>,
                                                Message::WordParagraphTabPosition
                                            )
                                            .placeholder("設定済み")
                                            .text_size(10)
                                            .padding(3)
                                            .width(72),
                                            text_input("位置", &self.word_paragraph_tab_position)
                                                .size(11)
                                                .padding(3)
                                                .width(52)
                                                .on_input(Message::WordParagraphTabPosition)
                                                .on_submit(Message::ApplyWordParagraphTab(false)),
                                            pick_list(
                                                ["左揃え", "中央揃え", "右揃え", "小数点", "縦線"],
                                                Some(self.word_paragraph_tab_alignment),
                                                Message::WordParagraphTabAlignment,
                                            )
                                            .text_size(10)
                                            .padding(3)
                                            .width(76),
                                            pick_list(
                                                ["なし", "点線", "破線", "実線", "太線", "中点"],
                                                Some(self.word_paragraph_tab_leader),
                                                Message::WordParagraphTabLeader,
                                            )
                                            .text_size(10)
                                            .padding(3)
                                            .width(58),
                                            command(
                                                Save,
                                                "適用",
                                                Message::ApplyWordParagraphTab(false)
                                            ),
                                            command(
                                                Remove,
                                                "解除",
                                                Message::ApplyWordParagraphTab(true)
                                            ),
                                        ]
                                        .spacing(3)
                                        .align_y(iced::Alignment::Center),
                                    ))
                                    .push(separator());
                            }
                            G::SectionBreak => {
                                use formats::SectionStart::{
                                    Column, Continuous as SamePage, Even, Next, Odd,
                                };
                                let section_break =
                                    formats::docx::section_break_before(self.doc(), index)
                                        .ok()
                                        .flatten();
                                let mut breaks = row![
                                    pick_list(
                                        [Next, SamePage, Odd, Even, Column],
                                        section_break,
                                        |start| Message::SetWordSectionBreak(Some(start))
                                    )
                                    .placeholder("セクション区切り")
                                    .text_size(10)
                                    .padding(4)
                                    .width(124)
                                ]
                                .spacing(4)
                                .align_y(iced::Alignment::Center);
                                if section_break.is_some() {
                                    breaks = breaks.push(command(
                                        Remove,
                                        "区切り削除",
                                        Message::SetWordSectionBreak(None),
                                    ));
                                }
                                groups = groups
                                    .push(group("現在の段落の前", breaks))
                                    .push(separator());
                            }
                            G::PageNumber => {
                                let (end, start, format) =
                                    number.expect("available section page number");
                                let current =
                                    start.map_or_else(String::new, |start| start.to_string());
                                let value = self
                                    .section_page_number_draft
                                    .as_ref()
                                    .filter(|(draft_end, _)| *draft_end == end)
                                    .map_or(current.as_str(), |(_, value)| value.as_str());
                                groups = groups
                                    .push(group(
                                        "ページ番号",
                                        row![
                                            text_input("通し番号", value)
                                                .size(RIBBON_FIELD_TEXT_SIZE)
                                                .padding(RIBBON_FIELD_PADDING)
                                                .width(96)
                                                .on_input(Message::SectionPageNumberDraft)
                                                .on_submit(Message::ApplySectionPageNumber),
                                            command(Save, "適用", Message::ApplySectionPageNumber),
                                            pick_list(
                                                formats::docx::PageNumberFormat::ALL,
                                                format,
                                                Message::SectionPageNumberFormat,
                                            )
                                            .placeholder("書式")
                                            .text_size(RIBBON_FIELD_TEXT_SIZE)
                                            .padding(RIBBON_FIELD_PADDING)
                                            .style(toolbar_picker)
                                            .width(126),
                                        ]
                                        .spacing(3)
                                        .align_y(iced::Alignment::Center),
                                    ))
                                    .push(separator());
                            }
                            G::PageAlignment => {
                                use formats::PageAlignment::{Bottom, Center, Justify, Top};
                                use formats::PageBorderEdit::{Behind, Display, FromPage, Line};
                                use formats::docx_headers::BorderDisplay::{
                                    All, First, Later, Off,
                                };
                                let alignment = alignment.expect("available section alignment");
                                if let Ok(vertical) =
                                    formats::docx::section_vertical(self.doc(), index)
                                {
                                    groups = groups
                                        .push(group(
                                            "文字の方向",
                                            command_toggle(
                                                IconKind::AlignLeft,
                                                "縦書き",
                                                (!self.doc().read_only)
                                                    .then_some(Message::SectionVertical(!vertical)),
                                                vertical,
                                            ),
                                        ))
                                        .push(separator());
                                }
                                groups = groups
                                    .push(group(
                                        "本文の縦配置",
                                        pick_list(
                                            [Top, Center, Bottom, Justify],
                                            Some(alignment),
                                            Message::SectionPageAlignment,
                                        )
                                        .text_size(10)
                                        .padding(4)
                                        .width(108),
                                    ))
                                    .push(separator());
                                if !self.doc().read_only
                                    && let Ok(borders) = formats::docx::section_page_borders(
                                        self.doc(),
                                        index,
                                        self.page_border_target,
                                    )
                                {
                                    let enabled = borders.display != Off;
                                    let mut controls = row![
                                        pick_list(
                                            [Off, All, First, Later],
                                            Some(borders.display),
                                            |mode| Message::SectionPageBorders(Display(mode)),
                                        )
                                        .text_size(RIBBON_FIELD_TEXT_SIZE)
                                        .padding(RIBBON_FIELD_PADDING)
                                        .width(188),
                                        command_toggle(
                                            IconKind::OuterBorders,
                                            "用紙基準",
                                            enabled.then_some(Message::SectionPageBorders(
                                                FromPage(!borders.from_page)
                                            )),
                                            borders.from_page,
                                        ),
                                        command_toggle(
                                            IconKind::MoveDown,
                                            "背面",
                                            enabled.then_some(Message::SectionPageBorders(Behind(
                                                !borders.behind
                                            ))),
                                            borders.behind,
                                        ),
                                    ];
                                    if enabled {
                                        controls = controls.push(
                                            pick_list(
                                                formats::PageBorderTarget::ALL,
                                                Some(self.page_border_target),
                                                Message::SectionPageBorderTarget,
                                            )
                                            .text_size(RIBBON_FIELD_TEXT_SIZE)
                                            .padding(RIBBON_FIELD_PADDING)
                                            .width(80),
                                        );
                                        if self.page_border_target != formats::PageBorderTarget::All
                                        {
                                            controls = controls.push(command_toggle(
                                                if borders.edge_visible {
                                                    IconKind::Remove
                                                } else {
                                                    IconKind::Add
                                                },
                                                if borders.edge_visible {
                                                    "辺を削除"
                                                } else {
                                                    "辺を追加"
                                                },
                                                Some(Message::SectionPageBorders(
                                                    formats::PageBorderEdit::Edge(
                                                        !borders.edge_visible,
                                                    ),
                                                )),
                                                false,
                                            ));
                                        }
                                    }
                                    if borders.has_lines {
                                        controls = controls.push(
                                            pick_list(
                                                formats::PageBorderLine::PAGE_STYLES,
                                                borders.line,
                                                |style| Message::SectionPageBorders(Line(style)),
                                            )
                                            .placeholder("線種混在")
                                            .text_size(RIBBON_FIELD_TEXT_SIZE)
                                            .padding(RIBBON_FIELD_PADDING)
                                            .width(144),
                                        );
                                        for measure in formats::PageBorderMeasure::ALL {
                                            let current = measure.text(&borders);
                                            let value = self.page_border_measure_drafts
                                                [measure as usize]
                                                .as_ref()
                                                .filter(|draft| {
                                                    draft.matches(
                                                        &self.tabs[self.active].id,
                                                        borders.end,
                                                        &current,
                                                    )
                                                })
                                                .map_or(current.as_str(), |draft| {
                                                    draft.input.as_str()
                                                });
                                            controls = controls.push(
                                                column![
                                                    text(measure.hint()).size(13),
                                                    text_input("混在", value)
                                                        .on_input(move |input| {
                                                            Message::SectionPageBorderMeasureDraft(
                                                                measure, input,
                                                            )
                                                        })
                                                        .on_submit(
                                                            Message::ApplySectionPageBorderMeasure(
                                                                measure
                                                            )
                                                        )
                                                        .width(70)
                                                        .size(RIBBON_FIELD_TEXT_SIZE)
                                                        .padding(RIBBON_FIELD_PADDING)
                                                ]
                                                .align_x(iced::Alignment::Center),
                                            );
                                        }
                                        let current = borders
                                            .color
                                            .map(|color| color.to_string())
                                            .unwrap_or_default();
                                        let value = self
                                            .page_border_color_draft
                                            .as_ref()
                                            .filter(|draft| {
                                                draft.matches(
                                                    &self.tabs[self.active].id,
                                                    borders.end,
                                                    &current,
                                                )
                                            })
                                            .map_or(current.as_str(), |draft| draft.input.as_str());
                                        controls = controls.push(
                                            column![
                                                text("枠線色").size(13),
                                                text_input("混在・テーマ", value)
                                                    .on_input(Message::SectionPageBorderColorDraft)
                                                    .on_submit(Message::ApplySectionPageBorderColor)
                                                    .width(148)
                                                    .size(RIBBON_FIELD_TEXT_SIZE)
                                                    .padding(RIBBON_FIELD_PADDING)
                                            ]
                                            .align_x(iced::Alignment::Center),
                                        );
                                    }
                                    groups = groups
                                        .push(group(
                                            "ページ枠線",
                                            controls.spacing(6).align_y(iced::Alignment::Center),
                                        ))
                                        .push(separator());
                                }
                            }
                            G::Gutter => {
                                use formats::word_headers::BindingLayout::{Facing, Standard, Top};
                                let layout = formats::word_headers::binding_layout(self.doc()).ok();
                                let (end, twips, rtl) = gutter.expect("available section gutter");
                                let current = (f64::from(twips) / 20.).to_string();
                                let input = self
                                    .gutter_draft
                                    .as_ref()
                                    .filter(|draft| {
                                        draft.matches(
                                            &self.tabs[self.active].id,
                                            end,
                                            &twips.to_string(),
                                        )
                                    })
                                    .map_or(current.as_str(), |draft| draft.input.as_str());
                                groups = groups
                                    .push(group(
                                        "綴じ代 (pt)",
                                        row![
                                            text_input("0", input)
                                                .on_input(Message::SectionGutterDraft)
                                                .on_submit(Message::ApplySectionGutter)
                                                .size(11)
                                                .padding([2, 4])
                                                .width(52),
                                            compact(Save, "適用", Message::ApplySectionGutter),
                                            compact_selected(
                                                IconKind::AlignRight,
                                                "右綴じ",
                                                Message::SectionRtlGutter(!rtl),
                                                rtl,
                                            ),
                                            hint(
                                                pick_list(
                                                    [Standard, Top, Facing],
                                                    layout,
                                                    Message::WordBindingLayout,
                                                )
                                                .text_size(10)
                                                .padding([3, 5])
                                                .width(84),
                                                "文書全体の綴じ方と見開き余白",
                                            ),
                                        ]
                                        .spacing(3)
                                        .align_y(iced::Alignment::Center),
                                    ))
                                    .push(separator());
                            }
                            G::Columns => {
                                let character_grid =
                                    formats::docx::section_character_grid(self.doc(), index)
                                        .ok()
                                        .map(|(end, setting)| {
                                            use formats::docx::CharacterGridMode::{
                                                AddSpacing, Snap,
                                            };
                                            let current = character_grid_text(
                                                setting.map(|(_, delta)| delta),
                                            );
                                            let input = self
                                                .character_grid_draft
                                                .as_ref()
                                                .filter(|draft| {
                                                    draft.matches(
                                                        &self.tabs[self.active].id,
                                                        end,
                                                        &format!("{setting:?}"),
                                                    )
                                                })
                                                .map_or(current.as_str(), |draft| {
                                                    draft.input.as_str()
                                                });
                                            group(
                                                "文字グリッド (加算 pt)",
                                                row![
                                                    column![
                                                        pick_list(
                                                            [Snap, AddSpacing],
                                                            setting.map(|(mode, _)| mode),
                                                            Message::SectionCharacterGridMode,
                                                        )
                                                        .placeholder("方式")
                                                        .text_size(10)
                                                        .padding(3)
                                                        .width(100),
                                                        text_input("空欄で解除", input)
                                                            .on_input(
                                                                Message::SectionCharacterGridDraft
                                                            )
                                                            .on_submit(
                                                                Message::ApplySectionCharacterGrid
                                                            )
                                                            .size(11)
                                                            .padding(3)
                                                            .width(80),
                                                    ]
                                                    .spacing(2),
                                                    compact(
                                                        Save,
                                                        "適用",
                                                        Message::ApplySectionCharacterGrid
                                                    ),
                                                ]
                                                .spacing(3)
                                                .align_y(iced::Alignment::Center),
                                            )
                                        });
                                let line_grid = formats::docx::section_line_grid(self.doc(), index)
                                    .ok()
                                    .map(|(end, pitch)| {
                                        let current = (pitch as f64 / 20.).to_string();
                                        let input = self
                                            .line_grid_draft
                                            .as_ref()
                                            .filter(|draft| {
                                                draft.matches(
                                                    &self.tabs[self.active].id,
                                                    end,
                                                    &pitch.to_string(),
                                                )
                                            })
                                            .map_or(current.as_str(), |draft| draft.input.as_str());
                                        group(
                                            "行グリッド (pt)",
                                            row![
                                                column![
                                                    text_input("0", input)
                                                        .on_input(Message::SectionLineGridDraft)
                                                        .on_submit(Message::ApplySectionLineGrid)
                                                        .size(11)
                                                        .padding(3)
                                                        .width(55),
                                                    text("0 で解除").size(9),
                                                ]
                                                .spacing(2),
                                                compact(
                                                    Save,
                                                    "適用",
                                                    Message::ApplySectionLineGrid
                                                ),
                                            ]
                                            .spacing(3)
                                            .align_y(iced::Alignment::Center),
                                        )
                                    });
                                let presets = ["1段", "2段", "3段"];
                                let settings =
                                    formats::docx::section_column_settings(self.doc(), index).ok();
                                let current = settings.as_ref().and_then(|(_, columns)| {
                                    columns
                                        .custom
                                        .is_empty()
                                        .then(|| presets.get(columns.count - 1))
                                        .flatten()
                                        .copied()
                                });
                                let base =
                                    settings.as_ref().map_or_else(String::new, |(_, columns)| {
                                        columns.custom_input()
                                    });
                                let input = settings
                                    .as_ref()
                                    .and_then(|(end, _)| {
                                        self.column_draft.as_ref().filter(|draft| {
                                            draft.matches(&self.tabs[self.active].id, *end, &base)
                                        })
                                    })
                                    .map_or(base.as_str(), |draft| draft.input.as_str());
                                let mut widths = column![
                                    text_input("例 140:24, 160", input)
                                        .on_input(Message::SectionColumnDraft)
                                        .on_submit(Message::ApplySectionCustomColumns)
                                        .size(11)
                                        .padding(3)
                                        .width(130),
                                ]
                                .spacing(2);
                                if let Some((end, gap)) =
                                    settings.as_ref().and_then(|(end, columns)| {
                                        columns.equal_gap_input().map(|gap| (*end, gap))
                                    })
                                {
                                    let value = self
                                        .column_gap_draft
                                        .as_ref()
                                        .filter(|draft| {
                                            draft.matches(&self.tabs[self.active].id, end, &gap)
                                        })
                                        .map_or(gap.as_str(), |draft| draft.input.as_str());
                                    widths = widths.push(
                                        row![
                                            text("間隔 pt").size(9),
                                            text_input("", value)
                                                .on_input(Message::SectionColumnGapDraft)
                                                .on_submit(Message::ApplySectionColumnGap)
                                                .size(10)
                                                .padding(2)
                                                .width(40),
                                            compact(
                                                Save,
                                                "間隔適用",
                                                Message::ApplySectionColumnGap
                                            ),
                                        ]
                                        .spacing(3)
                                        .align_y(iced::Alignment::Center),
                                    );
                                } else {
                                    widths = widths.push(text("段幅:段間隔, 段幅（pt）").size(9));
                                }
                                groups = groups
                                    .push(group(
                                        "段組",
                                        row![
                                            pick_list(presets, current, move |label| {
                                                Message::SectionColumnCount(
                                                    presets
                                                        .iter()
                                                        .position(|preset| *preset == label)
                                                        .unwrap()
                                                        + 1,
                                                )
                                            })
                                            .placeholder("個別指定")
                                            .text_size(10)
                                            .padding(4)
                                            .width(86),
                                            command(
                                                SheetHeadings,
                                                "段区切り",
                                                Message::Editor(text_editor::Action::Edit(
                                                    text_editor::Edit::Paste(std::sync::Arc::new(
                                                        "\u{e}".into()
                                                    ))
                                                )),
                                            ),
                                            widths,
                                            command(
                                                Save,
                                                "段幅適用",
                                                Message::ApplySectionCustomColumns
                                            ),
                                            column![
                                                checkbox(
                                                    settings.as_ref().is_some_and(
                                                        |(_, columns)| columns.separator
                                                    )
                                                )
                                                .label("区切り線")
                                                .size(13)
                                                .text_size(10)
                                                .on_toggle(|value| {
                                                    Message::SectionColumnOptions {
                                                        separator: Some(value),
                                                        right_to_left: None,
                                                    }
                                                }),
                                                checkbox(settings.as_ref().is_some_and(
                                                    |(_, columns)| columns.right_to_left
                                                ))
                                                .label("右から左")
                                                .size(13)
                                                .text_size(10)
                                                .on_toggle(|value| {
                                                    Message::SectionColumnOptions {
                                                        separator: None,
                                                        right_to_left: Some(value),
                                                    }
                                                }),
                                                hint(
                                                    checkbox(
                                                        !formats::word_headers::unbalanced_columns(
                                                            self.doc()
                                                        )
                                                        .unwrap_or(false)
                                                    )
                                                    .label("段を均等に")
                                                    .size(13)
                                                    .text_size(10)
                                                    .on_toggle(|balanced| {
                                                        Message::WordUnbalancedColumns(!balanced)
                                                    }),
                                                    "文書全体で、段組の末尾を均等にそろえます。",
                                                ),
                                            ]
                                            .spacing(3)
                                        ]
                                        .spacing(4)
                                        .align_y(iced::Alignment::Center),
                                    ))
                                    .push(separator())
                                    .extend(line_grid)
                                    .extend(character_grid);
                            }
                            _ => unreachable!("document section layout group"),
                        }
                    }
                    groups = groups.push(group(
                        "文書の互換設定",
                        hint(
                            checkbox(
                                !formats::word_headers::keep_soft_break_ragged(self.doc())
                                    .unwrap_or(false),
                            )
                            .label("明示改行前も両端揃え")
                            .size(13)
                            .text_size(10)
                            .on_toggle_maybe(
                                (!self.doc().read_only).then_some(|enabled: bool| {
                                    Message::WordKeepSoftBreakRagged(!enabled)
                                }),
                            ),
                            "文書全体で、両端揃えの段落を明示改行の前でも右端まで揃えます。",
                        ),
                    ));
                }
                let variants = s.header_footer_variants.as_ref();
                let (header, footer) = match (self.header_variant, variants) {
                    ("先頭", Some(v)) => (v.first_header.as_str(), v.first_footer.as_str()),
                    ("偶数", Some(v)) => v.even_text(s),
                    ("先頭" | "偶数", None) => ("", ""),
                    _ => (s.header.as_str(), s.footer.as_str()),
                };
                let editable = !self.doc().read_only;
                let effective_titles = self.effective_print_title_settings();
                let unsupported_titles = effective_titles.is_err();
                let title_settings = effective_titles.as_deref().unwrap_or(s);
                let whole_break = |column| {
                    self.selected_whole_breaks(column)
                        .map(|selection| selection.missing.is_empty())
                };
                let partial_break = |column| {
                    let spans = if column { &s.partial_column_breaks } else { &s.partial_row_breaks };
                    self.partial_break_at_selection(column).map(|span| {
                        spans.iter().any(|&stored| {
                            stored == span
                                || (!self.is_legacy_xls()
                                    && print_breaks::contains_span(stored, span))
                        })
                    })
                };
                let print_state = ui_runtime::print_button_states(
                    editable,
                    s.fit_width,
                    s.scale,
                    s.unsupported_legacy_print_range.is_none() && s.range != "#REF!",
                    !s.range.is_empty() || s.unsupported_legacy_print_range.is_some(),
                    (
                        [whole_break(false), whole_break(true), partial_break(false), partial_break(true)],
                        s.has_manual_breaks(),
                    ),
                    unsupported_titles,
                );
                let title_editable = print_state(PrintButton::ApplyRepeatTitles).0;
                let print_control = |item, message| {
                    let spec = ui_runtime::print_button(item);
                    let (enabled, selected) = print_state(item);
                    let enabled = enabled && !(matches!(item, PrintButton::LastDataRow | PrintButton::LastDataColumn | PrintButton::ExpandPrintArea)
                        && self.is_legacy_xls());
                    described_command(spec, enabled.then_some(message))
                        .style(move |_, status| command_style(status, selected))
                };
                let print_command = |item, message| {
                    hint(print_control(item, message), &ui_runtime::print_button(item).label)
                };
                let fit_field = |item, value: &str, message: fn(String) -> Message| {
                    let spec = ui_runtime::print_field(item);
                    hint(
                        row![
                            text(&spec.label).size(spec.height),
                            described_print_input(spec, "", value)
                                .on_input_maybe(editable.then_some(message))
                                .on_submit_maybe(editable.then_some(Message::ApplyFitPages)),
                        ]
                        .spacing(5)
                        .align_y(iced::Alignment::Center),
                        &spec.hint,
                    )
                };
                let break_at_selection = |column| {
                    hint(
                        print_control(
                            if column { PrintButton::BreakBeforeColumn } else { PrintButton::BreakBeforeRow },
                            Message::ToggleWholeBreakAtSelection(column),
                        ),
                        "各選択範囲の直前に手動改ページを追加します。すべて設定済みならまとめて解除します。",
                    )
                };
                let partial_at_selection = |column| {
                    hint(
                        print_control(
                            if column { PrintButton::PartialBreakBeforeColumn } else { PrintButton::PartialBreakBeforeRow },
                            Message::TogglePartialBreakAtSelection(column),
                        ),
                        if column {
                            "選択範囲の先頭列の直前を、選択した行の間だけ区切ります。同じ範囲でもう一度押すと解除します。"
                        } else {
                            "選択範囲の先頭行の直前を、選択した列の間だけ区切ります。同じ範囲でもう一度押すと解除します。"
                        },
                    )
                };
                let word_page = self.word_page_settings();
                let mut print_groups = row![].spacing(4).align_y(iced::Alignment::Start);
                for item in ui_runtime::ribbon_print(
                    self.doc().kind(),
                    true,
                    self.on_chart_sheet(),
                    self.ribbon_prioritize_print_titles,
                ) {
                    let spec = ui_runtime::print_group(item);
                    let control: Element<'_, Message> = match item {
                        PrintGroup::PartialBreaks => row![
                                column![
                                    hint(
                                        print_input(PrintField::PartialBreaks, &self.partial_break_input)
                                            .on_input_maybe(editable.then_some(Message::PartialBreakDraft))
                                            .on_submit_maybe(editable.then_some(Message::ApplyPartialBreaks)),
                                        &ui_runtime::print_field(PrintField::PartialBreaks).hint,
                                    ),
                                    text(if s.fit_width {
                                        "ページ数指定中は印刷に反映されません"
                                    } else {
                                        "指定した行の下／列の右で区切る"
                                    }).size(12)
                                ].spacing(3),
                                print_command(PrintButton::ApplyBreaks, Message::ApplyPartialBreaks),
                                partial_at_selection(false),
                                partial_at_selection(true),
                            ].spacing(3).align_y(iced::Alignment::Center).into(),
                        PrintGroup::Setup => {
                            let word = &word_page;
                            let paper = word.as_ref().map_or(s, |(_, _, paper, _)| paper);
                            let margins = paper.page_margins();
                            let all_margins = if word.is_none() {
                                Some(s.margin)
                            } else {
                                ([margins.right, margins.top, margins.bottom] == [margins.left; 3])
                                    .then_some(margins.left)
                            };
                            let margin_draft = self.all_margins_draft.as_deref()
                                .filter(|_| self.margin_draft_section == word.as_ref().map(|(_, ordinal, _, _)| *ordinal));
                            let label = if paper.automatic_paper {
                                Self::automatic_paper_label(&paper.paper, paper.custom_paper)
                            } else if let Some(code) = word.as_ref().and_then(|(_, _, _, code)| *code) {
                                crate::paper::PAPERS.iter()
                                    .find(|(_, candidate, _)| *candidate == code)
                                    .map_or("カスタム", |(name, _, _)| *name)
                                    .to_owned()
                            } else if paper.custom_paper.is_some() {
                                "カスタム".into()
                            } else {
                                paper.paper.clone()
                            };
                            column![
                                column![
                                    print_paper_picker(
                                        label,
                                        self.automatic_paper_choice().map(|(paper, dimensions)| {
                                            Self::automatic_paper_label(&paper, dimensions)
                                        }),
                                        editable,
                                        Message::Paper,
                                    ),
                                    print_checkbox(PrintToggle::Landscape, paper.landscape)
                                        .on_toggle_maybe(editable.then_some(Message::Landscape))
                                ]
                                .spacing(10),
                                row![all_margins_field(
                                    editable,
                                    margin_draft,
                                    all_margins,
                                )]
                                .spacing(8)
                                .extend((self.doc().kind() == Kind::Spreadsheet).then(|| {
                                    print_checkbox(PrintToggle::Monochrome, s.black_and_white)
                                        .on_toggle_maybe(editable.then_some(Message::BlackAndWhite))
                                        .into()
                                }))
                                .extend(
                                    (self.doc().kind() == Kind::Spreadsheet).then(|| print_checkbox(PrintToggle::Draft, s.draft)
                                        .on_toggle_maybe(editable.then_some(Message::DraftPrint))
                                        .into())
                                )
                            ]
                            .spacing(6).into()
                        },
                        PrintGroup::Scale => {
                            let mut controls = row![
                                column![
                                    print_input(PrintField::Scale, &self.scale_draft)
                                        .on_input_maybe(editable.then_some(Message::Scale))
                                        .on_submit_maybe(editable.then_some(Message::ApplyScale)),
                                    text(&ui_runtime::print_field(PrintField::Scale).hint).size(12)
                                ]
                                .spacing(4),
                                print_command(PrintButton::Scale, Message::ApplyScale),
                                print_command(
                                    PrintButton::ActualSize,
                                    Message::PrintActualSize,
                                )
                            ]
                                .spacing(5);
                                if self.doc().kind() == Kind::Spreadsheet && !self.on_chart_sheet() {
                                    for (item, one_page, help) in [
                                        (PrintButton::FitOneWide, false, "横幅を1ページに収めます。縦は必要なページ数に分けます"),
                                        (PrintButton::FitOnePage, true, "印刷範囲の横と縦をそれぞれ1ページに収めます"),
                                    ] {
                                        let selected = s.fit_width
                                            && s.fit_pages.unwrap_or([1, 0]) == [1, u32::from(one_page)];
                                        let action = print_control(item, Message::FitPreset(one_page))
                                            .style(move |_, status| command_style(status, selected));
                                        controls = controls.push(hint(action, help));
                                    }
                                }
                                controls.into()
                            },
                        PrintGroup::PaperSize => {
                            let current = word_page.as_ref()
                                .filter(|(_, ordinal, _, _)| self.paper_draft_section != Some(*ordinal))
                                .map(|(_, _, settings, _)| Self::paper_dimensions_for(settings));
                            let [width, height] = current.as_ref().map_or(
                                [self.paper_width.as_str(), self.paper_height.as_str()],
                                |values| [values[0].as_str(), values[1].as_str()],
                            );
                            row![
                                column![
                                    paper_dimension_field(PrintField::PaperWidth, width, editable),
                                    paper_dimension_field(PrintField::PaperHeight, height, editable)
                                ]
                                .spacing(4),
                                print_command(PrintButton::PaperDimensions, Message::ApplyPaperDimensions)
                            ]
                            .spacing(5).into()
                        },
                        PrintGroup::Margins => {
                            let paragraph = self.document_paragraph_index();
                            let (ordinal, m) = word_page.as_ref()
                                .map(|(_, index, settings, _)| (Some(*index), settings.page_margins()))
                                .unwrap_or_else(|| (None, s.page_margins()));
                            let editable = editable && (paragraph.is_none() || word_page.is_some());
                            let field = |side: u8, item, points: f32| {
                                let draft = self.margin_drafts[usize::from(side)]
                                    .as_deref()
                                    .filter(|_| self.margin_draft_section == ordinal);
                                margin_side_field(side, item, draft, points, editable)
                            };
                            let mut controls = row![
                                column![
                                    field(0, PrintField::MarginLeft, m.left),
                                    field(1, PrintField::MarginRight, m.right)
                                ]
                                .spacing(4),
                                column![
                                    field(2, PrintField::MarginTop, m.top),
                                    field(3, PrintField::MarginBottom, m.bottom)
                                ]
                                .spacing(4),
                                column![
                                    field(4, PrintField::MarginHeader, m.header),
                                    field(5, PrintField::MarginFooter, m.footer)
                                ]
                                .spacing(4)
                            ].spacing(8);
                            if let Some([top, bottom]) = paragraph.and_then(|index| {
                                formats::docx::section_fixed_vertical_margins(self.doc(), index).ok()
                            }) {
                                controls = controls.push(column![
                                    print_checkbox(PrintToggle::FixedTopMargin, top).on_toggle_maybe(
                                        editable.then_some(|fixed| Message::SectionFixedVerticalMargin { bottom: false, fixed })
                                    ),
                                    print_checkbox(PrintToggle::FixedBottomMargin, bottom).on_toggle_maybe(
                                        editable.then_some(|fixed| Message::SectionFixedVerticalMargin { bottom: true, fixed })
                                    )
                                ].spacing(4));
                            }
                            controls.into()
                        },
                        PrintGroup::Range => {
                            let field = if s.unsupported_legacy_print_range.is_some() {
                                PrintField::LegacyRange
                            } else {
                                PrintField::Range
                            };
                            let spec = ui_runtime::print_field(field);
                            let input = print_input(field, &self.print_range_draft)
                                .on_input_maybe(editable.then_some(Message::PrintRange))
                                .on_submit_maybe(editable.then_some(Message::ApplyPrintRange));
                            let input = if spec.hint.is_empty() {
                                input.into()
                            } else {
                                hint(input, &spec.hint)
                            };
                            column![
                                row![
                                    input,
                                    hint(
                                        print_control(PrintButton::LastDataRow, Message::PrintThroughLastRow),
                                        "左端列の最終入力行まで、選択した列幅で印刷します。空欄のみなら先頭行を印刷します（XLSX）。",
                                    ),
                                    hint(
                                        print_control(PrintButton::LastDataColumn, Message::PrintThroughLastColumn),
                                        "先頭行の最終入力列まで、選択した行数で印刷します。空欄のみなら左端列を印刷します（XLSX）。",
                                    ),
                                    hint(
                                        print_control(PrintButton::ExpandPrintArea, Message::ExpandPrintArea),
                                        "選択範囲を残し、左端列の最終入力行と先頭行の最終入力列まで印刷範囲を自動で広げます（XLSX）。",
                                    ),
                                    print_command(PrintButton::ApplySettings, Message::ApplyPrintRange),
                                    hint(
                                        print_command(PrintButton::ExcludeSelectionRange, Message::ExcludeSelectionFromPrintRange),
                                        "現在の印刷範囲から選択したセルを除外します。分割された領域は別ページに印刷されます。",
                                    ),
                                ].spacing(3).align_y(iced::Alignment::Center),
                                row![
                                    print_checkbox(PrintToggle::Fit, s.fit_width)
                                        .on_toggle_maybe(editable.then_some(Message::Fit)),
                                    if s.range == "#REF!" {
                                        hint(
                                            print_command(PrintButton::SelectionRange, Message::UseSelectionAsPrintRange),
                                            "印刷範囲が参照切れです。現在選択しているセル範囲で置き換えます。",
                                        )
                                    } else {
                                        print_command(PrintButton::SelectionRange, Message::UseSelectionAsPrintRange)
                                    },
                                    described_command(
                                        ui_runtime::print_button(PrintButton::AddSelectionRange),
                                        print_state(PrintButton::AddSelectionRange).0.then_some(Message::AddSelectionToPrintRange),
                                    ),
                                    print_command(PrintButton::ClearSelectionRange, Message::ClearPrintRange),
                                ].spacing(3).align_y(iced::Alignment::Center)
                            ]
                            .spacing(5).into()
                        },
                        PrintGroup::FitPages => row![
                                column![
                                    fit_field(PrintField::FitWide, &self.fit_wide, Message::FitWideDraft),
                                    fit_field(PrintField::FitTall, &self.fit_tall, Message::FitTallDraft)
                                ]
                                .spacing(4),
                                print_command(PrintButton::ApplyFitPages, Message::ApplyFitPages)
                            ]
                            .spacing(5).into(),
                        PrintGroup::RowHeadings => column![
                                row![
                                    print_input(PrintField::RepeatRows, self.repeat_title_input(0, title_settings))
                                        .on_input_maybe(title_editable.then_some(Message::RepeatRows))
                                        .on_submit_maybe(title_editable.then_some(Message::ApplyRepeatTitles(false))),
                                    print_command(PrintButton::ApplyRepeatTitles, Message::ApplyRepeatTitles(false)),
                                    hint(
                                        print_control(PrintButton::RepeatSelectedRows, Message::RepeatTitlesFromSelection(false)),
                                        "各選択範囲の行を、印刷ページごとに繰り返す見出しにします。",
                                    ),
                                ]
                                .extend(unsupported_titles.then(|| hint(
                                    print_control(PrintButton::ClearUnsupportedTitles, Message::ClearUnsupportedPrintTitles),
                                    "未対応の定義を解除し、このシートの行全体・列全体の指定を残します。元に戻す操作で復元できます。",
                                )))
                                .spacing(3)
                                .align_y(iced::Alignment::Center),
                                row![
                                    print_input(PrintField::RowBreaks, &self.break_input)
                                        .on_input_maybe(editable.then_some(Message::RowBreaks))
                                        .on_submit_maybe(editable.then_some(Message::ApplyWholeBreaks(false))),
                                    print_command(PrintButton::ApplyBreaks, Message::ApplyWholeBreaks(false)),
                                    break_at_selection(false),
                                    hint(
                                        print_control(PrintButton::ResetBreaks, Message::ResetManualPageBreaks),
                                        "このシートの手動改ページをすべて解除します。",
                                    ),
                                ].spacing(3).align_y(iced::Alignment::Center),
                            ]
                            .spacing(4).into(),
                        PrintGroup::ColumnHeadings => column![
                                row![
                                    print_input(PrintField::RepeatColumns, self.repeat_title_input(1, title_settings))
                                        .on_input_maybe(title_editable.then_some(Message::RepeatColumns))
                                        .on_submit_maybe(title_editable.then_some(Message::ApplyRepeatTitles(true))),
                                    print_command(PrintButton::ApplyRepeatTitles, Message::ApplyRepeatTitles(true)),
                                    hint(
                                        print_control(PrintButton::RepeatSelectedColumns, Message::RepeatTitlesFromSelection(true)),
                                        "各選択範囲の列を、印刷ページごとに繰り返す見出しにします。",
                                    ),
                                ].spacing(3).align_y(iced::Alignment::Center),
                                row![
                                    print_input(PrintField::ColumnBreaks, &self.column_break_input)
                                        .on_input_maybe(editable.then_some(Message::ColumnBreaks))
                                        .on_submit_maybe(editable.then_some(Message::ApplyWholeBreaks(true))),
                                    print_command(PrintButton::ApplyBreaks, Message::ApplyWholeBreaks(true)),
                                    break_at_selection(true),
                                ].spacing(3).align_y(iced::Alignment::Center)
                            ]
                            .spacing(4).into(),
                        PrintGroup::HeaderFooter => column![
                                print_input(PrintField::Header, header)
                                    .id("print-header")
                                    .on_input_maybe(editable.then_some(Message::Header)),
                                print_input(PrintField::Footer, footer)
                                    .id("print-footer")
                                    .on_input_maybe(editable.then_some(Message::Footer))
                            ]
                            .spacing(4).into(),
                        PrintGroup::HeaderVariants => {
                            let spec = ui_runtime::print_field(PrintField::HeaderVariant);
                            column![
                                pick_list(
                                    vec!["通常".to_string(), "先頭".into(), "偶数".into()],
                                    Some(self.header_variant.to_string()),
                                    Message::HeaderVariant
                                )
                                .text_size(spec.text_size)
                                .padding(spec.padding)
                                .width(spec.width)
                                .style(toolbar_picker),
                                row![
                                    print_checkbox(PrintToggle::DifferentFirst, variants.is_some_and(|v| v.different_first))
                                        .on_toggle_maybe(editable.then_some(Message::DifferentFirst)),
                                    print_checkbox(PrintToggle::DifferentOddEven, variants.is_some_and(|v| v.different_odd_even))
                                        .on_toggle_maybe(editable.then_some(Message::DifferentOddEven))
                                ]
                                .spacing(6)
                            ]
                            .spacing(4).into()
                        },
                        PrintGroup::Placement => {
                            let chart_centering = self.chart_sheet_print_centering();
                            let [horizontal, vertical] =
                                chart_centering.unwrap_or([s.center_horizontal, s.center_vertical]);
                            let mut placement = column![
                                print_checkbox(PrintToggle::CenterHorizontal, horizontal)
                                    .on_toggle_maybe(editable.then_some(Message::CenterHorizontal)),
                                print_checkbox(PrintToggle::CenterVertical, vertical)
                                    .on_toggle_maybe(editable.then_some(Message::CenterVertical)),
                            ];
                            if chart_centering.is_none() {
                                placement = placement.push(
                                    print_checkbox(PrintToggle::OverThenDown, s.over_then_down)
                                        .on_toggle_maybe(editable.then_some(Message::PageOrder))
                                );
                            }
                            placement.spacing(3).into()
                        },
                        PrintGroup::Items => column![
                                row![
                                    print_checkbox(PrintToggle::Headings, s.headings)
                                        .on_toggle_maybe(editable.then_some(Message::PrintHeadings)),
                                    print_checkbox(PrintToggle::Grid, s.grid)
                                        .on_toggle_maybe(editable.then_some(Message::Grid)),
                                ].spacing(6),
                                print_item_row(
                                    crate::ui_abi::PrintItem::Errors,
                                    |choice| match choice {
                                        crate::ui_abi::PrintItemChoice::ErrorDisplayed => PrintErrors::Displayed,
                                        crate::ui_abi::PrintItemChoice::ErrorBlank => PrintErrors::Blank,
                                        crate::ui_abi::PrintItemChoice::ErrorDash => PrintErrors::Dash,
                                        crate::ui_abi::PrintItemChoice::ErrorNotAvailable => PrintErrors::NotAvailable,
                                        _ => unreachable!("non-error option in print errors"),
                                    },
                                    s.errors,
                                    Message::PrintErrors,
                                    editable,
                                ),
                                print_item_row(
                                    crate::ui_abi::PrintItem::Notes,
                                    |choice| match choice {
                                        crate::ui_abi::PrintItemChoice::NoteNone => PrintNotes::None,
                                        crate::ui_abi::PrintItemChoice::NoteAsDisplayed => PrintNotes::AsDisplayed,
                                        crate::ui_abi::PrintItemChoice::NoteAtEnd => PrintNotes::AtEnd,
                                        _ => unreachable!("non-note option in print notes"),
                                    },
                                    s.print_notes,
                                    Message::PrintNotes,
                                    editable,
                                )
                            ]
                            .spacing(5).into(),
                        PrintGroup::FirstPage => column![
                                row![
                                    print_input(PrintField::FirstPage, &self.first_page_draft)
                                        .on_input_maybe(editable.then_some(Message::FirstPageNumber))
                                        .on_submit_maybe(editable.then_some(Message::ApplyFirstPageNumber)),
                                    print_command(PrintButton::ApplySettings, Message::ApplyFirstPageNumber)
                                ]
                                .spacing(4),
                                text(&ui_runtime::print_field(PrintField::FirstPage).hint).size(9)
                            ]
                            .spacing(4).into(),
                        PrintGroup::Output => {
                            let output = row![
                                print_command(PrintButton::Preview, Message::Preview),
                                print_command(PrintButton::Print, Message::Print),
                                print_command(PrintButton::Pdf, Message::Export)
                            ].spacing(2);
                            if self.doc().kind() == Kind::Spreadsheet && !self.on_chart_sheet() {
                                let label = if self.ribbon_prioritize_print_titles {
                                    "印刷範囲に戻る"
                                } else {
                                    "見出し・改ページ"
                                };
                                column![output, command(Sheet, label, Message::TogglePrintHeadings)]
                                    .spacing(4)
                                    .align_x(iced::Alignment::Center)
                                    .into()
                            } else {
                                output.into()
                            }
                        },
                        PrintGroup::ChartSize => chart_print_size_buttons(
                            self.chart_sheet_print_size(),
                            editable,
                            Message::ChartSheetPrintSize,
                        ),
                    };
                    let section_label = word_page
                        .as_ref()
                        .filter(|_| item == PrintGroup::Setup)
                        .map(|(_, ordinal, _, _)| format!("セクション {}", ordinal + 1));
                    print_groups = print_groups.push(if let Some(label) = section_label {
                        group(label, control)
                    } else {
                        group(&spec.label, control)
                    });
                    if spec.header_format {
                        print_groups = print_groups.push(print_command(
                            PrintButton::HeaderFormat,
                            Message::RibbonTab("ヘッダー/フッター"),
                        ));
                    }
                    if spec.separator {
                        print_groups = print_groups.push(separator());
                    }
                }
                groups = if self.doc().kind() == Kind::Document {
                    print_groups.push(groups)
                } else {
                    groups.push(print_groups)
                };
            }
            "挿入" | "グラフの書式" | "画像の書式" | "図形の書式" => {
                if self.ribbon_tab == "挿入" {
                    if self.doc().kind() == Kind::Document {
                        use crate::ui_abi::WordInsertControl::*;
                        let paragraph = self.document_paragraph_index().and_then(|index| {
                            let Content::Text(paragraphs) = &self.doc().content else {
                                return None;
                            };
                            let break_before =
                                formats::docx_tables::page_break_targets(self.doc(), index, false)
                                    .map_or(paragraphs[index].page_break_before, |targets| {
                                        targets
                                            .iter()
                                            .any(|&index| paragraphs[index].page_break_before)
                                    });
                            Some((
                                index,
                                break_before,
                                &paragraphs
                                    [self.document_paragraph_range().unwrap_or(index..index + 1)],
                            ))
                        });
                        let selected = paragraph.map_or(0, |(_, break_before, paragraphs)| {
                            [
                                (BreakBefore, break_before),
                                (
                                    KeepNext,
                                    paragraphs.iter().all(|p| p.format.pagination.keep_next),
                                ),
                                (
                                    KeepLines,
                                    paragraphs.iter().all(|p| p.format.pagination.keep_lines),
                                ),
                                (
                                    WidowControl,
                                    paragraphs.iter().all(|p| p.format.pagination.widow_control),
                                ),
                                (
                                    SuppressLineNumbers,
                                    paragraphs.iter().all(|p| p.format.suppress_line_numbers),
                                ),
                            ]
                            .into_iter()
                            .filter(|&(_, checked)| checked)
                            .fold(0, |mask, (item, _)| mask | item.bit())
                        });
                        let insert = ui_runtime::word_insert_states(
                            !self.doc().read_only,
                            paragraph.is_some(),
                            selected,
                        );
                        let label = ui_runtime::word_insert_label;
                        groups = groups.push(group(
                            "段落",
                            row![
                                command_toggle(
                                    Add,
                                    label(AppendParagraph),
                                    insert.enabled(AppendParagraph).then_some(Message::AddItem),
                                    false,
                                ),
                                command_toggle(
                                    FileNew,
                                    label(PageBreak),
                                    insert
                                        .enabled(PageBreak)
                                        .then_some(Message::InsertWordPageBreak),
                                    false,
                                )
                            ],
                        ));
                        let submit = insert
                            .enabled(InsertTable)
                            .then_some(Message::InsertWordTable);
                        let table_dimension = |item, value, columns| {
                            row![
                                text(label(item)).size(10),
                                text_input(ui_runtime::word_insert_text(item, true), value)
                                    .size(11)
                                    .padding(3)
                                    .width(46)
                                    .on_input_maybe(insert.enabled(item).then_some(move |value| {
                                        Message::WordTableSize(columns, value)
                                    }))
                                    .on_submit_maybe(submit.clone())
                            ]
                            .spacing(4)
                        };
                        groups = groups.push(separator()).push(group(
                            "段落の後に表",
                            row![
                                column![
                                    table_dimension(TableRows, &self.word_table_rows, false),
                                    table_dimension(TableColumns, &self.word_table_columns, true),
                                ]
                                .spacing(4),
                                command_toggle(Borders, label(InsertTable), submit.clone(), false),
                                hint(
                                    command_toggle(
                                        Sheet, label(PasteTable),
                                        insert.enabled(PasteTable).then_some(Message::PasteWordTable), false,
                                    ),
                                    "コピーした表の表示値を段落の後に編集できる表として貼り付けます",
                                )
                            ]
                            .spacing(5),
                        ));
                        let picture = insert.enabled(InlinePicture);
                        groups = groups.push(separator()).push(group(
                            "画像の幅 mm",
                            row![
                                command_toggle(
                                    Picture, label(InlinePicture),
                                    picture.then_some(Message::InsertWordPicture), false,
                                ),
                                text_input("自動", &self.word_picture_width)
                                    .on_input_maybe(picture.then_some(Message::WordPictureWidth))
                                    .size(14).padding(4).width(80),
                                command_toggle(
                                    Picture, label(EditInlinePicture),
                                    insert.enabled(EditInlinePicture).then_some(Message::BrowseWordPicture(0)),
                                    self.word_picture_panel.is_some(),
                                ),
                                command_toggle(
                                    Picture, "グラフ貼付",
                                    (picture && self.chart_picture.is_some()).then_some(Message::PasteChartPicture),
                                    false,
                                ),
                            ].spacing(5).align_y(iced::Alignment::Center),
                        ));
                        if let Some((index, _, _)) = paragraph
                            && insert.visible(BreakBefore)
                        {
                            let pagination = |item, message: fn(bool) -> Message| {
                                checkbox(insert.selected(item))
                                    .label(label(item))
                                    .size(13)
                                    .text_size(10)
                                    .on_toggle_maybe(insert.enabled(item).then_some(message))
                            };
                            let suppress_numbers = insert.selected(SuppressLineNumbers);
                            groups = groups.push(separator()).push(group(
                                "改ページと行番号",
                                row![
                                    column![
                                        pagination(BreakBefore, Message::ParagraphPageBreak),
                                        pagination(KeepNext, |value| Message::ParagraphPagination(
                                            0, value
                                        )),
                                    ]
                                    .spacing(5),
                                    column![
                                        pagination(
                                            KeepLines,
                                            |value| Message::ParagraphPagination(1, value)
                                        ),
                                        pagination(WidowControl, |value| {
                                            Message::ParagraphPagination(2, value)
                                        }),
                                    ]
                                    .spacing(5),
                                    command_toggle(
                                        SheetHeadings,
                                        label(SuppressLineNumbers),
                                        insert.enabled(SuppressLineNumbers).then_some(
                                            Message::SuppressParagraphLineNumbers(
                                                !suppress_numbers
                                            )
                                        ),
                                        suppress_numbers,
                                    ),
                                ]
                                .spacing(12),
                            ));
                            if let Ok(Some((_, current_header))) =
                                formats::docx_tables::header_at(self.doc(), index)
                            {
                                let selected_headers = self
                                    .document_paragraph_range()
                                    .filter(|selection| selection.len() > 1)
                                    .map(|selection| {
                                        formats::docx_tables::header_rows_in(
                                            self.doc(),
                                            selection,
                                            None,
                                        )
                                        .ok()
                                        .flatten()
                                    });
                                let enabled =
                                    selected_headers.as_ref().map_or(current_header, |rows| {
                                        rows.as_ref().is_some_and(|rows| {
                                            rows.iter().all(|(_, value)| *value)
                                        })
                                    });
                                if let Ok(Some(settings)) =
                                    formats::docx_tables::table_layout_at(self.doc(), index)
                                {
                                    let autofit = settings.autofit;
                                    let width_field = |cell| {
                                        let (end, current) =
                                            settings.width_field(cell).unwrap_or_default();
                                        let value = self.word_table_width_drafts[usize::from(cell)]
                                            .as_ref()
                                            .filter(|draft| {
                                                draft.matches(
                                                    &self.tabs[self.active].id,
                                                    end,
                                                    &current,
                                                )
                                            })
                                            .map_or(current.as_str(), |draft| draft.input.as_str());
                                        text_input("% / pt", value)
                                            .on_input_maybe(
                                                (!self.doc().read_only && (!cell || autofit))
                                                    .then_some(move |input| {
                                                        Message::WordTableWidthDraft(cell, input)
                                                    }),
                                            )
                                            .on_submit(Message::ApplyWordTableWidth(cell))
                                            .width(68)
                                            .size(10)
                                            .padding(3)
                                    };
                                    let align = settings.alignment.as_str();
                                    let indent = settings.indent;
                                    let width_options = [
                                        (None, "自動幅"),
                                        (Some(2500), "50%"),
                                        (Some(3750), "75%"),
                                        (Some(5000), "100%"),
                                    ]
                                    .into_iter()
                                    .map(|(percent, label)| {
                                        command_toggle(
                                            Sheet,
                                            label,
                                            (!self.doc().read_only)
                                                .then_some(Message::WordTableLayout(
                                                formats::docx_tables::TableLayoutEdit::WidthRatio(
                                                    percent,
                                                ),
                                            )),
                                            settings.width
                                                == percent.map(|p| (f32::from(p) / 5000., true)),
                                        )
                                    });
                                    groups = groups.push(separator()).push(group(
                                        "表全体の幅",
                                        row(width_options)
                                            .push(width_field(false))
                                            .spacing(2)
                                            .align_y(iced::Alignment::Center),
                                    ));
                                    groups = groups.push(separator()).push(group(
                                        "表の列幅",
                                        row![
                                            command_toggle(
                                                Borders,
                                                "自動調整",
                                                (!self.doc().read_only)
                                                    .then_some(Message::WordTableLayout(
                                                    formats::docx_tables::TableLayoutEdit::Autofit(
                                                        true
                                                    )
                                                )),
                                                autofit
                                            ),
                                            command_toggle(
                                                Sheet,
                                                "固定幅",
                                                (!self.doc().read_only)
                                                    .then_some(Message::WordTableLayout(
                                                    formats::docx_tables::TableLayoutEdit::Autofit(
                                                        false
                                                    )
                                                )),
                                                !autofit
                                            ),
                                        ]
                                        .spacing(2),
                                    ));
                                    let placement = [
                                        ("left", AlignLeft, "左"),
                                        ("center", AlignCenter, "中央"),
                                        ("right", AlignRight, "右"),
                                    ]
                                    .into_iter()
                                    .map(
                                        |(value, icon, label)| {
                                            command_toggle(
                                                icon,
                                                label,
                                                (!self.doc().read_only)
                                                    .then_some(Message::WordTableLayout(
                                                    formats::docx_tables::TableLayoutEdit::Align(
                                                        value,
                                                    ),
                                                )),
                                                align == value,
                                            )
                                        },
                                    );
                                    groups = groups
                                        .push(separator())
                                        .push(group("表の配置", row(placement).spacing(2)));
                                    if let Some(vertical) = settings.cell_vertical.as_deref() {
                                        let controls = [
                                            ("top", MoveUp, "上"),
                                            ("center", AlignCenter, "中央"),
                                            ("bottom", MoveDown, "下"),
                                        ].into_iter().map(|(value, icon, label)| {
                                            command_toggle(icon, label, (!self.doc().read_only)
                                                .then_some(Message::WordTableLayout(
                                                    formats::docx_tables::TableLayoutEdit::CellVertical(value),
                                                )), vertical == value)
                                        });
                                        groups = groups.push(separator()).push(group(
                                            "セルの上下位置",
                                            row(controls).spacing(2),
                                        ));
                                    }
                                    if let Some(current) = settings.cell_text_direction {
                                        use formats::docx_tables::{
                                            CellTextDirection, TableLayoutEdit,
                                        };
                                        let controls = [
                                            (CellTextDirection::Horizontal, AlignLeft, "横書き"),
                                            (CellTextDirection::Vertical, AlignRight, "縦書き"),
                                            (CellTextDirection::Clockwise, MoveDown, "右回転"),
                                            (CellTextDirection::Counterclockwise, MoveUp, "左回転"),
                                        ]
                                        .into_iter()
                                        .map(|(direction, icon, label)| {
                                            command_toggle(
                                                icon,
                                                label,
                                                (!self.doc().read_only).then_some(
                                                    Message::WordTableLayout(
                                                        TableLayoutEdit::CellTextDirection(
                                                            direction,
                                                        ),
                                                    ),
                                                ),
                                                current == direction,
                                            )
                                        });
                                        groups = groups.push(separator()).push(group(
                                            "セルの文字方向",
                                            row(controls).spacing(2),
                                        ));
                                    }
                                    if let Some(enabled) = settings.cell_fit_text {
                                        groups = groups.push(separator()).push(group(
                                            "セル内の文字",
                                            command_toggle(
                                                AutoFitWidth, "セル内に収める",
                                                (!self.doc().read_only).then_some(Message::WordTableLayout(
                                                    formats::docx_tables::TableLayoutEdit::CellFitText(!enabled),
                                                )),
                                                enabled,
                                            ),
                                        ));
                                    }
                                    if let Some(no_wrap) = settings.cell_no_wrap {
                                        let widths = [(None, "自動"), (Some(1250), "25%"), (Some(2500), "50%"), (Some(3750), "75%")]
                                            .into_iter().map(|(ratio, label)| {
                                                command_toggle(Sheet, label,
                                                    (autofit && !self.doc().read_only).then_some(
                                                        Message::WordTableLayout(formats::docx_tables::TableLayoutEdit::CellWidthRatio(ratio))
                                                    ),
                                                    settings.cell_width == ratio.map(|p| (f32::from(p) / 5000., true)),
                                                )
                                            });
                                        groups = groups.push(separator()).push(group(
                                            "セルの優先幅",
                                            row(widths).push(width_field(true)).push(command_toggle(
                                                Sheet,
                                                "折り返しなし",
                                                (autofit && !self.doc().read_only).then_some(
                                                    Message::WordTableLayout(
                                                        formats::docx_tables::TableLayoutEdit::CellNoWrap(!no_wrap),
                                                    ),
                                                ),
                                                no_wrap,
                                            )).spacing(2),
                                        ));
                                    }
                                    if let Some(margins) = settings.cell_margins {
                                        let options = [(0, "0 pt"), (60, "3 pt"), (120, "6 pt")]
                                            .into_iter().map(|(twips, label)| command_toggle(
                                                Borders, label,
                                                (!self.doc().read_only).then_some(Message::WordTableLayout(
                                                    formats::docx_tables::TableLayoutEdit::CellMargins(twips),
                                                )),
                                                margins == [f32::from(twips) / 20.; 4],
                                            ));
                                        groups = groups
                                            .push(separator())
                                            .push(group("セルの余白", row(options).spacing(2)));
                                    }
                                    let outline_editable = !self.doc().read_only
                                        && settings.has_cell_outline(self.word_table_border_target);
                                    let color_field = |outline| {
                                        let (end, current) = settings
                                            .cell_color_field(
                                                outline,
                                                self.word_table_border_target,
                                            )
                                            .unwrap_or_default();
                                        let value = self.word_table_cell_color_drafts
                                            [usize::from(outline)]
                                        .as_ref()
                                        .filter(|draft| {
                                            draft.matches(&self.tabs[self.active].id, end, &current)
                                        })
                                        .map_or(current.as_str(), |draft| draft.input.as_str());
                                        text_input("#RRGGBB", value)
                                            .on_input_maybe(
                                                (!self.doc().read_only
                                                    && (!outline || outline_editable))
                                                    .then_some(move |input| {
                                                        Message::WordTableCellColorDraft(
                                                            outline, input,
                                                        )
                                                    }),
                                            )
                                            .on_submit(Message::ApplyWordTableCellColor(outline))
                                            .width(74)
                                            .size(10)
                                            .padding(3)
                                    };
                                    if settings.cell_vertical.is_some() {
                                        let fill = settings.cell_fill;
                                        let colors = [
                                            (None, "なし"),
                                            (Some([221, 235, 247]), "青"),
                                            (Some([226, 239, 218]), "緑"),
                                            (Some([255, 242, 204]), "黄"),
                                            (Some([231, 230, 230]), "灰"),
                                        ].into_iter().map(|(color, label)| command_toggle(
                                            Fill, label,
                                            (!self.doc().read_only).then_some(Message::WordTableLayout(
                                                formats::docx_tables::TableLayoutEdit::CellFill(color),
                                            )),
                                            fill.and_then(|fill| fill.background) == color
                                                && fill.is_none_or(|fill| fill.pattern.is_none()),
                                        ));
                                        groups = groups.push(separator()).push(group(
                                            "セルの背景色",
                                            row(colors)
                                                .push(color_field(false))
                                                .spacing(2)
                                                .align_y(iced::Alignment::Center),
                                        ));
                                    }
                                    if settings.cell_vertical.is_some() {
                                        let outline = |style| {
                                            (!self.doc().read_only)
                                                .then_some(Message::WordTableLayout(
                                                formats::docx_tables::TableLayoutEdit::CellOutline(
                                                    style,
                                                ),
                                            ))
                                        };
                                        groups = groups.push(separator()).push(group(
                                            "セルの罫線",
                                            row![
                                                pick_list(
                                                    formats::docx_tables::CellBorderTarget::ALL,
                                                    Some(self.word_table_border_target),
                                                    Message::WordTableBorderTarget,
                                                )
                                                .width(104)
                                                .padding(3)
                                                .text_size(10),
                                                pick_list(
                                                    if self.doc().read_only {
                                                        &[][..]
                                                    } else {
                                                        self.word_table_border_target.line_styles()
                                                    },
                                                    settings.cell_outline_line(self.word_table_border_target),
                                                    |line: formats::PageBorderLine| Message::WordTableLayout(
                                                        formats::docx_tables::TableLayoutEdit::CellOutline(line.xml()),
                                                    ),
                                                )
                                                .placeholder("線種")
                                                .width(88)
                                                .padding(3)
                                                .text_size(10),
                                                command_toggle(
                                                    Remove,
                                                    "罫線なし",
                                                    outline("nil"),
                                                    false
                                                ),
                                            ]
                                            .spacing(2),
                                        ));
                                        let current_width = settings
                                            .cell_outline_width(self.word_table_border_target);
                                        let current_width = current_width.and_then(|points| {
                                            let width = (points * 8.) as u8;
                                            ((2..=96).contains(&width)
                                                && f32::from(width) / 8. == points)
                                                .then_some(CellBorderWidth(width))
                                        });
                                        let widths: Vec<_> = if !outline_editable {
                                            Vec::new()
                                        } else {
                                            (2_u8..=96).map(CellBorderWidth).collect()
                                        };
                                        groups = groups.push(separator()).push(group(
                                            "罫線の太さ",
                                            pick_list(
                                                widths,
                                                current_width,
                                                |CellBorderWidth(width)| {
                                                    Message::WordTableLayout(
                                                        formats::docx_tables::TableLayoutEdit::CellOutlineWidth(width),
                                                    )
                                                },
                                            )
                                            .placeholder("線幅")
                                            .width(88)
                                            .padding(3)
                                            .text_size(10),
                                        ));
                                        let colors = [
                                            ([0, 0, 0], "黒"),
                                            ([192, 0, 0], "赤"),
                                            ([0, 112, 192], "青"),
                                        ].into_iter().map(|(color, label)| command_toggle(
                                            Fill, label,
                                            outline_editable.then_some(Message::WordTableLayout(
                                                formats::docx_tables::TableLayoutEdit::CellOutlineColor(color),
                                            )),
                                            false,
                                        ));
                                        groups = groups.push(separator()).push(group(
                                            "罫線の色",
                                            row(colors)
                                                .push(color_field(true))
                                                .spacing(2)
                                                .align_y(iced::Alignment::Center),
                                        ));
                                    }
                                    if let (Some(end), Some((height, exact))) =
                                        (settings.row_end, settings.row_height)
                                    {
                                        let current = height.to_string();
                                        let value = self
                                            .word_table_row_height_draft
                                            .as_ref()
                                            .filter(|draft| {
                                                draft.matches(
                                                    &self.tabs[self.active].id,
                                                    end,
                                                    &current,
                                                )
                                            })
                                            .map_or(current.as_str(), |draft| draft.input.as_str());
                                        let twips = ((height * 20.).round() as u16).clamp(1, 31680);
                                        let preferred = if height == 0. { 480 } else { twips };
                                        let row_height = |setting| {
                                            (!self.doc().read_only)
                                                .then_some(Message::WordTableLayout(
                                                formats::docx_tables::TableLayoutEdit::RowHeight(
                                                    setting,
                                                ),
                                            ))
                                        };
                                        groups = groups.push(separator()).push(group(
                                            "行の高さ",
                                            row![
                                                command_toggle(
                                                    Sheet,
                                                    "自動",
                                                    row_height(None),
                                                    height == 0. && !exact
                                                ),
                                                command_toggle(
                                                    Expand,
                                                    "最小",
                                                    row_height(Some((preferred, false))),
                                                    height > 0. && !exact
                                                ),
                                                command_toggle(
                                                    Borders,
                                                    "固定",
                                                    row_height(Some((preferred, true))),
                                                    exact
                                                ),
                                                command_toggle(
                                                    MoveUp,
                                                    "−6 pt",
                                                    row_height(Some((
                                                        preferred.saturating_sub(120).max(1),
                                                        exact
                                                    ))),
                                                    false
                                                ),
                                                command_toggle(
                                                    MoveDown,
                                                    "+6 pt",
                                                    row_height(Some((
                                                        preferred.saturating_add(120).min(31680),
                                                        exact
                                                    ))),
                                                    false
                                                ),
                                                text_input("pt", value)
                                                    .on_input_maybe(
                                                        (!self.doc().read_only).then_some(
                                                            Message::WordTableRowHeightDraft
                                                        )
                                                    )
                                                    .on_submit(Message::ApplyWordTableRowHeight)
                                                    .width(58)
                                                    .size(10)
                                                    .padding(3),
                                            ]
                                            .spacing(2)
                                            .align_y(iced::Alignment::Center),
                                        ));
                                    }
                                    let twips = (indent * 20.).round() as i32;
                                    let adjust = |value| {
                                        (!self.doc().read_only).then_some(Message::WordTableLayout(
                                            formats::docx_tables::TableLayoutEdit::Indent(value),
                                        ))
                                    };
                                    groups = groups.push(separator()).push(group(
                                        "表のインデント",
                                        row![
                                            command_toggle(
                                                MoveLeft,
                                                "−6 pt",
                                                adjust(twips.saturating_sub(120)),
                                                false
                                            ),
                                            command_toggle(
                                                MoveRight,
                                                "+6 pt",
                                                adjust(twips.saturating_add(120)),
                                                false
                                            ),
                                            command_toggle(Undo, "0 pt", adjust(0), twips == 0),
                                            text(format!("{indent} pt")).size(10),
                                        ]
                                        .spacing(2)
                                        .align_y(iced::Alignment::Center),
                                    ));
                                }
                                let selected_cant_split =
                                    self.document_paragraph_range().and_then(|selection| {
                                        formats::docx_tables::cant_split_rows_in(
                                            self.doc(),
                                            selection,
                                        )
                                        .ok()
                                        .flatten()
                                    });
                                let cant_split = selected_cant_split
                                    .as_ref()
                                    .is_some_and(|rows| rows.iter().all(|(_, value)| *value));
                                groups = groups.push(separator()).push(group(
                                    "表 / 行",
                                    column![
                                        checkbox(enabled)
                                            .label("見出し行として繰り返す")
                                            .size(13)
                                            .text_size(10)
                                            .on_toggle_maybe(
                                                selected_headers
                                                    .as_ref()
                                                    .is_none_or(Option::is_some)
                                                    .then_some(Message::WordTableHeader)
                                            ),
                                        checkbox(cant_split)
                                            .label("行をページ途中で分割しない")
                                            .size(13)
                                            .text_size(10)
                                            .on_toggle_maybe(
                                                selected_cant_split
                                                    .is_some()
                                                    .then_some(Message::WordTableCantSplit)
                                            ),
                                        text("繰り返しは先頭の連続行に有効").size(9)
                                    ]
                                    .spacing(7),
                                ));
                                groups = groups.push(separator()).push(group(
                                    "表の行",
                                    row![
                                        command(
                                            MoveUp,
                                            "上に行",
                                            Message::WordTableRow(WordTableRowEdit::Above)
                                        ),
                                        command(
                                            MoveDown,
                                            "下に行",
                                            Message::WordTableRow(WordTableRowEdit::Below)
                                        ),
                                        command(
                                            Remove,
                                            "行を削除",
                                            Message::WordTableRow(WordTableRowEdit::Delete)
                                        )
                                    ]
                                    .spacing(3),
                                ));
                                groups = groups.push(separator()).push(group(
                                    "表の列（結合セルは範囲分）",
                                    row![
                                        command(
                                            MoveLeft,
                                            "左に列",
                                            Message::WordTableColumn(WordTableColumnEdit::Left)
                                        ),
                                        command(
                                            MoveRight,
                                            "右に列",
                                            Message::WordTableColumn(WordTableColumnEdit::Right)
                                        ),
                                        command(
                                            Remove,
                                            "列を削除",
                                            Message::WordTableColumn(WordTableColumnEdit::Delete)
                                        )
                                    ]
                                    .spacing(3),
                                ));
                            }
                        }
                    } else if let Content::Slides(slides) = &self.doc().content {
                        use crate::ui_abi::ItemStructureButton as Button;
                        let hidden = slides.get(self.slide).is_some_and(|slide| slide.hidden);
                        let mut items = row![].spacing(2);
                        let mut order = row![].spacing(2);
                        for (item, enabled) in ui_runtime::slide_structure_commands(
                            self.slide,
                            slides.len(),
                            self.doc().read_only,
                            hidden,
                        ) {
                            let message = match item {
                                Button::Add => Message::AddItem,
                                Button::Duplicate => Message::DuplicateSlide,
                                Button::Remove => Message::RemoveItem,
                                Button::MoveEarlier => Message::MoveSlide(true),
                                Button::MoveLater => Message::MoveSlide(false),
                                Button::Hide | Button::Show => Message::ToggleSlideHidden,
                            };
                            let spec = ui_runtime::slide_structure_button(item);
                            let control = described_command(spec, enabled.then_some(message))
                                .style(move |_, status| {
                                    command_style(status, item == Button::Show)
                                });
                            if matches!(item, Button::Add | Button::Duplicate | Button::Remove) {
                                items = items.push(control);
                            } else {
                                order = order.push(control);
                            }
                        }
                        groups = groups
                            .push(group("追加", items))
                            .push(separator())
                            .push(group("スライドの順序", order))
                            .push(separator())
                            .push(group("画像", row![
                                command_toggle(Picture, "画像",
                                    (!self.doc().read_only).then_some(Message::InsertSlidePicture), false),
                                command_toggle(Chart, "グラフ貼付",
                                    (!self.doc().read_only && self.chart_picture.is_some())
                                        .then_some(Message::PasteChartPicture), false),
                                text_input("PNG / JPEG のパス", &self.picture_path)
                                    .on_input_maybe((!self.doc().read_only).then_some(Message::PicturePath))
                                    .on_submit_maybe((!self.doc().read_only).then_some(Message::InsertSlidePicture))
                                    .size(12).padding(4).width(175),
                            ].spacing(4).align_y(iced::Alignment::Center)));
                        let pictures: Vec<_> = formats::pptx::slide_editable_objects(self.doc(), self.slide)
                            .into_iter().filter(|s| s.picture).collect();
                        if !pictures.is_empty() {
                            let names: Vec<_> = pictures.iter().map(|s| s.label.clone()).collect();
                            let selected = pictures.iter().find(|s| Some(s.id) == self.slide_selected_object)
                                .map(|s| s.label.clone());
                            let enabled = selected.is_some() && !self.doc().read_only;
                            groups = groups.push(separator()).push(group("画像の差し替え", row![
                                pick_list(names, selected, move |name| {
                                    pictures.iter().find(|s| s.label == name)
                                        .map_or(Message::Noop, |s| Message::SlideEditableObject(s.id))
                                }).placeholder("画像を選択").text_size(12).width(150),
                                command_toggle(Picture, "ファイルから",
                                    enabled.then_some(Message::ReplaceSlidePicture { chart: false }), false),
                                command_toggle(Chart, "グラフから",
                                    (enabled && self.chart_picture.is_some())
                                        .then_some(Message::ReplaceSlidePicture { chart: true }), false),
                            ].spacing(4).align_y(iced::Alignment::Center)));
                        }
                    } else if let Content::Sheets(sheets) = &self.doc().content {
                        use crate::ui_abi::ItemStructureButton as Button;
                        let other_visible = self.sheet < sheets.len()
                            && sheets.iter().enumerate().any(|(index, sheet)| {
                                index != self.sheet && sheet.visibility.visible()
                            });
                        groups = groups.push(group(
                            "追加",
                            row![].spacing(2).extend(
                                ui_runtime::sheet_structure_commands(
                                    self.doc().read_only,
                                    other_visible,
                                )
                                .map(|(item, enabled)| {
                                    let message = match item {
                                        Button::Add => Message::AddItem,
                                        Button::Duplicate => Message::DuplicateSheet,
                                        Button::Remove => Message::RemoveItem,
                                        _ => unreachable!("sheet structure button"),
                                    };
                                    let spec = ui_runtime::sheet_structure_button(item);
                                    described_command(spec, enabled.then_some(message))
                                        .style(|_, status| command_style(status, false))
                                        .into()
                                }),
                            ),
                        ));
                    }
                }
                if self.doc().kind() == Kind::Spreadsheet {
                    if self.ribbon_tab == "挿入" {
                        groups = groups
                            .push(separator())
                            .push(group(
                                "図形の挿入",
                                row![
                                    pick_list(
                                        crate::shapes::PRESETS
                                            .iter()
                                            .map(|(label, _)| label.to_string())
                                            .collect::<Vec<_>>(),
                                        Some(self.shape_kind.clone()),
                                        Message::ShapeKind
                                    )
                                    .text_size(11)
                                    .padding(4)
                                    .width(120),
                                    command(Shape, "図形", Message::AddShape)
                                ]
                                .spacing(6),
                            ))
                            .push(separator())
                            .push(group(
                                "画像の挿入",
                                row![
                                    column![
                                        text_input("画像ファイルのパス", &self.picture_path)
                                            .on_input(Message::PicturePath)
                                            .on_submit(Message::InsertPicture)
                                            .size(11)
                                            .padding(4)
                                            .width(180),
                                        text("PNG / JPEG").size(9)
                                    ]
                                    .spacing(6),
                                    command(Picture, "画像", Message::InsertPicture),
                                    hint(
                                        command(Picture, "枠内に配置", Message::FitPicture),
                                        "画像の縦横比を保ち、選択範囲や結合セルの中央に収めます",
                                    )
                                ]
                                .spacing(6),
                            ))
                            .push(separator())
                            .push(group(
                                "グラフのデータ",
                                column![
                                    row![
                                        text_input("範囲 A1:B6", &self.range)
                                            .on_input(Message::Range)
                                            .size(12)
                                            .padding(4)
                                            .width(150),
                                        compact(Sheet, "選択範囲", Message::UseSelectedSource),
                                    ]
                                    .spacing(4)
                                    .align_y(iced::Alignment::Center),
                                    pick_list(
                                        vec![
                                            "棒".to_string(),
                                            "折れ線".into(),
                                            "面".into(),
                                            "散布図".into(),
                                            "バブル".into(),
                                            "レーダー".into(),
                                            "レーダー（マーカー付き）".into(),
                                            "レーダー（塗りつぶし）".into(),
                                            "横棒".into(),
                                            "円".into(),
                                            "ドーナツ".into()
                                        ],
                                        Some(self.chart_kind.clone()),
                                        Message::ChartKind
                                    )
                                    .text_size(11)
                                    .padding(4)
                                    .width(150)
                                ]
                                .spacing(4),
                            ))
                            .push(group(
                                "グラフ / 集計",
                                row![
                                    command(Chart, "グラフ", Message::Chart),
                                    command(Aggregate, "項目別集計", Message::Pivot)
                                ]
                                .spacing(2),
                            ))
                            .push(group(
                                "系列名",
                                checkbox(self.chart_auto_header)
                                    .label("見出しを自動判定")
                                    .text_size(11)
                                    .on_toggle(Message::ChartAutoHeader),
                            ));
                    }
                    if self.ribbon_tab == "図形の書式" && self.selected_group.is_some() {
                        groups = groups
                            .push(group(
                                "グループの位置 / 大きさ pt",
                                row![
                                    text_input("左上セル", &self.chart_position)
                                        .on_input(Message::ChartPosition)
                                        .on_submit(Message::ApplyGroupPlacement)
                                        .size(11)
                                        .padding(3)
                                        .width(76),
                                    small_field("幅", &self.chart_width, Message::ChartWidth, 54.),
                                    small_field(
                                        "高さ",
                                        &self.chart_height,
                                        Message::ChartHeight,
                                        54.
                                    ),
                                    command_toggle(
                                        Save,
                                        "適用",
                                        (!self.doc().read_only)
                                            .then_some(Message::ApplyGroupPlacement),
                                        false,
                                    ),
                                ]
                                .spacing(5)
                                .align_y(iced::Alignment::Center),
                            ))
                            .push(separator())
                            .push(group(
                                "グループの回転 / 反転",
                                row![
                                    text_input("角度°", &self.shape_rotation)
                                        .on_input(Message::ShapeRotation)
                                        .on_submit(Message::ApplyGroupRotation)
                                        .size(11)
                                        .padding(3)
                                        .width(54),
                                    command_toggle(
                                        Save,
                                        "角度適用",
                                        (!self.doc().read_only)
                                            .then_some(Message::ApplyGroupRotation),
                                        false
                                    ),
                                    command_toggle(
                                        FlipHorizontal,
                                        "左右反転",
                                        (!self.doc().read_only).then_some(Message::FlipShape(true)),
                                        false
                                    ),
                                    command_toggle(
                                        FlipVertical,
                                        "上下反転",
                                        (!self.doc().read_only)
                                            .then_some(Message::FlipShape(false)),
                                        false
                                    ),
                                    command_toggle(
                                        Remove,
                                        "グループ削除",
                                        (!self.doc().read_only)
                                            .then_some(Message::RemoveDrawingGroup),
                                        false,
                                    ),
                                ]
                                .spacing(3)
                                .align_y(iced::Alignment::Center),
                            ));
                    }
                    if self.ribbon_tab == "図形の書式"
                        && let Some(order) = self.selected_group
                        && let Content::Sheets(sheets) = &self.doc().content
                    {
                        let mut choices = vec!["グループ全体".to_string()];
                        let mut selected = choices[0].clone();
                        for shape in sheets[self.sheet]
                            .grouped_shapes
                            .iter()
                            .map(|member| &member.shape)
                            .filter(|shape| shape.z_order == order && !shape.hidden)
                        {
                            if let Some(id) = &shape.source_id {
                                let label = format!("{id}: {}", shape.name);
                                if self.selected_group_child.as_ref() == Some(id) {
                                    selected = label.clone();
                                }
                                choices.push(label);
                            }
                        }
                        for picture in sheets[self.sheet]
                            .grouped_pictures
                            .iter()
                            .map(|member| &member.picture)
                            .filter(|picture| picture.z_order == order && !picture.hidden)
                        {
                            if let Some(id) = &picture.source_id {
                                let label = format!("{id}: {}", picture.name);
                                if self.selected_group_child.as_ref() == Some(id) {
                                    selected = label.clone();
                                }
                                choices.push(label);
                            }
                        }
                        for member in sheets[self.sheet]
                            .grouped_charts
                            .iter()
                            .filter(|member| member.chart.z_order == order && !member.chart.hidden)
                        {
                            let id = format!("chart-{}", member.order);
                            let title = member.chart.title.trim();
                            let label = format!(
                                "{id}: {}",
                                if title.is_empty() { "グラフ" } else { title }
                            );
                            if self.selected_group_child.as_ref() == Some(&id) {
                                selected = label.clone();
                            }
                            choices.push(label);
                        }
                        if let Some(index) = self.selected_group_chart() {
                            let owner = &sheets[self.sheet];
                            let member = &owner.grouped_charts[index];
                            let chart = &member.chart;
                            let locations = self.chart_source_locations(chart, Some(member));
                            if !locations.is_empty() {
                                groups = groups.push(group(
                                    "元データ",
                                    pick_list(
                                        locations,
                                        None::<ChartSourceLocation>,
                                        Message::GoToChartSource,
                                    )
                                    .placeholder("参照範囲へ移動")
                                    .text_size(10)
                                    .padding(3)
                                    .width(165),
                                ));
                            }
                            if !self.doc().read_only
                                && matches!(chart.kind.as_str(), "円" | "ドーナツ")
                            {
                                let labels = self
                                    .pie_edit_ring
                                    .checked_sub(1)
                                    .and_then(|index| chart.pie.doughnut_rings.get(index))
                                    .map_or(&chart.pie.labels, |ring| &ring.labels);
                                groups = groups
                                    .push(self.grouped_pie_explosion_controls(chart))
                                    .extend(self.pie_legend_control(chart))
                                    .push(self.pie_ring_name_controls(chart))
                                    .push(self.pie_label_controls(&labels.default))
                                    .push(self.pie_label_text_controls(&labels.default))
                                    .push(group(
                                        "個別ラベル",
                                        self.pie_custom_label_controls(labels, None),
                                    ))
                                    .push(self.pie_leader_controls(chart))
                                    .push(self.pie_ring_range_controls(member, owner))
                                    .push(self.grouped_category_series_ranges());
                                if chart.kind == "ドーナツ" && !chart.pie.doughnut_rings.is_empty()
                                {
                                    groups = groups.push(group(
                                        "リングの順序",
                                        self.pie_ring_order_controls(chart),
                                    ));
                                }
                            }
                            if matches!(chart.kind.as_str(), "散布図" | "バブル") {
                                groups = groups
                                    .extend(self.bubble_display_controls(chart))
                                    .extend(self.chart_error_bar_controls(chart))
                                    .extend(self.chart_trendline_controls(chart))
                                    .push(self.scatter_x_axis_controls());
                                if chart.kind == "散布図" && !self.doc().read_only {
                                    if self.current_chart_series().is_some() {
                                        groups = groups
                                            .push(self.grouped_line_series_style_controls())
                                            .push(self.scatter_point_marker_controls());
                                    }
                                    groups = groups.push(group(
                                        &ui_runtime::chart_scatter_field().label,
                                        self.scatter_display_picker(false),
                                    ));
                                }
                                if chart.kind == "バブル" && self.current_chart_series().is_some() {
                                    groups = groups.extend(self.chart_bar_point_controls(true));
                                }
                                if !self.doc().read_only {
                                    groups = groups
                                        .push(self.scatter_axis_line_controls(0, "X軸線の書式"))
                                        .push(self.scatter_axis_line_controls(1, "Y軸線の書式"));
                                }
                            }
                            if matches!(chart.kind.as_str(), "折れ線" | "面" | "棒" | "横棒")
                                && !self.doc().read_only
                                && !chart.series.is_empty()
                            {
                                let choices = chart
                                    .series
                                    .iter()
                                    .enumerate()
                                    .map(|(index, series)| {
                                        format!("{}: {}", index + 1, series.name)
                                    })
                                    .collect::<Vec<_>>();
                                let selected = choices.get(self.chart_series_index).cloned();
                                groups = groups
                                    .push(group(
                                        "編集する系列",
                                        row![
                                            pick_list(
                                                choices,
                                                selected,
                                                Message::ChartSeriesChoice
                                            )
                                            .text_size(11)
                                            .padding(3)
                                            .width(155),
                                            command_toggle(
                                                MoveUp,
                                                "前へ",
                                                (self.chart_series_index > 0)
                                                    .then_some(Message::MoveChartSeries(true)),
                                                false
                                            ),
                                            command_toggle(
                                                MoveDown,
                                                "後へ",
                                                (self.chart_series_index + 1 < chart.series.len())
                                                    .then_some(Message::MoveChartSeries(false)),
                                                false
                                            ),
                                            command_toggle(
                                                Remove,
                                                "系列を削除",
                                                (chart.series.len() > 1)
                                                    .then_some(Message::DeleteChartSeries),
                                                false
                                            ),
                                            command_toggle(
                                                Add,
                                                "系列を追加",
                                                (chart.series.len() < 64)
                                                    .then_some(Message::AddChartSeries),
                                                false
                                            ),
                                        ]
                                        .spacing(3),
                                    ))
                                    .push(if chart.kind == "折れ線" {
                                        self.grouped_line_series_style_controls()
                                    } else {
                                        self.grouped_filled_series_style_controls(matches!(
                                            chart.kind.as_str(),
                                            "棒" | "横棒"
                                        ))
                                    });
                                groups = groups
                                    .extend(self.chart_error_bar_controls(chart))
                                    .extend(self.chart_trendline_controls(chart));
                                if matches!(chart.kind.as_str(), "棒" | "横棒") {
                                    groups = groups.extend(self.chart_bar_point_controls(false));
                                }
                                if formats::referenced_series_ranges(
                                    chart,
                                    &sheets[self.sheet],
                                    self.chart_series_index,
                                )
                                .is_some()
                                {
                                    groups = groups.push(self.grouped_category_series_ranges());
                                }
                            }
                            groups = groups.push(self.chart_data_visibility_controls(chart));
                            groups = groups.extend(self.chart_grouping_controls(chart));
                            if matches!(chart.kind.as_str(), "折れ線" | "面") {
                                let editable = !self.doc().read_only;
                                let high_low = chart.high_low_lines.is_some();
                                let drop = chart.drop_lines.is_some();
                                let up_down = chart.up_down_bars.is_some();
                                groups = groups.push(group(
                                    "補助線",
                                    row![
                                        command_toggle(
                                            Chart,
                                            "高低線",
                                            (editable && chart.kind == "折れ線")
                                                .then_some(Message::ChartHighLowLines(!high_low)),
                                            high_low
                                        ),
                                        command_toggle(
                                            Chart,
                                            "降下線",
                                            editable.then_some(Message::ChartDropLines(!drop)),
                                            drop
                                        ),
                                    ]
                                    .spacing(3)
                                    .extend(
                                        (chart.kind == "折れ線").then(|| {
                                            command_toggle(
                                                Chart,
                                                "上下バー",
                                                editable
                                                    .then_some(Message::ChartUpDownBars(!up_down)),
                                                up_down,
                                            )
                                        }),
                                    ),
                                ));
                                groups =
                                    groups.extend([false, true].into_iter().filter_map(|drop| {
                                        self.chart_line_overlay_style_controls(chart, drop)
                                    }));
                                if chart.kind == "折れ線" && up_down {
                                    groups = groups.push(self.chart_up_down_style_controls());
                                }
                            }
                            if matches!(
                                chart.kind.as_str(),
                                "棒" | "横棒" | "折れ線" | "面" | "散布図" | "バブル" | "レーダー"
                            ) {
                                groups = groups
                                    .extend(self.chart_axis_display_controls(chart))
                                    .extend(self.chart_value_tick_controls(chart))
                                    .extend(self.chart_category_tick_controls(chart))
                                    .push(self.chart_scale_controls(chart, false))
                                    .extend(
                                        chart
                                            .shared_axis_series
                                            .iter()
                                            .any(|member| member.secondary_axis.is_some())
                                            .then(|| self.chart_scale_controls(chart, true)),
                                    )
                                    .extend(self.chart_axis_format_controls(chart))
                                    .extend(self.chart_axis_title_controls(chart));
                                if !self.doc().read_only {
                                    groups = groups.push(self.chart_axis_label_controls(chart));
                                    if matches!(
                                        chart.kind.as_str(),
                                        "棒" | "横棒" | "折れ線" | "面"
                                    ) {
                                        groups =
                                            groups.extend(self.chart_category_axis_controls(chart));
                                        groups = groups.extend([
                                            self.scatter_axis_line_controls(0, "項目軸線の書式"),
                                            self.scatter_axis_line_controls(1, "数値軸線の書式"),
                                        ]);
                                        if chart.category_labels.date_axis {
                                            groups =
                                                groups.extend(self.chart_date_axis_controls(chart));
                                        }
                                    }
                                }
                            }
                            groups = groups
                                .push(group(
                                    "タイトル（=セル）",
                                    self.chart_title_input(!self.doc().read_only),
                                ))
                                .push(self.chart_title_layout_controls(
                                    chart,
                                    ChartTitleTarget::Main,
                                    "タイトルの位置",
                                ))
                                .push(self.plot_layout_controls())
                                .push(legend_controls(
                                    chart,
                                    &self.legend_layout_draft,
                                    !self.doc().read_only,
                                ))
                                .extend(self.series_legend_control(chart))
                                .push(self.legend_text_controls())
                                .push(self.chart_paint_controls(ChartPaintTarget::Area))
                                .push(self.chart_paint_controls(ChartPaintTarget::Plot))
                                .push(self.chart_paint_controls(ChartPaintTarget::Legend))
                                .push(self.chart_background_gradient_controls(1))
                                .push(self.chart_background_gradient_controls(0))
                                .push(self.chart_background_gradient_controls(2))
                                .push(self.chart_shadow_controls(chart, ChartPaintTarget::Area))
                                .push(self.chart_shadow_controls(chart, ChartPaintTarget::Plot))
                                .push(self.chart_shadow_controls(chart, ChartPaintTarget::Legend));
                        }
                        if let Some((_, picture)) = self.selected_group_picture() {
                            groups = groups
                                .push(separator())
                                .push(group(
                                    "画像の透明度 / 色",
                                    row![
                                        text_input("0–100 %", &self.picture_transparency)
                                            .size(14)
                                            .padding(3)
                                            .width(84)
                                            .on_input(Message::PictureTransparencyDraft)
                                            .on_submit(Message::ApplyPictureTransparency),
                                        command_toggle(
                                            Picture,
                                            "グレー",
                                            (!self.doc().read_only)
                                                .then_some(Message::TogglePictureGrayscale),
                                            picture.grayscale == Some(true),
                                        ),
                                    ]
                                    .spacing(4)
                                    .align_y(iced::Alignment::Center),
                                ))
                                .push(self.picture_luminance_controls());
                        }
                        if choices.len() > 1 {
                            groups = groups.push(separator()).push(group(
                                "グループ内の要素",
                                row![
                                    pick_list(choices, Some(selected), Message::GroupChildChoice)
                                        .text_size(11)
                                        .padding(3)
                                        .width(125),
                                ]
                                .spacing(4)
                                .align_y(iced::Alignment::Center)
                                .extend(
                                    self.selected_group_child_shape().map(
                                        |_| -> Element<'_, Message> {
                                            row![
                                                text_input("塗り #RRGGBB / なし", &self.shape_fill)
                                                    .on_input(Message::ShapeFill)
                                                    .on_submit(Message::ApplyGroupChildFill)
                                                    .size(11)
                                                    .padding(3)
                                                    .width(105),
                                                small_field(
                                                    "不透明%",
                                                    &self.group_fill_opacity,
                                                    |s| Message::ShapeOpacity(false, s),
                                                    43.
                                                ),
                                                command_toggle(
                                                    Fill,
                                                    "塗り適用",
                                                    (!self.doc().read_only)
                                                        .then_some(Message::ApplyGroupChildFill),
                                                    false
                                                ),
                                                text_input("線 #RRGGBB / なし", &self.shape_line)
                                                    .on_input(Message::ShapeLine)
                                                    .on_submit(Message::ApplyGroupChildLineColor)
                                                    .size(11)
                                                    .padding(3)
                                                    .width(105),
                                                small_field(
                                                    "不透明%",
                                                    &self.group_line_opacity,
                                                    |s| Message::ShapeOpacity(true, s),
                                                    43.
                                                ),
                                                command_toggle(
                                                    Borders,
                                                    "線色適用",
                                                    (!self.doc().read_only).then_some(
                                                        Message::ApplyGroupChildLineColor
                                                    ),
                                                    false
                                                ),
                                                text_input("線幅 pt", &self.shape_line_width)
                                                    .on_input(Message::ShapeLineWidth)
                                                    .on_submit(Message::ApplyGroupChildLineWidth)
                                                    .size(11)
                                                    .padding(3)
                                                    .width(52),
                                                command_toggle(
                                                    Borders,
                                                    "線幅適用",
                                                    (!self.doc().read_only).then_some(
                                                        Message::ApplyGroupChildLineWidth
                                                    ),
                                                    false
                                                ),
                                            ]
                                            .spacing(3)
                                            .align_y(iced::Alignment::Center)
                                            .into()
                                        },
                                    ),
                                ),
                            ));
                        }
                    }
                    if self.ribbon_tab == "図形の書式"
                        && self
                            .selected_group_child()
                            .is_some_and(|member| member.text_editable)
                    {
                        groups = groups.push(separator()).push(group(
                            "図形の文字",
                            row![]
                                .extend(self.group_child_text_value().map(
                                    |_| -> Element<'_, Message> {
                                        row![
                                            text_input("文字", &self.group_child_text)
                                                .on_input(Message::GroupChildTextDraft)
                                                .on_submit(Message::ApplyGroupChildText)
                                                .size(11)
                                                .padding(3)
                                                .width(150),
                                            command_toggle(
                                                Save,
                                                "文字適用",
                                                (!self.doc().read_only)
                                                    .then_some(Message::ApplyGroupChildText),
                                                false
                                            ),
                                        ]
                                        .spacing(3)
                                        .align_y(iced::Alignment::Center)
                                        .into()
                                    },
                                ))
                                .extend(self.group_child_text_value().is_none().then(
                                    || -> Element<'_, Message> {
                                        text("フィールド・改行").size(11).into()
                                    },
                                ))
                                .extend((self.group_child_run_count() > 1).then(
                                    || -> Element<'_, Message> {
                                        row![
                                            text("文字列").size(10),
                                            pick_list(
                                                (1..=self.group_child_run_count())
                                                    .collect::<Vec<_>>(),
                                                Some(self.group_child_text_run + 1),
                                                |number| Message::GroupChildTextRun(number - 1),
                                            )
                                            .text_size(11)
                                            .padding(3)
                                        ]
                                        .spacing(3)
                                        .align_y(iced::Alignment::Center)
                                        .into()
                                    },
                                ))
                                .spacing(3)
                                .align_y(iced::Alignment::Center),
                        ));
                    }
                    if self.ribbon_tab == "図形の書式" {
                        groups = groups.extend(self.shape_run_controls());
                    }
                    if self.ribbon_tab == "図形の書式"
                        && let Some(shape) = self.selected_group_child_shape().filter(|shape| {
                            !shape.text_layout_unsupported && !shape.text.is_empty()
                        })
                    {
                        let horizontal =
                            match shape.paragraph_alignments.get(self.group_child_paragraph) {
                                Some(ParagraphAlignment::Center) => "中央",
                                Some(ParagraphAlignment::Right) => "右",
                                Some(ParagraphAlignment::Justify) => "両端",
                                Some(ParagraphAlignment::Distributed) => "均等",
                                _ => "左",
                            };
                        let vertical = match shape.vertical_alignment.as_str() {
                            "center" => "中央",
                            "bottom" => "下",
                            _ => "上",
                        };
                        if let Some((_, paragraph)) = self.active_shape_paragraph() {
                            groups = groups.extend(self.shape_paragraph_controls(
                                paragraph,
                                shape.text_word_art_rtl.is_none(),
                            ));
                        }
                        groups = groups.push(separator()).push(group(
                            "文字配置",
                            row![
                                text("横").size(10),
                                pick_list(
                                    ["左", "中央", "右", "両端", "均等"],
                                    Some(horizontal),
                                    |s| Message::ShapeAlign(s.into())
                                )
                                .text_size(11)
                                .padding(3),
                                text("縦").size(10),
                                pick_list(["上", "中央", "下"], Some(vertical), |s| {
                                    Message::ShapeVertical(s.into())
                                })
                                .text_size(11)
                                .padding(3),
                            ]
                            .extend((shape.text.len() > 1).then(|| -> Element<'_, Message> {
                                row![
                                    text("段落").size(10),
                                    pick_list(
                                        (1..=shape.text.len()).collect::<Vec<_>>(),
                                        Some(self.group_child_paragraph + 1),
                                        |number| Message::GroupChildParagraph(number - 1)
                                    )
                                    .text_size(11)
                                    .padding(3),
                                ]
                                .spacing(3)
                                .align_y(iced::Alignment::Center)
                                .into()
                            }))
                            .spacing(4)
                            .align_y(iced::Alignment::Center),
                        ));
                    }
                    if self.ribbon_tab == "図形の書式"
                        && let Some(shape) = self.selected_group_child_shape()
                        && !shape.text_layout_unsupported
                        && let Some(paragraph) = shape.text.first()
                    {
                        let mut fields = row![].spacing(4).align_y(iced::Alignment::Center);
                        for (index, label) in ["左", "上", "右", "下"].into_iter().enumerate() {
                            fields = fields.push(text(label).size(10)).push(
                                text_input("pt", &self.group_text_margins[index])
                                    .on_input(move |value| {
                                        Message::GroupTextMarginDraft(index, value)
                                    })
                                    .on_submit(Message::ApplyGroupTextMargins)
                                    .size(11)
                                    .padding(3)
                                    .width(41),
                            );
                        }
                        groups = groups.push(separator()).push(group(
                            "文字の余白 pt",
                            fields
                                .push(command_toggle(
                                    Save,
                                    "余白適用",
                                    (!self.doc().read_only)
                                        .then_some(Message::ApplyGroupTextMargins),
                                    false,
                                ))
                                .push(
                                    checkbox(paragraph.style.wrap)
                                        .label("折り返す")
                                        .size(13)
                                        .text_size(10)
                                        .on_toggle_maybe(
                                            (!self.doc().read_only)
                                                .then_some(Message::GroupTextWrap),
                                        ),
                                ),
                        ));
                        groups = groups.push(group(
                            "文字の収め方",
                            command_toggle(
                                AutoFit,
                                "自動縮小",
                                (!self.doc().read_only).then_some(Message::ShapeTextAutoFit(
                                    shape.text_font_scale.is_none(),
                                )),
                                shape.text_font_scale.is_some(),
                            ),
                        ));
                        groups = groups.push(group(
                            "文字の向き・回転",
                            self.shape_text_rotation_controls(shape),
                        ));
                    }
                    if self.ribbon_tab == "図形の書式"
                        && let Some(stroke) = self.selected_group_child_line()
                    {
                        groups = groups
                            .push(separator())
                            .push(self.shape_stroke_controls(stroke));
                    }
                    if self.ribbon_tab == "図形の書式"
                        && let Some(shape) = self.selected_group_child_shape()
                    {
                        groups = groups
                            .push(separator())
                            .push(Self::shape_line_end_controls(shape));
                    }
                    if self.ribbon_tab != "挿入"
                        && !self.on_chart_sheet()
                        && let Some((_, print)) = self.selected_drawing_print()
                    {
                        groups = groups.push(separator()).push(group(
                            "印刷",
                            checkbox(print)
                                .label("シートと一緒に印刷")
                                .size(13)
                                .text_size(10)
                                .on_toggle_maybe(
                                    (!self.doc().read_only).then_some(Message::PrintDrawing),
                                ),
                        ));
                    }
                    if let (
                        Some((ribbon, editable)),
                        Some((print, _, _)),
                    ) = (chart_print_ribbon, chart_print)
                    {
                        groups = groups.push(separator()).push(command_toggle(
                            Sheet,
                            "グラフシートへ",
                            editable.then_some(Message::MoveChartToSheet),
                            false,
                        ));
                        let detail_values = self.chart_print_detail_values(&print);
                        let [header, footer] = self.chart_print_header_values(&print);
                        let field = |field: &'static ui_runtime::ChartPrintDetailField| {
                            let index = field.index;
                            row![
                                text(&field.label).size(RIBBON_FIELD_TEXT_SIZE),
                                text_input(
                                    if field.automatic {
                                        ribbon.automatic.as_str()
                                    } else {
                                        ""
                                    },
                                    &detail_values[index]
                                )
                                .on_input_maybe(editable.then_some(move |value| {
                                    Message::ChartPrintDetailsDraft(index, value)
                                }))
                                .on_submit_maybe(
                                    editable.then_some(Message::ApplyChartPrintDetails)
                                )
                                .size(RIBBON_FIELD_TEXT_SIZE)
                                .padding(RIBBON_FIELD_PADDING)
                                .width(ribbon.detail_width),
                            ]
                            .spacing(3)
                            .align_y(iced::Alignment::Center)
                        };
                        groups = groups.push(separator()).push(group(
                            &ribbon.details_group,
                            row![]
                                .extend(ribbon.detail_fields.chunks_exact(2).map(|fields| {
                                    column(fields.iter().map(|item| field(item).into()))
                                        .spacing(3)
                                        .into()
                                }))
                                .push(command_toggle(
                                    Save,
                                    &ribbon.apply_details,
                                    editable.then_some(Message::ApplyChartPrintDetails),
                                    false,
                                ))
                                .push(command_toggle(
                                    Sheet,
                                    &ribbon.reset_page_setup,
                                    editable.then_some(Message::ChartPrintSetup(
                                        ChartPrintOption::InheritSheetPageSetup,
                                    )),
                                    false,
                                ))
                                .spacing(5)
                                .align_y(iced::Alignment::Center),
                        ));
                        groups = groups.push(separator()).push(group(
                            "単独印刷のヘッダー／フッター",
                            row![
                                column![
                                    checkbox(print.header_align_with_margins)
                                        .label("左右余白に合わせる")
                                        .size(13)
                                        .text_size(10)
                                        .on_toggle_maybe(editable.then_some(|value| {
                                            Message::ChartPrintSetup(
                                                ChartPrintOption::HeaderAlignWithMargins(value),
                                            )
                                        })),
                                    checkbox(
                                        print
                                            .header_footer_variants
                                            .as_ref()
                                            .is_some_and(|v| v.different_first)
                                    )
                                    .label("先頭ページを別指定")
                                    .size(13)
                                    .text_size(10)
                                    .on_toggle_maybe(
                                        editable.then_some(|value| {
                                            Message::ChartPrintSetup(
                                                ChartPrintOption::HeaderDifferentFirst(value),
                                            )
                                        })
                                    ),
                                    checkbox(
                                        print
                                            .header_footer_variants
                                            .as_ref()
                                            .is_some_and(|v| v.different_odd_even)
                                    )
                                    .label("偶数ページを別指定")
                                    .size(13)
                                    .text_size(10)
                                    .on_toggle_maybe(
                                        editable.then_some(|value| {
                                            Message::ChartPrintSetup(
                                                ChartPrintOption::HeaderDifferentOddEven(value),
                                            )
                                        })
                                    ),
                                ]
                                .spacing(2),
                                column![
                                    pick_list(
                                        [
                                            ChartPrintHeaderVariant::Ordinary,
                                            ChartPrintHeaderVariant::First,
                                            ChartPrintHeaderVariant::Even
                                        ],
                                        Some(self.chart_header_variant),
                                        Message::ChartPrintHeaderVariant
                                    )
                                    .text_size(10)
                                    .padding(3),
                                    row![
                                        command_toggle(
                                            Save,
                                            "適用",
                                            editable.then_some(Message::ApplyChartPrintHeader),
                                            false
                                        ),
                                        command_toggle(
                                            Sheet,
                                            "シート設定に戻す",
                                            editable.then_some(Message::ChartPrintSetup(
                                                ChartPrintOption::InheritSheetHeader
                                            )),
                                            false
                                        ),
                                    ]
                                    .spacing(2),
                                ]
                                .spacing(2),
                                column![
                                    text_input("ヘッダー", header)
                                        .on_input_maybe(editable.then_some(|value| {
                                            Message::ChartPrintHeaderDraft(0, value)
                                        }))
                                        .on_submit_maybe(
                                            editable.then_some(Message::ApplyChartPrintHeader)
                                        )
                                        .size(11)
                                        .padding(3)
                                        .width(150),
                                    text_input("フッター", footer)
                                        .on_input_maybe(editable.then_some(|value| {
                                            Message::ChartPrintHeaderDraft(1, value)
                                        }))
                                        .on_submit_maybe(
                                            editable.then_some(Message::ApplyChartPrintHeader)
                                        )
                                        .size(11)
                                        .padding(3)
                                        .width(150),
                                ]
                                .spacing(2),
                                column![
                                    text_input("画像ファイルのパス", &self.picture_path)
                                        .on_input_maybe(editable.then_some(Message::PicturePath))
                                        .size(10)
                                        .padding(3)
                                        .width(156),
                                    row![
                                        pick_list(
                                            CHART_HEADER_SLOTS,
                                            Some(CHART_HEADER_SLOTS[self.chart_header_slot]),
                                            Message::ChartPrintPictureSlot
                                        )
                                        .text_size(10)
                                        .padding(3),
                                        command_toggle(
                                            Picture,
                                            "画像",
                                            editable.then_some(Message::ChartPrintPicture(true)),
                                            false
                                        ),
                                        command_toggle(
                                            Erase,
                                            "削除",
                                            editable.then_some(Message::ChartPrintPicture(false)),
                                            false
                                        ),
                                    ]
                                    .spacing(2),
                                ]
                                .spacing(2),
                            ]
                            .spacing(4),
                        ));
                    }
                    if self.ribbon_tab == "グラフの書式"
                        && self.on_chart_sheet()
                        && !self.doc().read_only
                        && let Content::Sheets(sheets) = &self.doc().content
                    {
                        let choices = sheets
                            .iter()
                            .filter(|sheet| {
                                sheet.visibility.visible() && sheet.chart_sheet_print.is_none()
                            })
                            .map(|sheet| sheet.name.clone())
                            .collect::<Vec<_>>();
                        if !choices.is_empty() {
                            groups = groups.push(separator()).push(group(
                                "ワークシートへ移動",
                                pick_list(choices, None::<String>, Message::MoveChartToWorksheet)
                                    .placeholder("移動先のシート")
                                    .text_size(11)
                                    .padding(3)
                                    .width(140),
                            ));
                        }
                    }
                    if self.ribbon_tab == "グラフの書式"
                        && let Content::Sheets(ss) = &self.doc().content
                        && let Some(chart) = self
                            .selected_chart
                            .and_then(|i| ss[self.sheet].charts.get(i))
                    {
                        groups = groups.push(separator()).push(group(
                            "元データ",
                            column![
                                checkbox(!chart.pie.visible_only)
                                    .label("非表示行・列を含める")
                                    .size(13)
                                    .text_size(10)
                                    .on_toggle_maybe(
                                        (!self.doc().read_only)
                                            .then_some(Message::ChartIncludeHidden),
                                    )
                            ]
                            .extend({
                                let locations = self.chart_source_locations(chart, None);
                                (!locations.is_empty()).then(|| {
                                    pick_list(
                                        locations,
                                        None::<ChartSourceLocation>,
                                        Message::GoToChartSource,
                                    )
                                    .placeholder("参照範囲へ移動")
                                    .text_size(10)
                                    .padding(3)
                                    .width(165)
                                    .into()
                                })
                            })
                            .spacing(3),
                        ));
                    }
                    if self.ribbon_tab == "グラフの書式"
                        && let Content::Sheets(ss) = &self.doc().content
                        && let Some(chart) = self
                            .selected_chart
                            .and_then(|i| ss[self.sheet].charts.get(i))
                        && !matches!(chart.kind.as_str(), "円" | "ドーナツ")
                    {
                        groups = groups
                            .push(separator())
                            .extend(self.chart_axis_display_controls(chart))
                            .extend(self.chart_axis_title_controls(chart));
                        groups = groups.extend(self.chart_value_tick_controls(chart));
                        groups = groups.extend(self.chart_category_tick_controls(chart));
                        groups = groups.extend(self.chart_axis_format_controls(chart));
                        if !self.doc().read_only {
                            groups = groups.push(self.chart_axis_label_controls(chart));
                        }
                        if matches!(chart.kind.as_str(), "棒" | "横棒" | "折れ線" | "面")
                            && !self.doc().read_only
                        {
                            groups = groups.extend(self.chart_category_axis_controls(chart));
                            groups = groups.extend([
                                self.scatter_axis_line_controls(0, "項目軸線の書式"),
                                self.scatter_axis_line_controls(1, "数値軸線の書式"),
                            ]);
                        }
                        if chart.category_labels.date_axis
                            && matches!(chart.kind.as_str(), "棒" | "横棒" | "折れ線" | "面")
                            && !self.doc().read_only
                        {
                            groups = groups.extend(self.chart_date_axis_controls(chart));
                        }
                        groups = groups.push(self.chart_scale_controls(chart, false)).extend(
                            chart
                                .shared_axis_series
                                .iter()
                                .any(|member| member.secondary_axis.is_some())
                                .then(|| self.chart_scale_controls(chart, true)),
                        );

                        if matches!(chart.kind.as_str(), "散布図" | "バブル") {
                            if !self.doc().read_only {
                                groups = groups.extend([
                                    self.scatter_axis_line_controls(0, "X軸線の書式"),
                                    self.scatter_axis_line_controls(1, "Y軸線の書式"),
                                ]);
                            }
                            groups = groups.push(self.scatter_x_axis_controls());
                        }
                    }
                    if matches!(self.ribbon_tab, "挿入" | "グラフの書式")
                        && let Content::Sheets(ss) = &self.doc().content
                        && !ss[self.sheet].charts.is_empty()
                    {
                        let choices = ss[self.sheet]
                            .charts
                            .iter()
                            .enumerate()
                            .map(|(i, c)| {
                                format!(
                                    "{}: {}",
                                    i + 1,
                                    c.title.lines().collect::<Vec<_>>().join(" ")
                                )
                            })
                            .collect::<Vec<_>>();
                        let chosen = self.selected_chart.and_then(|i| choices.get(i)).cloned();
                        groups = groups.push(separator()).push(group(
                            "配置するグラフ",
                            pick_list(choices, chosen, Message::ChartChoice)
                                .placeholder("グラフを選択")
                                .text_size(11)
                                .padding(4)
                                .width(170),
                        ));
                        if self.ribbon_tab == "グラフの書式"
                            && let Some(chart) = self
                                .selected_chart
                                .and_then(|index| ss[self.sheet].charts.get(index))
                        {
                            groups = groups.push(self.chart_title_layout_controls(
                                chart,
                                ChartTitleTarget::Main,
                                "タイトル位置 %",
                            ));
                            groups = groups.extend((!self.on_chart_sheet()).then(|| {
                                group(
                                    "グラフ位置 / 大きさ pt",
                                    self.drawing_size_fields(),
                                )
                            }));
                        }
                    }
                    if matches!(self.ribbon_tab, "挿入" | "グラフの書式")
                        && let Content::Sheets(ss) = &self.doc().content
                        && let Some(chart) = self
                            .selected_chart
                            .and_then(|i| ss[self.sheet].charts.get(i))
                        && matches!(chart.kind.as_str(), "円" | "ドーナツ")
                    {
                        let ring = self
                            .pie_edit_ring
                            .checked_sub(1)
                            .and_then(|index| chart.pie.doughnut_rings.get(index));
                        let explosion = ring.map_or(chart.pie.explosion, |ring| ring.explosion);
                        let mut explosion_options = column![].spacing(2);
                        if !chart.pie.doughnut_rings.is_empty() {
                            explosion_options = explosion_options.push(hint(
                                pick_list(
                                    (1..=chart.pie.doughnut_rings.len() + 1).collect::<Vec<_>>(),
                                    Some(if ring.is_some() {
                                        self.pie_edit_ring + 1
                                    } else {
                                        1
                                    }),
                                    |index| Message::PieEditRing(index - 1),
                                )
                                .text_size(10)
                                .padding([2, 5])
                                .width(64),
                                "系列名・範囲・ラベル・切り離しを編集するリング（1 が最内側）",
                            ));
                        }
                        explosion_options = explosion_options
                            .push(self.pie_explosion_control(false, &explosion.to_string()));
                        if chart.kind == "ドーナツ" {
                            let current = ring
                                .map_or(Some(chart.range.as_str()), |ring| ring.range.as_deref());
                            explosion_options = explosion_options.push(
                                row![
                                    hint(
                                        text_input(
                                            "A1:B6",
                                            self.pie_ring_range_input
                                                .as_deref()
                                                .or(current)
                                                .unwrap_or_default()
                                        )
                                        .on_input(Message::PieRingRangeDraft)
                                        .on_submit(Message::ApplyPieRingRange)
                                        .size(10)
                                        .padding(3)
                                        .width(86),
                                        "選択したリングのカテゴリ列と値列を同じシート内で指定",
                                    ),
                                    compact(Save, "範囲適用", Message::ApplyPieRingRange),
                                    hint(
                                        compact(Add, "リング追加", Message::AddPieRing),
                                        "範囲欄に追加するデータ範囲を入力して外側に追加",
                                    ),
                                ]
                                .spacing(3)
                                .align_y(iced::Alignment::Center),
                            );
                            if !chart.pie.doughnut_rings.is_empty() {
                                explosion_options =
                                    explosion_options.push(self.pie_ring_order_controls(chart));
                            }
                        }
                        if self.ribbon_tab == "挿入" {
                            let kind = if chart.kind == "ドーナツ" {
                                K::Doughnut
                            } else {
                                K::Pie
                            };
                            let plan =
                                ui_runtime::chart_source_plan(kind, false, self.doc().read_only);
                            if let Some(doughnut) = plan.pie_geometry {
                                groups =
                                    groups.push(separator()).push(self.pie_geometry_group(doughnut));
                            }
                        }
                        groups = groups.push(separator()).push(group(
                            if chart.kind == "ドーナツ" {
                                "リングと切り離し"
                            } else {
                                "扇形の切り離し"
                            },
                            explosion_options,
                        ));
                        groups = groups
                            .push(separator())
                            .push(self.pie_ring_name_controls(chart));
                        let label = &ring.map_or(&chart.pie.labels, |ring| &ring.labels).default;
                        groups = groups
                            .push(self.pie_label_controls(label))
                            .push(separator())
                            .push(self.pie_label_text_controls(label));
                        let point = self
                            .pie_label_point
                            .trim()
                            .parse::<u32>()
                            .ok()
                            .and_then(|n| n.checked_sub(1));
                        let explosions =
                            ring.map_or(&chart.pie.point_explosions, |ring| &ring.point_explosions);
                        let point_explosion = point
                            .and_then(|point| explosions.get(&point))
                            .map(u32::to_string)
                            .unwrap_or_default();
                        let point_labels = ring.map_or(&chart.pie.labels, |ring| &ring.labels);
                        groups = groups.push(separator()).push(group(
                            "個別ラベル",
                            self.pie_custom_label_controls(point_labels, Some(&point_explosion)),
                        ));
                        groups = groups.push(self.pie_leader_controls(chart));
                    }
                    if matches!(self.ribbon_tab, "挿入" | "画像の書式")
                        && let Content::Sheets(ss) = &self.doc().content
                        && !ss[self.sheet].pictures.is_empty()
                    {
                        let choices = ss[self.sheet]
                            .pictures
                            .iter()
                            .enumerate()
                            .map(|(i, p)| format!("{}: {}", i + 1, p.name))
                            .collect::<Vec<_>>();
                        let chosen = self.selected_picture.and_then(|i| choices.get(i)).cloned();
                        groups = groups.push(separator()).push(group(
                            "配置する画像",
                            pick_list(choices, chosen, Message::PictureChoice)
                                .placeholder("画像を選択")
                                .text_size(11)
                                .padding(4)
                                .width(170),
                        ));
                        if self.ribbon_tab == "画像の書式"
                            && let Some(i) = self.selected_picture
                            && let Some(p) = ss[self.sheet].pictures.get(i)
                        {
                            groups = groups
                                .push(group(
                                    "画像位置 / 大きさ pt",
                                    self.drawing_size_fields(),
                                ))
                                .push(group(
                                    "トリミング %",
                                    row![
                                        column![
                                            small_field(
                                                "左",
                                                &(p.crop[0] * 100.).to_string(),
                                                |s| Message::PictureCrop(0, s),
                                                40.
                                            ),
                                            small_field(
                                                "右",
                                                &(p.crop[2] * 100.).to_string(),
                                                |s| Message::PictureCrop(2, s),
                                                40.
                                            )
                                        ]
                                        .spacing(4),
                                        column![
                                            small_field(
                                                "上",
                                                &(p.crop[1] * 100.).to_string(),
                                                |s| Message::PictureCrop(1, s),
                                                40.
                                            ),
                                            small_field(
                                                "下",
                                                &(p.crop[3] * 100.).to_string(),
                                                |s| Message::PictureCrop(3, s),
                                                40.
                                            )
                                        ]
                                        .spacing(4)
                                    ]
                                    .spacing(8),
                                ))
                                .push(group(
                                    "回転 / 反転",
                                    row![
                                        small_field(
                                            "角度°",
                                            &self.picture_rotation,
                                            Message::PictureRotation,
                                            54.
                                        ),
                                        command(
                                            FlipHorizontal,
                                            "左右反転",
                                            Message::FlipPicture(true)
                                        ),
                                        command(
                                            FlipVertical,
                                            "上下反転",
                                            Message::FlipPicture(false)
                                        ),
                                        command(Remove, "画像削除", Message::RemovePicture)
                                    ]
                                    .spacing(2),
                                ))
                                .push(group(
                                    "透明度 / 色",
                                    row![
                                        text_input("0–100 %", &self.picture_transparency)
                                            .size(14)
                                            .padding(3)
                                            .width(84)
                                            .on_input(Message::PictureTransparencyDraft)
                                            .on_submit(Message::ApplyPictureTransparency),
                                        command_toggle(
                                            Picture,
                                            "グレー",
                                            (!self.doc().read_only)
                                                .then_some(Message::TogglePictureGrayscale),
                                            p.grayscale == Some(true),
                                        ),
                                    ]
                                    .spacing(4)
                                    .align_y(iced::Alignment::Center),
                                ))
                                .push(self.picture_luminance_controls());
                        }
                    }
                    if matches!(self.ribbon_tab, "挿入" | "図形の書式")
                        && let Content::Sheets(ss) = &self.doc().content
                        && !ss[self.sheet].shapes.is_empty()
                    {
                        let choices = ss[self.sheet]
                            .shapes
                            .iter()
                            .enumerate()
                            .map(|(i, s)| format!("{}: {}", i + 1, s.name))
                            .collect::<Vec<_>>();
                        let selected = self.selected_shape.and_then(|i| choices.get(i)).cloned();
                        groups = groups.push(separator()).push(group(
                            "選択する図形",
                            pick_list(choices, selected, Message::ShapeChoice)
                                .placeholder("図形を選択")
                                .text_size(11)
                                .padding(4)
                                .width(140),
                        ));
                        if self.ribbon_tab == "図形の書式"
                            && let Some(i) = self.selected_shape
                            && let Some(shape) = ss[self.sheet].shapes.get(i)
                        {
                            groups = groups
                                .push(group(
                                    "形状",
                                    row![
                                        pick_list(
                                            crate::shapes::PRESETS
                                                .iter()
                                                .map(|(label, _)| label.to_string())
                                                .collect::<Vec<_>>(),
                                            Some(self.shape_kind.clone()),
                                            Message::ShapeKind
                                        )
                                        .text_size(11)
                                        .padding(4)
                                        .width(110),
                                        command(Remove, "図形削除", Message::RemoveShape)
                                    ]
                                    .spacing(4),
                                ))
                                .extend(
                                    [
                                        (PolygonAdjustment::Vertical, "形状の縦倍率"),
                                        (PolygonAdjustment::Horizontal, "形状の横倍率"),
                                        (PolygonAdjustment::Corner, "角の切り込み"),
                                        (PolygonAdjustment::FirstCornerPair, "上側の切り込み"),
                                        (PolygonAdjustment::SecondCornerPair, "下側の切り込み"),
                                    ]
                                    .into_iter()
                                    .filter_map(
                                        |(adjustment, title)| {
                                            let default =
                                                adjustment.default_value(&shape.geometry)?;
                                            let title = match (&shape.geometry, adjustment) {
                                                (
                                                    ShapeGeometry::Preset(name)
                                                    | ShapeGeometry::AdjustedPreset { name, .. },
                                                    PolygonAdjustment::FirstCornerPair,
                                                ) if name == "round2SameRect" => "上側の丸み",
                                                (
                                                    ShapeGeometry::Preset(name)
                                                    | ShapeGeometry::AdjustedPreset { name, .. },
                                                    PolygonAdjustment::SecondCornerPair,
                                                ) if name == "round2SameRect" => "下側の丸み",
                                                (
                                                    ShapeGeometry::Preset(name)
                                                    | ShapeGeometry::AdjustedPreset { name, .. },
                                                    PolygonAdjustment::FirstCornerPair,
                                                ) if name == "round2DiagRect" => "左上・右下の丸み",
                                                (
                                                    ShapeGeometry::Preset(name)
                                                    | ShapeGeometry::AdjustedPreset { name, .. },
                                                    PolygonAdjustment::SecondCornerPair,
                                                ) if name == "round2DiagRect" => "右上・左下の丸み",
                                                (
                                                    ShapeGeometry::Preset(name)
                                                    | ShapeGeometry::AdjustedPreset { name, .. },
                                                    PolygonAdjustment::Corner,
                                                ) if name == "round1Rect" => "右上の丸み",
                                                (
                                                    ShapeGeometry::Preset(name)
                                                    | ShapeGeometry::AdjustedPreset { name, .. },
                                                    PolygonAdjustment::Corner,
                                                ) if name == "roundRect" => "角の丸み",
                                                (
                                                    ShapeGeometry::Preset(name)
                                                    | ShapeGeometry::AdjustedPreset { name, .. },
                                                    PolygonAdjustment::FirstCornerPair,
                                                ) if name == "snipRoundRect" => "左上の角丸",
                                                (
                                                    ShapeGeometry::Preset(name)
                                                    | ShapeGeometry::AdjustedPreset { name, .. },
                                                    PolygonAdjustment::SecondCornerPair,
                                                ) if name == "snipRoundRect" => "右上の切り込み",
                                                (
                                                    ShapeGeometry::Preset(name)
                                                    | ShapeGeometry::AdjustedPreset { name, .. },
                                                    PolygonAdjustment::FirstCornerPair,
                                                ) if name == "snip2DiagRect" => {
                                                    "左上・右下の切り込み"
                                                }
                                                (
                                                    ShapeGeometry::Preset(name)
                                                    | ShapeGeometry::AdjustedPreset { name, .. },
                                                    PolygonAdjustment::SecondCornerPair,
                                                ) if name == "snip2DiagRect" => {
                                                    "右上・左下の切り込み"
                                                }
                                                _ => title,
                                            };
                                            let value =
                                                self.shape_factor_value(shape, adjustment, default);
                                            let reference =
                                                if default == 0 { 16_667 } else { default };
                                            let percentages: &[u32] = match adjustment {
                                                PolygonAdjustment::Vertical
                                                | PolygonAdjustment::Horizontal => {
                                                    &[50, 75, 100, 125, 150]
                                                }
                                                _ => &[0, 50, 75, 100, 125, 150],
                                            };
                                            let preset =
                                                percentages.iter().copied().find(|&percent| {
                                                    value == (reference * percent as i32 + 50) / 100
                                                });
                                            let mut labels: Vec<_> = percentages
                                                .iter()
                                                .map(|percent| format!("{percent}%"))
                                                .collect();
                                            let selected = if let Some(percent) = preset {
                                                format!("{percent}%")
                                            } else {
                                                // Keep enough decimal places to recover the integer DrawingML value.
                                                let label = shape_factor_label(value, reference);
                                                labels.insert(0, label.clone());
                                                label
                                            };
                                            Some(group(
                                                title,
                                                row![
                                                    pick_list(
                                                        labels,
                                                        Some(selected.clone()),
                                                        move |label: String| {
                                                            let percent = label
                                                                .trim_end_matches('%')
                                                                .parse()
                                                                .unwrap_or(u32::MAX);
                                                            Message::ShapeFactor(
                                                                adjustment, percent,
                                                            )
                                                        }
                                                    )
                                                    .text_size(11)
                                                    .padding(4),
                                                    text_input(
                                                        "%",
                                                        self.shape_factor_drafts
                                                            .get(&adjustment)
                                                            .map_or(
                                                                selected.as_str(),
                                                                String::as_str
                                                            )
                                                    )
                                                    .on_input_maybe(
                                                        (!self.doc().read_only).then_some(
                                                            move |value| Message::ShapeFactorDraft(
                                                                adjustment, value
                                                            )
                                                        )
                                                    )
                                                    .on_submit(Message::ApplyShapeFactor(
                                                        adjustment
                                                    ))
                                                    .size(11)
                                                    .padding(4)
                                                    .width(64)
                                                ]
                                                .spacing(3),
                                            ))
                                        },
                                    ),
                                )
                                .extend(self.shape_guide_group(shape))
                                .push(separator())
                                .push(group(
                                    "位置 / 大きさ pt",
                                    self.drawing_size_fields(),
                                ))
                                .push(separator())
                                .push(group(
                                    "回転 / 反転",
                                    column![
                                        small_field(
                                            "角度°",
                                            &self.shape_rotation,
                                            Message::ShapeRotation,
                                            54.
                                        ),
                                        row![
                                            compact(
                                                FlipHorizontal,
                                                "左右反転",
                                                Message::FlipShape(true)
                                            ),
                                            compact(
                                                FlipVertical,
                                                "上下反転",
                                                Message::FlipShape(false)
                                            )
                                        ]
                                        .spacing(3)
                                    ]
                                    .spacing(4),
                                ))
                                .push(separator())
                                .push(group(
                                    "塗り / 線",
                                    column![
                                        row![
                                            small_field(
                                                "塗り",
                                                &self.shape_fill,
                                                Message::ShapeFill,
                                                76.
                                            ),
                                            small_field(
                                                "不透明%",
                                                &shape
                                                    .fill
                                                    .map(|c| format!(
                                                        "{:.1}",
                                                        c[3] as f32 / 255. * 100.
                                                    ))
                                                    .unwrap_or_else(|| "0".into()),
                                                |s| Message::ShapeOpacity(false, s),
                                                44.
                                            )
                                        ]
                                        .spacing(6),
                                        row![
                                            small_field(
                                                "線",
                                                &self.shape_line,
                                                Message::ShapeLine,
                                                76.
                                            ),
                                            small_field(
                                                "太さ",
                                                &self.shape_line_width,
                                                Message::ShapeLineWidth,
                                                44.
                                            ),
                                            small_field(
                                                "不透明%",
                                                &shape
                                                    .stroke
                                                    .as_ref()
                                                    .map(|s| format!(
                                                        "{:.1}",
                                                        s.color[3] as f32 / 255. * 100.
                                                    ))
                                                    .unwrap_or_else(|| "0".into()),
                                                |s| Message::ShapeOpacity(true, s),
                                                44.
                                            )
                                        ]
                                        .spacing(6)
                                    ]
                                    .spacing(4),
                                ))
                                .push(separator());
                            let editable = !shape.shadow_locked && !self.doc().read_only;
                            let mut effects = row![command_toggle(
                                Shape,
                                "影",
                                editable.then_some(Message::ToggleShapeShadow),
                                shape.shadow.is_some(),
                            )]
                            .spacing(3)
                            .align_y(iced::Alignment::Center);
                            if let Some(shadow) = &shape.shadow {
                                let [x, y] = shadow.offset;
                                let current = format!(
                                    "{:.2}, {:.2}, {:.2}",
                                    y.atan2(x).to_degrees().rem_euclid(360.),
                                    x.hypot(y),
                                    shadow.blur
                                );
                                let [r, g, b, alpha] = shadow.color;
                                let paint = format!(
                                    "#{r:02X}{g:02X}{b:02X}, {:.1}",
                                    f32::from(alpha) * 100. / 255.
                                );
                                let transform = format!(
                                    "{:.2}, {:.2}, {:.2}, {:.2}",
                                    shadow.scale[0] * 100.,
                                    shadow.scale[1] * 100.,
                                    shadow.skew[0].atan().to_degrees(),
                                    shadow.skew[1].atan().to_degrees()
                                );
                                let alignment = self.shape_shadow_alignment_draft.or_else(|| {
                                    SHADOW_ALIGNMENTS.iter().find_map(|&(label, point)| {
                                        (point == shadow.alignment).then_some(label)
                                    })
                                });
                                effects = effects
                                    .push(hint(
                                        text_input(
                                            "方向, 距離, ぼかし",
                                            self.shape_shadow_draft.as_deref().unwrap_or(&current),
                                        )
                                        .on_input_maybe(
                                            editable.then_some(Message::ShapeShadowDraft),
                                        )
                                        .on_submit(Message::ApplyShapeShadow)
                                        .size(11)
                                        .padding(3)
                                        .width(126),
                                        "方向（度）、距離（pt）、ぼかし（pt）",
                                    ))
                                    .push(hint(
                                        text_input(
                                            "色, 不透明度",
                                            self.shape_shadow_paint_draft
                                                .as_deref()
                                                .unwrap_or(&paint),
                                        )
                                        .on_input_maybe(
                                            editable.then_some(Message::ShapeShadowPaintDraft),
                                        )
                                        .on_submit(Message::ApplyShapeShadow)
                                        .size(11)
                                        .padding(3)
                                        .width(110),
                                        "色（#RRGGBB）、不透明度（%）",
                                    ))
                                    .push(hint(
                                        text_input(
                                            "倍率・傾斜",
                                            self.shape_shadow_transform_draft
                                                .as_deref()
                                                .unwrap_or(&transform),
                                        )
                                        .on_input_maybe(
                                            editable.then_some(Message::ShapeShadowTransformDraft),
                                        )
                                        .on_submit(Message::ApplyShapeShadow)
                                        .size(11)
                                        .padding(3)
                                        .width(150),
                                        "横倍率（%）、縦倍率（%）、横傾斜（度）、縦傾斜（度）",
                                    ))
                                    .extend(editable.then(|| {
                                        hint(
                                            pick_list(
                                                SHADOW_ALIGNMENTS.map(|(label, _)| label),
                                                alignment,
                                                Message::ShapeShadowAlignmentDraft,
                                            )
                                            .placeholder("基準位置")
                                            .text_size(11)
                                            .padding(3)
                                            .width(58),
                                            "影の拡縮・傾斜の基準位置",
                                        )
                                    }))
                                    .push(command_toggle(
                                        Redo,
                                        "回転に追従",
                                        editable.then_some(Message::ToggleShapeShadowRotation),
                                        shadow.rotate_with_shape,
                                    ))
                                    .push(command_toggle(
                                        Save,
                                        "適用",
                                        (editable
                                            && (self.shape_shadow_draft.is_some()
                                                || self.shape_shadow_paint_draft.is_some()
                                                || self.shape_shadow_transform_draft.is_some()
                                                || self.shape_shadow_alignment_draft.is_some()))
                                        .then_some(Message::ApplyShapeShadow),
                                        false,
                                    ));
                            }
                            groups = groups.push(group("効果", effects)).push(separator());
                            let editable = !shape.glow_locked && !self.doc().read_only;
                            let mut glow_controls = row![command_toggle(
                                Fill,
                                "光彩",
                                editable.then_some(Message::ToggleShapeGlow),
                                shape.glow.is_some(),
                            )]
                            .spacing(3)
                            .align_y(iced::Alignment::Center);
                            if let Some(glow) = &shape.glow {
                                let [r, g, b, alpha] = glow.color;
                                let current = format!(
                                    "{:.2}, #{r:02X}{g:02X}{b:02X}, {:.1}",
                                    glow.radius,
                                    f32::from(alpha) * 100. / 255.
                                );
                                glow_controls = glow_controls
                                    .push(hint(
                                        text_input(
                                            "半径, 色, 不透明度",
                                            self.shape_glow_draft.as_deref().unwrap_or(&current),
                                        )
                                        .on_input_maybe(editable.then_some(Message::ShapeGlowDraft))
                                        .on_submit(Message::ApplyShapeGlow)
                                        .size(11)
                                        .padding(3)
                                        .width(132),
                                        "半径（pt）、色（#RRGGBB）、不透明度（%）",
                                    ))
                                    .push(command_toggle(
                                        Save,
                                        "適用",
                                        (editable && self.shape_glow_draft.is_some())
                                            .then_some(Message::ApplyShapeGlow),
                                        false,
                                    ));
                            }
                            groups = groups.push(group("光彩", glow_controls)).push(separator());
                            let editable = !shape.soft_edge_locked && !self.doc().read_only;
                            let radius = format!("{:.2}", shape.soft_edge);
                            groups = groups
                                .push(group(
                                    "輪郭ぼかし",
                                    row![
                                        hint(
                                            text_input(
                                                "半径",
                                                self.shape_soft_edge_draft
                                                    .as_deref()
                                                    .unwrap_or(&radius)
                                            )
                                            .on_input_maybe(
                                                editable.then_some(Message::ShapeSoftEdgeDraft)
                                            )
                                            .on_submit(Message::ApplyShapeSoftEdge)
                                            .size(11)
                                            .padding(3)
                                            .width(48),
                                            "輪郭ぼかしの半径（pt）、0で解除"
                                        ),
                                        command_toggle(
                                            Save,
                                            "適用",
                                            (editable && self.shape_soft_edge_draft.is_some())
                                                .then_some(Message::ApplyShapeSoftEdge),
                                            false
                                        )
                                    ]
                                    .spacing(3)
                                    .align_y(iced::Alignment::Center),
                                ))
                                .push(separator());
                            if let Some(stroke) = &shape.stroke {
                                groups = groups
                                    .push(self.shape_stroke_controls(stroke))
                                    .push(separator());
                                if shape.line_ends.iter().any(Option::is_some)
                                    || match &shape.geometry {
                                        ShapeGeometry::Preset(name)
                                        | ShapeGeometry::AdjustedPreset { name, .. } => {
                                            crate::shapes::is_connector_preset(name)
                                        }
                                        ShapeGeometry::Custom(path) => {
                                            !path.contains(&PathCommand::Close)
                                        }
                                        ShapeGeometry::Layered(paths) => paths.iter().any(|path| {
                                            path.stroke
                                                && !path.commands.contains(&PathCommand::Close)
                                        }),
                                    }
                                {
                                    groups = groups
                                        .push(Self::shape_line_end_controls(shape))
                                        .push(separator());
                                }
                            }
                            if !shape.text_layout_unsupported {
                                if let Some((index, paragraph)) = self.active_shape_paragraph() {
                                    if shape.text.len() > 1 {
                                        groups = groups.push(group(
                                            "段落",
                                            pick_list(
                                                (1..=shape.text.len()).collect::<Vec<_>>(),
                                                Some(index + 1),
                                                |number| Message::ShapeParagraphSelect(number - 1),
                                            )
                                            .text_size(11)
                                            .padding(3)
                                            .width(54),
                                        ));
                                    }
                                    groups = groups.extend(self.shape_paragraph_controls(
                                        paragraph,
                                        shape.text_word_art_rtl.is_none(),
                                    ));
                                    if let Some(runs) = shape.text_runs.get(index) {
                                        let count =
                                            runs.iter().filter(|run| !run.protected).count();
                                        if count > 1 {
                                            groups = groups.push(group(
                                                "文字列",
                                                pick_list(
                                                    (1..=count).collect::<Vec<_>>(),
                                                    Some(self.shape_run + 1),
                                                    |number| Message::ShapeRunSelect(number - 1),
                                                )
                                                .text_size(11)
                                                .padding(3)
                                                .width(54),
                                            ));
                                        }
                                        groups = groups.extend(self.shape_run_controls());
                                    }
                                }
                                groups = groups
                                    .push(group(
                                        "図形内の文字",
                                        row![
                                            text_editor(&self.shape_editor)
                                                .on_action(Message::ShapeText)
                                                .size(11)
                                                .padding(4)
                                                .width(210)
                                                .height(58),
                                            command_toggle(
                                                Add,
                                                "段落を分割",
                                                (!self.doc().read_only)
                                                    .then_some(Message::ShapeParagraphBreak),
                                                false
                                            ),
                                        ]
                                        .spacing(2),
                                    ))
                                    .push(group(
                                        "文字書式",
                                        column![
                                            text_input("フォント", &self.font_name)
                                                .on_input(Message::ShapeFont)
                                                .size(11)
                                                .padding(3)
                                                .width(140),
                                            row![
                                                small_field(
                                                    "pt",
                                                    &self.font_size,
                                                    Message::ShapeSize,
                                                    42.
                                                ),
                                                command(Bold, "太字", Message::ShapeBold),
                                                command_toggle(
                                                    AutoFit,
                                                    "自動縮小",
                                                    (!self.doc().read_only
                                                        && !shape.text.is_empty())
                                                    .then_some(Message::ShapeTextAutoFit(
                                                        shape.text_font_scale.is_none()
                                                    )),
                                                    shape.text_font_scale.is_some()
                                                ),
                                                small_field(
                                                    "色",
                                                    &self.shape_text_color,
                                                    Message::ShapeTextColor,
                                                    76.
                                                )
                                            ]
                                            .spacing(4)
                                        ]
                                        .spacing(4),
                                    ))
                                    .push(group(
                                        "文字配置",
                                        column![
                                            pick_list(
                                                vec![
                                                    "左".to_string(),
                                                    "中央".into(),
                                                    "右".into(),
                                                    "均等".into()
                                                ],
                                                Some(
                                                    match shape.paragraph_alignments.first() {
                                                        Some(ParagraphAlignment::Distributed) =>
                                                            "均等",
                                                        Some(ParagraphAlignment::Center) => "中央",
                                                        Some(ParagraphAlignment::Right) => "右",
                                                        None if shape.alignment == "center" =>
                                                            "中央",
                                                        None if shape.alignment == "right" => "右",
                                                        _ => "左",
                                                    }
                                                    .to_string()
                                                ),
                                                Message::ShapeAlign
                                            )
                                            .text_size(11)
                                            .padding(3)
                                            .width(90),
                                            pick_list(
                                                vec!["上".to_string(), "中央".into(), "下".into()],
                                                Some(
                                                    match shape.vertical_alignment.as_str() {
                                                        "center" => "中央",
                                                        "bottom" => "下",
                                                        _ => "上",
                                                    }
                                                    .to_string()
                                                ),
                                                Message::ShapeVertical
                                            )
                                            .text_size(11)
                                            .padding(3)
                                            .width(90),
                                            self.shape_text_rotation_controls(shape),
                                        ]
                                        .spacing(4),
                                    ));
                            }
                        }
                    }
                }
            }
            "データ" => {
                use crate::ui_abi::{self, DataControl, DataGroup, DataSection};
                let mut data_groups: [Option<Element<'_, Message>>; DataGroup::ALL.len()] =
                    std::array::from_fn(|_| None);
                let (top, _, bottom, _) = self.selected_range();
                let table_state = (u8::from(self.doc().package.is_some())
                    * ui_abi::DATA_TABLE_HAS_PACKAGE)
                    | (u8::from(top < bottom) * ui_abi::DATA_TABLE_HAS_ROWS);
                if let Some((item, enabled)) =
                    ui_runtime::data_controls(self.doc().read_only, table_state, DataSection::Table)
                        .next()
                {
                    let spec = ui_runtime::data_button(item);
                    data_groups[DataGroup::Table as usize] = Some(hint(
                        described_command(spec, enabled.then_some(Message::ResizeTableRows))
                            .style(|_, status| command_style(status, false)),
                        &spec.label,
                    ));
                }
                if let Ok(tables) = self.sheet_pivot_tables()
                    && !tables.is_empty()
                {
                    let selected = formats::pivot_cache::table_index_at(&tables, self.selected);
                    let table = &tables[selected.unwrap_or(0)];
                    let cache = if selected.is_some() {
                        formats::pivot_cache::local_cache_for_table(self.doc(), table)
                    } else {
                        Err("ピボットテーブルを選択してください".into())
                    };
                    let refresh = if self.doc().read_only {
                        Err("読み取り専用の文書です".into())
                    } else {
                        cache
                            .as_ref()
                            .map_err(Clone::clone)
                            .and_then(|cache| cache.refresh_schedule(self.doc()))
                    };
                    let source_selection = cache
                        .as_ref()
                        .map_err(Clone::clone)
                        .and_then(|cache| cache.source_selection(self.doc()));
                    let source_label = cache.as_ref().map_or_else(
                        |_| table.source.clone().unwrap_or_else(|| "—".into()),
                        |cache| cache.source_range_label(),
                    );
                    let editable_source = cache
                        .as_ref()
                        .ok()
                        .and_then(|cache| cache.editable_source_range());
                    let source_draft = self
                        .pivot_source_range_draft
                        .as_ref()
                        .filter(|(sheet, cell, _)| (*sheet, *cell) == (self.sheet, self.selected))
                        .map(|(_, _, text)| text.as_str());
                    let schedule = refresh.as_ref().ok().copied();
                    let detail_cell = selected.is_some()
                        && matches!(&self.doc().content, Content::Sheets(sheets)
                            if table.has_detail_cell(&sheets[self.sheet], self.selected));
                    let choices: Vec<_> = tables
                        .iter()
                        .enumerate()
                        .map(|(i, table)| format!("{}: {} ({})", i + 1, table.name, table.location))
                        .collect();
                    let chosen = selected.map(|index| choices[index].clone());
                    let detail = format!(
                        "元データ {}\n行 {}\n列 {}\n値 {}\nフィルター {}\n再集計 {}",
                        source_label,
                        table.rows.join("、"),
                        table.columns.join("、"),
                        table.values.join("、"),
                        table.filters.join("、"),
                        refresh.as_ref().map_or_else(String::as_str, |_| "利用可能"),
                    );
                    let state = (u8::from(refresh.is_ok()) * ui_abi::DATA_PIVOT_CAN_REFRESH)
                        | (u8::from(source_selection.is_ok()) * ui_abi::DATA_PIVOT_HAS_SOURCE)
                        | (u8::from(detail_cell) * ui_abi::DATA_PIVOT_DETAIL_CELL)
                        | (u8::from(schedule == Some(true)) * ui_abi::DATA_PIVOT_SCHEDULED)
                        | (u8::from(editable_source.is_some()) * ui_abi::DATA_PIVOT_EDIT_SOURCE)
                        | (u8::from(source_draft.is_some()) * ui_abi::DATA_PIVOT_SOURCE_DRAFT);
                    let mut chooser = Some((choices, chosen, detail));
                    let actions = row![].spacing(4).extend(
                        ui_runtime::data_controls(
                            self.doc().read_only,
                            state,
                            DataSection::SelectedPivot,
                        )
                        .map(|(item, enabled)| {
                            if matches!(item, DataControl::PivotTableChoice) {
                                let spec = ui_runtime::data_field(item);
                                let (choices, chosen, detail) =
                                    chooser.take().expect("one pivot table chooser");
                                return column![
                                    pick_list(choices, chosen, Message::PivotTableChoice)
                                        .placeholder(&spec.label)
                                        .text_size(spec.text_size)
                                        .padding(spec.padding)
                                        .width(spec.width),
                                    widget::tooltip(
                                        text(format!(
                                            "{} のフィールド",
                                            table.name.chars().take(16).collect::<String>()
                                        ))
                                        .size(spec.label_size),
                                        container(text(detail).size(12))
                                            .padding(7)
                                            .style(container::rounded_box),
                                        widget::tooltip::Position::Bottom
                                    ),
                                ]
                                .spacing(3)
                                .into();
                            }
                            if matches!(item, DataControl::PivotSourceRange) {
                                let spec = ui_runtime::data_field(item);
                                return column![
                                    text(spec.label.as_str()).size(10),
                                    text_input(
                                        "名前 / A1:D20 / 末尾行",
                                        source_draft
                                            .or(editable_source.as_deref())
                                            .unwrap_or_default()
                                    )
                                    .on_input_maybe(
                                        enabled.then_some(Message::PivotSourceRangeDraft)
                                    )
                                    .on_submit_maybe(
                                        enabled.then_some(Message::ApplyPivotSourceRange)
                                    )
                                    .size(spec.text_size)
                                    .padding(spec.padding)
                                    .width(spec.width)
                                ]
                                .spacing(2)
                                .into();
                            }
                            let spec = ui_runtime::data_button(item);
                            let (message, tooltip) = match item {
                                DataControl::PivotRefresh => (
                                    Message::RefreshPivotTable,
                                    refresh
                                        .as_ref()
                                        .err()
                                        .cloned()
                                        .unwrap_or_else(|| "選択したピボットを再集計".into()),
                                ),
                                DataControl::PivotSource => (
                                    Message::GoToPivotSource,
                                    source_selection
                                        .as_ref()
                                        .err()
                                        .cloned()
                                        .unwrap_or_else(|| source_label.clone()),
                                ),
                                DataControl::ApplyPivotSourceRange => (
                                    Message::ApplyPivotSourceRange,
                                    "範囲全体または末尾行の番号を指定して再集計します".into(),
                                ),
                                DataControl::ResetPivotSourceRange => (
                                    Message::ResetPivotSourceRange,
                                    "未適用の入力を現在の元データ範囲に戻します".into(),
                                ),
                                DataControl::PivotDetails => (
                                    Message::ShowPivotDetails,
                                    if detail_cell {
                                        spec.label.clone()
                                    } else {
                                        "明細を表示できるピボットの値セルを選択してください".into()
                                    },
                                ),
                                DataControl::PivotSchedule | DataControl::PivotUnschedule => {
                                    (Message::ToggleSelectedPivotSchedule, spec.label.clone())
                                }
                                _ => unreachable!("unrecognized selected pivot command"),
                            };
                            let selected = matches!(item, DataControl::PivotUnschedule);
                            widget::tooltip(
                                described_command(spec, enabled.then_some(message))
                                    .style(move |_, status| command_style(status, selected)),
                                container(text(tooltip).size(11))
                                    .padding(7)
                                    .style(container::rounded_box),
                                widget::tooltip::Position::Bottom,
                            )
                            .into()
                        }),
                    );
                    data_groups[DataGroup::SelectedPivot as usize] =
                        Some(actions.align_y(iced::Alignment::Center).into());
                    if selected.is_some() {
                        let controls = ui_runtime::data_controls(
                            self.doc().read_only,
                            false,
                            DataSection::PivotPrint,
                        );
                        data_groups[DataGroup::PivotPrint as usize] = Some(
                            row![]
                                .spacing(3)
                                .extend(controls.map(|(item, enabled)| match item {
                                    DataControl::PivotPrintTitles
                                    | DataControl::PivotPrintItems
                                    | DataControl::PivotItemPageBreak => {
                                        let spec = ui_runtime::data_button(item);
                                        let (current, message) =
                                            if matches!(item, DataControl::PivotItemPageBreak) {
                                                (
                                                    formats::pivot_cache::first_row_item_break_setting(
                                                        self.doc(),
                                                        table,
                                                    ),
                                                    Message::TogglePivotItemPageBreak,
                                                )
                                            } else {
                                                let items =
                                                    matches!(item, DataControl::PivotPrintItems);
                                                let current =
                                                    formats::pivot_cache::print_titles_setting(
                                                        self.doc(),
                                                        table,
                                                        items,
                                                    );
                                                let message = if items {
                                                    Message::TogglePivotPrintItems
                                                } else {
                                                    Message::TogglePivotPrintTitles
                                                };
                                                (current, message)
                                            };
                                        let (available, selected) =
                                            ui_runtime::pivot_print_button_state(enabled, current);
                                        hint(
                                            described_command(spec, available.then_some(message))
                                                .style(move |_, status| {
                                                    let mut style = command_style(status, selected);
                                                    if selected && status == button::Status::Disabled {
                                                        style.background =
                                                            Some(Color::from_rgb8(220, 231, 244).into());
                                                    }
                                                    style
                                                }),
                                            &spec.label,
                                        )
                                    }
                                    DataControl::PreviewPivot => {
                                        let spec = ui_runtime::data_button(item);
                                        hint(
                                            described_command(
                                                spec,
                                                enabled.then_some(Message::PreviewPivotTable),
                                            ),
                                            &spec.label,
                                        )
                                    }
                                    _ => unreachable!("unrecognized pivot print control"),
                                }))
                                .into(),
                        );
                    }
                    if selected.is_some() && !self.doc().read_only {
                        let draft = self
                            .pivot_name_draft
                            .as_ref()
                            .filter(|(sheet, cell, _)| {
                                *sheet == self.sheet && *cell == self.selected
                            })
                            .map(|(_, _, name)| name.as_str());
                        let controls = ui_runtime::data_controls(
                            self.doc().read_only,
                            draft.is_some(),
                            DataSection::PivotIdentity,
                        );
                        data_groups[DataGroup::PivotName as usize] = Some(
                            row![]
                                .spacing(3)
                                .extend(controls.map(|(item, enabled)| match item {
                                    DataControl::PivotName => {
                                        let spec = ui_runtime::data_field(item);
                                        text_input(&spec.label, draft.unwrap_or(&table.name))
                                            .on_input_maybe(
                                                enabled.then_some(Message::PivotNameDraft),
                                            )
                                            .on_submit_maybe(
                                                enabled.then_some(Message::ApplyPivotName),
                                            )
                                            .size(spec.text_size)
                                            .padding(spec.padding)
                                            .width(spec.width)
                                            .into()
                                    }
                                    DataControl::ApplyPivotName => {
                                        let spec = ui_runtime::data_button(item);
                                        hint(
                                            described_command(
                                                spec,
                                                enabled.then_some(Message::ApplyPivotName),
                                            )
                                            .style(|_, status| command_style(status, false)),
                                            &spec.label,
                                        )
                                    }
                                    DataControl::PivotStyle => {
                                        use formats::pivot_cache::{
                                            PivotStyleChoice, PivotStyleEdit, PivotStyleFlag,
                                        };
                                        let spec = ui_runtime::data_field(item);
                                        if enabled
                                            && let Ok((choices, current)) =
                                                formats::pivot_cache::style_choices(
                                                    self.doc(),
                                                    table,
                                                )
                                        {
                                            let part = table.part.clone();
                                            let options = ui_runtime::data_controls(
                                                self.doc().read_only,
                                                current != PivotStyleChoice::None,
                                                DataSection::PivotStyleOptions,
                                            );
                                            let flags = formats::pivot_cache::style_flags(
                                                self.doc(),
                                                table,
                                            )
                                            .unwrap_or_default();
                                            let options =
                                                row![]
                                                    .spacing(7)
                                                    .extend(options.map(|(control, editable)| {
                                                    let flag = match control {
                                                        DataControl::PivotStyleRowHeaders => {
                                                            PivotStyleFlag::RowHeaders
                                                        }
                                                        DataControl::PivotStyleColumnHeaders => {
                                                            PivotStyleFlag::ColumnHeaders
                                                        }
                                                        DataControl::PivotStyleRowStripes => {
                                                            PivotStyleFlag::RowStripes
                                                        }
                                                        DataControl::PivotStyleColumnStripes => {
                                                            PivotStyleFlag::ColumnStripes
                                                        }
                                                        _ => unreachable!(
                                                            "unrecognized pivot style option"
                                                        ),
                                                    };
                                                    let part = table.part.clone();
                                                    let field = ui_runtime::data_field(control);
                                                    checkbox(flags[flag as usize])
                                                        .label(&field.label)
                                                        .text_size(field.text_size)
                                                        .size(13)
                                                        .on_toggle_maybe(editable.then_some(
                                                            move |value| {
                                                                Message::ApplyPivotStyle(
                                                                    part.clone(),
                                                                    PivotStyleEdit::Flag(
                                                                        flag, value,
                                                                    ),
                                                                )
                                                            },
                                                        ))
                                                        .into()
                                                }));
                                            column![
                                                hint(
                                                    pick_list(
                                                        choices,
                                                        Some(current),
                                                        move |choice| {
                                                            Message::ApplyPivotStyle(
                                                                part.clone(),
                                                                PivotStyleEdit::Name(choice),
                                                            )
                                                        }
                                                    )
                                                    .text_size(spec.text_size)
                                                    .padding(spec.padding)
                                                    .width(spec.width),
                                                    &spec.label,
                                                ),
                                                options
                                            ]
                                            .spacing(3)
                                            .into()
                                        } else {
                                            text(&spec.label).size(spec.text_size).into()
                                        }
                                    }
                                    _ => unreachable!("unrecognized pivot identity control"),
                                }))
                                .into(),
                        );
                    }
                    for (kind, group, section) in [
                        (
                            formats::pivot_cache::CaptionKind::Error,
                            DataGroup::PivotError,
                            DataSection::PivotErrorCaption,
                        ),
                        (
                            formats::pivot_cache::CaptionKind::Missing,
                            DataGroup::PivotMissing,
                            DataSection::PivotMissingCaption,
                        ),
                    ] {
                        if selected.is_none() || self.doc().read_only {
                            break;
                        }
                        let Some((caption_enabled, caption)) =
                            formats::pivot_cache::caption_settings(self.doc(), table, kind)
                        else {
                            continue;
                        };
                        let mut fields = column![].spacing(3);
                        let mut actions = row![].spacing(4);
                        let selected = caption_enabled
                            && (!caption.is_empty()
                                || matches!(kind, formats::pivot_cache::CaptionKind::Error));
                        for (item, enabled) in
                            ui_runtime::data_controls(self.doc().read_only, false, section)
                        {
                            match item {
                                DataControl::PivotErrorCaption
                                | DataControl::PivotMissingCaption => {
                                    let spec = ui_runtime::data_field(item);
                                    fields = fields.push(
                                        text_input(
                                            &spec.label,
                                            self.pivot_caption_drafts[kind.index()]
                                                .as_deref()
                                                .unwrap_or(&caption),
                                        )
                                        .on_input_maybe(enabled.then_some(move |text| {
                                            Message::PivotCaptionDraft(kind, text)
                                        }))
                                        .on_submit_maybe(
                                            enabled
                                                .then_some(Message::ApplyPivotCaption(kind, true)),
                                        )
                                        .size(spec.text_size)
                                        .padding(spec.padding)
                                        .width(spec.width),
                                    );
                                }
                                DataControl::ApplyPivotCaption | DataControl::ResetPivotCaption => {
                                    let spec = ui_runtime::data_button(item);
                                    let apply = matches!(item, DataControl::ApplyPivotCaption);
                                    actions = actions.push(hint(
                                        described_command(
                                            spec,
                                            enabled
                                                .then_some(Message::ApplyPivotCaption(kind, apply)),
                                        )
                                        .style(
                                            move |_, status| {
                                                command_style(status, apply && selected)
                                            },
                                        ),
                                        &spec.label,
                                    ));
                                }
                                _ => unreachable!("unrecognized pivot caption control"),
                            }
                        }
                        data_groups[group as usize] = Some(fields.push(actions).into());
                    }
                    if schedule.is_some() && !table.values.is_empty() {
                        let field = self.pivot_value_field.min(table.values.len() - 1);
                        let fields: Vec<_> = table
                            .values
                            .iter()
                            .enumerate()
                            .map(|(index, name)| format!("{}: {name}", index + 1))
                            .collect();
                        let choice = fields[field].clone();
                        if let Some((mode, method)) =
                            formats::pivot_cache::value_settings(self.doc(), table, field)
                        {
                            let mut field_choices = Some((fields, choice));
                            let controls = ui_runtime::data_controls(
                                self.doc().read_only,
                                false,
                                DataSection::PivotValues,
                            )
                            .filter(|(_, enabled)| *enabled)
                            .map(|(item, _)| {
                                let spec = ui_runtime::data_field(item);
                                let picker: Element<'_, Message> = match item {
                                    DataControl::PivotValueField => {
                                        let (fields, choice) =
                                            field_choices.take().expect("one value field chooser");
                                        pick_list(fields, Some(choice), Message::PivotValueField)
                                            .placeholder(&spec.label)
                                            .text_size(spec.text_size)
                                            .padding(spec.padding)
                                            .width(spec.width)
                                            .into()
                                    }
                                    DataControl::PivotValueAggregate => pick_list(
                                        ui_runtime::pivot_aggregate_options(),
                                        ui_runtime::pivot_aggregate_options()
                                            .iter()
                                            .find(|choice| choice.value == method),
                                        move |choice| Message::PivotAggregate(field, choice.value),
                                    )
                                    .placeholder(&spec.label)
                                    .text_size(spec.text_size)
                                    .padding(spec.padding)
                                    .width(spec.width)
                                    .into(),
                                    DataControl::PivotValueDisplay => pick_list(
                                        ui_runtime::pivot_display_options(),
                                        ui_runtime::pivot_display_options()
                                            .iter()
                                            .find(|choice| choice.value == mode),
                                        move |choice| Message::PivotValueDisplay(field, choice.value),
                                    )
                                    .placeholder(&spec.label)
                                    .text_size(spec.text_size)
                                    .padding(spec.padding)
                                    .width(spec.width)
                                    .into(),
                                    _ => unreachable!("unrecognized pivot value control"),
                                };
                                hint(picker, &spec.label)
                            });
                            let format = (!self.doc().read_only).then(|| {
                                let heading = ui_runtime::data_field(DataControl::PivotValueFormatHeading);
                                let preset = ui_runtime::data_field(DataControl::PivotValueFormatPreset);
                                let code = ui_runtime::data_field(DataControl::PivotValueFormatCode);
                                let current = formats::pivot_cache::value_number_format(self.doc(), table, field);
                                let choices = formats::pivot_cache::value_number_format_choices(self.doc(), current);
                                let selected = choices.iter().find(|choice| Some(choice.format) == current).cloned();
                                let draft = self.pivot_number_format_draft.as_ref()
                                    .filter(|(target, _)| *target == (self.active, self.sheet, self.selected, field))
                                    .map(|(_, value)| value.as_str());
                                let input = draft.or_else(|| selected.as_ref().map(|choice| choice.code.as_str())).unwrap_or_default();
                                column![
                                    text(&heading.label).size(heading.text_size),
                                    pick_list(
                                        choices,
                                        selected.clone(),
                                        move |choice: formats::pivot_cache::ValueNumberFormatChoice| Message::PivotValueNumberFormat(
                                            field, choice.format
                                        )
                                    )
                                    .placeholder(&preset.label)
                                    .text_size(preset.text_size)
                                    .padding(preset.padding)
                                    .width(preset.width),
                                    row![text_input(&code.label, input)
                                        .on_input(move |value| Message::PivotValueNumberFormatDraft(field, value))
                                        .on_submit_maybe(draft.map(|_| Message::ApplyPivotValueNumberFormatCode(field)))
                                        .size(code.text_size).padding(code.padding).width(code.width),
                                        compact_toggle(IconKind::Save, "適用", draft.map(|_| Message::ApplyPivotValueNumberFormatCode(field)), false),
                                        compact_toggle(IconKind::Undo, "入力を戻す", draft.map(|_| Message::ResetPivotValueNumberFormatDraft(field)), false),
                                    ].spacing(3)
                                ]
                                .spacing(3)
                            });
                            data_groups[DataGroup::PivotValues as usize] = Some(
                                row![column![].spacing(3).extend(controls)]
                                    .extend(format.map(Element::from))
                                    .spacing(5)
                                    .into(),
                            );
                        }
                    }
                    if schedule.is_some() && !self.doc().read_only {
                        let pages = formats::pivot_cache::page_settings(self.doc(), table);
                        if !pages.is_empty() {
                            let group = &mut data_groups[DataGroup::PivotValues as usize];
                            *group = Some(
                                row![]
                                    .spacing(4)
                                    .extend(group.take())
                                    .extend(pages.into_iter().map(|page| {
                                        let spec =
                                            ui_runtime::data_field(DataControl::PivotPageItems);
                                        let apply =
                                            ui_runtime::data_field(DataControl::PivotPageApply);
                                        let tab = &self.tabs[self.active];
                                        let target = PivotPageTarget {
                                            tab: tab.id.clone(),
                                            part: page.part.clone(),
                                            field: page.field,
                                        };
                                        let draft = tab.pivot_page_draft.as_ref().filter(
                                            |(draft_target, _)| draft_target == &target,
                                        );
                                        let checked = draft.map_or_else(
                                            || page.checked_items(),
                                            |(_, items)| items.clone(),
                                        );
                                        let checked_count = checked.len();
                                        let marked: Vec<_> = page
                                            .options
                                            .iter()
                                            .filter_map(|option| {
                                                let index = option.item?;
                                                Some(
                                                    option.clone().marked(checked.contains(&index)),
                                                )
                                            })
                                            .collect();
                                        let apply_message = draft
                                            .filter(|(_, items)| !items.is_empty())
                                            .map(|(target, items)| {
                                                Message::ApplyPivotPageChoices(
                                                    target.clone(),
                                                    items.clone(),
                                                )
                                            });
                                        let single_target = target.clone();
                                        column![
                                            text(page.name.clone()).size(spec.label_size),
                                            container(
                                                pick_list(page.options, page.selected, move |choice| {
                                                    Message::PivotPageSelect(single_target.clone(), choice.item)
                                                })
                                                .placeholder(page.name)
                                                .text_size(spec.text_size)
                                                .text_shaping(iced::advanced::text::Shaping::Advanced)
                                                .padding(spec.padding)
                                                .width(Length::Shrink)
                                            ).max_width(spec.width),
                                            row![
                                                container(pick_list(
                                                    marked,
                                                    None::<formats::pivot_cache::PivotPageOption>,
                                                    move |choice| {
                                                        let mut selected = checked.clone();
                                                        let index = choice
                                                            .item
                                                            .expect("an individual filter item");
                                                        if let Some(position) = selected
                                                            .iter()
                                                            .position(|item| *item == index)
                                                        {
                                                            selected.remove(position);
                                                        } else {
                                                            selected.push(index);
                                                        }
                                                        Message::PivotPageDraft(
                                                            target.clone(),
                                                            selected,
                                                        )
                                                    }
                                                )
                                                .placeholder(format!(
                                                    "{} ({})",
                                                    spec.label,
                                                    checked_count
                                                ))
                                                .text_size(spec.text_size)
                                                .text_shaping(iced::advanced::text::Shaping::Advanced)
                                                .padding(spec.padding)
                                                .width(Length::Shrink))
                                                .max_width(spec.width),
                                                command_toggle(
                                                    IconKind::Save,
                                                    &apply.label,
                                                    apply_message,
                                                    false
                                                ),
                                            ]
                                            .spacing(2),
                                        ]
                                        .spacing(2)
                                        .into()
                                    }))
                                    .into(),
                            );
                        }
                    }
                }
                if let Ok(caches) = formats::pivot_cache::document_caches(self.doc())
                    && let Some(first) = caches.first()
                {
                    let pending = self.doc().pivot_refresh_on_load;
                    let scheduled = caches
                        .iter()
                        .filter(|cache| pending.unwrap_or(cache.refresh_on_load))
                        .count();
                    let state = (u8::from(scheduled < caches.len())
                        * ui_abi::DATA_CACHE_CAN_SCHEDULE)
                        | (u8::from(scheduled > 0) * ui_abi::DATA_CACHE_CAN_UNSCHEDULE);
                    let actions = row![].spacing(3).extend(
                        ui_runtime::data_controls(
                            self.doc().read_only,
                            state,
                            DataSection::PivotCaches,
                        )
                        .map(|(item, enabled)| {
                            let message = match item {
                                DataControl::CacheCompare => Message::ComparePivotCacheRecords,
                                DataControl::CacheRefresh => Message::RefreshAllPivotTables,
                                DataControl::CacheSchedule => Message::PivotRefreshOnLoad(true),
                                DataControl::CacheUnschedule => Message::PivotRefreshOnLoad(false),
                                _ => unreachable!("unrecognized pivot cache command"),
                            };
                            let spec = ui_runtime::data_button(item);
                            hint(
                                described_command(spec, enabled.then_some(message))
                                    .style(|_, status| command_style(status, false)),
                                &spec.label,
                            )
                        }),
                    );
                    data_groups[DataGroup::PivotCaches as usize] = Some(
                        row![
                            column![
                                text(format!("次回更新 {scheduled}/{}", caches.len())).size(11),
                                text(first.source.chars().take(24).collect::<String>()).size(9),
                            ]
                            .spacing(4),
                            actions,
                        ]
                        .spacing(3)
                        .align_y(iced::Alignment::Center)
                        .into(),
                    );
                }
                let mut sort_buttons = row![].spacing(2);
                let mut sort_fields = column![].spacing(if single_data { 3 } else { 5 });
                let mut options = row![].spacing(4);
                let mut filter_buttons = row![].spacing(6);
                let mut filter_fields = column![].spacing(6);
                for (item, enabled) in ui_runtime::data_controls(
                    self.doc().read_only,
                    self.filter_active,
                    DataSection::SortAndFilter,
                ) {
                    match item {
                        DataControl::Ascending | DataControl::Descending => {
                            let spec = ui_runtime::data_button(item);
                            let message = Message::Sort(matches!(item, DataControl::Ascending));
                            sort_buttons = sort_buttons.push(hint(
                                described_command(spec, enabled.then_some(message))
                                    .style(|_, status| command_style(status, false)),
                                &spec.label,
                            ));
                        }
                        DataControl::KeyColumn => {
                            let spec = ui_runtime::data_field(item);
                            sort_fields = sort_fields.push(widget::tooltip(
                                text_input(&spec.label, &self.sort_column)
                                    .on_input_maybe(enabled.then_some(Message::SortColumn))
                                    .size(spec.text_size)
                                    .padding(spec.padding)
                                    .width(spec.width),
                                container(text("空欄は選択セルの列、範囲選択時は左端列。A,B は A列、次にB列で並べ替えます。\n+ は昇順、- は降順。例  +A,-C").size(12))
                                    .padding(7).style(container::rounded_box),
                                widget::tooltip::Position::Bottom,
                            ));
                        }
                        DataControl::Header => {
                            let spec = ui_runtime::data_field(item);
                            let header = checkbox(self.sort_header)
                                .on_toggle_maybe(enabled.then_some(Message::SortHeader));
                            if single_data {
                                options = options.push(hint(
                                    header.label("見出し").size(16).spacing(3).text_size(12),
                                    "先頭行を見出しとして並べ替えから除外します",
                                ));
                            } else {
                                sort_fields = sort_fields.push(header.label(&spec.label).text_size(spec.text_size));
                            }
                        }
                        DataControl::SortReading => {
                            let spec = ui_runtime::data_field(item);
                            let reading = checkbox(self.sort_reading)
                                .label(&spec.label)
                                .text_size(spec.text_size)
                                .on_toggle_maybe(enabled.then_some(Message::SortReading));
                            let reading = widget::tooltip(
                                if single_data { reading.size(16).spacing(3).text_size(12) } else { reading },
                                container(text("ルビを使って並べ替えます。読みがない部分は元の文字で比較します。").size(12))
                                    .padding(7).style(container::rounded_box),
                                widget::tooltip::Position::Bottom,
                            );
                            if single_data {
                                options = options.push(reading);
                            } else {
                                sort_fields = sort_fields.push(reading);
                            }
                        }
                        DataControl::FilterQuery => {
                            let spec = ui_runtime::data_field(item);
                            filter_fields = filter_fields.push(widget::tooltip(
                                text_input(&spec.label, &self.filter)
                                    .on_input_maybe(enabled.then_some(Message::Filter))
                                    .size(spec.text_size)
                                    .padding(spec.padding)
                                    .width(spec.width),
                                container(text("文字で行を検索\n@B=東京;D>=10000  地域と金額で絞り込み\n@A:商品  A列に「商品」を含む").size(12))
                                    .padding(7).style(container::rounded_box),
                                widget::tooltip::Position::Bottom,
                            ));
                        }
                        DataControl::FilterInactive | DataControl::FilterActive => {
                            let spec = ui_runtime::data_field(item);
                            let keep = matches!(&self.doc().content, Content::Sheets(ss)
                                if ss.get(self.sheet).is_some_and(|sheet| sheet.view_filter_header));
                            filter_fields = filter_fields.push(widget::tooltip(
                                checkbox(keep)
                                    .label("1行目を残す")
                                    .size(16)
                                    .spacing(5)
                                    .text_size(12)
                                    .on_toggle(Message::FilterHeader),
                                container(text(format!("{}\n1行目を見出しとして、抽出した行と一緒に表示・出力します。", spec.label))
                                    .size(12)).padding(7).style(container::rounded_box),
                                widget::tooltip::Position::Bottom,
                            ));
                        }
                        DataControl::ApplyFilter | DataControl::ClearFilter => {
                            let spec = ui_runtime::data_button(item);
                            filter_buttons = filter_buttons.push(hint(
                                described_command(spec, enabled.then_some(Message::ApplyFilter))
                                    .style(|_, status| command_style(status, false)),
                                &spec.label,
                            ));
                        }
                        _ => unreachable!("summary control in the sorting and filtering plan"),
                    }
                }
                if self.filter_active && !self.doc().read_only {
                    let label = if single_data && self.preview_viewport.width < 1100. {
                        "保存"
                    } else if single_data && self.preview_viewport.width < 1400. {
                        "条件保存"
                    } else {
                        "条件を保存"
                    };
                    filter_buttons = filter_buttons.push(hint(
                        command(Save, label, Message::SaveFilter),
                        "列の条件を Excel のオートフィルターに設定（Ctrl+Shift+L）",
                    ));
                }
                let mut summary_fields = column![].spacing(6);
                let mut summary_buttons = column![];
                let mut pivot_buttons = row![];
                for (item, enabled) in
                    ui_runtime::data_controls(self.doc().read_only, false, DataSection::Summary)
                {
                    match item {
                        DataControl::SummaryRange => {
                            let spec = ui_runtime::data_field(item);
                            summary_fields = summary_fields.push(
                                text_input(&spec.label, &self.range)
                                    .on_input_maybe(enabled.then_some(Message::Range))
                                    .size(spec.text_size)
                                    .padding(spec.padding)
                                    .width(spec.width),
                            );
                        }
                        DataControl::SummaryDetails => {
                            let spec = ui_runtime::data_field(item);
                            summary_fields = summary_fields
                                .push(hint(
                                    checkbox(self.summary_details)
                                        .label(&spec.label)
                                        .size(14)
                                        .text_size(spec.text_size)
                                        .on_toggle_maybe(enabled.then_some(Message::SummaryDetails)),
                                    "項目別集計に数値の件数・平均・最小・最大と総合計行を追加します",
                                ))
                                .push(hint(
                                    button(text("選択範囲を使用").size(12))
                                        .padding([2, 5])
                                        .style(|_, status| toolbar_button(status))
                                        .on_press(Message::UseSelectedSource),
                                    "選択範囲を使用します。1セルの場合は周囲の表を検出し、末尾の合計行を除きます",
                                ));
                        }
                        DataControl::Summarize => {
                            let spec = ui_runtime::data_button(item);
                            summary_buttons = summary_buttons.push(hint(
                                described_command(spec, enabled.then_some(Message::Pivot))
                                    .style(|_, status| command_style(status, false)),
                                "左端列で分類して右端列の数値を集計し、新しいシートに出力します",
                            ));
                            summary_buttons = summary_buttons.push(hint(
                                checkbox(self.summary_visible_only)
                                    .label("表示行のみ")
                                    .size(14)
                                    .text_size(12)
                                    .on_toggle(Message::SummaryVisibleOnly),
                                "項目別集計でフィルター対象外と非表示の行を除きます。ピボット作成には影響しません",
                            ));
                        }
                        DataControl::CreatePivot => {
                            let spec = ui_runtime::data_button(item);
                            pivot_buttons = pivot_buttons.push(hint(
                                described_command(spec, enabled.then_some(Message::CreatePivot))
                                    .style(|_, status| command_style(status, false)),
                                "分類列と値列は A や AB で指定。同じ列も指定可。空欄の場合は左端と右端",
                            ));
                        }
                        DataControl::LinkedSummary => {
                            let spec = ui_runtime::data_button(item);
                            pivot_buttons = pivot_buttons.push(hint(
                                described_command(spec, enabled.then_some(Message::LinkedSummary))
                                    .style(|_, status| command_style(status, false)),
                                "左端の項目ごとに右端を全行で合計。SUMIF で再計算します。項目一覧と範囲は固定です",
                            ));
                        }
                        DataControl::RefreshLinkedSummary => {
                            let spec = ui_runtime::data_button(item);
                            pivot_buttons = pivot_buttons.push(hint(
                                described_command(spec, enabled.then_some(Message::RefreshLinkedSummary))
                                    .style(|_, status| command_style(status, false)),
                                "元の明細で追加分を含む範囲を指定。連動合計の参照範囲を広げ、新しい項目を末尾に追加します",
                            ));
                        }
                        _ => unreachable!("sorting or filtering control in the summary plan"),
                    }
                }
                let mut pivot_columns = column![].spacing(2);
                let mut pivot_methods = column![].spacing(3);
                let mut pivot_filters = column![].spacing(2);
                let mut pivot_order = column![].spacing(3);
                let editable = !self.doc().read_only;
                let pivot_controls =
                    ui_runtime::data_controls(!editable, false, DataSection::PivotFields).chain(
                        ui_runtime::data_controls(
                            !editable,
                            self.pivot_create_page_over_then_down,
                            DataSection::PivotFilters,
                        ),
                    );
                for (item, enabled) in pivot_controls {
                    let spec = ui_runtime::data_field(item);
                    match item {
                        DataControl::PivotAggregate => {
                            let choices = ui_runtime::pivot_aggregate_options();
                            let selected = choices
                                .iter()
                                .find(|choice| choice.value == self.pivot_create_aggregate);
                            let widget: Element<'_, Message> = if enabled {
                                pick_list(
                                    choices,
                                    selected,
                                    |choice| Message::PivotCreateAggregate(choice.value),
                                )
                                .text_size(spec.text_size)
                                .padding(spec.padding)
                                .width(spec.width)
                                .into()
                            } else {
                                text(selected.map(ToString::to_string).unwrap_or_default())
                                    .size(spec.text_size)
                                    .width(spec.width)
                                    .into()
                            };
                            pivot_methods = pivot_methods.push(widget);
                        }
                        DataControl::PivotDisplay => {
                            let choices = ui_runtime::pivot_display_options();
                            let selected = choices.iter().find(|choice| choice.value == self.pivot_create_display);
                            let widget: Element<'_, Message> = if enabled {
                                pick_list(
                                    choices,
                                    selected,
                                    |choice| Message::PivotCreateDisplay(choice.value),
                                )
                                .text_size(spec.text_size)
                                .padding(spec.padding)
                                .width(spec.width)
                                .into()
                            } else {
                                text(selected.map(ToString::to_string).unwrap_or_default())
                                    .size(spec.text_size)
                                    .width(spec.width)
                                    .into()
                            };
                            pivot_methods = pivot_methods.push(widget);
                        }
                        DataControl::PivotAcross => {
                            pivot_order = pivot_order.push(
                                checkbox(self.pivot_create_page_over_then_down)
                                    .label(&spec.label)
                                    .size(f32::from(spec.height))
                                    .text_size(spec.text_size)
                                    .on_toggle_maybe(
                                        enabled.then_some(Message::PivotCreatePageOrder),
                                    ),
                            );
                        }
                        item => {
                            use DataControl::*;
                            let (target, value, message): (_, &str, fn(String) -> Message) =
                                match item {
                                    PivotRows => {
                                        (&mut pivot_columns, &self.pivot_create_columns[0], |s| {
                                            Message::PivotCreateColumn(0, s)
                                        })
                                    }
                                    PivotValues => {
                                        (&mut pivot_columns, &self.pivot_create_columns[1], |s| {
                                            Message::PivotCreateColumn(1, s)
                                        })
                                    }
                                    PivotColumns => {
                                        (&mut pivot_columns, &self.pivot_create_columns[2], |s| {
                                            Message::PivotCreateColumn(2, s)
                                        })
                                    }
                                    PivotFilterColumns => {
                                        (&mut pivot_filters, &self.pivot_create_columns[3], |s| {
                                            Message::PivotCreateColumn(3, s)
                                        })
                                    }
                                    PivotFilterValue => (
                                        &mut pivot_filters,
                                        &self.pivot_create_page_value,
                                        Message::PivotCreatePageValue,
                                    ),
                                    PivotFilterCells => (
                                        &mut pivot_filters,
                                        &self.pivot_create_page_cell,
                                        Message::PivotCreatePageCell,
                                    ),
                                    PivotItemsPerRow | PivotItemsPerColumn => (
                                        &mut pivot_order,
                                        &self.pivot_create_page_wrap,
                                        Message::PivotCreatePageWrap,
                                    ),
                                    _ => unreachable!("unrecognized pivot creation control"),
                                };
                            *target = std::mem::replace(target, column![]).push(
                                row![
                                    text(&spec.label).size(spec.label_size),
                                    text_input("", value)
                                        .on_input_maybe(enabled.then_some(message))
                                        .size(spec.text_size)
                                        .padding(spec.padding)
                                        .width(spec.width),
                                ]
                                .spacing(5)
                                .align_y(iced::Alignment::Center),
                            );
                        }
                    }
                }
                let mut sheet_state = 0;
                if let Content::Sheets(sheets) = &self.doc().content {
                    for (left, flag) in [
                        (true, crate::ui_abi::DATA_SHEET_CAN_MOVE_LEFT),
                        (false, crate::ui_abi::DATA_SHEET_CAN_MOVE_RIGHT),
                    ] {
                        if crate::sheet_order::visible_neighbor(sheets, self.sheet, left).is_some()
                        {
                            sheet_state |= flag;
                        }
                    }
                }
                let sheet_controls = row![].spacing(4).extend(
                    ui_runtime::data_controls(
                        self.doc().read_only,
                        sheet_state,
                        DataSection::Sheet,
                    )
                    .map(|(item, enabled)| {
                        if matches!(item, DataControl::SheetName) {
                            let spec = ui_runtime::data_field(item);
                            return text_input(&spec.label, &self.sheet_name)
                                .on_input_maybe(enabled.then_some(Message::SheetName))
                                .on_submit_maybe(enabled.then_some(Message::RenameSheet))
                                .size(spec.text_size)
                                .padding(spec.padding)
                                .width(spec.width)
                                .into();
                        }
                        let message = match item {
                            DataControl::RenameSheet => Message::RenameSheet,
                            DataControl::MoveSheetLeft => Message::MoveSheet(true),
                            DataControl::MoveSheetRight => Message::MoveSheet(false),
                            _ => unreachable!("unrecognized sheet control"),
                        };
                        let spec = ui_runtime::data_button(item);
                        hint(
                            described_command(spec, enabled.then_some(message))
                                .style(|_, status| command_style(status, false)),
                            &spec.label,
                        )
                    }),
                );
                if single_data {
                    sort_fields = sort_fields.push(options);
                    filter_fields = filter_fields.spacing(3);
                    groups = groups.align_y(iced::Alignment::Center);
                }
                data_groups[DataGroup::Sort as usize] = Some(sort_buttons.push(sort_fields).into());
                data_groups[DataGroup::Filter as usize] =
                    Some(row![filter_fields, filter_buttons].spacing(6).into());
                data_groups[DataGroup::Cleanup as usize] = Some(row![
                        hint(command(IconKind::Remove, "重複削除", Message::RemoveDuplicates),
                            "同じ行は最初の1件を残します。比較列はキー列（空欄なら全列）。XLSX テーブル内の1セルを選ぶと、明細を詰めてテーブル範囲も縮めます。")
                        , hint(pick_list(crate::ui_abi::COLUMN_DELIMITERS.map(|(label,_)| label),
                            None::<&'static str>, Message::SplitColumn)
                            .placeholder("列に分割").width(110).text_size(13).padding([5, 6]),
                            "区切り文字を選ぶと、選択した1列を右側へ分割します。値は文字列として保持します。"),
                        hint(button(column![
                                text("123").size(17),
                                text("数値に変換").size(12),
                            ].align_x(iced::Alignment::Center))
                            .padding([2, 5])
                            .style(|_, status| toolbar_button(status))
                            .on_press_maybe((!self.doc().read_only).then_some(Message::ConvertNumbers)),
                            "表示中の文字列を数値に変換します。先頭ゼロ付きの番号や16桁以上の数字は残します。"),
                        hint(button(column![
                                text("Y/M/D").size(15),
                                text("日付・時刻").size(12),
                            ].align_x(iced::Alignment::Center))
                            .padding([2, 5])
                            .style(|_, status| toolbar_button(status))
                            .on_press_maybe((!self.doc().read_only).then_some(Message::ConvertDates)),
                            "表示中の文字列を日付・時刻・経過時間に変換します。例  令和8年4月1日、9:30、168:30"),
                        hint(button(column![
                                text("↓").size(15),
                                text("空欄補完").size(12),
                            ].align_x(iced::Alignment::Center))
                            .padding([2, 5])
                            .style(|_, status| toolbar_button(status))
                            .on_press_maybe((!self.doc().read_only).then_some(Message::FillBlanks)),
                            "選択範囲の空欄に同じ列の上の値や数式をコピーします。非表示の行・列は除きます。")
                    ].spacing(6).into());
                data_groups[DataGroup::Summary as usize] = Some(
                    row![
                        summary_fields,
                        summary_buttons,
                        pivot_columns,
                        pivot_methods,
                        pivot_filters,
                        pivot_order,
                        pivot_buttons,
                    ]
                    .spacing(6)
                    .into(),
                );
                data_groups[DataGroup::Sheet as usize] = Some(sheet_controls.into());
                if self.data_page == ui_abi::DataPage::Validation {
                    let draft = &self.validation_draft;
                    let choices = super::validation_editor::TYPES;
                    let kind = pick_list(choices.to_vec(), Some(choices[draft.kind]), Message::ValidationKind)
                        .text_size(14).padding(6).width(106);
                    let example = match draft.kind {
                        0 => "東京,大阪　=部署一覧　=マスター!A2:A20",
                        3 => "下限　2026/4/1",
                        4 => "下限　9:00",
                        _ => "下限またはセル参照",
                    };
                    let first = text_input(example, &draft.first)
                        .on_input(Message::ValidationFirst)
                        .on_submit(Message::ApplyValidation(false))
                        .size(14).padding(6).width(if draft.kind == 0 { 338 } else { 166 });
                    let mut fields = row![kind, first].spacing(6).align_y(iced::Alignment::Center);
                    if draft.kind != 0 {
                        fields = fields.push(text_input("上限またはセル参照", &draft.last)
                            .on_input(Message::ValidationLast)
                            .on_submit(Message::ApplyValidation(false))
                            .size(14).padding(6).width(166));
                    }
                    data_groups[DataGroup::Validation as usize] = Some(fields
                        .push(hint(command(IconKind::Save, "適用", Message::ApplyValidation(false)),
                            "選択範囲に設定します。空白を許可し、条件に合わない入力を止めます"))
                        .push(hint(command(IconKind::Remove, "解除", Message::ApplyValidation(true)),
                            "選択範囲の入力規則を解除します。セルの値は残ります")).into());
                }
                data_groups[DataGroup::Names as usize] = Some(self.name_controls());
                let available = data_groups
                    .iter()
                    .enumerate()
                    .filter(|(_, body)| body.is_some())
                    .fold(0, |mask, (index, _)| mask | (1 << index));
                let [body_height, caption_size, caption_gap, divider_height] =
                    ui_runtime::data_group_metrics();
                use ui_abi::DataPage;
                let page = self.data_page;
                let small_window = self.single_row_home && self.preview_viewport.width < 1400.;
                let has_pivot = ui_runtime::data_group_plan(
                    available | ((DataPage::Pivot as u32) << ui_abi::DATA_PAGE_SHIFT),
                ).next().is_some();
                // Use the same grouping on the Sheet page so relocated controls remain reachable.
                let narrow = self.preview_viewport.width < 1280. || (small_window && has_pivot);
                let divider_height = if single_data { 42 } else { divider_height };
                let plan = |page: DataPage| {
                    ui_runtime::data_group_plan(
                        available | ((page as u32) << ui_abi::DATA_PAGE_SHIFT)
                            | if narrow { ui_abi::DATA_PAGE_NARROW } else { 0 },
                    )
                };
                if page != DataPage::Edit {
                    groups = groups
                        .push(command(IconKind::MoveLeft, "戻る", Message::DataPage(DataPage::Edit)))
                        .push(toolbar_divider(divider_height));
                }
                for (item, separator_after) in plan(page) {
                    let body = data_groups[item as usize]
                        .take()
                        .expect("one body per visible Data group");
                    if single_data {
                        groups = groups.push(body);
                    } else {
                        groups = groups.push(captioned_group_with_metrics(
                            ui_runtime::data_group_label(item),
                            row![widget::Space::new().height(body_height), body]
                                .align_y(iced::Alignment::Start),
                            caption_size,
                            caption_gap,
                        ));
                    }
                    if separator_after {
                        groups = groups.push(toolbar_divider(divider_height));
                    }
                }
                if page == DataPage::Edit {
                    let short_summary = narrow || has_pivot || (small_window && self.filter_active);
                    let mut more = row![
                        hint(
                            command_toggle_button(
                                IconKind::Aggregate,
                                if short_summary { "集計" } else { "集計・ピボット" },
                                Some(Message::DataPage(DataPage::Summary)),
                                false,
                            ),
                            "項目別集計・ピボットテーブルの作成",
                        ),
                        hint(
                            command_toggle_button(
                                IconKind::Sheet,
                                if narrow { "管理" } else { "シート" },
                                Some(Message::DataPage(DataPage::Sheet)),
                                false,
                            ),
                            if narrow { "名前・テーブル・シートの管理" } else { "シート名と順序の変更" },
                        ),
                    ]
                    .spacing(4);
                    more = more.push(hint(command(IconKind::SheetHeadings, "入力規則",
                        Message::DataPage(DataPage::Validation)), "リストや数値・日時・文字数による入力制限"));
                    if has_pivot {
                        more = more.push(command(
                            IconKind::SheetHeadings,
                            if narrow { "ピボット" } else { "ピボット設定" },
                            Message::DataPage(DataPage::Pivot),
                        ));
                    }
                    if single_data {
                        return groups.push(more).into();
                    }
                    groups = groups.push(captioned_group_with_metrics(
                        "その他の操作",
                        row![widget::Space::new().height(body_height), more],
                        caption_size,
                        caption_gap,
                    ));
                }
            }
            "表示" => {
                use crate::ui_abi::ViewButton as V;
                use crate::ui_abi::ViewGroup as G;
                use crate::ui_abi::view_flags::*;
                let mut view_groups: [Option<Element<'_, Message>>; G::ALL.len()] =
                    std::array::from_fn(|_| None);
                if self.sheet_phonetics_open
                    && let Content::Sheets(sheets) = &self.doc().content
                    && !self.on_chart_sheet()
                {
                    view_groups[G::RubyEditor as usize] =
                        Some(self.sheet_phonetic_group(&sheets[self.sheet]));
                }
                if let Content::Text(paragraphs) = &self.doc().content {
                    use unicode_segmentation::UnicodeSegmentation;
                    let choices: Vec<_> = paragraphs.iter().enumerate().filter_map(|(paragraph, p)| {
                        let level = p.format.outline_level?;
                        let title = p.text.split_whitespace().collect::<Vec<_>>().join(" ");
                        if title.is_empty() { return None; }
                        let mut chars = title.graphemes(true);
                        let mut short: String = chars.by_ref().take(14).collect();
                        if chars.next().is_some() { short.push('…'); }
                        let indent = " ".repeat(usize::from(level));
                        let label = format!("{indent}{}  {short}  (¶{})", level + 1, paragraph + 1);
                        Some(HeadingChoice { paragraph, label })
                    }).collect();
                    let current = self.document_paragraph_index().and_then(|index| {
                        choices.iter().rev().find(|item| item.paragraph <= index).cloned()
                    });
                    let hint = if choices.is_empty() { "見出しなし" } else { "見出しを選択" };
                    view_groups[G::WordOutline as usize] = Some(group(
                        "見出しへ移動",
                        row![pick_list(choices, current, |choice| Message::GoToHeading(choice.paragraph))
                            .placeholder(hint)
                            .text_size(15)
                            .padding(5)
                            .width(336)]
                            .height(60)
                            .align_y(iced::Alignment::Center),
                    ));
                }
                view_groups[G::Scale as usize] = Some(group(
                    "画面の倍率",
                    pick_list(UiScale::ALL, Some(self.ui_scale), Message::UiScale)
                        .text_size(15)
                        .padding([6, 8])
                        .width(100),
                ));
                view_groups[G::RubyButton as usize] = Some(
                    command(IconKind::Ruby, "ふりがな", Message::OpenSheetPhonetics).into(),
                );
                let commands = |window| {
                    let (frozen, auto_page_breaks) = match &self.doc().content {
                        Content::Sheets(sheets) => {
                            let sheet = &sheets[self.sheet];
                            (
                                sheet.frozen_panes.unwrap_or_default(),
                                sheet.show_auto_page_breaks,
                            )
                        }
                        _ => ((0, 0), false),
                    };
                    let can_change_panes = !self.doc().read_only && !self.on_chart_sheet();
                    let flags = (u32::from(self.preview) * PREVIEW)
                        | (u32::from(window) * WINDOW)
                        | (u32::from(self.show_slide_notes) * NOTES_VISIBLE)
                        | (u32::from(self.show_slide_canvas) * SLIDE_CANVAS_VISIBLE)
                        | (u32::from(can_change_panes) * CAN_CHANGE_PANES)
                        | (u32::from(self.selected != (1, 1)) * SELECTION_AFTER_A1)
                        | (u32::from(self.show_print_break_guides) * PRINT_GUIDES_VISIBLE)
                        | (u32::from(auto_page_breaks) * AUTO_PAGE_BREAKS_VISIBLE)
                        | (u32::from(!self.doc().read_only) * CAN_CHANGE_AUTO_PAGE_BREAKS);
                    row![].spacing(2).extend(
                        ui_runtime::view_commands(self.doc().kind(), flags, frozen).map(
                            |(item, enabled, selected)| {
                                let message = enabled.then(|| match item {
                                    V::Preview | V::Edit => Message::Preview,
                                    V::Collapse => Message::ToggleRibbon,
                                    V::SlideNotes => Message::ToggleSlideNotes,
                                    V::SlideCanvas => Message::ToggleSlideCanvas,
                                    V::Close => Message::Close(self.active),
                                    V::Open => Message::Open,
                                    V::FreezePanes => Message::SetFrozenPanes((
                                        self.selected.0 - 1,
                                        self.selected.1 - 1,
                                    )),
                                    V::FreezeTopRow => Message::SetFrozenPanes((1, 0)),
                                    V::FreezeFirstColumn => Message::SetFrozenPanes((0, 1)),
                                    V::UnfreezePanes => Message::SetFrozenPanes((0, 0)),
                                    V::PrintGuides => Message::TogglePrintBreakGuides,
                                    V::AutoPageBreaks => Message::SheetShowAutoPageBreaks(!auto_page_breaks),
                                });
                                let spec = ui_runtime::view_button(item);
                                let tooltip = if matches!(item, V::PrintGuides) {
                                    "印刷範囲とページ境界を表示します。倍率指定時は境界をドラッグして手動改ページを設定できます。"
                                } else {
                                    &spec.label
                                };
                                hint(
                                    described_command(spec, message)
                                        .style(move |_, status| command_style(status, selected)),
                                    tooltip,
                                )
                            },
                        ),
                    )
                };
                view_groups[G::Workspace as usize] = Some(group("作業領域", commands(false)));
                let active = crate::font_assets::portable_enabled();
                let preference = checkbox(self.portable_next)
                    .label("次回から同梱のみ")
                    .size(14)
                    .text_size(12)
                    .on_toggle(Message::PortablePreference);
                view_groups[G::DocumentFonts as usize] = Some(group(
                    "文書のフォント",
                    column![
                        text(if active { "現在：同梱のみ" } else { "現在：通常" }).size(12),
                        hint(preference, "再起動後、文書の配置に同梱フォントだけを使います。指定書体の代替により改行やページ数が変わることがあります。"),
                    ].spacing(3).width(132),
                ));
                view_groups[G::Window as usize] = Some(group(format!("ウィンドウ（{}）", self.tabs.len()), commands(true)));
                if let Content::Sheets(ss) = &self.doc().content {
                    let reference = checkbox(self.doc().r1c1_headings)
                        .label("列見出しを番号で表示")
                        .size(14)
                        .text_size(11);
                    let reference = if self.doc().read_only {
                        reference
                    } else {
                        reference.on_toggle(Message::R1C1Headings)
                    };
                    view_groups[G::WorkbookHeadings as usize] = Some(group(
                        "ブックの表示",
                        hint(reference, "編集画面と印刷の列見出しを R1C1 に切り替えます。数式入力は A1 形式です。"),
                    ));
                    view_groups[G::ColumnDirection as usize] = Some(group(
                        "列の方向",
                        checkbox(ss[self.sheet].right_to_left)
                            .label("右から左へ表示")
                            .size(14)
                            .text_size(11)
                            .on_toggle_maybe(
                                (!self.doc().read_only).then_some(Message::SheetRightToLeft),
                            ),
                    ));
                    let editable = !self.doc().read_only;
                    let sheet = &ss[self.sheet];
                    if !self.on_chart_sheet() {
                        let protected = sheet.cells_protected();
                        let style = sheet.cell_style(self.selected.0, self.selected.1);
                        let unlocked = style.is_some_and(|s| s.unlocked);
                        let hidden = style.is_some_and(|s| s.formula_hidden);
                        let change = editable && !protected;
                        view_groups[G::SheetProtection as usize] = Some(group(
                            "保護",
                            row![
                                if protected {
                                    hint(command_toggle_button(Fill, "欄を強調",
                                        editable.then_some(Message::HighlightInputs(!self.highlight_inputs)),
                                        self.highlight_inputs && editable),
                                        "入力欄を画面だけで青く強調する（印刷しません）")
                                } else {
                                    hint(command_toggle_button(TextFormat, "入力欄",
                                        change.then_some(Message::InputCells(!unlocked)), unlocked),
                                        "選択範囲をシート保護中も編集できる入力欄にする")
                                },
                                if protected {
                                    hint(command_toggle_button(MoveUp, "先頭の欄へ",
                                        editable.then_some(Message::FirstInputField), false),
                                        "表示されている最初の入力欄に移動する")
                                } else {
                                    hint(command_toggle_button(HideSheet, "数式を隠す",
                                        change.then_some(Message::HideCellFormulas(!hidden)), hidden),
                                        "シート保護中は計算結果だけを表示する")
                                },
                                hint(command_toggle_button(Sheet, if protected { "保護解除" } else { "シート保護" },
                                    (editable && sheet.basic_protection_editable())
                                        .then_some(Message::SheetProtection(!protected)), protected),
                                    if !sheet.basic_protection_editable() { "既存のパスワードや詳細設定は変更できません" }
                                    else if protected { "シート保護を解除する" }
                                    else { "入力欄以外のセルを保護する（パスワードなし）" }),
                            ].spacing(2),
                        ));
                    }
                    let selected = GridlineColor(sheet.gridline_color);
                    let [r, g, b] = selected.0.unwrap_or([210, 216, 224]);
                    let color: Element<'_, Message> = if editable {
                        let mut choices = vec![GridlineColor(None)];
                        for index in 0..64 {
                            let rgb =
                                formats::colors::palette_color(&self.doc().indexed_colors, index);
                            let choice = GridlineColor(Some(rgb));
                            if !choices.contains(&choice) {
                                choices.push(choice);
                            }
                        }
                        pick_list(choices, Some(selected), |choice| {
                            Message::SheetGridlineColor(choice.0)
                        })
                        .text_size(RIBBON_FIELD_TEXT_SIZE)
                        .padding(RIBBON_FIELD_PADDING)
                        .style(toolbar_picker)
                        .width(115)
                        .into()
                    } else {
                        text(selected.to_string())
                            .size(RIBBON_FIELD_TEXT_SIZE)
                            .into()
                    };
                    view_groups[G::DisplayItems as usize] = Some(group(
                        "表示する項目",
                        row![
                            command_toggle(
                                SheetHeadings,
                                "行・列見出し",
                                editable
                                    .then_some(Message::SheetShowHeadings(!sheet.show_headings)),
                                sheet.show_headings,
                            ),
                            command_toggle(
                                Add,
                                "アウトライン記号",
                                editable.then_some(Message::SheetShowOutlineSymbols(
                                    !sheet.show_outline_symbols
                                )),
                                sheet.show_outline_symbols,
                            ),
                            command_toggle(
                                Zero,
                                "ゼロ値",
                                editable.then_some(Message::SheetShowZeros(!sheet.show_zeros)),
                                sheet.show_zeros,
                            ),
                            hint(
                                command_toggle_button(
                                    AlignJustify,
                                    "数式を表示",
                                    editable.then_some(Message::SheetShowFormulas(
                                        !sheet.show_formulas
                                    )),
                                    sheet.show_formulas,
                                ),
                                "数式を表示（Ctrl + バッククォート）",
                            ),
                            command_toggle(
                                HideSheet,
                                "未指定の行を隠す",
                                editable.then_some(Message::SheetDefaultRowsHidden(
                                    !sheet.default_rows_hidden
                                )),
                                sheet.default_rows_hidden,
                            ),
                        ]
                        .spacing(2),
                    ));
                    let object_modes = [
                        (Shape, "すべて表示", SheetObjectDisplay::All),
                        (Borders, "枠だけ", SheetObjectDisplay::Placeholders),
                        (Close, "非表示", SheetObjectDisplay::Hidden),
                    ];
                    view_groups[G::Objects as usize] = Some(group(
                        "図形・グラフ",
                        row![].spacing(2).extend(object_modes.into_iter().map(
                            |(icon, label, mode)| {
                                command_toggle(
                                    icon,
                                    label,
                                    editable.then_some(Message::SheetObjects(mode)),
                                    self.doc().sheet_object_display == mode,
                                )
                            },
                        )),
                    ));
                    view_groups[G::Gridlines as usize] = Some(group(
                        "セルの枠線",
                        row![
                            column![
                                print_checkbox(PrintToggle::SheetScreenGrid, sheet.show_gridlines)
                                    .on_toggle_maybe(
                                        editable.then_some(Message::SheetShowGridlines)
                                    ),
                                print_checkbox(PrintToggle::SheetPrintGrid, sheet.print.grid)
                                    .on_toggle_maybe(editable.then_some(Message::Grid)),
                            ]
                            .spacing(4),
                            row![text("■").size(14).color(Color::from_rgb8(r, g, b)), color]
                                .spacing(4)
                                .align_y(iced::Alignment::Center),
                        ]
                        .spacing(8)
                        .align_y(iced::Alignment::Center),
                    ));
                    let hidden = ss
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| s.visibility == SheetVisibility::Hidden)
                        .map(|(i, s)| format!("{}: {}", i + 1, s.name))
                        .collect::<Vec<_>>();
                    view_groups[G::SheetVisibility as usize] = Some(group(
                        "シートの表示",
                        row![
                            command(
                                HideSheet,
                                "非表示",
                                Message::SetSheetVisibility(self.sheet, SheetVisibility::Hidden)
                            ),
                            column![
                                text("非表示シートを再表示").size(9),
                                pick_list(hidden, None::<String>, Message::RevealSheet)
                                    .placeholder("再表示するシート")
                                    .text_size(11)
                                    .padding(4)
                                    .width(190)
                            ]
                            .spacing(5)
                        ]
                        .spacing(6),
                    ));
                }
                let flags = (u32::from(self.on_chart_sheet()) * CHART_SHEET)
                    | (u32::from(self.sheet_phonetics_open) * RUBY_EDITOR_OPEN);
                for (index, group) in ui_runtime::view_groups(self.doc().kind(), flags).enumerate() {
                    if index != 0 {
                        groups = groups.push(separator());
                    }
                    groups = groups.push(
                        view_groups[group as usize].take().expect("visible View group"),
                    );
                }
            }
            "検索と置換" => {
                use crate::ui_abi::SearchControl as S;
                let controls: Vec<_> = ui_runtime::search_controls(
                    self.doc().kind(),
                    !self.find.is_empty(),
                    self.doc().read_only,
                ).collect();
                let wildcard_option = controls.iter().copied().find_map(|(item, enabled)| {
                    matches!(item, S::Wildcards).then_some(enabled)
                });
                let case_option = controls.iter().copied().find_map(|(item, enabled)| {
                    matches!(item, S::IgnoreCase).then_some(enabled)
                });
                let visible_cells = controls.iter().copied().find_map(|(item, enabled)| {
                    matches!(item, S::VisibleCells).then_some(enabled)
                });
                let book_search = controls.iter().copied().find_map(|(item, enabled)| {
                    matches!(item, S::BookSearch).then_some(enabled)
                });
                groups = groups.push(group(
                    "検索と置換",
                    row![]
                        .spacing(4)
                        .align_y(iced::Alignment::Center)
                        .extend(controls.into_iter().map(|(item, enabled)| match item {
                            S::Query => {
                                let spec = ui_runtime::search_field(item);
                                let query = text_input(&spec.label, &self.find)
                                    .id("ribbon-find")
                                    .on_input_maybe(enabled.then_some(Message::Find))
                                    .on_submit_maybe(enabled.then_some(Message::FindNext))
                                    .size(spec.text_size)
                                    .padding(spec.padding)
                                    .width(spec.width);
                                if let Some(enabled) = book_search {
                                    let spec = ui_runtime::search_field(S::BookSearch);
                                    column![
                                        query,
                                        hint(checkbox(self.search_book)
                                            .label(&spec.label)
                                            .size(spec.height)
                                            .text_size(spec.text_size)
                                            .on_toggle_maybe(enabled.then_some(Message::SearchBook)),
                                            &spec.hint),
                                    ].spacing(4).into()
                                } else {
                                    query.into()
                                }
                            }
                            S::BookSearch | S::VisibleCells | S::IgnoreCase | S::Wildcards => widget::Space::new().into(),
                            S::Replacement => {
                                let spec = ui_runtime::search_field(item);
                                let replacement = text_input(&spec.label, &self.replacement)
                                    .on_input_maybe(enabled.then_some(Message::Replacement))
                                    .size(spec.text_size)
                                    .padding(spec.padding)
                                    .width(spec.width);
                                if let Some(enabled) = visible_cells {
                                    let spec = ui_runtime::search_field(S::VisibleCells);
                                    column![
                                        replacement,
                                        hint(checkbox(self.search_visible_cells)
                                            .label(&spec.label)
                                            .size(spec.height)
                                            .text_size(spec.text_size)
                                            .on_toggle_maybe(enabled.then_some(Message::SearchVisibleCells)),
                                            &spec.hint),
                                    ].spacing(4).into()
                                } else {
                                    replacement.into()
                                }
                            }
                            S::WholeCell | S::SkipFormulas | S::SheetWidth | S::SlideWidth => {
                                let spec = ui_runtime::search_field(item);
                                let (checked, action): (bool, fn(bool) -> Message) = match item {
                                    S::WholeCell => (self.search_whole_cell, Message::SearchWholeCell),
                                    S::SheetWidth => (self.search_sheet_width, Message::SearchSheetWidth),
                                    S::SlideWidth => (self.search_slide_width, Message::SearchSlideWidth),
                                    _ => (self.search_skip_formulas, Message::SearchSkipFormulas),
                                };
                                let option = hint(
                                    checkbox(checked)
                                        .label(&spec.label)
                                        .size(spec.height)
                                        .text_size(spec.text_size)
                                        .on_toggle_maybe(enabled.then_some(action)),
                                    &spec.hint,
                                );
                                let below = match item {
                                    S::SheetWidth => case_option.map(|enabled| (
                                        S::IgnoreCase, enabled, self.search_ignore_case,
                                        Message::SearchIgnoreCase as fn(bool) -> Message,
                                    )),
                                    S::SkipFormulas => wildcard_option.map(|enabled| (
                                        S::Wildcards, enabled, self.search_wildcards,
                                        Message::SearchWildcards as fn(bool) -> Message,
                                    )),
                                    _ => None,
                                };
                                if let Some((control, enabled, checked, action)) = below {
                                    let spec = ui_runtime::search_field(control);
                                    column![
                                        option,
                                        hint(checkbox(checked)
                                            .label(&spec.label)
                                            .size(spec.height)
                                            .text_size(spec.text_size)
                                            .on_toggle_maybe(enabled.then_some(action)),
                                            &spec.hint),
                                    ].spacing(6).into()
                                } else {
                                    option
                                }
                            }
                            S::WordControls | S::WordWidth => {
                                let width = matches!(item, S::WordWidth);
                                let spec = ui_runtime::search_field(item);
                                hint(
                                    checkbox(if width { self.word_search_width } else { self.word_search_controls })
                                        .label(&spec.label)
                                        .size(spec.height)
                                        .text_size(spec.text_size)
                                        .on_toggle_maybe(
                                            enabled.then_some(if width { Message::WordSearchWidth } else { Message::WordSearchControls }),
                                        ),
                                    &spec.hint,
                                )
                            }
                            S::FindNext | S::ReplaceSelection | S::ReplaceAll | S::ReplaceArea | S::ReplaceSheet | S::ReplaceBook => {
                                let message = match item {
                                    S::FindNext => Message::FindNext,
                                    S::ReplaceSelection => Message::ReplaceWordSelection,
                                    S::ReplaceArea => Message::ReplaceArea,
                                    S::ReplaceSheet => Message::ReplaceSheet,
                                    _ => Message::Replace,
                                };
                                let spec = ui_runtime::search_button(item);
                                hint(
                                    described_command(spec, enabled.then_some(message))
                                        .style(|_, status| command_style(status, false)),
                                    if matches!(item, S::FindNext) {
                                        &ui_runtime::search_field(item).hint
                                    } else {
                                        &spec.label
                                    },
                                )
                            }
                        })),
                ));
            }
            _ => return self.home_controls(false),
        }
        groups.into()
    }

    fn slide_object_group(&self) -> Option<Element<'_, Message>> {
        let shapes = formats::pptx::slide_editable_objects(self.doc(), self.slide);
        let shape = self.selected_slide_object(&shapes)?;
        let guide = self.selected_slide_guide(shape);
        let selected = shape.label.clone();
        let guides = shape
            .guides
            .iter()
            .map(|&(name, _)| name)
            .collect::<Vec<_>>();
        let names = shapes
            .iter()
            .map(|shape| shape.label.clone())
            .collect::<Vec<_>>();
        let editable = !self.doc().read_only;
        let coordinate = self.slide_shape_coordinate;
        let value = format!("{:.4}", coordinate.value(shape.bounds));
        let mut input = text_input(
            "pt",
            self.slide_shape_coordinate_draft
                .as_deref()
                .unwrap_or(&value),
        )
        .size(11)
        .padding(4)
        .width(76);
        if editable {
            input = input
                .on_input(Message::SlideShapeCoordinateDraft)
                .on_submit(Message::ApplySlideShapeCoordinate);
        }
        let position = home_group(
            "位置と大きさ (pt)",
            row![
                pick_list(names, Some(selected), move |name| {
                    shapes
                        .iter()
                        .find(|shape| shape.label == name)
                        .map_or(Message::Noop, |shape| {
                            Message::SlideEditableObject(shape.id)
                        })
                })
                .text_size(11)
                .padding(4)
                .width(150),
                pick_list(
                    SlideShapeCoordinate::ALL,
                    Some(coordinate),
                    Message::SlideShapeCoordinateChoice
                )
                .text_size(11)
                .padding(4),
                input,
                command_toggle(
                    IconKind::Sheet,
                    "適用",
                    (editable && self.slide_shape_coordinate_draft.is_some())
                        .then_some(Message::ApplySlideShapeCoordinate),
                    false
                ),
            ]
            .spacing(4)
            .align_y(iced::Alignment::Center),
        );
        let mut groups = row![position].spacing(4);
        if let Some((key, current)) = guide {
            let value = current.to_string();
            let mut input = text_input("値", self.slide_preset_draft.as_deref().unwrap_or(&value))
                .size(11)
                .padding(4)
                .width(76);
            if editable {
                input = input
                    .on_input(Message::SlidePresetDraft)
                    .on_submit(Message::ApplySlidePresetGuide);
            }
            groups = groups.push(separator()).push(home_group(
                "図形の調整値",
                row![
                    pick_list(guides, Some(key), Message::SlidePresetGuide)
                        .text_size(11)
                        .padding(4),
                    input,
                    command_toggle(
                        IconKind::Sheet,
                        "適用",
                        (editable && self.slide_preset_draft.is_some())
                            .then_some(Message::ApplySlidePresetGuide),
                        false
                    ),
                ]
                .spacing(4)
                .align_y(iced::Alignment::Center),
            ));
        }
        Some(groups.into())
    }

    fn home_controls(&self, narrow: bool) -> Element<'_, Message> {
        use crate::ui_abi::ClipboardButton;
        use IconKind::*;
        let mut groups = row![].spacing(4).align_y(iced::Alignment::Center);
        let cut_available = self.cell_clipboard_available();
        let copied_cells = cut_available
            && self
                .sheet_clipboard
                .as_ref()
                .is_some_and(|(_, _, buffer)| !buffer.cut);
        let sheet_home = self.doc().kind() == Kind::Spreadsheet;
        let single = sheet_home && self.single_row_home;
        let short_row = single && narrow;
        if short_row {
            groups = groups.spacing(2);
        }
        let narrow = narrow || single;
        let clipboard = ui_runtime::clipboard_commands(
                    self.doc().kind(), self.doc().read_only, cut_available, copied_cells,
                )
                    .filter(move |(item, _)| {
                        use ClipboardButton::*;
                        !single || match item {
                            Paste | Copy => true,
                            Cut | PasteValues | PasteTransposed => !short_row,
                            PasteStyles | PasteFormulas => false,
                        }
                    })
                    .map(|(item, enabled)| {
                        let message = match item {
                            ClipboardButton::Paste => Message::Paste,
                            ClipboardButton::Copy => Message::Copy,
                            ClipboardButton::Cut => Message::Cut,
                            ClipboardButton::PasteFormulas => Message::PasteCellFormulas,
                            ClipboardButton::PasteStyles => Message::PasteCellStyles,
                            ClipboardButton::PasteTransposed => Message::PasteTransposed,
                            ClipboardButton::PasteValues => Message::PasteCellValues,
                        };
                        let (spec, help) = ui_runtime::clipboard_button(item);
                        let action = enabled.then_some(message);
                        let control = if sheet_home {
                            // Keep the two-row clipboard group at 160 px, including
                            // the three 2 px gaps, so formatting tools stay in reach.
                            let (label, width) = match item {
                                ClipboardButton::PasteStyles if !single => ("書式", Some(33)),
                                ClipboardButton::PasteValues if !single => ("値", Some(32)),
                                ClipboardButton::PasteFormulas => ("数式", Some(33)),
                                ClipboardButton::Paste if narrow => ("貼付", None),
                                ClipboardButton::Cut if narrow => ("切取", None),
                                _ => (spec.label.as_str(), None),
                            };
                            let button = sheet_home_button(&spec.raster, label, action, None);
                            match width {
                                Some(px) => button.width(px as u32),
                                None => button,
                            }
                        } else {
                            described_command(spec, action)
                        };
                        let control = control.style(|_, status| command_style(status, false));
                        if sheet_home && enabled && matches!(item, ClipboardButton::Paste) {
                            hint(
                                widget::mouse_area(control).on_right_press(
                                    Message::OpenCellCommands { paste_only: true },
                                ),
                                "貼り付け（右クリックで形式を選択）",
                            )
                        } else {
                            hint(control, help.as_str())
                        }
                    });
        groups = if single {
            groups.push(row![].spacing(2).extend(clipboard))
        } else if sheet_home {
            groups.push(sheet_home_rows(clipboard, 3))
        } else {
            groups.push(home_group("クリップボード", row![].spacing(2).extend(clipboard)))
        };
        let default_style = Style::default();
        let default_cell_style = Cell::default().style;
        let formatting = match &self.doc().content {
            Content::Sheets(sheets) => self.selection_formatting(
                &sheets[self.sheet],
                self.selected_range(),
                &default_cell_style,
            ),
            _ => None,
        };
        let home_states = if matches!(self.doc().content, Content::Slides(_)) {
            let labels = ui_runtime::slide_workspace_labels();
            groups = groups.push(separator()).push(home_group(
                "スライドショー",
                row![
                    hint(command(Expand, "最初から", Message::StartShow(false)), "最初から上映（F5）"),
                    hint(command(MoveRight, "ここから", Message::StartShow(true)), "現在位置から上映（Shift+F5）"),
                ].spacing(2),
            ));
            groups = groups.push(separator()).push(command(
                TextFormat,
                if self.show_slide_canvas {
                    &labels.edit_text
                } else {
                    &labels.canvas
                },
                Message::ToggleSlideCanvas,
            ));
            groups = groups.push(separator()).push(home_group(
                "スライドの背景",
                row![
                    text_input("#RRGGBB / なし", &self.slide_background)
                        .on_input(Message::SlideBackgroundDraft)
                        .on_submit(Message::ApplySlideBackground)
                        .size(11)
                        .padding(3)
                        .width(130),
                    command(Fill, "背景を適用", Message::ApplySlideBackground)
                ]
                .spacing(4)
                .align_y(iced::Alignment::Center),
            ));
            if let Some(adjustments) = self.slide_object_group() {
                groups = groups.push(separator()).push(adjustments);
            }
            None
        } else {
            let style = match &self.doc().content {
                Content::Sheets(sheets) => sheets[self.sheet]
                    .cell_with_defaults(self.selected.0, self.selected.1)
                    .map_or(&default_style, |cell| &cell.style),
                Content::Text(paragraphs) => {
                    let fallback = self
                        .document_paragraph_index()
                        .and_then(|index| paragraphs.get(index))
                        .map_or(&default_style, |paragraph| &paragraph.style);
                    self.word_ribbon_style(fallback)
                }
                Content::Slides(_) => &default_style,
            };
            let kind = self.doc().kind();
            use crate::ui_abi::{
                HOME_BOLD, HOME_BOLD_MIXED, HOME_CAN_MERGE, HOME_CAN_UNMERGE, HOME_CELL_RANGE,
                HOME_CELL_SCRIPT_MIXED, HOME_CELL_SUBSCRIPT, HOME_CELL_SUPERSCRIPT, HOME_ITALIC,
                HOME_ITALIC_MIXED, HOME_READ_ONLY, HOME_SHRINK_MIXED, HOME_SHRINK_ON, HOME_STRIKE,
                HOME_STRIKE_MIXED, HOME_UNDERLINE, HOME_UNDERLINE_MIXED, HOME_WORD_SELECTION,
                HOME_WRAP_MIXED, HOME_WRAP_ON,
            };
            let word_selection = kind == Kind::Document && self.word_text_selection().is_some();
            let mut flags = 0;
            for (active, flag) in [
                (self.doc().read_only, HOME_READ_ONLY),
                (word_selection, HOME_WORD_SELECTION),
                (formatting.is_some(), HOME_CELL_RANGE),
            ] {
                if active {
                    flags |= flag;
                }
            }
            let inline = self.selected_cell_inline_style();
            let font = inline.as_ref().map_or_else(
                || formatting.map_or_else(|| font_toggles(style).map(Some), |f| f.font),
                |style| font_toggles(style).map(Some),
            );
            for (value, (on, mixed)) in font.into_iter().zip([
                (HOME_BOLD, HOME_BOLD_MIXED),
                (HOME_ITALIC, HOME_ITALIC_MIXED),
                (HOME_UNDERLINE, HOME_UNDERLINE_MIXED),
                (HOME_STRIKE, HOME_STRIKE_MIXED),
            ]) {
                flags |= match value {
                    Some(true) => on,
                    Some(false) => 0,
                    None => mixed,
                };
            }
            if let Some(format) = formatting {
                use crate::model::CellTextScript;
                let script = inline
                    .as_ref()
                    .map(|style| style.cell_script)
                    .or(format.cell_script);
                flags |= match script {
                    Some(CellTextScript::Superscript) => HOME_CELL_SUPERSCRIPT,
                    Some(CellTextScript::Subscript) => HOME_CELL_SUBSCRIPT,
                    Some(CellTextScript::Baseline) => 0,
                    None => HOME_CELL_SCRIPT_MIXED,
                };
                flags |= match format.wrap {
                    Some(true) => HOME_WRAP_ON,
                    None => HOME_WRAP_MIXED,
                    Some(false) => 0,
                };
                flags |= match format.shrink {
                    Some(true) => HOME_SHRINK_ON,
                    None => HOME_SHRINK_MIXED,
                    Some(false) => 0,
                };
            }
            if kind == Kind::Spreadsheet {
                flags |= match self.sheet_merge_action() {
                    Ok(SheetMergeAction::Create(_)) => HOME_CAN_MERGE,
                    Ok(SheetMergeAction::Remove(_)) => HOME_CAN_UNMERGE,
                    Err(_) => 0,
                };
            }
            let horizontal = match formatting.and_then(|f| f.horizontal) {
                Some("left") => Some(HomeFormat::AlignLeft),
                Some("center") => Some(HomeFormat::AlignCenter),
                Some("right") => Some(HomeFormat::AlignRight),
                _ => None,
            };
            let vertical = match formatting.and_then(|f| f.vertical) {
                Some("top") => Some(HomeFormat::AlignTop),
                Some("center") => Some(HomeFormat::AlignMiddle),
                Some("bottom") => Some(HomeFormat::AlignBottom),
                _ => None,
            };
            let states = ui_runtime::home_format_states(kind, flags, horizontal, vertical);
            let fill_color = formatting
                .filter(|format| format.fill == Some(CellFillChoice::Solid))
                .and_then(|format| format.fill_colors[1]);
            let text_color = inline
                .as_ref()
                .map(|style| style.color)
                .or_else(|| formatting.and_then(|format| format.font_color));
            let colors = [fill_color, text_color];
            let mut font_actions = row![].spacing(if short_row { 2 } else { 3 }).align_y(iced::Alignment::Center).extend(
                ui_runtime::ribbon_home_formats(kind, if single {
                    HomeFormatGroup::SingleRowFont
                } else {
                    HomeFormatGroup::Font
                })
                    .map(|item| self.home_format_command(item, states, colors, narrow)),
            );
            let [name_draft, size_draft] = self.font_field_drafts;
            let mixed_name = inline.is_none() && formatting.is_some_and(|f| f.font_family.is_none());
            let mixed_size = inline.is_none() && formatting.is_some_and(|f| f.font_size.is_none());
            let font_name = if name_draft {
                self.font_name.as_str()
            } else if let Some(style) = &inline {
                &style.font
            } else {
                formatting.map_or(self.font_name.as_str(), |f| f.font_family.unwrap_or(""))
            };
            let font_size = if size_draft {
                self.font_size.clone()
            } else if let Some(style) = &inline {
                style.size.to_string()
            } else if formatting.is_none() {
                self.font_size.clone()
            } else {
                formatting
                    .and_then(|f| f.font_size)
                    .map(|size| size.to_string())
                    .unwrap_or_default()
            };
            let mut font_inputs = row![
                text_input(
                    if mixed_name {
                        "フォント混在"
                    } else {
                        "フォント名"
                    },
                    font_name
                )
                .on_input(Message::FontNameDraft)
                .on_submit_maybe(
                    (formatting.is_none() || name_draft).then_some(Message::ApplyFontName)
                )
                .size(RIBBON_FIELD_TEXT_SIZE)
                .padding(RIBBON_FIELD_PADDING)
                .width(if short_row { 88 } else if narrow { 102 } else { 156 }),
                (!self.doc().read_only).then(|| {
                    let spec = ui_runtime::home_font_search_spec();
                    widget::combo_box(
                        &self.font_choices,
                        if narrow { "検索" } else { &spec.label },
                        None,
                        Message::ChooseFontName,
                    )
                    .size(spec.text_size)
                    .padding(spec.padding)
                    .width(if narrow { 66 } else { spec.width })
                }),
                text_input(if mixed_size { "混在" } else { "サイズ" }, &font_size)
                    .on_input(Message::FontSizeDraft)
                    .on_submit_maybe(
                        (formatting.is_none() || size_draft).then_some(Message::ApplyFontSize)
                    )
                    .size(RIBBON_FIELD_TEXT_SIZE)
                    .padding(RIBBON_FIELD_PADDING)
                    .width(if narrow { 48 } else { 56 })
            ]
            .spacing(3)
            .align_y(iced::Alignment::Center);
            if kind == Kind::Spreadsheet && !single {
                let scripts = ui_runtime::ribbon_home_formats(kind, HomeFormatGroup::Script)
                    .map(|item| self.home_format_command(item, states, [None; 2], narrow));
                if narrow {
                    font_inputs = font_inputs.extend(scripts);
                } else {
                    font_actions = font_actions.push(separator()).extend(scripts);
                }
            }
            groups = if single {
                groups.push(separator()).push(font_inputs).push(font_actions)
            } else if sheet_home {
                groups.push(toolbar_divider(74)).push(
                    column![font_inputs, font_actions].spacing(4)
                )
            } else {
                groups.push(separator()).push(home_group(
                    "フォント", column![font_inputs, font_actions],
                ))
            };
            Some(states)
        };
        if self.doc().kind() == Kind::Document {
            let contextual = self.document_paragraph_range().and_then(|range| {
                let Content::Text(paragraphs) = &self.doc().content else {
                    return None;
                };
                Some(
                    paragraphs[range]
                        .iter()
                        .all(|p| p.format.contextual_spacing),
                )
            });
            let alignment = self.document_paragraph_range().and_then(|range| {
                if let Content::Text(paragraphs) = &self.doc().content {
                    let mut selected = paragraphs[range].iter();
                    let alignment = selected.next()?.format.alignment;
                    selected
                        .all(|p| p.format.alignment == alignment)
                        .then_some(alignment)
                } else {
                    None
                }
            });
            let selection = self.document_paragraph_range();
            let direction = selection.clone().and_then(|range| {
                let Content::Text(paragraphs) = &self.doc().content else {
                    return None;
                };
                let mut selected = paragraphs[range].iter();
                let direction = selected.next()?.format.word_right_to_left;
                selected
                    .all(|paragraph| paragraph.format.word_right_to_left == direction)
                    .then_some(direction)
            });
            let direction_button = |right_to_left| {
                described_command(
                    ui_runtime::word_paragraph_direction(right_to_left),
                    (selection.is_some() && !self.doc().read_only)
                        .then_some(Message::WordParagraphDirection(right_to_left)),
                )
                .style(move |_, status| command_style(status, direction == Some(right_to_left)))
            };
            groups = groups.push(separator()).push(home_group(
                "段落 / 配置",
                row![
                    command_selected(
                        AlignLeft,
                        "左揃え",
                        Message::ParagraphAlign(ParagraphAlignment::Left),
                        alignment == Some(ParagraphAlignment::Left)
                    ),
                    command_selected(
                        AlignCenter,
                        "中央",
                        Message::ParagraphAlign(ParagraphAlignment::Center),
                        alignment == Some(ParagraphAlignment::Center)
                    ),
                    command_selected(
                        AlignRight,
                        "右揃え",
                        Message::ParagraphAlign(ParagraphAlignment::Right),
                        alignment == Some(ParagraphAlignment::Right)
                    ),
                    command_selected(
                        AlignJustify,
                        "両端揃え",
                        Message::ParagraphAlign(ParagraphAlignment::Justify),
                        alignment == Some(ParagraphAlignment::Justify)
                    ),
                    command_selected(
                        AlignJustify,
                        "均等割り付け",
                        Message::ParagraphAlign(ParagraphAlignment::Distributed),
                        alignment == Some(ParagraphAlignment::Distributed)
                    ),
                    direction_button(false),
                    direction_button(true),
                    command(AlignJustify, "段落書式", Message::RibbonTab("段落の書式")),
                    hint(
                        command_toggle(
                            AutoFit,
                            "同一スタイル",
                            contextual.map(|enabled| Message::ParagraphContextualSpacing(!enabled)),
                            contextual == Some(true),
                        ),
                        "同じ段落スタイルが続くときに間隔を詰める"
                    ),
                ]
                .spacing(2),
            ));
        }
        if let Some(ruby) = self.word_ruby_group() {
            groups = groups.push(separator()).push(ruby);
        }
        if let Some(decorations) = self.word_decorations() {
            groups = groups.push(separator()).push(decorations);
        }
        if let (Content::Sheets(ss), Some(states)) = (&self.doc().content, home_states) {
            use crate::ui_abi::{self, SheetRubyControl as R};
            let s = &ss[self.sheet];
            let (has_readings, readings_visible, visibility_mixed) =
                self.sheet_phonetic_visibility(s);
            let mut sizes = self.selected_phonetic_cells(s).map(|cell| {
                cell.phonetic_font.as_ref().map_or_else(
                    || self.sheet_phonetic_font_for(cell, false).size,
                    |style| style.size,
                )
            });
            let common_size = sizes
                .next()
                .filter(|&size| sizes.all(|value| value == size));
            let ruby_state = ui_abi::SHEET_RUBY_HOME
                | (u32::from(!self.doc().read_only) * ui_abi::SHEET_RUBY_EDITABLE)
                | (u32::from(self.on_chart_sheet()) * ui_abi::SHEET_RUBY_CHART_SHEET)
                | (u32::from(has_readings) * ui_abi::SHEET_RUBY_HAS_RANGE_READINGS)
                | (u32::from(visibility_mixed) * ui_abi::SHEET_RUBY_MIXED_VISIBILITY);
            let ruby_controls = ui_runtime::sheet_ruby_controls(ruby_state).map(|(item, enabled)| {
                let spec = ui_runtime::sheet_ruby_field(item);
                match item {
                    R::HomeEdit => hint(
                        sheet_home_button(
                            ui_runtime::toolbar_icon(Ruby),
                            "ルビ編集",
                            enabled.then_some(Message::OpenSheetPhonetics),
                            None,
                        ),
                        &spec.hint,
                    ),
                    R::HomeShow | R::HomeMixed => hint(
                        sheet_home_button(
                            ui_runtime::toolbar_icon(Preview),
                            &spec.label,
                            enabled.then_some(Message::SheetShowPhonetics(!readings_visible)),
                            None,
                        )
                        .style(move |_, status| {
                            selection_command_style(status, readings_visible, visibility_mixed)
                        }),
                        &spec.hint,
                    ),
                    R::Size => self.sheet_phonetic_size_field(
                        common_size,
                        has_readings,
                        enabled,
                        true,
                        enabled.then_some(Message::ApplySheetPhoneticSize),
                    ),
                    R::HomeAutoFit => hint(
                        sheet_home_button(
                            ui_runtime::toolbar_icon(AutoFit),
                            "行高",
                            (enabled && s.can_format_dimension(crate::sheet_edit::Axis::Row))
                                .then_some(Message::AutoFitRows),
                            None,
                        ),
                        &spec.hint,
                    ),
                    _ => unreachable!("editor control in home ruby group"),
                }
            });
            let ruby = if single {
                row![].extend(ruby_controls.take(1)).into()
            } else {
                sheet_home_rows(ruby_controls, 2)
            };
            let format = formatting.and_then(|range| range.number_format);
            let spec = ui_runtime::sheet_home_format_spec();
            let (format_editable, mixed) = ui_runtime::sheet_home_format_state(
                self.doc().read_only,
                self.on_chart_sheet(),
                formatting.is_some(),
                format.is_some(),
            );
            let format_placeholder = if mixed {
                spec.mixed.as_str()
            } else {
                spec.field.label.as_str()
            };
            let number_formats = ui_runtime::home_number_formats();
            let selected_format = format.map(|code| {
                number_formats
                    .iter()
                    .find(|choice| choice.code == code)
                    .cloned()
                    .unwrap_or_else(|| ui_runtime::HomeNumberFormat {
                        code: code.to_owned(),
                        label: spec.custom.clone(),
                    })
            });
            let format_label = selected_format.as_ref().map(|choice| choice.label.as_str());
            let custom_format = selected_format
                .as_ref()
                .filter(|choice| !number_formats.iter().any(|known| known.code == choice.code))
                .map(|choice| choice.code.clone());
            let format_control: Element<'_, Message> = if format_editable {
                pick_list(number_formats, selected_format.clone(), |choice| {
                    Message::NumberFormat(choice.code)
                })
                .placeholder(format_placeholder)
                .text_size(spec.field.text_size)
                .padding(spec.field.padding)
                .style(toolbar_picker)
                .width(if short_row { 90 } else if narrow { 104 } else { 148 })
                .into()
            } else {
                text_input(format_placeholder, format_label.unwrap_or(""))
                    .size(spec.field.text_size)
                    .padding(spec.field.padding)
                    .width(if short_row { 90 } else if narrow { 104 } else { 148 })
                    .into()
            };
            let format_control = if let Some(code) = custom_format {
                widget::tooltip(
                    format_control,
                    container(text(code).size(11))
                        .max_width(420)
                        .padding([4, 7])
                        .style(container::rounded_box),
                    widget::tooltip::Position::Bottom,
                )
                .into()
            } else {
                format_control
            };
            let appearance = formatting.and_then(|range| range.appearance);
            let appearance_label = ui_runtime::cell_appearance_samples()
                .iter()
                .find(|(preset, _)| Some(*preset) == appearance)
                .map_or(spec.appearance.as_str(), |(_, label)| label.as_str());
            let appearance_swatch = appearance.map(|preset| preset.colors().1);
            let appearance_open = self.cell_palette == Some(CellPalette::Appearance);
            let style_picker = hint(
                sheet_home_button(
                    ui_runtime::toolbar_icon(TextFormat),
                    if narrow { "スタイル" } else { appearance_label },
                    format_editable.then_some(Message::ToggleCellPalette(CellPalette::Appearance)),
                    appearance_swatch,
                )
                .style(move |_, status| command_style(status, appearance_open)),
                &spec.appearance_hint,
            );
            let details = hint(sheet_home_button(
                ui_runtime::toolbar_icon(Expand),
                if narrow { "詳細" } else { "セル書式" },
                format_editable.then_some(Message::RibbonTab("セルの書式")),
                None,
            ), &spec.details);
            if single {
                let align = ui_runtime::ribbon_home_formats(Kind::Spreadsheet, HomeFormatGroup::Horizontal)
                    .map(|item| self.home_format_command(item, states, [None; 2], true));
                let merge = if states.button(HomeFormat::UnmergeCells).0 {
                    HomeFormat::UnmergeCells
                } else {
                    HomeFormat::MergeCells
                };
                groups = groups.push(separator()).extend(align)
                    .push(self.home_format_command(HomeFormat::Wrap, states, [None; 2], true))
                    .push(self.home_format_command(merge, states, [None; 2], true))
                    .push(separator()).push(hint(format_control, &spec.group))
                    .extend((!short_row).then_some(style_picker))
                    .push(details).push(separator()).push(ruby);
                if self.tabs[self.active].source_chart.is_some() {
                    groups = groups.push(command(Undo, "グラフに戻る", Message::ReturnToSourceChart));
                }
                return groups.into();
            }
            let format = column![hint(format_control, &spec.group), row![style_picker, details].spacing(4)]
                .spacing(4).align_x(iced::Alignment::Center);
            let actions = |group| row![].spacing(2).extend(
                ui_runtime::ribbon_home_formats(Kind::Spreadsheet, group)
                    .map(|item| self.home_format_command(item, states, [None; 2], narrow))
            );
            let alignment = column![
                actions(HomeFormatGroup::Horizontal),
                actions(HomeFormatGroup::Vertical)
            ].spacing(2).align_x(iced::Alignment::Center);
            groups = groups
                .push(toolbar_divider(74)).push(alignment)
                .push(toolbar_divider(74)).push(format);
            let merge_item = if states.button(HomeFormat::UnmergeCells).0 {
                HomeFormat::UnmergeCells
            } else {
                HomeFormat::MergeCells
            };
            let cells = column![
                    actions(HomeFormatGroup::TextFit),
                    row![
                        self.home_format_command(merge_item, states, [None; 2], narrow),
                        hint(
                            sheet_home_button(
                                ui_runtime::toolbar_icon(Erase),
                                if narrow { "消去" } else { &spec.clear },
                                format_editable.then_some(Message::Clear),
                                None,
                            ),
                            &spec.clear_hint,
                        ),
                    ]
                    .spacing(4)
                ].spacing(2).align_x(iced::Alignment::Center);
            groups = groups.push(toolbar_divider(74)).push(cells)
                .push(toolbar_divider(74)).push(ruby);
            if self.tabs[self.active].source_chart.is_some() {
                groups = groups.push(command(Undo, "グラフに戻る", Message::ReturnToSourceChart));
            }
            // Search already has a dedicated tab in the header.
            return groups.into();
        }
        groups = groups.push(separator()).push(home_group(
            "編集",
            row![command(
                Find,
                "検索・置換",
                Message::RibbonTab("検索と置換")
            )]
            .spacing(4)
            .extend(
                self.tabs[self.active]
                    .source_chart
                    .as_ref()
                    .map(|_| command(Undo, "グラフに戻る", Message::ReturnToSourceChart)),
            ),
        ));
        groups.into()
    }
}
fn legend_controls<'a>(chart: &Chart, layout: &'a str, editable: bool) -> Element<'a, Message> {
    group(
        "凡例",
        column![
            row![
                checkbox(chart.series_legend)
                    .label("表示")
                    .text_size(11)
                    .on_toggle_maybe(editable.then_some(Message::ChartLegend)),
                checkbox(chart.legend_overlay)
                    .label("重ねる")
                    .text_size(11)
                    .on_toggle_maybe(editable.then_some(Message::ChartLegendOverlay))
            ]
            .spacing(5),
            pick_list(
                [
                    LegendPosition::Bottom,
                    LegendPosition::Top,
                    LegendPosition::Left,
                    LegendPosition::Right,
                    LegendPosition::TopRight
                ]
                .into_iter()
                .filter(|position| editable || *position == chart.legend_side())
                .collect::<Vec<_>>(),
                Some(chart.legend_side()),
                Message::ChartLegendPosition
            )
            .text_size(11)
            .padding(3)
            .width(130),
            row![
                hint(
                    text_input("左, 上, 幅, 高さ (% / 自動)", layout)
                        .on_input_maybe(editable.then_some(Message::LegendLayoutDraft))
                        .on_submit_maybe(editable.then_some(Message::ApplyLegendLayout))
                        .size(10)
                        .padding(3)
                        .width(122),
                    "左・上に「相対 -8」と入力すると、自動位置から -8% ずらします。",
                ),
                command_toggle(
                    IconKind::Save,
                    "適用",
                    editable.then_some(Message::ApplyLegendLayout),
                    false
                ),
                command_toggle(
                    IconKind::Undo,
                    "自動",
                    (editable && formats::legend_manual_layout(chart).is_some())
                        .then_some(Message::AutoLegendLayout),
                    false
                ),
            ]
            .spacing(3)
            .align_y(iced::Alignment::Center)
        ]
        .spacing(5),
    )
}
fn small_field<'a>(
    label: &'a str,
    value: &str,
    message: impl Fn(String) -> Message + 'a,
    width: f32,
) -> Element<'a, Message> {
    small_field_editable(true, label, value, message, width)
}

fn margin_side_field(
    side: u8,
    item: PrintField,
    draft: Option<&str>,
    points: f32,
    editable: bool,
) -> Element<'static, Message> {
    let spec = ui_runtime::print_field(item);
    let value = draft.map_or_else(|| points.to_string(), str::to_owned);
    row![
        text(&spec.label).size(spec.height),
        described_print_input(spec, "pt", &value)
            .on_input_maybe(editable.then_some(move |text| Message::MarginSideDraft(side, text)))
            .on_submit_maybe(editable.then_some(Message::ApplyMarginSide(side))),
    ]
    .spacing(5)
    .align_y(iced::Alignment::Center)
    .into()
}

fn all_margins_field(
    editable: bool,
    draft: Option<&str>,
    points: Option<f32>,
) -> Element<'static, Message> {
    let current = points.map(|value| value.to_string()).unwrap_or_default();
    row![
        text("全辺 pt").size(13),
        text_input(
            if points.is_some() { "pt" } else { "混在" },
            draft.unwrap_or(&current)
        )
        .on_input_maybe(editable.then_some(Message::AllMarginsDraft))
        .on_submit_maybe(editable.then_some(Message::ApplyAllMargins))
        .size(RIBBON_FIELD_TEXT_SIZE)
        .padding(RIBBON_FIELD_PADDING)
        .width(85)
    ]
    .spacing(5)
    .align_y(iced::Alignment::Center)
    .into()
}

fn print_item_row<T: Copy + PartialEq + 'static>(
    item: crate::ui_abi::PrintItem,
    value: fn(crate::ui_abi::PrintItemChoice) -> T,
    current: T,
    message: fn(T) -> Message,
    editable: bool,
) -> Element<'static, Message> {
    #[derive(Clone, Copy, PartialEq)]
    struct OptionLabel<T> {
        label: &'static str,
        value: T,
    }
    impl<T> std::fmt::Display for OptionLabel<T> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(self.label)
        }
    }

    let (spec, choices) = ui_runtime::print_item(item);
    let options: Vec<_> = choices
        .iter()
        .map(|(choice, label)| OptionLabel {
            label,
            value: value(*choice),
        })
        .collect();
    let selected = options
        .iter()
        .copied()
        .find(|option| option.value == current);
    let control: Element<'static, Message> = if editable {
        pick_list(options, selected, move |option| message(option.value))
            .text_size(spec.text_size)
            .padding(spec.padding)
            .width(spec.width)
            .into()
    } else {
        described_print_input(spec, "", selected.map_or("", |option| option.label)).into()
    };
    row![text(&spec.label).size(spec.text_size), control]
        .spacing(5)
        .align_y(iced::Alignment::Center)
        .into()
}

fn print_checkbox<'a>(item: PrintToggle, checked: bool) -> iced::widget::Checkbox<'a, Message> {
    let spec = ui_runtime::print_toggle(item);
    checkbox(checked)
        .label(&spec.label)
        .size(spec.size)
        .text_size(spec.text_size)
}

fn described_print_input(
    spec: &'static ui_runtime::RibbonInput,
    placeholder: &str,
    value: &str,
) -> iced::widget::TextInput<'static, Message> {
    text_input(placeholder, value)
        .size(spec.text_size)
        .padding(spec.padding)
        .width(spec.width)
}

fn print_input(
    item: crate::ui_abi::PrintField,
    value: &str,
) -> iced::widget::TextInput<'static, Message> {
    let spec = ui_runtime::print_field(item);
    described_print_input(spec, &spec.label, value)
}

fn small_field_editable<'a>(
    editable: bool,
    label: &'a str,
    value: &str,
    message: impl Fn(String) -> Message + 'a,
    width: f32,
) -> Element<'a, Message> {
    row![
        text(label).size(13),
        text_input("", value)
            .on_input_maybe(editable.then_some(message))
            .size(14)
            .padding([4, 4])
            .width(width.max(48.))
    ]
    .spacing(5)
    .align_y(iced::Alignment::Center)
    .into()
}
const RIBBON_SURFACE: Color = Color::WHITE;

fn toolbar_picker(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let mut style = pick_list::default(theme, status);
    style.background = if status == pick_list::Status::Active {
        Color::WHITE.into()
    } else {
        Color::from_rgb8(230, 235, 242).into()
    };
    style.border.color = Color::from_rgb8(205, 213, 222);
    style.border.radius = 2.into();
    style
}

fn series_reference_field<'a>(
    label: &'a str,
    input: widget::TextInput<'a, Message>,
    compact: bool,
) -> widget::Row<'a, Message> {
    row![
        text(label).size(12).width(42),
        input.size(14).padding([if compact { 2 } else { 4 }, 6]).width(224),
    ]
    .spacing(3)
    .align_y(iced::Alignment::Center)
}

fn group<'a>(
    label: impl widget::text::IntoFragment<'a>,
    body: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    captioned_group(label, container(body))
}
fn header_variant_commands(
    footer: bool,
    first: bool,
    odd_even: bool,
) -> widget::Row<'static, Message> {
    row![
        compact_selected(
            IconKind::MoveDown,
            "フッター",
            Message::HeaderEditFooter(!footer),
            footer
        ),
        compact_selected(
            IconKind::FileNew,
            "先頭別",
            Message::DifferentFirst(!first),
            first
        ),
        compact_selected(
            IconKind::Copy,
            "奇偶別",
            Message::DifferentOddEven(!odd_even),
            odd_even
        ),
    ]
    .spacing(2)
    .align_y(iced::Alignment::Center)
}
fn chart_title_editor<'a>(
    content: &'a text_editor::Content,
    control: crate::ui_abi::ChartSourceControl,
    on_action: Option<impl Fn(text_editor::Action) -> Message + 'a>,
) -> Element<'a, Message> {
    let field = ui_runtime::chart_source_spec(control);
    let editor = text_editor(content)
        .placeholder(&field.label)
        .size(field.text_size)
        .line_height(1.)
        .padding(field.padding)
        .height(field.height)
        .width(field.width);
    match on_action {
        Some(on_action) => editor.on_action(on_action).into(),
        None => editor.into(),
    }
}

fn cell_layout_picker_control<'a>(
    (spec, choices): &'a (ui_runtime::RibbonInput, Vec<String>),
    selected: Option<String>,
    placeholder: &'a str,
    editable: bool,
    on_select: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    if editable {
        pick_list(choices.as_slice(), selected, on_select)
            .placeholder(placeholder)
            .width(spec.width)
            .text_size(spec.text_size)
            .padding(spec.padding)
            .into()
    } else {
        text_input(placeholder, selected.as_deref().unwrap_or(""))
            .width(spec.width)
            .size(spec.text_size)
            .padding(spec.padding)
            .into()
    }
}

fn sheet_home_rows<'a>(
    mut items: impl Iterator<Item = Element<'a, Message>>,
    first_row: usize,
) -> Element<'a, Message> {
    let top = row![].spacing(2).align_y(iced::Alignment::Center)
        .extend(items.by_ref().take(first_row));
    let bottom = row![].spacing(2).align_y(iced::Alignment::Center).extend(items);
    column![top, bottom].spacing(2).align_x(iced::Alignment::Center).into()
}

fn sheet_home_button<'a>(
    icon: &widget::image::Handle,
    label: &'a str,
    action: Option<Message>,
    swatch: Option<[u8; 3]>,
) -> widget::Button<'a, Message> {
    button(raster_icon_caption_with_swatch(icon, label, 20., 12., swatch))
        .width((label.chars().count() as u32 * 12 + 8).max(36))
        .height(42)
        .padding([2, 3])
        .on_press_maybe(action)
        .style(|_, status| command_style(status, false))
}

fn file_group<'a>(
    label: impl widget::text::IntoFragment<'a>,
    body: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    // Align short commands with two-row print controls without clipping taller groups.
    captioned_group_with_metrics(
        label,
        row![widget::Space::new().width(1).height(96), container(body)]
            .align_y(iced::Alignment::Center),
        15,
        3,
    )
}
fn home_group<'a>(label: &'a str, body: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    captioned_group(
        label,
        container(body)
            .height(crate::ui_abi::HOME_GROUP_HEIGHT)
            .align_y(iced::Alignment::Center),
    )
}
fn captioned_group<'a>(
    label: impl widget::text::IntoFragment<'a>,
    body: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    captioned_group_with_metrics(label, body, 18, 3)
}
fn captioned_group_with_metrics<'a>(
    label: impl widget::text::IntoFragment<'a>,
    body: impl Into<Element<'a, Message>>,
    text_size: u32,
    gap: u32,
) -> Element<'a, Message> {
    container(column![
        body.into(),
        container(
            text(label)
                .size(text_size)
                .color(Color::from_rgb8(81, 93, 109))
        )
        .width(Length::Fill)
        .align_x(iced::Alignment::Center)
    ]
    .spacing(gap))
    .id(RIBBON_COMMAND_GROUP)
    .into()
}
fn separator() -> Element<'static, Message> {
    toolbar_divider(34)
}
fn toolbar_divider(height: u32) -> Element<'static, Message> {
    container(widget::Space::new().width(1).height(height))
        .style(|_| container::Style::default().background(Color::from_rgb8(218, 222, 228)))
        .into()
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct RubyPointSize(Option<u16>);

impl std::fmt::Display for RubyPointSize {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(size) = self.0 {
            write!(output, "{} pt", f32::from(size) / 2.)
        } else {
            let spec = ui_runtime::word_ruby_field(crate::ui_abi::WordRubyControl::SizeDefault, false);
            output.write_str(&spec.label)
        }
    }
}

fn word_ruby_size_picker(
    current: Option<u16>,
    enabled: bool,
    header: bool,
) -> Element<'static, Message> {
    use crate::ui_abi::WordRubyControl;
    if !enabled {
        return widget::Space::new().into();
    }
    let spec = ui_runtime::word_ruby_field(WordRubyControl::SizePicker, header);
    let mut sizes: Vec<_> = (1..=24)
        .chain([28, 32, 36, 40, 48, 56, 64, 72, 96, 144, 200])
        .collect();
    if let Some(size) = current
        && let Err(index) = sizes.binary_search(&size)
    {
        sizes.insert(index, size);
    }
    pick_list(
        std::iter::once(RubyPointSize(None))
            .chain(sizes.into_iter().map(|size| RubyPointSize(Some(size))))
            .collect::<Vec<_>>(),
        current.map(|size| RubyPointSize(Some(size))),
        move |size| {
            if header {
                Message::WordHeaderRubySize(size.0)
            } else {
                Message::WordRubySize(size.0)
            }
        },
    )
    .placeholder(&spec.label)
    .text_size(spec.text_size)
    .padding(spec.padding)
    .width(spec.width)
    .into()
}

fn word_ruby_alignment_picker(
    doc: &Document,
    current: Option<crate::app::RubyAlignment>,
    header: bool,
) -> Element<'static, Message> {
    use crate::{app::RubyAlignment as A, ui_abi::WordRubyControl as R};
    let Some(current) = current else {
        return row![].into();
    };
    let alignments = [
        (R::AlignCenter, A::Center),
        (R::AlignStart, A::Start),
        (R::AlignEnd, A::End),
        (R::AlignDistributeLetter, A::DistributeLetter),
        (R::AlignDistributeSpace, A::DistributeSpace),
        (R::AlignRightVertical, A::RightVertical),
    ];
    let supported = alignments
        .into_iter()
        .filter(|&(_, alignment)| {
            crate::formats::word_selection::ruby_alignment_supported(doc, alignment)
        })
        .fold(0, |mask, (control, _)| mask | (1 << control as u32));
    let choices = ui_runtime::word_ruby_alignments(supported)
        .map(|control| {
            let alignment = alignments
                .iter()
                .find(|(candidate, _)| *candidate as u8 == control as u8)
                .expect("known Word ruby alignment")
                .1;
            (
                ui_runtime::word_ruby_field(control, header).label.as_str(),
                alignment,
            )
        })
        .collect::<Vec<_>>();
    let selected = choices
        .iter()
        .find_map(|&(label, value)| (value == current).then_some(label));
    let spec = ui_runtime::word_ruby_field(R::AlignmentPicker, header);
    pick_list(
        choices.iter().map(|&(label, _)| label).collect::<Vec<_>>(),
        selected,
        move |label| {
            let alignment = choices
                .iter()
                .find_map(|&(candidate, value)| (candidate == label).then_some(value))
                .unwrap_or(current);
            if header {
                Message::WordHeaderRubyAlignment(alignment)
            } else {
                Message::WordRubyAlignment(alignment)
            }
        },
    )
    .text_size(spec.text_size)
    .padding(spec.padding)
    .into()
}

fn word_ruby_command(
    item: crate::ui_abi::WordRubyControl,
    header: bool,
    message: Option<Message>,
) -> Element<'static, Message> {
    let spec = ui_runtime::word_ruby_button(item, header);
    let tooltip = &ui_runtime::word_ruby_field(item, header).hint;
    hint(
        described_command(spec, message).style(|_, status| command_style(status, false)),
        tooltip,
    )
}

fn chart_print_size_buttons(
    current: Option<XlsChartPrintSize>,
    editable: bool,
    message: impl Fn(XlsChartPrintSize) -> Message,
) -> Element<'static, Message> {
    use crate::ui_abi::PrintButton::{ChartActualSize, ChartFillPage, ChartProportional};
    let sizes = [
        (ChartFillPage, XlsChartPrintSize::FillPage),
        (ChartProportional, XlsChartPrintSize::Proportional),
        (ChartActualSize, XlsChartPrintSize::Actual),
    ];
    let selected = sizes
        .iter()
        .find_map(|&(button, size)| (current == Some(size)).then_some(button));
    row(
        ui_runtime::chart_print_size_controls(selected, editable).map(
            |(button, enabled, selected)| {
                let size = sizes
                    .iter()
                    .find_map(|&(candidate, size)| {
                        (candidate as u8 == button as u8).then_some(size)
                    })
                    .expect("known chart print size control");
                let spec = ui_runtime::print_button(button);
                hint(
                    described_command(spec, enabled.then(|| message(size))).style(
                        move |_, status| {
                            let mut style = command_style(status, selected);
                            if selected && status == button::Status::Disabled {
                                style.border.color = Color::from_rgb8(103, 119, 138);
                                style.border.width = 1.;
                            }
                            style
                        },
                    ),
                    &spec.label,
                )
            },
        ),
    )
    .spacing(2)
    .into()
}

fn slide_output_button(command: FileCommand, message: Message) -> Element<'static, Message> {
    let spec = ui_runtime::file_button(command);
    hint(
        described_command(spec, Some(message)).style(|_, status| command_style(status, false)),
        &spec.label,
    )
}

fn described_command(
    spec: &'static ui_runtime::RibbonButton,
    message: Option<Message>,
) -> widget::Button<'static, Message> {
    described_command_with_swatch(spec, &spec.label, message, None)
}

fn described_command_with_swatch(
    spec: &'static ui_runtime::RibbonButton,
    label: &'static str,
    message: Option<Message>,
    swatch: Option<[u8; 3]>,
) -> widget::Button<'static, Message> {
    button(raster_icon_caption_with_swatch(
        &spec.raster,
        label,
        spec.icon_size,
        spec.text_size,
        swatch,
    ))
    .width(spec.width)
    .height(spec.height)
    .padding(spec.padding)
    .on_press_maybe(message)
}

fn icon_caption<'a>(
    icon: IconKind,
    label: &'a str,
    icon_size: f32,
    label_size: f32,
) -> Element<'a, Message> {
    column![
        icon_graphic(icon, icon_size),
        text(label).size(label_size).wrapping(text::Wrapping::None),
    ]
    .width(Length::Fill)
    .align_x(iced::Alignment::Center)
    .spacing(1)
    .into()
}

fn icon_graphic(icon: IconKind, size: f32) -> Element<'static, Message> {
    widget::image(ui_runtime::toolbar_icon(icon).clone())
        .width(size)
        .height(size)
        .into()
}

fn raster_icon_caption<'a>(
    icon: &widget::image::Handle,
    label: &'a str,
    icon_size: f32,
    label_size: f32,
) -> Element<'a, Message> {
    raster_icon_caption_with_swatch(icon, label, icon_size, label_size, None)
}

fn raster_icon_caption_with_swatch<'a>(
    icon: &widget::image::Handle,
    label: &'a str,
    icon_size: f32,
    label_size: f32,
    swatch: Option<[u8; 3]>,
) -> Element<'a, Message> {
    let icon = widget::image(icon.clone())
        .width(icon_size)
        .height(icon_size);
    let icon: Element<'_, Message> = if let Some([r, g, b]) = swatch {
        let strip = container(widget::Space::new())
            .width(icon_size)
            .height(4)
            .style(move |_| container::Style {
                background: Some(Color::from_rgb8(r, g, b).into()),
                border: iced::Border::default()
                    .color(Color::from_rgb8(102, 115, 127))
                    .width(1),
                ..container::Style::default()
            });
        widget::stack([
            icon.into(),
            container(strip)
                .height(icon_size)
                .align_y(iced::alignment::Vertical::Bottom)
                .into(),
        ])
        .into()
    } else {
        icon.into()
    };
    column![
        icon,
        text(label).size(label_size).wrapping(text::Wrapping::None),
    ]
    .width(Length::Fill)
    .align_x(iced::Alignment::Center)
    .spacing(1)
    .into()
}

pub(super) fn cell_palette<'a>(
    target: CellPalette,
    formatting: Option<RangeFormatting<'_>>,
    color_draft: &'a str,
    border: (&str, &'a str),
) -> Element<'a, Message> {
    let row = row![].spacing(4).align_y(iced::Alignment::Center);
    let controls = match target {
        CellPalette::Fill | CellPalette::Text => {
            cell_color_buttons(row, target == CellPalette::Text, formatting)
                .push(
                    text_input("#RRGGBB", color_draft)
                        .on_input(Message::CellPaletteColorDraft)
                        .on_submit(Message::ApplyCellPaletteColor)
                        .size(11)
                        .padding([3, 5])
                        .width(79),
                )
                .push(
                    button(text("適用").size(11))
                        .padding([3, 6])
                        .style(|_, status| toolbar_button(status))
                        .on_press_maybe(
                            (!color_draft.trim().is_empty())
                                .then_some(Message::ApplyCellPaletteColor),
                        ),
                )
        }
        CellPalette::Appearance => row
            .extend(
                ui_runtime::cell_appearance_samples()
                    .iter()
                    .map(|(appearance, label)| {
                        let appearance = *appearance;
                        let active =
                            formatting.and_then(|range| range.appearance) == Some(appearance);
                        let ([r, g, b], [red, green, blue], bold) = appearance.colors();
                        let caption = if active {
                            format!("✓ {label}")
                        } else {
                            label.to_string()
                        };
                        let sample = text(caption).size(16).font(iced::Font {
                            weight: if bold {
                                iced::font::Weight::Bold
                            } else {
                                iced::font::Weight::Normal
                            },
                            ..iced::Font::DEFAULT
                        });
                        let command = button(container(sample).center_x(72).center_y(36))
                            .padding(0)
                            .on_press(Message::CellAppearance(appearance))
                            .style(move |_, status| {
                                let mut style = toolbar_button(status);
                                style.background = Some(Color::from_rgb8(red, green, blue).into());
                                style.text_color = Color::from_rgb8(r, g, b);
                                style.border.width = if active { 2. } else { 1. };
                                style.border.color = if active
                                    || matches!(
                                        status,
                                        button::Status::Hovered | button::Status::Pressed
                                    ) {
                                    Color::from_rgb8(50, 114, 172)
                                } else {
                                    Color::from_rgba(0., 0., 0., 0.16)
                                };
                                style
                            });
                        hint(command, label)
                    }),
            )
            .extend(
                formatting
                    .filter(|range| {
                        range.fill.is_none()
                            || range.fill_colors.iter().any(Option::is_none)
                            || range.font_color.is_none()
                            || range.font[0].is_none()
                    })
                    .map(|_| {
                        text("混在")
                            .size(14)
                            .color(Color::from_rgb8(82, 98, 111))
                            .into()
                    }),
            )
            .push(hint(
                palette_command("書式解除", Message::ClearCellFormatting),
                "値・数式・ふりがなを残し、行・列の既定の書式に戻します",
            )),
        CellPalette::Borders => row
            .extend(cell_border_commands())
            .extend(cell_border_fields(border.0, border.1)),
    };
    container(controls.push(palette_command(
        "詳細書式",
        Message::RibbonTab("セルの書式"),
    )))
    .padding([3, 8])
    .width(Length::Fill)
    .style(|_| container::Style::default().background(Color::from_rgb8(242, 246, 245)))
    .into()
}

struct CellBorderSample(Option<CellBorder>);

impl canvas::Program<Message> for CellBorderSample {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), Color::WHITE);
        if let Some(line) = &self.0 {
            let y = bounds.height * 0.5;
            for draw in
                crate::cells::border_draws(line, [4., y], [bounds.width - 4., y], 4. / 3., None)
            {
                if let layout::Draw::Path {
                    commands,
                    stroke: Some(stroke),
                    ..
                } = draw
                    && let [PathCommand::Move([x, y]), PathCommand::Line([x2, y2])] =
                        commands.as_slice()
                {
                    let [red, green, blue, _] = stroke.color;
                    frame.stroke(
                        &canvas::Path::line(Point::new(*x, *y), Point::new(*x2, *y2)),
                        canvas::Stroke {
                            line_dash: canvas::LineDash {
                                segments: &stroke.dash,
                                offset: 0,
                            },
                            ..canvas::Stroke::default()
                                .with_color(Color::from_rgb8(red, green, blue))
                                .with_width(stroke.width)
                        },
                    );
                }
            }
        }
        vec![frame.into_geometry()]
    }
}

fn cell_border_fields<'a>(style: &str, color: &'a str) -> [Element<'a, Message>; 2] {
    let style_value = sheet_border_style(style);
    let sample = CellBorderSample(style_value.zip(parse_shape_color(color).flatten()).map(
        |(style, color)| CellBorder {
            style: style.into(),
            color,
        },
    ));
    [
        hint(
            pick_list(
                [
                    "実線（細）",
                    "実線（中）",
                    "実線（太）",
                    "二重線",
                    "点線",
                    "破線",
                    "一点鎖線",
                    "線なし",
                ]
                .map(str::to_owned),
                Some(style.to_owned()),
                Message::BorderStyle,
            )
            .text_size(11)
            .padding(3)
            .width(110),
            "罫線の線種",
        ),
        row![
            hint(
                text_input("#RRGGBB", color)
                    .on_input_maybe(style_value.is_some().then_some(Message::BorderColor))
                    .size(11)
                    .padding(3)
                    .width(79),
                "罫線色を入力してから、引く辺を選択",
            ),
            hint(canvas(sample).width(48).height(19), "適用する罫線"),
        ]
        .spacing(4)
        .align_y(iced::Alignment::Center)
        .into(),
    ]
}

fn cell_border_commands<'a>() -> impl Iterator<Item = Element<'a, Message>> {
    use crate::cells::BorderPreset;
    use IconKind::*;
    [
        (BorderPreset::All, Borders, "格子"),
        (BorderPreset::Outer, OuterBorders, "外枠"),
        (BorderPreset::Top, TopBorder, "上罫線"),
        (BorderPreset::Bottom, BottomBorder, "下罫線"),
        (BorderPreset::Left, LeftBorder, "左罫線"),
        (BorderPreset::Right, RightBorder, "右罫線"),
        (BorderPreset::InsideHorizontal, BetweenBorder, "内側横罫線"),
        (BorderPreset::InsideVertical, InsideBorder, "内側縦罫線"),
        (BorderPreset::None, NoBorders, "罫線なし"),
    ]
    .into_iter()
    .map(|(preset, icon, label)| compact(icon, label, Message::CellBorders(preset)))
}

fn palette_command(label: &'static str, message: Message) -> Element<'static, Message> {
    button(text(label).size(14))
        .padding([4, 7])
        .style(|_, status| toolbar_button(status))
        .on_press(message)
        .into()
}

fn cell_color_buttons<'a>(
    controls: widget::Row<'a, Message>,
    text_color: bool,
    formatting: Option<RangeFormatting<'_>>,
) -> widget::Row<'a, Message> {
    let fill = formatting.and_then(|format| format.fill);
    let current_color = if text_color {
        formatting.and_then(|format| format.font_color)
    } else {
        formatting
            .filter(|_| fill == Some(CellFillChoice::Solid))
            .and_then(|format| format.fill_colors[1])
    };
    let label: Element<'static, Message> = if text_color {
        text("文字色").size(11).into()
    } else {
        button(text("塗りなし").size(11))
            .padding([3, 6])
            .style(move |_, status| command_style(status, fill == Some(CellFillChoice::None)))
            .on_press(Message::SetCellFill(None))
            .into()
    };
    let colors = ui_runtime::cell_color_swatches(text_color);
    let custom_color = current_color
        .filter(|color| !colors.iter().any(|(_, swatch)| swatch == color))
        .map(|[r, g, b]| (format!("#{r:02X}{g:02X}{b:02X}"), [r, g, b]));
    controls.push(label).extend(
        colors
            .iter()
            .cloned()
            .chain(custom_color)
            .map(|(label, color)| {
                let [r, g, b] = color;
                let selected = current_color == Some(color);
                widget::tooltip(
                    button(
                        container(text(if selected { "✓" } else { "" }).size(13))
                            .center_x(24)
                            .center_y(21),
                    )
                    .width(24)
                    .height(21)
                    .padding(0)
                    .on_press(if text_color {
                        Message::SetCellTextColor(color)
                    } else {
                        Message::SetCellFill(Some(color))
                    })
                    .style(move |_, status| {
                        let mut style = command_style(status, selected);
                        style.background = Some(Color::from_rgb8(r, g, b).into());
                        style.border.width = 1.;
                        let brightness =
                            299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b);
                        style.text_color = if brightness >= 140_000 {
                            Color::BLACK
                        } else {
                            Color::WHITE
                        };
                        style
                    }),
                    container(text(label).size(12))
                        .padding([6, 9])
                        .style(container::rounded_box),
                    widget::tooltip::Position::Bottom,
                )
                .into()
            }),
    )
}

pub(super) fn folder_bar<'a>(
    directory: &std::path::Path,
    path: &'a str,
    selected: usize,
) -> Element<'a, Message> {
    let parent = directory.parent().unwrap_or(directory).to_path_buf();
    let destination = if directory.to_string_lossy() == path {
        directory.to_path_buf()
    } else {
        PathBuf::from(path)
    };
    container(
        row![
            compact(IconKind::MoveUp, "親フォルダ", Message::Navigate(parent)),
            text_input("フォルダ", path)
                .on_input(Message::BrowsePath)
                .on_submit(Message::Navigate(destination))
                .size(12)
                .padding([2, 5]),
            button(text("選択した文書を開く").size(12))
                .on_press_maybe((selected != 0).then_some(Message::OpenBrowserSelection))
                .style(|_, status| toolbar_button(status)),
            compact(IconKind::Close, "閉じる", Message::Browse),
        ]
        .spacing(4)
        .align_y(iced::Alignment::Center),
    )
    .padding([0, 4])
    .width(Length::Fill)
    .style(|_| container::Style::default().background(Color::from_rgb8(241, 243, 246)))
    .into()
}
fn document_picker_label<'a>(
    title: &str,
    path: Option<&std::path::Path>,
    other_parents: impl Iterator<Item = &'a std::path::Path> + Clone,
) -> String {
    let Some(parent) = path.and_then(std::path::Path::parent) else {
        return title.to_owned();
    };
    if other_parents.clone().next().is_none() {
        return title.to_owned();
    }
    let components: Vec<_> = parent.components().rev().collect();
    let suffix = (1..=components.len())
        .map(|length| {
            components[..length]
                .iter()
                .rev()
                .collect::<std::path::PathBuf>()
        })
        .find(|suffix| !other_parents.clone().any(|other| other.ends_with(suffix)));
    let folder = suffix.as_deref().unwrap_or(parent);
    format!("{title} — {}", folder.display())
}

#[test]
fn same_name_documents_show_distinct_folder_suffixes() {
    use std::path::Path;
    let name = "集計 🦀.xlsx";
    let left = Path::new("第一/共有/集計 🦀.xlsx");
    let right = Path::new("第二/共有/集計 🦀.xlsx");
    let expected = Path::new("第一").join("共有");
    assert_eq!(
        document_picker_label(name, Some(left), right.parent().into_iter()),
        format!("{name} — {}", expected.display())
    );
    assert_eq!(
        document_picker_label(name, Some(left), std::iter::empty()),
        name
    );
}

const SHEET_HEADER_HEIGHT: u32 = 34;

fn header_command(
    item: crate::ui_abi::HeaderItem,
    action: Option<Message>,
    compact: bool,
) -> Element<'static, Message> {
    use crate::ui_abi::HeaderItem::{Collapse, Expand};
    let spec = ui_runtime::header_button(item);
    let caption = if compact {
        container(widget::image(spec.raster.clone()).width(21).height(21))
            .center(Length::Fill)
            .into()
    } else {
        raster_icon_caption(
            &spec.raster,
            &spec.label,
            spec.icon_size.into(),
            spec.text_size.into(),
        )
    };
    hint(
        button(caption)
            .width(if compact { 38 } else { u32::from(spec.width) })
            .height(if compact { SHEET_HEADER_HEIGHT } else { u32::from(spec.height) })
            .padding(spec.padding.map(u16::from))
            .on_press_maybe(action)
            .style(move |_, status| {
                if matches!(item, Expand | Collapse) {
                    toolbar_button(status)
                } else {
                    command_style(status, false)
                }
            }),
        &spec.tooltip,
    )
}
const RIBBON_TABS_SCROLL: &str = "ribbon-tabs";
pub(super) const RIBBON_COMMANDS_SCROLL: &str = "ribbon-commands";
const RIBBON_COMMAND_GROUP: &str = "ribbon-command-group";
pub(super) const RIBBON_CHART_AXIS_LABELS: &str = "ribbon-chart-axis-labels";

pub(super) struct RevealScrollableItem {
    target: &'static str,
    scroll_id: &'static str,
    vertical: bool,
    viewport: Option<(Rectangle, Rectangle, iced::Vector)>,
    item: Option<Rectangle>,
}

impl RevealScrollableItem {
    pub(super) fn new(target: &'static str) -> Self {
        Self::in_scrollable(target, RIBBON_COMMANDS_SCROLL)
    }

    pub(super) fn in_scrollable(target: &'static str, scroll_id: &'static str) -> Self {
        Self {
            target,
            scroll_id,
            vertical: false,
            viewport: None,
            item: None,
        }
    }

    pub(super) fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }
}

impl iced::advanced::widget::Operation<Message> for RevealScrollableItem {
    fn traverse(
        &mut self,
        operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation<Message>),
    ) {
        operate(self);
    }

    fn container(&mut self, id: Option<&iced::advanced::widget::Id>, bounds: Rectangle) {
        if id == Some(&iced::advanced::widget::Id::new(self.target)) {
            self.item = Some(bounds);
        }
    }

    fn focusable(
        &mut self,
        id: Option<&iced::advanced::widget::Id>,
        bounds: Rectangle,
        _: &mut dyn iced::advanced::widget::operation::Focusable,
    ) {
        self.container(id, bounds);
    }

    fn scrollable(
        &mut self,
        id: Option<&iced::advanced::widget::Id>,
        bounds: Rectangle,
        content: Rectangle,
        offset: iced::Vector,
        _: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        if id == Some(&iced::advanced::widget::Id::new(self.scroll_id)) {
            self.viewport = Some((bounds, content, offset));
        }
    }

    fn finish(&self) -> iced::advanced::widget::operation::Outcome<Message> {
        use iced::advanced::widget::{Id, operation::Outcome};
        let (Some((viewport, content, offset)), Some(item)) = (self.viewport, self.item) else {
            return Outcome::None;
        };
        let (start, length, offset, available, total) = if self.vertical {
            (item.y - content.y, item.height, offset.y, viewport.height, content.height)
        } else {
            (item.x - content.x, item.width, offset.x, viewport.width, content.width)
        };
        let target = ui_runtime::ribbon_range_reveal(
            start, start + length, offset, available, total,
        );
        if target == offset {
            return Outcome::None;
        }
        Outcome::Chain(Box::new(
            iced::advanced::widget::operation::scrollable::scroll_to(
                Id::new(self.scroll_id),
                scrollable::AbsoluteOffset {
                    x: (!self.vertical).then_some(target),
                    y: self.vertical.then_some(target),
                },
            ),
        ))
    }
}

pub(super) struct PageRibbonCommands {
    direction: f32,
    viewport: Option<(Rectangle, Rectangle, f32)>,
    groups: Vec<Rectangle>,
}

impl PageRibbonCommands {
    pub(super) fn new(direction: f32) -> Self {
        Self {
            direction,
            viewport: None,
            groups: Vec::new(),
        }
    }
}

fn ribbon_command_group_page(
    offset: f32,
    width: f32,
    total: f32,
    direction: f32,
    ranges: impl Iterator<Item = (f32, f32)>,
) -> f32 {
    let target = ui_runtime::ribbon_command_page(offset, width, total, direction);
    // Align the leading edge when it would split a group that fits on one page.
    let edge = if direction > 0. { target } else { target + width };
    let crossed = ranges
        .filter(|&(start, end)| start < edge && edge < end && end - start <= width)
        .max_by(|&(a, b), &(c, d)| (b - a).total_cmp(&(d - c)));
    if let Some((start, end)) = crossed {
        let aligned = ui_runtime::ribbon_range_reveal(start, end, target, width, total);
        if direction * (aligned - offset) > 0. {
            return aligned;
        }
    }
    target
}

#[test]
fn paging_keeps_a_crossed_ribbon_group_visible_when_it_fits() {
    let page = |offset, width, direction, range| {
        ribbon_command_group_page(offset, width, 900., direction, std::iter::once(range))
    };
    assert_eq!(page(0., 300., 1., (240., 345.)), 240.);
    assert_eq!(page(300., 300., -1., (330., 410.)), 110.);
    assert_eq!(page(0., 300., 1., (200., 600.)), 248.);
    assert_eq!(page(10., 80., 1., (0., 60.)), 50.);
    assert_eq!(page(600., 300., 1., (580., 650.)), 600.);
    assert_eq!(page(0., 300., -1., (270., 370.)), 0.);
}

impl iced::advanced::widget::Operation<Message> for PageRibbonCommands {
    fn traverse(
        &mut self,
        operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation<Message>),
    ) {
        operate(self);
    }

    fn container(&mut self, id: Option<&iced::advanced::widget::Id>, bounds: Rectangle) {
        if id == Some(&iced::advanced::widget::Id::new(RIBBON_COMMAND_GROUP)) {
            self.groups.push(bounds);
        }
    }

    fn scrollable(
        &mut self,
        id: Option<&iced::advanced::widget::Id>,
        bounds: Rectangle,
        content: Rectangle,
        offset: iced::Vector,
        _: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        if id == Some(&iced::advanced::widget::Id::new(RIBBON_COMMANDS_SCROLL)) {
            self.viewport = Some((bounds, content, offset.x));
        }
    }

    fn finish(&self) -> iced::advanced::widget::operation::Outcome<Message> {
        use iced::advanced::widget::{Id, operation::Outcome};
        let Some((bounds, content, offset)) = self.viewport else {
            return Outcome::None;
        };
        let ranges = self.groups.iter().filter_map(|group| {
            let start = group.x - content.x;
            let end = start + group.width;
            (start >= 0. && end <= content.width
                && group.y >= content.y && group.y < content.y + content.height)
                .then_some((start, end))
        });
        let target =
            ribbon_command_group_page(offset, bounds.width, content.width, self.direction, ranges);
        if target == offset {
            return Outcome::None;
        }
        Outcome::Chain(Box::new(
            iced::advanced::widget::operation::scrollable::scroll_to(
                Id::new(RIBBON_COMMANDS_SCROLL),
                scrollable::AbsoluteOffset { x: Some(target), y: None },
            ),
        ))
    }
}

pub(super) struct ScrollRibbonWheel(pub mouse::ScrollDelta);

impl iced::advanced::widget::Operation<Message> for ScrollRibbonWheel {
    fn traverse(
        &mut self,
        operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation<Message>),
    ) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&iced::advanced::widget::Id>,
        bounds: iced::Rectangle,
        content_bounds: iced::Rectangle,
        translation: iced::Vector,
        state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        if id != Some(&iced::advanced::widget::Id::new(RIBBON_COMMANDS_SCROLL)) {
            return;
        }
        let offset = ui_runtime::ribbon_wheel_scroll(
            translation.x,
            bounds.width,
            content_bounds.width,
            self.0,
            content_bounds.height - bounds.height,
        );
        if offset != translation.x {
            state.scroll_to(scrollable::AbsoluteOffset {
                x: Some(offset),
                y: None,
            });
        }
    }
}

pub(super) enum RibbonTabScroll {
    Page(bool),
    Reveal(&'static str),
    Wheel(mouse::ScrollDelta),
}

pub(super) struct ScrollRibbonTabs {
    pub visible: u32,
    pub action: RibbonTabScroll,
}

#[test]
fn revealing_a_ribbon_tab_scrolls_only_as_far_as_needed() {
    let first = ui_runtime::ribbon_tab(0);
    let target = ui_runtime::ribbon_tab(6);
    let start = f32::from(first.width) + ui_runtime::ribbon_strip().spacing;
    let width = f32::from(target.width) + 10.;
    let visible = (1 << 0) | (1 << 6);
    assert_eq!(
        ui_runtime::ribbon_tab_reveal(visible, &target.name, 0., width, 2000.),
        start - 10.
    );
    assert_eq!(
        ui_runtime::ribbon_tab_reveal(visible, &target.name, start - 5., width, 2000.),
        start - 5.
    );
    assert_eq!(
        ui_runtime::ribbon_tab_reveal(visible, &target.name, start + 5., width, 2000.),
        start
    );
    assert_eq!(
        ui_runtime::ribbon_tab_reveal(visible, &target.name, 0., 30., 2000.),
        start
    );
    assert_eq!(ui_runtime::ribbon_tab_reveal(1, &target.name, 0., 30., 2000.), 0.);
    assert_eq!(ui_runtime::ribbon_range_reveal(900., 1700., 0., 960., 2000.), 740.);
    assert_eq!(
        ui_runtime::ribbon_range_reveal(900., 1700., 800., 960., 2000.),
        800.
    );
    assert_eq!(ui_runtime::ribbon_range_reveal(900., 1700., 0., 600., 2000.), 900.);
    assert_eq!(ui_runtime::ribbon_range_reveal(900., 1700., 0., 960., 1600.), 640.);
    assert_eq!(ui_runtime::ribbon_range_reveal(10., 40., 0., 80., 60.), 0.);
}

impl iced::advanced::widget::Operation<Message> for ScrollRibbonTabs {
    fn traverse(
        &mut self,
        operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation<Message>),
    ) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&iced::advanced::widget::Id>,
        bounds: iced::Rectangle,
        content_bounds: iced::Rectangle,
        translation: iced::Vector,
        state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        if id != Some(&iced::advanced::widget::Id::new(RIBBON_TABS_SCROLL)) {
            return;
        }
        let offset = match self.action {
            RibbonTabScroll::Page(forward) => {
                ui_runtime::ribbon_tab_page(self.visible, translation.x, bounds.width, content_bounds.width, forward)
            }
            RibbonTabScroll::Reveal(name) => {
                ui_runtime::ribbon_tab_reveal(self.visible, name, translation.x, bounds.width, content_bounds.width)
            }
            RibbonTabScroll::Wheel(delta) => ui_runtime::ribbon_wheel_scroll(
                translation.x, bounds.width, content_bounds.width, delta, 0.,
            ),
        };
        if offset != translation.x {
            state.scroll_to(scrollable::AbsoluteOffset {
                x: Some(offset),
                y: None,
            });
        }
    }
}

// Keep each label readable while preserving its place in the scrollable strip.
struct WholeRibbonTab<'a>(Element<'a, Message>);

impl WholeRibbonTab<'_> {
    fn visible(bounds: Rectangle, viewport: Rectangle) -> bool {
        let tolerance = 0.25;
        bounds.x + tolerance >= viewport.x
            && bounds.x + bounds.width <= viewport.x + viewport.width + tolerance
    }
}

impl Widget<Message, Theme, Renderer> for WholeRibbonTab<'_> {
    fn size(&self) -> iced::Size<Length> {
        self.0.as_widget().size()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.0)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.0));
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &widget_layout::Limits,
    ) -> widget_layout::Node {
        self.0
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if Self::visible(layout.bounds(), *viewport) {
            self.0.as_widget().draw(
                &tree.children[0], renderer, theme, style, layout, cursor, viewport,
            );
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let cursor = if Self::visible(layout.bounds(), *viewport) {
            cursor
        } else {
            mouse::Cursor::Unavailable
        };
        self.0.as_widget_mut().update(
            &mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if !Self::visible(layout.bounds(), *viewport) {
            return mouse::Interaction::None;
        }
        self.0.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut Tree,
        layout: Layout<'a>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: iced::Vector,
    ) -> Option<iced::advanced::overlay::Element<'a, Message, Theme, Renderer>> {
        if !Self::visible(layout.bounds() + translation, *viewport) {
            return None;
        }
        self.0.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

fn ribbon_scroll_button(
    icon: IconKind,
    label: &'static str,
    message: Message,
) -> Element<'static, Message> {
    hint(
        button(icon_graphic(icon, 22.))
            .width(34)
            .height(40)
            .padding([8, 6])
            .style(|_, status| toolbar_button(status))
            .on_press(message),
        label,
    )
}
fn command<'a>(icon: IconKind, label: &'a str, message: Message) -> Element<'a, Message> {
    command_selected(icon, label, message, false)
}
fn command_selected<'a>(
    icon: IconKind,
    label: &'a str,
    message: Message,
    selected: bool,
) -> Element<'a, Message> {
    command_toggle(icon, label, Some(message), selected)
}
fn command_toggle<'a>(
    icon: IconKind,
    label: &'a str,
    message: Option<Message>,
    selected: bool,
) -> Element<'a, Message> {
    hint(command_toggle_button(icon, label, message, selected), label)
}
fn command_toggle_button<'a>(
    icon: IconKind,
    label: &'a str,
    message: Option<Message>,
    selected: bool,
) -> widget::Button<'a, Message> {
    let size = f32::from(crate::ui_abi::RIBBON_COMMAND_TEXT_SIZE);
    button(icon_caption(
        icon,
        label,
        f32::from(crate::ui_abi::RIBBON_COMMAND_ICON_SIZE),
        size,
    ))
    .width((label.chars().count() as f32 * size + 12.).max(48.))
    .height(u32::from(crate::ui_abi::RIBBON_COMMAND_HEIGHT))
    .padding([2, 3])
    .on_press_maybe(message)
    .style(move |_, status| command_style(status, selected))
}
fn compact<'a>(icon: IconKind, label: &'a str, message: Message) -> Element<'a, Message> {
    compact_selected(icon, label, message, false)
}
fn compact_selected<'a>(
    icon: IconKind,
    label: &'a str,
    message: Message,
    selected: bool,
) -> Element<'a, Message> {
    compact_toggle(icon, label, Some(message), selected)
}
fn compact_toggle<'a>(
    icon: IconKind,
    label: &'a str,
    message: Option<Message>,
    selected: bool,
) -> Element<'a, Message> {
    command_toggle(icon, label, message, selected)
}

pub(super) fn toolbar_button(status: button::Status) -> button::Style {
    let (background, text_color) = match status {
        button::Status::Active => (None, Color::from_rgb8(42, 49, 59)),
        button::Status::Hovered => (Some(Color::from_rgb8(230, 235, 242)), Color::BLACK),
        button::Status::Pressed => (Some(Color::from_rgb8(215, 225, 237)), Color::BLACK),
        button::Status::Disabled => (None, Color::from_rgb8(112, 120, 130)),
    };
    button::Style {
        background: background.map(Into::into),
        text_color,
        border: iced::Border {
            radius: 2.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn selection_command_style(status: button::Status, selected: bool, mixed: bool) -> button::Style {
    let mut style = command_style(status, selected);
    if mixed {
        style.border.color = Color::from_rgb8(140, 148, 158);
        style.border.width = 1.;
    }
    style
}

fn command_style(status: button::Status, selected: bool) -> button::Style {
    let mut style = toolbar_button(status);
    if selected && status != button::Status::Disabled {
        if status == button::Status::Active {
            style.background = Some(Color::from_rgb8(220, 231, 244).into());
        }
        style.border.color = Color::from_rgb8(80, 130, 180);
        style.border.width = 1.;
    }
    style
}

fn gradient_series_field<'a>(
    index: usize,
    value: &'a str,
    edit: impl Fn(String) -> Message + 'a,
    apply: Option<Message>,
) -> Element<'a, Message> {
    let spec = ui_runtime::chart_gradient_spec(7 + index);
    hint(
        text_input(&spec.label, value)
            .on_input_maybe(apply.is_some().then_some(edit))
            .on_submit_maybe(apply)
            .size(spec.text_size)
            .padding(spec.padding)
            .width(spec.width),
        &spec.hint,
    )
}

fn paper_dimension_field(
    item: PrintField,
    value: &str,
    editable: bool,
) -> Element<'static, Message> {
    let message = match item {
        PrintField::PaperWidth => Message::PaperWidthDraft,
        PrintField::PaperHeight => Message::PaperHeightDraft,
        _ => unreachable!("paper dimension field"),
    };
    let spec = ui_runtime::print_field(item);
    row![
        text(&spec.label).size(spec.height),
        described_print_input(spec, "", value)
            .on_input_maybe(editable.then_some(message))
            .on_submit_maybe(editable.then_some(Message::ApplyPaperDimensions)),
    ]
    .spacing(5)
    .align_y(iced::Alignment::Center)
    .into()
}

fn print_paper_picker<'a>(
    label: String,
    automatic: Option<String>,
    editable: bool,
    on_select: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    if !editable {
        return container(text(label).size(RIBBON_FIELD_TEXT_SIZE))
            .padding(RIBBON_FIELD_PADDING)
            .into();
    }
    let stocks = automatic
        .into_iter()
        .chain(
            crate::paper::PAPERS
                .iter()
                .map(|&(name, _, _)| name.to_owned()),
        )
        .collect::<Vec<_>>();
    // The menu uses the control's width. Measure the labels so both can show
    // the entire name, including a selected label absent from the stock list.
    pick_list(stocks, Some(label.clone()), on_select)
        .placeholder(label)
        .text_shaping(text::Shaping::Advanced)
        .text_size(RIBBON_FIELD_TEXT_SIZE)
        .padding(RIBBON_FIELD_PADDING)
        .into()
}

fn hint<'a>(content: impl Into<Element<'a, Message>>, label: &'a str) -> Element<'a, Message> {
    widget::tooltip(
        content,
        container(text(label).size(14))
            .padding([6, 9])
            .style(container::rounded_box),
        widget::tooltip::Position::Bottom,
    )
    .delay(iced::time::Duration::from_millis(450))
    .into()
}

#[cfg(test)]
mod alignment_tests {
    use super::*;

    #[test]
    fn home_alignment_tracks_each_axis_across_explicit_inherited_and_empty_cells() {
        let default = Style::default();
        let mut sheet = Sheet::new("配置");
        sheet.column_styles.insert(
            2,
            Style {
                vertical: "top".into(),
                ..default.clone()
            },
        );
        sheet.row_styles.insert(
            1,
            Style {
                horizontal: "right".into(),
                vertical: "top".into(),
                ..default.clone()
            },
        );
        let row = range_formatting(&sheet, (1, 1, 1, 2), &default).unwrap();
        assert_eq!((row.horizontal, row.vertical), (Some("right"), Some("top")));
        assert_eq!(row.font_family, Some(default.font.as_str()));
        assert_eq!(row.font_size, Some(default.size));
        assert_eq!(row.number_format, Some("General"));
        assert_eq!(row.fill, Some(CellFillChoice::None));

        sheet.ensure_cell(1, 2).style.horizontal = "left".into();
        sheet.ensure_cell(1, 2).style.wrap = false;
        sheet.ensure_cell(1, 2).style.shrink_to_fit = true;
        sheet.ensure_cell(1, 2).style.justify_last_line = true;
        sheet.ensure_cell(1, 2).style.reading_order = CellReadingOrder::RightToLeft;
        sheet.ensure_cell(1, 2).style.text_rotation = 255;
        sheet.ensure_cell(1, 2).style.fill = Some([255, 240, 200]);
        sheet.ensure_cell(1, 2).style.bold = !default.bold;
        sheet.ensure_cell(1, 2).style.underline = "double".into();
        sheet.ensure_cell(1, 2).style.font = "Noto Sans CJK JP".into();
        sheet.ensure_cell(1, 2).style.number_format = "0.00".into();
        let mixed = range_formatting(&sheet, (1, 1, 1, 2), &default).unwrap();
        assert_eq!((mixed.horizontal, mixed.vertical), (None, Some("top")));
        assert_eq!((mixed.wrap, mixed.shrink), (None, None));
        assert_eq!(mixed.shrink_setting, None);
        assert_eq!(mixed.justify_last_line, None);
        assert_eq!(mixed.reading_order, None);
        assert_eq!(mixed.rotation, None);
        assert_eq!(mixed.fill, None);
        assert_eq!(mixed.font, [None, Some(false), None, Some(false)]);
        assert_eq!(mixed.font_family, None);
        assert_eq!(mixed.font_size, Some(default.size));
        assert_eq!(mixed.number_format, None);
        sheet.ensure_cell(1, 1).style.fill = Some([255, 245, 210]);
        let fill = range_formatting(&sheet, (1, 1, 1, 2), &default).unwrap();
        assert_eq!(fill.fill, Some(CellFillChoice::Solid));
        assert_eq!(fill.fill_colors, [Some(default.color), None]);
        sheet.cells.remove("A1");
        sheet.ensure_cell(1, 2).style.size = default.size + 2.;
        let mixed = range_formatting(&sheet, (1, 1, 1, 2), &default).unwrap();
        assert_eq!(mixed.font_size, None);
        let column = range_formatting(&sheet, (2, 1, 2, 2), &default).unwrap();
        assert_eq!(column.horizontal, Some(default.horizontal.as_str()));
        assert_eq!(column.vertical, None);

        let sparse = range_formatting(&sheet, (3, 1, 100_002, 1), &default).unwrap();
        assert_eq!(sparse.vertical, Some(default.vertical.as_str()));
        assert_eq!((sparse.wrap, sparse.shrink), (Some(true), Some(false)));
        assert_eq!(sparse.number_format, Some("General"));
        let large = range_formatting(&sheet, (3, 1, 1_048_576, 1), &default).unwrap();
        assert_eq!((large.wrap, large.shrink), (Some(true), Some(false)));
        let mut accented = default.clone();
        CellAppearance::Accent.apply(&mut accented);
        sheet.column_styles.insert(3, accented);
        assert_eq!(
            range_formatting(&sheet, (3, 3, 1_048_576, 3), &default)
                .unwrap()
                .appearance,
            Some(CellAppearance::Accent)
        );
        assert_eq!(
            range_formatting(&sheet, (1, 3, 1_048_576, 3), &default)
                .unwrap()
                .appearance,
            None
        );
        CellAppearance::Accent.apply(&mut sheet.ensure_cell(1, 3).style);
        assert_eq!(
            range_formatting(&sheet, (1, 3, 1_048_576, 3), &default)
                .unwrap()
                .appearance,
            Some(CellAppearance::Accent)
        );
        sheet.merges.push("B1:C1".into());
        assert_eq!(
            range_formatting(&sheet, (1, 3, 1_048_576, 3), &default)
                .unwrap()
                .appearance,
            None
        );
        CellAppearance::Accent.apply(&mut sheet.ensure_cell(1, 2).style);
        CellAppearance::Bad.apply(&mut sheet.ensure_cell(1, 3).style);
        assert_eq!(
            range_formatting(&sheet, (1, 3, 1_048_576, 3), &default)
                .unwrap()
                .appearance,
            Some(CellAppearance::Accent)
        );
        CellAppearance::Good.apply(&mut sheet.ensure_cell(999_999, 3).style);
        assert_eq!(
            range_formatting(&sheet, (3, 3, 1_048_576, 3), &default)
                .unwrap()
                .appearance,
            None
        );

        CellAppearance::Input.apply(sheet.row_styles.get_mut(&1).unwrap());
        CellAppearance::Input.apply(&mut sheet.ensure_cell(1, 2).style);
        assert_eq!(
            range_formatting(&sheet, (1, 1, 1, 2), &default)
                .unwrap()
                .appearance,
            Some(CellAppearance::Input)
        );
        CellAppearance::Good.apply(&mut sheet.ensure_cell(1, 2).style);
        assert_eq!(
            range_formatting(&sheet, (1, 1, 1, 2), &default)
                .unwrap()
                .appearance,
            None
        );
    }
}
