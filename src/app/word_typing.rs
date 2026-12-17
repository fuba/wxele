use super::*;
use unicode_segmentation::UnicodeSegmentation;

fn copy_character_style(target: &mut Style, source: &Style) {
    target.font.clone_from(&source.font);
    target.size = source.size;
    target.bold = source.bold;
    target.italic = source.italic;
    target.underline.clone_from(&source.underline);
    target.strike = source.strike;
    target.color = source.color;
}
pub(super) fn offset(text: &str, position: text_editor::Position) -> Option<usize> {
    let mut offset = 0;
    for (line, value) in text.split('\n').enumerate() {
        if line == position.line {
            return (position.column <= value.len() && value.is_char_boundary(position.column))
                .then_some(offset + position.column);
        }
        offset += value.len() + 1;
    }
    None
}
fn expand_cluster(after: &str, mut start: usize, mut end: usize) -> std::ops::Range<usize> {
    if start == end {
        return start..end;
    }
    // A committed combining mark or ZWJ may extend an existing cluster. Apply
    // one coherent format to the complete newly formed grapheme.
    for (at, cluster) in after.grapheme_indices(true) {
        let next = at + cluster.len();
        if at < start && start < next {
            start = at;
        }
        if at < end && end < next {
            end = next;
        }
    }
    start..end
}
impl App {
    pub(super) fn word_editor_focus(&self) -> Task<Message> {
        if self.doc().kind() == Kind::Document {
            widget::operation::focus("word-editor")
        } else {
            Task::none()
        }
    }
    fn word_insertion_style(&self) -> Style {
        if self.word_text_selection().is_none()
            && let Some(style) = &self.word_typing_style
        {
            return style.clone();
        }
        let cursor = self.editor.cursor();
        let selected = cursor.selection.filter(|anchor| *anchor != cursor.position);
        let position = selected
            .map(|anchor| {
                if (anchor.line, anchor.column) < (cursor.position.line, cursor.position.column) {
                    anchor
                } else {
                    cursor.position
                }
            })
            .unwrap_or(cursor.position);
        self.word_editor
            .style_at(position.line, position.column, selected.is_none())
            .cloned()
            .unwrap_or_default()
    }
    pub(super) fn set_word_typing_style(&mut self, change: impl Fn(&mut Style)) {
        if self.doc().read_only {
            self.status = "読み取り専用の文書です".into();
            return;
        }
        let mut style = self.word_insertion_style();
        change(&mut style);
        if style.font.trim().is_empty()
            || style.font.len() > 128
            || style.font.chars().any(char::is_control)
            || !style.size.is_finite()
            || !(1. ..=409.).contains(&style.size)
        {
            self.status = "入力文字のフォント・サイズが不正です".into();
            return;
        }
        self.word_typing_style = Some(style);
        self.preview = false;
        // The next insertion starts a new history group, without modifying the
        // document or creating an empty undo step for a toolbar-only action.
        self.tabs[self.active].last_grouped_edit = None;
        self.sync_paragraph_format();
        self.status = "次に入力する文字の書式を設定しました".into();
    }
    pub(super) fn edit_word_body(&mut self, action: text_editor::Action) {
        self.edit_word_body_with_history(action, true);
    }

    pub(super) fn edit_word_body_with_history(&mut self, action: text_editor::Action, group: bool) {
        self.edit_body_action(action, group, false);
    }

    pub(super) fn insert_word_soft_break(&mut self) {
        self.edit_body_action(text_editor::Action::Edit(text_editor::Edit::Enter), false, true);
    }

    fn edit_body_action(&mut self, action: text_editor::Action, group: bool, soft_break: bool) {
        if !action.is_edit() {
            let selection_action = !matches!(action, text_editor::Action::Scroll { .. });
            let before = self.editor.cursor();
            if selection_action {
                self.word_typing_style = None;
            }
            self.editor.perform(action);
            if selection_action && self.editor.cursor() != before {
                self.tabs[self.active].last_grouped_edit = None;
            }
            self.sync_paragraph_format();
            if selection_action {
                self.sync_word_ruby_after_move(before);
            }
            return;
        }
        if self.doc().read_only {
            self.status = "読み取り専用の文書です".into();
            return;
        }
        let before = self.editor.text();
        let cursor = self.editor.cursor();
        let mut style = self.word_insertion_style();
        let insertion = matches!(
            &action,
            text_editor::Action::Edit(
                text_editor::Edit::Insert(_)
                    | text_editor::Edit::Paste(_)
                    | text_editor::Edit::Enter
            )
        );
        let paragraph_break =
            matches!(&action, text_editor::Action::Edit(text_editor::Edit::Enter));
        let selected = self.word_text_selection();
        let needs_format = self.word_typing_style.is_some()
            || selected.is_some()
            || self.doc().package.is_some()
            || self.doc().word_document_xml.is_some()
            || !self.doc().word_parts.is_empty();
        let at = offset(&before, cursor.position);
        let edit_range = selected.clone().or_else(|| {
            at.and_then(|at| match &action {
                text_editor::Action::Edit(
                    text_editor::Edit::Insert(_)
                    | text_editor::Edit::Paste(_)
                    | text_editor::Edit::Enter,
                ) => Some(at..at),
                text_editor::Action::Edit(text_editor::Edit::Backspace) => before[..at]
                    .grapheme_indices(true)
                    .next_back()
                    .map(|(start, _)| start..at),
                text_editor::Action::Edit(text_editor::Edit::Delete) => before[at..]
                    .graphemes(true)
                    .next()
                    .map(|cluster| at..at + cluster.len()),
                _ => None,
            })
        });
        let start = self
            .word_text_selection()
            .map(|range| range.start)
            .or_else(|| offset(&before, cursor.position));
        let split_paragraph = if paragraph_break && !soft_break && selected.is_none()
            && let Some(index) = self.document_paragraph_index()
            && let Content::Text(old) = &self.doc().content
        {
            let format = &old[index].format;
            let following = format.paragraph_style_id.as_deref()
                .and_then(|id| formats::docx::paragraph_styles::following(self.doc(), id));
            Some((index, old.len(), format.outline_level.is_some(), following))
        } else {
            None
        };
        self.editor.perform(action);
        let value = self.editor.text();
        if value == before && (!insertion || selected.is_none()) {
            self.sync_paragraph_format();
            self.sync_word_ruby();
            return;
        }
        let mut next = self.doc().clone();
        let crosses_boundary = edit_range.as_ref().is_some_and(|range| {
            matches!(&next.content, Content::Text(ps) if crate::formats::docx_text_edit::crosses_paragraph_boundary(ps, range))
        });
        let synchronized = next.set_text_edit_breaks(&value, edit_range, soft_break);
        let source_count = crate::formats::docx_text_edit::source_paragraph_count(&next);
        let source_error = source_count.as_ref().err().cloned();
        let source_count = source_count.ok().flatten();
        let structural_failure = matches!(&next.content, Content::Text(ps)
            if source_count.is_some_and(|count| count != ps.len() || (crosses_boundary && !synchronized)));
        let inserted = if insertion {
            start
                .zip(offset(&value, self.editor.cursor().position))
                .filter(|(start, end)| start <= end)
                .map(|(start, end)| expand_cluster(&value, start, end))
                .unwrap_or(0..0)
        } else {
            0..0
        };
        let result = if let Some(error) = source_error {
            Err(error)
        } else if structural_failure {
            Err("この構造を含む段落の追加・削除は未対応です。元の文字と書式を保持しました".into())
        } else if soft_break || inserted.is_empty() || !needs_format {
            Ok(false)
        } else {
            formats::word_selection::edit(&mut next, inserted, |s| copy_character_style(s, &style))
        };
        if let Err(error) = result {
            self.editor = text_editor::Content::with_text(&before);
            self.editor.move_to(cursor);
            self.status = error;
            return;
        }
        // Enter at a heading boundary starts body text. A soft break or a
        // split between two nonempty fragments retains the heading level.
        if let Some((index, count, heading, following)) = split_paragraph
            && let Content::Text(paragraphs) = &next.content
            && paragraphs.len() == count + 1
        {
            let at_end = paragraphs[index + 1].text.is_empty();
            let at_start = paragraphs[index].text.is_empty();
            if at_end && let Some(id) = following {
                let body = index + 1;
                if let Err(error) = formats::docx::paragraph_styles::apply(
                    &mut next, body..body + 1, &id, false,
                ) {
                    self.editor = text_editor::Content::with_text(&before);
                    self.editor.move_to(cursor);
                    self.status = error;
                    return;
                }
                if let Content::Text(ps) = &next.content {
                    style = ps[body].style.clone();
                }
            } else if heading && (at_start || at_end)
                && let Content::Text(ps) = &mut next.content
            {
                let body = if at_end { index + 1 } else { index };
                let format = &mut ps[body].format;
                format.outline_level = None;
                format.pagination.keep_next = false;
                format.pagination.keep_lines = false;
            }
        }
        self.checkpoint_with_body_cursor(group, Some(cursor));
        self.tabs[self.active].doc = next;
        if paragraph_break {
            self.word_typing_style = Some(style);
        }
        self.persist();
        self.sync_paragraph_format();
        self.sync_word_ruby();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    fn app(text: &str) -> App {
        let mut doc = Document::new(Kind::Document);
        doc.set_text(text);
        doc.dirty = false;
        App::from_tabs(
            vec![Tab::new(doc)],
            0,
            String::new(),
            PathBuf::new(),
            Some(PathBuf::from("typing-test.png")),
        )
    }
    fn action(app: &mut App, action: text_editor::Action) {
        let _ = app.update(Message::Editor(action));
    }
    #[test]
    fn undo_keeps_the_first_typing_position_and_separates_caret_moves() {
        use text_editor::{Action, Edit, Motion};
        let mut app = app("表紙\n東京😀\n末尾");
        action(&mut app, Action::Move(Motion::DocumentEnd));
        let start = app.editor.cursor();
        for ch in ['甲', '乙'] {
            action(&mut app, Action::Edit(Edit::Insert(ch)));
        }
        assert_eq!(app.tabs[0].undo.len(), 1);
        let end = app.editor.cursor();
        action(&mut app, Action::Move(Motion::Left));
        let middle = app.editor.cursor();
        action(&mut app, Action::Edit(Edit::Insert('中')));
        let inserted = app.editor.cursor();
        assert_eq!(app.doc().text(), "表紙\n東京😀\n末尾甲中乙");
        let _ = app.update(Message::Undo);
        assert_eq!(app.editor.cursor(), middle);
        assert_eq!(app.doc().text(), "表紙\n東京😀\n末尾甲乙");
        let _ = app.update(Message::Redo);
        assert_eq!(app.editor.cursor(), inserted);
        let _ = app.update(Message::Undo);
        action(&mut app, Action::Move(Motion::DocumentEnd));
        assert_eq!(app.editor.cursor(), end);
        let _ = app.update(Message::Undo);
        assert_eq!(app.editor.cursor(), start);
        assert_eq!(app.doc().text(), "表紙\n東京😀\n末尾");
        let _ = app.update(Message::Redo);
        assert_eq!(app.editor.cursor(), end);
    }

    #[test]
    fn undo_restores_reverse_multiline_selection_after_paste() {
        use text_editor::{Action, Edit, Motion};
        let mut app = app("案内\n東京😀\nHà Nội");
        action(&mut app, Action::Move(Motion::DocumentEnd));
        action(&mut app, Action::Select(Motion::Home));
        action(&mut app, Action::Select(Motion::Left));
        action(&mut app, Action::Select(Motion::Left));
        let selected = app.editor.cursor();
        let range = app.word_text_selection().unwrap();
        assert_eq!(&app.doc().text()[range.clone()], "😀\nHà Nội");
        action(&mut app, Action::Edit(Edit::Paste(Arc::new("支店".into()))));
        let after = app.editor.cursor();
        assert_eq!(app.doc().text(), "案内\n東京支店");
        let _ = app.update(Message::Undo);
        assert_eq!(app.editor.cursor(), selected);
        assert_eq!(app.word_text_selection(), Some(range));
        let _ = app.update(Message::Redo);
        assert_eq!(app.editor.cursor(), after);
        assert!(app.word_text_selection().is_none());
    }

    fn glyphs(app: &App) -> Vec<crate::layout::Glyph> {
        crate::layout::pages(app.doc(), &mut crate::layout::TextEngine::default())
            .unwrap()
            .into_iter()
            .flat_map(|p| p.draws)
            .filter_map(|d| {
                if let crate::layout::Draw::Glyph(g) = d {
                    Some(g)
                } else {
                    None
                }
            })
            .collect()
    }
    #[test]
    fn toolbar_without_selection_formats_only_actual_inserted_duplicate_and_is_undoable() {
        let mut app = app("AA");
        let _ = app.update(Message::FontSize("24".into()));
        let _ = app.update(Message::Bold);
        assert_eq!(app.doc().text(), "AA");
        assert!(!app.doc().dirty);
        assert!(app.tabs[0].undo.is_empty());
        assert_eq!(app.font_size, "24");
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Insert('A')),
        );
        assert_eq!(app.doc().text(), "AAA");
        let g = glyphs(&app);
        assert_eq!(g.len(), 3);
        assert_eq!(g[0].size, 24.);
        assert!(g[0].weight.0 >= 600);
        assert!(g[1..].iter().all(|g| g.size != 24. && g.weight.0 < 600));
        assert_eq!(app.tabs[0].undo.len(), 1);
        let _ = app.update(Message::Undo);
        assert_eq!(app.doc().text(), "AA");
        assert_eq!(app.font_size, "24");
        let pending = app.word_typing_style.as_ref().unwrap();
        assert!(pending.bold && pending.size == 24.);
        assert!(glyphs(&app).iter().all(|g| g.size != 24. && g.weight.0 < 600));
        let _ = app.update(Message::Redo);
        assert_eq!(app.doc().text(), "AAA");
        let g = glyphs(&app);
        assert!(g[0].weight.0 >= 600);
        assert!(g[1..].iter().all(|g| g.weight.0 < 600));
        let path = std::env::temp_dir().join(format!("wxele-typing-{}.docx", new_chart_id()));
        app.path = path.display().to_string();
        let _ = app.update(Message::Save);
        assert!(!app.doc().dirty, "{}", app.status);
        let reopened = formats::open(&path).unwrap();
        let settings = super::super::word_editor::Settings::read(&reopened).unwrap();
        assert_eq!(settings.style_at(0, 0, false).unwrap().size, 24.);
        assert_ne!(settings.style_at(0, 1, false).unwrap().size, 24.);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn committed_japanese_emoji_and_combining_marks_keep_typing_format() {
        let mut app = app("LR");
        action(
            &mut app,
            text_editor::Action::Move(text_editor::Motion::Right),
        );
        let _ = app.update(Message::FontSize("18".into()));
        let _ = app.update(Message::Bold);
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new("日本🦀".into()))),
        );
        for ch in ['e', '\u{301}', '👩', '\u{200d}', '💻'] {
            action(
                &mut app,
                text_editor::Action::Edit(text_editor::Edit::Insert(ch)),
            );
        }
        assert_eq!(app.doc().text(), "L日本🦀e\u{301}👩\u{200d}💻R");
        let g = glyphs(&app);
        assert_eq!(
            g.iter().map(|g| g.unicode.as_str()).collect::<String>(),
            app.doc().text()
        );
        assert!(
            g.iter()
                .filter(|g| g.unicode == "L" || g.unicode == "R")
                .all(|g| g.size != 18. && g.weight.0 < 600)
        );
        assert!(
            g.iter()
                .filter(|g| g.unicode != "L" && g.unicode != "R")
                .all(|g| g.size == 18. && g.weight.0 >= 600)
        );
        if let Some(output) = std::env::var_os("WXELE_WORD_TYPING_QA_DIR") {
            let output = PathBuf::from(output);
            std::fs::create_dir_all(&output).unwrap();
            let path = output.join("typing.docx");
            let mut doc = app.doc().clone();
            formats::save(&mut doc, &path).unwrap();
            let doc = formats::open(&path).unwrap();
            let mut engine = crate::layout::TextEngine::default();
            let pages = crate::layout::pages(&doc, &mut engine).unwrap();
            assert_eq!(pages.len(), 1);
            assert_eq!(
                crate::pdf::export(&pages, &mut engine, &output.join("typing.pdf")).unwrap(),
                0
            );
            let (w, h, pixels) = engine.raster(&pages[0], 4.);
            ::image::save_buffer(
                output.join("typing-engine.png"),
                &pixels,
                w,
                h,
                ::image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
    #[test]
    fn insertion_inherits_double_underline_and_movement_clears_explicit_style() {
        let mut app = app("ABC");
        formats::word_selection::edit(app.doc_mut(), 1..2, |s| {
            s.italic = true;
            s.underline = "double".into();
        })
        .unwrap();
        app.sync();
        for _ in 0..2 {
            action(
                &mut app,
                text_editor::Action::Move(text_editor::Motion::Right),
            );
        }
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Insert('X')),
        );
        assert_eq!(app.doc().text(), "ABXC");
        let style = app.word_editor.style_at(0, 2, false).unwrap();
        assert!(style.italic);
        assert_eq!(style.underline, "double");
        let _ = app.update(Message::Bold);
        assert!(app.word_typing_style.as_ref().unwrap().bold);
        action(&mut app, text_editor::Action::Scroll { lines: 1 });
        assert!(app.word_typing_style.is_some());
        action(
            &mut app,
            text_editor::Action::Move(text_editor::Motion::DocumentEnd),
        );
        assert!(app.word_typing_style.is_none());
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Insert('Y')),
        );
        let style = app.word_editor.style_at(0, 4, false).unwrap();
        assert!(!style.italic);
        assert!(!style.bold);
        assert_eq!(style.underline, "none");
    }
    #[test]
    fn deleting_first_styled_text_keeps_remaining_summary_and_run_styles() {
        let mut app = app("ABC");
        formats::word_selection::edit(app.doc_mut(), 0..1, |s| s.bold = true).unwrap();
        formats::word_selection::edit(app.doc_mut(), 1..2, |s| s.italic = true).unwrap();
        app.sync();
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Delete),
        );
        assert_eq!(app.doc().text(), "BC");
        assert!(app.word_editor.style_at(0, 0, false).unwrap().italic);
        assert!(!app.word_editor.style_at(0, 0, false).unwrap().bold);
        assert!(!app.word_editor.style_at(0, 1, false).unwrap().italic);
        let path =
            std::env::temp_dir().join(format!("wxele-delete-summary-{}.docx", new_chart_id()));
        let mut doc = app.doc().clone();
        formats::save(&mut doc, &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        let settings = super::super::word_editor::Settings::read(&reopened).unwrap();
        assert!(settings.style_at(0, 0, false).unwrap().italic);
        assert!(!settings.style_at(0, 1, false).unwrap().italic);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn read_only_and_field_paragraph_enter_leave_text_cursor_and_history_unchanged() {
        let mut app = app("A");
        app.doc_mut().read_only = true;
        let _ = app.update(Message::Bold);
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Insert('B')),
        );
        assert_eq!(app.doc().text(), "A");
        assert_eq!(app.editor.text(), "A");
        assert!(app.tabs[0].undo.is_empty());
        app.doc_mut().read_only = false;
        app.doc_mut().word_document_xml = Some(Arc::new(String::from(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:fldSimple w:instr="PAGE"><w:r><w:t>A</w:t></w:r></w:fldSimple></w:p></w:body></w:document>"#,
        )));
        app.sync();
        let xml = app.doc().word_document_xml.clone();
        let cursor = app.editor.cursor();
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Enter),
        );
        assert_eq!(app.editor.text(), "A");
        assert_eq!(app.doc().word_document_xml, xml);
        assert_eq!(app.editor.cursor().position, cursor.position);
        assert!(app.tabs[0].undo.is_empty());
    }
    #[test]
    fn pagination_and_line_number_flags_apply_to_selected_paragraphs() {
        let mut app = app("甲\n乙\n丙");
        app.editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line: 2, column: 0 },
            selection: Some(text_editor::Position { line: 0, column: 0 }),
        });
        for (kind, value) in [(0, true), (1, true), (2, false), (1, true)] {
            let _ = app.update(Message::ParagraphPagination(kind, value));
        }
        let _ = app.update(Message::SuppressParagraphLineNumbers(true));
        assert_eq!(app.tabs[0].undo.len(), 4);
        let path =
            std::env::temp_dir().join(format!("wxele-pagination-range-{}.docx", new_chart_id()));
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let Content::Text(paragraphs) = &reopened.content else {
            panic!()
        };
        for paragraph in &paragraphs[..2] {
            assert_eq!(
                paragraph.format.pagination,
                ParagraphPagination {
                    keep_next: true,
                    keep_lines: true,
                    widow_control: false,
                }
            );
            assert!(paragraph.format.suppress_line_numbers);
        }
        assert_eq!(paragraphs[2].format, ParagraphFormat::default());
        let _ = app.update(Message::Undo);
        let Content::Text(paragraphs) = &app.doc().content else {
            panic!()
        };
        assert!(paragraphs.iter().all(|p| !p.format.suppress_line_numbers));
        assert!(
            paragraphs[..2]
                .iter()
                .all(|p| p.format.pagination.keep_lines)
        );
    }
    #[test]
    fn indent_validation_uses_column_and_table_cell_widths() {
        let mut app = app("A\nB");
        let mut package = formats::docx::write(app.doc()).unwrap();
        package.parts.insert(
            "word/document.xml".into(),
            br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>A</w:t></w:r></w:p><w:tbl><w:tblPr><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="1800"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:sectPr><w:cols w:num="2" w:space="720"/></w:sectPr></w:body></w:document>"#.to_vec(),
        );
        *app.doc_mut() = formats::docx::read(package).unwrap();
        app.sync();
        let _ = app.update(Message::ParagraphIndentDraft(false, "260".into()));
        let _ = app.update(Message::ApplyParagraphIndent);
        assert!(app.status.contains("幅"), "{}", app.status);
        assert!(app.tabs[0].undo.is_empty());

        app.editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line: 1, column: 1 },
            selection: Some(text_editor::Position { line: 0, column: 0 }),
        });
        let _ = app.update(Message::ParagraphIndentDraft(false, "100".into()));
        let _ = app.update(Message::ApplyParagraphIndent);
        assert!(app.tabs[0].undo.is_empty());
        let _ = app.update(Message::ParagraphIndentDraft(false, "30".into()));
        let _ = app.update(Message::ApplyParagraphIndent);
        assert_eq!(app.tabs[0].undo.len(), 1);
        let Content::Text(paragraphs) = &app.doc().content else {
            panic!()
        };
        assert!(paragraphs.iter().all(|p| p.format.indent.left == 30.));
        assert!(
            !crate::layout::pages(app.doc(), &mut crate::layout::TextEngine::default())
                .unwrap()
                .is_empty()
        );
    }
    #[test]
    fn character_indents_apply_atomically_to_selected_paragraphs_of_different_sizes() {
        let mut app = app("甲\n乙\n丙");
        if let Content::Text(paragraphs) = &mut app.doc_mut().content {
            paragraphs[0].style.size = 10.;
            paragraphs[1].style.size = 20.;
        }
        app.doc_mut().dirty = false;
        app.sync();
        app.editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line: 2, column: 0 },
            selection: Some(text_editor::Position { line: 0, column: 0 }),
        });
        let _ = app.update(Message::ParagraphIndentUnit("文字"));
        let _ = app.update(Message::ParagraphIndentDraft(false, "30".into()));
        let _ = app.update(Message::ApplyParagraphIndent);
        assert!(app.tabs[0].undo.is_empty());
        assert!(!app.doc().dirty);
        let _ = app.update(Message::ParagraphIndentDraft(false, "2".into()));
        let _ = app.update(Message::ParagraphFirstIndentDraft("-1".into()));
        let _ = app.update(Message::ApplyParagraphIndent);
        assert_eq!(app.tabs[0].undo.len(), 1);

        let path = std::env::temp_dir().join(format!("wxele-indent-range-{}.docx", new_chart_id()));
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let Content::Text(paragraphs) = &reopened.content else {
            panic!()
        };
        for (paragraph, size) in paragraphs[..2].iter().zip([10., 20.]) {
            let indent = paragraph.format.indent;
            assert_eq!(indent.left_chars, Some(2.));
            assert_eq!(indent.first_line_chars, Some(-1.));
            assert_eq!(indent.points(paragraph.style.size).left, size * 2.);
            assert_eq!(indent.points(paragraph.style.size).first_line, -size);
        }
        assert_eq!(paragraphs[2].format.indent, ParagraphIndent::default());
        let _ = app.update(Message::Undo);
        let Content::Text(paragraphs) = &app.doc().content else {
            panic!()
        };
        assert!(
            paragraphs
                .iter()
                .all(|p| p.format.indent == ParagraphIndent::default())
        );
    }
    #[test]
    fn alignment_and_spacing_apply_to_the_selected_paragraphs_only() {
        let mut app = app("甲\n乙\n丙");
        app.editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line: 2, column: 0 },
            selection: Some(text_editor::Position { line: 0, column: 0 }),
        });
        let _ = app.update(Message::ParagraphAlign(ParagraphAlignment::Right));
        let _ = app.update(Message::ParagraphBeforeDraft("8".into()));
        let _ = app.update(Message::ParagraphAfterDraft("10".into()));
        let _ = app.update(Message::ParagraphLineDraft("2".into()));
        let _ = app.update(Message::ApplyParagraphSpacing);
        assert_eq!(app.tabs[0].undo.len(), 2);
        let path =
            std::env::temp_dir().join(format!("wxele-paragraph-range-{}.docx", new_chart_id()));
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let Content::Text(paragraphs) = &reopened.content else {
            panic!()
        };
        for paragraph in &paragraphs[..2] {
            assert_eq!(paragraph.format.alignment, ParagraphAlignment::Right);
            assert_eq!(paragraph.format.before, 8.);
            assert_eq!(paragraph.format.after, Some(10.));
            assert_eq!(
                paragraph.format.line,
                Some(ParagraphLineSpacing::Multiple(2.))
            );
        }
        assert_eq!(paragraphs[2].format, ParagraphFormat::default());
        let _ = app.update(Message::Undo);
        let Content::Text(paragraphs) = &app.doc().content else {
            panic!()
        };
        assert!(
            paragraphs[..2]
                .iter()
                .all(|p| p.format.before == 0. && p.format.alignment == ParagraphAlignment::Right)
        );
    }
    #[test]
    fn ribbon_tab_applies_once_to_selected_paragraphs_before_the_end_boundary() {
        let mut app = app("甲\t乙\n丙\t丁\n戊\t己");
        app.editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line: 2, column: 0 },
            selection: Some(text_editor::Position {
                line: 0,
                column: "甲".len(),
            }),
        });
        assert_eq!(app.document_paragraph_range(), Some(0..2));
        let _ = app.update(Message::WordParagraphTabPosition("64".into()));
        let _ = app.update(Message::ApplyWordParagraphTab(false));
        assert_eq!(app.tabs[0].undo.len(), 1);
        let path =
            std::env::temp_dir().join(format!("wxele-selection-tabs-{}.docx", new_chart_id()));
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let positions = |doc: &Document| {
            let Content::Text(paragraphs) = &doc.content else {
                panic!()
            };
            paragraphs
                .iter()
                .map(|p| p.format.tabs.first().map(|tab| tab.position))
                .collect::<Vec<_>>()
        };
        assert_eq!(positions(&reopened), [Some(64.), Some(64.), None]);
        let _ = app.update(Message::Undo);
        assert_eq!(positions(app.doc()), [None, None, None]);
        let _ = app.update(Message::Redo);
        assert_eq!(positions(app.doc()), [Some(64.), Some(64.), None]);
    }
    #[test]
    fn ribbon_paragraph_tabs_override_and_clear_inherited_stops_locally() {
        let mut app = app("A\tB\nC\tD");
        let mut package = formats::docx::write(app.doc()).unwrap();
        package.parts.insert(
            "word/styles.xml".into(),
            br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:pPrDefault><w:pPr><w:tabs><w:tab w:val="left" w:pos="960"/></w:tabs></w:pPr></w:pPrDefault></w:docDefaults></w:styles>"#.to_vec(),
        );
        *app.doc_mut() = formats::docx::read(package).unwrap();
        app.sync();
        let positions = |doc: &Document| {
            let Content::Text(paragraphs) = &doc.content else {
                panic!()
            };
            paragraphs
                .iter()
                .map(|p| p.format.tabs.iter().map(|t| t.position).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        assert_eq!(positions(app.doc()), [vec![48.], vec![48.]]);
        let _ = app.update(Message::WordParagraphTabPosition("72".into()));
        let _ = app.update(Message::WordParagraphTabLeader("点線"));
        let _ = app.update(Message::ApplyWordParagraphTab(false));
        assert_eq!(positions(app.doc()), [vec![48., 72.], vec![48.]]);
        let _ = app.update(Message::WordParagraphTabPosition("48".into()));
        let _ = app.update(Message::ApplyWordParagraphTab(true));
        assert_eq!(positions(app.doc()), [vec![72.], vec![48.]]);
        let glyphs = glyphs(&app);
        let x = |text| glyphs.iter().find(|g| g.unicode == text).unwrap().x;
        assert!((x("B") - x("A") - 72.).abs() < 0.05);
        assert!((x("D") - x("C") - 48.).abs() < 0.05);
        let _ = app.update(Message::Undo);
        assert_eq!(positions(app.doc()), [vec![48., 72.], vec![48.]]);
        let _ = app.update(Message::Redo);
        let path =
            std::env::temp_dir().join(format!("wxele-paragraph-tab-{}.docx", new_chart_id()));
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(positions(&reopened), [vec![72.], vec![48.]]);
        let Content::Text(paragraphs) = &reopened.content else {
            panic!()
        };
        assert_eq!(paragraphs[0].format.tabs[0].leader, Some(TabLeader::Dot));
    }
    #[test]
    fn ribbon_tab_interval_updates_layout_and_round_trips_through_history_and_save() {
        let mut app = app("A\tB");
        let advance = |app: &App| {
            let glyphs = glyphs(app);
            let x = |text| glyphs.iter().find(|glyph| glyph.unicode == text).unwrap().x;
            x("B") - x("A")
        };
        assert!((advance(&app) - 36.).abs() < 0.05);
        let _ = app.update(Message::WordTabIntervalDraft("0".into()));
        let _ = app.update(Message::ApplyWordTabInterval);
        assert!(!app.doc().dirty);
        assert!(app.tabs[0].undo.is_empty());

        let _ = app.update(Message::WordTabIntervalDraft("25.25".into()));
        let _ = app.update(Message::ApplyWordTabInterval);
        assert!((advance(&app) - 25.25).abs() < 0.05);
        assert_eq!(app.tabs[0].undo.len(), 1);
        let _ = app.update(Message::Undo);
        assert!((advance(&app) - 36.).abs() < 0.05);
        let _ = app.update(Message::Redo);
        assert!((advance(&app) - 25.25).abs() < 0.05);

        let path = std::env::temp_dir().join(format!("wxele-tab-interval-{}.docx", new_chart_id()));
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(
            formats::word_headers::default_tab_interval(&reopened).unwrap(),
            25.25
        );
        *app.doc_mut() = reopened;
        assert!((advance(&app) - 25.25).abs() < 0.05);
    }
    #[test]
    fn pasted_tab_keeps_the_saved_stop_and_preserves_adjacent_run_style() {
        let mut app = app("甲乙");
        let mut package = formats::docx::write(app.doc()).unwrap();
        package.parts.insert(
            "word/document.xml".into(),
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:tabs><w:tab w:val="left" w:pos="1440"/></w:tabs></w:pPr><w:r><w:t>甲</w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>乙</w:t></w:r></w:p></w:body></w:document>"#.as_bytes().to_vec(),
        );
        *app.doc_mut() = formats::docx::read(package).unwrap();
        app.sync();
        action(
            &mut app,
            text_editor::Action::Move(text_editor::Motion::Right),
        );
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new("\t".into()))),
        );
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Insert('X')),
        );
        assert_eq!(app.doc().text(), "甲\tX乙");
        let glyphs = glyphs(&app);
        let x = |text| glyphs.iter().find(|g| g.unicode == text).unwrap().x;
        assert!((x("X") - x("甲") - 72.).abs() < 1.);
        let path = std::env::temp_dir().join(format!("wxele-word-tab-{}.docx", new_chart_id()));
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(reopened.text(), "甲\tX乙");
        let root = formats::word_document(&reopened).unwrap().unwrap();
        let mut tabs = Vec::new();
        root.all("tab", &mut tabs);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].attr("w:pos"), Some("1440"));
        assert!(tabs[1].attrs.is_empty());
        let settings = super::super::word_editor::Settings::read(&reopened).unwrap();
        assert!(!settings.style_at(0, "甲\t".len(), false).unwrap().italic);
        assert!(settings.style_at(0, "甲\tX".len(), false).unwrap().italic);
    }
    #[test]
    fn multiline_replacement_with_same_paragraph_count_preserves_suffix_style() {
        let mut app = app("甲A\n中\nB乙\n末");
        let suffix = "甲A\n中\nB".len();
        formats::word_selection::edit(app.doc_mut(), suffix..suffix + "乙".len(), |s| {
            s.italic = true;
        })
        .unwrap();
        app.sync();
        action(
            &mut app,
            text_editor::Action::Move(text_editor::Motion::Right),
        );
        for _ in 0..5 {
            action(
                &mut app,
                text_editor::Action::Select(text_editor::Motion::Right),
            );
        }
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new("一\n🦀\n二".into()))),
        );
        assert_eq!(app.doc().text(), "甲一\n🦀\n二乙\n末", "{}", app.status);
        assert_eq!(app.tabs[0].undo.len(), 1);
        let path =
            std::env::temp_dir().join(format!("wxele-word-replace-lines-{}.docx", new_chart_id()));
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(reopened.text(), app.doc().text());
        let settings = super::super::word_editor::Settings::read(&reopened).unwrap();
        assert!(!settings.style_at(2, 0, false).unwrap().italic);
        assert!(settings.style_at(2, "二".len(), false).unwrap().italic);
    }
    #[test]
    fn replacing_a_selection_across_three_paragraphs_keeps_the_unselected_runs() {
        let mut app = app("甲A\n中\nB乙\n末");
        formats::word_selection::edit(app.doc_mut(), 0.."甲".len(), |s| s.bold = true).unwrap();
        let suffix = "甲A\n中\nB".len();
        formats::word_selection::edit(app.doc_mut(), suffix..suffix + "乙".len(), |s| {
            s.italic = true;
        })
        .unwrap();
        app.sync();
        action(
            &mut app,
            text_editor::Action::Move(text_editor::Motion::Right),
        );
        for _ in 0..5 {
            action(
                &mut app,
                text_editor::Action::Select(text_editor::Motion::Right),
            );
        }
        assert_eq!(app.word_text_selection(), Some("甲".len()..suffix));
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new("🦀".into()))),
        );
        assert_eq!(app.doc().text(), "甲🦀乙\n末", "{}", app.status);
        assert_eq!(app.tabs[0].undo.len(), 1);
        let path =
            std::env::temp_dir().join(format!("wxele-word-selection-{}.docx", new_chart_id()));
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(reopened.text(), "甲🦀乙\n末");
        let settings = super::super::word_editor::Settings::read(&reopened).unwrap();
        assert!(settings.style_at(0, 0, false).unwrap().bold);
        assert!(settings.style_at(0, "甲🦀".len(), false).unwrap().italic);
        let _ = app.update(Message::Undo);
        assert_eq!(app.doc().text(), "甲A\n中\nB乙\n末");
    }
    #[test]
    fn table_cell_paragraphs_split_and_merge_without_crossing_cell_boundaries() {
        let mut app = app("甲乙\n隣");
        let mut package = formats::docx::write(app.doc()).unwrap();
        const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
        package.parts.insert(
            "word/document.xml".into(),
            format!(r#"<w:document xmlns:w="{W}"><w:body><w:tbl><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="1800"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:shd w:fill="FFDD99"/></w:tcPr><w:p><w:r><w:t>甲</w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>乙</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>隣</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#).into_bytes(),
        );
        *app.doc_mut() = formats::docx::read(package).unwrap();
        app.sync();
        action(
            &mut app,
            text_editor::Action::Move(text_editor::Motion::Right),
        );
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Enter),
        );
        assert_eq!(app.doc().text(), "甲\n乙\n隣", "{}", app.status);
        let glyphs = glyphs(&app);
        let glyph = |text| glyphs.iter().find(|g| g.unicode == text).unwrap();
        assert!(glyph("乙").y > glyph("甲").y);
        assert!(glyph("隣").x > glyph("乙").x);

        let path =
            std::env::temp_dir().join(format!("wxele-cell-paragraph-{}.docx", new_chart_id()));
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(reopened.text(), "甲\n乙\n隣");
        let settings = super::super::word_editor::Settings::read(&reopened).unwrap();
        assert!(settings.style_at(1, 0, false).unwrap().italic);
        let xml = formats::word_document(&reopened).unwrap().unwrap();
        let row = xml
            .child_ns("body", W)
            .unwrap()
            .child_ns("tbl", W)
            .unwrap()
            .child_ns("tr", W)
            .unwrap();
        let cells: Vec<_> = row.elements().filter(|e| e.local() == "tc").collect();
        assert_eq!(cells.len(), 2);
        assert_eq!(cells[0].elements().filter(|e| e.local() == "p").count(), 2);
        assert_eq!(cells[1].elements().filter(|e| e.local() == "p").count(), 1);
        assert_eq!(
            cells[0]
                .child_ns("tcPr", W)
                .unwrap()
                .child_ns("shd", W)
                .unwrap()
                .attr("w:fill"),
            Some("FFDD99")
        );

        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Backspace),
        );
        assert_eq!(app.doc().text(), "甲乙\n隣", "{}", app.status);
        assert!(
            app.word_editor
                .style_at(0, "甲".len(), false)
                .unwrap()
                .italic
        );
        action(
            &mut app,
            text_editor::Action::Move(text_editor::Motion::Right),
        );
        let history = app.tabs[0].undo.len();
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Delete),
        );
        assert_eq!(app.doc().text(), "甲乙\n隣");
        assert_eq!(app.tabs[0].undo.len(), history);
        action(
            &mut app,
            text_editor::Action::Select(text_editor::Motion::Right),
        );
        assert_eq!(
            app.word_text_selection(),
            Some("甲乙".len().."甲乙\n".len())
        );
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new("X\nY".into()))),
        );
        assert_eq!(app.doc().text(), "甲乙\n隣");
        assert_eq!(app.tabs[0].undo.len(), history);
    }
    #[test]
    fn multiline_paste_keeps_existing_runs_and_section_in_one_undo_step() {
        let mut app = app("甲乙\n次節");
        let mut package = formats::docx::write(app.doc()).unwrap();
        package.parts.insert(
            "word/document.xml".into(),
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>甲</w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>乙</w:t></w:r></w:p><w:p><w:r><w:t>次節</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#.as_bytes().to_vec(),
        );
        *app.doc_mut() = formats::docx::read(package).unwrap();
        app.sync();
        action(
            &mut app,
            text_editor::Action::Move(text_editor::Motion::Right),
        );
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new(
                "あ\n🦀\t例\n\nい".into(),
            ))),
        );
        let expected = "甲あ\n🦀\t例\n\nい乙\n次節";
        assert_eq!(app.doc().text(), expected, "{}", app.status);
        assert_eq!(app.tabs[0].undo.len(), 1);
        let _ = app.update(Message::Undo);
        assert_eq!(app.doc().text(), "甲乙\n次節");
        let _ = app.update(Message::Redo);
        assert_eq!(app.doc().text(), expected);

        let path = std::env::temp_dir().join(format!("wxele-multiline-{}.docx", new_chart_id()));
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(reopened.text(), expected);
        let settings = super::super::word_editor::Settings::read(&reopened).unwrap();
        assert!(settings.style_at(0, 0, false).unwrap().bold);
        assert!(settings.style_at(3, "い".len(), false).unwrap().italic);
        let xml = formats::word_document(&reopened).unwrap().unwrap();
        let sections = formats::docx::page_sections(&xml);
        assert_eq!(
            sections.iter().map(|(end, _)| *end).collect::<Vec<_>>(),
            [4, 5]
        );
    }
    #[test]
    fn enter_at_heading_boundary_keeps_new_body_out_of_bookmarks() {
        for ext in ["docx", "doc"] {
            let mut app = app("概要\n次章");
            let _ = app.update(Message::ParagraphOutline(Some(1)));
            let _ = app.update(Message::ParagraphPagination(0, true));
            let _ = app.update(Message::ParagraphPagination(1, true));
            let path = std::env::temp_dir().join(format!("heading-{}.{ext}", new_chart_id()));
            formats::save(app.doc_mut(), &path).unwrap();
            *app.doc_mut() = formats::open(&path).unwrap();
            app.sync();
            action(&mut app, text_editor::Action::Move(text_editor::Motion::End));
            action(&mut app, text_editor::Action::Edit(text_editor::Edit::Enter));
            assert_eq!(app.doc().text(), "概要\n\n次章", "{ext}: {}", app.status);
            let _ = app.update(Message::Undo);
            assert_eq!(app.doc().text(), "概要\n次章");
            let _ = app.update(Message::Redo);
            app.editor.move_to(text_editor::Cursor {
                position: text_editor::Position { line: 1, column: 0 },
                selection: None,
            });
            action(&mut app, text_editor::Action::Edit(text_editor::Edit::Insert('文')));
            formats::save(app.doc_mut(), &path).unwrap();
            let reopened = formats::open(&path).unwrap();
            std::fs::remove_file(path).unwrap();
            let Content::Text(ps) = &reopened.content else { panic!() };
            assert_eq!(reopened.text(), "概要\n文\n次章");
            assert!(ps[0].format.pagination.keep_next && ps[0].format.pagination.keep_lines);
            assert!(!ps[1].format.pagination.keep_next && !ps[1].format.pagination.keep_lines);
            assert_eq!(ps.iter().map(|p| p.format.outline_level).collect::<Vec<_>>(),
                [Some(1), None, None], "{ext}");
        }
    }

    #[test]
    fn heading_keeps_its_new_body_but_not_the_following_section() {
        let mut app = app("前\n章\n次");
        app.editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line: 1, column: "章".len() },
            selection: None,
        });
        let _ = app.update(Message::ParagraphOutline(Some(0)));
        let _ = app.update(Message::ParagraphPagination(0, true));
        action(&mut app, text_editor::Action::Edit(text_editor::Edit::Enter));
        action(&mut app, text_editor::Action::Edit(text_editor::Edit::Insert('文')));
        for (height, expected) in [(210., vec!["前章文", "次"]), (280., vec!["前", "章文", "次"])] {
            let Content::Text(ps) = &mut app.doc_mut().content else { panic!() };
            for p in ps {
                p.format.line = Some(ParagraphLineSpacing::Exact(height));
                p.format.ignore_document_grid = true;
            }
            let pages = crate::layout::pages(app.doc(), &mut crate::layout::TextEngine::default()).unwrap();
            let printed = pages.iter().map(|page| page.draws.iter().filter_map(|draw| match draw {
                crate::layout::Draw::Glyph(g) => Some(g.unicode.as_str()),
                _ => None,
            }).collect::<String>()).collect::<Vec<_>>();
            assert_eq!(printed, expected, "{height}");
        }
    }

    #[test]
    fn enter_after_named_heading_switches_typing_to_body() {
        use text_editor::{Action, Edit, Motion};
        let mut app = app("概要");
        let choice = formats::docx::paragraph_styles::choices(app.doc()).unwrap()
            .into_iter().find(|s| s.id == "Heading1").unwrap();
        let _ = app.update(Message::WordParagraphStyle(choice));
        action(&mut app, Action::Move(Motion::DocumentEnd));
        action(&mut app, Action::Edit(Edit::Enter));
        assert_eq!(app.doc().text(), "概要\n", "{}", app.status);
        assert!(!app.word_insertion_style().bold);
        action(&mut app, Action::Edit(Edit::Paste(Arc::new("本文".into()))));
        let reopened = formats::docx::read(formats::docx::write(app.doc()).unwrap()).unwrap();
        for doc in [app.doc(), &reopened] {
            let Content::Text(ps) = &doc.content else { panic!() };
            assert_eq!(ps[0].format.outline_level, Some(0));
            assert_eq!(ps[1].format.paragraph_style_id.as_deref(), Some("Normal"));
            assert_eq!(ps[1].format.outline_level, None);
            assert_eq!(ps[1].text, "本文");
            assert!(!ps[1].style.bold);
            assert!(ps[1].style.size < ps[0].style.size);
        }
    }

    #[test]
    fn heading_split_preserves_text_levels_and_soft_breaks() {
        for (column, soft, expected) in [
            (0, false, vec![None, Some(2)]),
            ("東".len(), false, vec![Some(2), Some(2)]),
            ("東京".len(), true, vec![Some(2)]),
        ] {
            let mut app = app("東京");
            let _ = app.update(Message::ParagraphOutline(Some(2)));
            app.editor.move_to(text_editor::Cursor {
                position: text_editor::Position { line: 0, column },
                selection: None,
            });
            if soft {
                let _ = app.update(Message::InsertWordSoftBreak);
            } else {
                action(&mut app, text_editor::Action::Edit(text_editor::Edit::Enter));
            }
            let Content::Text(ps) = &app.doc().content else { panic!() };
            assert_eq!(ps.iter().map(|p| p.format.outline_level).collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn soft_break_preserves_paragraph_and_history() {
        let mut app = app("東京大阪\n次");
        app.editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line: 0, column: "東京".len() },
            selection: None,
        });
        let _ = app.update(Message::ParagraphAlign(ParagraphAlignment::Center));
        let _ = app.update(Message::InsertWordSoftBreak);
        let Content::Text(ps) = &app.doc().content else { panic!() };
        assert_eq!(ps.len(), 2);
        assert_eq!(ps[0].text, "東京\n大阪");
        assert_eq!(ps[0].format.alignment, ParagraphAlignment::Center);
        assert_eq!(app.editor.cursor().position.line, 1);
        let _ = app.update(Message::Undo);
        assert_eq!(app.doc().text(), "東京大阪\n次");
        let _ = app.update(Message::Redo);
        assert_eq!(app.doc().text(), "東京\n大阪\n次");
    }

    #[test]
    fn paragraph_break_continues_pending_typing_format() {
        let mut app = app("");
        let _ = app.update(Message::FontSize("18".into()));
        let _ = app.update(Message::Bold);
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Insert('A')),
        );
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Enter),
        );
        let path = std::env::temp_dir().join(format!("wxele-empty-typing-{}.docx", new_chart_id()));
        let mut saved = app.doc().clone();
        formats::save(&mut saved, &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        let Content::Text(paragraphs) = &reopened.content else {
            panic!()
        };
        assert_eq!(paragraphs[1].style.size, 18.);
        assert!(paragraphs[1].style.bold);
        std::fs::remove_file(path).unwrap();
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new("日本".into()))),
        );
        assert_eq!(app.doc().text(), "A\n日本");
        assert!(
            glyphs(&app)
                .iter()
                .all(|g| g.size == 18. && g.weight.0 >= 600)
        );
    }
    #[test]
    fn duplicate_text_keeps_original_run_identity_at_actual_insertion_and_deletion() {
        let mut app = app("AA");
        formats::word_selection::edit(app.doc_mut(), 1..2, |s| s.italic = true).unwrap();
        app.sync();
        let _ = app.update(Message::Bold);
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Insert('A')),
        );
        assert_eq!(app.doc().text(), "AAA");
        assert!(app.word_editor.style_at(0, 0, false).unwrap().bold);
        assert!(!app.word_editor.style_at(0, 1, false).unwrap().italic);
        assert!(app.word_editor.style_at(0, 2, false).unwrap().italic);
        action(
            &mut app,
            text_editor::Action::Move(text_editor::Motion::DocumentStart),
        );
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Delete),
        );
        assert_eq!(app.doc().text(), "AA");
        assert!(!app.word_editor.style_at(0, 0, false).unwrap().bold);
        assert!(!app.word_editor.style_at(0, 0, false).unwrap().italic);
        assert!(app.word_editor.style_at(0, 1, false).unwrap().italic);
    }
    #[test]
    fn enter_and_backspace_keep_rich_runs_on_both_sides_of_paragraph_boundary() {
        let mut app = app("ABCD");
        formats::word_selection::edit(app.doc_mut(), 1..2, |s| s.bold = true).unwrap();
        formats::word_selection::edit(app.doc_mut(), 2..3, |s| s.italic = true).unwrap();
        formats::word_selection::edit(app.doc_mut(), 3..4, |s| s.color = [12, 34, 56]).unwrap();
        app.sync();
        for _ in 0..2 {
            action(
                &mut app,
                text_editor::Action::Move(text_editor::Motion::Right),
            );
        }
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Enter),
        );
        assert_eq!(app.doc().text(), "AB\nCD", "{}", app.status);
        assert!(app.word_editor.style_at(0, 1, false).unwrap().bold);
        assert!(app.word_editor.style_at(1, 0, false).unwrap().italic);
        assert_eq!(
            app.word_editor.style_at(1, 1, false).unwrap().color,
            [12, 34, 56]
        );
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Backspace),
        );
        assert_eq!(app.doc().text(), "ABCD", "{}", app.status);
        assert!(app.word_editor.style_at(0, 1, false).unwrap().bold);
        assert!(app.word_editor.style_at(0, 2, false).unwrap().italic);
        assert_eq!(
            app.word_editor.style_at(0, 3, false).unwrap().color,
            [12, 34, 56]
        );
    }
    #[test]
    fn font_field_drafts_commit_on_enter_without_partial_document_edits() {
        let mut app = app("A");
        app.preview = true;
        for draft in ["1", "10", "100"] {
            let _ = app.update(Message::FontSizeDraft(draft.into()));
        }
        let _ = app.update(Message::FontNameDraft("Arial".into()));
        assert!(app.word_typing_style.is_none());
        assert!(!app.doc().dirty);
        assert!(app.tabs[0].undo.is_empty());
        let _ = app.update(Message::ApplyFontSize);
        assert_eq!(app.word_typing_style.as_ref().unwrap().size, 100.);
        assert!(!app.preview);
        // Submitting size must not silently apply an unsubmitted family draft.
        assert_ne!(app.word_typing_style.as_ref().unwrap().font, "Arial");
        let _ = app.update(Message::FontNameDraft("Arial".into()));
        let _ = app.update(Message::ApplyFontName);
        assert_eq!(app.word_typing_style.as_ref().unwrap().font, "Arial");
        let _ = app.update(Message::FontSizeDraft("bad".into()));
        let _ = app.update(Message::ApplyFontSize);
        assert_eq!(app.word_typing_style.as_ref().unwrap().size, 100.);
        assert!(!app.doc().dirty);
        assert!(app.tabs[0].undo.is_empty());
        action(
            &mut app,
            text_editor::Action::Edit(text_editor::Edit::Insert('B')),
        );
        assert_eq!(app.doc().text(), "BA");
        let g = glyphs(&app);
        assert_eq!(g[0].size, 100.);
        assert_ne!(g[1].size, 100.);
    }
}
