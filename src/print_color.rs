//! Print color conversion. Original sheet styles and decoded assets stay untouched.
use crate::{
    layout::{Draw, GradientGeometry, Page},
    model::SlidePrintColor,
    pictures::RasterImage,
};
use std::{collections::HashMap, sync::Arc};
// Retain originals too: temporary raster glyph allocations may otherwise reuse pointer keys.
pub type GrayImages = HashMap<(usize, bool), (Arc<RasterImage>, Arc<RasterImage>)>;
pub(crate) fn marker(mode: SlidePrintColor) -> Option<Draw> {
    match mode {
        SlidePrintColor::Color => None,
        SlidePrintColor::Grayscale => Some(Draw::Grayscale),
        SlidePrintColor::BlackWhite => Some(Draw::BlackWhite),
    }
}
pub fn is_grayscale(page: &Page) -> bool {
    page.draws
        .iter()
        .any(|d| matches!(d, Draw::Grayscale | Draw::BlackWhite))
}
pub(crate) fn is_black_white(page: &Page) -> bool {
    page.draws.iter().any(|d| matches!(d, Draw::BlackWhite))
}
pub fn gray([r, g, b]: [u8; 3]) -> [u8; 3] {
    let v = ((luminance([r, g, b]) + 128) >> 8) as u8;
    [v; 3]
}
fn luminance([r, g, b]: [u8; 3]) -> u32 {
    77 * u32::from(r) + 150 * u32::from(g) + 29 * u32::from(b)
}
pub fn rgba_to_gray(pixels: &mut [u8]) {
    rgba_to_monochrome(pixels, false);
}
pub(crate) fn rgba_to_monochrome(pixels: &mut [u8], binary: bool) {
    for p in pixels.chunks_exact_mut(4) {
        let color = monochrome([p[0], p[1], p[2]], binary);
        p[..3].copy_from_slice(&color);
    }
}
fn monochrome(rgb: [u8; 3], binary: bool) -> [u8; 3] {
    let gray = gray(rgb);
    if binary {
        [if gray[0] >= 128 { 255 } else { 0 }; 3]
    } else {
        gray
    }
}
pub fn black_text_and_lines(draw: &mut Draw) {
    match draw {
        Draw::Glyph(g) => g.color = [0; 3],
        Draw::Line { color, .. } => *color = [0; 3],
        Draw::Path { fill, stroke, .. } => {
            if let Some(c) = fill {
                c[..3].fill(0);
            }
            if let Some(s) = stroke {
                s.color[..3].fill(0);
            }
        }
        _ => {}
    }
}
pub fn grayscale_draw(draw: Draw, images: &mut GrayImages) -> Draw {
    monochrome_draw(draw, images, false)
}

fn binary_gradient(stops: &[(u32, [u8; 4])]) -> Vec<(u32, [u8; 4])> {
    let convert = |[r, g, b, a]: [u8; 4]| {
        let [value, ..] = monochrome([r, g, b], true);
        [value, value, value, a]
    };
    let mut output = Vec::with_capacity(stops.len());
    let Some(&(position, first)) = stops.first() else {
        return output;
    };
    output.push((position, convert(first)));
    for pair in stops.windows(2) {
        let [(start, [r0, g0, b0, a0]), (end, [r1, g1, b1, a1])] = [pair[0], pair[1]];
        let from = convert(pair[0].1)[0];
        let to = convert(pair[1].1)[0];
        if start < end && from != to {
            let left = f64::from(luminance([r0, g0, b0]));
            let right = f64::from(luminance([r1, g1, b1]));
            // The rounded gray sample changes classification at 127.5.
            let t = (127.5 * 256. - left) / (right - left);
            let offset = (t * f64::from(end - start)).round() as u32;
            let alpha = (f64::from(a0) + t * (f64::from(a1) - f64::from(a0))).round() as u8;
            // Coincident stops give each side its own constant color while the
            // opacity mask remains continuous across the color discontinuity.
            output.push((start + offset, [from, from, from, alpha]));
            output.push((start + offset, [to, to, to, alpha]));
        }
        output.push((end, convert(pair[1].1)));
    }
    output
}

pub(crate) fn monochrome_draw(mut draw: Draw, images: &mut GrayImages, binary: bool) -> Draw {
    let gray = |rgb| monochrome(rgb, binary);
    match &mut draw {
        Draw::Glyph(g) => g.color = gray(g.color),
        Draw::Rect { color, .. } | Draw::Line { color, .. } => *color = gray(*color),
        Draw::GradientRect {
            x,
            y,
            w,
            h,
            start,
            end,
        } if binary => {
            let [r0, g0, b0] = *start;
            let [r1, g1, b1] = *end;
            return Draw::GradientFill {
                bounds: [*x, *y, *w, *h],
                geometry: GradientGeometry::Linear([[*x, *y], [*x + *w, *y]]),
                stops: binary_gradient(&[(0, [r0, g0, b0, 255]), (100_000, [r1, g1, b1, 255])]),
                clip_path: None,
            };
        }
        Draw::GradientRect { start, end, .. } => {
            *start = gray(*start);
            *end = gray(*end);
        }
        Draw::GradientFill { stops, .. } if binary => {
            *stops = binary_gradient(stops);
        }
        Draw::GradientFill { stops, .. } => {
            for (_, color) in stops {
                let [r, g, b, _] = *color;
                color[..3].copy_from_slice(&gray([r, g, b]));
            }
        }
        Draw::Path { fill, stroke, .. } => {
            if let Some(c) = fill {
                let g = gray([c[0], c[1], c[2]]);
                c[..3].copy_from_slice(&g);
            }
            if let Some(s) = stroke {
                let g = gray([s.color[0], s.color[1], s.color[2]]);
                s.color[..3].copy_from_slice(&g);
            }
        }
        Draw::Image { image, .. } | Draw::AffineImage { image, .. } => {
            let key = (Arc::as_ptr(image) as usize, binary);
            let entry = images.entry(key).or_insert_with(|| {
                let mut converted = (**image).clone();
                rgba_to_monochrome(&mut converted.pixels, binary);
                (image.clone(), Arc::new(converted))
            });
            *image = entry.1.clone();
        }
        _ => {}
    }
    draw
}
