//! Word page furniture. Original XML remains authoritative for saving.
use super::{
    Element, Package, Result, docx,
    docx_styles::{Styles, on},
};
use crate::model::{ParagraphFormat, Style};
pub(crate) const DEFAULT_TAB_INTERVAL: f32 = 36.;
pub(super) fn tab_interval_twips(settings: &Element) -> Option<u16> {
    let twips = docx::measure_twips(child(settings, "defaultTabStop")?.attr("w:val")?)?;
    u16::try_from(twips).ok().filter(|value| *value > 0)
}
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";

fn child<'a>(e: &'a Element, name: &str) -> Option<&'a Element> {
    e.elements()
        .find(|c| c.namespace_uri() == Some(W) && c.local() == name)
}
fn run_script(run: &Element) -> i8 {
    match child(run, "rPr")
        .and_then(|r| child(r, "vertAlign"))
        .and_then(|v| v.attr("w:val"))
    {
        Some("superscript") => 1,
        Some("subscript") => -1,
        _ => 0,
    }
}

#[derive(Clone)]
pub(crate) struct Span {
    pub value: Value,
    pub style: Style,
    pub script: i8,
    pub baseline_shift: f32,
    pub horizontal_in_vertical: Option<usize>,
    pub decorations: Option<super::word_runs::RunDecorations>,
}
#[derive(Clone)]
pub(crate) enum Value {
    Text(String),
    Ruby(Vec<Span>, Box<crate::formats::word_runs::Ruby>),
    Image(crate::header_footer::InlineImage),
    Floating(FloatingImage),
    Field {
        instruction: String,
        cached: Vec<Span>,
        locked: bool,
    },
}
#[derive(Clone)]
pub(crate) struct FloatingImage {
    pub image: crate::header_footer::InlineImage,
    pub horizontal: AxisAnchor,
    pub horizontal_column: bool,
    pub vertical: AxisAnchor,
    pub behind: bool,
    pub layer: u32,
    pub layout_in_cell: bool,
    pub wrap_distances: Option<[f32; 2]>,
}

#[derive(Clone, Copy)]
pub(crate) struct AxisAnchor {
    pub frame: AnchorFrame,
    pub position: AnchorPosition,
}

#[derive(Clone, Copy)]
pub(crate) enum AnchorFrame {
    Page,
    Margin,
    Paragraph,
    Character,
    Line,
    StartMargin,
    EndMargin,
    InsideMargin,
    OutsideMargin,
}

#[derive(Clone, Copy)]
pub(crate) enum AnchorPosition {
    Offset(f32),
    Start,
    Center,
    End,
    Inside,
    Outside,
}
pub(crate) struct Paragraph {
    pub spans: Vec<Span>,
    pub format: ParagraphFormat,
    pub style: Style,
}
#[derive(Default)]
pub(crate) struct Part {
    pub paragraphs: Vec<Paragraph>,
    pub tables: Vec<super::docx_tables::Table>,
}

#[derive(Default)]
pub(crate) struct Headers {
    pub gutter: f32,
    pub gutter_at_top: bool,
    pub rtl_gutter: bool,
    pub mirror_margins: bool,
    pub fixed_vertical_margins: [bool; 2],
    pub header: [Option<std::sync::Arc<Part>>; 3],
    pub footer: [Option<std::sync::Arc<Part>>; 3],
    pub first: bool,
    pub even: bool,
    pub start: Option<u32>,
    pub number_format: String,
    pub tab_interval: f32,
    pub no_column_balance: bool,
    pub grid_line_pitch: Option<f32>,
    pub character_grid: Option<CharacterGrid>,
    pub grid_in_table_cells: bool,
    pub keep_soft_break_ragged: bool,
    pub fixed_auto_spacing: bool,
    pub allow_same_style_spacing_in_tables: bool,
    pub split_page_break_and_mark: bool,
    pub suppress_spacing_after_page_break: bool,
    pub suppress_top_line_spacing: bool,
    pub suppress_top_minimum_spacing: bool,
    pub suppress_bottom_line_spacing: bool,
    pub print_hidden_text: bool,
    pub warnings: Vec<String>,
    pub page_borders: Option<PageBorders>,
    pub line_numbers: Option<LineNumbers>,
    pub page_alignment: PageAlignment,
}
#[derive(Clone, Copy)]
pub(crate) enum CharacterGrid {
    Snap(f32),
    AddSpacing(f32),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharacterGridMode {
    Snap,
    AddSpacing,
}
impl std::fmt::Display for CharacterGridMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Snap => "マスに揃える",
            Self::AddSpacing => "字間を加算",
        })
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PageAlignment {
    #[default]
    Top,
    Center,
    Bottom,
    Justify,
}
impl PageAlignment {
    pub(super) fn read(section: &Element) -> Self {
        match child(section, "vAlign").and_then(|align| align.attr("w:val")) {
            Some("center") => Self::Center,
            Some("bottom") => Self::Bottom,
            Some("both") => Self::Justify,
            _ => Self::Top,
        }
    }
}
impl std::fmt::Display for PageAlignment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Top => "上寄せ",
            Self::Center => "上下中央",
            Self::Bottom => "下寄せ",
            Self::Justify => "均等配置",
        })
    }
}
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum LineRestart {
    Page,
    Section,
    Continuous,
}

#[derive(Clone, Copy)]
pub(crate) struct LineNumbers {
    pub first: u64,
    pub interval: u64,
    pub distance: f32,
    pub restart: LineRestart,
}

impl LineNumbers {
    fn read(element: &Element) -> Self {
        let number = |name| {
            element
                .attr(name)
                .and_then(|value| value.parse::<u16>().ok())
        };
        Self {
            first: u64::from(number("w:start").unwrap_or(0)) + 1,
            interval: u64::from(number("w:countBy").filter(|count| *count > 0).unwrap_or(1)),
            distance: number("w:distance").map_or(6., |distance| f32::from(distance) / 20.),
            restart: match element.attr("w:restart") {
                Some("newSection") => LineRestart::Section,
                Some("continuous") => LineRestart::Continuous,
                _ => LineRestart::Page,
            },
        }
    }
}
pub(crate) struct PageBorders {
    pub edges: [Option<PageBorder>; 4],
    pub from_page: bool,
    pub front: bool,
    pub display: BorderDisplay,
}

pub(crate) struct PageBorder {
    pub line: super::docx_tables::Border,
    pub space: f32,
    pub shadow: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderDisplay {
    Off,
    All,
    First,
    Later,
}

impl BorderDisplay {
    pub(super) fn read(element: &Element) -> Self {
        match element.attr("w:display") {
            Some("firstPage") => Self::First,
            Some("notFirstPage") => Self::Later,
            _ => Self::All,
        }
    }

    pub(super) fn xml(self) -> Option<&'static str> {
        match self {
            Self::Off => None,
            Self::All => Some("allPages"),
            Self::First => Some("firstPage"),
            Self::Later => Some("notFirstPage"),
        }
    }
}

impl std::fmt::Display for BorderDisplay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Off => "枠線なし",
            Self::All => "全ページに枠線",
            Self::First => "先頭ページに枠線",
            Self::Later => "2ページ目以降に枠線",
        })
    }
}

impl PageBorders {
    fn read(package: &Package, element: &Element, warnings: &mut Vec<String>) -> Result<Self> {
        let theme = element
            .elements()
            .any(|edge| edge.attr("w:themeColor").is_some())
            .then(|| super::docx_theme::Theme::read(package))
            .transpose()?;
        let edges = ["top", "right", "bottom", "left"].map(|name| {
            let element = child(element, name)?;
            let mut border = super::docx_tables::read_border(element);
            if border.width <= 0. {
                return None;
            }
            if super::docx::PageBorderLine::read(element).is_none() {
                warnings.push(format!(
                    "ページ罫線の種類「{}」は描画未対応です。",
                    border.style
                ));
                return None;
            }
            border.width = border.width.max(0.125);
            if let Some(color) = theme.as_ref().and_then(|theme| theme.color(element)) {
                border.color = color;
            }
            let space = element
                .attr("w:space")
                .and_then(|space| space.parse::<u32>().ok())
                .unwrap_or(0) as f32;
            Some(PageBorder {
                line: border,
                space,
                shadow: matches!(element.attr("w:shadow"), Some("1" | "true" | "on")),
            })
        });
        Ok(Self {
            edges,
            from_page: element.attr("w:offsetFrom") == Some("page"),
            front: element.attr("w:zOrder") != Some("back"),
            display: BorderDisplay::read(element),
        })
    }
}
impl Headers {
    pub(super) fn section_fixed_vertical_margins(section: &Element) -> [bool; 2] {
        ["w:top", "w:bottom"].map(|attribute| {
            child(section, "pgMar")
                .and_then(|margins| margins.attr(attribute))
                .and_then(super::docx::page_measure_points)
                .is_some_and(|value| value < 0.)
        })
    }
    pub(super) fn section_character_grid(section: &Element) -> Option<(CharacterGridMode, i32)> {
        let grid = child(section, "docGrid")?;
        let mode = match grid.attr("w:type")? {
            "snapToChars" => CharacterGridMode::Snap,
            "linesAndChars" => CharacterGridMode::AddSpacing,
            _ => return None,
        };
        let delta = grid
            .attr("w:charSpace")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        Some((mode, delta))
    }

    pub(super) fn normal_grid_font_size(package: &Package, context: &Element) -> Result<f32> {
        let styles = super::docx_styles::Styles::read(package)?;
        let paragraph = context.new_child("p");
        Ok(super::docx::style(&styles.resolve_run(&paragraph, None)?, "字").size)
    }
    pub(super) fn section_line_grid_twips(section: &Element) -> u32 {
        child(section, "docGrid")
            .filter(|grid| {
                matches!(
                    grid.attr("w:type"),
                    Some("lines" | "linesAndChars" | "snapToChars")
                )
            })
            .and_then(|grid| grid.attr("w:linePitch"))
            .and_then(|pitch| pitch.parse::<i32>().ok())
            .and_then(|pitch| u32::try_from(pitch).ok())
            .unwrap_or(0)
    }
    pub(super) fn unbalanced_columns(settings: &Element) -> bool {
        child(settings, "compat")
            .and_then(|compat| child(compat, "noColumnBalance"))
            .is_some_and(on)
    }

    pub(super) fn section_gutter(section: &Element) -> f32 {
        child(section, "pgMar")
            .and_then(|margins| margins.attr("w:gutter"))
            .and_then(super::docx::page_measure_points)
            .filter(|value| *value >= 0.)
            .unwrap_or_default()
    }

    pub(super) fn section_gutter_twips(section: &Element) -> u32 {
        child(section, "pgMar")
            .and_then(|margins| margins.attr("w:gutter"))
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or_else(|| (Self::section_gutter(section) * 20.).round() as u32)
    }

    pub(super) fn section_rtl_gutter(section: &Element) -> bool {
        child(section, "rtlGutter").is_some_and(on)
    }

    pub(super) fn gutter_at_top(settings: &Element) -> bool {
        !child(settings, "mirrorMargins").is_some_and(on)
            && child(settings, "gutterAtTop").is_some_and(on)
    }
    pub fn active(&self) -> bool {
        self.header.iter().chain(&self.footer).any(Option::is_some)
    }
    pub fn variant(&self, section_page: usize, page_number: u64) -> usize {
        if section_page == 0 && self.first {
            1
        } else if page_number.is_multiple_of(2) && self.even {
            2
        } else {
            0
        }
    }
    pub fn read(package: &Package, document: &Element) -> Result<Self> {
        Self::read_section(
            package,
            child(document, "body").and_then(|b| child(b, "sectPr")),
            None,
        )
    }
    pub fn read_section(
        package: &Package,
        section: Option<&Element>,
        previous: Option<&Self>,
    ) -> Result<Self> {
        let mut result = Self {
            tab_interval: DEFAULT_TAB_INTERVAL,
            ..Default::default()
        };
        if let Some(path) =
            super::docx_theme::related_part(package, "settings", "word/settings.xml")?
        {
            let settings = package.get(&path)?;
            result.mirror_margins = child(&settings, "mirrorMargins").is_some_and(on);
            result.gutter_at_top = Self::gutter_at_top(&settings);
            result.even = child(&settings, "evenAndOddHeaders").is_some_and(on);
            result.print_hidden_text = child(&settings, "printHiddenText").is_some_and(on);
            result.keep_soft_break_ragged = child(&settings, "compat")
                .and_then(|compat| child(compat, "doNotExpandShiftReturn"))
                .is_some_and(on);
            result.fixed_auto_spacing = child(&settings, "compat")
                .and_then(|compat| child(compat, "doNotUseHTMLParagraphAutoSpacing"))
                .is_some_and(on);
            result.allow_same_style_spacing_in_tables = child(&settings, "compat")
                .and_then(|compat| child(compat, "allowSpaceOfSameStyleInTable"))
                .is_some_and(on);
            result.split_page_break_and_mark = child(&settings, "compat")
                .and_then(|compat| child(compat, "splitPgBreakAndParaMark"))
                .is_some_and(on);
            result.suppress_spacing_after_page_break = child(&settings, "compat")
                .and_then(|compat| child(compat, "suppressSpBfAfterPgBrk"))
                .is_some_and(on);
            result.suppress_top_line_spacing = child(&settings, "compat")
                .and_then(|compat| child(compat, "suppressTopSpacing"))
                .is_some_and(on);
            result.suppress_top_minimum_spacing = child(&settings, "compat")
                .and_then(|compat| child(compat, "suppressSpacingAtTopOfPage"))
                .is_some_and(on);
            result.suppress_bottom_line_spacing = child(&settings, "compat")
                .and_then(|compat| child(compat, "suppressBottomSpacing"))
                .is_some_and(on);
            result.no_column_balance = Self::unbalanced_columns(&settings);
            result.grid_in_table_cells = child(&settings, "compat")
                .and_then(|compat| child(compat, "adjustLineHeightInTable"))
                .is_some_and(on);
            if let Some(interval) = tab_interval_twips(&settings) {
                result.tab_interval = f32::from(interval) / 20.;
            }
        }
        let Some(section) = section else {
            return Ok(result);
        };
        result.fixed_vertical_margins = Self::section_fixed_vertical_margins(section);
        result.gutter = Self::section_gutter(section);
        let pitch = Self::section_line_grid_twips(section);
        result.grid_line_pitch = (pitch > 0).then_some(pitch as f32 / 20.);
        if let Some((CharacterGridMode::Snap, delta)) = Self::section_character_grid(section) {
            let normal = Self::normal_grid_font_size(package, section)?;
            let pitch = normal + delta as f32 / 4096.;
            result.character_grid = (0.1..=1584.)
                .contains(&pitch)
                .then_some(CharacterGrid::Snap(pitch));
        } else if let Some((CharacterGridMode::AddSpacing, delta)) =
            Self::section_character_grid(section)
            && delta != 0
        {
            result.character_grid = Some(CharacterGrid::AddSpacing(delta as f32 / 4096.));
        }
        result.rtl_gutter = Self::section_rtl_gutter(section);
        result.page_borders = child(section, "pgBorders")
            .map(|borders| PageBorders::read(package, borders, &mut result.warnings))
            .transpose()?;
        result.line_numbers = child(section, "lnNumType").map(LineNumbers::read);
        result.page_alignment = PageAlignment::read(section);
        result.number_format = child(section, "pgNumType")
            .and_then(|n| n.attr("w:fmt"))
            .unwrap_or("decimal")
            .into();
        result.first = child(section, "titlePg").is_some_and(on);
        result.start = child(section, "pgNumType")
            .and_then(|n| n.attr("w:start"))
            .and_then(|s| s.parse().ok());
        if let Some(previous) = previous {
            result.header = previous.header.clone();
            result.footer = previous.footer.clone();
        }
        let references = section
            .elements()
            .filter(|e| {
                e.namespace_uri() == Some(W)
                    && matches!(e.local(), "headerReference" | "footerReference")
            })
            .collect::<Vec<_>>();
        if references.is_empty() {
            return Ok(result);
        }
        let relationships = package.get("word/_rels/document.xml.rels")?;
        let styles = Styles::read(package)?;
        let drawing_colors = styles.theme.drawing_colors();
        let mut seen = [[false; 3]; 2];
        for reference in references {
            let kind = if reference.local() == "headerReference" {
                "header"
            } else {
                "footer"
            };
            let index = match reference.attr("w:type").unwrap_or("default") {
                "default" => 0,
                "first" => 1,
                "even" => 2,
                _ => return Err("Word ヘッダー/フッターの種類が不正です".into()),
            };
            let id = reference
                .attr("r:id")
                .ok_or("Word ヘッダー/フッターの参照IDがありません")?;
            let matches = relationships
                .elements()
                .filter(|r| {
                    r.namespace_uri() == Some(REL)
                        && r.local() == "Relationship"
                        && r.attr("Id") == Some(id)
                })
                .collect::<Vec<_>>();
            let [relationship] = matches.as_slice() else {
                return Err("Word ヘッダー/フッターの参照先が未定義または重複しています".into());
            };
            if relationship.attr("Type") != Some(format!("{R}/{kind}").as_str())
                || relationship.attr("TargetMode") == Some("External")
            {
                return Err(
                    "Word ヘッダー/フッターの参照形式が不正です。外部参照は読み込みません".into(),
                );
            }
            let path = super::resolve_part(
                "word/document.xml",
                relationship
                    .attr("Target")
                    .ok_or("Word ヘッダー/フッターの参照先がありません")?,
            )?;
            let root = package.get(&path)?;
            if root.namespace_uri() != Some(W)
                || root.local() != if kind == "header" { "hdr" } else { "ftr" }
            {
                return Err("Word ヘッダー/フッターのルート要素が不正です".into());
            }
            let mut content = Part::default();
            let images = ImageSource {
                package,
                part: &path,
                colors: &drawing_colors,
            };
            collect(
                &root,
                &styles,
                &images,
                result.print_hidden_text,
                &mut content,
                &mut result.warnings,
            )?;
            let target = if kind == "header" {
                &mut result.header[index]
            } else {
                &mut result.footer[index]
            };
            if std::mem::replace(&mut seen[usize::from(kind == "footer")][index], true) {
                return Err("Word ヘッダー/フッターの種類が重複しています".into());
            }
            *target = Some(std::sync::Arc::new(content));
        }
        result.warnings.sort();
        result.warnings.dedup();
        Ok(result)
    }
}
fn collect(
    root: &Element,
    styles: &Styles,
    images: &ImageSource<'_>,
    print_hidden_text: bool,
    output: &mut Part,
    warnings: &mut Vec<String>,
) -> Result<()> {
    for e in root.elements().filter(|e| e.namespace_uri() == Some(W)) {
        match e.local() {
            "p" => output.paragraphs.push(read_paragraph(
                e,
                styles,
                &[],
                images,
                print_hidden_text,
                warnings,
            )?),
            "sdt" | "sdtContent" | "customXml" => {
                collect(e, styles, images, print_hidden_text, output, warnings)?
            }
            "tbl" => match read_table(e, styles, images, print_hidden_text, warnings) {
                Ok((mut table, paragraphs)) => {
                    let offset = output.paragraphs.len();
                    table.paragraphs =
                        table.paragraphs.start + offset..table.paragraphs.end + offset;
                    for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                        cell.paragraphs =
                            cell.paragraphs.start + offset..cell.paragraphs.end + offset;
                    }
                    output.paragraphs.extend(paragraphs);
                    output.tables.push(table);
                }
                Err(error) => warnings.push(format!("Word ヘッダー/フッターの表: {error}")),
            },
            _ => {}
        }
    }
    Ok(())
}

fn read_table(
    table: &Element,
    styles: &Styles,
    images: &ImageSource<'_>,
    print_hidden_text: bool,
    warnings: &mut Vec<String>,
) -> Result<(super::docx_tables::Table, Vec<Paragraph>)> {
    let mut plan = super::docx_tables::read_styled(table, styles)?;
    let elements = styles.body_styles(table)?;
    if plan.tables.len() != 1 || plan.paragraphs != elements.len() {
        return Err("表内の段落位置が不正です".into());
    }
    let paragraphs = elements
        .into_iter()
        .map(|(p, table_styles)| {
            read_paragraph(
                p,
                styles,
                &table_styles,
                images,
                print_hidden_text,
                warnings,
            )
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((plan.tables.remove(0), paragraphs))
}

fn read_paragraph(
    e: &Element,
    styles: &Styles,
    table: &[&Element],
    images: &ImageSource<'_>,
    print_hidden_text: bool,
    warnings: &mut Vec<String>,
) -> Result<Paragraph> {
    let effective = styles.resolve_table_run(e, super::docx_styles::first_run(e), table)?;
    let mut parser = Parser {
        paragraph: e,
        styles,
        table,
        images,
        output: vec![],
        fields: vec![],
        next_horizontal_group: 0,
        print_hidden_text,
        warnings,
    };
    parser.walk(e, None, None)?;
    if !parser.fields.is_empty() {
        return Err("Word ヘッダー/フッターのフィールドが閉じていません".into());
    }
    let text = parser
        .output
        .iter()
        .filter_map(|s| {
            if let Value::Text(t) = &s.value {
                Some(t.as_str())
            } else {
                None
            }
        })
        .collect::<String>();
    Ok(Paragraph {
        spans: parser.output,
        format: docx::effective_paragraph_format(&effective, &styles.theme),
        style: docx::style(&effective, &text),
    })
}

struct ImageSource<'a> {
    package: &'a Package,
    part: &'a str,
    colors: &'a std::collections::BTreeMap<String, [u8; 3]>,
}

pub(crate) type BodyInlinePictures = Vec<(usize, Option<crate::header_footer::InlineImage>)>;

#[derive(Default)]
pub(crate) struct BodyPictures {
    pub inline: BodyInlinePictures,
    pub floating: Vec<(usize, FloatingImage)>,
    pub note_positions: Vec<[usize; 2]>,
}

pub(super) fn note_inline_pictures(
    package: &Package,
    part: &str,
    colors: &std::collections::BTreeMap<String, [u8; 3]>,
    paragraph: &Element,
) -> BodyPictures {
    let images = ImageSource {
        package,
        part,
        colors,
    };
    let mut pictures = BodyPictures::default();
    collect_body_pictures(paragraph, &images, &mut String::new(), &mut pictures);
    pictures.inline.retain(|(_, image)| image.is_some());
    pictures.floating.clear();
    pictures
}

pub(crate) fn body_pictures(
    package: &Package,
    root: &Element,
    paragraphs: &[crate::model::Paragraph],
) -> Vec<BodyPictures> {
    let Some(body) = root.child_ns("body", W) else {
        return Vec::new();
    };
    let mut source = Vec::new();
    docx::body_paragraphs(body, &mut source);
    if source.len() != paragraphs.len() {
        return Vec::new();
    }
    let colors = super::docx_theme::Theme::read(package)
        .map(|theme| theme.drawing_colors())
        .unwrap_or_default();
    let images = ImageSource {
        package,
        part: "word/document.xml",
        colors: &colors,
    };
    source
        .into_iter()
        .zip(paragraphs)
        .map(|(paragraph, model)| {
            let mut pictures = BodyPictures::default();
            let mut text = String::new();
            collect_body_pictures(paragraph, &images, &mut text, &mut pictures);
            if text == model.text {
                pictures
            } else {
                BodyPictures::default()
            }
        })
        .collect()
}

fn collect_body_pictures(
    element: &Element,
    images: &ImageSource<'_>,
    text: &mut String,
    pictures: &mut BodyPictures,
) {
    if element.namespace_uri() == Some(W) {
        match element.local() {
            "ruby" => {
                if let Some(base) = child(element, "rubyBase") {
                    collect_body_pictures(base, images, text, pictures);
                }
                return;
            }
            "t" => {
                text.push_str(&element.text());
                return;
            }
            "footnoteReference" | "endnoteReference" => {
                pictures
                    .note_positions
                    .push([pictures.inline.len(), pictures.floating.len()]);
                return;
            }
            "drawing" => {
                match images.read(element) {
                    Ok(Value::Image(image)) => pictures.inline.push((text.len(), Some(image))),
                    Ok(Value::Floating(image))
                        if image.wrap_distances.is_none()
                            || (matches!(image.vertical.frame, AnchorFrame::Paragraph)
                                && matches!(image.vertical.position, AnchorPosition::Offset(offset)
                                    if offset - (image.image.bounds()[1] - image.image.height) / 2.
                                        >= image.wrap_distances.unwrap_or_default()[0])) =>
                    {
                        pictures.floating.push((
                            text.len() + '\u{fffc}'.len_utf8() * pictures.inline.len(),
                            image.clone(),
                        ));
                        if matches!(image.horizontal.frame, AnchorFrame::Character) {
                            pictures.inline.push((text.len(), None));
                        }
                    }
                    _ => {}
                }
                return;
            }
            _ => text.extend(docx::text_control(element)),
        }
    }
    for child in element.elements() {
        if !(child.namespace_uri() == Some(W) && matches!(child.local(), "p" | "pPr" | "rPr")) {
            collect_body_pictures(child, images, text, pictures);
        }
    }
}

fn picture_rotation(value: Option<&str>) -> f32 {
    super::drawing_rotation_degrees(
        value
            .and_then(|value| value.trim().parse::<i32>().ok())
            .map_or(0, i64::from),
    )
}

impl ImageSource<'_> {
    fn read(&self, drawing: &Element) -> Result<Value> {
        if let Some(inline) = drawing.child_ns("inline", WP) {
            let mut image = self.read_picture(inline)?;
            if let Some(effect) = inline.child_ns("effectExtent", WP) {
                for (padding, side) in image.effect_padding.iter_mut().zip(["l", "t", "r", "b"]) {
                    *padding = emu_offset(effect.attr(side).unwrap_or("0"))?.max(0.);
                }
            }
            return Ok(Value::Image(image));
        }
        let anchor = drawing
            .child_ns("anchor", WP)
            .ok_or("画像の配置がありません")?;
        let [horizontal, vertical] = if matches!(anchor.attr("simplePos"), Some("1" | "true")) {
            let simple = anchor
                .child_ns("simplePos", WP)
                .ok_or("浮動画像の配置座標がありません")?;
            let point = |key| -> Result<_> {
                let offset = emu_offset(simple.attr(key).unwrap_or_default())?;
                Ok(AxisAnchor {
                    frame: AnchorFrame::Page,
                    position: AnchorPosition::Offset(offset),
                })
            };
            [point("x")?, point("y")?]
        } else {
            [axis_anchor(anchor, true)?, axis_anchor(anchor, false)?]
        };
        let wrap_distances = if anchor.child_ns("wrapNone", WP).is_some() {
            None
        } else if let Some(wrap) = anchor.child_ns("wrapTopAndBottom", WP)
            && (matches!(vertical.frame, AnchorFrame::Paragraph)
                && matches!(vertical.position, AnchorPosition::Offset(_))
                || !matches!(vertical.frame, AnchorFrame::Paragraph | AnchorFrame::Line))
        {
            let effect = wrap
                .child_ns("effectExtent", WP)
                .or_else(|| anchor.child_ns("effectExtent", WP));
            let distance = |name, edge| -> Result<f32> {
                let padding = wrap.attr(name).or_else(|| anchor.attr(name)).unwrap_or("0");
                let extension = effect.and_then(|effect| effect.attr(edge)).unwrap_or("0");
                Ok(emu_offset(padding)?.max(0.) + emu_offset(extension)?.max(0.))
            };
            Some([distance("distT", "t")?, distance("distB", "b")?])
        } else {
            return Err(
                "この浮動画像の文字の折り返し方式または縦方向の配置基準は未対応です".into(),
            );
        };
        Ok(Value::Floating(FloatingImage {
            image: self.read_picture(anchor)?,
            horizontal,
            horizontal_column: !matches!(anchor.attr("simplePos"), Some("1" | "true"))
                && anchor
                    .child_ns("positionH", WP)
                    .and_then(|position| position.attr("relativeFrom"))
                    == Some("column"),
            vertical,
            behind: matches!(anchor.attr("behindDoc"), Some("1" | "true")),
            layout_in_cell: matches!(anchor.attr("layoutInCell"), Some("1" | "true" | "on")),
            wrap_distances,
            layer: anchor
                .attr("relativeHeight")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
        }))
    }

    fn read_picture(&self, placement: &Element) -> Result<crate::header_footer::InlineImage> {
        let extent = placement
            .child_ns("extent", WP)
            .ok_or("画像の寸法がありません")?;
        let size = |key| {
            extent
                .attr(key)
                .and_then(|v| v.parse::<u64>().ok())
                .map(|emu| emu as f32 / 12700.)
                .filter(|n| (0.01..=14400.).contains(n))
                .ok_or("画像の寸法が範囲外です")
        };
        let picture = placement
            .child_ns("graphic", A)
            .and_then(|graphic| graphic.child_ns("graphicData", A))
            .and_then(|data| data.child_ns("pic", PIC))
            .ok_or("描画は画像ではありません")?;
        let fill = picture
            .child_ns("blipFill", PIC)
            .ok_or("画像データがありません")?;
        let blip = fill.child_ns("blip", A).ok_or("画像データがありません")?;
        let id = blip.attr("r:embed").ok_or("埋め込み画像ではありません")?;
        let (dir, name) = self
            .part
            .rsplit_once('/')
            .ok_or("画像の親パーツが不正です")?;
        let relationships = self.package.get(&format!("{dir}/_rels/{name}.rels"))?;
        let mut targets = relationships.elements().filter(|e| {
            e.namespace_uri() == Some(REL)
                && e.local() == "Relationship"
                && e.attr("Id") == Some(id)
        });
        let target = targets.next().ok_or("画像の参照先がありません")?;
        if targets.next().is_some()
            || target.attr("Type") != Some(&format!("{R}/image"))
            || target.attr("TargetMode") == Some("External")
        {
            return Err("画像の参照形式が不正です".into());
        }
        let path = super::resolve_part(
            self.part,
            target.attr("Target").ok_or("画像の参照先がありません")?,
        )?;
        let data = self
            .package
            .parts
            .get(&path)
            .ok_or("画像パーツがありません")?;
        let crop = super::pictures::picture_crop(fill.child_ns("srcRect", A));
        let xfrm = picture
            .child_ns("spPr", PIC)
            .and_then(|e| e.child_ns("xfrm", A));
        let flip = |key| super::pictures::picture_flip(xfrm, key);
        let rotation = picture_rotation(xfrm.and_then(|e| e.attr("rot")));
        let effects = super::pictures::blip_color_effects_with_theme(blip, self.colors);
        let image = crate::pictures::decode_with_effects(
            data,
            crop,
            [flip("flipH"), flip("flipV")],
            |image| effects.apply(image),
        )?;
        Ok(crate::header_footer::InlineImage {
            width: size("cx")?,
            height: size("cy")?,
            rotation,
            effect_padding: [0.; 4],
            image,
        })
    }
}

fn emu_offset(value: &str) -> Result<f32> {
    value
        .trim()
        .parse::<i64>()
        .ok()
        .map(|n| n as f32 / 12700.)
        .filter(|n| n.abs() <= 14400.)
        .ok_or_else(|| "浮動画像の配置座標が範囲外です".into())
}

fn axis_anchor(anchor: &Element, horizontal: bool) -> Result<AxisAnchor> {
    let axis = anchor
        .child_ns(if horizontal { "positionH" } else { "positionV" }, WP)
        .ok_or("浮動画像の配置基準がありません")?;
    let frame = match (horizontal, axis.attr("relativeFrom").unwrap_or_default()) {
        (_, "page") => AnchorFrame::Page,
        (_, "margin") | (true, "column") => AnchorFrame::Margin,
        (false, "paragraph") => AnchorFrame::Paragraph,
        (true, "character") => AnchorFrame::Character,
        (false, "line") => AnchorFrame::Line,
        (true, "leftMargin") | (false, "topMargin") => AnchorFrame::StartMargin,
        (true, "rightMargin") | (false, "bottomMargin") => AnchorFrame::EndMargin,
        (true, "insideMargin") => AnchorFrame::InsideMargin,
        (true, "outsideMargin") => AnchorFrame::OutsideMargin,
        (_, name) => return Err(format!("浮動画像の配置基準 {name} は未対応です")),
    };
    let position = if let Some(offset) = axis.child_ns("posOffset", WP) {
        AnchorPosition::Offset(emu_offset(&offset.text())?)
    } else {
        let alignment = axis
            .child_ns("align", WP)
            .map(Element::text)
            .unwrap_or_default();
        match (horizontal, alignment.trim()) {
            (true, "left") | (false, "top") => AnchorPosition::Start,
            (true, "right") | (false, "bottom") => AnchorPosition::End,
            (_, "center") => AnchorPosition::Center,
            (true, "inside") => AnchorPosition::Inside,
            (true, "outside") => AnchorPosition::Outside,
            (_, name) => return Err(format!("浮動画像の配置 {name} は未対応です")),
        }
    };
    Ok(AxisAnchor { frame, position })
}
struct Field {
    instruction: String,
    cached: Vec<Span>,
    hidden_result: bool,
    separated: bool,
    locked: bool,
    style: Style,
    script: i8,
    baseline_shift: f32,
}
struct Parser<'a> {
    paragraph: &'a Element,
    styles: &'a Styles,
    table: &'a [&'a Element],
    images: &'a ImageSource<'a>,
    output: Vec<Span>,
    fields: Vec<Field>,
    next_horizontal_group: usize,
    print_hidden_text: bool,
    warnings: &'a mut Vec<String>,
}
type RunContext<'a> = (
    &'a Style,
    i8,
    Option<&'a Element>,
    &'a super::word_runs::HorizontalGroup,
);

impl Parser<'_> {
    fn omit_field_result(&mut self) {
        if let Some(field) = self.fields.last_mut().filter(|field| field.separated) {
            field.hidden_result = true;
        }
    }

    fn push(&mut self, span: Span) {
        if let Some(field) = self.fields.last_mut() {
            if field.separated {
                field.cached.push(span);
            }
        } else {
            self.output.push(span);
        }
    }
    fn finish(&mut self) -> Result<()> {
        let field = self
            .fields
            .pop()
            .ok_or("Word フィールドの終了位置が不正です")?;
        if field.hidden_result && field.cached.is_empty() {
            self.omit_field_result();
            return Ok(());
        }
        let (style, script, baseline_shift) = field
            .cached
            .first()
            .map(|s| (s.style.clone(), s.script, s.baseline_shift))
            .unwrap_or((field.style, field.script, field.baseline_shift));
        self.push(Span {
            style,
            script,
            baseline_shift,
            horizontal_in_vertical: None,
            decorations: None,
            value: Value::Field {
                instruction: field.instruction,
                cached: field.cached,
                locked: field.locked,
            },
        });
        Ok(())
    }
    fn walk(
        &mut self,
        e: &Element,
        current: Option<RunContext<'_>>,
        outer: Option<&Element>,
    ) -> Result<()> {
        if e.namespace_uri() != Some(W) {
            return Ok(());
        }
        // Complex fields are a flat XML stream: the XML nesting limit alone
        // cannot bound the eventual recursive cached-result tree.
        if self.fields.len() >= 64
            && (e.local() == "fldSimple"
                || (e.local() == "fldChar" && e.attr("w:fldCharType") == Some("begin")))
        {
            return Err("Word フィールドの入れ子が深すぎます".into());
        }
        let effective;
        let resolved;
        let run_group = super::word_runs::HorizontalGroup::new(None);
        let outer = if e.local() == "r" {
            child(e, "rPr")
        } else {
            outer
        };
        let current = if e.local() == "r" {
            effective = self
                .styles
                .resolve_table_run(self.paragraph, Some(e), self.table)?;
            let script = child(&effective, "r").map_or(0, run_script);
            resolved = docx::style(&effective, &e.text());
            let properties = child(&effective, "r").and_then(|run| child(run, "rPr"));
            Some((&resolved, script, properties, &run_group))
        } else {
            current
        };
        let default = Style::default();
        let (style, script, properties, group) = current.unwrap_or((&default, 0, None, &run_group));
        let baseline_shift = super::word_runs::run_baseline_shift(properties);
        if !self.print_hidden_text
            && matches!(
                e.local(),
                "t" | "tab" | "br" | "cr" | "ruby" | "noBreakHyphen" | "softHyphen"
            )
            && properties.and_then(|p| child(p, "vanish")).is_some_and(on)
        {
            group.set(None);
            self.omit_field_result();
            return Ok(());
        }
        match e.local() {
            "pPr" | "rPr" | "del" | "moveFrom" => return Ok(()),
            "ruby" => {
                group.set(None);
                if let Some(base_element) = child(e, "rubyBase") {
                    let base = docx::paragraph_text(base_element);
                    let rt = child(e, "rt");
                    let reading = rt.map(docx::paragraph_text).unwrap_or_default();
                    let resolve = |run: &Element, text: &str| {
                        self.styles
                            .resolve_table_run(self.paragraph, Some(run), self.table)
                            .map(|effective| docx::style(&effective, text))
                    };
                    let properties = child(e, "rubyPr");
                    let half_points = |name| {
                        properties
                            .and_then(|p| child(p, name))
                            .and_then(|p| p.attr("w:val"))
                            .and_then(docx::half_point_measure)
                    };
                    let value = if base.is_empty()
                        || reading.is_empty()
                        || base
                            .chars()
                            .any(|ch| ch.is_control() && !matches!(ch, '\r' | '\n'))
                        || reading.chars().any(char::is_control)
                    {
                        Value::Text(base)
                    } else {
                        let reading_run = rt.and_then(super::docx_styles::first_run);
                        let reading_style =
                            reading_run.map(|run| resolve(run, &reading)).transpose()?;
                        let reading_styles = rt
                            .map(|rt| {
                                super::word_runs::ruby_reading_styles(
                                    rt,
                                    &reading,
                                    self.styles,
                                    |run| {
                                        self.styles.resolve_table_run(
                                            self.paragraph,
                                            Some(run),
                                            self.table,
                                        )
                                    },
                                )
                            })
                            .transpose()?
                            .unwrap_or_default();
                        let size = half_points("hps")
                            .filter(|size| (0.5..=1000.).contains(size))
                            .or_else(|| {
                                if !reading_styles.is_empty() {
                                    return None;
                                }
                                child(child(reading_run?, "rPr")?, "sz")?;
                                reading_style
                                    .as_ref()
                                    .map(|style| style.size)
                                    .filter(|size| (0.5..=1000.).contains(size))
                            });
                        let mut base_runs = Vec::new();
                        let mut combined = String::new();
                        let mut has_hidden_base = false;
                        let mut visible_groups: Vec<(std::ops::Range<usize>, usize)> = Vec::new();
                        let base_size = super::word_runs::ruby_base_size(properties);
                        let mut pending = vec![base_element.elements()];
                        while let Some(children) = pending.last_mut() {
                            let Some(run) = children.next() else {
                                pending.pop();
                                continue;
                            };
                            if run.namespace_uri() == Some(W) {
                                match run.local() {
                                    "p" | "pPr" | "rPr" => continue,
                                    "r" => {}
                                    _ => {
                                        pending.push(run.elements());
                                        continue;
                                    }
                                }
                            } else {
                                pending.push(run.elements());
                                continue;
                            }
                            let text = docx::paragraph_text(run);
                            if !text.is_empty() {
                                let start = combined.len();
                                combined.push_str(&text);
                                let mut inherited;
                                let run = if outer.is_some() || base_size.is_some() {
                                    inherited = run.clone();
                                    if let Some(outer) = outer {
                                        super::word_selection::inherit_ruby_base_properties(
                                            &mut inherited,
                                            outer,
                                            Some(self.styles),
                                        )?;
                                    }
                                    if let Some(size) = base_size
                                        && !self.styles.has_explicit_ruby_run_size(&inherited)?
                                    {
                                        super::word_runs::apply_ruby_base_size(
                                            &mut inherited,
                                            size,
                                        );
                                    }
                                    &inherited
                                } else {
                                    run
                                };
                                let effective = self.styles.resolve_table_run(
                                    self.paragraph,
                                    Some(run),
                                    self.table,
                                )?;
                                let style = docx::style(&effective, &text);
                                let run = child(&effective, "r");
                                let properties = run.and_then(|r| child(r, "rPr"));
                                if !self.print_hidden_text
                                    && properties.and_then(|p| child(p, "vanish")).is_some_and(on)
                                {
                                    has_hidden_base = true;
                                    continue;
                                }
                                if let Some((range, _)) = visible_groups.last_mut()
                                    && range.end == start
                                {
                                    range.end = combined.len();
                                } else {
                                    visible_groups.push((start..combined.len(), base_runs.len()));
                                }
                                let script = run.map_or(0, run_script);
                                let fonts = properties.and_then(|p| child(p, "rFonts"));
                                super::word_runs::font_spans(
                                    &text,
                                    &style.font,
                                    fonts,
                                    |range, font| {
                                        let mut style = style.clone();
                                        style.font = font.into();
                                        base_runs.push(Span {
                                            value: Value::Text(text[range].into()),
                                            style,
                                            script,
                                            baseline_shift: super::word_runs::run_baseline_shift(
                                                properties,
                                            ),
                                            horizontal_in_vertical: None,
                                            decorations: None,
                                        });
                                    },
                                );
                            }
                        }
                        if combined != base && !has_hidden_base {
                            base_runs = vec![Span {
                                value: Value::Text(base.clone()),
                                style: style.clone(),
                                script,
                                baseline_shift,
                                horizontal_in_vertical: None,
                                decorations: None,
                            }];
                        }
                        if has_hidden_base && base_runs.is_empty() {
                            self.omit_field_result();
                            return Ok(());
                        }
                        let mut ruby = crate::formats::word_runs::Ruby {
                            reflow_breaks: None,
                            reading_styles,
                            base_bytes: base.len(),
                            reading,
                            size,
                            gap: half_points("hpsRaise")
                                .filter(|gap| *gap <= 1000.)
                                .unwrap_or_default(),
                            style: reading_style,
                            alignment: super::word_runs::RubyAlignment::read(properties),
                        };
                        if !self.print_hidden_text {
                            ruby.omit_hidden_reading(Some(&base));
                            if ruby.reading.is_empty() {
                                for span in base_runs {
                                    self.push(span);
                                }
                                return Ok(());
                            }
                        }
                        if has_hidden_base {
                            use unicode_segmentation::UnicodeSegmentation;
                            let visible: String = visible_groups
                                .iter()
                                .map(|(range, _)| &combined[range.clone()])
                                .collect();
                            let boundaries = |text: &str| {
                                text.grapheme_indices(true)
                                    .map(|(offset, _)| offset)
                                    .chain([text.len()])
                                    .collect::<Vec<_>>()
                            };
                            let original_boundaries = boundaries(&combined);
                            let visible_boundaries = boundaries(&visible);
                            let run_count = base_runs.len();
                            let mut runs = base_runs.into_iter();
                            let mut groups = visible_groups.into_iter().peekable();
                            let mut visible_start = 0;
                            while let Some((range, first)) = groups.next() {
                                let end = groups.peek().map_or(run_count, |(_, index)| *index);
                                let group = runs.by_ref().take(end - first);
                                let visible_end = visible_start + range.len();
                                let whole_graphemes = [range.start, range.end]
                                    .iter()
                                    .all(|at| original_boundaries.binary_search(at).is_ok())
                                    && [visible_start, visible_end]
                                        .iter()
                                        .all(|at| visible_boundaries.binary_search(at).is_ok());
                                visible_start = visible_end;
                                if combined == base
                                    && whole_graphemes
                                    && let Some(reading) = ruby.fragment(&base, range)
                                {
                                    self.push(Span {
                                        value: Value::Ruby(group.collect(), Box::new(reading)),
                                        style: style.clone(),
                                        script,
                                        baseline_shift,
                                        horizontal_in_vertical: None,
                                        decorations: None,
                                    });
                                } else {
                                    for span in group {
                                        self.push(span);
                                    }
                                }
                            }
                            return Ok(());
                        }
                        Value::Ruby(base_runs, Box::new(ruby))
                    };
                    self.push(Span {
                        value,
                        style: style.clone(),
                        script,
                        baseline_shift,
                        horizontal_in_vertical: None,
                        decorations: None,
                    });
                }
                return Ok(());
            }
            "drawing" => {
                group.set(None);
                match self.images.read(e) {
                    Ok(value) => self.push(Span {
                        value,
                        style: style.clone(),
                        script,
                        baseline_shift,
                        horizontal_in_vertical: None,
                        decorations: None,
                    }),
                    Err(error) => self
                        .warnings
                        .push(format!("Word ヘッダー/フッターの描画: {error}")),
                }
                return Ok(());
            }
            "pict" | "object" => {
                self.warnings.push(
                    "Word ヘッダー/フッター内の画像・図形は描画しません。元のパーツは保持します。"
                        .into(),
                );
                return Ok(());
            }
            "fldSimple" => {
                self.fields.push(Field {
                    instruction: e.attr("w:instr").unwrap_or("").into(),
                    cached: vec![],
                    hidden_result: false,
                    separated: true,
                    locked: e
                        .attr("w:fldLock")
                        .is_some_and(|s| matches!(s, "1" | "true" | "on")),
                    style: style.clone(),
                    script,
                    baseline_shift,
                });
                for c in e.elements() {
                    self.walk(c, current, outer)?;
                }
                return self.finish();
            }
            "fldChar" => {
                match e.attr("w:fldCharType") {
                    Some("begin") => self.fields.push(Field {
                        instruction: String::new(),
                        cached: vec![],
                        hidden_result: false,
                        separated: false,
                        locked: e
                            .attr("w:fldLock")
                            .is_some_and(|s| matches!(s, "1" | "true" | "on")),
                        style: style.clone(),
                        script,
                        baseline_shift,
                    }),
                    Some("separate") => {
                        self.fields
                            .last_mut()
                            .ok_or("Word フィールドの区切り位置が不正です")?
                            .separated = true
                    }
                    Some("end") => self.finish()?,
                    _ => return Err("Word フィールドの制御文字が不正です".into()),
                }
                return Ok(());
            }
            "instrText" => {
                if let Some(field) = self.fields.last_mut().filter(|f| !f.separated) {
                    field.instruction.push_str(&e.text());
                }
                return Ok(());
            }
            "t" | "tab" | "br" | "cr" | "noBreakHyphen" | "softHyphen" => {
                let text = match e.local() {
                    "tab" => "\t".into(),
                    "br" | "cr" => "\n".into(),
                    "noBreakHyphen" | "softHyphen" => docx::paragraph_text(e),
                    _ => e.text(),
                };
                let fonts = properties.and_then(|p| child(p, "rFonts"));
                let decorations = super::word_runs::RunDecorations::read(properties);
                let horizontal_in_vertical =
                    super::word_runs::horizontal_in_vertical(properties, &text).then(|| {
                        group.get().unwrap_or_else(|| {
                            let group = self.next_horizontal_group;
                            self.next_horizontal_group += 1;
                            group
                        })
                    });
                group.set(horizontal_in_vertical);
                super::word_runs::font_spans(&text, &style.font, fonts, |range, font| {
                    let mut style = style.clone();
                    style.font.clear();
                    style.font.push_str(font);
                    self.push(Span {
                        value: Value::Text(text[range].into()),
                        style,
                        script,
                        baseline_shift,
                        horizontal_in_vertical,
                        decorations,
                    });
                });
                return Ok(());
            }
            _ => {}
        }
        for c in e.elements() {
            self.walk(c, current, outer)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_rotation_wraps_signed_angles() {
        assert!((359.99..360.).contains(&picture_rotation(Some("-1"))));
        assert_eq!(picture_rotation(Some(" -16200000 ")), 90.);
        assert_eq!(picture_rotation(Some("21600000")), 0.);
        assert_eq!(picture_rotation(None), 0.);
    }
    use crate::{
        layout,
        model::{Document, Kind},
    };

    #[test]
    fn header_ruby_keeps_readings_for_visible_groups_of_parent_text() {
        let package = docx::write(&Document::new(Kind::Document)).unwrap();
        let header = super::super::xml::parse(
            format!(
                r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:ruby>
                  <w:rt><w:r><w:t>はるなつあき</w:t></w:r></w:rt>
                  <w:rubyBase><w:r><w:t>春</w:t></w:r>
                    <w:r><w:rPr><w:vanish/></w:rPr><w:t>夏</w:t></w:r>
                    <w:r><w:t>秋</w:t></w:r>
                  </w:rubyBase></w:ruby></w:r></w:p></w:hdr>"#
            ).as_bytes(),
        ).unwrap();
        let styles = Styles::read(&package).unwrap();
        let paragraph = read_paragraph(
            child(&header, "p").unwrap(),
            &styles,
            &[],
            &ImageSource {
                package: &package,
                part: "word/header1.xml",
                colors: &styles.theme.drawing_colors(),
            },
            false,
            &mut vec![],
        )
        .unwrap();
        let readings: Vec<_> = paragraph.spans.iter().map(|span| {
            let Value::Ruby(base, ruby) = &span.value else {
                panic!("missing ruby");
            };
            let Value::Text(text) = &base[0].value else {
                panic!("missing base text");
            };
            (text.as_str(), ruby.reading.as_str())
        }).collect();
        assert_eq!(readings, [("春", "はる"), ("秋", "あき")]);
    }

    #[test]
    fn mixed_header_ruby_uses_separate_fonts_for_base_text() {
        let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
        let header = format!(
            r#"<w:hdr xmlns:w="{W}"><w:p><w:r>
            <w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Unicode" w:eastAsia="游明朝" w:hint="eastAsia"/></w:rPr>
            <w:ruby><w:rt><w:r><w:t>きょう</w:t></w:r></w:rt>
            <w:rubyBase><w:hyperlink w:anchor="base"><w:r><w:t>A京…🦀</w:t></w:r></w:hyperlink></w:rubyBase></w:ruby>
        </w:r></w:p></w:hdr>"#
        );
        package
            .parts
            .insert("word/header1.xml".into(), header.into_bytes());
        let header = package.get("word/header1.xml").unwrap();
        let styles = Styles::read(&package).unwrap();
        let paragraph = read_paragraph(
            child(&header, "p").unwrap(),
            &styles,
            &[],
            &ImageSource {
                package: &package,
                part: "word/header1.xml",
                colors: &styles.theme.drawing_colors(),
            },
            false,
            &mut vec![],
        )
        .unwrap();
        let Value::Ruby(base, _) = &paragraph.spans[0].value else {
            panic!("missing ruby")
        };
        let runs: Vec<_> = base
            .iter()
            .map(|span| {
                let Value::Text(text) = &span.value else {
                    panic!("missing base text")
                };
                (text.as_str(), span.style.font.as_str())
            })
            .collect();
        assert_eq!(runs, [("A", "Arial"), ("京…", "游明朝"), ("🦀", "Unicode")]);
    }

    #[test]
    fn docx_tables_print_both_halves_of_ruby_across_manual_line_breaks() {
        let table = |first, second, reading, vertical| {
            let direction = if vertical {
                r#"<w:textDirection w:val="tbRl"/>"#
            } else {
                ""
            };
            format!(
                r#"<w:tbl><w:tblPr><w:tblLayout w:type="autofit"/></w:tblPr>
                <w:tblGrid><w:gridCol w:w="2400"/></w:tblGrid><w:tr><w:tc>
                <w:tcPr>{direction}</w:tcPr><w:p><w:r><w:ruby>
                <w:rubyPr><w:hps w:val="12"/><w:hpsBaseText w:val="32"/></w:rubyPr>
                <w:rt><w:r><w:t>{reading}</w:t></w:r></w:rt>
                <w:rubyBase><w:r><w:t>{first}</w:t><w:br/><w:t>{second}</w:t></w:r></w:rubyBase>
                </w:ruby></w:r></w:p></w:tc></w:tr></w:tbl>"#,
            )
        };
        let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
        let mut rels = super::super::word_headers::relationships(&package).unwrap();
        let mut references = String::new();
        for (kind, tag, content) in [
            ("header", "hdr", table("春", "夏", "はるなつ", false)),
            ("footer", "ftr", table("秋", "冬", "あきふゆ", false)),
        ] {
            let part = format!("word/{kind}1.xml");
            let id = super::super::word_headers::add_relation(&mut rels, kind, &part);
            references.push_str(&format!(
                r#"<w:{kind}Reference w:type="default" r:id="{id}"/>"#
            ));
            package.parts.insert(
                part,
                format!(r#"<w:{tag} xmlns:w="{W}">{content}</w:{tag}>"#).into_bytes(),
            );
        }
        package.put("word/_rels/document.xml.rels", &rels);
        let body = table("東", "京", "とうきょう", true);
        package.parts.insert(
            "word/document.xml".into(),
            format!(
                r#"<w:document xmlns:w="{W}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>{body}<w:sectPr>{references}</w:sectPr></w:body></w:document>"#,
            )
            .into_bytes(),
        );
        let doc = docx::read(package).unwrap();
        let pages = layout::print_pages_for(
            &doc,
            &mut layout::TextEngine::default(),
            layout::PrintScope::Workbook,
        )
        .unwrap();
        assert_eq!(pages.len(), 1);
        let glyph = |text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    layout::Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing printed glyph {text}"))
        };
        for (base, reading) in [("春", "は"), ("夏", "な"), ("秋", "あ"), ("冬", "ふ")] {
            assert!(glyph(reading).y < glyph(base).y);
        }
        assert!(glyph("東").x > glyph("京").x);
        assert!(glyph("と").x > glyph("東").x);
        assert!(glyph("き").x > glyph("京").x);
    }

    #[test]
    fn mixed_header_fonts_keep_page_fields_in_print() {
        let mut doc = Document::new(Kind::Document);
        doc.set_text("本文");
        let mut package = docx::write(&doc).unwrap();
        let header = format!(
            r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:rPr><w:rStyle w:val="Mixed"/></w:rPr><w:t>A🦀甲</w:t></w:r><w:fldSimple w:instr="PAGE"><w:r><w:rPr><w:rStyle w:val="Mixed"/><w:position w:val="3pt"/></w:rPr><w:t>99</w:t></w:r></w:fldSimple></w:p></w:hdr>"#
        );
        let styles = format!(
            r#"<w:styles xmlns:w="{W}"><w:style w:type="character" w:styleId="Mixed"><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:eastAsia="游明朝"/></w:rPr></w:style></w:styles>"#
        );
        package
            .parts
            .insert("word/header1.xml".into(), header.into_bytes());
        package
            .parts
            .insert("word/styles.xml".into(), styles.into_bytes());
        let header = package.get("word/header1.xml").unwrap();
        let styles = Styles::read(&package).unwrap();
        let p = read_paragraph(
            child(&header, "p").unwrap(),
            &styles,
            &[],
            &ImageSource {
                package: &package,
                part: "word/header1.xml",
                colors: &styles.theme.drawing_colors(),
            },
            false,
            &mut vec![],
        )
        .unwrap();
        assert!(matches!(&p.spans[0].value, Value::Text(text) if text == "A🦀"));
        assert_eq!(p.spans[0].style.font, "Arial");
        assert!(matches!(&p.spans[1].value, Value::Text(text) if text == "甲"));
        assert_eq!(p.spans[1].style.font, "游明朝");
        assert!(
            matches!(&p.spans[2].value, Value::Field { cached, .. } if cached[0].style.font == "Arial")
        );
        let mut rels = super::super::word_headers::relationships(&package).unwrap();
        let id = super::super::word_headers::add_relation(&mut rels, "header", "word/header1.xml");
        package.put("word/_rels/document.xml.rels", &rels);
        let mut root = package.get("word/document.xml").unwrap();
        let section = root
            .child_ns_mut("body", W)
            .unwrap()
            .child_ns_mut("sectPr", W)
            .unwrap();
        section.push(
            section
                .new_child("headerReference")
                .with("w:type", "default")
                .with("r:id", &id),
        );
        package.put("word/document.xml", &root);
        let doc = docx::read(package).unwrap();
        let pages = layout::pages(&doc, &mut layout::TextEngine::default()).unwrap();
        let glyphs: Vec<_> = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                layout::Draw::Glyph(g) => Some(g),
                _ => None,
            })
            .collect();
        let position = |text| {
            glyphs
                .iter()
                .find(|glyph| glyph.unicode == text)
                .map(|g| g.y)
        };
        assert!(position("甲").is_some());
        assert!(position("9").is_none());
        assert!((position("A").unwrap() - position("1").unwrap() - 3.).abs() < 0.01);
    }
}
