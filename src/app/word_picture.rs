use super::{App, Message};
use crate::formats::docx::inline_picture;
use iced::widget::{button, column, container, image, row, scrollable, text, text_input};
use iced::{Element, Length};

pub(super) struct Panel {
    selection: inline_picture::Selection,
    preview: image::Handle,
    pub width: String,
}

impl App {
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
                self.word_picture_panel = Some(Panel {
                    selection,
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
        self.checkpoint(false);
        *self.doc_mut() = next;
        self.persist();
        self.word_picture_panel = None;
        self.status = if remove {
            "本文から画像を削除しました"
        } else {
            "画像の幅を変更しました"
        }
        .into();
        if !remove || count > 1 {
            self.show_word_picture(p, n.min(count - 1 - usize::from(remove)), None);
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
                .on_press(Message::ChangeWordPicture(true))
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
