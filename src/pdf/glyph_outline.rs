use crate::{
    layout::{Draw, Glyph, TextEngine},
    model::PathCommand,
};

pub(crate) fn stroked(engine: &TextEngine, glyph: &Glyph) -> Option<Draw> {
    let Draw::Path { commands, fill, .. } = outline(engine, glyph)? else {
        return None;
    };
    Some(Draw::Path {
        commands,
        fill: None,
        stroke: Some(crate::model::ShapeStroke {
            color: fill?,
            width: glyph.outline_width(),
            dash: vec![],
            style: Default::default(),
        }),
    })
}

/// Keep continuation marks vector without giving them duplicate PDF text.
pub(crate) fn outline(engine: &TextEngine, glyph: &Glyph) -> Option<Draw> {
    struct Builder<'a> {
        glyph: &'a Glyph,
        unit: f32,
        skew: f32,
        paths: Vec<PathCommand>,
    }
    impl Builder<'_> {
        fn point(&self, x: f32, y: f32) -> [f32; 2] {
            let dx = (x + self.skew * y) * self.unit;
            let dy = -y * self.unit;
            let [a, b, c, d] = self.glyph.linear_transform();
            [
                self.glyph.x + a * dx + c * dy,
                self.glyph.y + b * dx + d * dy,
            ]
        }
    }
    impl ttf_parser::OutlineBuilder for Builder<'_> {
        fn move_to(&mut self, x: f32, y: f32) {
            self.paths.push(PathCommand::Move(self.point(x, y)));
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.paths.push(PathCommand::Line(self.point(x, y)));
        }
        fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
            let a = self.point(x1, y1);
            let b = self.point(x, y);
            self.paths.push(PathCommand::Quad([a[0], a[1], b[0], b[1]]));
        }
        fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
            let a = self.point(x1, y1);
            let b = self.point(x2, y2);
            let c = self.point(x, y);
            self.paths
                .push(PathCommand::Cubic([a[0], a[1], b[0], b[1], c[0], c[1]]));
        }
        fn close(&mut self) {
            self.paths.push(PathCommand::Close);
        }
    }
    engine
        .fonts
        .db()
        .with_face_data(glyph.font, |data, index| {
            let face = ttf_parser::Face::parse(data, index).ok()?;
            let mut b = Builder {
                glyph,
                unit: glyph.size / face.units_per_em() as f32,
                skew: if glyph
                    .cache_flags
                    .contains(cosmic_text::CacheKeyFlags::FAKE_ITALIC)
                {
                    14_f32.to_radians().tan()
                } else {
                    0.
                },
                paths: Vec::new(),
            };
            face.outline_glyph(ttf_parser::GlyphId(glyph.id), &mut b)?;
            Some(Draw::Path {
                commands: b.paths,
                fill: Some([glyph.color[0], glyph.color[1], glyph.color[2], 255]),
                stroke: None,
            })
        })
        .flatten()
}
