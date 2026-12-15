//! Find a printed page without changing the document's editing search.
use super::*;

#[derive(Default)]
pub(super) struct PageFind {
    pub open: bool,
    pub by_address: bool,
    pub query: String,
    pub submitted: bool,
    pub feedback: String,
    pub hits: Vec<Rectangle>,
}

// Keep these in paper coordinates, separate from the raster cache and print data.
pub(super) struct Highlights<'a>(pub &'a [Rectangle], pub [f32; 2]);

impl canvas::Program<Message> for Highlights<'_> {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        _: &iced::Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let sx = bounds.width / self.1[0];
        let sy = bounds.height / self.1[1];
        for hit in self.0 {
            frame.fill_rectangle(
                Point::new(hit.x * sx, hit.y * sy),
                iced::Size::new(hit.width * sx, hit.height * sy),
                Color::from_rgba8(255, 186, 0, 0.52),
            );
        }
        vec![frame.into_geometry()]
    }
}

fn page_hits(page: &layout::Page, search: &crate::text_search::Search<'_>) -> Vec<Rectangle> {
    use layout::Draw;
    let mut run = String::new();
    let mut glyphs = Vec::new();
    let mut hits = Vec::new();
    let mut last: Option<&layout::Glyph> = None;
    let mut flush = |run: &mut String, glyphs: &mut Vec<(usize, Rectangle)>| {
        if run.is_empty() {
            return;
        }
        // Search returns byte offsets in the original, pre-normalized run.
        for range in search.ranges(run) {
            let start = glyphs.partition_point(|(end, _)| *end <= range.start);
            let end = glyphs.partition_point(|(end, _)| *end < range.end);
            if let Some(rect) = glyphs[start..=end].iter().map(|(_, r)| *r).reduce(|a, b| a.union(&b)) {
                hits.push(rect);
            }
        }
        run.clear();
        glyphs.clear();
    };
    for draw in &page.draws {
        match draw {
            Draw::Glyph(g) if !g.unicode.is_empty() => {
                if let Some(prev) = last {
                    let em = prev.size.max(g.size);
                    if (prev.x + prev.advance - g.x).abs() > em * 1.5
                        || (prev.y - g.y).abs() > em * 0.85
                    {
                        flush(&mut run, &mut glyphs);
                    }
                }
                run.push_str(&g.unicode);
                glyphs.push((run.len(), Rectangle {
                    x: g.x,
                    y: g.y - g.size,
                    width: g.advance.max(g.size * 0.25),
                    height: g.size * 1.25,
                }));
                last = Some(g);
            }
            Draw::Clip { .. } | Draw::EndClip | Draw::ClipPolygon(_) => {
                flush(&mut run, &mut glyphs);
                last = None;
            }
            _ => {}
        }
    }
    flush(&mut run, &mut glyphs);
    hits
}

impl App {
    pub(super) fn preview_find_view(&self) -> Element<'_, Message> {
        let preview = self.preview_view();
        if !self.page_find.open {
            return preview;
        }
        let hint = if self.page_find.by_address { "B5、A1:C8、別紙!B5" } else { "印刷ページ内の文字" };
        let mut bar = row![
            text_input(hint, &self.page_find.query)
                .id("preview-find")
                .size(14)
                .width(220)
                .on_input(Message::PreviewQuery)
                .on_submit(Message::FindPage(false)),
        ];
        if self.doc().kind() == Kind::Spreadsheet {
            bar = bar.push(checkbox(self.page_find.by_address)
                .label("セル番地").size(16).text_size(14).on_toggle(Message::PreviewAddressMode));
        }
        let bar = bar
            .push(button(text("前へ").size(14)).on_press(Message::FindPage(true)))
            .push(button(text("次へ").size(14)).on_press(Message::FindPage(false)))
            .push(button(text("閉じる").size(14)).on_press(Message::ClosePageFind))
            .push(text(&self.page_find.feedback).size(13))
            .align_y(iced::Alignment::Center).spacing(6).padding(4);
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
        let mut sheet = None;
        let area = if self.page_find.by_address {
            use unicode_normalization::UnicodeNormalization;
            let reference = if let Some((name, tail)) = crate::model::split_sheet_reference(query) {
                sheet = Some(name.to_lowercase());
                tail
            } else {
                query
            };
            let limits = self.doc().sheet_cell_limits();
            let Some(area) = crate::model::range(&reference.nfkc().collect::<String>())
                .filter(|area| area.2 <= limits.0 && area.3 <= limits.1)
            else {
                self.page_find.hits.clear();
                self.page_find.feedback = "セル番地または範囲を入力してください".into();
                return Task::none();
            };
            Some(area)
        } else {
            None
        };
        let search = crate::text_search::Search::new(query, true).ignore_width(true);
        let skip = usize::from(self.page_find.submitted);
        let found = (skip..count + skip).find_map(|step| {
            let pos = if reverse { start + count - step } else { start + step } % count;
            let index = pages.get(pos).copied().unwrap_or(pos);
            let page = self.pages.get(index)?;
            let hits = if let Some(area) = area {
                if sheet.as_ref().is_some_and(|name| *name != page.label.to_lowercase()) {
                    return None;
                }
                page.draws.iter().filter_map(|draw| {
                    let layout::Draw::PreviewGrid(grid) = draw else { return None };
                    let [x, y, width, height] = grid.range_bounds(area)?;
                    Some(Rectangle { x, y, width, height })
                }).collect()
            } else {
                page_hits(page, &search)
            };
            (!hits.is_empty()).then_some((index, hits))
        });
        self.page_find.submitted = true;
        self.page_find.hits.clear();
        if let Some((index, hits)) = found {
            let repeated = skip == 1 && index == self.page_index;
            self.go_to_preview_page(index);
            self.page_find.hits = hits;
            self.page_find.feedback = if repeated {
                "該当するのはこのページのみです".into()
            } else if area.is_some() {
                format!("{} ページ目（{}）", index + 1, self.pages[index].label)
            } else {
                format!("{} ページ目に一致（{} 件）", index + 1, self.page_find.hits.len())
            };
        } else {
            self.page_find.feedback = "対象ページに見つかりません".into();
        }
        Task::none()
    }
}
