use super::*;
use crate::formats::docx_headers::{
    AnchorFrame, AnchorPosition, AxisAnchor, BorderDisplay, FloatingImage, Headers, Paragraph,
    Part, Span, Value,
};

pub(super) struct Furniture<'a> {
    pub definitions: &'a Headers,
    pub total: usize,
    pub section_pages: usize,
    pub page_offset: usize,
    pub number_start: u64,
    pub margins: PageMargins,
    pub width: f32,
    pub height: f32,
    pub paper_code: Option<u32>,
    pub paper_sources: [Option<i16>; 2],
    pub vertical: bool,
    pub vertical_inline: Option<[f32; 2]>,
}
pub(super) struct Decoration {
    pub draws: Vec<Draw>,
    pub foreground: Vec<Draw>,
    pub top: f32,
    pub bottom: f32,
    pub physical_body: [f32; 2],
}
impl Furniture<'_> {
    pub(super) fn inline_start(&self) -> f32 {
        if self.vertical {
            self.vertical_inline
                .map_or(self.margins.top, |bounds| bounds[0])
        } else {
            self.margins.left
        }
    }

    pub(super) fn margins_at(&self, index: usize) -> PageMargins {
        let margins = self.physical_margins_at(index);
        if self.vertical {
            let [top, bottom] = self
                .vertical_inline
                .unwrap_or([margins.top, self.height - margins.bottom]);
            PageMargins {
                left: top,
                right: self.height - bottom,
                top: margins.right,
                bottom: margins.left,
                ..margins
            }
        } else {
            margins
        }
    }
    fn physical_margins_at(&self, index: usize) -> PageMargins {
        let mut margins = self.margins;
        if self.definitions.mirror_margins && !(self.page_offset + index).is_multiple_of(2) {
            std::mem::swap(&mut margins.left, &mut margins.right);
        }
        margins
    }
    pub fn page(&self, index: usize, engine: &mut TextEngine) -> Result<Decoration> {
        let margins = self.physical_margins_at(index);
        let physical = self.page_offset + index;
        let numbers = PageNumbers {
            page: self.number_start + index as u64,
            total: self.total,
            section: self.section_pages,
        };
        let variant = self.definitions.variant(index, numbers.page);
        let available = self.width - margins.left - margins.right;
        let inside_left = self
            .definitions
            .mirror_margins
            .then_some(physical.is_multiple_of(2));
        let header_part = self.definitions.header[variant].as_deref();
        let blocked_rows =
            page_wrap_rows(header_part, numbers, self.definitions, self.height, margins);
        let header = render(
            header_part,
            engine,
            available,
            numbers,
            self.definitions,
            inside_left,
            (&blocked_rows, margins.header),
        )?;
        let footer_part = self.definitions.footer[variant].as_deref();
        let footer_rows =
            page_wrap_rows(footer_part, numbers, self.definitions, self.height, margins);
        let render_footer = |engine: &mut TextEngine, rows, origin| {
            render(
                footer_part,
                engine,
                available,
                numbers,
                self.definitions,
                inside_left,
                (rows, origin),
            )
        };
        let footer_bottom = self.height - margins.footer;
        let mut footer = render_footer(engine, &[], 0.)?;
        let mut footer_origin = footer_bottom - footer.height;
        if footer_rows
            .iter()
            .any(|&[top, bottom]| top < footer_bottom && bottom > footer_origin)
        {
            footer = render_footer(engine, &footer_rows, footer_origin)?;
            if footer_origin + footer.height > footer_bottom + EPSILON {
                // Find the lowest starting position whose reflow still fits above the footer margin.
                let mut low = 0.;
                let mut high = footer_origin;
                footer = render_footer(engine, &footer_rows, low)?;
                while high - low > 0.01 {
                    let origin = (low + high) / 2.;
                    let candidate = render_footer(engine, &footer_rows, origin)?;
                    if origin + candidate.height <= footer_bottom + EPSILON {
                        low = origin;
                        footer = candidate;
                    } else {
                        high = origin;
                    }
                }
                footer_origin = low;
            }
        }
        let header_origin = margins.header;
        let mut floating = header
            .floating
            .into_iter()
            .map(|image| (header_origin, image))
            .chain(
                footer
                    .floating
                    .into_iter()
                    .map(|image| (footer_origin, image)),
            )
            .collect::<Vec<_>>();
        floating.sort_by_key(|(_, image)| image.image.layer);
        let mut draws = Vec::new();
        let mut foreground = Vec::new();
        let borders =
            self.definitions
                .page_borders
                .as_ref()
                .filter(|borders| match borders.display {
                    BorderDisplay::Off => false,
                    BorderDisplay::All => true,
                    BorderDisplay::First => index == 0,
                    BorderDisplay::Later => index > 0,
                });
        if let Some(borders) = borders.filter(|borders| !borders.front) {
            self.draw_borders(borders, margins, &mut draws);
        }
        for (origin, anchored) in floating {
            let image = &anchored.image;
            let x = place_axis(
                image.horizontal,
                self.width,
                margins.left,
                margins.right,
                [margins.left + anchored.character_x, 0.],
                image.image.width,
                physical.is_multiple_of(2),
            );
            let y = place_axis(
                image.vertical,
                self.height,
                margins.top,
                margins.bottom,
                anchored.vertical_reference(origin),
                image.image.height,
                true,
            );
            let draw = Draw::Image {
                x,
                y,
                w: image.image.width,
                h: image.image.height,
                rotation: image.image.rotation,
                image: image.image.image.clone(),
            };
            if image.behind {
                draws.push(draw);
            } else {
                foreground.push(draw);
            }
        }
        for (origin, text) in [(header_origin, header.draws), (footer_origin, footer.draws)] {
            draws.extend(
                text.into_iter()
                    .map(|draw| transform_draw(draw, 1., margins.left, origin)),
            );
        }
        if let Some(borders) = borders.filter(|borders| borders.front) {
            self.draw_borders(borders, margins, &mut foreground);
        }
        let top = margins.top.max(
            if !self.definitions.fixed_vertical_margins[0] && header.height > 0. {
                margins.header + header.height
            } else {
                0.
            },
        );
        let bottom = (self.height - margins.bottom).min(
            if !self.definitions.fixed_vertical_margins[1] && footer.height > 0. {
                footer_origin
            } else {
                self.height
            },
        );
        if bottom - top < 1. {
            return Err("Word ヘッダー/フッターが大きすぎて本文領域が残りません".into());
        }
        draws.extend(self.paper_code.map(Draw::PrintPaper));
        draws.extend(self.paper_sources[usize::from(index != 0)].map(Draw::PrintPaperSource));
        let physical_body = [top, bottom];
        let (top, bottom) = if self.vertical {
            (margins.right, self.width - margins.left)
        } else {
            (top, bottom)
        };
        Ok(Decoration {
            draws,
            foreground,
            top,
            bottom,
            physical_body,
        })
    }

    pub(super) fn vertical_inline_bounds(
        &self,
        engine: &mut TextEngine,
        shared_body: Option<[f32; 2]>,
    ) -> Result<[f32; 2]> {
        let mut bounds = [self.margins.top, self.height - self.margins.bottom];
        let mut include = |[top, bottom]: [f32; 2]| {
            bounds[0] = bounds[0].max(top);
            bounds[1] = bounds[1].min(bottom);
        };
        if let Some(body) = shared_body {
            include(body);
        }
        if self.definitions.active() {
            for index in usize::from(shared_body.is_some())..self.section_pages {
                include(self.page(index, engine)?.physical_body);
            }
        }
        if bounds[1] - bounds[0] < 1. {
            return Err("Word ヘッダー/フッターの間に縦書き本文の領域が残りません".into());
        }
        Ok(bounds)
    }
    fn draw_borders(
        &self,
        borders: &crate::formats::docx_headers::PageBorders,
        margins: PageMargins,
        draws: &mut Vec<Draw>,
    ) {
        let frame = if borders.from_page {
            [0., self.width, self.height, 0.]
        } else {
            [
                margins.top,
                self.width - margins.right,
                self.height - margins.bottom,
                margins.left,
            ]
        };
        let direction = if borders.from_page { 1. } else { -1. };
        let [top, right, bottom, left] = std::array::from_fn(|i| {
            let space = borders.edges[i].as_ref().map_or(0., |edge| edge.space);
            let inward = if matches!(i, 0 | 3) {
                direction
            } else {
                -direction
            };
            frame[i] + inward * space
        });
        if left >= right || top >= bottom {
            return;
        }
        // Traverse clockwise so the left normal is the outside of each edge.
        let lines = [
            (left, top, right, top),
            (right, top, right, bottom),
            (right, bottom, left, bottom),
            (left, bottom, left, top),
        ];
        for (index, (x, y, x2, y2)) in lines.into_iter().enumerate().skip(1).take(2) {
            if let Some(edge) = borders.edges[index].as_ref().filter(|edge| edge.shadow) {
                let offset = edge.line.width;
                super::tables::rule(
                    draws,
                    &edge.line,
                    x + offset,
                    y + offset,
                    x2 + offset,
                    y2 + offset,
                );
            }
        }
        for (edge, (x, y, x2, y2)) in borders.edges.iter().zip(lines) {
            if let Some(edge) = edge {
                super::tables::rule(draws, &edge.line, x, y, x2, y2);
            }
        }
    }
    pub fn minimum_body(&self, engine: &mut TextEngine, shared: bool) -> Result<f32> {
        if self.vertical {
            // Header and footer intrusion limits the inline axis, which is
            // measured separately in vertical_inline_bounds.
            return Ok(self.width - self.margins.left - self.margins.right);
        }
        let mut body = f32::MAX;
        for index in usize::from(shared)..self.section_pages {
            let page = self.page(index, engine)?;
            body = body.min(page.bottom - page.top);
        }
        Ok(body)
    }
}

#[test]
fn word_page_border_stops_at_the_adjacent_edge_and_draws_its_shadow() {
    let mut doc = Document::new(Kind::Document);
    doc.set_text("ページ罫線");
    let mut package = crate::formats::docx::write(&doc).unwrap();
    let mut root = package.get("word/document.xml").unwrap();
    let section = root.child_mut("body").unwrap().child_mut("sectPr").unwrap();
    let mut borders = section.new_child("pgBorders").with("w:offsetFrom", "page");
    for name in ["top", "right"] {
        borders.push(
            borders
                .new_child(name)
                .with("w:val", "single")
                .with("w:sz", "8")
                .with("w:space", "24")
                .with("w:color", "AA5500")
                .with("w:shadow", "1"),
        );
    }
    section.push(borders);
    package.put("word/document.xml", &root);
    let doc = crate::formats::docx::read(package).unwrap();
    let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let page = &pages[0];
    let lines: Vec<_> = page
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Line {
                x,
                y,
                x2,
                y2,
                color: [170, 85, 0],
                ..
            } => Some([*x, *y, *x2, *y2]),
            _ => None,
        })
        .collect();
    let right = page.width - 24.;
    assert_eq!(
        lines,
        [
            [right + 1., 25., right + 1., page.height + 1.],
            [0., 24., right, 24.],
            [right, 24., right, page.height],
        ]
    );
}

#[test]
fn fixed_vertical_margins_keep_the_body_in_place_with_tall_headers_and_footers() {
    let style = Style {
        size: 32.,
        ..Default::default()
    };
    let part = std::sync::Arc::new(Part {
        paragraphs: vec![Paragraph {
            spans: vec![Span {
                value: Value::Text("見出し".into()),
                style: style.clone(),
                script: 0,
                baseline_shift: 0.,
                horizontal_in_vertical: None,
                decorations: None,
            }],
            format: Default::default(),
            style,
        }],
        ..Default::default()
    });
    let mut headers = Headers::default();
    headers.header[0] = Some(part.clone());
    headers.footer[0] = Some(part);
    let mut engine = TextEngine::default();
    let layout = |definitions: &Headers, engine: &mut TextEngine| {
        Furniture {
            definitions,
            total: 1,
            section_pages: 1,
            page_offset: 0,
            number_start: 1,
            margins: PageMargins {
                left: 36.,
                right: 36.,
                top: 24.,
                bottom: 28.,
                header: 18.,
                footer: 18.,
            },
            width: 300.,
            height: 400.,
            paper_code: None,
            paper_sources: [None; 2],
            vertical: false,
            vertical_inline: None,
        }
        .page(0, engine)
        .unwrap()
    };
    let grown = layout(&headers, &mut engine);
    assert!(grown.top > 24. && grown.bottom < 372.);
    headers.fixed_vertical_margins = [true; 2];
    let fixed = layout(&headers, &mut engine);
    assert_eq!(fixed.physical_body, [24., 372.]);
}
pub(super) fn place_axis(
    anchor: AxisAnchor,
    page: f32,
    start: f32,
    end: f32,
    paragraph: [f32; 2],
    size: f32,
    inside_is_start: bool,
) -> f32 {
    let [origin, extent] = match anchor.frame {
        AnchorFrame::Page => [0., page],
        AnchorFrame::Margin => [start, page - start - end],
        AnchorFrame::Paragraph | AnchorFrame::Character | AnchorFrame::Line => paragraph,
        AnchorFrame::StartMargin => [0., start],
        AnchorFrame::EndMargin => [page - end, end],
        AnchorFrame::InsideMargin if inside_is_start => [0., start],
        AnchorFrame::OutsideMargin if !inside_is_start => [0., start],
        AnchorFrame::InsideMargin | AnchorFrame::OutsideMargin => [page - end, end],
    };
    origin
        + match anchor.position {
            AnchorPosition::Offset(offset) => offset,
            AnchorPosition::Start => 0.,
            AnchorPosition::Center => (extent - size) / 2.,
            AnchorPosition::End => extent - size,
            AnchorPosition::Inside if inside_is_start => 0.,
            AnchorPosition::Outside if !inside_is_start => 0.,
            AnchorPosition::Inside | AnchorPosition::Outside => extent - size,
        }
}
pub(super) fn number(value: u64, format: &str) -> Option<String> {
    match format {
        "Arabic" | "arabic" | "decimal" | "decimalHalfWidth" => Some(value.to_string()),
        "ideographDigital" => Some(
            value
                .to_string()
                .bytes()
                .map(|digit| {
                    ['〇', '一', '二', '三', '四', '五', '六', '七', '八', '九']
                        [usize::from(digit - b'0')]
                })
                .collect(),
        ),
        "japaneseCounting" | "japaneseLegal" => japanese_number(value, format == "japaneseLegal"),
        "aiueo" | "Aiueo" => {
            sequence_number(value, "ｱｲｳｴｵｶｷｸｹｺｻｼｽｾｿﾀﾁﾂﾃﾄﾅﾆﾇﾈﾉﾊﾋﾌﾍﾎﾏﾐﾑﾒﾓﾔﾕﾖﾗﾘﾙﾚﾛﾜｦﾝ")
        }
        "aiueoFullWidth" => sequence_number(
            value,
            "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヲン",
        ),
        "iroha" | "Iroha" => {
            sequence_number(value, "ｲﾛﾊﾆﾎﾍﾄﾁﾘﾇﾙｦﾜｶﾖﾀﾚｿﾂﾈﾅﾗﾑｳヰﾉｵｸﾔﾏｹﾌｺｴﾃｱｻｷﾕﾒﾐｼヱﾋﾓｾｽﾝ")
        }
        "irohaFullWidth" => sequence_number(
            value,
            "イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセスン",
        ),
        "ganada" => sequence_number(value, "가나다라마바사아자차카타파하"),
        "chosung" => sequence_number(value, "ㄱㄴㄷㄹㅁㅂㅅㅇㅈㅊㅋㅌㅍㅎ"),
        "decimalEnclosedCircle" => {
            let codepoint = match value {
                0 => 0x24EA,
                1..=20 => 0x2460 + value - 1,
                21..=35 => 0x3251 + value - 21,
                36..=50 => 0x32B1 + value - 36,
                _ => return None,
            };
            char::from_u32(codepoint as u32).map(|c| c.to_string())
        }
        "decimalFullWidth" => Some(
            value
                .to_string()
                .bytes()
                .map(|digit| char::from_u32(u32::from(digit - b'0') + 0xFF10).unwrap())
                .collect(),
        ),
        "ROMAN" | "roman" | "upperRoman" | "lowerRoman" => {
            if !(1..=3999).contains(&value) {
                return None;
            }
            let mut n = value;
            let mut s = String::new();
            for (v, t) in [
                (1000, "M"),
                (900, "CM"),
                (500, "D"),
                (400, "CD"),
                (100, "C"),
                (90, "XC"),
                (50, "L"),
                (40, "XL"),
                (10, "X"),
                (9, "IX"),
                (5, "V"),
                (4, "IV"),
                (1, "I"),
            ] {
                while n >= v {
                    n -= v;
                    s.push_str(t);
                }
            }
            Some(if matches!(format, "roman" | "lowerRoman") {
                s.to_lowercase()
            } else {
                s
            })
        }
        "ALPHABETIC" | "alphabetic" | "upperLetter" | "lowerLetter" => {
            if value == 0 {
                return None;
            }
            let mut n = value;
            let mut s = Vec::new();
            while n > 0 {
                n -= 1;
                s.push(b'A' + (n % 26) as u8);
                n /= 26;
            }
            s.reverse();
            let s = String::from_utf8(s).ok()?;
            Some(if matches!(format, "alphabetic" | "lowerLetter") {
                s.to_lowercase()
            } else {
                s
            })
        }
        _ => None,
    }
}

fn sequence_number(value: u64, symbols: &str) -> Option<String> {
    let index = value.checked_sub(1)? % symbols.chars().count() as u64;
    symbols
        .chars()
        .nth(index as usize)
        .map(|symbol| symbol.to_string())
}

fn japanese_number(value: u64, legal: bool) -> Option<String> {
    if value > 9999 {
        return None;
    }
    let (digits, units) = if legal {
        (
            ['零', '壱', '弐', '参', '四', '伍', '六', '七', '八', '九'],
            ['阡', '百', '拾'],
        )
    } else {
        (
            ['〇', '一', '二', '三', '四', '五', '六', '七', '八', '九'],
            ['千', '百', '十'],
        )
    };
    if value == 0 {
        return Some(digits[0].to_string());
    }
    let mut number = String::new();
    for (place, unit) in [1000, 100, 10].into_iter().zip(units) {
        let digit = (value / place % 10) as usize;
        if digit != 0 {
            if legal || digit > 1 {
                number.push(digits[digit]);
            }
            number.push(unit);
        }
    }
    let ones = (value % 10) as usize;
    if ones != 0 {
        number.push(digits[ones]);
    }
    Some(number)
}

#[test]
fn formats_japanese_and_circled_note_numbers() {
    for (value, format, expected) in [
        (0, "japaneseCounting", "〇"),
        (12, "japaneseCounting", "十二"),
        (1057, "japaneseCounting", "千五十七"),
        (12, "japaneseLegal", "壱拾弐"),
        (1205, "japaneseLegal", "壱阡弐百伍"),
        (0, "ideographDigital", "〇"),
        (1057, "ideographDigital", "一〇五七"),
        (0, "decimalEnclosedCircle", "⓪"),
        (20, "decimalEnclosedCircle", "⑳"),
        (21, "decimalEnclosedCircle", "㉑"),
        (36, "decimalEnclosedCircle", "㊱"),
        (50, "decimalEnclosedCircle", "㊿"),
    ] {
        assert_eq!(number(value, format).as_deref(), Some(expected));
    }
    assert_eq!(number(51, "decimalEnclosedCircle"), None);
    assert_eq!(number(10000, "japaneseCounting"), None);
}

#[test]
fn formats_kana_and_korean_note_number_sequences() {
    for (value, format, expected) in [
        (3, "aiueo", "ｳ"),
        (46, "aiueoFullWidth", "ン"),
        (47, "aiueoFullWidth", "ア"),
        (2, "iroha", "ﾛ"),
        (25, "iroha", "ヰ"),
        (3, "irohaFullWidth", "ハ"),
        (3, "ganada", "다"),
        (15, "ganada", "가"),
        (14, "chosung", "ㅎ"),
    ] {
        assert_eq!(number(value, format).as_deref(), Some(expected));
    }
    assert_eq!(number(0, "chosung"), None);
}
#[derive(Clone, Copy)]
struct PageNumbers {
    page: u64,
    total: usize,
    section: usize,
}

fn field(instruction: &str, numbers: PageNumbers, default_format: &str) -> Option<String> {
    let mut tokens = instruction.split_whitespace();
    let value = match tokens.next()?.to_ascii_uppercase().as_str() {
        "PAGE" => numbers.page,
        "NUMPAGES" => numbers.total as u64,
        "SECTIONPAGES" => numbers.section as u64,
        _ => return None,
    };
    let mut format = if instruction
        .split_whitespace()
        .next()?
        .eq_ignore_ascii_case("PAGE")
    {
        default_format
    } else {
        "Arabic"
    };
    while let Some(token) = tokens.next() {
        if token != "\\*" {
            return None;
        }
        let switch = tokens.next()?;
        if !matches!(switch.to_ascii_uppercase().as_str(), "MERGEFORMAT") {
            format = switch;
        }
    }
    number(value, format)
}
#[derive(Default)]
struct Runs {
    text: Vec<crate::header_footer::Run>,
    baseline_shifts: std::collections::BTreeMap<usize, f32>,
    rubies: std::collections::BTreeMap<usize, crate::formats::word_runs::Ruby>,
    horizontal_in_vertical: std::collections::BTreeMap<usize, usize>,
    decorations: std::collections::BTreeMap<usize, crate::formats::word_runs::RunDecorations>,
    inline: std::collections::BTreeMap<usize, crate::header_footer::InlineImage>,
    floating: Vec<(FloatingImage, Option<usize>)>,
}

impl Runs {
    fn rich_span(
        &self,
        index: usize,
        start: usize,
        anchor: bool,
    ) -> crate::formats::word_runs::Span {
        let run = &self.text[index];
        let mut style = run.style.clone();
        let decoration = self.decorations.get(&index).copied().unwrap_or_default();
        style.strike |= decoration.double_strike;
        let mut baseline_shift = self
            .baseline_shifts
            .get(&index)
            .copied()
            .unwrap_or_default();
        crate::formats::word_runs::apply_script(&mut style.size, &mut baseline_shift, run.script);
        crate::formats::word_runs::Span {
            range: start..start + run.text.len(),
            style,
            baseline_shift,
            double_strike: decoration.double_strike,
            underline_color: decoration.underline_color,
            highlight: decoration.highlight,
            hidden: false,
            ignore_character_grid: anchor || self.inline.contains_key(&index),
            horizontal_in_vertical: self.horizontal_in_vertical.get(&index).copied(),
            image: self.inline.get(&index).cloned(),
            anchor,
            ruby: self.rubies.get(&index).cloned(),
        }
    }
}

fn runs(
    spans: &[Span],
    numbers: PageNumbers,
    default_format: &str,
    output: &mut Runs,
    evaluate: bool,
) {
    for span in spans {
        let text = match &span.value {
            Value::Text(text) => text.clone(),
            Value::Ruby(base, ruby) => {
                output
                    .rubies
                    .insert(output.text.len(), ruby.as_ref().clone());
                runs(base, numbers, default_format, output, evaluate);
                continue;
            }
            Value::Image(image) => {
                output.inline.insert(output.text.len(), image.clone());
                "\u{fffc}".into()
            }
            Value::Floating(image) => {
                let local = matches!(image.horizontal.frame, AnchorFrame::Character)
                    || matches!(image.vertical.frame, AnchorFrame::Line);
                output
                    .floating
                    .push((image.clone(), local.then_some(output.text.len())));
                if !local {
                    continue;
                }
                "\u{fffc}".into()
            }
            Value::Field {
                instruction,
                cached,
                locked,
            } => {
                if let Some(text) = (!locked && evaluate)
                    .then(|| field(instruction, numbers, default_format))
                    .flatten()
                {
                    text
                } else {
                    runs(cached, numbers, default_format, output, evaluate && !locked);
                    continue;
                }
            }
        };
        if let Some(group) = span.horizontal_in_vertical {
            output
                .horizontal_in_vertical
                .insert(output.text.len(), group);
        }
        if let Some(decorations) = span.decorations {
            output.decorations.insert(output.text.len(), decorations);
        }
        if span.baseline_shift != 0. {
            output
                .baseline_shifts
                .insert(output.text.len(), span.baseline_shift);
        }
        output.text.push(crate::header_footer::Run {
            text,
            style: span.style.clone(),
            script: span.script,
            shadow: false,
            outline: false,
        });
    }
}
struct PositionedImage {
    image: FloatingImage,
    top: f32,
    height: f32,
    character_x: f32,
    line_top: f32,
    line_height: f32,
}

impl PositionedImage {
    fn vertical_reference(&self, origin: f32) -> [f32; 2] {
        if matches!(self.image.vertical.frame, AnchorFrame::Line) {
            [origin + self.line_top, self.line_height]
        } else {
            [origin + self.top, self.height]
        }
    }
}

#[derive(Default)]
struct Rendered {
    draws: Vec<Draw>,
    lines: Vec<crate::header_footer::TextLine>,
    floating: Vec<PositionedImage>,
    height: f32,
    line_width: f32,
}

fn page_wrap_rows(
    part: Option<&Part>,
    numbers: PageNumbers,
    definitions: &Headers,
    page_height: f32,
    margins: PageMargins,
) -> Vec<[f32; 2]> {
    let mut rows = Vec::new();
    let Some(part) = part else {
        return rows;
    };
    for (index, paragraph) in part.paragraphs.iter().enumerate() {
        let in_table = part
            .tables
            .iter()
            .any(|table| table.paragraphs.contains(&index));
        let mut resolved = Runs::default();
        runs(
            &paragraph.spans,
            numbers,
            &definitions.number_format,
            &mut resolved,
            true,
        );
        for (image, _) in resolved.floating {
            let Some([above, below]) = image.wrap_distances else {
                continue;
            };
            if (in_table && image.layout_in_cell)
                || matches!(
                    image.vertical.frame,
                    AnchorFrame::Paragraph | AnchorFrame::Line
                )
            {
                continue;
            }
            let height = image.image.bounds()[1];
            let top = place_axis(
                image.vertical,
                page_height,
                margins.top,
                margins.bottom,
                [0., 0.],
                image.image.height,
                true,
            ) + (image.image.height - height) / 2.;
            rows.push([top - above, top + height + below]);
        }
    }
    rows.sort_by(|a, b| a[0].total_cmp(&b[0]));
    rows
}

fn cell_wrap_rows(
    paragraphs: &[Paragraph],
    numbers: PageNumbers,
    definitions: &Headers,
) -> Vec<[f32; 2]> {
    let mut rows = Vec::new();
    for paragraph in paragraphs {
        let mut resolved = Runs::default();
        runs(
            &paragraph.spans,
            numbers,
            &definitions.number_format,
            &mut resolved,
            true,
        );
        for (image, _) in resolved.floating {
            if image.layout_in_cell
                && matches!(
                    image.vertical.frame,
                    AnchorFrame::Page | AnchorFrame::Margin | AnchorFrame::StartMargin
                )
                && let AnchorPosition::Offset(top) = image.vertical.position
                && let Some([above, below]) = image.wrap_distances
            {
                rows.push([top - above, top + image.image.bounds()[1] + below]);
            }
        }
    }
    rows
}

fn render(
    part: Option<&Part>,
    engine: &mut TextEngine,
    width: f32,
    numbers: PageNumbers,
    definitions: &Headers,
    inside_left: Option<bool>,
    (page_wrap_rows, origin): (&[[f32; 2]], f32),
) -> Result<Rendered> {
    let Some(part) = part else {
        return Ok(Rendered::default());
    };
    let mut output = Rendered::default();
    let mut cursor = 0;
    for table in &part.tables {
        output.append(render_paragraphs(
            &part.paragraphs[cursor..table.paragraphs.start],
            engine,
            width,
            numbers,
            definitions,
            inside_left,
            (false, false),
            (page_wrap_rows, origin + output.height),
        )?);
        let geometry = table
            .autofit
            .then(|| {
                super::tables::fit_geometry(
                    table,
                    width,
                    |_| 0.,
                    |index, no_wrap, rotated| {
                        if let Some(cell) = rotated {
                            if index != cell.paragraphs.start {
                                return Ok([0.; 2]);
                            }
                            let content = engine.in_word_text_direction(
                                cell.text_direction
                                    == crate::formats::docx_tables::CellTextDirection::Vertical,
                                |engine| {
                                    render_paragraphs(
                                        &part.paragraphs[cell.paragraphs.clone()],
                                        engine,
                                        100_000.,
                                        numbers,
                                        definitions,
                                        inside_left,
                                        (true, false),
                                        (&[], 0.),
                                    )
                                },
                            )?;
                            let vertical = cell.text_direction
                                == crate::formats::docx_tables::CellTextDirection::Vertical;
                            if !content.floating.iter().any(|anchor| {
                                anchor.image.layout_in_cell
                                    && super::tables::floating_follows_cell_text(&anchor.image)
                                    && !(vertical
                                        && super::tables::vertical_cell_image_offsets(
                                            &anchor.image,
                                        )
                                        .is_some())
                            }) {
                                let width = content
                                    .floating
                                    .iter()
                                    .filter(|anchor| anchor.image.layout_in_cell)
                                    .map(|anchor| {
                                        if let Some([_, block]) =
                                            super::tables::vertical_cell_image_offsets(
                                                &anchor.image,
                                            )
                                        {
                                            anchor.vertical_reference(0.)[0]
                                                + block
                                                + anchor.image.image.bounds()[0]
                                        } else {
                                            super::tables::fixed_cell_image_width(&anchor.image)
                                        }
                                    })
                                    .fold(content.height, f32::max);
                                return Ok([width; 2]);
                            }
                            return cell
                                .paragraphs
                                .clone()
                                .try_fold([0_f32; 2], |width, index| {
                                    let [min, max] = measure_paragraph(
                                        &part.paragraphs[index],
                                        engine,
                                        numbers,
                                        definitions,
                                        no_wrap,
                                    )?;
                                    Ok([width[0].max(min), width[1].max(max)])
                                });
                        }
                        measure_paragraph(
                            &part.paragraphs[index],
                            engine,
                            numbers,
                            definitions,
                            no_wrap,
                        )
                    },
                )
            })
            .transpose()?;
        let cell_images = std::cell::RefCell::new(std::collections::BTreeMap::new());
        let mut floating = Vec::new();
        let (draws, height) = super::tables::furniture_table(
            table,
            width,
            geometry,
            engine,
            inside_left,
            |index, [x, y], _, row_top| {
                let images: Vec<PositionedImage> =
                    cell_images.borrow_mut().remove(&index).unwrap_or_default();
                for mut anchor in images {
                    anchor.character_x += x;
                    anchor.top += y + row_top;
                    anchor.line_top += y + row_top;
                    floating.push(anchor);
                }
                [Vec::new(), Vec::new()]
            },
            |engine, cell, inner, alignment| {
                let paragraphs = &part.paragraphs[cell.paragraphs.clone()];
                let blocked_rows = cell_wrap_rows(paragraphs, numbers, definitions);
                let origin = cell.margins[0] + alignment;
                let content = render_paragraphs(
                    paragraphs,
                    engine,
                    inner,
                    numbers,
                    definitions,
                    inside_left,
                    (true, cell.fit_text),
                    (&blocked_rows, origin),
                )?;
                let height = blocked_rows
                    .iter()
                    .map(|row| row[1] - origin)
                    .fold(content.height, f32::max);
                let mut local = Vec::new();
                let mut external = Vec::new();
                for anchor in content.floating {
                    if anchor.image.layout_in_cell {
                        local.push(super::tables::CellFloating {
                            image: anchor.image,
                            character_x: anchor.character_x,
                            paragraph: [anchor.top, anchor.height],
                            line: [anchor.line_top, anchor.line_height],
                        });
                    } else {
                        external.push(anchor);
                    }
                }
                cell_images
                    .borrow_mut()
                    .insert(cell.paragraphs.start, external);
                Ok((
                    content.draws,
                    height,
                    !blocked_rows.is_empty(),
                    content.line_width,
                    if cell.text_direction
                        == crate::formats::docx_tables::CellTextDirection::Clockwise
                    {
                        content.lines
                    } else {
                        Vec::new()
                    },
                    local,
                ))
            },
        )?;
        if height > 0. {
            let start = origin + output.height;
            let top = page_wrap_rows
                .iter()
                .fold(start, |position, &[top, bottom]| {
                    if position < bottom && position + height > top {
                        bottom
                    } else {
                        position
                    }
                });
            output.height += top - start;
        }
        output.append(Rendered {
            draws,
            height,
            floating,
            line_width: width,
            lines: Vec::new(),
        });
        cursor = table.paragraphs.end;
    }
    output.append(render_paragraphs(
        &part.paragraphs[cursor..],
        engine,
        width,
        numbers,
        definitions,
        inside_left,
        (false, false),
        (page_wrap_rows, origin + output.height),
    )?);
    Ok(output)
}

fn measure_paragraph(
    paragraph: &Paragraph,
    engine: &mut TextEngine,
    numbers: PageNumbers,
    definitions: &Headers,
    no_wrap: bool,
) -> Result<[f32; 2]> {
    let mut resolved = Runs::default();
    runs(
        &paragraph.spans,
        numbers,
        &definitions.number_format,
        &mut resolved,
        true,
    );
    paragraph.format.validate()?;
    if std::iter::once(&paragraph.style)
        .chain(resolved.text.iter().map(|run| &run.style))
        .any(|style| !style.size.is_finite() || !(0.1..=1000.).contains(&style.size))
    {
        return Err("Word ヘッダー/フッターの文字サイズが不正です".into());
    }
    let text: String = resolved.text.iter().map(|run| run.text.as_str()).collect();
    let has_implicit_tab =
        super::super::word_text::uses_implicit_decimal_tab(&paragraph.format, &text);
    let indent = paragraph.format.indent.points(paragraph.style.size);
    let padding = indent.left.max(0.) + indent.right.max(0.) + indent.first_line.max(0.);
    let fixed_image_width = resolved
        .floating
        .iter()
        .filter(|(image, _)| {
            image.layout_in_cell && !matches!(image.horizontal.frame, AnchorFrame::Character)
        })
        .map(|(image, _)| super::tables::fixed_cell_image_width(image))
        .fold(0., f32::max);
    let character_images: std::collections::BTreeMap<_, _> = resolved
        .floating
        .iter()
        .filter(|(image, _)| {
            image.layout_in_cell && matches!(image.horizontal.frame, AnchorFrame::Character)
        })
        .filter_map(|(image, index)| Some(((*index)?, image)))
        .collect();
    let image_edge = |index, x| {
        let image = character_images.get(&index)?;
        let width = image.image.bounds()[0];
        Some(place_axis(image.horizontal, 0., 0., 0., [x, 0.], width, true) + width)
    };
    let rich = (!resolved.rubies.is_empty() || !resolved.baseline_shifts.is_empty()).then(|| {
        let anchored_runs: std::collections::BTreeSet<_> = resolved
            .floating
            .iter()
            .filter_map(|(_, anchor)| *anchor)
            .collect();
        let mut offset = 0;
        resolved
            .text
            .iter()
            .enumerate()
            .map(|(index, run)| {
                let span = resolved.rich_span(index, offset, anchored_runs.contains(&index));
                offset += run.text.len();
                span
            })
            .collect::<Vec<_>>()
    });
    let ruby_ranges = rich.iter().flatten().filter_map(|span| {
        Some(span.range.start..span.range.start + span.ruby.as_ref()?.base_bytes)
    });
    let widths = super::tables::intrinsic_widths(
        &text,
        &paragraph.format,
        no_wrap,
        padding,
        ruby_ranges,
        |range| {
            let full = range.start == 0 && range.end == text.len();
            let implicit_tab = full && has_implicit_tab;
            let width = if let Some(rich) = &rich {
                let sliced;
                let spans = if full {
                    rich.as_slice()
                } else {
                    sliced = super::super::word_text::slice_with_ruby(rich, &text, range.clone());
                    &sliced
                };
                let (_, _, width, lines) = engine.shape_rich_lines(
                    &text[range.clone()],
                    &paragraph.style,
                    spans,
                    0.,
                    0.,
                    100_000.,
                    Some(cosmic_text::Align::Left),
                    &paragraph.format,
                    super::super::word_text::LineDistribution::Natural,
                    Some(super::super::word_text::WordTabs {
                        first_indent: 0.,
                        interval: definitions.tab_interval,
                        character_grid: None,
                        word_decimal: true,
                        implicit_decimal: implicit_tab,
                    }),
                );
                lines
                    .into_iter()
                    .flat_map(|line| line.anchors)
                    .filter_map(|(offset, x)| {
                        let index =
                            rich.partition_point(|span| span.range.end <= range.start + offset);
                        image_edge(index, x)
                    })
                    .fold(width, f32::max)
            } else {
                let mut spans = Vec::new();
                if implicit_tab {
                    spans.push(crate::header_footer::Run {
                        text: "\t".into(),
                        style: paragraph.style.clone(),
                        script: 0,
                        shadow: false,
                        outline: false,
                    });
                }
                let mut images = std::collections::BTreeMap::new();
                let mut anchors = std::collections::BTreeMap::new();
                let mut anchor_indices = Vec::new();
                let mut offset = 0;
                for (index, run) in resolved.text.iter().enumerate() {
                    let end = offset + run.text.len();
                    let from = offset.max(range.start);
                    let to = end.min(range.end);
                    if from < to {
                        if character_images.contains_key(&index) {
                            anchors.insert(spans.len(), None);
                            anchor_indices.push((spans.len(), index));
                        }
                        if let Some(image) = resolved.inline.get(&index) {
                            images.insert(spans.len(), image.clone());
                        }
                        spans.push(crate::header_footer::Run {
                            text: run.text[from - offset..to - offset].into(),
                            style: run.style.clone(),
                            script: run.script,
                            shadow: false,
                            outline: false,
                        });
                    }
                    if end >= range.end {
                        break;
                    }
                    offset = end;
                }
                let (_, _, width, _) = crate::header_footer::render_wrapped(
                    engine,
                    &spans,
                    100_000.,
                    cosmic_text::Align::Left,
                    crate::header_footer::WrappedLines {
                        fit_text: false,
                        first_indent: 0.,
                        right_to_left: paragraph.format.word_right_to_left,
                        spacing: paragraph.format.line,
                        tabs: crate::header_footer::TabStops {
                            wrap: super::super::word_text::word_wrap_mode(&paragraph.format),
                            custom: &paragraph.format.tabs,
                            interval: definitions.tab_interval,
                            hanging: false,
                            relax_kinsoku: paragraph.format.kinsoku == Some(false),
                            break_latin_words: paragraph.format.word_wrap == Some(false),
                            word_decimal: true,
                        },
                        expand_soft_break: false,
                        blocked_rows: &[],
                        minimum_height: paragraph.format.line_height(paragraph.style.size),
                    },
                    &images,
                    &mut anchors,
                );
                anchor_indices
                    .into_iter()
                    .filter_map(|(rendered, original)| image_edge(original, anchors[&rendered]?.x))
                    .fold(width, f32::max)
            };
            Ok(width)
        },
    )?;
    Ok(widths.map(|width| width.max(fixed_image_width)))
}

impl Rendered {
    fn append(&mut self, part: Self) {
        let y = self.height;
        self.draws.extend(
            part.draws
                .into_iter()
                .map(|draw| transform_draw(draw, 1., 0., y)),
        );
        self.floating
            .extend(part.floating.into_iter().map(|mut image| {
                image.top += y;
                image.line_top += y;
                image
            }));
        self.height += part.height;
    }
}

#[test]
fn header_table_auto_width_accounts_for_implicit_decimal_tab() {
    let style = Style {
        wrap: true,
        ..Default::default()
    };
    let paragraph = Paragraph {
        spans: vec![Span {
            value: Value::Text("12kg".into()),
            style: style.clone(),
            script: 0,
            baseline_shift: 0.,
            horizontal_in_vertical: None,
            decorations: None,
        }],
        format: ParagraphFormat {
            tabs: vec![TabStop {
                position: 80.,
                alignment: TabAlignment::Decimal,
                leader: None,
            }],
            ..Default::default()
        },
        style,
    };
    let mut engine = TextEngine::default();
    let numbers = PageNumbers {
        page: 1,
        total: 1,
        section: 1,
    };
    let definitions = Headers {
        tab_interval: 36.,
        ..Default::default()
    };
    let [minimum, preferred] =
        measure_paragraph(&paragraph, &mut engine, numbers, &definitions, true).unwrap();
    assert!(preferred > 80.);
    assert_eq!(minimum, preferred);
    let rendered = render_paragraphs(
        &[paragraph],
        &mut engine,
        preferred + 0.1,
        numbers,
        &definitions,
        None,
        (true, false),
        (&[], 0.),
    )
    .unwrap();
    assert!((rendered.line_width - preferred).abs() < 0.05);
    let unit = rendered
        .draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "k" => Some(glyph.x),
            _ => None,
        })
        .unwrap();
    assert!((unit - 80.).abs() < 0.05);
}

#[test]
fn header_table_autofit_reserves_width_for_side_ruby() {
    use crate::formats::word_runs::{Ruby, RubyAlignment};
    let style = Style::default();
    let base = Span {
        value: Value::Text("東京".into()),
        style: style.clone(),
        script: 0,
        baseline_shift: 0.,
        horizontal_in_vertical: None,
        decorations: None,
    };
    let with_ruby = |alignment| Paragraph {
        spans: vec![Span {
            value: Value::Ruby(
                vec![base.clone()],
                Box::new(Ruby {
                    reflow_breaks: None,
                    reading_styles: vec![],
                    base_bytes: "東京".len(),
                    reading: "とうきょう".into(),
                    size: Some(8.),
                    style: None,
                    gap: 0.,
                    alignment,
                }),
            ),
            ..base.clone()
        }],
        format: ParagraphFormat::default(),
        style: style.clone(),
    };
    let mut engine = TextEngine::default();
    let numbers = PageNumbers {
        page: 1,
        total: 1,
        section: 1,
    };
    let definitions = Headers {
        tab_interval: 36.,
        ..Default::default()
    };
    let centered = with_ruby(RubyAlignment::Center);
    let side = with_ruby(RubyAlignment::RightVertical);
    let centered_widths =
        measure_paragraph(&centered, &mut engine, numbers, &definitions, false).unwrap();
    let [minimum, preferred] =
        measure_paragraph(&side, &mut engine, numbers, &definitions, false).unwrap();
    assert!(
        minimum > centered_widths[0] + 8.,
        "{minimum} {centered_widths:?}"
    );
    assert!((minimum - preferred).abs() < 0.05);
    let rendered = render_paragraphs(
        &[side],
        &mut engine,
        preferred + 0.1,
        numbers,
        &definitions,
        None,
        (true, false),
        (&[], 0.),
    )
    .unwrap();
    assert!((rendered.line_width - preferred).abs() < 0.05);
}

#[test]
fn header_draws_a_discretionary_hyphen_only_at_a_wrap() {
    let style = Style {
        size: 12.,
        wrap: true,
        ..Default::default()
    };
    let paragraph = Paragraph {
        spans: vec![Span {
            value: Value::Text("Start counter\u{ad}productive".into()),
            style: style.clone(),
            script: 0,
            baseline_shift: 0.,
            horizontal_in_vertical: None,
            decorations: None,
        }],
        format: Default::default(),
        style,
    };
    let mut engine = TextEngine::default();
    let mut hyphen_advance = |width| {
        render_paragraphs(
            std::slice::from_ref(&paragraph),
            &mut engine,
            width,
            PageNumbers {
                page: 1,
                total: 1,
                section: 1,
            },
            &Headers {
                tab_interval: 36.,
                ..Default::default()
            },
            None,
            (false, false),
            (&[], 0.),
        )
        .unwrap()
        .draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "\u{ad}" => Some(glyph.advance),
            _ => None,
        })
        .unwrap_or(0.)
    };
    assert_eq!(hyphen_advance(300.), 0.);
    assert!((70..110).any(|width| hyphen_advance(width as f32) > 0.));
}

#[test]
fn header_table_ruby_keeps_spacing_when_manual_break_is_justified() {
    use crate::formats::word_runs::{Ruby, RubyAlignment};
    let style = Style {
        wrap: true,
        ..Default::default()
    };
    let text = |value: &str| Span {
        value: Value::Text(value.into()),
        style: style.clone(),
        script: 0,
        baseline_shift: 0.,
        horizontal_in_vertical: None,
        decorations: None,
    };
    let paragraph = Paragraph {
        spans: vec![
            text("甲"),
            Span {
                value: Value::Ruby(
                    vec![text("東京")],
                    Box::new(Ruby {
                        reflow_breaks: None,
                        reading_styles: vec![],
                        base_bytes: "東京".len(),
                        reading: "とうきょう".into(),
                        size: Some(5.),
                        style: None,
                        gap: 0.,
                        alignment: RubyAlignment::Center,
                    }),
                ),
                style: style.clone(),
                script: 0,
                baseline_shift: 0.,
                horizontal_in_vertical: None,
                decorations: None,
            },
            text("乙\n丙"),
        ],
        format: ParagraphFormat {
            alignment: ParagraphAlignment::Justify,
            ..Default::default()
        },
        style,
    };
    let mut engine = TextEngine::default();
    let mut positions = |ragged| {
        let settings = Headers {
            tab_interval: 36.,
            keep_soft_break_ragged: ragged,
            ..Default::default()
        };
        let result = render_paragraphs(
            std::slice::from_ref(&paragraph),
            &mut engine,
            180.,
            PageNumbers {
                page: 1,
                total: 1,
                section: 1,
            },
            &settings,
            None,
            (true, false),
            (&[], 0.),
        )
        .unwrap();
        ["東", "京", "乙", "丙"].map(|character| {
            result
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == character => Some(glyph.x),
                    _ => None,
                })
                .unwrap()
        })
    };
    let plain = positions(true);
    let justified = positions(false);
    assert!((plain[1] - plain[0] - (justified[1] - justified[0])).abs() < 0.01);
    assert!(justified[2] > plain[2] + 30.);
    assert_eq!(plain[3], justified[3]);
}

#[test]
fn japanese_header_preserves_image_anchors_during_justification_and_autofit() {
    let style = Style {
        wrap: true,
        ..Default::default()
    };
    let run = |value, style: &Style| Span {
        value,
        style: style.clone(),
        script: 0,
        baseline_shift: 0.,
        horizontal_in_vertical: None,
        decorations: None,
    };
    let image = FloatingImage {
        image: crate::header_footer::InlineImage {
            width: 1.,
            height: 1.,
            rotation: 0.,
            effect_padding: [0.; 4],
            image: std::sync::Arc::new(crate::pictures::RasterImage {
                width: 1,
                height: 1,
                pixels: vec![0, 0, 0, 255],
            }),
        },
        horizontal: AxisAnchor {
            frame: AnchorFrame::Character,
            position: AnchorPosition::Offset(0.),
        },
        horizontal_column: false,
        vertical: AxisAnchor {
            frame: AnchorFrame::Line,
            position: AnchorPosition::Offset(0.),
        },
        behind: false,
        layer: 0,
        layout_in_cell: false,
        wrap_distances: None,
    };
    let mut paragraph = Paragraph {
        spans: vec![
            run(Value::Text("甲乙".into()), &style),
            run(Value::Floating(image), &style),
            run(Value::Text("丙丁".into()), &style),
            run(
                Value::Text("天".into()),
                &Style {
                    size: 75.,
                    ..style.clone()
                },
            ),
        ],
        format: ParagraphFormat::default(),
        style,
    };
    let mut engine = TextEngine::default();
    let mut positions = |alignment| {
        paragraph.format.alignment = alignment;
        let rendered = render_paragraphs(
            std::slice::from_ref(&paragraph),
            &mut engine,
            85.,
            PageNumbers {
                page: 1,
                total: 1,
                section: 1,
            },
            &Headers {
                tab_interval: 36.,
                ..Default::default()
            },
            None,
            (false, false),
            (&[], 0.),
        )
        .unwrap();
        let glyph = |ch| {
            rendered
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == ch => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        let character = glyph("丙");
        assert!(glyph("天").y > character.y);
        [rendered.floating[0].character_x, character.x]
    };
    let plain = positions(ParagraphAlignment::Left);
    let justified = positions(ParagraphAlignment::Justify);
    assert!(justified[1] > plain[1] + 10., "{plain:?} {justified:?}");
    assert!(
        ((justified[0] - plain[0]) - (justified[1] - plain[1])).abs() < 0.01,
        "{plain:?} {justified:?}"
    );
    paragraph.spans[0].value = Value::Text("甲乙".repeat(8));
    let Value::Floating(image) = &mut paragraph.spans[1].value else {
        unreachable!()
    };
    image.layout_in_cell = true;
    image.horizontal.position = AnchorPosition::Offset(17.);
    paragraph.spans.pop();
    let [minimum, preferred] = measure_paragraph(
        &paragraph,
        &mut engine,
        PageNumbers {
            page: 1,
            total: 1,
            section: 1,
        },
        &Headers {
            tab_interval: 36.,
            ..Default::default()
        },
        false,
    )
    .unwrap();
    assert!(
        minimum >= 18. && preferred - minimum > 80.,
        "{minimum} {preferred}"
    );
}

#[allow(clippy::too_many_arguments)]
fn render_paragraphs(
    paragraphs: &[Paragraph],
    engine: &mut TextEngine,
    width: f32,
    numbers: PageNumbers,
    definitions: &Headers,
    inside_left: Option<bool>,
    (in_table, fit_first): (bool, bool),
    (page_wrap_rows, origin): (&[[f32; 2]], f32),
) -> Result<Rendered> {
    let mut output = Vec::new();
    let mut positioned_lines = Vec::new();
    let mut floating = Vec::new();
    let mut y = 0.;
    let mut line_width = 0_f32;
    let mut after: f32 = 0.;
    let mut previous = None;
    for (index, paragraph) in paragraphs.iter().enumerate() {
        paragraph.format.validate()?;
        if !paragraph.style.size.is_finite() || !(0.1..=1000.).contains(&paragraph.style.size) {
            return Err("Word header/footer font size is invalid".into());
        }
        let mut spans = Runs::default();
        runs(
            &paragraph.spans,
            numbers,
            &definitions.number_format,
            &mut spans,
            true,
        );
        let fit_text =
            fit_first && index == 0 && spans.inline.is_empty() && spans.floating.is_empty();
        for run in &spans.text {
            if !run.style.size.is_finite() || !(0.1..=1000.).contains(&run.style.size) {
                return Err("Word ヘッダー/フッターの文字サイズが不正です".into());
            }
        }
        let indent = paragraph.format.indent.points(paragraph.style.size);
        let available = width - indent.left - indent.right;
        if !available.is_finite() || available < 1. {
            return Err("Word ヘッダー/フッターのインデントが本文幅を超えています".into());
        }
        if available - indent.first_line < 1. {
            return Err("Word ヘッダー/フッターの先頭行インデントが本文幅を超えています".into());
        }
        let align = if fit_text {
            cosmic_text::Align::Left
        } else {
            match paragraph.format.alignment {
                ParagraphAlignment::Center => cosmic_text::Align::Center,
                ParagraphAlignment::Right => cosmic_text::Align::Right,
                ParagraphAlignment::Justify => cosmic_text::Align::Justified,
                ParagraphAlignment::Left | ParagraphAlignment::Distributed => {
                    cosmic_text::Align::Left
                }
            }
        };
        let before = paragraph
            .format
            .before_points(paragraph.style.size, definitions.fixed_auto_spacing);
        let discount = if in_table && definitions.allow_same_style_spacing_in_tables {
            0.
        } else {
            previous.map_or(0., |previous| {
                contextual_spacing_discount(previous, &paragraph.format, after, before)
            })
        };
        let gap = (after.max(before) - discount).max(0.);
        y += gap;
        let mut anchors = spans
            .floating
            .iter()
            .filter_map(|(_, index)| index.map(|i| (i, None)))
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut blocked_rows: Vec<_> = spans
            .floating
            .iter()
            .filter_map(|(image, _)| {
                let [above, below] = image.wrap_distances?;
                if !matches!(image.vertical.frame, AnchorFrame::Paragraph) {
                    return None;
                }
                let AnchorPosition::Offset(offset) = image.vertical.position else {
                    return None;
                };
                let visual_height = image.image.bounds()[1];
                // Cell placement already treats offsets as relative to the rotated bounds.
                let top = if image.layout_in_cell && in_table {
                    offset
                } else {
                    offset + (image.image.height - visual_height) / 2.
                };
                Some([top - above, top + visual_height + below])
            })
            .collect();
        let local_bottom = blocked_rows.iter().map(|row| row[1]).fold(0., f32::max);
        let page_y = origin + y;
        blocked_rows.extend(page_wrap_rows.iter().filter_map(|&[top, bottom]| {
            (bottom > page_y).then_some([top - page_y, bottom - page_y])
        }));
        blocked_rows.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let justify_anchored_text = align == cosmic_text::Align::Justified
            && !anchors.is_empty()
            && spans.text.iter().any(|run| {
                run.text.chars().any(super::super::word_text::is_cjk)
                    || (!definitions.keep_soft_break_ragged && run.text.contains(['\r', '\n']))
            });
        let implicit_decimal = in_table
            && matches!(
                paragraph.format.tabs.as_slice(),
                [TabStop {
                    alignment: TabAlignment::Decimal,
                    ..
                }]
            );
        let distributed = paragraph.format.alignment == ParagraphAlignment::Distributed;
        let (draws, height, measured_width, lines) = if distributed
            || spans.text.iter().any(|run| run.text.contains('\u{ad}'))
            || !spans.rubies.is_empty()
            || !spans.horizontal_in_vertical.is_empty()
            || !spans.decorations.is_empty()
            || !spans.baseline_shifts.is_empty()
            || justify_anchored_text
            || implicit_decimal
        {
            let mut text = String::new();
            let mut anchor_offsets = std::collections::BTreeMap::new();
            let rich = spans
                .text
                .iter()
                .enumerate()
                .map(|(index, run)| {
                    let start = text.len();
                    let anchor = anchors.contains_key(&index);
                    if anchor {
                        anchor_offsets.insert(start, index);
                    }
                    text.push_str(&run.text);
                    spans.rich_span(index, start, anchor)
                })
                .collect::<Vec<_>>();
            let mut style = paragraph.style.clone();
            if fit_text {
                style.wrap = false;
            }
            let (mut draws, height, mut width, mut lines) = engine.shape_rich_lines(
                &text,
                &style,
                &rich,
                0.,
                0.,
                available,
                Some(align),
                &paragraph.format,
                if fit_text || distributed {
                    super::super::word_text::LineDistribution::Distributed
                } else if align == cosmic_text::Align::Justified {
                    super::super::word_text::LineDistribution::WordJustify {
                        expand_soft_break: !definitions.keep_soft_break_ragged,
                    }
                } else {
                    super::super::word_text::LineDistribution::Natural
                },
                Some(super::super::word_text::WordTabs {
                    first_indent: indent.first_line,
                    interval: definitions.tab_interval,
                    character_grid: None,
                    word_decimal: true,
                    implicit_decimal,
                }),
            );
            if fit_text {
                draws = super::fit_table_text_lines(
                    draws,
                    &mut lines,
                    0.,
                    available,
                    (indent.first_line, paragraph.format.word_right_to_left),
                );
                width = lines.iter().map(|line| line.width).fold(0., f32::max);
            }
            let mut displacement = 0.;
            let mut positioned = Vec::new();
            for line in lines {
                let mut top = line.top + displacement;
                for &[blocked_top, blocked_bottom] in &blocked_rows {
                    if top < blocked_bottom && top + line.height > blocked_top {
                        displacement += blocked_bottom - top;
                        top = blocked_bottom;
                    }
                }
                if displacement != 0. {
                    for draw in &mut draws[line.range.clone()] {
                        *draw = transform_draw(
                            std::mem::replace(draw, Draw::EndClip),
                            1.,
                            0.,
                            displacement,
                        );
                    }
                }
                positioned.push(crate::header_footer::TextLine {
                    range: line.range,
                    top,
                    bottom: top + line.height,
                });
                for (offset, x) in line.anchors {
                    if let Some(index) = anchor_offsets.get(&offset) {
                        anchors.entry(*index).and_modify(|location| {
                            location.get_or_insert(crate::header_footer::AnchorLocation {
                                x,
                                line_top: top,
                                line_height: line.height,
                            });
                        });
                    }
                }
            }
            (draws, height + displacement, width, positioned)
        } else {
            crate::header_footer::render_wrapped(
                engine,
                &spans.text,
                available,
                align,
                crate::header_footer::WrappedLines {
                    fit_text,
                    first_indent: indent.first_line,
                    right_to_left: paragraph.format.word_right_to_left,
                    spacing: paragraph.format.line,
                    tabs: crate::header_footer::TabStops {
                        wrap: super::super::word_text::word_wrap_mode(&paragraph.format),
                        custom: &paragraph.format.tabs,
                        interval: definitions.tab_interval,
                        hanging: indent.first_line < 0.,
                        relax_kinsoku: paragraph.format.kinsoku == Some(false),
                        break_latin_words: paragraph.format.word_wrap == Some(false),
                        word_decimal: true,
                    },
                    expand_soft_break: !definitions.keep_soft_break_ragged,
                    blocked_rows: &blocked_rows,
                    minimum_height: paragraph.format.line_height(paragraph.style.size),
                },
                &spans.inline,
                &mut anchors,
            )
        };
        let paragraph_height = height.max(local_bottom);
        line_width = line_width.max(measured_width);
        floating.extend(spans.floating.into_iter().map(|(image, index)| {
            let anchor = index.and_then(|i| anchors.get(&i).copied().flatten());
            PositionedImage {
                image,
                top: y,
                height,
                character_x: indent.left + anchor.map_or(0., |anchor| anchor.x),
                line_top: y + anchor.map_or(0., |anchor| anchor.line_top),
                line_height: anchor.map_or(height, |anchor| anchor.line_height),
            }
        }));
        let decoration_start = output.len();
        let fill = crate::formats::docx_tables::Shading {
            background: paragraph.format.word_shading,
            pattern: paragraph.format.word_shading_pattern,
        };
        if fill.background.is_some() || fill.pattern.is_some() {
            tables::shade(
                &mut output,
                [indent.left, y, available, height],
                [0., 0.],
                1.25_f32.max(available / 96.),
                fill,
            );
        }
        if let Some(borders) = &paragraph.format.word_borders {
            let joins = |neighbor: &Paragraph| {
                neighbor.format.word_borders.as_ref() == Some(borders)
                    && neighbor.format.indent.points(neighbor.style.size) == indent
            };
            let joined_before = index.checked_sub(1).is_some_and(|i| joins(&paragraphs[i]));
            let joined_after = paragraphs.get(index + 1).is_some_and(joins);
            ParagraphBorderFragment {
                borders: borders.clone(),
                indent,
                top: !joined_before,
                bottom: !joined_after,
                between: joined_after,
                joined_before,
            }
            .draw(
                &mut output,
                [0., y, width, height],
                true,
                true,
                gap,
                inside_left,
            );
        }
        let draw_start = output.len();
        if draw_start > decoration_start {
            positioned_lines.push(crate::header_footer::TextLine {
                range: decoration_start..draw_start,
                top: y,
                bottom: y + height,
            });
        }
        let unassigned = lines.last().map_or(0, |line| line.range.end);
        positioned_lines.extend(
            lines
                .into_iter()
                .map(|line| crate::header_footer::TextLine {
                    range: draw_start + line.range.start..draw_start + line.range.end,
                    top: y + line.top,
                    bottom: y + line.bottom,
                }),
        );
        if unassigned < draws.len() {
            positioned_lines.push(crate::header_footer::TextLine {
                range: draw_start + unassigned..draw_start + draws.len(),
                top: y,
                bottom: y + height,
            });
        }
        output.extend(
            draws
                .into_iter()
                .map(|d| transform_draw(d, 1., indent.left, y)),
        );
        y += paragraph_height;
        after =
            paragraph
                .format
                .after_points(paragraph.style.size, 0., definitions.fixed_auto_spacing);
        previous = Some(&paragraph.format);
    }
    Ok(Rendered {
        draws: output,
        lines: positioned_lines,
        floating,
        height: y + after,
        line_width,
    })
}
