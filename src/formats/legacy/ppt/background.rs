use super::*;

const DRAWING_CONTAINER: u16 = 0xf002;
const SHAPE_CONTAINER: u16 = 0xf004;
const SHAPE_ATOM: u16 = 0xf00a;
const PRIMARY_PROPERTIES: u16 = 0xf00b;

fn drawing_background(mut bytes: &[u8]) -> Result<Option<Record<'_>>> {
    while !bytes.is_empty() {
        let drawing = Record::take(&mut bytes)?;
        if drawing.kind != DRAWING_CONTAINER {
            continue;
        }
        let mut children = drawing.data;
        while !children.is_empty() {
            let shape = Record::take(&mut children)?;
            if shape.kind == SHAPE_CONTAINER
                && let Some(properties) = background_properties(shape.data)?
            {
                return Ok(Some(properties));
            }
        }
    }
    Ok(None)
}

fn background_properties(mut bytes: &[u8]) -> Result<Option<Record<'_>>> {
    let mut background = false;
    let mut properties = None;
    while !bytes.is_empty() {
        let record = Record::take(&mut bytes)?;
        match record.kind {
            SHAPE_ATOM => background = u32at(record.data, 4)? & (1 << 10) != 0,
            PRIMARY_PROPERTIES => properties = Some(record),
            _ => {}
        }
    }
    Ok(properties.filter(|_| background))
}

fn solid_color(properties: Record<'_>) -> Option<&[u8; 4]> {
    let mut color = None;
    for property in properties
        .data
        .get(..usize::from(properties.options >> 4) * 6)?
        .chunks_exact(6)
    {
        let id = u16at(property, 0).ok()?;
        let value = u32at(property, 2).ok()?;
        match id {
            0x180 if value != 0 => return None, // Non-solid fill.
            0x181 => {
                if color.replace(property[2..].try_into().ok()?).is_some() {
                    return None;
                }
            }
            0x182 if value != 0x10000 => return None, // Translucent fill.
            0x1bf if value & 0x0010_0010 == 0x0010_0000 => return None, // Explicitly unfilled.
            _ => {}
        }
    }
    color
}

pub(super) fn edit(records: &[u8], color: Option<[u8; 3]>) -> Result<Vec<u8>> {
    let mut children = records;
    let mut flags = None;
    let mut fill_offset = None;
    while !children.is_empty() {
        let offset = records.len() - children.len();
        let record = Record::take(&mut children)?;
        if record.kind == SLIDE_ATOM {
            flags = Some((offset + 8 + 20, u16at(record.data, 20)?));
        } else if color.is_some()
            && record.kind == DRAWING
            && let Some(fill) = drawing_background(record.data)?.and_then(solid_color)
        {
            // The returned property value is a subslice of the original slide.
            fill_offset = Some(fill.as_ptr() as usize - records.as_ptr() as usize);
        }
    }
    let (offset, flags) = flags.ok_or("ppt にスライド設定レコードがありません")?;
    let mut output = records.to_vec();
    let flags = if let Some([r, g, b]) = color {
        let fill = fill_offset
            .ok_or("旧 ppt に変更できる単色背景がありません。PPTX で保存してください")?;
        output[fill..fill + 4].copy_from_slice(&[r, g, b, 0]);
        flags & !4
    } else {
        flags | 4
    };
    output[offset..offset + 2].copy_from_slice(&flags.to_le_bytes());
    Ok(output)
}

#[derive(Default)]
pub(super) struct Background {
    master: u32,
    flags: u16,
    fill: Option<[u8; 4]>,
    gradient: Option<Gradient>,
    scheme: Option<[[u8; 3]; 8]>,
}

impl Background {
    pub(super) fn add(&mut self, record: Record<'_>) -> Result<()> {
        match record.kind {
            DRAWING => {
                let properties = drawing_background(record.data)?;
                self.fill = properties.and_then(solid_color).copied();
                self.gradient = properties.and_then(read_gradient);
            }
            SLIDE_ATOM => {
                self.master = u32at(record.data, 12)?;
                self.flags = u16at(record.data, 20)?;
            }
            0x07f0 if record.options == 0x10 && record.data.len() == 32 => {
                self.scheme = Some(std::array::from_fn(|index| {
                    let at = index * 4;
                    [record.data[at], record.data[at + 1], record.data[at + 2]]
                }));
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn inherited(&self) -> bool {
        self.flags & 4 != 0
    }

    pub(super) fn color(&self, masters: &HashMap<u32, Self>) -> Option<[u8; 3]> {
        let fill = self.source(masters, 4)?.fill?;
        self.resolve_fill(fill, masters)
    }

    pub(super) fn inherited_color(&self, masters: &HashMap<u32, Self>) -> Option<[u8; 3]> {
        let fill = masters.get(&self.master)?.source(masters, 4)?.fill?;
        self.resolve_fill(fill, masters)
    }

    pub(super) fn gradient(&self, masters: &HashMap<u32, Self>) -> Option<SlideBackgroundGradient> {
        let gradient = self.source(masters, 4)?.gradient.as_ref()?;
        gradient.resolve(|color| self.resolve_fill(color, masters))
    }

    pub(super) fn resolve_fill(
        &self,
        fill: [u8; 4],
        masters: &HashMap<u32, Self>,
    ) -> Option<[u8; 3]> {
        match fill {
            [r, g, b, 0] => Some([r, g, b]),
            [index, 0, 0, 8] => self
                .source(masters, 2)?
                .scheme?
                .get(index as usize)
                .copied(),
            _ => None,
        }
    }

    pub(super) fn resolve_text_color(
        &self,
        color: [u8; 4],
        masters: &HashMap<u32, Self>,
    ) -> Option<[u8; 3]> {
        match color {
            [r, g, b, 0xfe] => Some([r, g, b]),
            [_, _, _, index @ 0..=7] => self.resolve_fill([index, 0, 0, 8], masters),
            _ => None,
        }
    }

    fn source<'a>(&'a self, masters: &'a HashMap<u32, Self>, flag: u16) -> Option<&'a Self> {
        let mut current = self;
        for _ in 0..64 {
            if current.flags & flag == 0 {
                return Some(current);
            }
            current = masters.get(&current.master)?;
        }
        None
    }
}

struct Gradient {
    angle: f32,
    scaled: bool,
    center: Option<[f32; 2]>,
    focus: i32,
    stops: Vec<(u32, [u8; 4])>,
    opacity: [u8; 2],
}

pub(super) fn shape_gradient(
    properties: Record<'_>,
    resolve_color: &impl Fn([u8; 4]) -> Option<[u8; 3]>,
) -> Option<SlideBackgroundGradient> {
    read_gradient(properties)?.resolve(resolve_color)
}

impl Gradient {
    fn resolve(
        &self,
        resolve_color: impl Fn([u8; 4]) -> Option<[u8; 3]>,
    ) -> Option<SlideBackgroundGradient> {
        let stops = self
            .stops
            .iter()
            .map(|&(position, color)| {
                let [r, g, b] = resolve_color(color)?;
                let [start, end] = self.opacity.map(u32::from);
                let alpha = (start * (100_000 - position) + end * position + 50_000) / 100_000;
                Some((position, [r, g, b, alpha as u8]))
            })
            .collect::<Option<_>>()?;
        Some(SlideBackgroundGradient {
            angle: self.angle,
            scaled: self.scaled,
            center: self.center,
            stops: focus_stops(stops, self.focus)?,
        })
    }
}

fn read_gradient(properties: Record<'_>) -> Option<Gradient> {
    let mut kind = 0;
    let mut angle = 0;
    let mut focus = 0;
    let mut focus_rect = [0; 4];
    let mut colors = [[255, 255, 255, 0]; 2];
    let mut opacity = [255; 2];
    let mut preset = 0;
    let mut stops = None;
    let (table, mut complex) = properties
        .data
        .split_at_checked(usize::from(properties.options >> 4) * 6)?;
    for property in table.chunks_exact(6) {
        let opid = u16at(property, 0).ok()?;
        let id = opid & 0x3fff;
        let value = u32at(property, 2).ok()?;
        if opid & 0x8000 != 0 {
            let (data, rest) = complex.split_at_checked(value as usize)?;
            complex = rest;
            if id == 0x197 {
                stops = Some(gradient_stops(data)?);
            }
            continue;
        }
        match id {
            0x180 => kind = value,
            0x181 => colors[0] = value.to_le_bytes(),
            0x183 => colors[1] = value.to_le_bytes(),
            0x182 | 0x184 if value <= 65536 => {
                opacity[usize::from(id == 0x184)] = ((value * 255 + 32768) / 65536) as u8;
            }
            0x18b => angle = value as i32,
            0x18c => focus = value as i32,
            0x18d..=0x190 => focus_rect[usize::from(id - 0x18d)] = value as i32,
            0x196 => preset = value,
            0x1bf if value & 0x0010_0010 == 0x0010_0000 => return None,
            _ => {}
        }
    }
    if !matches!(kind, 4 | 5 | 7)
        || preset != 0 && stops.is_none()
        || !(-100..=100).contains(&focus)
    {
        return None;
    }
    let center = if kind == 5 {
        let [left, top, right, bottom] = focus_rect;
        if left != right || top != bottom || ![left, top].iter().all(|n| (0..=65536).contains(n)) {
            return None;
        }
        // fillFocus is the linear fold, while this fill uses the center rectangle.
        focus = 0;
        Some([left as f32 / 65536., top as f32 / 65536.])
    } else {
        None
    };
    Some(Gradient {
        angle: (270. - angle as f32 / 65536.).rem_euclid(360.),
        scaled: kind == 7,
        center,
        focus,
        stops: stops.unwrap_or_else(|| vec![(0, colors[0]), (100_000, colors[1])]),
        opacity,
    })
}

fn focus_stops(stops: Vec<(u32, [u8; 4])>, focus: i32) -> Option<Vec<(u32, [u8; 4])>> {
    const END: u32 = 100_000;
    if focus == 0 {
        return Some(stops);
    }
    // Positive focus places the last color at the turn, negative focus
    // places the first color there. Keep alpha with the corresponding stop.
    let distance = focus.unsigned_abs() * 1_000;
    let turn = if focus > 0 { END - distance } else { distance };
    let mut result = Vec::new();
    for (start, length, reversed) in [(0, turn, focus < 0), (turn, END - turn, focus > 0)] {
        if length == 0 {
            continue;
        }
        let map = |position: u32| {
            start + ((u64::from(position) * u64::from(length) + 50_000) / u64::from(END)) as u32
        };
        if reversed {
            result.extend(
                stops
                    .iter()
                    .rev()
                    .map(|&(position, color)| (map(END - position), color)),
            );
        } else {
            result.extend(
                stops
                    .iter()
                    .map(|&(position, color)| (map(position), color)),
            );
        }
    }
    result.dedup();
    (result.len() <= 256).then_some(result)
}

fn gradient_stops(bytes: &[u8]) -> Option<Vec<(u32, [u8; 4])>> {
    let count = usize::from(u16at(bytes, 0).ok()?);
    let allocated = usize::from(u16at(bytes, 2).ok()?);
    if !(2..=256).contains(&count)
        || allocated < count
        || u16at(bytes, 4).ok()? != 8
        || bytes.len() != 6 + count * 8
    {
        return None;
    }
    let mut stops = Vec::with_capacity(count);
    for entry in bytes[6..].chunks_exact(8) {
        let fixed = u32at(entry, 4).ok()?;
        if fixed > 65_536 {
            return None;
        }
        let position = ((u64::from(fixed) * 100_000 + 32_768) / 65_536) as u32;
        stops.push((position, entry[..4].try_into().ok()?));
    }
    stops.sort_by_key(|stop| stop.0);
    if stops[0].0 != 0 {
        stops.insert(0, (0, stops[0].1));
    }
    let &(position, color) = stops.last()?;
    if position != 100_000 {
        stops.push((100_000, color));
    }
    (stops.len() <= 256).then_some(stops)
}
