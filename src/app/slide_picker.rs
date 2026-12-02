use super::{Element, Message, Theme};
use iced::advanced::Renderer as _;
use iced::advanced::text::{Paragraph, Renderer as _};
use iced::advanced::{
    Clipboard, Layout, Shell, Text, Widget, layout, mouse, overlay, renderer, text, widget,
};
use iced::{Event, Length, Point, Rectangle, Renderer, Size, Vector, alignment};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone)]
pub(super) struct PickerOption {
    pub index: usize,
    pub label: String,
}

impl PickerOption {
    // The closed selector draws its own caption. Keep the selection identity
    // for the menu and wheel navigation without drawing the label twice.
    pub fn without_caption(mut self) -> Self {
        self.label.clear();
        self
    }
}

impl PartialEq for PickerOption {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index
    }
}

impl std::fmt::Display for PickerOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

/// Keep the closed selector within the toolbar while giving its menu
/// room for complete labels. The native pick list owns interaction and state.
pub(super) struct CompactPicker<'a> {
    pub inner: Element<'a, Message>,
    pub label: String,
    pub selected: bool,
    pub text_size: u32,
    pub horizontal_padding: f32,
    pub menu_width: f32,
}

impl Widget<Message, Theme, Renderer> for CompactPicker<'_> {
    fn size(&self) -> Size<Length> {
        self.inner.as_widget().size()
    }

    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.inner)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.diff_children(std::slice::from_ref(&self.inner));
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let closed = self
            .inner
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        let size = closed.size();
        let menu = layout::Node::new(Size::new(self.menu_width.max(size.width), size.height));
        layout::Node::with_children(size, vec![closed, menu])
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
        let closed = layout.children().next().unwrap();
        self.inner.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            closed,
            cursor,
            viewport,
        );
        let bounds = closed.bounds();
        let padding = self.horizontal_padding;
        let size = iced::Pixels(self.text_size as f32);
        let label_bounds = Rectangle {
            x: bounds.x + padding,
            width: (bounds.width - 2. * padding - size.0).max(0.),
            ..bounds
        };
        let Some(clip) = label_bounds.intersection(viewport) else {
            return;
        };
        let colors =
            iced::widget::pick_list::default(theme, iced::widget::pick_list::Status::Active);
        let template = Text {
            content: (),
            bounds: Size::new(f32::INFINITY, bounds.height),
            size,
            line_height: text::LineHeight::default(),
            font: renderer.default_font(),
            align_x: text::Alignment::Default,
            align_y: alignment::Vertical::Center,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::None,
        };
        let measure = |text: &str| {
            <Renderer as text::Renderer>::Paragraph::with_text(template.with_content(text))
                .min_width()
        };
        let label = if measure(&self.label) <= label_bounds.width {
            self.label.clone()
        } else {
            let ends: Vec<_> = self
                .label
                .grapheme_indices(true)
                .map(|(end, _)| end)
                .collect();
            let fitted = ends.partition_point(|&end| {
                measure(&format!("{}…", &self.label[..end])) <= label_bounds.width
            });
            match fitted.checked_sub(1) {
                Some(index) => format!("{}…", &self.label[..ends[index]]),
                None => String::new(),
            }
        };
        renderer.with_layer(clip, |renderer| {
            renderer.fill_text(
                template.with_content(label),
                Point::new(label_bounds.x, bounds.center_y()),
                if self.selected {
                    colors.text_color
                } else {
                    colors.placeholder_color
                },
                clip,
            )
        });
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.inner.as_widget_mut().operate(
            &mut tree.children[0],
            layout.children().next().unwrap(),
            renderer,
            operation,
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
        self.inner.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout.children().next().unwrap(),
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.inner.as_widget().mouse_interaction(
            &tree.children[0],
            layout.children().next().unwrap(),
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut widget::Tree,
        layout: Layout<'a>,
        renderer: &Renderer,
        viewport: &Rectangle,
        mut translation: Vector,
    ) -> Option<overlay::Element<'a, Message, Theme, Renderer>> {
        let mut children = layout.children();
        let closed = children.next().unwrap().bounds();
        let menu = children.next().unwrap();
        let left = (closed.x + translation.x + closed.width - menu.bounds().width).max(viewport.x);
        translation.x = left - menu.position().x;
        self.inner.as_widget_mut().overlay(
            &mut tree.children[0],
            menu,
            renderer,
            viewport,
            translation,
        )
    }
}
