use super::{Message, Renderer, Theme, ui_runtime};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, renderer, text, widget};
use iced::{Event, Length, Rectangle, Size, keyboard, widget::text_input};

pub(super) fn entry_text<'a>(
    key: &'a keyboard::Key,
    modified_key: &keyboard::Key,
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
    // A queued Windows key-up can precede WM_CHAR. Only recover digits
    // that the active layout itself reports without modifiers. Never infer
    // text from a scan code, a dead key, or a modified key.
    if cfg!(windows) && text.is_none() && modifiers.is_empty()
        && matches!(modified_key, keyboard::Key::Unidentified)
        && let keyboard::Key::Character(value) = key
        && value.len() == 1 && value.as_bytes()[0].is_ascii_digit()
    {
        return Some(value.as_str());
    }
    text.filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

#[test]
fn grid_entry_prefers_composed_text_and_does_not_infer_shortcuts() {
    use keyboard::{Key, Modifiers};
    let digit = Key::Character("7".into());
    let unknown = Key::Unidentified;
    let plain = Modifiers::empty();
    assert_eq!(entry_text(&digit, &unknown, plain, Some("７")), Some("７"));
    assert_eq!(entry_text(&digit, &unknown, plain, None), cfg!(windows).then_some("7"));
    assert_eq!(entry_text(&digit, &digit, plain, None), None);
    assert_eq!(entry_text(&Key::Character("a".into()), &unknown, plain, None), None);
    for modifier in [Modifiers::CTRL, Modifiers::ALT, Modifiers::SHIFT] {
        assert_eq!(entry_text(&digit, &unknown, modifier, None), None);
    }
}

// Only override shaping. The editor, selection, clipboard and IME still use
// the original text. CRLF occupies one grapheme and needs just one marker.
pub(super) fn single_line_display(value: &str) -> Option<text_input::Value> {
    if !value.contains(['\r', '\n']) {
        return None;
    }
    let display = value.replace("\r\n", "↵").replace(['\r', '\n'], "↵");
    Some(text_input::Value::new(&display))
}

#[test]
fn formula_display_preserves_break_positions_and_literal_arrows() {
    assert!(single_line_display("=SUM(A1:A2)").is_none());
    let original = "東京\r\n𠮷野\n👩‍💻↵\rViệt";
    let display = single_line_display(original).unwrap();
    assert_eq!(display.to_string(), "東京↵𠮷野↵👩‍💻↵↵Việt");
    assert_eq!(display.len(), text_input::Value::new(original).len());
}

fn insert_break(input: &str, cursor: text_input::Cursor) -> (String, usize) {
    use text_input::cursor::State;
    let mut value = text_input::Value::new(input);
    let at = match cursor.state(&value) {
        State::Index(at) => at,
        State::Selection { start, end } => {
            value.remove_many(start.min(end), start.max(end));
            start.min(end)
        }
    };
    value.insert(at, '\n');
    (value.to_string(), at + 1)
}

pub(super) struct GridFormulaInput<'a> {
    pub(super) grid_ime: Option<&'a Option<iced::advanced::input_method::Preedit>>,
    pub(super) input: text_input::TextInput<'a, Message, Theme, Renderer>,
    pub(super) display: Option<text_input::Value>,
    pub(super) completion: Option<&'static str>,
    pub(super) cell_shortcuts: bool,
    pub(super) selection_text: Option<&'a str>,
    pub(super) release_focus_on_submit: bool,
}

impl Widget<Message, Theme, Renderer> for GridFormulaInput<'_> {
    fn size(&self) -> Size<Length> {
        Widget::size(&self.input)
    }

    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.input as &dyn Widget<Message, Theme, Renderer>)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.children[0].diff(&self.input as &dyn Widget<Message, Theme, Renderer>);
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.input
            .layout(&mut tree.children[0], renderer, limits, self.display.as_ref())
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.input.draw(
            &tree.children[0],
            renderer,
            theme,
            layout,
            cursor,
            self.display.as_ref(),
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
        // Resolve focus on this key event. A later widget operation can run
        // after the next digit has already been delivered to the old cell.
        if self.selection_text.is_some()
            && tree.children[0].state.downcast_ref::<InputState>().is_focused()
            && let Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Tab),
                modifiers,
                ..
            }) = event
            && (modifiers.is_empty() || *modifiers == keyboard::Modifiers::SHIFT)
            && self.grid_ime.is_none_or(Option::is_none)
        {
            // Multiple key presses may share a single view. Until it is rebuilt,
            // route printable input to the new grid cell instead of editing
            // the text retained by the old input widget.
            self.cell_shortcuts = true;
            self.completion = None;
            shell.publish(Message::CommitCellAcross {
                backwards: modifiers.shift(),
                focused: true,
            });
            shell.capture_event();
            return;
        }
        if let Some(input) = self.selection_text
            && let Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Enter),
                modifiers,
                ..
            }) = event
            && *modifiers == keyboard::Modifiers::ALT
            && self.grid_ime.is_none_or(Option::is_none)
            && tree.children[0].state.downcast_ref::<InputState>().is_focused()
        {
            let state = tree.children[0].state.downcast_mut::<InputState>();
            let (draft, at) = insert_break(input, state.cursor());
            state.move_cursor_to(at);
            shell.publish(Message::CellInput(draft));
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
                || (modifiers.command() && !modifiers.alt()))
        {
            shell.publish(if modifiers.command() && modifiers.shift() {
                Message::CommitArray
            } else if modifiers.shift() {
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
        // Leave quick entry synchronously when selecting a whole row or
        // column. The next Ctrl++ must insert cells, not type into the bar.
        if cell_shortcuts
            && self.grid_ime.is_none_or(Option::is_none)
            && let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event
            && matches!(key.as_ref(), keyboard::Key::Named(keyboard::key::Named::Space)
                | keyboard::Key::Character(" "))
            && (*modifiers == keyboard::Modifiers::SHIFT
                || (modifiers.command() && !modifiers.shift() && !modifiers.alt()))
        {
            tree.children[0].state.downcast_mut::<InputState>().unfocus();
            self.cell_shortcuts = false;
            shell.publish(Message::Key(key.clone(), *modifiers));
            shell.capture_event();
            return;
        }
        if cell_shortcuts
            && let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event
            && !modifiers.alt()
            && match key.as_ref() {
                keyboard::Key::Character(".") => modifiers.command() && !modifiers.shift(),
                keyboard::Key::Character("[" | "]" | "{" | "}") => modifiers.command(),
                keyboard::Key::Named(keyboard::key::Named::Backspace) =>
                    *modifiers == keyboard::Modifiers::SHIFT || (modifiers.command() && !modifiers.shift()),
                _ => false,
            }
        {
            shell.publish(Message::Key(key.clone(), *modifiers));
            shell.capture_event();
            return;
        }
        if cell_shortcuts
            && let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event
            && modifiers.command() && !modifiers.alt()
            && (matches!(key.as_ref(), keyboard::Key::Character(";" | ":" | "9" | "0"))
                || (modifiers.shift()
                    && matches!(key.as_ref(), keyboard::Key::Character("1" | "2" | "3" | "4" | "5" | "6"))))
        {
            shell.publish(Message::Key(key.clone(), *modifiers));
            shell.capture_event();
            return;
        }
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
                modified_key,
                modifiers,
                text,
                ..
            }) = event
            && let Some(text) = entry_text(key, modified_key, *modifiers, text.as_deref())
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
        self.input.update(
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
        self.input.mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
}
