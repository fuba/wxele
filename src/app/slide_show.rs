use super::*;
use crate::ui_abi::ShowAction;
use iced::window;

pub(super) struct Show {
    pub(super) order: Vec<usize>,
    pub(super) position: usize,
    frame: image::Handle,
    black: bool,
}

pub(super) fn event(event: iced::Event, _: iced::event::Status, _: window::Id) -> Option<Message> {
    use ShowAction as A;
    use keyboard::key::Named::*;
    let action = match event {
        iced::Event::Window(window::Event::CloseRequested) => A::Exit,
        iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => A::Next,
        iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => A::Back,
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            modifiers,
            repeat: false,
            ..
        }) if modifiers.is_empty() => match key.as_ref() {
            keyboard::Key::Named(Escape) => A::Exit,
            keyboard::Key::Named(Home) => A::First,
            keyboard::Key::Named(End) => A::Last,
            keyboard::Key::Named(ArrowRight | ArrowDown | PageDown | Space | Enter) => A::Next,
            keyboard::Key::Named(ArrowLeft | ArrowUp | PageUp | Backspace) => A::Back,
            keyboard::Key::Character("b" | "B" | ".") => A::Black,
            keyboard::Key::Character(" ") => A::Next,
            _ => return None,
        },
        _ => return None,
    };
    Some(Message::ShowStep(action))
}

fn mode(mode: window::Mode) -> Task<Message> {
    window::latest().then(move |id| match id {
        Some(id) => window::set_mode(id, mode),
        None => Task::none(),
    })
}

impl Show {
    pub(super) fn view(&self) -> Element<'_, Message> {
        let body: Element<'_, Message> = if self.black {
            widget::Space::new().into()
        } else {
            image::Image::new(self.frame.clone())
                .width(Length::Fill)
                .height(Length::Fill)
                .content_fit(iced::ContentFit::Contain)
                .into()
        };
        container(body)
            .center(Length::Fill)
            .style(|_| container::Style::default().background(Color::BLACK))
            .into()
    }
}

impl App {
    fn show_frame(&mut self, index: usize) -> crate::Result<image::Handle> {
        let doc = &self.tabs[self.active].doc;
        let pages = layout::pages_with_slide_selection(
            doc,
            &mut self.engine,
            layout::PrintScope::Workbook,
            layout::SlideSelection::Current(index),
            false,
            false,
            false,
        )?;
        let page = pages.first().ok_or("上映するページがありません")?;
        let scale = (1920. / page.width).min(1080. / page.height);
        let (width, height, rgba) = self.engine.raster(page, scale);
        Ok(image::Handle::from_rgba(width, height, rgba))
    }
    pub(super) fn start_show(&mut self, current: bool) -> Task<Message> {
        if self.browser
            || self.preview
            || self.ruby_preedit
            || self.doc().kind() != Kind::Presentation
        {
            return Task::none();
        }
        self.commit();
        let Content::Slides(slides) = &self.doc().content else {
            return Task::none();
        };
        let order: Vec<_> = slides
            .iter()
            .enumerate()
            .filter_map(|(i, s)| (!s.hidden).then_some(i))
            .collect();
        let start = if current { self.slide } else { 0 };
        let Some(position) = order.iter().position(|&i| i >= start) else {
            self.status = "開始位置以降に表示できるスライドがありません".into();
            return Task::none();
        };
        match self.show_frame(order[position]) {
            Ok(frame) => {
                self.show = Some(Show {
                    order,
                    position,
                    frame,
                    black: false,
                });
                mode(window::Mode::Fullscreen)
            }
            Err(error) => {
                self.status = error;
                Task::none()
            }
        }
    }

    pub(super) fn step_show(&mut self, action: ShowAction) -> Task<Message> {
        let Some(mut show) = self.show.take() else {
            return Task::none();
        };
        if action == ShowAction::Black || (show.black && action != ShowAction::Exit) {
            show.black = !show.black;
            self.show = Some(show);
            return Task::none();
        }
        if let Some(position) = ui_runtime::show_target(action, show.position, show.order.len()) {
            if position == show.position {
                self.show = Some(show);
                return Task::none();
            }
            match self.show_frame(show.order[position]) {
                Ok(frame) => {
                    show.frame = frame;
                    show.position = position;
                    self.show = Some(show);
                    return Task::none();
                }
                Err(error) => self.status = error,
            }
        }
        let slide = show.order[show.position];
        drop(show);
        mode(window::Mode::Windowed).chain(self.update(Message::SlideSelect(slide)))
    }
}
