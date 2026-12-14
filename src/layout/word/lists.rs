//! Word list counters span paragraphs, tables, sections and page boundaries.
use super::*;
use crate::formats::Element;
use std::collections::HashMap;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn val<'a>(node: &'a Element, name: &str) -> Option<&'a str> {
    node.child_ns(name, W)?.attr("w:val")
}

#[derive(Clone, Copy, Default)]
struct Level<'a> {
    base: Option<&'a Element>,
    custom: Option<&'a Element>,
    start: Option<u64>,
}

impl<'a> Level<'a> {
    fn child(self, name: &str) -> Option<&'a Element> {
        self.custom.and_then(|e| e.child_ns(name, W))
            .or_else(|| self.base?.child_ns(name, W))
    }

    fn value(self, name: &str) -> Option<&'a str> {
        self.child(name)?.attr("w:val")
    }

    fn initial(self) -> u64 {
        self.start.or_else(|| self.value("start")?.parse().ok()).unwrap_or(1)
    }

    fn kind(self) -> &'a str {
        self.value("numFmt").unwrap_or("decimal")
    }
}

#[derive(Default)]
struct List<'a> {
    levels: [Level<'a>; 9],
    counters: [Option<u64>; 9],
}

impl List<'_> {
    fn next(&mut self, index: usize) -> String {
        let level = self.levels[index];
        let current = &mut self.counters[index];
        *current = Some(current.map_or_else(|| level.initial(), |n| n.saturating_add(1)));
        for deeper in index + 1..9 {
            let restart = self.levels[deeper].value("lvlRestart")
                .and_then(|s| s.parse::<usize>().ok()).filter(|n| *n <= deeper).unwrap_or(deeper);
            if index < restart {
                self.counters[deeper] = None;
            }
        }
        let pattern = level.value("lvlText");
        match level.kind() {
            "none" => return String::new(),
            "bullet" => return match pattern.unwrap_or("•") {
                "\u{f0b7}" => "•",
                "\u{f0a7}" => "▪",
                "\u{f0d8}" => "➢",
                "\u{f0fc}" => "✓",
                other => other,
            }.chars().take(256).collect(),
            _ => {}
        }
        let legal = level.child("isLgl").is_some_and(|e| !matches!(e.attr("w:val"), Some("0" | "false" | "off")));
        let default = format!("%{}.", index + 1);
        let mut chars = pattern.unwrap_or(&default).chars().take(256).peekable();
        let mut label = String::new();
        while let Some(ch) = chars.next() {
            if ch == '%' && let Some(n @ '1'..='9') = chars.peek().copied() {
                chars.next();
                let parent = n as usize - '1' as usize;
                if parent <= index {
                    let def = self.levels[parent];
                    let value = self.counters[parent].unwrap_or_else(|| def.initial());
                    let kind = if legal { "decimal" } else { def.kind() };
                    let number = if kind == "decimalZero" {
                        format!("{value:02}")
                    } else {
                        headers::number(value, kind).unwrap_or_else(|| value.to_string())
                    };
                    label.push_str(&number);
                }
            } else {
                label.push(ch);
            }
        }
        label
    }
}

fn counter<'a>(root: &'a Element) -> impl FnMut(Option<(u32, u8)>) -> Option<(String, Level<'a>, u8)> {
    let mut definitions = HashMap::new();
    let mut instances = HashMap::new();
    for element in root.elements().filter(|e| e.namespace_uri() == Some(W)) {
        let (target, attr) = match element.local() {
            "abstractNum" => (&mut definitions, "w:abstractNumId"),
            "num" => (&mut instances, "w:numId"),
            _ => continue,
        };
        if let Some(id) = element.attr(attr).and_then(|s| s.parse::<u32>().ok()) {
            target.insert(id, element);
        }
    }
    let mut lists = HashMap::new();
    move |numbering| {
        let (id, depth) = numbering?;
        let instance = instances.get(&id)?;
        let base = definitions.get(&val(instance, "abstractNumId")?.parse::<u32>().ok()?)?;
        let list = lists.entry(id).or_insert_with(|| {
            let mut list = List::default();
            for (node, tag) in [(base, "lvl"), (instance, "lvlOverride")] {
                for entry in node.elements().filter(|e| e.namespace_uri() == Some(W) && e.local() == tag) {
                    let Some(level) = entry.attr("w:ilvl").and_then(|v| v.parse::<usize>().ok())
                        .and_then(|i| list.levels.get_mut(i)) else { continue };
                    if tag == "lvl" {
                        level.base = Some(entry);
                    } else {
                        level.custom = entry.child_ns("lvl", W);
                        level.start = val(entry, "startOverride").and_then(|v| v.parse().ok());
                    }
                }
            }
            list
        });
        let index = usize::from(depth);
        let level = *list.levels.get(index)?;
        if level.base.is_none() && level.custom.is_none() { return None; }
        Some((list.next(index), level, depth))
    }
}

pub(crate) fn editor_labels(doc: &crate::model::Document, paragraphs: &[Paragraph]) -> Vec<Option<String>> {
    if !paragraphs.iter().any(|p| p.format.word_numbering.is_some()) {
        return Vec::new();
    }
    let Some(root) = crate::formats::word_package(doc)
        .and_then(|package| crate::formats::docx::numbering_root(&package).ok().flatten())
    else { return Vec::new() };
    let mut next = counter(&root);
    paragraphs.iter().map(|p| next(p.format.word_numbering)
        .map(|item| item.0).filter(|s| !s.is_empty())).collect()
}

pub(super) fn prepare(root: &Element, paragraphs: &mut [Paragraph]) {
    let mut next = counter(root);
    for paragraph in paragraphs {
        let Some((marker, level, depth)) = next(paragraph.format.word_numbering) else { continue };
        let indent = &mut paragraph.format.indent;
        let ind = level.child("pPr").and_then(|p| p.child_ns("ind", W));
        let length = |attr| ind?.attr(attr)?.parse::<f32>().ok()
            .filter(|v| v.is_finite()).map(|v| v / 20.);
        if indent.left == 0. && indent.left_chars.is_none() {
            indent.left = length("w:start").or_else(|| length("w:left")).unwrap_or(18. * (1. + depth as f32));
        }
        if marker.is_empty() { continue; }
        let hanging = if indent.first_line < 0. {
            -indent.first_line
        } else {
            length("w:hanging").unwrap_or(18.)
        };
        indent.first_line = 0.;
        indent.first_line_chars = None;
        paragraph.format.word_list_marker = Some((marker, hanging.max(0.)));
    }
}

pub(super) fn draw_marker(
    engine: &mut TextEngine, paragraph: &Paragraph, margin: f32,
    draws: &mut Vec<Draw>, lines: &mut [ShapedLine],
) {
    let Some((label, hanging)) = &paragraph.format.word_list_marker else { return };
    let Some(first) = lines.first() else { return };
    let mut style = paragraph.style.clone();
    style.wrap = false;
    let (mut marker, _, _, _) = engine.shape_word_lines(
        label, &style, &[], 0., 0., 4096., None, &ParagraphFormat::default(),
    );
    let baseline = |items: &[Draw]| items.iter().find_map(|draw| match draw {
        Draw::Glyph(g) => Some(g.y),
        _ => None,
    });
    let Some(y) = baseline(&marker) else { return };
    let dy = baseline(&draws[first.range.clone()]).unwrap_or(y + first.top) - y;
    let end = marker.iter().filter_map(|d| match d {
        Draw::Glyph(g) => Some(g.x + g.advance),
        _ => None,
    }).fold(0f32, f32::max);
    let left = margin + paragraph.format.indent.points(style.size).left;
    let x = left - hanging.max(end + style.size * 0.25);
    marker.retain_mut(|d| match d {
        Draw::Glyph(g) => { g.x += x; g.y += dy; true }
        _ => false,
    });
    let count = marker.len();
    draws.splice(first.range.start..first.range.start, marker);
    for (index, line) in lines.iter_mut().enumerate() {
        if index > 0 { line.range.start += count; }
        line.range.end += count;
    }
}

#[test]
fn list_instances_advance_independently_and_respect_restart_and_override() {
    let mut package = crate::formats::Package::default();
    package.parts.insert("word/numbering.xml".into(), format!(r#"
        <w:numbering xmlns:w="{W}">
          <w:abstractNum w:abstractNumId="2">
            <w:lvl w:ilvl="0"><w:numFmt w:val="upperRoman"/><w:lvlText w:val="%1."/></w:lvl>
            <w:lvl w:ilvl="1"><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%1.%2"/><w:lvlRestart w:val="0"/></w:lvl>
            <w:lvl w:ilvl="2"><w:numFmt w:val="decimalZero"/><w:lvlText w:val="%1.%2.%3"/><w:isLgl/></w:lvl>
          </w:abstractNum>
          <w:num w:numId="1"><w:abstractNumId w:val="2"/></w:num>
          <w:num w:numId="2"><w:abstractNumId w:val="2"/>
            <w:lvlOverride w:ilvl="0"><w:startOverride w:val="5"/></w:lvlOverride>
          </w:num>
        </w:numbering>"#).into_bytes());
    let root = docx::numbering_root(&package).unwrap().unwrap();
    let mut paragraphs = [(1,0),(1,1),(1,2),(2,0),(1,0),(1,1),(1,2),(2,0),(7,0)]
        .map(|key| Paragraph {
            format: ParagraphFormat { word_numbering: Some(key), ..Default::default() },
            text: "本文".into(),
            style: Style::default(),
            page_break_before: false,
        });
    prepare(&root, &mut paragraphs);
    let labels = paragraphs.each_ref().map(|p| p.format.word_list_marker.as_ref().map(|v| v.0.as_str()).unwrap_or(""));
    assert_eq!(labels, ["I.", "I.a", "1.1.1", "V.", "II.", "II.b", "2.2.1", "VI.", ""]);
    assert!(paragraphs.iter().all(|p| p.text == "本文"));
}

#[test]
fn marker_uses_hanging_space_without_changing_text_offsets_on_wrapped_lines() {
    let mut paragraph = Paragraph {
        text: "First line\nSecond line".into(),
        style: Style::default(),
        format: ParagraphFormat::default(),
        page_break_before: false,
    };
    paragraph.format.indent.left = 36.;
    let mut engine = TextEngine::default();
    let shape = |engine: &mut TextEngine, p: &Paragraph, first| {
        shape_segment(engine, &p.text, &[], p, 54., 400., first,
            (36., None, None, false, false)).unwrap()
    };
    let (_, original) = shape(&mut engine, &paragraph, true);
    paragraph.format.word_list_marker = Some(("3.".into(), 24.));
    let (draws, lines) = shape(&mut engine, &paragraph, true);
    assert_eq!(lines.len(), 2);
    let text = |items: &[Draw]| items.iter().filter_map(|d| match d {
        Draw::Glyph(g) => Some(g.unicode.as_str()),
        _ => None,
    }).collect::<String>();
    for (line, prior) in lines.iter().zip(&original) {
        assert_eq!(line.source_start, prior.source_start);
        assert_eq!(line.anchors, prior.anchors);
    }
    assert_eq!(text(&draws[lines[0].range.clone()]), "3.First line");
    assert_eq!(text(&draws[lines[1].range.clone()]), "Second line");
    let glyph = |s: &str| draws.iter().find_map(|d| match d {
        Draw::Glyph(g) if g.unicode == s => Some((g.x, g.y)),
        _ => None,
    }).unwrap();
    let label = glyph("3");
    let body = glyph("F");
    assert!(label.0 < body.0 && (label.1 - body.1).abs() < 0.01);
    let (continuation, _) = shape(&mut engine, &paragraph, false);
    assert!(!text(&continuation).contains("3."));
}
