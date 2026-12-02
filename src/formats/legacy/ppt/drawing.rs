use super::*;
use crate::model::legacy_rotated_anchor as rotated_anchor;
mod freeform;
mod guides;

pub(super) fn read(
    mut slide: &[u8],
    resolve_color: impl Fn([u8; 4]) -> Option<[u8; 3]>,
) -> Result<Vec<LegacySlideShape>> {
    let mut output = Vec::new();
    while !slide.is_empty() {
        let record = Record::take(&mut slide)?;
        if record.kind == DRAWING {
            read_drawing(record.data, &resolve_color, &mut output)?;
        }
    }
    Ok(output)
}

fn read_drawing(
    mut bytes: &[u8],
    resolve_color: &impl Fn([u8; 4]) -> Option<[u8; 3]>,
    output: &mut Vec<LegacySlideShape>,
) -> Result<()> {
    while !bytes.is_empty() {
        let drawing = Record::take(&mut bytes)?;
        if drawing.kind != 0xf002 {
            continue;
        }
        let start = output.len();
        let mut connections = std::collections::HashMap::new();
        let mut children = drawing.data;
        while !children.is_empty() {
            let child = Record::take(&mut children)?;
            match child.kind {
                0xf003 => read_group(
                    child.data,
                    GroupTransform::IDENTITY,
                    0,
                    resolve_color,
                    output,
                )?,
                0xf005 => read_connections(child.data, &mut connections)?,
                _ => {}
            }
        }
        for shape in &mut output[start..] {
            if shape.is_connector()
                && let Some(ends) = connections.remove(&shape.legacy_id)
            {
                shape.connections = ends;
            }
        }
    }
    Ok(())
}

fn read_connections(
    mut bytes: &[u8],
    output: &mut std::collections::HashMap<u32, [Option<LegacyShapeConnection>; 2]>,
) -> Result<()> {
    while !bytes.is_empty() {
        let record = Record::take(&mut bytes)?;
        if record.kind != 0xf012 || record.data.len() != 24 {
            continue;
        }
        let connector = u32at(record.data, 12)?;
        if connector == 0 {
            continue;
        }
        let mut ends = [None, None];
        for (index, end) in ends.iter_mut().enumerate() {
            let shape_id = u32at(record.data, 4 + index * 4)?;
            let site = u32at(record.data, 16 + index * 4)?;
            if shape_id != 0 && shape_id != connector && site != u32::MAX {
                *end = Some(LegacyShapeConnection { shape_id, site });
            }
        }
        output.entry(connector).or_insert(ends);
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct GroupTransform {
    axes: [[f64; 2]; 2],
    offset: [f64; 2],
    hidden: bool,
}

impl GroupTransform {
    pub(super) const IDENTITY: Self = Self {
        axes: [[1., 0.], [0., 1.]],
        offset: [0.; 2],
        hidden: false,
    };

    fn from_bounds(
        source: [f64; 4],
        destination: [f64; 4],
        flags: u32,
        rotation: f32,
        hidden: bool,
    ) -> Self {
        let [x, y, width, height] = destination;
        let center = [x + width / 2., y + height / 2.];
        let [_, _, width, height] = rotated_anchor(destination, rotation);
        let (sin, cos) = f64::from(rotation).to_radians().sin_cos();
        let mut scale = [width / source[2], height / source[3]];
        for (axis, flag) in [0x40, 0x80].into_iter().enumerate() {
            if flags & flag != 0 {
                scale[axis] = -scale[axis];
            }
        }
        let mut transform = Self {
            axes: [
                [cos * scale[0], sin * scale[0]],
                [-sin * scale[1], cos * scale[1]],
            ],
            offset: center,
            hidden,
        };
        let source_center = [source[0] + source[2] / 2., source[1] + source[3] / 2.];
        let displacement = transform.vector(source_center);
        transform.offset = [center[0] - displacement[0], center[1] - displacement[1]];
        transform
    }

    fn vector(self, [x, y]: [f64; 2]) -> [f64; 2] {
        [0, 1].map(|axis| self.axes[0][axis] * x + self.axes[1][axis] * y)
    }

    fn point(self, point: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.vector(point);
        [x + self.offset[0], y + self.offset[1]]
    }

    pub(super) fn compose(self, child: Self) -> Self {
        Self {
            axes: child.axes.map(|axis| self.vector(axis)),
            offset: self.point(child.offset),
            hidden: self.hidden || child.hidden,
        }
    }

    pub(super) fn text_anchor(
        self,
        anchor: [i32; 4],
        rotation: i32,
    ) -> Option<([i32; 4], i32, [f64; 2])> {
        if self.axes == Self::IDENTITY.axes && self.offset == Self::IDENTITY.offset {
            return Some((anchor, rotation, [1.; 2]));
        }
        let degrees = f64::from(rotation) / 65_536.;
        let [x, y, width, height] = rotated_anchor(anchor.map(f64::from), degrees as f32);
        let (sin, cos) = degrees.to_radians().sin_cos();
        let [ax, ay] = self.vector([cos, sin]);
        let [bx, by] = self.vector([-sin, cos]);
        let (sx, sy) = (ax.hypot(ay), bx.hypot(by));
        let determinant = ax * by - ay * bx;
        if !determinant.is_finite() || determinant == 0. {
            return None;
        }
        let [cx, cy] = self.point([x + width / 2., y + height / 2.]);
        let (width, height) = (width * sx, height * sy);
        // In a sheared group the transformed baseline still provides a
        // rotation for the flat text box. Keep reflected lettering readable.
        let angle = if determinant > 0. {
            (ay.atan2(ax).to_degrees() * 65_536.).round() as i32
        } else {
            rotation
        };
        let bounds = rotated_anchor(
            [cx - width / 2., cy - height / 2., width, height],
            (f64::from(angle) / 65_536.) as f32,
        )
        .map(f64::round);
        (valid_bounds(bounds)
            && bounds
                .iter()
                .all(|&value| (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&value)))
        .then(|| (bounds.map(|value| value as i32), angle, [sx, sy]))
    }

    fn shape(self, mut shape: LegacySlideShape) -> Option<LegacySlideShape> {
        shape.hidden |= self.hidden;
        if (Self {
            hidden: false,
            ..self
        }) == Self::IDENTITY
        {
            return Some(shape);
        }
        let [x, y, width, height] = rotated_anchor(shape.bounds, shape.rotation);
        let (sin, cos) = f64::from(shape.rotation).to_radians().sin_cos();
        let [sx, sy] = shape.flip.map(|flipped| if flipped { -1. } else { 1. });
        if shape.preset() == "line" {
            let center = [x + width / 2., y + height / 2.];
            let dx = width * sx / 2.;
            let dy = height * sy / 2.;
            let offset = [cos * dx - sin * dy, sin * dx + cos * dy];
            let start = self.point([center[0] - offset[0], center[1] - offset[1]]);
            let end = self.point([center[0] + offset[0], center[1] + offset[1]]);
            shape.bounds = [
                start[0].min(end[0]),
                start[1].min(end[1]),
                (end[0] - start[0]).abs(),
                (end[1] - start[1]).abs(),
            ];
            shape.flip = [start[0] > end[0], start[1] > end[1]];
            shape.rotation = 0.;
            return valid_line_bounds(shape.bounds).then_some(shape);
        }
        let [ux, uy] = self.vector([cos * sx, sin * sx]);
        let [vx, vy] = self.vector([-sin * sy, cos * sy]);
        let u_length = ux.hypot(uy);
        let v_length = vx.hypot(vy);
        let [center_x, center_y] = self.point([x + width / 2., y + height / 2.]);
        let sheared = (ux * vx + uy * vy).abs() > u_length * v_length * 1e-9;
        // Unequal scaling can stretch circular corners into elliptical arcs.
        let stretched_corners = shape.preset() == "roundRect"
            && shape.outline.is_none()
            && (u_length - v_length).abs() > u_length.max(v_length) * 1e-9;
        if sheared || stretched_corners {
            let u = [ux * width, uy * width];
            let v = [vx * height, vy * height];
            let extent = [0, 1].map(|axis| u[axis].abs() + v[axis].abs());
            shape.bounds = [
                center_x - extent[0] / 2.,
                center_y - extent[1] / 2.,
                extent[0],
                extent[1],
            ];
            if !valid_bounds(shape.bounds) {
                return None;
            }
            let transform = |[x, y]: [f32; 2]| {
                let (x, y) = (f64::from(x) - 0.5, f64::from(y) - 0.5);
                [0, 1].map(|axis| (0.5 + (x * u[axis] + y * v[axis]) / extent[axis]) as f32)
            };
            if let Some(gradient) = &mut shape.gradient {
                gradient.center = gradient.center.map(transform);
            }
            if shape.paths.is_empty() {
                let path = crate::shapes::geometry_for_size(
                    &shape.geometry(),
                    width as f32,
                    height as f32,
                )
                .ok()?;
                shape.outline = Some(crate::shapes::transform_path(&path, transform));
            } else {
                for path in &mut shape.paths {
                    path.commands = crate::shapes::transform_path(&path.commands, transform);
                }
            }
            for site in shape.connection_sites.iter_mut().flatten() {
                site.position = transform(site.position);
                let (sin, cos) = f64::from(site.angle).to_radians().sin_cos();
                site.angle = ((uy * cos + vy * sin)
                    .atan2(ux * cos + vx * sin)
                    .to_degrees() as f32)
                    .rem_euclid(360.);
            }
            shape.rotation = 0.;
            shape.flip = [false; 2];
            return Some(shape);
        }
        let orientation = if ux * vy - uy * vx < 0. { -1. } else { 1. };
        shape.flip = [orientation < 0., false];
        shape.rotation =
            ((uy * orientation).atan2(ux * orientation).to_degrees() as f32).rem_euclid(360.);
        let width = width * u_length;
        let height = height * v_length;
        shape.bounds = rotated_anchor(
            [center_x - width / 2., center_y - height / 2., width, height],
            shape.rotation,
        );
        let valid = if shape.is_connector() {
            valid_line_bounds(shape.bounds)
        } else {
            valid_bounds(shape.bounds)
        };
        valid.then_some(shape)
    }
}

fn valid_bounds(bounds: [f64; 4]) -> bool {
    valid_line_bounds(bounds) && bounds[2] > 0. && bounds[3] > 0.
}

fn valid_line_bounds(bounds: [f64; 4]) -> bool {
    bounds
        .iter()
        .all(|value| (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(value))
        && (bounds[2] > 0. || bounds[3] > 0.)
}

fn read_group(
    mut bytes: &[u8],
    transform: GroupTransform,
    depth: usize,
    resolve_color: &impl Fn([u8; 4]) -> Option<[u8; 3]>,
    output: &mut Vec<LegacySlideShape>,
) -> Result<()> {
    if depth > 64 {
        return Err("ppt の図形グループの入れ子が深すぎます".into());
    }
    let transform = if depth == 0 {
        transform
    } else {
        if bytes.is_empty() {
            return Ok(());
        }
        let header = Record::take(&mut bytes)?;
        if header.kind != 0xf004 {
            return Ok(());
        }
        let Some(child) = group_transform(header.data)? else {
            return Ok(());
        };
        transform.compose(child)
    };
    while !bytes.is_empty() {
        let record = Record::take(&mut bytes)?;
        match record.kind {
            0xf003 => read_group(record.data, transform, depth + 1, resolve_color, output)?,
            0xf004 => {
                if let Some(shape) =
                    read_shape(record.data, resolve_color)?.and_then(|shape| transform.shape(shape))
                {
                    output.push(shape);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn group_transform(mut bytes: &[u8]) -> Result<Option<GroupTransform>> {
    let mut source = None;
    let mut destination = None;
    let mut flags = 0;
    let mut rotation = 0.;
    let mut hidden = false;
    while !bytes.is_empty() {
        let record = Record::take(&mut bytes)?;
        hidden = shape_visibility(record).unwrap_or(hidden);
        match record.kind {
            0xf009 => source = office_bounds(record.data).filter(|bounds| valid_bounds(*bounds)),
            0xf010 => destination = bounds(record.data).filter(|bounds| valid_bounds(*bounds)),
            0xf00f => {
                destination = office_bounds(record.data).filter(|bounds| valid_bounds(*bounds))
            }
            0xf00a => {
                flags = u32at(record.data, 4)?;
                if flags & 8 != 0 {
                    return Ok(None);
                }
            }
            0xf00b => {
                let count = usize::from(record.options >> 4);
                if let Some(table) = record.data.get(..count * 6) {
                    for property in table.chunks_exact(6) {
                        if u16at(property, 0)? == 4 {
                            rotation = rotation_degrees(u32at(property, 2)?);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(source.zip(destination).map(|(source, destination)| {
        GroupTransform::from_bounds(source, destination, flags, rotation, hidden)
    }))
}

pub(super) fn shape_visibility(record: Record<'_>) -> Option<bool> {
    if !matches!(record.kind, 0xf00b | 0xf121 | 0xf122) {
        return None;
    }
    let count = usize::from(record.options >> 4);
    for property in record.data.get(..count * 6)?.chunks_exact(6) {
        if u16at(property, 0).ok()? == 0x03bf {
            let flags = u32at(property, 2).ok()?;
            if flags & 0x0002_0000 != 0 {
                return Some(flags & 2 != 0);
            }
        }
    }
    None
}

fn rotation_degrees(value: u32) -> f32 {
    (value as i32 as f32 / 65_536.).rem_euclid(360.)
}

fn read_shape(
    mut bytes: &[u8],
    resolve_color: &impl Fn([u8; 4]) -> Option<[u8; 3]>,
) -> Result<Option<LegacySlideShape>> {
    let mut preset = None;
    let mut legacy_id = 0;
    let mut hidden = false;
    let mut anchor = None;
    let mut paint = Paint::default();
    let mut gradient = None;
    let mut rotation = 0.;
    let mut flip = [false; 2];
    let mut adjustments = [None; 8];
    let mut sites = GeometryData::default();
    while !bytes.is_empty() {
        let record = Record::take(&mut bytes)?;
        hidden = shape_visibility(record).unwrap_or(hidden);
        match record.kind {
            0xf00a => {
                legacy_id = u32at(record.data, 0)?;
                let flags = u32at(record.data, 4)?;
                let shape_type = record.options >> 4;
                // Groups, deleted objects, OLE objects, master-based shapes,
                // connectors and backgrounds.
                if flags & 0x43d != 0
                    || (flags & 0x100 != 0 && !(0x20..=0x28).contains(&shape_type))
                {
                    return Ok(None);
                }
                flip = [flags & 0x40 != 0, flags & 0x80 != 0];
                preset = Some(match shape_type {
                    0 => "freeform",
                    1 => "rect",
                    2 => "roundRect",
                    3 => "ellipse",
                    4 => "diamond",
                    5 => "triangle",
                    6 => "rtTriangle",
                    7 => "parallelogram",
                    8 => "trapezoid",
                    9 => "hexagon",
                    10 => "octagon",
                    11 => "plus",
                    12 => "star5",
                    13 => "rightArrow",
                    15 => "homePlate",
                    0x14 | 0x20 => "line",
                    0x21 => "bentConnector2",
                    0x22 => "bentConnector3",
                    0x23 => "bentConnector4",
                    0x24 => "bentConnector5",
                    0x25 => "curvedConnector2",
                    0x26 => "curvedConnector3",
                    0x27 => "curvedConnector4",
                    0x28 => "curvedConnector5",
                    0x37 => "chevron",
                    0x42 => "leftArrow",
                    0x43 => "downArrow",
                    0x44 => "upArrow",
                    0x45 => "leftRightArrow",
                    0x46 => "upDownArrow",
                    _ => return Ok(None),
                });
            }
            0xf00b => {
                gradient = super::background::shape_gradient(record, resolve_color);
                let count = usize::from(record.options >> 4);
                if let Some(table) = record.data.get(..count * 6) {
                    let mut complex = &record.data[table.len()..];
                    for property in table.chunks_exact(6) {
                        let id = u16at(property, 0)?;
                        let value = u32at(property, 2)?;
                        if id & 0x8000 != 0 {
                            if let Some((data, rest)) = complex.split_at_checked(value as usize) {
                                complex = rest;
                                match id & 0x3fff {
                                    0x145 => sites.vertices = Some(data),
                                    0x146 => sites.segments = Some(data),
                                    0x151 => sites.points = Some(data),
                                    0x152 => sites.directions = Some(data),
                                    0x156 => sites.guides = Some(data),
                                    0x1cf => paint.custom_dash = dash_multipliers(data),
                                    _ => {}
                                }
                            } else {
                                complex = &[];
                            }
                            continue;
                        }
                        match id {
                            4 => rotation = rotation_degrees(value),
                            0x140..=0x143 => {
                                sites.geometry[usize::from(id - 0x140)] = Some(value as i32)
                            }
                            0x144 => sites.path_type = Some(value),
                            0x158 => sites.kind = value,
                            0x147..=0x14e => {
                                adjustments[usize::from(id - 0x147)] = Some(value as i32)
                            }
                            _ => paint.add(id, value),
                        }
                    }
                }
            }
            0xf010 => anchor = bounds(record.data),
            0xf00f => anchor = office_bounds(record.data),
            CLIENT_TEXTBOX => return Ok(None),
            _ => {}
        }
    }
    let Some((preset, bounds)) = preset.zip(anchor) else {
        return Ok(None);
    };
    let line = crate::shapes::is_connector_preset(preset);
    let gradient = gradient.filter(|_| !line);
    if !(if line {
        valid_line_bounds(bounds)
    } else {
        valid_bounds(bounds)
    }) {
        return Ok(None);
    }
    let geometry_space = sites.space(adjustments);
    let paths = if preset == "freeform" {
        let Some(paths) = geometry_space.as_ref().and_then(|space| {
            freeform::read(sites.vertices?, sites.segments, sites.path_type, space)
        }) else {
            return Ok(None);
        };
        paths
    } else {
        Vec::new()
    };
    let color = (!line && paint.fill_type == 0 && paint.fill_flags & 0x0010_0010 != 0x0010_0000)
        .then_some(paint.fill_color)
        .flatten()
        .and_then(resolve_color);
    let stroke = paint.stroke(resolve_color, line);
    if color.is_none() && stroke.is_none() && gradient.is_none() {
        return Ok(None);
    }
    Ok(Some(LegacySlideShape {
        bounds,
        hidden,
        ellipse: preset == "ellipse",
        preset_name: (!matches!(preset, "rect" | "ellipse")).then(|| preset.into()),
        flip,
        rotation,
        color,
        gradient,
        opacity: paint.fill_opacity.unwrap_or(255),
        stroke,
        paths,
        outline: connector_outline(preset, [adjustments[0], adjustments[1], adjustments[2]])
            .or_else(|| {
                preset_outline(
                    preset,
                    [adjustments[0], adjustments[1]],
                    rotated_anchor(bounds, rotation),
                )
            }),
        line_ends: if line {
            paint.line_ends()
        } else {
            [None, None]
        },
        legacy_id,
        connections: [None, None],
        connection_sites: (sites.kind == 2).then(|| {
            geometry_space
                .as_ref()
                .and_then(|space| sites.read(space))
                .unwrap_or_default()
        }),
    }))
}

#[derive(Default)]
struct GeometryData<'a> {
    geometry: [Option<i32>; 4],
    kind: u32,
    points: Option<&'a [u8]>,
    directions: Option<&'a [u8]>,
    guides: Option<&'a [u8]>,
    vertices: Option<&'a [u8]>,
    segments: Option<&'a [u8]>,
    path_type: Option<u32>,
}

impl GeometryData<'_> {
    fn space(&self, adjustments: [Option<i32>; 8]) -> Option<GeometrySpace> {
        let defaults = [0, 0, 21_600, 21_600];
        let [left, top, right, bottom] =
            std::array::from_fn(|index| f64::from(self.geometry[index].unwrap_or(defaults[index])));
        if right <= left || bottom <= top {
            return None;
        }
        let guides = self
            .guides
            .map(|bytes| guides::evaluate(bytes, [left, top, right, bottom], adjustments))
            .unwrap_or_default();
        Some(GeometrySpace {
            origin: [left, top],
            extent: [right - left, bottom - top],
            guides,
        })
    }

    fn read(&self, space: &GeometrySpace) -> Option<Vec<LegacyConnectionSite>> {
        let points = array_items(self.points?, 8)?;
        let directions = self
            .directions
            .and_then(|data| array_items(data, 4))
            .filter(|data| data.len() / 4 == points.len() / 8);
        points
            .chunks_exact(8)
            .enumerate()
            .map(|(index, point)| {
                let position = space.point([u32at(point, 0).ok()?, u32at(point, 4).ok()?])?;
                let angle = directions
                    .and_then(|data| u32at(data, index * 4).ok())
                    .map_or_else(
                        || {
                            (position[1] - 0.5)
                                .atan2(position[0] - 0.5)
                                .to_degrees()
                                .rem_euclid(360.)
                        },
                        rotation_degrees,
                    );
                Some(LegacyConnectionSite { position, angle })
            })
            .collect()
    }
}

struct GeometrySpace {
    origin: [f64; 2],
    extent: [f64; 2],
    guides: Vec<Option<f64>>,
}

impl GeometrySpace {
    fn coordinate(&self, value: u32) -> Option<f64> {
        match value {
            0x8000_0000..=0x8000_007f => self
                .guides
                .get((value - 0x8000_0000) as usize)
                .copied()
                .flatten(),
            _ => Some(f64::from(value as i32)),
        }
    }

    fn point(&self, [x, y]: [u32; 2]) -> Option<[f32; 2]> {
        let [x, y] = [self.coordinate(x)?, self.coordinate(y)?];
        let point = [
            (x - self.origin[0]) / self.extent[0],
            (y - self.origin[1]) / self.extent[1],
        ];
        point
            .iter()
            .all(|coordinate| coordinate.abs() <= 1_000_000.)
            .then(|| point.map(|n| n as f32))
    }
}

fn array_items(bytes: &[u8], element_size: u16) -> Option<&[u8]> {
    let count = usize::from(u16at(bytes, 0).ok()?);
    let size = u16at(bytes, 4).ok()?;
    (size == element_size).then_some(())?;
    bytes.get(6..6 + count * usize::from(size))
}

fn connector_outline(preset: &str, adjustments: [Option<i32>; 3]) -> Option<Vec<PathCommand>> {
    if preset == "line" {
        return None;
    }
    crate::shapes::connector_path(preset, |index| {
        Some(adjustments[index].unwrap_or(10_800) as f32 / 21_600.)
    })
}

fn preset_outline(
    preset: &str,
    [first_adjustment, second_adjustment]: [Option<i32>; 2],
    [_, _, width, height]: [f64; 4],
) -> Option<Vec<PathCommand>> {
    use PathCommand::{Close, Line, Move};
    // The legacy trapezoid narrows at the bottom, and octagon corners stay at 45°.
    let adjustment = first_adjustment.or(match preset {
        "trapezoid" | "plus" | "leftArrow" | "upArrow" | "upDownArrow" => Some(5_400),
        "leftRightArrow" => Some(4_320),
        "homePlate" | "chevron" | "rightArrow" | "downArrow" => Some(16_200),
        "octagon" => Some(6_326),
        "star5" => Some(0),
        _ => None,
    })?;
    let fraction = adjustment.max(0) as f32 / 21_600.;
    let full = fraction.min(1.);
    let half = fraction.min(0.5);
    let short_side = width.min(height);
    let points = match preset {
        "roundRect" => {
            let radius = f64::from(half) * short_side;
            return Some(crate::shapes::rounded_rect_path(
                (radius / width) as f32,
                (radius / height) as f32,
            ));
        }
        "triangle" => vec![[full, 0.], [0., 1.], [1., 1.]],
        "parallelogram" => vec![[full, 0.], [0., 1.], [1. - full, 1.], [1., 0.]],
        "trapezoid" => vec![[0., 0.], [half, 1.], [1. - half, 1.], [1., 0.]],
        "hexagon" => vec![
            [half, 0.],
            [0., 0.5],
            [half, 1.],
            [1. - half, 1.],
            [1., 0.5],
            [1. - half, 0.],
        ],
        "homePlate" => vec![[0., 0.], [0., 1.], [full, 1.], [1., 0.5], [full, 0.]],
        "chevron" => vec![
            [0., 0.],
            [1. - full, 0.5],
            [0., 1.],
            [full, 1.],
            [1., 0.5],
            [full, 0.],
        ],
        "star5" => [
            [10800, 0],
            [13320, 8259],
            [21600, 8259],
            [14880, 13405],
            [17400, 21600],
            [10800, 16581],
            [4200, 21600],
            [6720, 13405],
            [0, 8259],
            [8280, 8259],
        ]
        .map(|point| point.map(|coordinate| coordinate as f32 / 21_600.))
        .to_vec(),
        "plus" => {
            let x = half * (short_side / width) as f32;
            let y = half * (short_side / height) as f32;
            vec![
                [x, 0.],
                [x, y],
                [0., y],
                [0., 1. - y],
                [x, 1. - y],
                [x, 1.],
                [1. - x, 1.],
                [1. - x, 1. - y],
                [1., 1. - y],
                [1., y],
                [1. - x, y],
                [1. - x, 0.],
            ]
        }
        "rightArrow" | "leftArrow" | "downArrow" | "upArrow" => {
            let head = if matches!(preset, "leftArrow" | "upArrow") {
                1. - full
            } else {
                full
            };
            let inset = second_adjustment.unwrap_or(5_400).clamp(0, 10_800) as f32 / 21_600.;
            [
                [head, 0.],
                [head, inset],
                [0., inset],
                [0., 1. - inset],
                [head, 1. - inset],
                [head, 1.],
                [1., 0.5],
            ]
            .map(|[x, y]| match preset {
                "leftArrow" => [1. - x, y],
                "downArrow" => [y, x],
                "upArrow" => [y, 1. - x],
                _ => [x, y],
            })
            .to_vec()
        }
        "leftRightArrow" | "upDownArrow" => {
            let vertical = preset == "upDownArrow";
            // The vertical preset stores the shaft inset before the head length.
            let (head, inset) = if vertical {
                (
                    second_adjustment.unwrap_or(4_320).clamp(0, 10_800) as f32 / 21_600.,
                    half,
                )
            } else {
                (
                    half,
                    second_adjustment.unwrap_or(5_400).clamp(0, 10_800) as f32 / 21_600.,
                )
            };
            [
                [0., 0.5],
                [head, 0.],
                [head, inset],
                [1. - head, inset],
                [1. - head, 0.],
                [1., 0.5],
                [1. - head, 1.],
                [1. - head, 1. - inset],
                [head, 1. - inset],
                [head, 1.],
            ]
            .map(|[x, y]| if vertical { [y, x] } else { [x, y] })
            .to_vec()
        }
        "octagon" => {
            let x = half * (short_side / width) as f32;
            let y = half * (short_side / height) as f32;
            vec![
                [x, 0.],
                [0., y],
                [0., 1. - y],
                [x, 1.],
                [1. - x, 1.],
                [1., 1. - y],
                [1., y],
                [1. - x, 0.],
            ]
        }
        _ => return None,
    };
    let mut points = points.into_iter();
    let first = points.next()?;
    Some(
        std::iter::once(Move(first))
            .chain(points.map(Line))
            .chain([Close])
            .collect(),
    )
}

#[derive(Default)]
struct Paint {
    fill_type: u32,
    fill_color: Option<[u8; 4]>,
    fill_opacity: Option<u8>,
    fill_flags: u32,
    line_color: Option<[u8; 4]>,
    line_opacity: Option<u8>,
    line_width: Option<u32>,
    line_dash: Option<u32>,
    custom_dash: Option<Vec<u32>>,
    stroke_style: StrokeStyle,
    arrow_properties: [Option<u32>; 6],
    line_flags: u32,
}

impl Paint {
    fn add(&mut self, id: u16, value: u32) {
        let alpha = || (value <= 65_536).then(|| ((value * 255 + 32_768) / 65_536) as u8);
        match id {
            0x180 => self.fill_type = value,
            0x181 => self.fill_color = Some(value.to_le_bytes()),
            0x182 => self.fill_opacity = alpha(),
            0x1bf => self.fill_flags = value,
            0x1c0 => self.line_color = Some(value.to_le_bytes()),
            0x1c1 => self.line_opacity = alpha(),
            0x1cb => self.line_width = Some(value),
            0x1cc if (65_536..=i32::MAX as u32).contains(&value) => {
                self.stroke_style.miter_limit = Some(value as f32 / 65_536.);
            }
            0x1ce => self.line_dash = Some(value),
            0x1d0..=0x1d5 => self.arrow_properties[usize::from(id - 0x1d0)] = Some(value),
            0x1d6 => {
                self.stroke_style.join = match value {
                    0 => Some(StrokeJoin::Bevel),
                    1 => Some(StrokeJoin::Miter),
                    2 => Some(StrokeJoin::Round),
                    _ => None,
                }
            }
            0x1d7 => {
                self.stroke_style.cap = match value {
                    0 => Some(StrokeCap::Round),
                    1 => Some(StrokeCap::Square),
                    2 => Some(StrokeCap::Flat),
                    _ => None,
                }
            }
            0x1ff => self.line_flags = value,
            _ => {}
        }
    }

    fn line_ends(&self) -> [Option<SlideLineEnd>; 2] {
        let size = |index: usize| match self.arrow_properties[index] {
            Some(0) => "sm",
            Some(2) => "lg",
            _ => "med",
        };
        [0, 1].map(|end| {
            let kind = match self.arrow_properties[end]? {
                1 => "triangle",
                2 => "stealth",
                3 => "diamond",
                4 => "oval",
                5 => "arrow",
                _ => return None,
            };
            Some(SlideLineEnd {
                kind: kind.into(),
                width: size(2 + end * 2).into(),
                length: size(3 + end * 2).into(),
            })
        })
    }

    fn stroke(
        &self,
        resolve_color: &impl Fn([u8; 4]) -> Option<[u8; 3]>,
        default_visible: bool,
    ) -> Option<ShapeStroke> {
        const USE_LINE: u32 = 1 << 19;
        const LINE: u32 = 1 << 3;
        if self.line_flags & USE_LINE != 0 && self.line_flags & LINE == 0 {
            return None;
        }
        if !default_visible
            && self.line_color.is_none()
            && self.line_width.is_none()
            && self.line_dash.is_none()
            && self.custom_dash.is_none()
            && self.line_flags & (USE_LINE | LINE) != USE_LINE | LINE
        {
            return None;
        }
        let emu = self.line_width.unwrap_or(9_525);
        if emu == 0 || emu > i32::MAX as u32 {
            return None;
        }
        let width = emu as f32 / 12_700.;
        let [r, g, b] = resolve_color(self.line_color.unwrap_or([0; 4]))?;
        let multiples: &[u8] = match self.line_dash.unwrap_or(0) {
            1 => &[3, 1],
            2 => &[1, 1],
            3 => &[3, 1, 1, 1],
            4 => &[3, 1, 1, 1, 1, 1],
            5 => &[1, 3],
            6 => &[4, 3],
            7 => &[8, 3],
            8 => &[4, 3, 1, 3],
            9 => &[8, 3, 1, 3],
            10 => &[8, 3, 1, 3, 1, 3],
            _ => &[],
        };
        let dash = if self.line_dash.unwrap_or(0) == 0
            && let Some(custom) = &self.custom_dash
        {
            // Odd-length patterns repeat twice to preserve the dash/space alternation.
            let count = if custom.len().is_multiple_of(2) {
                custom.len()
            } else {
                custom.len() * 2
            };
            custom
                .iter()
                .cycle()
                .take(count)
                .map(|&n| n as f32 * width)
                .collect()
        } else {
            multiples.iter().map(|&n| f32::from(n) * width).collect()
        };
        Some(ShapeStroke {
            color: [r, g, b, self.line_opacity.unwrap_or(255)],
            width,
            dash,
            style: self.stroke_style,
        })
    }
}

fn dash_multipliers(bytes: &[u8]) -> Option<Vec<u32>> {
    let entries = array_items(bytes, 4)?;
    if entries.is_empty() || entries.len() > 64 * 4 {
        return None;
    }
    entries
        .chunks_exact(4)
        .map(|entry| {
            let value = u32at(entry, 0).ok()?;
            // DrawingML writes multipliers as integer hundred-thousandths.
            (value > 0 && value <= i32::MAX as u32 / 100_000).then_some(value)
        })
        .collect()
}

pub(super) fn bounds(bytes: &[u8]) -> Option<[f64; 4]> {
    let [top, left, right, bottom] = match bytes.len() {
        8 => [0, 2, 4, 6].map(|offset| i32::from(u16at(bytes, offset).unwrap() as i16)),
        16 => [0, 4, 8, 12].map(|offset| u32at(bytes, offset).unwrap() as i32),
        _ => return None,
    };
    rectangle([left, top, right, bottom])
}

pub(super) fn office_bounds(bytes: &[u8]) -> Option<[f64; 4]> {
    if bytes.len() != 16 {
        return None;
    }
    rectangle([0, 4, 8, 12].map(|offset| u32at(bytes, offset).unwrap() as i32))
}

fn rectangle([left, top, right, bottom]: [i32; 4]) -> Option<[f64; 4]> {
    let width = right.checked_sub(left)?;
    let height = bottom.checked_sub(top)?;
    (width >= 0 && height >= 0).then_some([left, top, width, height].map(f64::from))
}

#[test]
fn grouped_text_anchor_uses_the_parent_coordinate_space() {
    let parent = GroupTransform::from_bounds(
        [10., 20., 100., 100.],
        [200., 300., 200., 300.],
        0,
        0.,
        false,
    );
    assert_eq!(
        parent.text_anchor([20, 30, 40, 50], 0),
        Some(([220, 330, 80, 150], 0, [2., 3.]))
    );
    let rotated = GroupTransform::from_bounds(
        [0., 0., 100., 100.],
        [200., 300., 200., 200.],
        0,
        90.,
        false,
    );
    assert_eq!(
        rotated.text_anchor([10, 20, 30, 40], 0),
        Some(([280, 320, 80, 60], 90 << 16, [2.; 2])),
    );
    let reflected = GroupTransform::from_bounds(
        [0., 0., 100., 100.],
        [200., 300., 200., 200.],
        0x40,
        0.,
        false,
    );
    assert_eq!(
        reflected.text_anchor([10, 20, 30, 40], 0),
        Some(([320, 340, 60, 80], 0, [2.; 2])),
    );
    let stretched =
        GroupTransform::from_bounds([0., 0., 100., 100.], [200., 300., 200., 400.], 0, 0., false);
    let (_, angle, _) = stretched.text_anchor([10, 20, 30, 40], 30 << 16).unwrap();
    let expected = (2. * 30_f64.to_radians().tan()).atan().to_degrees();
    assert!((f64::from(angle) / 65_536. - expected).abs() < 0.00002);
}
