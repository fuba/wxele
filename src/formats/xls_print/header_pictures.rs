//! Embedded OfficeArt images used by BIFF8 HFPicture records.
pub(in crate::formats) mod write;
pub(super) mod sheet;
use crate::header_footer::InlineImage;
use crate::model::HeaderImageEdit;

const DRAWING_GROUP: u16 = 0xf000;
const BLIP_STORE: u16 = 0xf001;
const DRAWING: u16 = 0xf002;
const SHAPE_GROUP: u16 = 0xf003;
const SHAPE: u16 = 0xf004;
const BLIP_ENTRY: u16 = 0xf007;
const PROPERTIES: u16 = 0xf00b;
const HEADER_ANCHOR: u16 = 0xf010;

struct Record<'a> {
    kind: u16,
    instance: u16,
    data: &'a [u8],
}

fn next<'a>(input: &mut &'a [u8]) -> Option<Record<'a>> {
    let (header, rest) = input.split_at_checked(8)?;
    let flags = u16::from_le_bytes(header[..2].try_into().ok()?);
    let kind = u16::from_le_bytes(header[2..4].try_into().ok()?);
    let length = u32::from_le_bytes(header[4..].try_into().ok()?) as usize;
    let (data, rest) = rest.split_at_checked(length)?;
    *input = rest;
    Some(Record {
        kind,
        instance: flags >> 4,
        data,
    })
}

fn records(mut input: &[u8]) -> impl Iterator<Item = Record<'_>> {
    std::iter::from_fn(move || next(&mut input))
}

fn fragments(input: &[Vec<u8>], kind: u8) -> Option<Vec<Vec<u8>>> {
    let mut streams = Vec::<Vec<u8>>::new();
    let mut continued = false;
    for record in input {
        let (header, data) = record.split_at_checked(14)?;
        if header[..2] != super::HF_PICTURE.to_le_bytes() || header[12] & 3 != kind {
            return None;
        }
        if header[12] & 4 == 0 {
            streams.push(data.to_vec());
            continued = true;
        } else if continued {
            streams.last_mut().unwrap().extend_from_slice(data);
        } else {
            return None;
        }
    }
    Some(streams)
}

fn image_bytes(mut entry: Record<'_>) -> Option<&[u8]> {
    if entry.kind == BLIP_ENTRY {
        let name_size = usize::from(*entry.data.get(33)?);
        entry = next(&mut entry.data.get(36 + name_size..)?)?;
    }
    let offset = match (entry.kind, entry.instance) {
        (0xf01e, 0x6e0) | (0xf01d | 0xf02a, 0x46a | 0x6e2) => 17,
        (0xf01e, 0x6e1) | (0xf01d | 0xf02a, 0x46b | 0x6e3) => 33,
        _ => return None,
    };
    entry.data.get(offset..)
}

fn property_values(record: Record<'_>, strict: bool, worksheet: bool) -> Option<(String, usize, f32, [i32; 4])> {
    let (table, mut complex) = record
        .data
        .split_at_checked(6 * usize::from(record.instance))?;
    let mut name = None;
    let mut blip = None;
    let mut rotation = 0.;
    let mut crop = [0; 4];
    for property in table.chunks_exact(6) {
        let flags = u16::from_le_bytes(property[..2].try_into().ok()?);
        let value = u32::from_le_bytes(property[2..].try_into().ok()?);
        let id = flags & 0x3fff;
        // Some options change the picture without changing the embedded bytes.
        if strict && !matches!(id, 4 | 256..=260 | 896) {
            return None;
        }
        if flags & 0x8000 != 0 {
            let (data, rest) = complex.split_at_checked(value as usize)?;
            complex = rest;
            if (id == 896 || worksheet && id == 261 && name.is_none()) && data.len() % 2 == 0 {
                let units: Vec<u16> = data
                    .chunks_exact(2)
                    .map(|unit| u16::from_le_bytes([unit[0], unit[1]]))
                    .take_while(|&unit| unit != 0)
                    .collect();
                name = String::from_utf16(&units).ok();
            } else if strict {
                return None;
            }
        } else if id == 260 && flags & 0x4000 != 0 {
            blip = value.checked_sub(1).map(|index| index as usize);
        } else if id == 4 {
            rotation = (value as i32 as f32 / 65_536.).rem_euclid(360.);
        } else if (256..=259).contains(&id) {
            let side = [1, 3, 0, 2][usize::from(id - 256)];
            crop[side] = value as i32;
        }
    }
    Some((name.unwrap_or_default(), blip?, rotation, crop))
}

struct Picture<'a> {
    slot: String,
    index: usize,
    bytes: &'a [u8],
    width: f32,
    height: f32,
    rotation: f32,
    crop: [i32; 4],
    flip: [bool; 2],
}

impl Picture<'_> {
    fn decode(&self) -> crate::Result<std::sync::Arc<crate::pictures::RasterImage>> {
        crate::formats::xlsx_header_images::render_header_bitmap(self.bytes, self.crop, self.flip)
    }
}

fn collect_shapes<'a>(
    mut data: &[u8],
    depth: u8,
    images: &[Option<&'a [u8]>],
    output: &mut Vec<Picture<'a>>,
    strict: bool,
) -> Option<()> {
    if depth >= 64 {
        return None;
    }
    while !data.is_empty() {
        let record = next(&mut data)?;
        match record.kind {
            DRAWING | SHAPE_GROUP => {
                collect_shapes(record.data, depth + 1, images, output, strict)?
            }
            SHAPE => {
                if records(record.data).any(|child| child.kind == 0xf009) {
                    continue;
                }
                if let Some(picture) = parse_picture(record.data, images, strict) {
                    output.push(picture);
                } else if strict {
                    return None;
                }
            }
            0xf008 | 0xf118 => {} // Drawing metadata and color scheme
            _ if strict => return None,
            _ => {}
        }
    }
    Some(())
}

fn parse_picture<'a>(
    mut data: &[u8],
    images: &[Option<&'a [u8]>],
    strict: bool,
) -> Option<Picture<'a>> {
    let mut values = None;
    let mut size = None;
    let mut flip = [false; 2];
    while !data.is_empty() {
        let child = next(&mut data)?;
        match child.kind {
            PROPERTIES if values.is_none() => values = property_values(child, strict, false),
            HEADER_ANCHOR if size.is_none() && child.data.len() == 8 => {
                let width = i32::from_le_bytes(child.data[..4].try_into().ok()?);
                let height = i32::from_le_bytes(child.data[4..].try_into().ok()?);
                if width <= 0 || height <= 0 {
                    return None;
                }
                size = Some((width as f32 * 0.75, height as f32 * 0.75));
            }
            0xf00a => {
                let flags = u32::from_le_bytes(child.data.get(4..8)?.try_into().ok()?);
                if flags & 0x08 != 0 || strict && flags & 0x30 != 0 {
                    return None;
                }
                flip = [flags & 0x40 != 0, flags & 0x80 != 0];
            }
            0xf011 => {} // Client data
            _ if strict => return None,
            _ => {}
        }
    }
    let (slot, index, rotation, crop) = values?;
    if !matches!(slot.as_str(), "LH" | "CH" | "RH" | "LF" | "CF" | "RF") {
        return None;
    }
    let (width, height) = size?;
    Some(Picture {
        slot,
        index,
        bytes: images.get(index).copied().flatten()?,
        width,
        height,
        rotation,
        crop,
        flip,
    })
}

pub(crate) fn read(groups: &[Vec<u8>], pictures: &[Vec<u8>]) -> Vec<(String, InlineImage)> {
    let mut decoded = std::collections::HashMap::new();
    process(groups, pictures, false, |result, picture| {
        let key = (picture.index, picture.crop, picture.flip);
        if let Some(image) = decoded
            .entry(key)
            .or_insert_with(|| picture.decode().ok())
            .clone()
        {
            result.push((
                picture.slot,
                InlineImage {
                    width: picture.width,
                    height: picture.height,
                    rotation: picture.rotation,
                    effect_padding: [0.; 4],
                    image,
                },
            ));
        }
        Some(())
    })
    .unwrap_or_default()
}

pub(in crate::formats) fn convert(
    groups: &[Vec<u8>],
    pictures: &[Vec<u8>],
) -> Option<Vec<(String, HeaderImageEdit)>> {
    let mut assets = std::collections::HashMap::new();
    let mut validated = std::collections::HashSet::new();
    process(groups, pictures, true, |result, picture| {
        if result.iter().any(|(slot, _)| slot == &picture.slot) {
            return None;
        }
        if validated.insert((picture.index, picture.crop, picture.flip)) {
            picture.decode().ok()?;
        }
        let data = assets
            .entry(picture.index)
            .or_insert_with(|| std::sync::Arc::new(picture.bytes.to_vec()))
            .clone();
        result.push((
            picture.slot,
            HeaderImageEdit {
                data,
                width: picture.width,
                height: picture.height,
                rotation: picture.rotation,
                crop: picture.crop,
                flip: picture.flip,
            },
        ));
        Some(())
    })
    .filter(|result| !result.is_empty())
}

fn process<T>(
    groups: &[Vec<u8>],
    pictures: &[Vec<u8>],
    strict: bool,
    mut handle: impl FnMut(&mut Vec<T>, Picture<'_>) -> Option<()>,
) -> Option<Vec<T>> {
    if pictures.is_empty() {
        return Some(Vec::new());
    }
    let groups = fragments(groups, 2)?;
    let images: Vec<_> = groups
        .iter()
        .flat_map(|stream| records(stream))
        .filter(|record| record.kind == DRAWING_GROUP)
        .flat_map(|record| records(record.data))
        .filter(|record| record.kind == BLIP_STORE)
        .flat_map(|record| records(record.data).map(image_bytes))
        .collect();
    let mut result = Vec::new();
    for drawing in fragments(pictures, 1)? {
        let mut found = Vec::new();
        let complete = collect_shapes(&drawing, 0, &images, &mut found, strict);
        if strict {
            complete?;
            if found.is_empty() {
                return None;
            }
        }
        for picture in found {
            handle(&mut result, picture)?;
        }
    }
    Some(result)
}
