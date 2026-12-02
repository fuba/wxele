use super::{GeometrySpace, PathCommand, array_items, u16at, u32at};
use crate::model::SlideShapePath;

pub(super) fn read(
    vertices: &[u8],
    segments: Option<&[u8]>,
    path_type: Option<u32>,
    space: &GeometrySpace,
) -> Option<Vec<SlideShapePath>> {
    use PathCommand::{Close, Line, Move};
    let size = match u16at(vertices, 4).ok()? {
        8 => 8,
        4 | 0xfff0 => 4,
        _ => return None,
    };
    let count = usize::from(u16at(vertices, 0).ok()?);
    let mut points = vertices
        .get(6..6 + count * size)?
        .chunks_exact(size)
        .map(|vertex| {
            let [x, y] = if size == 8 {
                [u32at(vertex, 0).ok()?, u32at(vertex, 4).ok()?]
            } else {
                [0, 2].map(|offset| u16at(vertex, offset).unwrap() as i16 as i32 as u32)
            };
            Some([x, y])
        });
    let mut path = Vec::new();
    let mut paths = Vec::new();
    let mut fill = true;
    let mut stroke = true;
    if let Some(segments) = segments {
        let mut current = None;
        for segment in array_items(segments, 2)?.chunks_exact(2) {
            let code = u16at(segment, 0).ok()?;
            let count = usize::from(code & 0x1fff);
            let escape = (code >> 8) & 0x1f;
            match code >> 13 {
                0 if current.is_some() => {
                    for _ in 0..count {
                        let end = next_point(&mut points, space)?;
                        path.push(Line(end));
                        current = Some(end);
                    }
                }
                1 if current.is_some() => {
                    for _ in 0..count {
                        let (curve, end) = cubic(&mut points, space)?;
                        path.push(curve);
                        current = Some(end);
                    }
                }
                2 => {
                    let end = next_point(&mut points, space)?;
                    path.push(Move(end));
                    current = Some(end);
                }
                3 if current.is_some() => {
                    path.push(Close);
                    current = None;
                }
                4 => {
                    paths.push(finish_path(std::mem::take(&mut path), fill, stroke)?);
                    current = None;
                    fill = true;
                    stroke = true;
                }
                5 if escape == 0xa => fill = false,
                5 if escape == 0xb => stroke = false,
                5 if matches!(escape, 1 | 2) => {
                    let vertex_count = code & 0xff;
                    if vertex_count == 0 || vertex_count % 3 != 0 {
                        return None;
                    }
                    for _ in 0..vertex_count / 3 {
                        let center = next_point(&mut points, space)?;
                        let [rx, ry] = points.next()??;
                        let radii = [
                            space.coordinate(rx)? / space.extent[0],
                            space.coordinate(ry)? / space.extent[1],
                        ];
                        if !radii
                            .iter()
                            .all(|radius| *radius > 0. && *radius <= 1_000_000.)
                        {
                            return None;
                        }
                        let [start, sweep] = points.next()??;
                        // OfficeArt measures positive angles counterclockwise in 16.16 degrees.
                        let start = (-space.coordinate(start)? / 65_536.).to_radians();
                        let sweep = -space.coordinate(sweep)? / 65_536.;
                        if sweep.abs() > 360. {
                            return None;
                        }
                        let join = current.is_some() && escape == 1;
                        current = Some(append_arc(
                            &mut path,
                            center,
                            radii.map(|n| n as f32),
                            start,
                            sweep.to_radians(),
                            join,
                        ));
                    }
                }
                5 if (3..=6).contains(&escape) => {
                    let vertex_count = code & 0xff;
                    if vertex_count == 0 || vertex_count % 4 != 0 {
                        return None;
                    }
                    for _ in 0..vertex_count / 4 {
                        let corners = [
                            next_point(&mut points, space)?,
                            next_point(&mut points, space)?,
                        ];
                        let rays = [
                            next_point(&mut points, space)?,
                            next_point(&mut points, space)?,
                        ];
                        let join = current.is_some() && matches!(escape, 3 | 5);
                        current = Some(bounded_arc(&mut path, corners, rays, escape >= 5, join)?);
                    }
                }
                5 if matches!(escape, 7 | 8) => {
                    let mut start = current?;
                    let mut horizontal = escape == 7;
                    for _ in 0..(code & 0xff) {
                        let end = next_point(&mut points, space)?;
                        path.push(quadrant(start, end, horizontal));
                        start = end;
                        horizontal = !horizontal;
                    }
                    current = Some(start);
                }
                _ => return None,
            }
        }
        if !path.is_empty() || !fill || !stroke || points.next().is_some() {
            return None;
        }
    } else {
        let kind = path_type?;
        path.push(Move(next_point(&mut points, space)?));
        match kind {
            0 | 1 => {
                for point in points {
                    path.push(Line(space.point(point?)?));
                }
            }
            2 | 3 => {
                while points.len() != 0 {
                    path.push(cubic(&mut points, space)?.0);
                }
            }
            _ => return None,
        }
        if kind == 1 || kind == 3 {
            path.push(Close);
        }
        paths.push(finish_path(path, fill, stroke)?);
    }
    (!paths.is_empty()).then_some(paths)
}

fn finish_path(commands: Vec<PathCommand>, fill: bool, stroke: bool) -> Option<SlideShapePath> {
    if !commands
        .iter()
        .any(|command| matches!(command, PathCommand::Line(_) | PathCommand::Cubic(_)))
    {
        return None;
    }
    let closed = commands
        .iter()
        .any(|command| matches!(command, PathCommand::Close));
    Some(SlideShapePath {
        commands,
        fill: fill && closed,
        stroke,
        shading: Default::default(),
    })
}

fn bounded_arc(
    path: &mut Vec<PathCommand>,
    [first, second]: [[f32; 2]; 2],
    [start_ray, end_ray]: [[f32; 2]; 2],
    clockwise: bool,
    join: bool,
) -> Option<[f32; 2]> {
    use std::f64::consts::TAU;
    let center = [0, 1].map(|axis| first[axis].midpoint(second[axis]));
    let radii = [0, 1].map(|axis| (second[axis] - first[axis]).abs() / 2.);
    let [rx, ry] = radii;
    if rx == 0. || ry == 0. || start_ray == center || end_ray == center {
        return None;
    }
    let angle = |[x, y]: [f32; 2]| {
        (f64::from(y - center[1]) / f64::from(ry)).atan2(f64::from(x - center[0]) / f64::from(rx))
    };
    let start = angle(start_ray);
    let end = angle(end_ray);
    let mut sweep = if clockwise {
        (end - start).rem_euclid(TAU)
    } else {
        -(start - end).rem_euclid(TAU)
    };
    if sweep.abs() < 1e-12 {
        sweep = if clockwise { TAU } else { -TAU };
    }
    Some(append_arc(path, center, radii, start, sweep, join))
}

fn append_arc(
    path: &mut Vec<PathCommand>,
    center: [f32; 2],
    [rx, ry]: [f32; 2],
    start: f64,
    sweep: f64,
    join: bool,
) -> [f32; 2] {
    let point = |angle: f64| {
        [
            center[0] + rx * angle.cos() as f32,
            center[1] + ry * angle.sin() as f32,
        ]
    };
    let start_point = point(start);
    path.push(if join {
        PathCommand::Line(start_point)
    } else {
        PathCommand::Move(start_point)
    });
    if sweep != 0. {
        crate::shapes::ellipse_arc(path, center, [rx, ry], start, sweep);
    }
    point(start + sweep)
}

fn next_point(
    points: &mut impl Iterator<Item = Option<[u32; 2]>>,
    space: &GeometrySpace,
) -> Option<[f32; 2]> {
    space.point(points.next()??)
}

fn cubic(
    points: &mut impl Iterator<Item = Option<[u32; 2]>>,
    space: &GeometrySpace,
) -> Option<(PathCommand, [f32; 2])> {
    let [x1, y1] = next_point(points, space)?;
    let [x2, y2] = next_point(points, space)?;
    let [x, y] = next_point(points, space)?;
    Some((PathCommand::Cubic([x1, y1, x2, y2, x, y]), [x, y]))
}

fn quadrant([x, y]: [f32; 2], [end_x, end_y]: [f32; 2], horizontal: bool) -> PathCommand {
    let dx = end_x - x;
    let dy = end_y - y;
    if dx == 0. || dy == 0. {
        return PathCommand::Line([end_x, end_y]);
    }
    let k = 0.5522848;
    PathCommand::Cubic(if horizontal {
        [x + dx * k, y, end_x, end_y - dy * k, end_x, end_y]
    } else {
        [x, y + dy * k, end_x - dx * k, end_y, end_x, end_y]
    })
}
