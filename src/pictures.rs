use crate::{
    Result,
    model::{
        Picture, PictureAlphaEffect, PictureColorEffect, PictureColorPipeline, PictureEffectStage,
        ShapePictureFill,
    },
};
use std::{io::Cursor, sync::Arc};

#[derive(Debug, Clone)]
pub struct RasterImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}
impl RasterImage {
    pub(crate) fn average_axes(&self, [horizontal, vertical]: [bool; 2]) -> Self {
        let width = if horizontal { 1 } else { self.width };
        let height = if vertical { 1 } else { self.height };
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        let sample_count = u64::from(self.width / width) * u64::from(self.height / height);
        for y in 0..height {
            for x in 0..width {
                let mut alpha = 0_u64;
                let mut color = [0_u64; 3];
                for sy in y * (self.height / height)..(y + 1) * (self.height / height) {
                    for sx in x * (self.width / width)..(x + 1) * (self.width / width) {
                        let start = ((sy * self.width + sx) * 4) as usize;
                        let pixel = &self.pixels[start..start + 4];
                        let weight = u64::from(pixel[3]);
                        alpha += weight;
                        for (sum, &channel) in color.iter_mut().zip(pixel) {
                            *sum += u64::from(channel) * weight;
                        }
                    }
                }
                pixels.extend(
                    color.map(|sum| (sum + alpha / 2).checked_div(alpha).unwrap_or(0) as u8),
                );
                pixels.push(((alpha + sample_count / 2) / sample_count) as u8);
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    pub(crate) fn sample(&self, x: f32, y: f32) -> [u8; 4] {
        self.sample_with_repeat(x, y, [false; 2])
    }

    pub(crate) fn sample_with_repeat(&self, x: f32, y: f32, repeat: [bool; 2]) -> [u8; 4] {
        let neighbors = |position: f32, length: u32, repeat: bool| {
            if repeat {
                let start = position.floor();
                let first = (start as i32).rem_euclid(length as i32) as u32;
                (first, (first + 1) % length, position - start)
            } else {
                let position = position.clamp(0., length.saturating_sub(1) as f32);
                let first = position.floor() as u32;
                (first, (first + 1).min(length - 1), position - first as f32)
            }
        };
        let (x0, x1, fx) = neighbors(x, self.width, repeat[0]);
        let (y0, y1, fy) = neighbors(y, self.height, repeat[1]);
        let mut rgba = [0f32; 4];
        for (sx, sy, weight) in [
            (x0, y0, (1. - fx) * (1. - fy)),
            (x1, y0, fx * (1. - fy)),
            (x0, y1, (1. - fx) * fy),
            (x1, y1, fx * fy),
        ] {
            let pos = ((sy * self.width + sx) * 4) as usize;
            let a = self.pixels[pos + 3] as f32 * weight;
            for (channel, value) in rgba[..3].iter_mut().enumerate() {
                *value += self.pixels[pos + channel] as f32 * a;
            }
            rgba[3] += a;
        }
        if rgba[3] <= 0. {
            return [0, 0, 0, 0];
        }
        [
            (rgba[0] / rgba[3]).round() as u8,
            (rgba[1] / rgba[3]).round() as u8,
            (rgba[2] / rgba[3]).round() as u8,
            rgba[3].round() as u8,
        ]
    }
}
pub fn dimensions(data: &[u8]) -> Result<(u32, u32)> {
    use image::ImageDecoder;
    Ok(embedded_decoder(data)?.dimensions())
}

pub(crate) fn embedded_decoder(data: &[u8]) -> Result<impl image::ImageDecoder + '_> {
    use image::ImageDecoder;
    if data.len() > 32 * 1024 * 1024 {
        return Err("画像は32 MiB以内にしてください".into());
    }
    let format = image::guess_format(data).map_err(|e| e.to_string())?;
    if !matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg) {
        return Err("対応画像形式は PNG / JPEG です".into());
    }
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    let mut reader = image::ImageReader::with_format(Cursor::new(data), format);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || w > 16384 || h > 16384 || w as u64 * h as u64 > 32_000_000 {
        return Err("画像サイズが上限を超えています（3200万画素まで）".into());
    }
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits
        .reserve(decoder.total_bytes())
        .map_err(|e| e.to_string())?;
    decoder.set_limits(limits).map_err(|e| e.to_string())?;
    Ok(decoder)
}

pub(crate) fn embedded_dpi(data: &[u8]) -> Option<[f32; 2]> {
    if let Some(chunks) = data.strip_prefix(b"\x89PNG\r\n\x1a\n") {
        png_dpi(chunks)
    } else {
        jpeg_dpi(data)
    }
}

fn png_dpi(mut chunks: &[u8]) -> Option<[f32; 2]> {
    let mut exif = None;
    while let Some(header) = chunks.first_chunk::<8>() {
        let size = u32::from_be_bytes(header[..4].try_into().ok()?) as usize;
        let kind = &header[4..];
        if kind == b"IDAT" || kind == b"IEND" {
            break;
        }
        let end = 8usize.checked_add(size)?;
        let payload = chunks.get(8..end)?;
        chunks = chunks.get(end.checked_add(4)?..)?;
        if kind == b"pHYs"
            && let &[x0, x1, x2, x3, y0, y1, y2, y3, 1] = payload
        {
            let density = [
                u32::from_be_bytes([x0, x1, x2, x3]),
                u32::from_be_bytes([y0, y1, y2, y3]),
            ];
            if !density.contains(&0) {
                return Some(density.map(|value| value as f32 * 0.0254));
            }
        } else if kind == b"eXIf" && exif.is_none() {
            exif = exif_dpi(payload);
        }
    }
    exif
}

fn jpeg_dpi(data: &[u8]) -> Option<[f32; 2]> {
    let mut segments = data.strip_prefix(b"\xff\xd8")?;
    let mut exif = None;
    while let Some(rest) = segments.strip_prefix(b"\xff") {
        let Some(marker_index) = rest.iter().position(|&byte| byte != 0xff) else {
            break;
        };
        let marker = rest[marker_index];
        segments = &rest[marker_index + 1..];
        match marker {
            0xda | 0xd9 | 0 => break,
            0x01 | 0xd0..=0xd7 => continue,
            _ => {}
        }
        let Some(length) = segments
            .first_chunk::<2>()
            .map(|bytes| u16::from_be_bytes(*bytes))
        else {
            break;
        };
        let Some(payload) = segments.get(2..usize::from(length)) else {
            break;
        };
        segments = &segments[usize::from(length)..];
        if marker == 0xe0
            && let Some(&[_, _, unit, x0, x1, y0, y1, _, _, ..]) = payload.strip_prefix(b"JFIF\0")
            && matches!(unit, 1 | 2)
        {
            let density = [u16::from_be_bytes([x0, x1]), u16::from_be_bytes([y0, y1])];
            if !density.contains(&0) {
                let factor = if unit == 1 { 1. } else { 2.54 };
                return Some(density.map(|value| f32::from(value) * factor));
            }
        } else if marker == 0xe1
            && exif.is_none()
            && let Some(tiff) = payload.strip_prefix(b"Exif\0\0")
        {
            exif = exif_dpi(tiff);
        }
    }
    exif
}

fn exif_dpi(tiff: &[u8]) -> Option<[f32; 2]> {
    let little_endian = match tiff.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let short = |bytes: &[u8]| {
        let bytes = *bytes.first_chunk::<2>()?;
        Some(if little_endian {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    };
    let long = |bytes: &[u8]| {
        let bytes = *bytes.first_chunk::<4>()?;
        Some(if little_endian {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    };
    if short(tiff.get(2..)?)? != 42 {
        return None;
    }
    let directory = tiff.get(long(tiff.get(4..)?)? as usize..)?;
    let count = usize::from(short(directory)?);
    let mut resolution = [None; 2];
    let mut unit = 2;
    for entry in directory.get(2..2 + count * 12)?.chunks_exact(12) {
        if long(&entry[4..])? != 1 {
            continue;
        }
        let tag = short(entry)?;
        match (tag, short(&entry[2..])?) {
            (0x011a | 0x011b, 5) => {
                let rational = tiff.get(long(&entry[8..])? as usize..)?;
                let numerator = long(rational)?;
                let denominator = long(rational.get(4..)?)?;
                if numerator == 0 || denominator == 0 {
                    return None;
                }
                resolution[usize::from(tag - 0x011a)] = Some(numerator as f32 / denominator as f32);
            }
            (0x0128, 3) => unit = short(&entry[8..])?,
            _ => {}
        }
    }
    let factor = match unit {
        2 => 1.,
        3 => 2.54,
        _ => return None,
    };
    Some([resolution[0]? * factor, resolution[1]? * factor])
}

#[cfg(test)]
#[test]
fn jfif_density_requires_absolute_units_and_two_nonzero_axes() {
    let mut jpeg = *b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x02\x01\0\x60\0\xc0\0\0";
    assert_eq!(embedded_dpi(&jpeg), Some([96., 192.]));
    jpeg[13] = 2;
    assert_eq!(embedded_dpi(&jpeg), Some([96. * 2.54, 192. * 2.54]));
    jpeg[13] = 0;
    assert_eq!(embedded_dpi(&jpeg), None);
    assert_eq!(embedded_dpi(&jpeg[..15]), None);
}

#[cfg(test)]
#[test]
fn exif_density_reads_both_byte_orders_and_rejects_invalid_rationals() {
    for little_endian in [false, true] {
        let short = |n: u16| {
            if little_endian {
                n.to_le_bytes()
            } else {
                n.to_be_bytes()
            }
        };
        let long = |n: u32| {
            if little_endian {
                n.to_le_bytes()
            } else {
                n.to_be_bytes()
            }
        };
        let mut tiff = if little_endian {
            b"II".to_vec()
        } else {
            b"MM".to_vec()
        };
        tiff.extend(short(42));
        tiff.extend(long(8));
        tiff.extend(short(3));
        for (tag, offset) in [(0x011a, 50), (0x011b, 58)] {
            tiff.extend(short(tag));
            tiff.extend(short(5));
            tiff.extend(long(1));
            tiff.extend(long(offset));
        }
        tiff.extend(short(0x0128));
        tiff.extend(short(3));
        tiff.extend(long(1));
        tiff.extend(short(3));
        tiff.extend(short(0));
        tiff.extend(long(0));
        for numerator in [150, 200] {
            tiff.extend(long(numerator));
            tiff.extend(long(2));
        }
        let mut jpeg = b"\xff\xd8\xff\xe1".to_vec();
        jpeg.extend((tiff.len() as u16 + 8).to_be_bytes());
        jpeg.extend(b"Exif\0\0");
        jpeg.extend(&tiff);
        assert_eq!(embedded_dpi(&jpeg), Some([75. * 2.54, 100. * 2.54]));
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend((tiff.len() as u32).to_be_bytes());
        png.extend(b"eXIf");
        png.extend(&tiff);
        png.extend([0; 4]); // CRC bytes, skipped by the metadata reader.
        assert_eq!(embedded_dpi(&png), Some([75. * 2.54, 100. * 2.54]));
        png.extend(b"\0\0\0\x09pHYs\0\0\x0e\xc4\0\0\x1d\x88\x01\0\0\0\0");
        assert_eq!(embedded_dpi(&png), Some([3780. * 0.0254, 7560. * 0.0254]));
        jpeg.extend(b"\xff\xe0\0\x10JFIF\0\x01\x02\x01\0\x60\0\xc0\0\0");
        assert_eq!(embedded_dpi(&jpeg), Some([96., 192.]));
        jpeg.truncate(12 + tiff.len());
        jpeg[12 + 62..].fill(0);
        assert_eq!(embedded_dpi(&jpeg), None);
    }
}

pub(crate) fn read_file(path: &std::path::Path) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut data = Vec::new();
    std::fs::File::open(path)
        .map_err(|error| error.to_string())?
        .take(32 * 1024 * 1024 + 1)
        .read_to_end(&mut data)
        .map_err(|error| error.to_string())?;
    Ok(data)
}
pub fn decode(picture: &Picture) -> Result<Arc<RasterImage>> {
    let alpha = picture_alpha_effects(picture);
    decode_with_effects(
        &picture.data,
        picture.crop,
        [picture.flip_horizontal, picture.flip_vertical],
        |raster| {
            if let Some(pipeline) = &picture.color_pipeline {
                pipeline.with_picture_edits(picture).apply(raster);
                return;
            }
            apply_color_effects(
                raster,
                picture.grayscale == Some(true),
                &[],
                &picture.bilevel_thresholds,
            );
            apply_alpha_effects(raster, &alpha);
        },
    )
}

impl Picture {
    pub(crate) fn luminance(&self) -> Option<[i32; 2]> {
        self.color_pipeline
            .as_ref()?
            .changes
            .iter()
            .find_map(|(_, effect)| match *effect {
                PictureColorEffect::Luminance {
                    brightness,
                    contrast,
                } => Some([brightness, contrast]),
                _ => None,
            })
    }

    pub(crate) fn set_luminance(&mut self, [brightness, contrast]: [i32; 2]) {
        let initial = PictureEffectStage {
            grayscale: self.grayscale == Some(true),
            bilevel: self.bilevel_thresholds.clone(),
            alpha: picture_alpha_effects(self).into_owned(),
        };
        let pipeline = self
            .color_pipeline
            .get_or_insert_with(|| PictureColorPipeline {
                changes: Vec::new(),
                final_stage: initial,
            });
        let replacement = PictureColorEffect::Luminance {
            brightness,
            contrast,
        };
        if let Some((_, effect)) = pipeline
            .changes
            .iter_mut()
            .find(|(_, effect)| matches!(effect, PictureColorEffect::Luminance { .. }))
        {
            *effect = replacement;
        } else {
            pipeline
                .changes
                .push((std::mem::take(&mut pipeline.final_stage), replacement));
        }
    }
}

impl PictureColorPipeline {
    pub(crate) fn with_picture_edits(&self, picture: &Picture) -> std::borrow::Cow<'_, Self> {
        use PictureAlphaEffect::Multiply;
        let stages = || {
            self.changes
                .iter()
                .map(|(stage, _)| stage)
                .chain([&self.final_stage])
        };
        let grayscale_changed = picture
            .grayscale
            .is_some_and(|value| value != stages().any(|stage| stage.grayscale));
        let alpha_changed = !stages()
            .flat_map(|stage| &stage.alpha)
            .filter_map(|effect| match *effect {
                Multiply(amount) => Some(amount),
                _ => None,
            })
            .eq(picture.alpha_multipliers.iter().copied());
        if !grayscale_changed && !alpha_changed {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut pipeline = self.clone();
        if grayscale_changed {
            for (stage, _) in &mut pipeline.changes {
                stage.grayscale = false;
            }
            pipeline.final_stage.grayscale = picture.grayscale == Some(true);
        }
        if alpha_changed {
            let mut replacement = Some(picture.alpha_multipliers.iter().copied().map(Multiply));
            for stage in pipeline
                .changes
                .iter_mut()
                .map(|(stage, _)| stage)
                .chain([&mut pipeline.final_stage])
            {
                if let Some(index) = stage
                    .alpha
                    .iter()
                    .position(|effect| matches!(effect, Multiply(_)))
                {
                    stage.alpha.retain(|effect| !matches!(effect, Multiply(_)));
                    stage
                        .alpha
                        .splice(index..index, replacement.take().into_iter().flatten());
                }
            }
            if let Some(replacement) = replacement {
                pipeline.final_stage.alpha.extend(replacement);
            }
        }
        std::borrow::Cow::Owned(pipeline)
    }

    pub(crate) fn apply(&self, image: &mut Arc<RasterImage>) {
        for (stage, effect) in &self.changes {
            stage.apply(image);
            let pixels = Arc::make_mut(image).pixels.chunks_exact_mut(4);
            match effect {
                PictureColorEffect::Replace(change) => {
                    let channels = if change.use_alpha { 4 } else { 3 };
                    for pixel in pixels {
                        if pixel[..channels] == change.from[..channels] {
                            pixel[..channels].copy_from_slice(&change.to[..channels]);
                        }
                    }
                }
                PictureColorEffect::Solid { rgb } => {
                    for pixel in pixels {
                        pixel[..3].copy_from_slice(rgb);
                    }
                }
                PictureColorEffect::Luminance {
                    brightness,
                    contrast,
                } => {
                    let brightness = f64::from(*brightness).clamp(-100_000., 100_000.) / 100_000.;
                    let contrast = f64::from(*contrast).clamp(-100_000., 100_000.) / 100_000.;
                    let lookup: [u8; 256] = std::array::from_fn(|index| {
                        let value = index as f64 / 255.;
                        let adjusted = if contrast == 1. {
                            if value >= 0.5 { 1. } else { 0. }
                        } else {
                            let scale = if contrast >= 0. {
                                1. / (1. - contrast)
                            } else {
                                1. + contrast
                            };
                            ((value - 0.5) * scale + 0.5).clamp(0., 1.)
                        };
                        let value = if brightness >= 0. {
                            adjusted + (1. - adjusted) * brightness
                        } else {
                            adjusted * (1. + brightness)
                        };
                        (value * 255.).round() as u8
                    });
                    for pixel in pixels {
                        for channel in &mut pixel[..3] {
                            *channel = lookup[usize::from(*channel)];
                        }
                    }
                }
                PictureColorEffect::Duotone { dark, light } => {
                    const MAX_LUMINANCE: u32 = 255 * 10_000;
                    for pixel in pixels {
                        let weight = picture_luminance(pixel);
                        let mapped = |i: usize| {
                            u32::from(dark[i]) * (MAX_LUMINANCE - weight)
                                + u32::from(light[i]) * weight
                        };
                        for (i, channel) in pixel[..3].iter_mut().enumerate() {
                            *channel = ((mapped(i) + MAX_LUMINANCE / 2) / MAX_LUMINANCE) as u8;
                        }
                        let alpha_scale = u64::from(MAX_LUMINANCE) * 255;
                        pixel[3] = ((u64::from(pixel[3]) * u64::from(mapped(3)) + alpha_scale / 2)
                            / alpha_scale) as u8;
                    }
                }
            }
        }
        self.final_stage.apply(image);
    }
}

impl PictureEffectStage {
    fn apply(&self, image: &mut Arc<RasterImage>) {
        apply_color_effects(image, self.grayscale, &[], &self.bilevel);
        apply_alpha_effects(image, &self.alpha);
    }
}

pub(crate) fn picture_alpha_effects(
    picture: &Picture,
) -> std::borrow::Cow<'_, [PictureAlphaEffect]> {
    use PictureAlphaEffect::Multiply;
    let source = &picture.alpha_effects;
    let old_multipliers = source.iter().filter_map(|effect| match *effect {
        Multiply(amount) => Some(amount),
        _ => None,
    });
    if old_multipliers.eq(picture.alpha_multipliers.iter().copied()) {
        return std::borrow::Cow::Borrowed(source);
    }
    // Match the OOXML save path: replace all old multipliers at the first slot.
    let mut effects = source.clone();
    let position = effects
        .iter()
        .position(|effect| matches!(effect, Multiply(_)))
        .unwrap_or(effects.len());
    effects.retain(|effect| !matches!(effect, Multiply(_)));
    effects.splice(
        position..position,
        picture.alpha_multipliers.iter().copied().map(Multiply),
    );
    std::borrow::Cow::Owned(effects)
}

pub(crate) fn apply_alpha_effects(raster: &mut Arc<RasterImage>, effects: &[PictureAlphaEffect]) {
    if !effects.is_empty() {
        apply_alpha_map(raster, |value| alpha_after_effects(value, effects));
    }
}

pub(crate) fn fully_transparent_picture(picture: &Picture) -> bool {
    if let Some(pipeline) = &picture.color_pipeline {
        return pipeline_is_transparent(&pipeline.with_picture_edits(picture));
    }
    effects_are_transparent(&picture_alpha_effects(picture))
}

pub(crate) fn fully_transparent_picture_fill(fill: &ShapePictureFill) -> bool {
    if let Some(pipeline) = &fill.color_pipeline {
        return pipeline_is_transparent(pipeline);
    }
    if fill.alpha_effects.is_empty() {
        return fill.alpha_multipliers.contains(&0);
    }
    effects_are_transparent(&fill.alpha_effects)
}

fn pipeline_is_transparent(pipeline: &PictureColorPipeline) -> bool {
    let mut limits = [0., 255.];
    for (stage, effect) in &pipeline.changes {
        limits = limits.map(|alpha| alpha_after_effects(alpha, &stage.alpha).round());
        if let PictureColorEffect::Duotone { dark, light } = effect {
            let lo = limits[0].min(limits[1]);
            let hi = limits[0].max(limits[1]);
            limits = [
                (lo * f64::from(dark[3].min(light[3])) / 255.).round(),
                (hi * f64::from(dark[3].max(light[3])) / 255.).round(),
            ];
        } else if let PictureColorEffect::Replace(change) = effect
            && change.use_alpha
        {
            // A matching pixel may acquire a different alpha. RGB matching
            // is unknown until decode, so retain both possibilities.
            let [lo, hi] = [limits[0].min(limits[1]), limits[0].max(limits[1])];
            if (lo..=hi).contains(&f64::from(change.from[3])) {
                let replacement = f64::from(change.to[3]);
                limits = [lo.min(replacement), hi.max(replacement)];
            }
        }
    }
    limits
        .into_iter()
        .all(|alpha| alpha_after_effects(alpha, &pipeline.final_stage.alpha).round() == 0.)
}

fn effects_are_transparent(effects: &[PictureAlphaEffect]) -> bool {
    // Every operation is monotonic, so the endpoints bound every input alpha.
    [0., 255.]
        .into_iter()
        .all(|alpha| alpha_after_effects(alpha, effects).round() == 0.)
}

fn alpha_after_effects(value: f64, effects: &[PictureAlphaEffect]) -> f64 {
    effects.iter().fold(value, |alpha, effect| match *effect {
        PictureAlphaEffect::Multiply(amount) => (alpha * f64::from(amount) / 100_000.).min(255.),
        PictureAlphaEffect::Threshold(threshold) => {
            if alpha * 100_000. >= f64::from(threshold) * 255. {
                255.
            } else {
                0.
            }
        }
        PictureAlphaEffect::Invert => 255. - alpha,
        PictureAlphaEffect::Ceiling => {
            if alpha > 0. {
                255.
            } else {
                0.
            }
        }
        PictureAlphaEffect::Floor => {
            if alpha < 255. {
                0.
            } else {
                255.
            }
        }
        PictureAlphaEffect::Replace(amount) => f64::from(amount) * 255. / 100_000.,
    })
}

pub(crate) fn apply_color_effects(
    raster: &mut Arc<RasterImage>,
    grayscale: bool,
    alpha_multipliers: &[u32],
    bilevel_thresholds: &[u32],
) {
    for &threshold in bilevel_thresholds {
        apply_bilevel(raster, threshold);
    }
    if grayscale {
        use image::Pixel;
        for pixel in Arc::make_mut(raster).pixels.chunks_exact_mut(4) {
            let gray = image::Rgb([pixel[0], pixel[1], pixel[2]]).to_luma().0[0];
            pixel[..3].fill(gray);
        }
    }
    if !alpha_multipliers.is_empty() {
        apply_alpha_map(raster, |value| {
            alpha_multipliers.iter().fold(value, |alpha, &amount| {
                (alpha * f64::from(amount) / 100_000.).min(255.)
            })
        });
    }
}

pub(crate) fn apply_alpha_map(raster: &mut Arc<RasterImage>, transform: impl Fn(f64) -> f64) {
    let alpha = std::array::from_fn::<_, 256, _>(|value| transform(value as f64).round() as u8);
    for pixel in Arc::make_mut(raster).pixels.chunks_exact_mut(4) {
        pixel[3] = alpha[usize::from(pixel[3])];
    }
}

fn apply_bilevel(raster: &mut Arc<RasterImage>, threshold: u32) {
    for pixel in Arc::make_mut(raster).pixels.chunks_exact_mut(4) {
        // Rec. 709 luminance, compared before rounding to an 8-bit gray value.
        let luminance = picture_luminance(pixel);
        let white = u64::from(luminance) * 10 >= u64::from(threshold) * 255;
        pixel[..3].fill(if white { 255 } else { 0 });
    }
}

fn picture_luminance(pixel: &[u8]) -> u32 {
    2126 * u32::from(pixel[0]) + 7152 * u32::from(pixel[1]) + 722 * u32::from(pixel[2])
}

pub(crate) fn decode_embedded(data: &[u8]) -> Result<Arc<RasterImage>> {
    decode_with_options(data, [0.; 4], false, false)
}

pub(crate) fn decode_with_options(
    data: &[u8],
    crop: [f32; 4],
    flip_horizontal: bool,
    flip_vertical: bool,
) -> Result<Arc<RasterImage>> {
    decode_with_effects(data, crop, [flip_horizontal, flip_vertical], |_| {})
}

pub(crate) fn crop_edges([width, height]: [u32; 2], crop: [f32; 4]) -> Result<[f64; 4]> {
    let [l, t, r, b] = crop;
    if !crop.iter().all(|v| v.is_finite()) || l + r >= 1. || t + b >= 1. {
        return Err("画像のトリミング範囲が不正です".into());
    }
    let left = f64::from((width as f32 * l).round());
    let top = f64::from((height as f32 * t).round());
    let right = f64::from((width as f32 * (1. - r)).round());
    let bottom = f64::from((height as f32 * (1. - b)).round());
    let (w, h) = (right - left, bottom - top);
    if !(w > 0. && h > 0.) {
        return Err("画像のトリミング後の領域が空です".into());
    }
    if w > 16_384. || h > 16_384. || w * h > 32_000_000. {
        return Err("画像のトリミング後のサイズが上限を超えています".into());
    }
    Ok([left, top, right, bottom])
}

pub(crate) fn decode_with_effects(
    data: &[u8],
    crop: [f32; 4],
    [flip_horizontal, flip_vertical]: [bool; 2],
    effects: impl FnOnce(&mut Arc<RasterImage>),
) -> Result<Arc<RasterImage>> {
    use image::ImageDecoder;
    let decoder = embedded_decoder(data)?;
    let (width, height) = decoder.dimensions();
    let [left, top, right, bottom] = crop_edges([width, height], crop)?;
    let image = image::DynamicImage::from_decoder(decoder)
        .map_err(|e| e.to_string())?
        .into_rgba8();
    let [width, height] = [f64::from(image.width()), f64::from(image.height())];
    let (w, h) = (right - left, bottom - top);
    let (x, y) = (left.max(0.), top.max(0.));
    let (inside_w, inside_h) = (right.min(width) - x, bottom.min(height) - y);
    if inside_w <= 0. || inside_h <= 0. {
        return Ok(Arc::new(RasterImage {
            width: w as u32,
            height: h as u32,
            pixels: vec![0; w as usize * h as usize * 4],
        }));
    }
    let inside = if x == 0. && y == 0. && inside_w == width && inside_h == height {
        image
    } else {
        image::imageops::crop_imm(&image, x as u32, y as u32, inside_w as u32, inside_h as u32)
            .to_image()
    };
    let mut raster = Arc::new(RasterImage {
        width: inside.width(),
        height: inside.height(),
        pixels: inside.into_raw(),
    });
    effects(&mut raster);
    if inside_w == w && inside_h == h && !flip_horizontal && !flip_vertical {
        return Ok(raster);
    }
    let RasterImage {
        width,
        height,
        pixels,
    } = Arc::unwrap_or_clone(raster);
    let mut cropped = image::RgbaImage::from_raw(width, height, pixels)
        .ok_or("画像効果の画素データが不正です")?;
    if inside_w != w || inside_h != h {
        let mut padded = image::RgbaImage::new(w as u32, h as u32);
        image::imageops::replace(&mut padded, &cropped, (x - left) as i64, (y - top) as i64);
        cropped = padded;
    };
    if flip_horizontal {
        image::imageops::flip_horizontal_in_place(&mut cropped);
    }
    if flip_vertical {
        image::imageops::flip_vertical_in_place(&mut cropped);
    }
    Ok(Arc::new(RasterImage {
        width: cropped.width(),
        height: cropped.height(),
        pixels: cropped.into_raw(),
    }))
}
