//! Find a printed page without changing the document's editing search.
use super::*;

#[derive(Default)]
pub(super) struct PageFind {
    pub open: bool,
    pub query: String,
    pub submitted: bool,
    pub feedback: String,
}

fn matches_page(page: &layout::Page, search: &crate::text_search::Search<'_>) -> bool {
    use layout::Draw;
    let mut run = String::new();
    let mut last: Option<&layout::Glyph> = None;
    for draw in &page.draws {
        match draw {
            Draw::Glyph(g) if !g.unicode.is_empty() => {
                // Avoid joining unrelated cells and separate lines. Keep adjacent
                // font fallback and differently styled runs searchable together.
                if let Some(prev) = last {
                    let em = prev.size.max(g.size);
                    if (prev.x + prev.advance - g.x).abs() > em * 1.5
                        || (prev.y - g.y).abs() > em * 0.85
                    {
                        if search.contains(&run) {
                            return true;
                        }
                        run.clear();
                    }
                }
                run.push_str(&g.unicode);
                last = Some(g);
            }
            Draw::Clip { .. } | Draw::EndClip | Draw::ClipPolygon(_) => {
                if !run.is_empty() && search.contains(&run) {
                    return true;
                }
                last = None;
                run.clear();
            }
            _ => {}
        }
    }
    !run.is_empty() && search.contains(&run)
}

impl App {
    pub(super) fn preview_find_view(&self) -> Element<'_, Message> {
        let preview = self.preview_view();
        if !self.page_find.open {
            return preview;
        }
        let bar = row![
            text_input("印刷ページ内の文字", &self.page_find.query)
                .id("preview-find")
                .size(14)
                .width(220)
                .on_input(Message::PreviewQuery)
                .on_submit(Message::FindPage(false)),
            button(text("前へ").size(14)).on_press(Message::FindPage(true)),
            button(text("次へ").size(14)).on_press(Message::FindPage(false)),
            button(text("閉じる").size(14)).on_press(Message::ClosePageFind),
            text(&self.page_find.feedback).size(13),
        ].align_y(iced::Alignment::Center).spacing(6).padding(4);
        iced::widget::column![bar, preview].into()
    }

    pub(super) fn find_page(&mut self, reverse: bool) -> Task<Message> {
        if !self.preview || self.pages.is_empty() {
            return Task::none();
        }
        self.page_find.open = true;
        let query = self.page_find.query.trim();
        if query.is_empty() {
            return widget::operation::focus("preview-find");
        }
        let pages = &self.preview_page_selection;
        let (start, count) = if pages.is_empty() {
            (self.page_index, self.pages.len())
        } else {
            (self.selection_index(self.page_index).unwrap_or(0), pages.len())
        };
        let search = crate::text_search::Search::new(query, true).ignore_width(true);
        let skip = usize::from(self.page_find.submitted);
        let found = (skip..count + skip).find_map(|step| {
            let pos = if reverse { start + count - step } else { start + step } % count;
            let index = pages.get(pos).copied().unwrap_or(pos);
            matches_page(self.pages.get(index)?, &search).then_some(index)
        });
        self.page_find.submitted = true;
        if let Some(index) = found {
            let repeated = skip == 1 && index == self.page_index;
            self.go_to_preview_page(index);
            self.page_find.feedback = if repeated {
                "該当するのはこのページのみです".into()
            } else {
                format!("{} ページ目に一致", index + 1)
            };
        } else {
            self.page_find.feedback = "対象ページに見つかりません".into();
        }
        Task::none()
    }
}
