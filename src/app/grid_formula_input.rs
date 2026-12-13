use super::{Element, Message, Renderer, Theme, ui_runtime};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, renderer, text, widget};
use iced::{Event, Length, Rectangle, Size, keyboard, widget::text_input};

pub(super) fn entry_text<'a>(
    key: &keyboard::Key,
    modifiers: keyboard::Modifiers,
    text: Option<&'a str>,
) -> Option<&'a str> {
    if !(modifiers.is_empty() || modifiers == keyboard::Modifiers::SHIFT)
        || !matches!(
            key,
            keyboard::Key::Character(_) | keyboard::Key::Named(keyboard::key::Named::Space)
        )
    {
        return None;
    }
    text.filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

pub(super) struct GridFormulaInput<'a> {
    pub(super) grid_ime: Option<&'a Option<iced::advanced::input_method::Preedit>>,
    pub(super) input: Element<'a, Message>,
    pub(super) completion: Option<&'static str>,
    pub(super) cell_shortcuts: bool,
    pub(super) selection_text: Option<&'a str>,
    pub(super) release_focus_on_submit: bool,
}

impl Widget<Message, Theme, Renderer> for GridFormulaInput<'_> {
    fn size(&self) -> Size<Length> {
        self.input.as_widget().size()
    }

    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.input)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.diff_children(std::slice::from_ref(&self.input));
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.input
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.input.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        type InputState = text_input::State<<Renderer as text::Renderer>::Paragraph>;
        if let Some(name) = self.completion
            && tree.children[0]
                .state
                .downcast_ref::<InputState>()
                .is_focused()
            && matches!(event, Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Tab), modifiers, .. }) if modifiers.is_empty())
        {
            shell.publish(Message::CompleteFunction(name));
            shell.capture_event();
            return;
        }
        if self.selection_text.is_some()
            && tree.children[0]
                .state
                .downcast_ref::<InputState>()
                .is_focused()
            && let Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Enter),
                modifiers,
                ..
            }) = event
            && (*modifiers == keyboard::Modifiers::SHIFT
                || (modifiers.command() && !modifiers.alt() && !modifiers.shift()))
        {
            shell.publish(if modifiers.shift() {
                Message::CommitUp
            } else {
                Message::CommitRange
            });
            shell.capture_event();
            return;
        }
        let release_focus = self.release_focus_on_submit
            && matches!(
                event,
                Event::Keyboard(keyboard::Event::KeyPressed {
                    modified_key: keyboard::Key::Named(keyboard::key::Named::Enter),
                    ..
                })
            )
            && tree.children[0]
                .state
                .downcast_ref::<InputState>()
                .is_focused();
        if self.cell_shortcuts
            && matches!(
                event,
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            )
            && cursor.is_over(layout.bounds())
        {
            shell.publish(Message::LeaveGridQuickEntry);
        }
        let cell_shortcuts = self.cell_shortcuts
            && tree.children[0]
                .state
                .downcast_ref::<text_input::State<<Renderer as text::Renderer>::Paragraph>>()
                .is_focused();
        if cell_shortcuts
            && let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event
            && *modifiers == keyboard::Modifiers::ALT
            && matches!(key.as_ref(), keyboard::Key::Character("="))
        {
            shell.publish(Message::AutoSum);
            shell.capture_event();
            return;
        }
        if cell_shortcuts
            && let Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                modifiers,
                text,
                ..
            }) = event
            && let Some(text) = entry_text(key, *modifiers, text.as_deref())
        {
            shell.publish(Message::GridType(text.to_owned()));
            shell.capture_event();
            return;
        }
        if cell_shortcuts
            && let Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Delete),
                modifiers,
                repeat,
                ..
            }) = event
            && modifiers.is_empty()
        {
            if !repeat {
                shell.publish(Message::Key(
                    keyboard::Key::Named(keyboard::key::Named::Delete),
                    *modifiers,
                ));
            }
            shell.capture_event();
            return;
        }
        if cell_shortcuts
            && let Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                physical_key,
                modifiers,
                ..
            }) = event
            && modifiers.command()
            && !modifiers.alt()
            && let Some(letter) = key.to_latin(*physical_key)
        {
            use crate::ui_abi::Shortcut;
            let message = match ui_runtime::keyboard_shortcut(
                u32::from(letter.to_ascii_lowercase()),
                modifiers.control(),
                modifiers.command(),
                modifiers.shift(),
            ) {
                Shortcut::CutCells => Some(Message::Cut),
                Shortcut::CopyCells => Some(Message::Copy),
                Shortcut::SelectRegion => Some(Message::Key(
                    keyboard::Key::Character("a".into()),
                    *modifiers,
                )),
                Shortcut::PasteCells => Some(Message::Paste),
                Shortcut::PasteValues => Some(Message::PasteCellValues),
                _ => None,
            };
            if let Some(message) = message {
                shell.publish(message);
                shell.capture_event();
                return;
            }
        }
        let before = self
            .selection_text
            .map(|_| tree.children[0].state.downcast_ref::<InputState>().cursor());
        self.input.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        // Arrow navigation can leave the grid without a focused text input.
        // Keep XIM available there, using the formula bar as the composition anchor.
        if let Some(composition) = self.grid_ime
            && matches!(
                event,
                Event::Window(iced::window::Event::RedrawRequested(_))
            )
            && !tree.children[0]
                .state
                .downcast_ref::<InputState>()
                .is_focused()
        {
            use iced::advanced::input_method::{InputMethod, Purpose};
            let bounds = layout.bounds();
            shell.request_input_method(&InputMethod::Enabled {
                cursor: Rectangle {
                    x: bounds.x + 6.,
                    width: 1.,
                    ..bounds
                },
                purpose: Purpose::Normal,
                preedit: composition.as_ref().map(|text| text.as_ref()),
            });
        }
        if release_focus {
            // The next key may arrive before the app's focus operation runs.
            tree.children[0]
                .state
                .downcast_mut::<InputState>()
                .unfocus();
        }
        if let Some(input) = self.selection_text
            && let Some(before) = before
        {
            let state = tree.children[0].state.downcast_ref::<InputState>();
            let cursor = state.cursor();
            if state.is_focused() && cursor != before {
                let selection = cursor.selection(&text_input::Value::new(input));
                if input.starts_with('=') {
                    shell.publish(Message::FormulaCursor(cursor));
                }
                shell.publish(Message::GridTextSelection(input.to_owned(), selection));
            }
        }
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.input
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.input.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
}
