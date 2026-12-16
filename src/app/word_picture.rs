use super::{App, Message};
use crate::formats::docx::inline_picture;
use iced::widget::{button, column, container, image, row, scrollable, text, text_input};
use iced::{Element, Length};

pub(super) struct Panel {
    selection: inline_picture::Selection,
    preview: image::Handle,
    pub width: String,
    pub caption: String,
    pub description: String,
    page: Option<PageView>,
}

impl App {
    pub(super) fn render_chart_picture(&mut self) -> crate::Result<Vec<u8>> {
        use crate::{layout, model::Content};
        use ::image::ImageEncoder;
        let missing = "コピーするグラフを選択してください";
        let selection = self.selected_chart_print_target().ok_or(missing)?;
        let Content::Sheets(sheets) = &self.tabs[self.active].doc.content else {
            return Err(missing.into());
        };
        let sheet = sheets.get(self.sheet).ok_or(missing)?;
        let chart = sheet.chart_for_print(selection).ok_or(missing)?;
        let engine = &mut self.engine;
        let page = if selection.1 {
            let member = &sheet.grouped_charts[selection.0];
            let anchor = member.bounds(sheet).ok_or(missing)?;
            layout::grouped_chart_surface(sheet, sheets, member, anchor, engine)?.1
        } else if sheet.chart_sheet_print.is_some() {
            layout::chart_surface_in_workbook(sheet, sheets, chart, engine, 540., 360.)
        } else {
            let [_, _, w, h] = chart.placement(sheet, selection.0).bounds(sheet).ok_or(missing)?;
            layout::embedded_chart_surface(sheet, sheets, chart, engine, w, h)
        };
        if ![page.width, page.height].iter().all(|n| n.is_finite() && *n >= 1.) {
            return Err("グラフの大きさを確認してください".into());
        }
        // Up to 216 dpi, with a bounded raster even for very large drawings.
        let scale = (3072. / page.width.max(page.height)).min(3.);
        let (w, h, pixels) = engine.raster(&page, scale);
        let mut png = Vec::new();
        ::image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&pixels, w, h, ::image::ExtendedColorType::Rgba8)
            .map_err(|e| e.to_string())?;
        Ok(png)
    }


    pub(super) fn show_word_picture(&mut self, paragraph: usize, ordinal: usize, id: Option<u32>) {
        match inline_picture::select(self.doc(), paragraph, ordinal, id) {
            Ok(selection) => {
                let data = &selection.image.image;
                let preview = if data.width.max(data.height) > 512 {
                    let raster = ::image::ImageBuffer::<::image::Rgba<u8>, _>::from_raw(
                        data.width,
                        data.height,
                        data.pixels.as_slice(),
                    )
                    .unwrap();
                    let thumb = ::image::imageops::thumbnail(
                        &raster,
                        (data.width * 512 / data.width.max(data.height)).max(1),
                        (data.height * 512 / data.width.max(data.height)).max(1),
                    );
                    image::Handle::from_rgba(thumb.width(), thumb.height(), thumb.into_raw())
                } else {
                    image::Handle::from_rgba(data.width, data.height, data.pixels.clone())
                };
                let width = format!("{:.2}", selection.image.width * 25.4 / 72.);
                let page = crate::layout::word_picture_page(
                    &self.tabs[self.active].doc,
                    &mut self.engine,
                    &selection,
                )
                .map(|(index, page, rect)| {
                    let scale = (2048. / page.width.max(page.height)).min(2.);
                    let (w, h, pixels) = self.engine.raster(&page, scale);
                    PageView {
                        number: index + 1,
                        size: Size::new(page.width, page.height),
                        rect,
                        width: selection.image.width,
                        handle: image::Handle::from_rgba(w, h, pixels),
                    }
                });
                self.word_picture_panel = Some(Panel {
                    page,
                    description: selection.description.clone(),
                    selection,
                    caption: String::new(),
                    preview,
                    width,
                });
            }
            Err(error) => {
                self.status = error;
            }
        }
    }

    pub(super) fn browse_word_picture(&mut self, direction: i32) {
        if direction == 0 {
            self.word_picture_panel = None;
            if let Some(p) = self.document_paragraph_index() {
                self.show_word_picture(p, 0, None);
            }
        } else if let Some(panel) = &self.word_picture_panel {
            let s = &panel.selection;
            self.show_word_picture(
                s.paragraph,
                s.ordinal.saturating_add_signed(direction as isize),
                None,
            );
        }
    }

    pub(super) fn caption_word_picture(&mut self) {
        let Some(panel) = &self.word_picture_panel else { return };
        let mut next = self.doc().clone();
        if let Err(error) = inline_picture::caption(&mut next, &panel.selection, &panel.caption) {
            self.status = error;
            return;
        }
        let position = match &next.content {
            crate::model::Content::Text(ps) => {
                let i = panel.selection.paragraph + 1;
                iced::widget::text_editor::Position {
                    line: ps[..i].iter().map(|p| 1 + p.text.matches('\n').count()).sum(),
                    column: ps[i].text.len(),
                }
            }
            _ => return,
        };
        self.checkpoint(false);
        *self.doc_mut() = next;
        self.preview = false;
        self.sync();
        self.editor.move_to(iced::widget::text_editor::Cursor {
            position,
            selection: None,
        });
        self.sync_paragraph_format();
        self.status = "画像の段落の下に図の説明を追加しました".into();
        self.persist();
    }

    fn commit_picture_edit(&mut self, next: crate::model::Document, status: &str) {
        let Some(old) = self.word_picture_panel.take() else { return };
        let s = old.selection;
        self.checkpoint(false);
        *self.doc_mut() = next;
        self.persist();
        self.status = status.into();
        self.show_word_picture(s.paragraph, s.ordinal, None);
        if let Some(panel) = &mut self.word_picture_panel {
            panel.caption = old.caption;
            panel.description = old.description;
        }
    }

    pub(super) fn describe_word_picture(&mut self) {
        let Some(panel) = &self.word_picture_panel else { return };
        if panel.description == panel.selection.description {
            return;
        }
        let mut next = self.doc().clone();
        if let Err(error) = inline_picture::describe(&mut next, &panel.selection, &panel.description) {
            self.status = error;
            return;
        }
        self.commit_picture_edit(next, "画像の代替テキストを更新しました");
    }

    pub(super) fn replace_word_picture(&mut self, chart: bool) {
        if self.doc().read_only || self.word_picture_panel.is_none() {
            return;
        }
        let data = if chart {
            let Some(data) = self.chart_picture.clone() else {
                self.status = "表計算のグラフで「図をコピー」を押してください".into();
                return;
            };
            Ok(data)
        } else {
            let Some(path) = self.choose_picture_path() else { return };
            crate::pictures::read_file(&path)
        };
        let Some(panel) = &self.word_picture_panel else { return };
        let mut next = self.doc().clone();
        if let Err(error) = data.and_then(|data| inline_picture::replace(&mut next, &panel.selection, data)) {
            self.status = error;
            return;
        }
        self.commit_picture_edit(next, "元の範囲に収まるように画像を差し替えました");
    }

    pub(super) fn change_word_picture(&mut self, remove: bool) {
        let Some(panel) = &self.word_picture_panel else {
            return;
        };
        let width = if remove {
            None
        } else {
            let Some(value) = crate::paper::input_points(panel.width.trim()) else {
                self.status = "画像の幅を指定してください（例 25.4mm）".into();
                return;
            };
            Some(value)
        };
        let s = &panel.selection;
        let (p, n, count) = (s.paragraph, s.ordinal, s.count);
        let mut next = self.doc().clone();
        if let Err(error) = inline_picture::change(&mut next, s, width) {
            self.status = error;
            return;
        }
        if !remove {
            self.commit_picture_edit(next, "画像の幅を変更しました");
            return;
        }
        self.checkpoint(false);
        *self.doc_mut() = next;
        self.persist();
        self.status = "本文から画像を削除しました".into();
        if count > 1 {
            self.show_word_picture(p, n.min(count - 2), None);
        }
    }

    pub(super) fn picture_sidebar(&self) -> Option<Element<'_, Message>> {
        let panel = self.word_picture_panel.as_ref()?;
        let s = &panel.selection;
        let prev = (s.ordinal > 0).then_some(Message::BrowseWordPicture(-1));
        let next = (s.ordinal + 1 < s.count).then_some(Message::BrowseWordPicture(1));
        let content = column![
            row![
                text("行内画像").size(17).width(Length::Fill),
                button("閉じる")
                    .style(button::secondary)
                    .on_press(Message::CloseWordPicture)
            ]
            .align_y(iced::Alignment::Center),
            text(format!(
                "第{}段落 · 先頭から{}文字",
                s.paragraph + 1,
                s.offset
            ))
            .size(14),
            image(panel.preview.clone())
                .width(220)
                .height(170)
                .content_fit(iced::ContentFit::Contain),
            row![
                button("前へ").style(button::secondary).on_press_maybe(prev),
                text(format!("{} / {}", s.ordinal + 1, s.count)),
                button("次へ").style(button::secondary).on_press_maybe(next)
            ]
            .spacing(12)
            .align_y(iced::Alignment::Center),
            text(format!(
                "{:.2} × {:.2} mm",
                s.image.width * 25.4 / 72.,
                s.image.height * 25.4 / 72.
            ))
            .size(14),
            text("幅 mm（縦横比を維持）").size(14),
            row![
                text_input("幅", &panel.width)
                    .on_input(Message::EditWordPictureWidth)
                    .on_submit(Message::ChangeWordPicture(false))
                    .width(132),
                button("適用").on_press(Message::ChangeWordPicture(false))
            ]
            .spacing(8),
            button("本文から削除")
                .style(button::danger)
                .on_press(Message::ChangeWordPicture(true)),
            text("画像の差し替え").size(14),
            row![
                button(text("ファイルから…").size(14)).on_press(Message::ReplaceWordPicture),
                button(text("グラフから").size(14))
                    .on_press_maybe(self.chart_picture.is_some().then_some(Message::ReplaceWordChart)),
            ]
            .spacing(6),
            text_input("例  図1　売上推移", &panel.caption)
                .on_input(Message::WordPictureCaption)
                .on_submit(Message::InsertWordPictureCaption),
            button("段落の下に説明を追加")
                .on_press_maybe((!panel.caption.trim().is_empty()).then_some(Message::InsertWordPictureCaption)),
            text("代替テキスト（読み上げ用）").size(14),
            text_input("画像の内容", &panel.description)
                .on_input(Message::WordPictureDescription)
                .on_submit(Message::ApplyWordPictureDescription),
            button("代替テキストを適用").on_press_maybe(
                (panel.description != s.description).then_some(Message::ApplyWordPictureDescription)
            )
        ]
        .spacing(12)
        .padding(12);
        Some(
            container(scrollable(content))
                .width(254)
                .height(Length::Fill)
                .style(container::bordered_box)
                .into(),
        )
    }
}

use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse, widget::canvas};

struct PageView {
    number: usize,
    size: Size,
    rect: [f32; 4],
    width: f32,
    handle: image::Handle,
}

impl App {
    pub(super) fn picture_page_view(&self) -> Option<Element<'_, Message>> {
        let page = self.word_picture_panel.as_ref()?.page.as_ref()?;
        Some(column![
            canvas(page).width(Length::Fill).height(Length::Fill),
            container(text(format!("{} ページ　右端の青いハンドルをドラッグして幅を調整　「閉じる」で本文へ戻る",page.number)).size(14)).padding([6,12])
        ].width(Length::Fill).height(Length::Fill).into())
    }
}

impl PageView {
    fn geometry(&self, size: Size) -> (Rectangle, Rectangle) {
        let [x, y, w, h] = self.rect;
        let scale = ((size.width - 32.) / self.size.width)
            .min((size.height - 32.) / (h + 12.))
            .clamp(0.01, 2.);
        let width = self.size.width * scale;
        let height = self.size.height * scale;
        let left = (size.width - width) * 0.5;
        let top = if height <= size.height - 24. {
            (size.height - height) * 0.5
        } else {
            (size.height * 0.5 - (y + h * 0.5) * scale).clamp(size.height - height - 12., 12.)
        };
        (
            Rectangle {
                x: left,
                y: top,
                width,
                height,
            },
            Rectangle {
                x: left + x * scale,
                y: top + y * scale,
                width: w * scale,
                height: h * scale,
            },
        )
    }

    fn hit(&self, size: Size, p: Point) -> bool {
        let (_, r) = self.geometry(size);
        (p.x - r.x - r.width).abs() <= 10. && (p.y - r.center_y()).abs() <= 12.
    }
}

#[derive(Default)]
struct Drag {
    start: Option<(f32, f32)>,
}

impl canvas::Program<Message> for PageView {
    type State = Drag;

    fn update(
        &self,
        state: &mut Drag,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        use mouse::{Button, Event};
        let local = cursor.position_in(bounds);
        match event {
            canvas::Event::Mouse(Event::ButtonPressed(Button::Left)) => {
                let p = local?;
                if !self.hit(bounds.size(), p) {
                    return None;
                }
                state.start = Some((p.x, 1.));
                Some(canvas::Action::request_redraw().and_capture())
            }
            canvas::Event::Mouse(Event::CursorMoved { .. }) if state.start.is_some() => {
                let (start, ratio) = state.start.as_mut()?;
                let (_, r) = self.geometry(bounds.size());
                *ratio = (1. + (local?.x - *start) / r.width).max(1. / self.width);
                Some(canvas::Action::request_redraw().and_capture())
            }
            canvas::Event::Mouse(Event::ButtonReleased(Button::Left)) => {
                let (_, ratio) = state.start.take()?;
                if local.is_some() && (ratio - 1.).abs() * self.width > 0.1 {
                    Some(
                        canvas::Action::publish(Message::DragWordPicture(self.width * ratio))
                            .and_capture(),
                    )
                } else {
                    Some(canvas::Action::request_redraw().and_capture())
                }
            }
            canvas::Event::Mouse(Event::CursorLeft)
            | canvas::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                ..
            }) => {
                state.start.take()?;
                Some(canvas::Action::request_redraw().and_capture())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &Drag,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let (page, mut r) = self.geometry(bounds.size());
        // tiny-skia composites images above vector geometry in the same frame.
        // Keep the outline and handle in the page's image layer.
        static BLUE: std::sync::OnceLock<image::Handle> = std::sync::OnceLock::new();
        static TINT: std::sync::OnceLock<image::Handle> = std::sync::OnceLock::new();
        let edge = BLUE.get_or_init(|| image::Handle::from_rgba(1, 1, vec![22, 103, 188, 255]));
        frame.fill_rectangle(
            Point::ORIGIN,
            bounds.size(),
            Color::from_rgb8(225, 230, 236),
        );
        frame.with_clip(Rectangle::with_size(bounds.size()), |f| {
            f.draw_image(page, &self.handle);
            if let Some((_, ratio)) = state.start {
                r.width *= ratio;
                r.height *= ratio;
                let tint =
                    TINT.get_or_init(|| image::Handle::from_rgba(1, 1, vec![22, 103, 188, 38]));
                f.draw_image(r, tint);
            }
            let Rectangle {
                x,
                y,
                width: w,
                height: h,
            } = r;
            for rect in [
                Rectangle {
                    x: x - 1.,
                    y: y - 1.,
                    width: w + 2.,
                    height: 2.,
                },
                Rectangle {
                    x: x - 1.,
                    y: y + h - 1.,
                    width: w + 2.,
                    height: 2.,
                },
                Rectangle {
                    x: x - 1.,
                    y,
                    width: 2.,
                    height: h,
                },
                Rectangle {
                    x: x + w - 1.,
                    y,
                    width: 2.,
                    height: h,
                },
                Rectangle {
                    x: x + w - 6.,
                    y: r.center_y() - 6.,
                    width: 12.,
                    height: 12.,
                },
            ] {
                f.draw_image(rect, edge);
            }
        });
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &Drag,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.start.is_some()
            || cursor
                .position_in(bounds)
                .is_some_and(|p| self.hit(bounds.size(), p))
        {
            mouse::Interaction::ResizingHorizontally
        } else {
            mouse::Interaction::default()
        }
    }
}
