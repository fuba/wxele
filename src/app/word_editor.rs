use crate::text_search::Search;
use crate::{Result, formats::word_runs, model::*};
use iced::widget::text_editor::{self, Cursor, Position};
use iced::{
    Color, Font, Theme,
    advanced::text::{Highlighter, highlighter::Format},
};
use std::{ops::Range, sync::Arc};

impl super::App {
    fn list_key(&self, key: iced::keyboard::key::Named, shift: bool)
        -> Option<crate::formats::docx::lists::Action>
    {
        use crate::formats::docx::lists::Action::*;
        use iced::keyboard::key::Named;
        if self.doc().read_only || !matches!(key, Named::Tab | Named::Enter | Named::Backspace)
            || (shift && key != Named::Tab)
        {
            return None;
        }
        let Content::Text(paragraphs) = &self.doc().content else { return None };
        let cursor = self.editor.cursor();
        if cursor.selection.is_some_and(|anchor| anchor != cursor.position) {
            if key != Named::Tab { return None; }
            let selected = paragraphs.get(self.document_paragraph_range()?)?;
            return selected.iter().all(|p| p.format.word_numbering.is_some())
                .then_some(if shift { Promote } else { Demote });
        }
        if cursor.position.column != 0 { return None; }
        // A soft break starts a visual line, not a new list item.
        let (index, 0) = self.document_paragraph_position()? else { return None };
        let paragraph = paragraphs.get(index)?;
        let (_, level) = paragraph.format.word_numbering?;
        match key {
            Named::Tab => Some(if shift { Promote } else { Demote }),
            Named::Enter if !paragraph.text.is_empty() => None,
            Named::Enter | Named::Backspace => Some(if level == 0 { Clear } else { Promote }),
            _ => None,
        }
    }
}

pub(super) fn binding(app: &super::App, event: text_editor::KeyPress) -> Option<text_editor::Binding<super::Message>> {
    use crate::ui_abi::WordShortcut as W;
    use iced::keyboard::{Key, Modifiers, key::Named};
    use super::Message;
    if matches!(event.status, text_editor::Status::Focused { .. })
        && (event.modifiers.is_empty() || event.modifiers == Modifiers::SHIFT)
        && let Key::Named(key) = event.key.as_ref()
        && let Some(action) = app.list_key(key, event.modifiers.shift())
    {
        return Some(text_editor::Binding::Custom(Message::WordList(action)));
    }
    if matches!(event.status, text_editor::Status::Focused { .. })
        && (event.modifiers == Modifiers::COMMAND || (event.modifiers == Modifiers::SHIFT
            && matches!(event.key.as_ref(), Key::Named(Named::Enter))))
    {
        let key = match event.key.as_ref() {
            Key::Character(s) if s.len() == 1 => s.chars().next(),
            Key::Named(Named::Enter) if event.modifiers.shift() => Some('\u{b}'),
            Key::Named(Named::Enter) => Some('\r'),
            _ => None,
        };
        if let Some(key) = key {
            let message = match super::ui_runtime::word_shortcut(key) {
                W::Bold => Message::Bold,
                W::Italic => Message::Italic,
                W::Underline => Message::Underline,
                W::Left => Message::ParagraphAlign(ParagraphAlignment::Left),
                W::Center => Message::ParagraphAlign(ParagraphAlignment::Center),
                W::Right => Message::ParagraphAlign(ParagraphAlignment::Right),
                W::Justify => Message::ParagraphAlign(ParagraphAlignment::Justify),
                W::SingleSpace => Message::ParagraphLineRule("1行"),
                W::OneAndHalfSpace => Message::ParagraphLineRule("1.5行"),
                W::DoubleSpace => Message::ParagraphLineRule("2行"),
                W::SoftBreak => Message::InsertWordSoftBreak,
                W::PageBreak => Message::InsertWordPageBreak,
                W::Default => return text_editor::Binding::from_key_press(event),
            };
            return Some(text_editor::Binding::Custom(message));
        }
    }
    text_editor::Binding::from_key_press(event)
}
use unicode_segmentation::UnicodeSegmentation;

fn position(text: &str, offset: usize) -> Position {
    let prefix = &text[..offset];
    Position {
        line: prefix.bytes().filter(|&ch| ch == b'\n').count(),
        column: prefix.rsplit('\n').next().unwrap_or_default().len(),
    }
}

impl super::App {
    pub(super) fn sync_word_ruby_after_move(&mut self, before: Cursor) {
        let after = self.editor.cursor();
        if before != after
            && !matches!(
                (self.word_editor.ruby_run_at(before), self.word_editor.ruby_run_at(after)),
                (Some(old), Some(new)) if before.position.line == after.position.line
                    && std::ptr::eq(old, new)
            )
        {
            self.sync_word_ruby();
        }
    }

    pub(super) fn word_ruby_selection(&self) -> Option<Range<usize>> {
        self.word_text_selection().or_else(|| {
            let cursor = self.editor.cursor();
            let range = &self.word_editor.ruby_run_at(cursor)?.range;
            let line = super::word_typing::offset(
                &self.editor.text(),
                Position {
                    column: 0,
                    ..cursor.position
                },
            )?;
            Some(line + range.start..line + range.end)
        })
    }

    pub(super) fn sync_word_ruby(&mut self) {
        self.word_ruby_base.clear();
        self.word_ruby = self
            .word_editor
            .ruby_at(self.editor.cursor())
            .unwrap_or_default()
            .into();
    }

    pub(super) fn select_edited_ruby_base(&mut self, text: &str, range: Range<usize>) {
        self.editor = text_editor::Content::with_text(text);
        self.editor.move_to(Cursor {
            position: position(text, range.end),
            selection: Some(position(text, range.start)),
        });
    }

    pub(super) fn replace_word(&mut self, selected_only: bool) -> iced::Task<super::Message> {
        use crate::formats::docx_text_edit;
        let selection = self.word_text_selection().filter(|_| selected_only);
        if selected_only && selection.is_none() {
            self.status = "「次を検索」で置換する箇所を選んでください".into();
            return iced::Task::none();
        }
        let find = self.word_search_value(&self.find);
        let replacement = self.word_search_value(&self.replacement);
        let search = Search::new(&find, !self.word_search_controls)
            .ignore_width(self.word_search_width);
        let mut next = self.doc().clone();
        let caret = selection
            .as_ref()
            .map(|range| range.start + replacement.len());
        let result = if let Some(selection) = selection {
            docx_text_edit::replace_selected(&mut next, &search, &replacement, selection)
        } else {
            docx_text_edit::replace_all(&mut next, &search, &replacement)
        };
        match result {
            Ok(0) => self.status = "置換対象がありません".into(),
            Ok(count) => {
                self.checkpoint(false);
                let text = next.text();
                self.tabs[self.active].doc = next;
                self.editor = text_editor::Content::with_text(&text);
                if let Some(caret) = caret {
                    self.editor.move_to(Cursor {
                        position: position(&text, caret),
                        selection: None,
                    });
                }
                self.word_typing_style = None;
                self.preview = false;
                self.persist();
                self.sync_paragraph_format();
                self.sync_word_ruby();
                self.status = format!("{count}件を置換しました");
                if selected_only {
                    return self.word_editor_focus();
                }
            }
            Err(error) => self.status = error,
        }
        iced::Task::none()
    }

    pub(super) fn find_word(&mut self, backwards: bool) -> iced::Task<super::Message> {
        let Content::Text(paragraphs) = &self.doc().content else {
            return iced::Task::none();
        };
        let find = self.word_search_value(&self.find);
        let search = Search::new(&find, !self.word_search_controls)
            .ignore_width(self.word_search_width);
        let text = self.doc().text();
        let cursor = self.editor.cursor();
        let endpoints = cursor
            .selection
            .into_iter()
            .chain([cursor.position])
            .filter_map(|position| super::word_typing::offset(&text, position));
        let boundary = if backwards { endpoints.min() } else { endpoints.max() }.unwrap_or_default();
        let mut first = None;
        let mut next = None;
        let mut count = 0;
        let mut offset = 0;
        for paragraph in paragraphs {
            let value = &paragraph.text;
            for range in search.ranges(value) {
                count += 1;
                let range = offset + range.start..offset + range.end;
                if backwards {
                    first = Some((count, range.clone()));
                    if range.end <= boundary {
                        next = Some((count, range));
                    }
                } else {
                    first.get_or_insert_with(|| (1, range.clone()));
                    if next.is_none() && range.start >= boundary {
                        next = Some((count, range));
                    }
                }
            }
            offset += value.len() + 1;
        }
        let Some((index, range)) = next.or(first) else {
            self.status = "見つかりませんでした".into();
            return iced::Task::none();
        };
        self.editor.move_to(Cursor {
            position: position(&text, range.end),
            selection: Some(position(&text, range.start)),
        });
        self.word_typing_style = None;
        self.preview = false;
        self.browser = false;
        self.sync_paragraph_format();
        self.sync_word_ruby();
        self.status = format!("{count} 件一致（{index} 件目）");
        self.word_editor_focus()
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Line {
    paragraph: usize,
    marker: Option<String>,
    cumulative: [usize; 2],
    text: String,
    spans: Vec<(Range<usize>, Style)>,
    ruby: Vec<word_runs::RubyTarget>,
    empty_style: Style,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Settings(Arc<Vec<Line>>, usize);
impl Settings {
    pub(super) fn matches_paragraph_style(&self, line: usize, style: &Style) -> bool {
        self.0
            .get(line)
            .is_some_and(|line| line.empty_style == *style)
    }
    pub(super) fn read(doc: &Document) -> Result<Self> {
        let Content::Text(paragraphs) = &doc.content else {
            return Ok(Self::default());
        };
        let rich = word_runs::read(doc, paragraphs)?;
        let mut labels = crate::layout::editor_labels(doc, paragraphs).into_iter();
        let mut width = 0;
        let mut cumulative = [0; 2];
        let mut lines = Vec::new();
        for (index, paragraph) in paragraphs.iter().enumerate() {
            let mut marker = labels.next().flatten();
            if let Some(label) = &marker {
                let pixels: usize = label.chars().map(|c| if c.is_ascii() { 10 } else { 17 }).sum();
                width = width.max((pixels + 10).clamp(34, 150));
            }
            let mut offset = 0;
            for value in paragraph.text.split('\n') {
                let range = offset..offset + value.len();
                let sliced = word_runs::slice(&rich[index], range);
                let mut ruby: Vec<_> = sliced
                    .iter()
                    .filter_map(|span| {
                        let ruby = span.ruby.as_ref()?;
                        let start = span.range.start;
                        Some(word_runs::RubyTarget {
                            range: start..start + ruby.base_bytes,
                            reading: ruby.reading.clone(),
                            alignment: ruby.alignment,
                            size: Some(
                                (ruby.size.unwrap_or_else(|| {
                                    crate::model::default_ruby_size(span.style.size)
                                }) * 2.)
                                    .round()
                                    .max(1.) as u16,
                            ),
                        })
                    })
                    .collect();
                if !ruby.is_empty() {
                    let boundaries: Vec<_> = value
                        .grapheme_indices(true)
                        .map(|(start, _)| start)
                        .chain(std::iter::once(value.len()))
                        .collect();
                    ruby.retain(|ruby| {
                        let range = &ruby.range;
                        boundaries.binary_search(&range.start).is_ok()
                            && boundaries.binary_search(&range.end).is_ok()
                    });
                }
                let spans = if rich[index].is_empty() {
                    vec![(0..value.len(), paragraph.style.clone())]
                } else {
                    sliced
                        .into_iter()
                        .map(|span| (span.range, span.style))
                        .collect()
                };
                count_characters(value, &mut cumulative);
                lines.push(Line {
                    paragraph: index,
                    marker: marker.take(),
                    cumulative,
                    text: value.into(),
                    spans,
                    ruby,
                    empty_style: paragraph.style.clone(),
                });
                offset += value.len() + 1;
            }
        }
        Ok(Self(Arc::new(lines), width))
    }
    pub(super) fn table_readings(
        &self, paragraph: usize, offset: usize, value: &str,
    ) -> &[word_runs::RubyTarget] {
        let start = self.0.partition_point(|line| line.paragraph < paragraph);
        self.0.get(start.saturating_add(offset))
            .filter(|line| line.paragraph == paragraph && line.text == value)
            .map_or(&[], |line| line.ruby.as_slice())
    }

    pub(super) fn ruby_at(&self, cursor: Cursor) -> Option<&str> {
        self.ruby_run_at(cursor).map(|ruby| ruby.reading.as_str())
    }

    pub(super) fn adjacent_ruby(&self, cursor: Cursor, forward: bool) -> Option<Cursor> {
        let current = self.ruby_run_at(cursor);
        let selection_edge = cursor
            .selection
            .filter(|anchor| *anchor != cursor.position && current.is_none())
            .map(|anchor| {
                let position = cursor.position;
                let anchor_first = (anchor.line, anchor.column) < (position.line, position.column);
                if anchor_first == forward {
                    position
                } else {
                    anchor
                }
            });
        let Position { line, column } = selection_edge.unwrap_or(cursor.position);
        let column = current.map_or(column, |run| run.range.start);
        let lines = self.0.iter().enumerate();
        let find_in_line = |(index, text): (usize, &Line)| {
            if text.ruby.is_empty() {
                return None;
            }
            let ranges = text
                .ruby
                .iter()
                .map(|ruby| (ruby.range.start, ruby.range.end))
                .filter(|&(start, end)| {
                    index != line
                        || selection_edge.is_none()
                        || if forward {
                            start >= column
                        } else {
                            end <= column
                        }
                });
            let (start, end) = super::ui_runtime::ruby_range_neighbor(
                ranges,
                (index == line && selection_edge.is_none()).then_some(column),
                forward,
            )?;
            Some((index, start, end))
        };
        let (line, start, end) = if forward {
            lines.skip(line).find_map(find_in_line)?
        } else {
            lines.take(line + 1).rev().find_map(find_in_line)?
        };
        Some(Cursor {
            position: Position { line, column: end },
            selection: Some(Position {
                line,
                column: start,
            }),
        })
    }

    pub(super) fn ruby_alignment_at(&self, cursor: Cursor) -> Option<word_runs::RubyAlignment> {
        self.ruby_run_at(cursor).map(|ruby| ruby.alignment)
    }

    pub(super) fn ruby_size_at(&self, cursor: Cursor) -> Option<u16> {
        self.ruby_run_at(cursor)?.size
    }

    pub(super) fn can_select_new_ruby(&self, cursor: Cursor) -> bool {
        let Some(anchor) = cursor.selection else {
            return false;
        };
        let position = cursor.position;
        if anchor.line != position.line || anchor.column == position.column {
            return false;
        }
        let range = anchor.column.min(position.column)..anchor.column.max(position.column);
        self.0.get(position.line).is_some_and(|line| {
            crate::formats::word_selection::ruby_range_is_whole(&line.text, &range)
                && line
                    .text
                    .get(range.clone())
                    .is_some_and(crate::formats::word_selection::valid_ruby_text)
                && !line
                    .ruby
                    .iter()
                    .any(|ruby| ruby.range.start < range.end && range.start < ruby.range.end)
        })
    }

    fn ruby_run_at(&self, cursor: Cursor) -> Option<&word_runs::RubyTarget> {
        let position = cursor.position;
        let anchor = cursor.selection.unwrap_or(position);
        if anchor.line != position.line {
            return None;
        }
        let runs = &self.0.get(position.line)?.ruby;
        if anchor == position {
            return runs
                .iter()
                .find(|ruby| ruby.range.contains(&position.column))
                .or_else(|| runs.iter().find(|ruby| ruby.range.end == position.column));
        }
        runs.iter().find(|ruby| {
            ruby.range == (anchor.column.min(position.column)..anchor.column.max(position.column))
        })
    }
    pub(super) fn style_at(&self, line: usize, column: usize, preceding: bool) -> Option<&Style> {
        let line = self.0.get(line)?;
        let at = column
            .min(line.text.len())
            .saturating_sub(usize::from(preceding && column > 0));
        line.spans
            .iter()
            .find(|(range, _)| range.contains(&at))
            .or_else(|| line.spans.last())
            .map(|(_, style)| style)
            .or(Some(&line.empty_style))
    }

    pub(super) fn selected_underline(&self, cursor: Cursor) -> Option<&str> {
        let a = cursor.selection?;
        let b = cursor.position;
        let (start, end) = if (a.line, a.column) <= (b.line, b.column) {
            (a, b)
        } else {
            (b, a)
        };
        let mut common = None;
        for (offset, line) in self.0.get(start.line..=end.line)?.iter().enumerate() {
            let index = start.line + offset;
            let left = if index == start.line { start.column } else { 0 };
            let right = if index == end.line {
                end.column
            } else {
                line.text.len()
            };
            if left >= right {
                continue;
            }
            for (range, style) in &line.spans {
                if range.start < right && left < range.end {
                    let underline = style.underline.as_str();
                    if common.is_some_and(|value| value != underline) {
                        return None;
                    }
                    common = Some(underline);
                }
            }
        }
        common
    }
}
pub(super) struct WordHighlighter {
    settings: Settings,
    line: usize,
}
impl Highlighter for WordHighlighter {
    type Settings = Settings;
    type Highlight = Style;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Style)>;
    fn new(settings: &Settings) -> Self {
        Self {
            settings: settings.clone(),
            line: 0,
        }
    }
    fn update(&mut self, settings: &Settings) {
        self.settings = settings.clone();
        self.line = 0;
    }
    fn change_line(&mut self, line: usize) {
        self.line = self.line.min(line);
    }
    fn current_line(&self) -> usize {
        self.line
    }
    fn highlight_line(&mut self, text: &str) -> Self::Iterator<'_> {
        let output = self
            .settings
            .0
            .get(self.line)
            .filter(|line| line.text == text)
            .map(|line| line.spans.clone())
            .unwrap_or_default();
        self.line += 1;
        output.into_iter()
    }
}
pub(super) fn format(style: &Style, _: &Theme) -> Format<Font> {
    Format {
        color: Some(Color::from_rgb8(
            style.color[0],
            style.color[1],
            style.color[2],
        )),
        font: Some(crate::font_assets::editor_font(style)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_keys_respect_soft_breaks_selections_and_protected_documents() {
        use crate::app::{App, Message, Tab};
        use crate::formats::docx::lists::Action::*;
        use iced::keyboard::key::Named;
        let mut doc = Document::new(Kind::Document);
        doc.set_text("東京大阪\n次");
        let mut app = App::from_tabs(vec![Tab::new(doc)], 0, String::new(),
            Default::default(), Some("list-key-test.png".into()));
        let move_to = |app: &mut App, line, column, selection| {
            app.editor.move_to(Cursor { position: Position { line, column }, selection });
        };
        move_to(&mut app, 0, 0, None);
        assert_eq!(app.list_key(Named::Tab, false), None);
        let _ = app.update(Message::WordList(Decimal));
        assert_eq!(app.list_key(Named::Tab, false), Some(Demote));
        assert_eq!(app.list_key(Named::Backspace, false), Some(Clear));
        assert_eq!(app.list_key(Named::Enter, false), None);
        move_to(&mut app, 0, "東京".len(), None);
        assert_eq!(app.list_key(Named::Tab, false), None);
        let _ = app.update(Message::InsertWordSoftBreak);
        assert_eq!(app.list_key(Named::Backspace, false), None);
        assert_eq!(app.list_key(Named::Tab, true), None);
        move_to(&mut app, 0, 0, Some(Position { line: 2, column: "次".len() }));
        assert_eq!(app.list_key(Named::Tab, false), None);
        assert_eq!(app.list_key(Named::Backspace, false), None);
        move_to(&mut app, 0, 0, None);
        app.doc_mut().read_only = true;
        assert_eq!(app.list_key(Named::Backspace, false), None);
    }

    #[test]
    fn editor_uses_available_family_names_and_falls_back_for_missing_fonts() {
        let mut style = Style {
            font: "Wxele Missing Font Test".into(),
            bold: true,
            italic: true,
            ..Default::default()
        };
        let fallback = format(&style, &Theme::Light).font.unwrap();
        assert_eq!(fallback.family, Font::DEFAULT.family);
        assert_eq!(fallback.weight, iced::font::Weight::Bold);
        assert_eq!(fallback.style, iced::font::Style::Italic);
        style.font = "Monospace".into();
        assert_eq!(
            format(&style, &Theme::Light).font.unwrap().family,
            iced::font::Family::Monospace
        );
        if let Some(family) = crate::font_assets::families().iter().find(|name| {
            let lower = name.to_ascii_lowercase();
            lower != **name
                && !crate::font_assets::families().contains(&lower)
                && name.eq_ignore_ascii_case("Noto Sans CJK JP")
        }) {
            style.font = family.to_ascii_lowercase();
            let actual = format(&style, &Theme::Light).font.unwrap();
            assert_eq!(actual.family, iced::font::Family::Name(family));
        }
    }

    #[test]
    fn editor_only_offers_ruby_on_complete_graphemes() {
        let mut doc = Document::new(Kind::Document);
        doc.set_text("か\u{3099}東京");
        doc.word_document_xml = Some(Arc::new(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p>
            <w:r><w:ruby><w:rt><w:r><w:t>か</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>か</w:t></w:r></w:rubyBase></w:ruby></w:r>
            <w:r><w:t>&#x3099;</w:t></w:r>
            <w:r><w:ruby><w:rt><w:r><w:t>とうきょう</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>東京</w:t></w:r></w:rubyBase></w:ruby></w:r>
            </w:p><w:sectPr/></w:body></w:document>"#
                .into(),
        ));
        let settings = Settings::read(&doc).unwrap();
        let at = |column| Cursor {
            position: Position { line: 0, column },
            selection: None,
        };
        assert_eq!(settings.ruby_at(at(0)), None);
        assert_eq!(settings.ruby_at(at("か".len())), None);
        assert_eq!(settings.ruby_at(at("か\u{3099}".len())), Some("とうきょう"));
    }

    #[test]
    fn new_ruby_requires_whole_graphemes_outside_existing_annotations() {
        let mut doc = Document::new(Kind::Document);
        let prefix = "　か\u{3099}👩‍💻";
        let start = prefix.len();
        let end = start + "東京".len();
        doc.set_text(&format!("{prefix}東京駅\n次の段落"));
        crate::formats::word_selection::edit_ruby_reading(&mut doc, start..end, Some("とうきょう"))
            .unwrap();
        let settings = Settings::read(&doc).unwrap();
        let selection = |start, column, line| Cursor {
            position: Position { line, column },
            selection: Some(Position {
                line: 0,
                column: start,
            }),
        };
        assert!(settings.can_select_new_ruby(selection(0, start, 0)));
        assert!(settings.can_select_new_ruby(selection(end + "駅".len(), end, 0)));
        assert!(!settings.can_select_new_ruby(selection(0, "　".len(), 0)));
        assert!(!settings.can_select_new_ruby(selection(0, "　か".len(), 0)));
        assert!(!settings.can_select_new_ruby(selection(0, "　か\u{3099}👩".len(), 0)));
        assert!(!settings.can_select_new_ruby(selection(start, start + "東".len(), 0)));
        assert!(!settings.can_select_new_ruby(selection(start, end + "駅".len(), 0)));
        assert!(!settings.can_select_new_ruby(selection(end, 0, 1)));
        let whole = selection(end, start, 0);
        assert!(!settings.can_select_new_ruby(whole));
        assert_eq!(settings.ruby_at(whole), Some("とうきょう"));
    }

    #[test]
    fn unicode_ranges_and_character_format_update_without_replacing_editor_text() {
        let mut doc = Document::new(Kind::Document);
        doc.set_text("A日本🦀e\u{301}B");
        let end = doc.text().len() - 1;
        crate::formats::word_selection::edit(&mut doc, 1..end, |s| {
            s.bold = true;
            s.italic = true;
            s.color = [200, 30, 40];
            s.size = 24.;
            s.font = "Arial".into();
        })
        .unwrap();
        let settings = Settings::read(&doc).unwrap();
        let mut highlighter = WordHighlighter::new(&settings);
        let spans: Vec<_> = highlighter.highlight_line(&doc.text()).collect();
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[1].0, 1..end);
        let highlighted = format(&spans[1].1, &Theme::Light);
        assert_eq!(highlighted.color, Some(Color::from_rgb8(200, 30, 40)));
        let font = highlighted.font.unwrap();
        assert_eq!(font.weight, iced::font::Weight::Bold);
        assert_eq!(font.style, iced::font::Style::Italic);
        assert!(!settings.style_at(0, 1, true).unwrap().bold);
        assert!(settings.style_at(0, 1, false).unwrap().bold);
        assert!(!settings.style_at(0, end, false).unwrap().bold);
        assert!(settings.style_at(0, end, true).unwrap().bold);
        highlighter.change_line(0);
        assert!(highlighter.highlight_line("changed text").next().is_none());
        highlighter.update(&settings);
        assert_eq!(highlighter.current_line(), 0);
    }
    #[test]
    fn soft_breaks_blank_lines_and_paragraphs_keep_line_offsets() {
        let mut doc = Document::new(Kind::Document);
        doc.set_text("placeholder\nlast");
        if let Content::Text(ps) = &mut doc.content {
            ps[0].text = "日\n\n本".into();
            ps[0].style.bold = true;
            ps[1].style.italic = true;
        }
        let settings = Settings::read(&doc).unwrap();
        let mut highlighter = WordHighlighter::new(&settings);
        for (index, text) in ["日", "", "本", "last"].iter().enumerate() {
            assert_eq!(highlighter.current_line(), index);
            let spans: Vec<_> = highlighter.highlight_line(text).collect();
            assert_eq!(spans.len(), 1);
            assert_eq!(spans[0].0, 0..text.len());
            assert_eq!(spans[0].1.bold, index < 3);
            assert_eq!(spans[0].1.italic, index == 3);
        }
        assert!(settings.style_at(1, 0, true).unwrap().bold);
        highlighter.change_line(2);
        assert_eq!(highlighter.current_line(), 2);
        assert!(highlighter.highlight_line("本").next().unwrap().1.bold);
    }
    #[test]
    fn native_editor_preserves_available_glyphs_in_an_italic_multilingual_run() {
        use iced::advanced::text::{self, editor::Editor as _};
        type Editor = <iced::Renderer as text::Renderer>::Editor;
        let source = "Tiếng Việt — 斜体と下線";
        let shape = |italic| {
            let mut doc = Document::new(Kind::Document);
            doc.set_text(source);
            let Content::Text(paragraphs) = &mut doc.content else {
                unreachable!()
            };
            paragraphs[0].style.italic = italic;
            let mut highlighter = WordHighlighter::new(&Settings::read(&doc).unwrap());
            let mut editor = Editor::with_text(source);
            editor.update(
                iced::Size::new(800., 500.),
                Font::DEFAULT,
                iced::Pixels(16.),
                text::LineHeight::default(),
                text::Wrapping::Word,
                &mut highlighter,
            );
            editor.highlight(Font::DEFAULT, &mut highlighter, |style| {
                format(style, &Theme::Light)
            });
            editor
                .buffer()
                .layout_runs()
                .flat_map(|line| line.glyphs.iter())
                .filter(|glyph| glyph.glyph_id != 0)
                .map(|glyph| glyph.start)
                .collect::<std::collections::BTreeSet<_>>()
        };
        let normal = shape(false);
        let italic = shape(true);
        for (start, character) in source.char_indices().filter(|(_, c)| c.is_alphabetic()) {
            if normal.contains(&start) {
                assert!(italic.contains(&start), "missing italic glyph: {character}");
            }
        }
    }

    #[test]
    fn native_editor_shapes_and_clears_inline_glyph_attributes() {
        use iced::advanced::text::{self, editor::Editor as _};
        type Editor = <iced::Renderer as text::Renderer>::Editor;
        let mut doc = Document::new(Kind::Document);
        doc.set_text("ABC");
        crate::formats::word_selection::edit(&mut doc, 1..2, |s| {
            s.bold = true;
            s.italic = true;
            s.color = [200, 30, 40];
            s.size = 24.;
        })
        .unwrap();
        let mut highlighter = WordHighlighter::new(&Settings::read(&doc).unwrap());
        let mut editor = Editor::with_text(&doc.text());
        editor.update(
            iced::Size::new(800., 500.),
            Font::DEFAULT,
            iced::Pixels(16.),
            text::LineHeight::default(),
            text::Wrapping::Word,
            &mut highlighter,
        );
        editor.highlight(Font::DEFAULT, &mut highlighter, |s| {
            format(s, &Theme::Light)
        });
        {
            let buffer = editor.buffer();
            let glyphs: Vec<_> = buffer
                .layout_runs()
                .flat_map(|line| line.glyphs.to_vec())
                .collect();
            assert_eq!(glyphs.len(), 3);
            assert!(glyphs[0].font_weight.0 < 600);
            assert!(glyphs[1].font_weight.0 >= 600);
            assert!(glyphs[2].font_weight.0 < 600);
            assert_eq!(
                glyphs[1].color_opt.map(|c| c.as_rgba()),
                Some([200, 30, 40, 255])
            );
            // Display size is independent of the selected document font size.
            assert!(glyphs.iter().all(|g| g.font_size == 16.));
        }
        crate::formats::word_selection::edit(&mut doc, 1..2, |s| {
            s.bold = false;
            s.italic = false;
            s.color = [20, 30, 40];
        })
        .unwrap();
        highlighter.update(&Settings::read(&doc).unwrap());
        editor.highlight(Font::DEFAULT, &mut highlighter, |s| {
            format(s, &Theme::Light)
        });
        let buffer = editor.buffer();
        let glyphs: Vec<_> = buffer
            .layout_runs()
            .flat_map(|line| line.glyphs.to_vec())
            .collect();
        assert!(glyphs.iter().all(|g| g.font_weight.0 < 600));
        assert_eq!(
            glyphs[1].color_opt.map(|c| c.as_rgba()),
            Some([20, 30, 40, 255])
        );
    }
}

fn count_characters(text: &str, counts: &mut [usize; 2]) {
    for cluster in text.graphemes(true) {
        if cluster.chars().all(char::is_control) {
            continue;
        }
        counts[0] += 1;
        counts[1] += usize::from(!cluster.chars().all(char::is_whitespace));
    }
}

impl Settings {
    // Reuse the full-line totals computed with the editor's styled runs.
    fn count_until(&self, at: Position) -> Option<[usize; 2]> {
        let line = self.0.get(at.line)?;
        if at.column == line.text.len() {
            return Some(line.cumulative);
        }
        let mut counts = if at.line == 0 { [0; 2] } else { self.0[at.line - 1].cumulative };
        count_characters(line.text.get(..at.column)?, &mut counts);
        Some(counts)
    }

    pub(super) fn character_status(&self, cursor: Cursor) -> Option<(String, String)> {
        let [total, compact] = self.0.last()?.cumulative;
        let mut caption = format!("{total} 文字");
        let mut detail = format!("本文  {total} 文字（空白を除くと {compact} 文字）");
        if let Some(anchor) = cursor.selection.filter(|p| *p != cursor.position) {
            let a = self.count_until(anchor)?;
            let b = self.count_until(cursor.position)?;
            let selected = a[0].abs_diff(b[0]);
            caption = format!("{selected} / {caption}");
            detail = format!("選択範囲  {selected} 文字（空白を除くと {} 文字）\n{detail}", a[1].abs_diff(b[1]));
        }
        Some((caption, detail))
    }
}

#[test]
fn counts_selected_unicode_clusters_across_lines_in_both_directions() {
    let mut doc = Document::new(Kind::Document);
    let first = "日　e\u{301}👩‍👩‍👦";
    doc.set_text(&format!("{first}\n越 A"));
    let settings = Settings::read(&doc).unwrap();
    let a = Position { line: 0, column: "日".len() };
    let b = Position { line: 1, column: "越 ".len() };
    for (position, anchor) in [(a,b),(b,a)] {
        let (caption, detail) = settings.character_status(Cursor {
            position,
            selection: Some(anchor),
        }).unwrap();
        assert_eq!(caption, "5 / 7 文字");
        assert!(detail.contains("空白を除くと 3 文字"), "{detail}");
        assert!(detail.contains("空白を除くと 5 文字"), "{detail}");
    }
    let mut counts = [0; 2];
    count_characters("漢\t字\r\n\u{b}\u{c}", &mut counts);
    assert_eq!(counts, [2, 2]);
}
mod gutter;
