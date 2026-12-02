use super::*;
use std::cell::RefCell;

pub(super) struct ChartSheet<'a> {
    pub sheet: &'a Sheet,
    pub sheets: &'a [Sheet],
    pub chart: &'a Chart,
    pub document_language: Option<String>,
    pub selected: bool,
    pub revision: u64,
}

#[derive(Default)]
pub(super) struct State {
    engine: RefCell<Option<TextEngine>>,
    image: RefCell<Option<RenderedChart>>,
}

struct RenderedChart {
    revision: u64,
    size: iced::Size,
    handle: image::Handle,
}

impl ChartSheet<'_> {
    fn chart_layout(
        &self,
        viewport: iced::Size,
        pointer: Option<Point>,
    ) -> Option<ui_runtime::ChartSheetLayout> {
        let [_, _, w, h] = self.chart.placement(self.sheet, 0).bounds(self.sheet)?;
        ui_runtime::chart_sheet_layout([w, h], viewport, pointer)
    }
}

impl canvas::Program<Message> for ChartSheet<'_> {
    type State = State;

    fn update(
        &self,
        _: &mut State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        if !matches!(
            event,
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        ) {
            return None;
        }
        let point = cursor.position_in(bounds)?;
        self.chart_layout(bounds.size(), Some(point))?
            .hit
            .then(|| canvas::Action::publish(Message::ChartSelect(0)).and_capture())
    }

    fn draw(
        &self,
        state: &State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        frame.fill_rectangle(
            Point::ORIGIN,
            bounds.size(),
            Color::from_rgb8(241, 243, 246),
        );
        if let Some(layout) = self.chart_layout(bounds.size(), None) {
            let rect = layout.rect;
            let mut cached = state.image.borrow_mut();
            let size = rect.size();
            let mut engine = state.engine.borrow_mut();
            let engine = engine.get_or_insert_with(TextEngine::default);
            let language_changed = engine.set_document_language(self.document_language.as_deref());
            if language_changed
                || cached
                    .as_ref()
                    .is_none_or(|image| image.revision != self.revision || image.size != size)
            {
                let page = layout::chart_surface_in_workbook(
                    self.sheet,
                    self.sheets,
                    self.chart,
                    engine,
                    size.width,
                    size.height,
                );
                let (width, height, pixels) = engine.raster(&page, layout.density);
                *cached = Some(RenderedChart {
                    revision: self.revision,
                    size,
                    handle: image::Handle::from_rgba(width, height, pixels),
                });
            }
            if let Some(image) = &*cached {
                frame.draw_image(rect, &image.handle);
            }
            if self.selected {
                frame.stroke(
                    &canvas::Path::rectangle(Point::new(rect.x, rect.y), size),
                    canvas::Stroke::default()
                        .with_width(1.)
                        .with_color(Color::from_rgb8(24, 104, 69)),
                );
            }
        }
        vec![frame.into_geometry()]
    }
}
