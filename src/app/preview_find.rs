//! Find a printed page without changing the document's editing search.
use super::*;

pub(super) enum Action {
    Step { reverse: bool },
    Keep,
    Exclude,
}

#[derive(Default)]
pub(super) struct PageFind {
    pub open: bool,
    pub by_address: bool,
    pub query: String,
    pub active: usize,
    pub feedback: String,
    pub hits: Vec<Rectangle>,
}

// Keep these in paper coordinates, separate from the raster cache and print data.
pub(super) struct Highlights<'a>(pub &'a [Rectangle], pub [f32; 2], pub usize);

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
        if self.0.len() > 1 {
            if let Some(hit) = self.0.get(self.2) {
                let outline = canvas::Path::rectangle(
                    Point::new(hit.x * sx - 1., hit.y * sy - 1.),
                    iced::Size::new(hit.width * sx + 2., hit.height * sy + 2.),
                );
                frame.stroke(&outline, canvas::Stroke::default()
                    .with_width(2.).with_color(Color::from_rgb8(173, 72, 0)));
            }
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

// Scroll after the responsive preview has its actual bounds, excluding the
// ribbon and search bar. A keyed page change may have replaced the scrollable.
struct RevealMatch {
    page: usize,
    zoom: PreviewZoom,
    paper: [f32; 2],
    hit: Rectangle,
    offset: Option<scrollable::RelativeOffset>,
}

fn reveal_axis(start: f32, length: f32, current: f32, viewport: f32, content: f32) -> f32 {
    let limit = (content - viewport).max(0.);
    if limit == 0. || viewport <= 0. {
        return 0.;
    }
    let inset = 16_f32.min(viewport / 8.);
    let available = viewport - 2. * inset;
    let target = if length > available {
        // A large selection cannot fit. Show its beginning.
        start - inset
    } else if start >= current + inset && start + length <= current + viewport - inset {
        current
    } else {
        start + (length - viewport) / 2.
    };
    target.clamp(0., limit)
}

impl iced::advanced::widget::Operation<Message> for RevealMatch {
    fn traverse(
        &mut self,
        operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation<Message>),
    ) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&iced::advanced::widget::Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: iced::Vector,
        state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        if id != Some(&iced::advanced::widget::Id::new(PREVIEW_SCROLL_ID)) {
            return;
        }
        let layout = ui_runtime::preview_layout(self.paper, [bounds.width, bounds.height], self.zoom.0);
        let axis = |i: usize, start: f32, length: f32, current: f32, viewport: f32, extent: f32| {
            let scale = layout.page[i] / self.paper[i];
            let origin = (extent - layout.page[i]) / 2.;
            let offset = reveal_axis(origin + start * scale, length * scale, current, viewport, extent);
            let fraction = if extent > viewport { offset / (extent - viewport) } else { 0. };
            ((offset != current).then_some(offset), fraction)
        };
        let (x, fx) = axis(0, self.hit.x, self.hit.width, translation.x, bounds.width, content.width);
        let (y, fy) = axis(1, self.hit.y, self.hit.height, translation.y, bounds.height, content.height);
        if x.is_some() || y.is_some() {
            state.scroll_to(scrollable::AbsoluteOffset { x, y });
        }
        self.offset = Some(scrollable::RelativeOffset { x: fx, y: fy });
    }

    fn finish(&self) -> iced::advanced::widget::operation::Outcome<Message> {
        use iced::advanced::widget::operation::Outcome;
        match self.offset {
            Some(offset) => Outcome::Some(Message::PreviewScrolled(self.page, self.zoom, offset)),
            None => Outcome::None,
        }
    }
}

#[test]
fn reveal_search_preserves_visible_matches_and_clamps_paper_edges() {
    assert_eq!(reveal_axis(280., 40., 210., 400., 1200.), 210.);
    assert_eq!(reveal_axis(780., 40., 0., 400., 1200.), 600.);
    assert_eq!(reveal_axis(0., 20., 400., 400., 1200.), 0.);
    assert_eq!(reveal_axis(1160., 40., 0., 400., 1200.), 800.);
    assert_eq!(reveal_axis(250., 510., 0., 400., 1200.), 234.);
    assert_eq!(reveal_axis(20., 80., 0., 400., 300.), 0.);
}

impl App {
    pub(super) fn reveal_preview_match(&self) -> Task<Message> {
        let (Some(page), Some(&hit)) = (self.pages.get(self.page_index), self.page_find.hits.get(self.page_find.active))
            else { return Task::none() };
        iced::advanced::widget::operate(RevealMatch {
            page: self.page_index,
            zoom: self.preview_zoom,
            paper: [page.width, page.height],
            hit,
            offset: None,
        })
    }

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
            .push(button(text("一致頁のみ").size(14))
                .on_press_maybe((!self.page_find.query.trim().is_empty()).then_some(Message::SelectMatchingPages)))
            .push(button(text("一致頁を除外").size(14))
                .on_press_maybe((!self.page_find.query.trim().is_empty()).then_some(Message::ExcludeMatchingPages)))
            .push(button(text("閉じる").size(14)).on_press(Message::ClosePageFind))
            .push(text(&self.page_find.feedback).size(13))
            .align_y(iced::Alignment::Center).spacing(6).padding(4);
        iced::widget::column![bar, preview].into()
    }

    fn show_text_match(&mut self) -> Task<Message> {
        self.page_find.feedback = format!(
            "{} ページ目の一致 {}/{} 件",
            self.page_index + 1, self.page_find.active + 1, self.page_find.hits.len()
        );
        self.reveal_preview_match()
    }

    pub(super) fn find_page(&mut self, action: Action) -> Task<Message> {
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
        let matches = |index: usize| {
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
        };
        let Action::Step { reverse } = action else {
            // Never broaden the applied output selection or discard a pending edit.
            let current = crate::printing::output_indices(&self.print_pages_draft, self.pages.len());
            let Ok(mut selected) = current else {
                self.page_find.feedback = "出力ページの指定を確認してください".into();
                return Task::none();
            };
            if (!pages.is_empty() && pages != &selected)
                || (pages.is_empty() && !selected.iter().copied().eq(0..self.pages.len()))
            {
                self.page_find.feedback = "先に出力ページを確定してください".into();
                return Task::none();
            }
            let exclude = matches!(action, Action::Exclude);
            let before = selected.len();
            selected.retain(|&index| matches(index).is_some() != exclude);
            let found = if exclude { before - selected.len() } else { selected.len() };
            if found == 0 {
                self.page_find.feedback = "対象ページに見つかりません".into();
                return Task::none();
            }
            if selected.is_empty() {
                self.page_find.feedback = "全ページが一致するため除外できません".into();
                return Task::none();
            }
            match crate::printing::filtered_page_range(&mut selected, self.pages.len()) {
                Ok(range) => self.print_pages_draft = range,
                Err(error) => {
                    self.page_find.feedback = error;
                    return Task::none();
                }
            }
            let task = self.update(Message::ApplyPrintPages);
            self.page_find.feedback = if exclude {
                format!("{found}ページを除外、残り{}ページ", selected.len())
            } else {
                format!("一致した{found}ページを出力対象に設定")
            };
            return task;
        };
        let skip = usize::from(!self.page_find.hits.is_empty());
        if area.is_none() && skip != 0 {
            let active = self.page_find.active;
            let next = if reverse { active.checked_sub(1) } else { Some(active + 1) };
            if let Some(next) = next.filter(|&i| i < self.page_find.hits.len()) {
                self.page_find.active = next;
                return self.show_text_match();
            }
        }
        let found = (skip..count + skip).find_map(|step| {
            let pos = if reverse { start + count - step } else { start + step } % count;
            let index = pages.get(pos).copied().unwrap_or(pos);
            matches(index)
        });

        self.page_find.hits.clear();
        if let Some((index, hits)) = found {
            let repeated = skip == 1 && index == self.page_index;
            self.go_to_preview_page(index);
            self.page_find.active = if reverse && area.is_none() { hits.len() - 1 } else { 0 };
            self.page_find.hits = hits;
            if area.is_none() && (!repeated || self.page_find.hits.len() > 1) {
                return self.show_text_match();
            }
            self.page_find.feedback = if repeated {
                "該当するのはこのページのみです".into()
            } else {
                format!("{} ページ目（{}）", index + 1, self.pages[index].label)
            };
            return self.reveal_preview_match();
        } else {
            self.page_find.feedback = "対象ページに見つかりません".into();
        }
        Task::none()
    }
}
