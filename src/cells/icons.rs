use crate::{
    layout::Draw,
    model::{ConditionalIcon, IconFamily, PathCommand},
};

type Color = [u8; 4];
const RED: Color = [195, 52, 45, 255];
const AMBER: Color = [181, 120, 12, 255];
const GREEN: Color = [34, 126, 62, 255];
const INK: Color = [52, 59, 67, 255];
const GRAY: Color = [101, 107, 115, 255];
const TRACK: Color = [211, 218, 225, 255];
const WHITE: Color = [255; 4];
const SIZE: f32 = 10.;
const PADDING: f32 = 2.;
const WIDTH_FRACTION: f32 = 0.7;
const HEIGHT_FRACTION: f32 = 0.8;

pub(super) fn size(width: f32, height: f32, scale: f32) -> f32 {
    (SIZE * scale)
        .min(width * WIDTH_FRACTION)
        .min(height * HEIGHT_FRACTION)
}

pub(super) fn inset(size: f32, scale: f32) -> f32 {
    size + PADDING * scale
}

pub(super) fn minimum_width(size: f32) -> f32 {
    (size / WIDTH_FRACTION).max(inset(size, 1.))
}

pub(super) fn minimum_height(size: f32) -> f32 {
    size / HEIGHT_FRACTION
}

pub(crate) fn paints(icon: &ConditionalIcon, width: f32, height: f32, scale: f32) -> bool {
    icon.family != IconFamily::None && width > PADDING * scale && height > 0.
}

struct Icon {
    origin: [f32; 2],
    size: f32,
    draws: Vec<Draw>,
}

impl Icon {
    fn polygon(&mut self, points: impl IntoIterator<Item = [f32; 2]>, fill: Color) {
        let [x, y] = self.origin;
        let mut commands: Vec<_> = points
            .into_iter()
            .enumerate()
            .map(|(i, [u, v])| {
                let p = [x + u * self.size, y + v * self.size];
                if i == 0 {
                    PathCommand::Move(p)
                } else {
                    PathCommand::Line(p)
                }
            })
            .collect();
        commands.push(PathCommand::Close);
        self.draws.push(Draw::Path {
            commands,
            fill: Some(fill),
            stroke: None,
        });
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, fill: Color) {
        self.polygon([[x, y], [x + w, y], [x + w, y + h], [x, y + h]], fill);
    }

    fn disk(&mut self, radius: f32, quarters: u8, fill: Color) {
        if quarters == 0 {
            return;
        }
        let points = (0..=quarters * 8).map(|i| {
            let angle = f32::from(i) * std::f32::consts::TAU / 32.;
            [0.5 + radius * angle.sin(), 0.5 - radius * angle.cos()]
        });
        self.polygon(
            (quarters < 4)
                .then_some([0.5, 0.5])
                .into_iter()
                .chain(points),
            fill,
        );
    }

    fn arrow(&mut self, level: u8, levels: u8, fill: Color) {
        let degrees = match (levels, level) {
            (_, 0) => 90.,
            (4, 1) | (5, 1) => 45.,
            (4, 2) | (5, 3) => -45.,
            (3, 2) | (4, 3) | (5, 4) => -90.,
            _ => 0.,
        };
        let (sin, cos) = crate::layout::rotation_trig(degrees);
        let points = [
            [0., 0.33],
            [0.54, 0.33],
            [0.54, 0.],
            [1., 0.5],
            [0.54, 1.],
            [0.54, 0.67],
            [0., 0.67],
        ];
        self.polygon(
            points.map(|[u, v]| {
                let u = u - 0.5;
                let v = v - 0.5;
                [0.5 + u * cos - v * sin, 0.5 + u * sin + v * cos]
            }),
            fill,
        );
    }

    fn symbol(&mut self, level: u8, fill: Color) {
        match level {
            0 => self.polygon(
                [
                    [0.2, 0.33],
                    [0.33, 0.2],
                    [0.5, 0.37],
                    [0.67, 0.2],
                    [0.8, 0.33],
                    [0.63, 0.5],
                    [0.8, 0.67],
                    [0.67, 0.8],
                    [0.5, 0.63],
                    [0.33, 0.8],
                    [0.2, 0.67],
                    [0.37, 0.5],
                ],
                fill,
            ),
            1 => {
                self.rect(0.41, 0.19, 0.18, 0.40, fill);
                self.rect(0.41, 0.67, 0.18, 0.16, fill);
            }
            _ => self.polygon(
                [
                    [0.15, 0.48],
                    [0.28, 0.37],
                    [0.43, 0.55],
                    [0.72, 0.23],
                    [0.86, 0.35],
                    [0.43, 0.8],
                ],
                fill,
            ),
        }
    }
}

pub(super) fn draw(
    icon: ConditionalIcon,
    [x, y, w, h]: [f32; 4],
    scale: f32,
    right_to_left: bool,
) -> (Vec<Draw>, f32) {
    if !paints(&icon, w, h, scale) {
        return (vec![], 0.);
    }
    let size = size(w, h, scale);
    let left = if right_to_left {
        x + w - inset(size, scale)
    } else {
        x + PADDING * scale
    };
    let mut image = Icon {
        origin: [left, y + (h - size) / 2.],
        size,
        draws: Vec::new(),
    };
    let level = icon.level.min(icon.levels.saturating_sub(1));
    let signal = if level == 0 {
        RED
    } else if level + 1 == icon.levels {
        GREEN
    } else {
        AMBER
    };
    match icon.family {
        IconFamily::Arrows { gray } => {
            image.arrow(level, icon.levels, if gray { GRAY } else { signal })
        }
        IconFamily::Flags => {
            image.rect(0.12, 0.08, 0.1, 0.84, INK);
            image.polygon(
                [
                    [0.22, 0.1],
                    [0.87, 0.1],
                    [0.72, 0.35],
                    [0.87, 0.59],
                    [0.22, 0.59],
                ],
                signal,
            );
        }
        IconFamily::Lights { rim } => {
            if rim {
                image.rect(0.06, 0.06, 0.88, 0.88, INK);
            }
            let color = if icon.levels == 4 {
                [INK, RED, AMBER, GREEN][usize::from(level)]
            } else {
                signal
            };
            image.disk(if rim { 0.36 } else { 0.46 }, 4, color);
        }
        IconFamily::Signs => match level {
            0 => image.polygon([[0.5, 0.03], [0.97, 0.5], [0.5, 0.97], [0.03, 0.5]], RED),
            1 => image.polygon([[0.5, 0.06], [0.97, 0.91], [0.03, 0.91]], AMBER),
            _ => image.disk(0.46, 4, GREEN),
        },
        IconFamily::Symbols { circled } => {
            if circled {
                image.disk(0.48, 4, signal);
            }
            image.symbol(level, if circled { WHITE } else { signal });
        }
        IconFamily::RedToBlack => {
            image.disk(
                0.46,
                4,
                [INK, [113, 56, 58, 255], [161, 52, 47, 255], RED][usize::from(level.min(3))],
            );
        }
        IconFamily::Rating => {
            let width = 0.94 / f32::from(icon.levels);
            for index in 0..icon.levels {
                let h = 0.25 + f32::from(index) * width * 0.8;
                image.rect(
                    0.03 + f32::from(index) * width,
                    0.96 - h,
                    width * 0.72,
                    h,
                    if index <= level { GRAY } else { TRACK },
                );
            }
        }
        IconFamily::Quarters => {
            image.disk(0.48, 4, INK);
            image.disk(0.4, 4, WHITE);
            image.disk(0.4, level.min(4), GRAY);
        }
        IconFamily::Stars => {
            let star = |radius: f32| {
                (0..10).map(move |i| {
                    let angle = i as f32 * std::f32::consts::TAU / 10.;
                    let r = radius * if i % 2 == 0 { 1. } else { 0.46 };
                    [0.5 + r * angle.sin(), 0.5 - r * angle.cos()]
                })
            };
            image.polygon(star(0.49), AMBER);
            if level < 2 {
                image.polygon(star(0.36), WHITE);
            }
            if level == 1 {
                image.polygon(star(0.23), AMBER);
            }
        }
        IconFamily::Triangles => match level {
            0 => image.polygon([[0.05, 0.18], [0.95, 0.18], [0.5, 0.94]], RED),
            1 => image.rect(0.12, 0.39, 0.76, 0.22, AMBER),
            _ => image.polygon([[0.05, 0.82], [0.95, 0.82], [0.5, 0.06]], GREEN),
        },
        IconFamily::Boxes => {
            image.rect(0.06, 0.06, 0.88, 0.88, INK);
            for (i, [x, y]) in [[0.12, 0.12], [0.53, 0.12], [0.53, 0.53], [0.12, 0.53]]
                .into_iter()
                .enumerate()
            {
                image.rect(
                    x,
                    y,
                    0.35,
                    0.35,
                    if i < usize::from(level) { GRAY } else { WHITE },
                );
            }
        }
        IconFamily::None => unreachable!(),
    }
    (image.draws, inset(size, scale))
}
