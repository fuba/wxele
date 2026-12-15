use crate::ui_abi::HEADER_RASTER_SIDE;

const SIDE: usize = HEADER_RASTER_SIDE;
const SCALE: f32 = SIDE as f32 / 26.;
const STROKE: f32 = 1.35;
const HALF_STROKE: f32 = STROKE / 2.;

struct Coverage([[u8; 4]; SIDE * SIDE]);

impl Coverage {
    fn shape(
        &mut self,
        color: u8,
        [left, top, right, bottom]: [f32; 4],
        contains: impl Fn(f32, f32) -> bool,
    ) {
        let start = |point: f32| ((point * SCALE) as usize).min(SIDE);
        let end = |point: f32| (start(point) + 1).min(SIDE);
        for y in start(top)..end(bottom) {
            for x in start(left)..end(right) {
                for (sample, [dx, dy]) in [[0.25, 0.25], [0.75, 0.25], [0.25, 0.75], [0.75, 0.75]]
                    .into_iter()
                    .enumerate()
                {
                    if contains((x as f32 + dx) / SCALE, (y as f32 + dy) / SCALE) {
                        self.0[y * SIDE + x][sample] = color;
                    }
                }
            }
        }
    }

    fn line(&mut self, [x0, y0]: [f32; 2], [x1, y1]: [f32; 2]) {
        self.stroke([x0, y0], [x1, y1], HALF_STROKE, 1);
    }

    fn stroke(&mut self, [x0, y0]: [f32; 2], [x1, y1]: [f32; 2], radius: f32, color: u8) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let length_squared = dx * dx + dy * dy;
        if length_squared == 0. {
            return;
        }
        self.shape(
            color,
            [
                x0.min(x1) - radius,
                y0.min(y1) - radius,
                x0.max(x1) + radius,
                y0.max(y1) + radius,
            ],
            |x, y| {
                let x = x - x0;
                let y = y - y0;
                let projection = ((x * dx + y * dy) / length_squared).clamp(0., 1.);
                let nearest_x = x - projection * dx;
                let nearest_y = y - projection * dy;
                nearest_x * nearest_x + nearest_y * nearest_y <= radius * radius
            },
        );
    }

    fn letter(&mut self, x: f32, y: f32, letter: u8) {
        // These display glyphs belong to the icon design and are independent of document fonts.
        let (paths, radius): (&[&[[f32; 2]]], f32) = match letter {
            b'A' => (
                &[
                    &[[1., 21.], [7.5, 4.], [8.5, 4.], [15., 21.]],
                    &[[4., 15.], [12., 15.]],
                ],
                1.1,
            ),
            b'B' => (
                &[
                    &[
                        [2., 22.],
                        [2., 4.],
                        [8., 4.],
                        [11., 5.],
                        [12., 7.],
                        [12., 9.],
                        [10., 12.],
                        [2., 12.],
                    ],
                    &[
                        [10., 12.],
                        [13., 14.],
                        [14., 17.],
                        [13., 20.],
                        [10., 22.],
                        [2., 22.],
                    ],
                ],
                1.3,
            ),
            b'I' => (
                &[
                    &[[4., 4.], [13., 4.]],
                    &[[9., 4.], [5., 22.]],
                    &[[1., 22.], [10., 22.]],
                ],
                0.9,
            ),
            b'U' => (
                &[&[
                    [2., 4.],
                    [2., 16.],
                    [3., 20.],
                    [6., 22.],
                    [9., 22.],
                    [12., 20.],
                    [13., 16.],
                    [13., 4.],
                ]],
                1.0,
            ),
            b'S' => (
                &[&[
                    [13., 5.],
                    [10., 4.],
                    [6., 4.],
                    [3., 5.],
                    [2., 8.],
                    [3., 10.],
                    [6., 12.],
                    [10., 13.],
                    [13., 15.],
                    [14., 18.],
                    [12., 21.],
                    [9., 22.],
                    [5., 22.],
                    [2., 21.],
                ]],
                1.0,
            ),
            _ => return,
        };
        for path in paths {
            for segment in path.windows(2) {
                let start = segment[0];
                let end = segment[1];
                self.stroke(
                    [x + start[0], y + start[1]],
                    [x + end[0], y + end[1]],
                    radius,
                    1,
                );
            }
        }
    }
}

pub(crate) fn raster_icon(commands: &[[u8; 5]], ink: [u8; 3], output: &mut [u8]) {
    let mut coverage = Coverage([[0; 4]; SIDE * SIDE]);
    let colors = [ink, [30, 117, 168], [224, 180, 50], [255, 255, 255]];
    let mut polygon_start = [0.; 2];
    let mut previous = [0.; 2];
    for &[opcode, a, b, c, d] in commands {
        let letter = c;
        let [a, b, c, d] = [a, b, c, d].map(f32::from);
        match opcode {
            1 => coverage.line([a, b], [c, d]),
            2 => {
                for (start, end) in [
                    ([a, b], [a + c, b]),
                    ([a + c, b], [a + c, b + d]),
                    ([a + c, b + d], [a, b + d]),
                    ([a, b + d], [a, b]),
                ] {
                    coverage.line(start, end);
                }
            }
            3 => {
                polygon_start = [a, b];
                previous = polygon_start;
            }
            4 => {
                coverage.line(previous, [a, b]);
                previous = [a, b];
            }
            5 => coverage.line(previous, polygon_start),
            6 => {
                let outer = c + HALF_STROKE;
                let inner = (c - HALF_STROKE).max(0.);
                coverage.shape(1, [a - outer, b - outer, a + outer, b + outer], |x, y| {
                    let distance = (x - a) * (x - a) + (y - b) * (y - b);
                    (inner * inner..=outer * outer).contains(&distance)
                });
            }
            7 | 8 => coverage.shape(opcode - 5, [a, b, a + c, b + d], |x, y| {
                (a..a + c).contains(&x) && (b..b + d).contains(&y)
            }),
            9 => coverage.letter(a, b, letter),
            10 => coverage.shape(4, [a, b, a + c, b + d], |x, y| {
                (a..a + c).contains(&x) && (b..b + d).contains(&y)
            }),
            11 => coverage.stroke([a, b], [c, d], HALF_STROKE, 2),
            _ => {}
        }
    }
    for (pixel, samples) in output.chunks_exact_mut(4).zip(coverage.0) {
        let mut sum = [0u16; 3];
        let mut count = 0u16;
        for value in samples.into_iter().filter(|&value| value != 0) {
            for (total, channel) in sum.iter_mut().zip(colors[usize::from(value - 1)]) {
                *total += u16::from(channel);
            }
            count += 1;
        }
        let [r, g, b] = sum.map(|value| (value / count.max(1)) as u8);
        pixel.copy_from_slice(&[r, g, b, (count * 255 / 4) as u8]);
    }
}
