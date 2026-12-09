use super::*;
use formats::word_headers::{self as headers, Edit, Field, Format, Target, Variant};
use std::path::Path;
impl App {
    pub(super) fn capture_word_header(&mut self, args: &[String]) {
        if self.doc().kind() != Kind::Document {
            return;
        }
        let arg = |name: &str| {
            args.windows(2)
                .find(|a| a[0] == name)
                .map(|a| a[1].as_str())
        };
        if let Some(value) = arg("--capture-word-header-variant") {
            let _ = self.update(Message::HeaderVariant(value.into()));
        }
        if let Some(value) = arg("--capture-word-header-footer") {
            let _ = self.update(Message::HeaderEditFooter(value == "true"));
        }
        if let Some(value) = arg("--capture-word-header-paragraph") {
            let _ = self.update(Message::WordHeaderParagraph(value.into()));
        }
        if let Some(path) = arg("--capture-word-header-text-file") {
            match std::fs::read_to_string(path) {
                Ok(value) => {
                    let _ = self.apply_word_header(Edit::Text(value), false);
                }
                Err(error) => {
                    self.status = error.to_string();
                    return;
                }
            }
        }
        if let Some(value) = arg("--capture-word-header-field") {
            let field = match value {
                "page" => Field::Page,
                "total" => Field::Total,
                "section-total" => Field::SectionTotal,
                "both" => Field::PageAndTotal,
                _ => {
                    self.status = "ページ差し込みの指定が不正です".into();
                    return;
                }
            };
            self.header_editor
                .perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
            let _ = self.update(Message::WordHeaderField(field));
        }
        if let Some(value) = arg("--capture-word-header-font") {
            let _ = self.update(Message::HeaderFontDraft(value.into()));
            let _ = self.update(Message::HeaderFontApply);
        }
        if let Some(value) = arg("--capture-word-header-size") {
            let _ = self.update(Message::HeaderSizeDraft(value.into()));
            let _ = self.update(Message::HeaderSizeApply);
        }
        if let Some(path) = arg("--capture-word-header-save") {
            if Path::new(path).exists() {
                self.status = "キャプチャの保存先は新規ファイルを指定してください".into();
                return;
            }
            self.path = path.into();
            let _ = self.update(Message::Save);
        }
    }
    pub(super) fn reset_word_header_group(&mut self) {
        self.tabs[self.active].last_edit = Instant::now() - std::time::Duration::from_secs(3);
    }
    pub(super) fn word_header_target(&self) -> Target {
        Target {
            footer: self.header_edit_footer,
            variant: match self.header_variant {
                "先頭" => Variant::First,
                "偶数" => Variant::Even,
                _ => Variant::Default,
            },
        }
    }
    pub(super) fn sync_word_header_editor(&mut self) {
        match headers::view_at(
            self.doc(),
            self.word_header_target(),
            self.word_header_paragraph,
            self.word_header_section,
        ) {
            Ok(view) => {
                self.word_header_section = self.word_header_section.min(view.section_count - 1);
                self.word_header_paragraph =
                    self.word_header_paragraph.min(view.paragraphs.len() - 1);
                let value = &view.paragraphs[self.word_header_paragraph];
                if self.header_editor.text() != *value {
                    self.header_editor = text_editor::Content::with_text(value);
                }
                self.header_font = view.style.font;
                self.header_size = view.style.size.to_string();
                self.header_color = format!(
                    "#{:02X}{:02X}{:02X}",
                    view.style.color[0], view.style.color[1], view.style.color[2]
                );
            }
            Err(error) => {
                self.status = error;
                self.header_editor = text_editor::Content::new();
            }
        }
        self.sync_word_header_ruby();
    }
    pub(super) fn sync_word_header_ruby(&mut self) {
        self.sync_word_header_ruby_from(None);
    }
    pub(super) fn sync_word_header_ruby_from(&mut self, before: Option<text_editor::Cursor>) {
        let reading = self.word_header_ruby_at(self.word_header_selection());
        if self.word_header_ruby_alignment.is_some()
            && let (Some(before), Some(ruby)) = (before, &reading)
        {
            let range = &ruby.range;
            let previous = self.word_header_selection_at(before);
            if previous == *range
                || (previous.is_empty() && range.contains(&previous.start))
                || (previous.is_empty()
                    && previous.start == range.end
                    && self
                        .word_header_ruby_at(previous)
                        .is_some_and(|old| old.range == *range))
            {
                return;
            }
        }
        self.word_header_ruby_base.clear();
        self.word_header_ruby_alignment = reading.as_ref().map(|ruby| ruby.alignment);
        self.word_header_ruby_size = reading.as_ref().and_then(|ruby| ruby.size);
        self.word_header_ruby = reading.map(|ruby| ruby.reading).unwrap_or_default();
    }
    fn word_header_ruby_at(
        &self,
        selection: std::ops::Range<usize>,
    ) -> Option<crate::formats::word_runs::RubyTarget> {
        headers::ruby_at(
            self.doc(),
            self.word_header_target(),
            self.word_header_paragraph,
            self.word_header_section,
            selection,
        )
        .ok()
        .flatten()
    }
    pub(super) fn word_header_ruby_selection(&self) -> std::ops::Range<usize> {
        let selection = self.word_header_selection();
        if selection.is_empty()
            && let Some(ruby) = self.word_header_ruby_at(selection.clone())
        {
            return ruby.range;
        }
        selection
    }
    pub(super) fn apply_word_header(&mut self, edit: Edit, group: bool) -> Task<Message> {
        let edit = match edit {
            Edit::Format(format) => {
                let selection = self.word_header_selection();
                if selection.is_empty() {
                    Edit::Format(format)
                } else {
                    Edit::FormatSelection { selection, format }
                }
            }
            edit => edit,
        };
        let mut next = self.doc().clone();
        let target = self.word_header_target();
        match headers::edit_at(
            &mut next,
            target,
            self.word_header_paragraph,
            self.word_header_section,
            edit,
        ) {
            Ok(Some(selected)) => {
                self.checkpoint(group);
                self.tabs[self.active].doc = next;
                self.word_header_paragraph = selected;
                if !group {
                    self.reset_word_header_group();
                }
                self.clear_preview_pages();
                self.sync_word_header_editor();
                self.persist();
            }
            Ok(None) => {}
            Err(error) => {
                self.sync_word_header_editor();
                self.status = error;
            }
        }
        Task::none()
    }
    pub(super) fn word_header_flags(&mut self, first: bool, even: bool) -> Task<Message> {
        let mut next = self.doc().clone();
        match headers::set_flags_at(&mut next, first, even, self.word_header_section) {
            Ok(true) => {
                self.checkpoint(false);
                self.tabs[self.active].doc = next;
                self.reset_word_header_group();
                self.clear_preview_pages();
                self.sync_word_header_editor();
                self.persist();
            }
            Ok(false) => {}
            Err(error) => self.status = error,
        }
        Task::none()
    }
    pub(super) fn word_header_selection(&self) -> std::ops::Range<usize> {
        self.word_header_selection_at(self.header_editor.cursor())
    }

    pub(super) fn can_insert_word_header_ruby(&self) -> bool {
        let selection = self.word_header_selection();
        !selection.is_empty()
            && headers::can_insert_ruby(
                self.doc(),
                self.word_header_target(),
                self.word_header_paragraph,
                self.word_header_section,
                selection,
            )
    }
    fn word_header_selection_at(&self, cursor: text_editor::Cursor) -> std::ops::Range<usize> {
        let text = self.header_editor.text();
        let offset = |position: text_editor::Position| {
            text.split_inclusive('\n')
                .take(position.line)
                .map(str::len)
                .sum::<usize>()
                + position.column
        };
        let a = offset(cursor.position);
        let b = cursor.selection.map(offset).unwrap_or(a);
        a.min(b)..a.max(b)
    }
    pub(super) fn insert_word_header_field(&mut self, field: Field) -> Task<Message> {
        let selection = self.word_header_selection();
        let start = selection.start;
        let length = match field {
            Field::Page => "〈ページ番号〉".len(),
            Field::Total => "〈総ページ数〉".len(),
            Field::SectionTotal => "〈セクション内のページ数〉".len(),
            Field::PageAndTotal => "〈ページ番号〉 / 〈総ページ数〉".len(),
        };
        let old = self.header_editor.text();
        let task = self.apply_word_header(Edit::InsertField { selection, field }, false);
        let new = self.header_editor.text();
        if new != old {
            let offset = (start + length).min(new.len());
            let prefix = &new[..offset];
            let line = prefix.bytes().filter(|b| *b == b'\n').count();
            let column = prefix.rsplit('\n').next().unwrap_or("").len();
            self.header_editor.move_to(text_editor::Cursor {
                position: text_editor::Position { line, column },
                selection: None,
            });
        }
        task.chain(widget::operation::focus("print-header-editor"))
    }
    pub(super) fn apply_word_header_ruby(&mut self) -> Task<Message> {
        if self.doc().kind() != Kind::Document
            || self.doc().read_only
            || self.word_header_ruby.trim().is_empty()
        {
            return Task::none();
        }
        let selection = self.word_header_ruby_selection();
        let reading = self.word_header_ruby.clone();
        let base =
            (!self.word_header_ruby_base.is_empty()).then(|| self.word_header_ruby_base.clone());
        let before = self.header_editor.text();
        let start = selection.start;
        let base_len = base.as_ref().map(String::len);
        let task = self.apply_word_header(
            Edit::RubyReading {
                selection,
                reading,
                base,
            },
            false,
        );
        let after = self.header_editor.text();
        if let Some(length) = base_len
            && before != after
            && let (Some(prefix), Some(through_base)) =
                (after.get(..start), after.get(..start + length))
        {
            let position = |text: &str| text_editor::Position {
                line: text.bytes().filter(|byte| *byte == b'\n').count(),
                column: text.rsplit('\n').next().unwrap_or("").len(),
            };
            self.header_editor.move_to(text_editor::Cursor {
                position: position(through_base),
                selection: Some(position(prefix)),
            });
            self.sync_word_header_ruby();
        }
        task.chain(widget::operation::focus("print-header-editor"))
    }
    pub(super) fn remove_word_header_ruby(&mut self) -> Task<Message> {
        if self.doc().kind() != Kind::Document || self.doc().read_only {
            return Task::none();
        }
        let selection = self.word_header_ruby_selection();
        self.apply_word_header(Edit::RemoveRuby { selection }, false)
            .chain(widget::operation::focus("print-header-editor"))
    }
    pub(super) fn word_header_code(&mut self, code: &str) -> Task<Message> {
        let selection = self.word_header_selection();
        let Ok(view) = headers::view_at_selection(
            self.doc(),
            self.word_header_target(),
            self.word_header_paragraph,
            self.word_header_section,
            (!selection.is_empty()).then_some(selection.start),
        ) else {
            return Task::none();
        };
        let edit = match code {
            "&B" => Edit::Format(Format::Bold(!view.style.bold)),
            "&I" => Edit::Format(Format::Italic(!view.style.italic)),
            "&U" => Edit::Format(Format::Underline(view.style.underline == "none")),
            "&S" => Edit::Format(Format::Strike(!view.style.strike)),
            "&L" => Edit::Align(ParagraphAlignment::Left),
            "&C" => Edit::Align(ParagraphAlignment::Center),
            "&R" => Edit::Align(ParagraphAlignment::Right),
            "&P / &N" => return self.insert_word_header_field(Field::PageAndTotal),
            _ => return Task::none(),
        };
        self.apply_word_header(edit, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app() -> App {
        App::from_tabs(
            vec![Tab::new(Document::new(Kind::Document))],
            0,
            String::new(),
            PathBuf::new(),
            Some(PathBuf::from("isolated-word-header-capture.png")),
        )
    }
    fn state(app: &App) -> serde_json::Value {
        serde_json::json!({"parts":app.doc().word_parts.iter().map(|(k,v)|(k.clone(),String::from_utf8_lossy(v).into_owned())).collect::<std::collections::BTreeMap<_,_>>(),"xml":app.doc().word_document_xml,"body":app.doc().content})
    }
    #[test]
    fn header_ribbon_changes_ruby_reading_with_undo() {
        let mut app = app();
        let _ = app.update(Message::Header("東京".into()));
        let plain = state(&app);
        app.header_editor.perform(text_editor::Action::SelectAll);
        let _ = app.update(Message::WordHeaderRubyDraft("とう".into()));
        let _ = app.update(Message::RubyPreedit(true));
        let _ = app.update(Message::SubmitWordHeaderRuby);
        assert_eq!(state(&app), plain);
        let _ = app.update(Message::WordHeaderRubyDraft("とうきょう".into()));
        let _ = app.update(Message::RubyPreedit(false));
        let _ = app.update(Message::SubmitWordHeaderRuby);
        assert!(
            state(&app).to_string().contains("とうきょう"),
            "{}",
            app.status
        );
        assert_eq!(app.header_editor.text(), "東京");
        assert_eq!(app.word_header_ruby, "とうきょう");
        let before = state(&app);
        let original_size = app.word_header_ruby_size;
        let _ = app.update(Message::WordHeaderRubySize(Some(8)));
        assert_eq!(app.word_header_ruby_size, Some(8));
        assert!(
            app.doc()
                .word_parts
                .values()
                .any(|part| String::from_utf8_lossy(part).contains(r#"<w:hps w:val="8""#))
        );
        let _ = app.update(Message::WordHeaderRubySize(None));
        assert_eq!(app.word_header_ruby_size, original_size);
        assert_eq!(app.word_header_ruby, "とうきょう");
        let _ = app.update(Message::Undo);
        let _ = app.update(Message::Undo);
        assert_eq!(app.word_header_ruby_size, original_size);
        assert_eq!(state(&app), before);
        let _ = app.update(Message::WordHeaderRubyAlignment(
            super::super::RubyAlignment::RightVertical,
        ));
        assert_eq!(
            app.word_header_ruby_alignment,
            Some(super::super::RubyAlignment::RightVertical)
        );
        assert_eq!(app.word_header_ruby, "とうきょう");
        let _ = app.update(Message::Undo);
        assert_eq!(state(&app), before);
        let _ = app.update(Message::HeaderEditor(text_editor::Action::Move(
            text_editor::Motion::DocumentEnd,
        )));
        assert_eq!(app.word_header_ruby, "とうきょう");
        let _ = app.update(Message::HeaderEditor(text_editor::Action::Move(
            text_editor::Motion::Left,
        )));
        assert!(app.word_header_selection().is_empty());
        assert_eq!(app.word_header_ruby, "とうきょう");
        let _ = app.update(Message::WordHeaderRubyDraft("ひがしきょう".into()));
        let _ = app.update(Message::WordHeaderRubyBaseDraft("東京駅".into()));
        let _ = app.update(Message::HeaderEditor(text_editor::Action::Move(
            text_editor::Motion::Left,
        )));
        assert_eq!(app.word_header_ruby, "ひがしきょう");
        assert_eq!(app.word_header_ruby_base, "東京駅");
        let _ = app.update(Message::ApplyWordHeaderRuby);
        assert_eq!(app.header_editor.text(), "東京駅");
        assert_eq!(app.word_header_ruby, "ひがしきょう");
        assert!(
            state(&app).to_string().contains("ひがしきょう"),
            "{}",
            app.status
        );
        let changed = state(&app);
        let _ = app.update(Message::RemoveWordHeaderRuby);
        assert_eq!(app.header_editor.text(), "東京駅");
        assert!(app.word_header_ruby_alignment.is_none());
        assert!(
            !state(&app).to_string().contains("ひがしきょう"),
            "{}",
            app.status
        );
        let _ = app.update(Message::Undo);
        assert_eq!(state(&app), changed);
        assert_eq!(app.word_header_ruby, "ひがしきょう");
        let _ = app.update(Message::Undo);
        assert_eq!(state(&app), before);
        let _ = app.update(Message::Undo);
        assert_eq!(state(&app), plain);
    }
    #[test]
    fn footer_ribbon_ruby_reopens_in_the_printed_footer() {
        let mut app = app();
        let _ = app.update(Message::Footer("東京".into()));
        app.header_editor.perform(text_editor::Action::SelectAll);
        let _ = app.update(Message::WordHeaderRubyDraft("とうきょう".into()));
        let _ = app.update(Message::ApplyWordHeaderRuby);
        assert_eq!(app.word_header_ruby, "とうきょう");
        let _ = app.update(Message::WordHeaderRubyBaseDraft("東京都".into()));
        let _ = app.update(Message::WordHeaderRubyDraft("とうきょうと".into()));
        let _ = app.update(Message::ApplyWordHeaderRuby);
        assert_eq!(app.header_editor.text(), "東京都");

        let reopened = formats::docx::read(formats::docx::write(app.doc()).unwrap()).unwrap();
        let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
        let page = &pages[0];
        let footer_glyphs = page.draws.iter().filter_map(|draw| match draw {
            layout::Draw::Glyph(glyph) if glyph.y > page.height / 2. => Some(glyph),
            _ => None,
        });
        let text: String = footer_glyphs
            .clone()
            .map(|glyph| glyph.unicode.as_str())
            .collect();
        assert!(text.contains("東京都"), "{text}");
        assert!(text.contains("とうきょうと"), "{text}");
        let base_y = footer_glyphs
            .clone()
            .find(|glyph| glyph.unicode == "東")
            .unwrap()
            .y;
        let reading_y = footer_glyphs
            .clone()
            .find(|glyph| glyph.unicode == "と")
            .unwrap()
            .y;
        assert!(reading_y < base_y);
    }

    #[test]
    fn header_formatting_changes_selected_text_and_whole_fields_only() {
        let mut app = app();
        let _ = app.update(Message::RibbonTab("ヘッダー/フッター"));
        let _ = app.update(Message::Header("甲乙丙".into()));
        let select = |app: &mut App, start, end| {
            app.header_editor.move_to(text_editor::Cursor {
                position: text_editor::Position {
                    line: 0,
                    column: end,
                },
                selection: Some(text_editor::Position {
                    line: 0,
                    column: start,
                }),
            });
        };
        select(&mut app, "甲".len(), "甲乙".len());
        let _ = app.update(Message::HeaderCode("&B"));
        let bold = |app: &App, offset| {
            headers::view_at_selection(app.doc(), app.word_header_target(), 0, 0, Some(offset))
                .unwrap()
                .style
                .bold
        };
        assert!(!bold(&app, 0));
        assert!(bold(&app, "甲".len()));
        assert!(!bold(&app, "甲乙".len()));
        let _ = app.update(Message::HeaderCode("&B"));
        assert!(!bold(&app, "甲".len()));

        let start = "甲乙".len();
        app.header_editor.move_to(text_editor::Cursor {
            position: text_editor::Position {
                line: 0,
                column: start,
            },
            selection: None,
        });
        let _ = app.update(Message::WordHeaderField(Field::Page));
        let start = app.header_editor.text().find("〈ページ番号〉").unwrap();
        let end = start + "〈ページ番号〉".len();
        select(&mut app, start + "〈".len(), end);
        let before = state(&app);
        let _ = app.apply_word_header(Edit::Format(Format::Color([18, 52, 86])), false);
        assert_eq!(state(&app), before);
        select(&mut app, start, end);
        let _ = app.apply_word_header(Edit::Format(Format::Color([18, 52, 86])), false);
        assert_ne!(state(&app), before, "{}", app.status);
        let path =
            std::env::temp_dir().join(format!("wxele-header-range-style-{}.docx", new_chart_id()));
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let pages =
            crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
        assert!(pages[0].draws.iter().any(|draw| matches!(draw, crate::layout::Draw::Glyph(glyph) if glyph.unicode == "1" && glyph.color == [18, 52, 86])));
    }
    #[test]
    fn editing_an_inherited_header_creates_a_section_override() {
        let mut app = app();
        app.doc_mut().set_text("前節\n後節");
        app.sync();
        let _ = app.update(Message::RibbonTab("ヘッダー/フッター"));
        let _ = app.update(Message::Header("共通ヘッダー".into()));
        app.editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line: 1, column: 0 },
            selection: None,
        });
        let _ = app.update(Message::SetWordSectionBreak(Some(
            formats::SectionStart::Next,
        )));
        let _ = app.update(Message::WordHeaderSection("2".into()));
        assert_eq!(app.header_editor.text(), "共通ヘッダー");
        let _ = app.update(Message::Header("後節専用".into()));
        assert_eq!(app.header_editor.text(), "後節専用", "{}", app.status);
        let _ = app.update(Message::WordHeaderSection("1".into()));
        assert_eq!(app.header_editor.text(), "共通ヘッダー");
        let path =
            std::env::temp_dir().join(format!("wxele-header-override-{}.docx", new_chart_id()));
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        for (index, expected) in ["共通ヘッダー", "後節専用"].into_iter().enumerate() {
            assert_eq!(
                headers::view_at(&reopened, app.word_header_target(), 0, index)
                    .unwrap()
                    .paragraphs,
                [expected]
            );
        }
        let pages =
            crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
        for (page, expected) in pages.iter().zip(["共通ヘッダー", "後節専用"]) {
            let text = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect::<String>();
            assert!(text.contains(expected), "{text}");
        }
        let _ = app.update(Message::WordHeaderSection("2".into()));
        let _ = app.update(Message::WordHeaderLink(true));
        assert_eq!(app.header_editor.text(), "共通ヘッダー");
        let _ = app.update(Message::Undo);
        assert_eq!(app.header_editor.text(), "後節専用");
        let _ = app.update(Message::Redo);
        assert_eq!(app.header_editor.text(), "共通ヘッダー");
        let _ = app.update(Message::WordHeaderLink(false));
        assert_eq!(app.header_editor.text(), "共通ヘッダー");
        let _ = app.update(Message::WordHeaderSection("1".into()));
        let _ = app.update(Message::Header("第1節の新しい内容".into()));
        let _ = app.update(Message::WordHeaderSection("2".into()));
        assert_eq!(app.header_editor.text(), "共通ヘッダー");
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let view = headers::view_at(&reopened, app.word_header_target(), 0, 1).unwrap();
        assert_eq!(view.linked_to_previous, Some(false));
        assert_eq!(view.paragraphs, ["共通ヘッダー"]);
    }
    #[test]
    fn section_page_start_applies_to_the_current_section_and_can_be_cleared() {
        let mut app = app();
        app.doc_mut().set_text("前節\n後節");
        app.sync();
        let _ = app.update(Message::RibbonTab("ヘッダー/フッター"));
        let _ = app.update(Message::Header("P".into()));
        let _ = app.update(Message::WordHeaderField(Field::Page));
        app.editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line: 1, column: 0 },
            selection: None,
        });
        let _ = app.update(Message::SetWordSectionBreak(Some(
            formats::SectionStart::Next,
        )));
        let _ = app.update(Message::SectionPageNumberDraft("17".into()));
        let _ = app.update(Message::ApplySectionPageNumber);
        let _ = app.update(Message::SectionPageNumberFormat(
            formats::docx::PageNumberFormat::LowerRoman,
        ));
        assert_eq!(
            formats::docx::section_page_number(app.doc(), 0).unwrap().1,
            None
        );
        assert_eq!(
            formats::docx::section_page_number(app.doc(), 1).unwrap().1,
            Some(17)
        );
        let path = std::env::temp_dir().join(format!(
            "wxele-section-start-number-{}.docx",
            new_chart_id()
        ));
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(
            formats::docx::section_page_number(&reopened, 1).unwrap().1,
            Some(17)
        );
        let pages =
            crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
        let text = pages[1]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>();
        assert!(text.contains("xvii"), "{text}");
        let _ = app.update(Message::SectionPageNumberDraft(String::new()));
        let _ = app.update(Message::ApplySectionPageNumber);
        assert_eq!(
            formats::docx::section_page_number(app.doc(), 1).unwrap().1,
            None
        );
        assert_eq!(
            formats::docx::section_page_number(app.doc(), 1).unwrap().2,
            Some(formats::docx::PageNumberFormat::LowerRoman)
        );
        let _ = app.update(Message::Undo);
        assert_eq!(
            formats::docx::section_page_number(app.doc(), 1).unwrap().1,
            Some(17)
        );
        use formats::docx::PageNumberFormat::*;
        let mut engine = crate::layout::TextEngine::default();
        app.editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line: 1, column: 0 },
            selection: None,
        });
        for (format, expected) in [
            (JapaneseCounting, "十七"),
            (JapaneseLegal, "壱拾七"),
            (AiueoFullWidth, "チ"),
            (IrohaFullWidth, "レ"),
            (IdeographDigital, "一七"),
            (Ganada, "다"),
            (Chosung, "ㄷ"),
        ] {
            let _ = app.update(Message::SectionPageNumberFormat(format));
            assert_eq!(
                formats::docx::section_page_number(app.doc(), 1).unwrap().2,
                Some(format)
            );
            let pages = crate::layout::pages(app.doc(), &mut engine).unwrap();
            let text = pages[1]
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect::<String>();
            assert!(text.contains(expected), "{format}: {text}");
        }
    }
    #[test]
    fn section_page_count_inserts_a_field_at_the_header_cursor() {
        let mut app = app();
        let _ = app.update(Message::RibbonTab("ヘッダー/フッター"));
        let _ = app.update(Message::Header("前🦀後".into()));
        let column = "前🦀".len();
        app.header_editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line: 0, column },
            selection: None,
        });
        let _ = app.update(Message::WordHeaderField(Field::SectionTotal));
        let expected = "前🦀〈セクション内のページ数〉後";
        assert_eq!(app.header_editor.text(), expected);
        assert_eq!(
            app.header_editor.cursor().position.column,
            "前🦀〈セクション内のページ数〉".len()
        );
        let path = std::env::temp_dir().join(format!(
            "wxele-header-section-count-{}.docx",
            new_chart_id()
        ));
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(
            headers::view(&reopened, app.word_header_target(), 0)
                .unwrap()
                .paragraphs,
            [expected]
        );
        let pages =
            crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
        assert!(
            pages[0].draws.iter().any(
                |draw| matches!(draw, crate::layout::Draw::Glyph(glyph) if glyph.unicode == "1")
            )
        );
        let _ = app.update(Message::Undo);
        assert_eq!(app.header_editor.text(), "前🦀後");
    }
    #[test]
    fn ribbon_edits_fields_formatting_and_flags_are_separate_history_steps_and_recoverable() {
        let mut app = app();
        let _ = app.update(Message::RibbonTab("ヘッダー/フッター"));
        let _ = app.update(Message::Header("前 🦀 後".into()));
        let initial = state(&app);
        let column = "前 🦀".len();
        app.header_editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line: 0, column },
            selection: None,
        });
        let _ = app.update(Message::WordHeaderField(Field::PageAndTotal));
        assert_eq!(
            app.header_editor.text(),
            "前 🦀〈ページ番号〉 / 〈総ページ数〉 後"
        );
        let fields = state(&app);
        assert_eq!(
            app.header_editor.cursor().position.column,
            column + "〈ページ番号〉 / 〈総ページ数〉".len()
        );
        let _ = app.update(Message::HeaderFontDraft("Yu Gothic".into()));
        let _ = app.update(Message::HeaderFontApply);
        let fonts = state(&app);
        assert_eq!(app.header_font, "Yu Gothic");
        let _ = app.update(Message::Undo);
        assert_eq!(state(&app), fields);
        let _ = app.update(Message::Redo);
        assert_eq!(state(&app), fonts);
        let _ = app.update(Message::DifferentFirst(true));
        assert!(
            headers::view(app.doc(), app.word_header_target(), 0)
                .unwrap()
                .first
        );
        let _ = app.update(Message::HeaderVariant("先頭".into()));
        let _ = app.update(Message::Header("FIRST".into()));
        let first = state(&app);
        let _ = app.update(Message::HeaderVariant("通常".into()));
        let _ = app.update(Message::HeaderEditor(text_editor::Action::Move(
            text_editor::Motion::DocumentEnd,
        )));
        let _ = app.update(Message::HeaderEditor(text_editor::Action::Edit(
            text_editor::Edit::Insert('!'),
        )));
        let _ = app.update(Message::Undo);
        assert_eq!(state(&app), first);
        assert!(app.header_editor.text().ends_with(" 後"));
        let recovered: Document =
            serde_json::from_slice(&serde_json::to_vec(app.doc()).unwrap()).unwrap();
        assert_eq!(
            headers::view(&recovered, app.word_header_target(), 0)
                .unwrap()
                .paragraphs[0],
            app.header_editor.text()
        );
        // Undo/redo restores auxiliary parts, not just visible body paragraphs.
        let _ = app.update(Message::Undo);
        let _ = app.update(Message::Undo);
        let _ = app.update(Message::Undo);
        let _ = app.update(Message::Undo);
        assert_eq!(state(&app), initial);
    }
    #[test]
    fn paragraph_navigation_and_rejected_partial_fields_do_not_damage_history() {
        let mut app = app();
        let _ = app.update(Message::Header("FIRST".into()));
        let _ = app.update(Message::WordHeaderEdit(Edit::AddParagraph));
        assert_eq!(app.word_header_paragraph, 1);
        let _ = app.update(Message::Header("SECOND".into()));
        let _ = app.update(Message::WordHeaderParagraph("1".into()));
        assert_eq!(app.header_editor.text(), "FIRST");
        let _ = app.update(Message::WordHeaderField(Field::Page));
        let before = state(&app);
        let count = app.tabs[0].undo.len();
        let value = app.header_editor.text().replace("ページ", "頁");
        let _ = app.update(Message::Header(value));
        assert_eq!(state(&app), before);
        assert_eq!(app.tabs[0].undo.len(), count);
        assert!(app.status.contains("全体を選択"));
        let _ = app.update(Message::WordHeaderParagraph("2".into()));
        let _ = app.update(Message::WordHeaderEdit(Edit::DeleteParagraph));
        assert_eq!(app.word_header_paragraph, 0);
        assert!(app.header_editor.text().contains("〈ページ番号〉"));
        let _ = app.update(Message::Undo);
        assert_eq!(
            headers::view(app.doc(), app.word_header_target(), 0)
                .unwrap()
                .paragraphs
                .len(),
            2
        );
    }
    #[test]
    fn deleting_header_table_paragraphs_keeps_focus_inside_the_cell() {
        let mut app = app();
        let _ = app.update(Message::Header("前".into()));
        let header = app
            .doc_mut()
            .word_parts
            .iter_mut()
            .find(|(path, _)| path.starts_with("word/header") && path.ends_with(".xml"))
            .unwrap()
            .1;
        *header = r#"<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>前</w:t></w:r></w:p><w:tbl><w:tblGrid><w:gridCol w:w="1440"/><w:gridCol w:w="1440"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:textDirection w:val="tbRl"/></w:tcPr><w:p><w:r><w:t>山</w:t></w:r></w:p><w:p><w:r><w:t>川</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>隣</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:hdr>"#.as_bytes().to_vec();
        let _ = app.update(Message::WordHeaderParagraph("2".into()));
        let _ = app.update(Message::WordHeaderEdit(Edit::DeleteParagraph));
        assert_eq!(app.word_header_paragraph, 1);
        assert_eq!(app.header_editor.text(), "川");
        let _ = app.update(Message::WordHeaderEdit(Edit::DeleteParagraph));
        assert_eq!(app.word_header_paragraph, 1);
        assert!(app.header_editor.text().is_empty());
        let path =
            std::env::temp_dir().join(format!("wxele-header-delete-{}.docx", new_chart_id()));
        app.path = path.display().to_string();
        let _ = app.update(Message::Save);
        let reopened = formats::open(&path).unwrap();
        let view = headers::view(&reopened, app.word_header_target(), 1).unwrap();
        assert_eq!(view.paragraphs, ["前", "", "隣"]);
        assert_eq!(
            view.cell_text_direction,
            Some(headers::CellTextDirection::Vertical)
        );
        std::fs::remove_file(path).unwrap();
        let _ = app.update(Message::Undo);
        assert_eq!(app.header_editor.text(), "川");
    }

    #[test]
    fn captured_save_uses_the_real_save_handler_and_retains_the_editing_target() {
        let root =
            std::env::temp_dir().join(format!("wxele-header-captured-save-{}", new_chart_id()));
        std::fs::create_dir(&root).unwrap();
        let input = root.join("text.txt");
        let output = root.join("saved.docx");
        std::fs::write(&input, "GUI Tiếng Việt ").unwrap();
        let mut app = app();
        let _ = app.update(Message::DifferentFirst(true));
        app.capture_word_header(&[
            "--capture-word-header-variant".into(),
            "先頭".into(),
            "--capture-word-header-footer".into(),
            "true".into(),
            "--capture-word-header-text-file".into(),
            input.to_string_lossy().into_owned(),
            "--capture-word-header-field".into(),
            "both".into(),
            "--capture-word-header-size".into(),
            "12".into(),
            "--capture-word-header-save".into(),
            output.to_string_lossy().into_owned(),
        ]);
        assert!(output.exists(), "{}", app.status);
        assert_eq!(app.header_variant, "先頭");
        assert!(app.header_edit_footer);
        assert_eq!(app.header_size, "12");
        assert_eq!(
            app.header_editor.text(),
            "GUI Tiếng Việt 〈ページ番号〉 / 〈総ページ数〉"
        );
        assert!(app.doc().word_parts.is_empty());
        let saved = formats::open(&output).unwrap();
        assert_eq!(
            headers::view(&saved, app.word_header_target(), 0)
                .unwrap()
                .paragraphs[0],
            app.header_editor.text()
        );
        std::fs::remove_file(input).unwrap();
        std::fs::remove_file(output).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
