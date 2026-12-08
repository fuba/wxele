pub(crate) mod glyph_outline;
mod raster_text;
use crate::{
    Result,
    layout::{Draw, GradientGeometry, Page, TextEngine},
    model::{StrokeCap, StrokeJoin},
};
use cosmic_text::fontdb;
use pdf_writer::types::{
    CidFontType, FontFlags, LineCapStyle, LineJoinStyle, MaskType, NumberingStyle, SystemInfo,
    TextRenderingMode,
};
use pdf_writer::writers::PageLabel;
use pdf_writer::{Content, Filter, Name, Pdf, Rect, Ref, Str, TextStr};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
    sync::Arc,
};
type GlyphUses = BTreeMap<u16, BTreeSet<(String, u32)>>;

fn compress_stream(data: &[u8]) -> Result<Option<Vec<u8>>> {
    if data.len() < 64 * 1024 {
        return Ok(None);
    }
    use std::io::Write;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(data).map_err(|error| error.to_string())?;
    let compressed = encoder.finish().map_err(|error| error.to_string())?;
    Ok((compressed.len() + 24 < data.len()).then_some(compressed))
}

fn trim_picture_border(
    image: &crate::pictures::RasterImage,
    [l, t, r, b]: [f32; 4],
) -> Option<([f32; 4], Arc<crate::pictures::RasterImage>)> {
    let [width, height] = [image.width as usize, image.height as usize];
    // Keep a full transparent texel where interpolation can reach the edge.
    let l = (l * width as f32).floor() as usize;
    let r = ((r * width as f32).ceil() as usize).min(width);
    let t = (t * height as f32).floor() as usize;
    let b = ((b * height as f32).ceil() as usize).min(height);
    if l == 0 && t == 0 && r == width && b == height {
        return None;
    }
    let pixels = image
        .pixels
        .chunks_exact(width * 4)
        .skip(t)
        .take(b - t)
        .flat_map(|row| &row[l * 4..r * 4])
        .copied()
        .collect();
    Some((
        [
            l as f32 / width as f32,
            t as f32 / height as f32,
            r as f32 / width as f32,
            b as f32 / height as f32,
        ],
        Arc::new(crate::pictures::RasterImage {
            width: (r - l) as u32,
            height: (b - t) as u32,
            pixels,
        }),
    ))
}
type ContextLookup = BTreeMap<(u16, u32), BTreeMap<String, usize>>;
struct Font {
    variants: Vec<(Ref, Vec<u8>)>,
    lookup: ContextLookup,
    map: subsetter::GlyphRemapper,
}
fn logical_width(g: &crate::layout::Glyph) -> u32 {
    if g.size > 0. && g.advance.is_finite() {
        (g.advance / g.size * 1000.).max(0.).to_bits()
    } else {
        0.0_f32.to_bits()
    }
}
fn raster_unicode(g: &crate::layout::Glyph) -> bool {
    g.unicode
        .chars()
        .any(|c| (0x1F000..=0x1FFFF).contains(&(c as u32)))
}
fn glyph_matrix(g: &crate::layout::Glyph, page_height: f32) -> [f32; 6] {
    let [a, b, c, d] = g.linear_transform();
    let skew = if g
        .cache_flags
        .contains(cosmic_text::CacheKeyFlags::FAKE_ITALIC)
    {
        14f32.to_radians().tan()
    } else {
        0.
    };
    [a, -b, -c + a * skew, d - b * skew, g.x, page_height - g.y]
}
fn raster_text_origin(
    g: &crate::layout::Glyph,
    next: Option<&crate::layout::Glyph>,
    previous: Option<&crate::layout::Glyph>,
) -> [f32; 2] {
    if !g.unicode.is_empty() {
        return [g.x, g.y];
    }
    let near = |x: f32, y: f32, size: f32| (x - g.x).hypot(y - g.y) <= 4. * g.size.max(size);
    if let Some(next) = next.filter(|n| near(n.x, n.y, n.size)) {
        return [next.x, next.y];
    }
    if let Some(previous) = previous {
        let [a, b, _, _] = previous.linear_transform();
        let point = [
            previous.x + previous.advance * a,
            previous.y + previous.advance * b,
        ];
        if near(point[0], point[1], previous.size) {
            return point;
        }
    }
    [g.x, g.y]
}
fn append_pdf_path(c: &mut Content, commands: &[crate::model::PathCommand], height: f32) {
    let (mut current, mut start) = ([0., 0.], [0., 0.]);
    for command in commands {
        match command {
            crate::model::PathCommand::Move([x, y]) => {
                c.move_to(*x, height - y);
                current = [*x, *y];
                start = current;
            }
            crate::model::PathCommand::Line([x, y]) => {
                c.line_to(*x, height - y);
                current = [*x, *y];
            }
            crate::model::PathCommand::Quad([qx, qy, x, y]) => {
                c.cubic_to(
                    current[0] + (*qx - current[0]) * 2. / 3.,
                    height - (current[1] + (*qy - current[1]) * 2. / 3.),
                    *x + (*qx - *x) * 2. / 3.,
                    height - (*y + (*qy - *y) * 2. / 3.),
                    *x,
                    height - y,
                );
                current = [*x, *y];
            }
            crate::model::PathCommand::Cubic([x1, y1, x2, y2, x, y]) => {
                c.cubic_to(*x1, height - y1, *x2, height - y2, *x, height - y);
                current = [*x, *y];
            }
            crate::model::PathCommand::Close => {
                c.close_path();
                current = start;
            }
        }
    }
}

fn write_gradient_shading<const N: usize>(
    pdf: &mut Pdf,
    id: Ref,
    stops: &[(u32, [u8; 4])],
    space: Name<'_>,
    radial: bool,
    channels: impl Fn([u8; 4]) -> [f32; N],
) {
    let mut shading = pdf.indirect(id).dict();
    shading
        .pair(Name(b"ShadingType"), if radial { 3 } else { 2 })
        .pair(Name(b"ColorSpace"), space);
    shading.insert(Name(b"Coords")).array().items(
        if radial {
            &[0., 0., 0., 0., 0., 1.][..]
        } else {
            &[0., 0., 1., 0.][..]
        }
        .iter()
        .copied(),
    );
    shading.insert(Name(b"Extend")).array().items([true, true]);
    let mut function = shading.insert(Name(b"Function")).dict();
    function.pair(Name(b"FunctionType"), 3);
    function.insert(Name(b"Domain")).array().items([0., 1.]);
    let pieces: Vec<_> = stops
        .windows(2)
        .filter(|pair| pair[0].0 < pair[1].0)
        .collect();
    function.insert(Name(b"Bounds")).array().items(
        pieces
            .iter()
            .skip(1)
            .map(|pair| pair[0].0 as f32 / 100_000.),
    );
    function
        .insert(Name(b"Encode"))
        .array()
        .items((0..pieces.len()).flat_map(|_| [0., 1.]));
    let mut segments = function.insert(Name(b"Functions")).array();
    for pair in pieces {
        let mut segment = segments.push().dict();
        segment.pair(Name(b"FunctionType"), 2).pair(Name(b"N"), 1);
        segment.insert(Name(b"Domain")).array().items([0., 1.]);
        segment
            .insert(Name(b"C0"))
            .array()
            .items(channels(pair[0].1));
        segment
            .insert(Name(b"C1"))
            .array()
            .items(channels(pair[1].1));
    }
}

fn gradient_matrix(geometry: GradientGeometry, page_height: f32) -> Option<[f32; 6]> {
    let ([x, y], [ux, uy], [vx, vy]) = geometry.basis();
    let determinant = ux * vy - uy * vx;
    (determinant.is_finite() && determinant != 0.).then_some([ux, -uy, vx, -vy, x, page_height - y])
}

fn gradient_has_endpoint_jump(stops: &[(u32, [u8; 4])]) -> bool {
    // PDF shading extends the last nonzero interval. A coincident final stop
    // with a different color needs the renderer's explicit endpoint handling.
    let Some(&(end, final_color)) = stops.last() else {
        return false;
    };
    let first_at_end = stops.partition_point(|(position, _)| *position < end);
    stops[first_at_end].1 != final_color
}

fn raster_gradient_region(
    engine: &mut TextEngine,
    draw: &Draw,
    bounds: [f32; 4],
    page_size: [f32; 2],
) -> Option<Draw> {
    let [x, y, w, h] = bounds;
    if !bounds.iter().all(|value| value.is_finite()) || w <= 0. || h <= 0. {
        return None;
    }
    let (mut x, mut y) = (x.max(0.), y.max(0.));
    let mut right = (bounds[0] + w).min(page_size[0]);
    let mut bottom = (bounds[1] + h).min(page_size[1]);
    if let Draw::GradientFill {
        clip_path: Some(path),
        ..
    } = draw
    {
        let [left, top, path_right, path_bottom] = crate::layout::path_edges(path)?;
        x = x.max(left);
        y = y.max(top);
        right = right.min(path_right);
        bottom = bottom.min(path_bottom);
    }
    let w = right - x;
    let h = bottom - y;
    if w <= 0. || h <= 0. {
        return None;
    }
    let scale = (2048. / w.max(h)).min(4.);
    let width = (w * scale).ceil().max(1.);
    let height = (h * scale).ceil().max(1.);
    let mut local = draw.clone();
    let Draw::GradientFill {
        bounds,
        geometry,
        clip_path,
        ..
    } = &mut local
    else {
        return None;
    };
    let map = |[px, py]: [f32; 2]| [(px - x) / w * width, (py - y) / h * height];
    // The raster covers the intersection of the drawing bounds, clip and page.
    // Map that exact intersection to the integer pixel dimensions.
    *bounds = [0., 0., width, height];
    *geometry = geometry.map(map);
    if let Some(path) = clip_path {
        *path = crate::shapes::transform_path(path, map);
    }
    let layer = Page {
        width,
        height,
        label: String::new(),
        draws: vec![local],
    };
    let (width, height, pixels) = engine.raster_transparent(&layer, 1.);
    Some(Draw::Image {
        x,
        y,
        w,
        h,
        rotation: 0.,
        image: std::sync::Arc::new(crate::pictures::RasterImage {
            width,
            height,
            pixels,
        }),
    })
}

#[test]
fn pdf_gradient_raster_samples_fractional_bounds_without_stretching() {
    let bounds = [0., 0., 0.3, 0.1];
    let mut draw = Draw::GradientFill {
        bounds,
        geometry: GradientGeometry::Linear([[0., 0.], [0.3, 0.]]),
        stops: vec![(0, [0, 0, 0, 255]), (100_000, [255; 4])],
        clip_path: None,
    };
    let Some(Draw::Image { image, .. }) =
        raster_gradient_region(&mut TextEngine::default(), &draw, bounds, [10., 10.])
    else {
        panic!("expected gradient image");
    };
    assert_eq!((image.width, image.height), (2, 1));
    assert_eq!(image.pixels, [64, 64, 64, 255, 191, 191, 191, 255]);
    if let Draw::GradientFill { clip_path, .. } = &mut draw {
        use crate::model::PathCommand::{Close, Line, Move};
        *clip_path = Some(vec![
            Move([0.1, 0.]),
            Line([0.3, 0.]),
            Line([0.3, 0.1]),
            Line([0.1, 0.1]),
            Close,
        ]);
    }
    let Some(Draw::Image { x, image, .. }) =
        raster_gradient_region(&mut TextEngine::default(), &draw, bounds, [10., 10.])
    else {
        panic!("expected clipped gradient image");
    };
    assert_eq!(x, 0.1);
    assert_eq!(image.pixels, [170, 170, 170, 255]);
}

#[test]
fn pdf_ignores_transparent_margins_but_keeps_interpolation_fringe() {
    let draw = |x, red| {
        let mut pixels = vec![0; 32];
        pixels[28..32].copy_from_slice(&[red, 0, 0, 255]);
        Draw::Image {
            x,
            y: 0.,
            w: 8.,
            h: 1.,
            rotation: 0.,
            image: std::sync::Arc::new(crate::pictures::RasterImage {
                width: 8,
                height: 1,
                pixels,
            }),
        }
    };
    let visible = draw(-2.75, 142);
    let mut repeated = visible.clone();
    if let Draw::Image { x, .. } = &mut repeated {
        *x = -3.;
    }
    let page = Page {
        width: 4.,
        height: 1.,
        label: String::new(),
        draws: vec![draw(0., 71), visible, repeated],
    };
    let path = std::env::temp_dir().join(format!(
        "wxele-pdf-transparent-margins-{}.pdf",
        std::process::id()
    ));
    export(&[page], &mut TextEngine::default(), &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let pdf = String::from_utf8_lossy(&bytes);
    assert_eq!(pdf.matches("/Subtype /Image").count(), 2);
    assert_eq!(pdf.matches("/Width 2\n").count(), 2);
    assert!(pdf.contains("3.25 0 cm"));
    assert!(pdf.contains("3 0 cm"));
    assert!(bytes.windows(3).any(|sample| sample == [142, 0, 0]));
    assert!(!bytes.windows(3).any(|sample| sample == [71, 0, 0]));
}

#[test]
fn pdf_keeps_only_pictures_that_intersect_the_page_and_active_clips() {
    let draw = |x, y, color: u8| Draw::Image {
        x,
        y,
        w: 2.,
        h: 2.,
        rotation: 0.,
        image: std::sync::Arc::new(crate::pictures::RasterImage {
            width: 1,
            height: 1,
            pixels: vec![color, 0, 0, 255],
        }),
    };
    let page = Page {
        width: 10.,
        height: 10.,
        label: String::new(),
        draws: vec![
            draw(10., 2., 10),
            Draw::ClipPolygon([[5., 0.], [10., 5.], [5., 10.], [0., 5.]]),
            Draw::Clip {
                x: 0.,
                y: 0.,
                w: 8.,
                h: 8.,
            },
            draw(0., 0., 20),
            draw(2., 2., 30),
            Draw::EndClip,
            Draw::EndClip,
            draw(0., 0., 40),
        ],
    };
    let path = std::env::temp_dir().join(format!(
        "wxele-pdf-clipped-pictures-{}.pdf",
        std::process::id()
    ));
    export(&[page], &mut TextEngine::default(), &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&bytes)
            .matches("/Subtype /Image")
            .count(),
        2
    );
    for color in [30, 40] {
        assert!(bytes.windows(3).any(|sample| sample == [color, 0, 0]));
    }
}

#[test]
fn pdf_omits_invisible_picture_resources() {
    let draw = |corners, pixel, width| Draw::AffineImage {
        corners,
        image: std::sync::Arc::new(crate::pictures::RasterImage {
            width,
            height: 1,
            pixels: pixel,
        }),
    };
    let square = [[0., 0.], [10., 0.], [0., 10.]];
    let page = Page {
        width: 10.,
        height: 10.,
        label: String::new(),
        draws: vec![
            draw(square, vec![255, 0, 0, 0], 1),
            draw(square, vec![], 0),
            draw([[0., 0.], [10., 0.], [5., 0.]], vec![255, 0, 0, 255], 1),
        ],
    };
    let path = std::env::temp_dir().join(format!(
        "wxele-pdf-invisible-pictures-{}.pdf",
        std::process::id()
    ));
    export(&[page], &mut TextEngine::default(), &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("/Subtype /Image"));
}

#[test]
fn pdf_transparent_picture_uses_premultiplied_color_and_matching_matte() {
    let image = std::sync::Arc::new(crate::pictures::RasterImage {
        width: 2,
        height: 1,
        pixels: vec![250, 100, 200, 128, 0, 0, 255, 0],
    });
    let color = Page {
        width: 20.,
        height: 10.,
        label: String::new(),
        draws: vec![Draw::Image {
            x: 0.,
            y: 0.,
            w: 20.,
            h: 10.,
            rotation: 0.,
            image,
        }],
    };
    let mut gray = color.clone();
    gray.draws.insert(0, Draw::Grayscale);
    let path = std::env::temp_dir().join(format!(
        "wxele-pdf-picture-matte-{}.pdf",
        std::process::id()
    ));
    export(&[color, gray], &mut TextEngine::default(), &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let pdf = String::from_utf8_lossy(&bytes);
    assert!(pdf.contains("/Matte [0 0 0]"));
    assert!(pdf.contains("/Matte [0]"));
    assert!(
        bytes
            .windows(6)
            .any(|sample| sample == [125, 50, 100, 0, 0, 0])
    );
}

#[test]
fn pdf_gradient_preserves_coincident_final_color() {
    let draw = Draw::GradientFill {
        bounds: [0., 0., 40., 10.],
        geometry: GradientGeometry::Linear([[0., 0.], [20., 0.]]),
        stops: vec![
            (0, [255; 4]),
            (100_000, [255; 4]),
            (100_000, [0, 0, 0, 255]),
            (100_000, [0, 0, 0, 255]),
        ],
        clip_path: None,
    };
    let page = Page {
        width: 40.,
        height: 10.,
        label: String::new(),
        draws: vec![draw],
    };
    let path = std::env::temp_dir().join(format!(
        "wxele-pdf-gradient-endpoint-{}.pdf",
        std::process::id()
    ));
    export(&[page.clone(), page], &mut TextEngine::default(), &path).unwrap();
    let pdf = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&pdf)
            .matches("/Subtype /Image")
            .count(),
        1
    );
}

#[test]
fn black_white_pdf_preserves_endpoint_jump_created_by_conversion() {
    let page = Page {
        width: 40.,
        height: 10.,
        label: String::new(),
        draws: vec![
            Draw::BlackWhite,
            Draw::GradientFill {
                bounds: [0., 0., 40., 10.],
                geometry: GradientGeometry::Linear([[0., 0.], [20., 0.]]),
                stops: vec![
                    (0, [0, 0, 0, 255]),
                    (99_999, [0, 0, 0, 255]),
                    (100_000, [128, 128, 128, 255]),
                ],
                clip_path: None,
            },
        ],
    };
    let path = std::env::temp_dir().join(format!(
        "wxele-binary-gradient-endpoint-{}.pdf",
        std::process::id()
    ));
    export(&[page], &mut TextEngine::default(), &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let pdf = String::from_utf8_lossy(&bytes);
    assert!(pdf.contains("/Subtype /Image"));
    assert!(pdf.contains("/BitsPerComponent 1\n"));
}

#[test]
fn focus_gradient_pdf_raster_is_clipped_to_page() {
    let bounds = [-40., -10., 100., 70.];
    let draw = Draw::GradientFill {
        bounds,
        geometry: GradientGeometry::RadialWithFocus {
            center: [10., 25.],
            edges: [[60., 25.], [10., 60.]],
            scale: [0.3, 0.6],
        },
        stops: vec![(0, [255, 0, 0, 255]), (100_000, [0, 0, 0, 255])],
        clip_path: None,
    };
    let mut engine = TextEngine::default();
    let Some(Draw::Image {
        x, y, w, h, image, ..
    }) = raster_gradient_region(&mut engine, &draw, bounds, [50., 50.])
    else {
        panic!("expected clipped gradient image");
    };
    assert_eq!([x, y, w, h], [0., 0., 50., 50.]);
    assert_eq!((image.width, image.height), (200, 200));
    let center_pixel = (100 * image.width as usize + 40) * 4;
    assert_eq!(
        &image.pixels[center_pixel..center_pixel + 4],
        &[255, 0, 0, 255]
    );

    let mut draw = draw;
    if let Draw::GradientFill { stops, .. } = &mut draw {
        *stops = vec![(0, [255, 255, 0, 128]), (100_000, [0, 0, 0, 255])];
    }
    let path =
        std::env::temp_dir().join(format!("wxele-focus-monochrome-{}.pdf", std::process::id()));
    let page = Page {
        width: 50.,
        height: 50.,
        label: String::new(),
        draws: vec![Draw::BlackWhite, draw],
    };
    export(&[page], &mut engine, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let pdf = String::from_utf8_lossy(&bytes);
    assert!(pdf.contains("/ColorSpace /DeviceGray"));
    assert!(pdf.contains("/BitsPerComponent 1\n"));
    assert!(pdf.contains("/SMask "));
}

pub fn export(pages: &[Page], engine: &mut TextEngine, path: &Path) -> Result<usize> {
    export_borrowed(pages, engine, path)
}

fn alloc(counter: &mut i32) -> Ref {
    let r = Ref::new(*counter);
    *counter += 1;
    r
}

struct OutlineEntry<'a> {
    title: &'a str,
    page: Ref,
    level: u8,
    ancestor_limit: u8,
    destination: Option<[f32; 2]>,
}

fn write_outline(pdf: &mut Pdf, counter: &mut i32, entries: &[OutlineEntry<'_>]) -> Option<Ref> {
    if entries.is_empty() {
        return None;
    }
    let root = entries.len();
    let ids: Vec<_> = (0..=root).map(|_| alloc(counter)).collect();
    let mut groups = vec![Vec::new(); ids.len()];
    let mut ancestors: Vec<usize> = Vec::new();
    let mut parents = Vec::with_capacity(root);
    for (index, entry) in entries.iter().enumerate() {
        while ancestors
            .last()
            .is_some_and(|&ancestor| entries[ancestor].level >= entry.ancestor_limit)
        {
            ancestors.pop();
        }
        let parent = ancestors.last().copied().unwrap_or(root);
        groups[parent].push(index);
        parents.push(parent);
        ancestors.push(index);
    }
    let mut descendants = vec![0; ids.len()];
    for (index, &parent) in parents.iter().enumerate().rev() {
        descendants[parent] += descendants[index] + 1;
    }
    pdf.outline(ids[root])
        .first(ids[groups[root][0]])
        .last(ids[*groups[root].last().unwrap()])
        .count(descendants[root]);
    for (parent, siblings) in groups.iter().enumerate() {
        for (position, &index) in siblings.iter().enumerate() {
            let entry = &entries[index];
            let mut item = pdf.outline_item(ids[index]);
            item.title(TextStr(entry.title)).parent(ids[parent]);
            if position > 0 {
                item.prev(ids[siblings[position - 1]]);
            }
            if let Some(&next) = siblings.get(position + 1) {
                item.next(ids[next]);
            }
            if let [first, ..] = groups[index].as_slice() {
                item.first(ids[*first])
                    .last(ids[*groups[index].last().unwrap()])
                    .count(descendants[index]);
            }
            let destination = item.dest().page(entry.page);
            if let Some([left, top]) = entry.destination {
                destination.xyz(left, top, None);
            } else {
                destination.fit();
            }
        }
    }
    Some(ids[root])
}

/// Exports the requested physical pages in document order, returning page and raster counts.
pub fn export_page_range(
    pages: &[Page],
    engine: &mut TextEngine,
    path: &Path,
    range: &str,
) -> Result<(usize, usize)> {
    export_page_range_with_replacement(pages, engine, path, range, true)
}

pub(crate) fn export_page_range_with_replacement(
    pages: &[Page],
    engine: &mut TextEngine,
    path: &Path,
    range: &str,
    replace: bool,
) -> Result<(usize, usize)> {
    let ranges = crate::printing::page_ranges(range, pages.len())?;
    if ranges.is_empty() {
        return Ok((pages.len(), export_pdf(pages, engine, path, &[], None, replace)?));
    }
    let indices = crate::printing::plan::page_indices(pages.len(), &ranges)?;
    let selected: Vec<_> = indices.iter().map(|&index| &pages[index]).collect();
    let raster = export_pdf(&selected, engine, path, &indices, Some(pages), replace)?;
    Ok((selected.len(), raster))
}

pub(crate) fn export_borrowed(
    pages: &[impl std::borrow::Borrow<Page>],
    engine: &mut TextEngine,
    path: &Path,
) -> Result<usize> {
    export_with_labels(pages, engine, path, &[])
}

pub(crate) fn export_with_labels(
    pages: &[impl std::borrow::Borrow<Page>],
    engine: &mut TextEngine,
    path: &Path,
    original_indices: &[usize],
) -> Result<usize> {
    export_pdf(pages, engine, path, original_indices, None, true)
}

fn export_pdf(
    pages: &[impl std::borrow::Borrow<Page>],
    engine: &mut TextEngine,
    path: &Path,
    original_indices: &[usize],
    original_pages: Option<&[Page]>,
    replace: bool,
) -> Result<usize> {
    if !original_indices.is_empty()
        && (original_indices.len() != pages.len()
            || !original_indices.windows(2).all(|pair| pair[0] < pair[1])
            || original_indices
                .last()
                .is_some_and(|&last| last >= i32::MAX as usize))
    {
        return Err("PDF の元ページ番号が不正です".into());
    }
    if pages.is_empty() || pages.len() > i32::MAX as usize {
        return Err("PDF のページ数が不正です".into());
    }
    for (index, page) in pages.iter().enumerate() {
        let page = page.borrow();
        if !crate::paper::valid([page.width, page.height]) {
            let source_page = original_indices.get(index).copied().unwrap_or(index) + 1;
            return Err(format!("PDF の{source_page}ページ目の用紙寸法が不正です"));
        }
    }
    let mut pdf = Pdf::new();
    let mut counter = 3;
    let mut fonts: HashMap<fontdb::ID, Font> = HashMap::new();
    let mut glyphs: BTreeMap<fontdb::ID, GlyphUses> = BTreeMap::new();
    for page in pages {
        let page = page.borrow();
        for draw in &page.draws {
            if let Draw::Glyph(g) = draw {
                if raster_unicode(g) {
                    continue;
                }
                glyphs
                    .entry(g.font)
                    .or_default()
                    .entry(g.id)
                    .or_default()
                    .insert((g.unicode.clone(), logical_width(g)));
            }
        }
    }
    for (fid, used) in &glyphs {
        let Some((data, index)) = engine
            .fonts
            .db()
            .with_face_data(*fid, |b, i| (b.to_vec(), i))
        else {
            continue;
        };
        let face = ttf_parser::Face::parse(&data, index).map_err(|e| e.to_string())?;
        // Variable and color font glyphs use the common raster path rather than embedding incomplete outlines.
        if face.is_variable()
            || [b"COLR", b"CBDT", b"sbix", b"SVG "].iter().any(|tag| {
                face.raw_face()
                    .table(ttf_parser::Tag::from_bytes(tag))
                    .is_some()
            })
        {
            continue;
        }
        // Respect OS/2 restricted and bitmap-only embedding flags.
        let restricted = face
            .raw_face()
            .table(ttf_parser::Tag::from_bytes(b"OS/2"))
            .and_then(|t| t.get(8..10))
            .is_some_and(|b| u16::from_be_bytes([b[0], b[1]]) & 0x0302 != 0);
        if restricted {
            continue;
        }
        let mut map = subsetter::GlyphRemapper::new();
        for id in used.keys() {
            map.remap(*id);
        }
        let Ok(subset) = subsetter::subset(&data, index, &map) else {
            continue;
        };
        let cff = subset.starts_with(b"OTTO");
        let id = alloc(&mut counter);
        let cid = alloc(&mut counter);
        let desc = alloc(&mut counter);
        let file = alloc(&mut counter);
        let cmap = alloc(&mut counter);
        let font_name = format!("WXELEA+Font{}", id.get()).into_bytes();
        {
            let unit = 1000. / face.units_per_em() as f32;
            let bb = face.global_bounding_box();
            let mut d = pdf.font_descriptor(desc);
            d.name(Name(&font_name))
                .flags(FontFlags::SYMBOLIC)
                .bbox(Rect::new(
                    bb.x_min as f32 * unit,
                    bb.y_min as f32 * unit,
                    bb.x_max as f32 * unit,
                    bb.y_max as f32 * unit,
                ))
                .italic_angle(face.italic_angle())
                .ascent(face.ascender() as f32 * unit)
                .descent(face.descender() as f32 * unit)
                .cap_height(face.capital_height().unwrap_or(face.ascender()) as f32 * unit)
                .stem_v(80.);
            if cff {
                d.font_file3(file);
            } else {
                d.font_file2(file);
            }
        }
        {
            let compressed = compress_stream(&subset)?;
            let mut stream = pdf.stream(file, compressed.as_deref().unwrap_or(&subset));
            if compressed.is_some() {
                stream.filter(Filter::FlateDecode);
            }
            if cff {
                stream.pair(Name(b"Subtype"), Name(b"OpenType"));
            } else {
                stream.pair(Name(b"Length1"), subset.len() as i32);
            }
        }
        // Aliases share font data/descriptor, with distinct widths and Unicode
        // maps when the same glyph represents different source clusters.
        // Identity-H remains usable for both TrueType and CFF readers.
        let count = used
            .values()
            .map(|choices| choices.iter().filter(|(s, _)| !s.is_empty()).count())
            .max()
            .unwrap_or(0);
        let mut variants = Vec::new();
        let mut lookup = ContextLookup::new();
        for variant in 0..count {
            let alias = if variant == 0 {
                id
            } else {
                alloc(&mut counter)
            };
            let cmap = if variant == 0 {
                cmap
            } else {
                alloc(&mut counter)
            };
            let cid = if variant == 0 {
                cid
            } else {
                alloc(&mut counter)
            };
            let pairs = used
                .iter()
                .filter_map(|(old, choices)| {
                    choices
                        .iter()
                        .filter(|(s, _)| !s.is_empty())
                        .nth(variant)
                        .map(|s| (old, s))
                })
                .collect::<Vec<_>>();
            {
                let mut c = pdf.cid_font(cid);
                c.subtype(if cff {
                    CidFontType::Type0
                } else {
                    CidFontType::Type2
                })
                .base_font(Name(&font_name))
                .system_info(SystemInfo {
                    registry: Str(b"Adobe"),
                    ordering: Str(b"Identity"),
                    supplement: 0,
                })
                .font_descriptor(desc)
                .default_width(1000.);
                if !cff {
                    c.cid_to_gid_map_predefined(Name(b"Identity"));
                }
                let mut widths = c.widths();
                for (old, (_, width)) in &pairs {
                    widths.consecutive(map.get(**old).unwrap(), [f32::from_bits(*width)]);
                }
            }
            pdf.type0_font(alias)
                .base_font(Name(&font_name))
                .encoding_predefined(Name(b"Identity-H"))
                .descendant_font(cid)
                .to_unicode(cmap);
            let mut cm = format!(
                "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /WxeleUnicode{} def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
                alias.get()
            );
            for chunk in pairs.chunks(100) {
                cm.push_str(&format!("{} beginbfchar\n", chunk.len()));
                for (old, (s, _)) in chunk {
                    let text = s
                        .encode_utf16()
                        .map(|u| format!("{u:04X}"))
                        .collect::<String>();
                    cm.push_str(&format!("<{:04X}> <{}>\n", map.get(**old).unwrap(), text));
                }
                cm.push_str("endbfchar\n");
            }
            cm.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
            pdf.stream(cmap, cm.as_bytes());
            for (old, (s, width)) in pairs {
                lookup
                    .entry((*old, *width))
                    .or_default()
                    .insert(s.clone(), variant);
            }
            variants.push((alias, format!("F{}", alias.get()).into_bytes()));
        }
        fonts.insert(
            *fid,
            Font {
                variants,
                lookup,
                map,
            },
        );
    }
    // Color/variable/restricted fonts need raster glyphs, not raster pages.
    // Keep the original draw order and clipping; ordinary text and paths stay vector.
    let mut gray_images = crate::print_color::GrayImages::new();
    let mut prepared = Vec::with_capacity(pages.len());
    let mut semantic_pages = Vec::with_capacity(pages.len());
    let mut raster_glyphs = Vec::new();
    let mut shared_images =
        HashMap::<(bool, bool, u64), Vec<std::sync::Arc<crate::pictures::RasterImage>>>::new();
    let mut image_hashes = HashMap::new();
    let mut image_visible_regions = HashMap::new();
    let mut cropped_images = HashMap::new();
    for page in pages {
        let page = page.borrow();
        let monochrome = crate::print_color::is_grayscale(page);
        let binary = crate::print_color::is_black_white(page);
        let mut draws = Vec::with_capacity(page.draws.len());
        let mut semantic = BTreeMap::<usize, usize>::new();
        // Empty combining glyphs paint at their original coordinates, but
        // must not move the text cursor away from the next source carrier.
        let mut next_carriers = vec![None; page.draws.len()];
        let mut next = None;
        for (i, draw) in page.draws.iter().enumerate().rev() {
            next_carriers[i] = next;
            match draw {
                Draw::Glyph(g) if !g.unicode.is_empty() => next = Some(g),
                Draw::Clip { .. } | Draw::ClipPolygon(_) | Draw::EndClip => next = None,
                _ => {}
            }
        }
        let mut previous = None;
        let rectangle = |x, y, w, h| [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
        let page_clip = rectangle(0., 0., page.width, page.height);
        let mut clips = Vec::new();
        for (draw_index, draw) in page.draws.iter().enumerate() {
            match draw {
                Draw::Clip { x, y, w, h } => clips.push(rectangle(*x, *y, *w, *h)),
                Draw::ClipPolygon(points) => clips.push(*points),
                Draw::EndClip => {
                    clips.pop();
                }
                _ => {}
            }
            let origin = if let Draw::Glyph(g) = draw {
                let origin = raster_text_origin(g, next_carriers[draw_index], previous);
                if !g.unicode.is_empty() {
                    previous = Some(g);
                }
                Some(origin)
            } else {
                if matches!(
                    draw,
                    Draw::Clip { .. } | Draw::ClipPolygon(_) | Draw::EndClip
                ) {
                    previous = None;
                }
                None
            };
            let (replacement, raster) = match draw {
                Draw::GradientFill {
                    geometry:
                        GradientGeometry::RadialWithFocus { .. } | GradientGeometry::Rectangular { .. },
                    bounds,
                    ..
                } => (
                    raster_gradient_region(engine, draw, *bounds, [page.width, page.height]),
                    false,
                ),
                Draw::Glyph(g) if !fonts.contains_key(&g.font) || raster_unicode(g) => {
                    (engine.glyph_image(g, 4.), true)
                }
                Draw::Glyph(g) if g.unicode.is_empty() => match if g.outline {
                    glyph_outline::stroked(engine, g)
                } else {
                    glyph_outline::outline(engine, g)
                } {
                    Some(outline) => (Some(outline), false),
                    None => (engine.glyph_image(g, 4.), true),
                },
                _ => (Some(draw.clone()), false),
            };
            let source_picture = matches!(draw, Draw::Image { .. } | Draw::AffineImage { .. });
            let mut replacement = replacement
                .filter(|draw| {
                    let (Draw::Image { image, .. } | Draw::AffineImage { image, .. }) = draw else {
                        return true;
                    };
                    if image.width == 0
                        || image.height == 0
                        || matches!(draw, Draw::Image { w, h, .. } if *w <= 0. || *h <= 0.)
                        || u64::from(image.width) * u64::from(image.height)
                            != (image.pixels.len() / 4) as u64
                        || !image.pixels.len().is_multiple_of(4)
                    {
                        return false;
                    }
                    let [[x, y], [rx, ry], [bx, by]] = draw.image_corners();
                    let determinant = (rx - x) * (by - y) - (bx - x) * (ry - y);
                    determinant.is_finite()
                        && determinant != 0.
                        && crate::layout::clip_shape_paint_polygon(
                            [[x, y], [rx, ry], [rx + bx - x, ry + by - y], [bx, by]],
                            std::iter::once(&page_clip).chain(&clips),
                        )
                        .is_some()
                        && {
                            let region = if source_picture {
                                *image_visible_regions
                                    .entry(Arc::as_ptr(image))
                                    .or_insert_with(|| {
                                        crate::layout::picture_visible_rectangle(image)
                                    })
                            } else {
                                crate::layout::picture_visible_rectangle(image)
                            };
                            region.is_some_and(|region| {
                                crate::layout::clip_shape_paint_polygon(
                                    crate::layout::image_region_corners(draw, region),
                                    std::iter::once(&page_clip).chain(&clips),
                                )
                                .is_some()
                            })
                        }
                })
                .map(|mut replacement| {
                    if let Draw::Image { image, .. } | Draw::AffineImage { image, .. } = draw
                        && let Some(region) = image_visible_regions[&Arc::as_ptr(image)]
                        && let Some((region, cropped)) = cropped_images
                            .entry(Arc::as_ptr(image))
                            .or_insert_with(|| trim_picture_border(image, region))
                    {
                        let [origin, right, _, bottom] =
                            crate::layout::image_region_corners(&replacement, *region);
                        replacement = Draw::AffineImage {
                            corners: [origin, right, bottom],
                            image: Arc::clone(cropped),
                        };
                    }
                    if monochrome {
                        crate::print_color::monochrome_draw(replacement, &mut gray_images, binary)
                    } else {
                        replacement
                    }
                });
            if let Some(draw @ Draw::GradientFill { bounds, stops, .. }) = &replacement
                && gradient_has_endpoint_jump(stops)
            {
                // Detect endpoint jumps after color conversion, which can
                // create a new jump or make two colors indistinguishable.
                replacement =
                    raster_gradient_region(engine, draw, *bounds, [page.width, page.height]).map(
                        |image| {
                            if monochrome {
                                crate::print_color::monochrome_draw(image, &mut gray_images, binary)
                            } else {
                                image
                            }
                        },
                    );
            }
            if let Some(Draw::Image { image, .. } | Draw::AffineImage { image, .. }) =
                &mut replacement
            {
                // Raster glyphs and gradients can produce transient buffers.
                let hash_pixels = || {
                    use std::hash::{DefaultHasher, Hash, Hasher};
                    let mut hash = DefaultHasher::new();
                    (image.width, image.height, &image.pixels).hash(&mut hash);
                    hash.finish()
                };
                let hash = if raster
                    || matches!(draw, Draw::GradientFill { .. } | Draw::GradientRect { .. })
                {
                    hash_pixels()
                } else {
                    *image_hashes
                        .entry(std::sync::Arc::as_ptr(image) as usize)
                        .or_insert_with(hash_pixels)
                };
                let candidates = shared_images.entry((monochrome, binary, hash)).or_default();
                if let Some(shared) = candidates.iter().find(|other| {
                    std::sync::Arc::ptr_eq(other, image)
                        || ((other.width, other.height) == (image.width, image.height)
                            && other.pixels == image.pixels)
                }) {
                    *image = shared.clone();
                } else {
                    candidates.push(image.clone());
                }
            }
            if raster {
                let Draw::Glyph(g) = draw else { unreachable!() };
                semantic.insert(draws.len(), raster_glyphs.len());
                raster_glyphs.push(raster_text::RasterGlyph {
                    glyph: g.clone(),
                    text_origin: origin.unwrap(),
                    image: replacement,
                });
                // Keep the source glyph/order; emission substitutes the Type 3 glyph.
                draws.push(draw.clone());
            } else if let Some(draw) = replacement {
                draws.push(draw);
            }
        }
        prepared.push(Page {
            width: page.width,
            height: page.height,
            label: page.label.clone(),
            draws,
        });
        semantic_pages.push(semantic);
    }
    let pages = prepared.as_slice();
    let gray_image_modes: HashMap<_, _> = gray_images
        .iter()
        .map(|((_, binary), (_, gray))| (std::sync::Arc::as_ptr(gray) as usize, *binary))
        .collect();
    let mut page_ids = vec![];
    let mut images = HashMap::new();
    let mut image_masks = HashMap::new();
    for draw in pages
        .iter()
        .flat_map(|p| &p.draws)
        .chain(raster_glyphs.iter().filter_map(|r| r.image.as_ref()))
    {
        if let Draw::Image { image, .. } | Draw::AffineImage { image, .. } = draw {
            let key = std::sync::Arc::as_ptr(image) as usize;
            if images.contains_key(&key) {
                continue;
            }
            let id = alloc(&mut counter);
            let grayscale = gray_image_modes.contains_key(&key);
            let binary = gray_image_modes.get(&key) == Some(&true) && image.width > 0;
            let components = if grayscale { 1 } else { 3 };
            let transparent = image.pixels.chunks_exact(4).any(|pixel| pixel[3] != 255);
            let samples = if binary {
                // PDF stores each image row in whole bytes, high bit first.
                image
                    .pixels
                    .chunks_exact(image.width as usize * 4)
                    .flat_map(|row| {
                        row.chunks(8 * 4).map(|group| {
                            group
                                .chunks_exact(4)
                                .enumerate()
                                .fold(0, |byte, (bit, pixel)| {
                                    byte | ((pixel[0] >> 7) << (7 - bit))
                                })
                        })
                    })
                    .collect::<Vec<_>>()
            } else {
                image
                    .pixels
                    .chunks_exact(4)
                    .flat_map(|pixel| {
                        let alpha = u16::from(pixel[3]);
                        pixel[..components].iter().map(move |&channel| {
                            if transparent {
                                ((u16::from(channel) * alpha + 127) / 255) as u8
                            } else {
                                channel
                            }
                        })
                    })
                    .collect()
            };
            let mask = if transparent {
                let alpha = image
                    .pixels
                    .chunks_exact(4)
                    .map(|p| p[3])
                    .collect::<Vec<_>>();
                let mask_key = (image.width, image.height, binary, components, alpha);
                match image_masks.entry(mask_key) {
                    std::collections::hash_map::Entry::Occupied(entry) => Some(*entry.get()),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let mask = alloc(&mut counter);
                        let alpha = &entry.key().4;
                        let compressed = compress_stream(alpha)?;
                        let mut object =
                            pdf.image_xobject(mask, compressed.as_deref().unwrap_or(alpha));
                        if compressed.is_some() {
                            object.filter(Filter::FlateDecode);
                        }
                        object
                            .width(image.width as i32)
                            .height(image.height as i32)
                            .bits_per_component(8)
                            .interpolate(!binary)
                            .color_space()
                            .device_gray();
                        if !binary {
                            // Match preview interpolation in premultiplied color.
                            object.matte([0.; 3].into_iter().take(components));
                        }
                        drop(object);
                        entry.insert(mask);
                        Some(mask)
                    }
                }
            } else {
                None
            };
            let compressed = compress_stream(&samples)?;
            let mut object = pdf.image_xobject(id, compressed.as_deref().unwrap_or(&samples));
            if compressed.is_some() {
                object.filter(Filter::FlateDecode);
            }
            object
                .width(image.width as i32)
                .height(image.height as i32)
                .bits_per_component(if binary { 1 } else { 8 })
                .interpolate(!binary);
            if let Some(mask) = mask {
                object.s_mask(mask);
            }
            if grayscale {
                object.color_space().device_gray();
            } else {
                object.color_space().device_rgb();
            }
            images.insert(key, (id, format!("Image{}", id.get()).into_bytes()));
        }
    }
    drop(image_masks);
    let semantic_fonts = raster_text::Fonts::build(&mut pdf, &mut counter, &raster_glyphs, &images);
    let mut alphas = HashMap::new();
    for page in pages {
        for draw in &page.draws {
            if let Draw::Path { fill, stroke, .. } = draw {
                let key = (
                    fill.map(|c| c[3]).unwrap_or(255),
                    stroke.as_ref().map(|s| s.color[3]).unwrap_or(255),
                );
                if alphas.contains_key(&key) {
                    continue;
                }
                let id = alloc(&mut counter);
                pdf.ext_graphics(id)
                    .non_stroking_alpha(key.0 as f32 / 255.)
                    .stroking_alpha(key.1 as f32 / 255.);
                alphas.insert(key, (id, format!("Opacity{}", id.get()).into_bytes()));
            }
        }
    }
    let mut gradients = HashMap::new();
    let mut gradient_shadings = [
        HashMap::new(),
        HashMap::new(),
        HashMap::new(),
        HashMap::new(),
    ];
    let shading_index = |monochrome, radial| usize::from(monochrome) * 2 + usize::from(radial);
    for (monochrome, draw) in pages.iter().flat_map(|page| {
        let monochrome = crate::print_color::is_grayscale(page);
        page.draws.iter().map(move |draw| (monochrome, draw))
    }) {
        if let Draw::GradientFill {
            stops, geometry, ..
        } = draw
            && stops.len() >= 2
            && !gradient_shadings[shading_index(monochrome, geometry.radial())].contains_key(stops)
        {
            let id = alloc(&mut counter);
            if monochrome {
                write_gradient_shading(
                    &mut pdf,
                    id,
                    stops,
                    Name(b"DeviceGray"),
                    geometry.radial(),
                    |color| [color[0] as f32 / 255.],
                );
            } else {
                write_gradient_shading(
                    &mut pdf,
                    id,
                    stops,
                    Name(b"DeviceRGB"),
                    geometry.radial(),
                    |[r, g, b, _]| [r, g, b].map(|c| c as f32 / 255.),
                );
            }
            let alpha = stops.iter().any(|(_, color)| color[3] != 255).then(|| {
                let alpha = alloc(&mut counter);
                write_gradient_shading(
                    &mut pdf,
                    alpha,
                    stops,
                    Name(b"DeviceGray"),
                    geometry.radial(),
                    |color| [color[3] as f32 / 255.],
                );
                alpha
            });
            gradient_shadings[shading_index(monochrome, geometry.radial())].insert(
                stops.clone(),
                (id, format!("Gradient{}", id.get()).into_bytes(), alpha),
            );
        }
        if let Draw::GradientRect { start, end, .. } = draw {
            let key = (monochrome, *start, *end);
            if gradients.contains_key(&key) {
                continue;
            }
            let id = alloc(&mut counter);
            let mut shading = pdf.indirect(id).dict();
            shading.pair(Name(b"ShadingType"), 2).pair(
                Name(b"ColorSpace"),
                Name(if monochrome {
                    b"DeviceGray"
                } else {
                    b"DeviceRGB"
                }),
            );
            shading
                .insert(Name(b"Coords"))
                .array()
                .items([0., 0., 1., 0.]);
            shading.insert(Name(b"Extend")).array().items([true, true]);
            let mut function = shading.insert(Name(b"Function")).dict();
            function.pair(Name(b"FunctionType"), 2).pair(Name(b"N"), 1);
            function.insert(Name(b"Domain")).array().items([0., 1.]);
            let components = if monochrome { 1 } else { 3 };
            for (key, color) in [(Name(b"C0"), start), (Name(b"C1"), end)] {
                function
                    .insert(key)
                    .array()
                    .items(color[..components].iter().map(|&c| c as f32 / 255.));
            }
            gradients.insert(key, (id, format!("Gradient{}", id.get()).into_bytes()));
        }
    }

    for (page_index, page) in pages.iter().enumerate() {
        let monochrome = crate::print_color::is_grayscale(page);
        let mut gradient_masks = BTreeMap::new();
        for (index, draw) in page.draws.iter().enumerate() {
            let Draw::GradientFill {
                geometry, stops, ..
            } = draw
            else {
                continue;
            };
            let Some((_, _, Some(shading))) =
                gradient_shadings[shading_index(monochrome, geometry.radial())].get(stops)
            else {
                continue;
            };
            let Some(matrix) = gradient_matrix(*geometry, page.height) else {
                continue;
            };
            let form_id = alloc(&mut counter);
            let state_id = alloc(&mut counter);
            let mut content = Content::new();
            content.transform(matrix).shading(Name(b"Opacity"));
            let bytes = content.finish();
            {
                let mut form = pdf.form_xobject(form_id, &bytes);
                form.bbox(Rect::new(0., 0., page.width, page.height));
                form.resources().shadings().pair(Name(b"Opacity"), *shading);
                let mut group = form.group();
                group
                    .transparency()
                    .isolated(true)
                    .color_space()
                    .device_gray();
            }
            pdf.ext_graphics(state_id)
                .soft_mask()
                .subtype(MaskType::Luminosity)
                .group(form_id);
            gradient_masks.insert(
                index,
                (
                    state_id,
                    format!("GradientMask{}", state_id.get()).into_bytes(),
                ),
            );
        }
        let pid = alloc(&mut counter);
        let content_id = alloc(&mut counter);
        page_ids.push(pid);
        {
            {
                let mut p = pdf.page(pid);
                p.parent(Ref::new(2))
                    .media_box(Rect::new(0., 0., page.width, page.height))
                    .contents(content_id);
                let mut resources = p.resources();
                {
                    let mut fs = resources.fonts();
                    let mut used = std::collections::BTreeSet::new();
                    for (index, draw) in page.draws.iter().enumerate() {
                        let Draw::Glyph(glyph) = draw else { continue };
                        let (id, name) =
                            if let Some(&index) = semantic_pages[page_index].get(&index) {
                                semantic_fonts.resource(index)
                            } else {
                                let font = &fonts[&glyph.font];
                                let variant = font.lookup[&(glyph.id, logical_width(glyph))]
                                    [glyph.unicode.as_str()];
                                &font.variants[variant]
                            };
                        if used.insert(id.get()) {
                            fs.pair(Name(name), *id);
                        }
                    }
                }
                let mut xs = resources.x_objects();
                let mut page_images = std::collections::BTreeSet::new();
                for draw in &page.draws {
                    if let Draw::Image { image, .. } | Draw::AffineImage { image, .. } = draw {
                        let (id, name) = &images[&(std::sync::Arc::as_ptr(image) as usize)];
                        if page_images.insert(id.get()) {
                            xs.pair(Name(name), *id);
                        }
                    }
                }
                drop(xs);
                let mut states = resources.ext_g_states();
                let mut page_alphas = std::collections::BTreeSet::new();
                for draw in &page.draws {
                    if let Draw::Path { fill, stroke, .. } = draw {
                        let key = (
                            fill.map_or(255, |color| color[3]),
                            stroke.as_ref().map_or(255, |stroke| stroke.color[3]),
                        );
                        let (id, name) = &alphas[&key];
                        if page_alphas.insert(id.get()) {
                            states.pair(Name(name), *id);
                        }
                    }
                }
                for (id, name) in gradient_masks.values() {
                    states.pair(Name(name), *id);
                }
                drop(states);
                let mut shadings = resources.shadings();
                let mut used = std::collections::BTreeSet::new();
                for draw in &page.draws {
                    let resource = match draw {
                        Draw::GradientRect { start, end, .. } => gradients
                            .get(&(monochrome, *start, *end))
                            .map(|(id, name)| (id, name)),
                        Draw::GradientFill {
                            stops, geometry, ..
                        } => gradient_shadings[shading_index(monochrome, geometry.radial())]
                            .get(stops)
                            .map(|(id, name, _)| (id, name)),
                        _ => None,
                    };
                    if let Some((id, name)) = resource
                        && used.insert(id.get())
                    {
                        shadings.pair(Name(name), *id);
                    }
                }
            }
            let mut c = Content::new();
            let fill_color = |content: &mut Content, color: [u8; 3]| {
                let [r, g, b] = color.map(|value| value as f32 / 255.);
                if monochrome {
                    content.set_fill_gray(r);
                } else {
                    content.set_fill_rgb(r, g, b);
                }
            };
            let stroke_color = |content: &mut Content, color: [u8; 3]| {
                let [r, g, b] = color.map(|value| value as f32 / 255.);
                if monochrome {
                    content.set_stroke_gray(r);
                } else {
                    content.set_stroke_rgb(r, g, b);
                }
            };
            for (draw_index, draw) in page.draws.iter().enumerate() {
                if let Some(index) = semantic_pages[page_index].get(&draw_index) {
                    semantic_fonts.emit(&mut c, *index, &raster_glyphs[*index], page.height);
                    continue;
                }
                match draw {
                    Draw::Path {
                        commands,
                        fill,
                        stroke,
                    } => {
                        let key = (
                            fill.map(|c| c[3]).unwrap_or(255),
                            stroke.as_ref().map(|s| s.color[3]).unwrap_or(255),
                        );
                        c.save_state().set_parameters(Name(&alphas[&key].1));
                        if let Some([r, g, b, _]) = *fill {
                            fill_color(&mut c, [r, g, b]);
                        }
                        if let Some(s) = stroke {
                            let [r, g, b, _] = s.color;
                            stroke_color(&mut c, [r, g, b]);
                            c.set_line_width(s.width);
                            if crate::layout::raster_stroke(s).dash.is_some() {
                                let period: f32 = s.dash.iter().sum();
                                let phase = s.style.dash_offset.unwrap_or(0.).rem_euclid(period);
                                c.set_dash_pattern(
                                    s.dash.iter().copied(),
                                    if phase < period { phase } else { 0. },
                                );
                            } else {
                                c.set_dash_pattern([], 0.);
                            }
                            if let Some(cap) = s.style.cap {
                                c.set_line_cap(match cap {
                                    StrokeCap::Flat => LineCapStyle::ButtCap,
                                    StrokeCap::Round => LineCapStyle::RoundCap,
                                    StrokeCap::Square => LineCapStyle::ProjectingSquareCap,
                                });
                            }
                            if let Some(join) = s.style.join {
                                c.set_line_join(match join {
                                    StrokeJoin::Miter => LineJoinStyle::MiterJoin,
                                    StrokeJoin::Round => LineJoinStyle::RoundJoin,
                                    StrokeJoin::Bevel => LineJoinStyle::BevelJoin,
                                });
                            }
                            if let Some(limit) = s.style.miter_limit {
                                c.set_miter_limit(limit);
                            }
                        }
                        append_pdf_path(&mut c, commands, page.height);
                        match (fill.is_some(), stroke.is_some()) {
                            (true, true) => {
                                c.fill_nonzero_and_stroke();
                            }
                            (true, false) => {
                                c.fill_nonzero();
                            }
                            (false, true) => {
                                c.stroke();
                            }
                            _ => {
                                c.end_path();
                            }
                        }
                        c.restore_state();
                    }
                    Draw::Image { image, .. } | Draw::AffineImage { image, .. } => {
                        let (_, name) = &images[&(std::sync::Arc::as_ptr(image) as usize)];
                        let [[x, y], [rx, ry], [bx, by]] = draw.image_corners();
                        c.save_state()
                            .transform([rx - x, y - ry, x - bx, by - y, bx, page.height - by])
                            .x_object(Name(name))
                            .restore_state();
                    }
                    Draw::Clip { x, y, w, h } => {
                        c.save_state()
                            .rect(*x, page.height - y - h, *w, *h)
                            .clip_nonzero()
                            .end_path();
                    }
                    Draw::ClipPolygon(points) => {
                        c.save_state()
                            .move_to(points[0][0], page.height - points[0][1]);
                        for [x, y] in &points[1..] {
                            c.line_to(*x, page.height - y);
                        }
                        c.close_path().clip_nonzero().end_path();
                    }
                    Draw::Grayscale
                    | Draw::BlackWhite
                    | Draw::SheetPrintCopies(_)
                    | Draw::PrintResolution(_)
                    | Draw::PrintPaper(_)
                    | Draw::PrintPaperSource(_)
                    | Draw::OutlineHeading { .. }
                    | Draw::PrintDuplex(_)
                    | Draw::DraftPrintQuality => {}
                    Draw::EndClip => {
                        c.restore_state();
                    }
                    Draw::Glyph(g) => {
                        let f = &fonts[&g.font];
                        let variant = f.lookup[&(g.id, logical_width(g))][g.unicode.as_str()];
                        let cid = f.map.get(g.id).unwrap_or(0).to_be_bytes();
                        if g.outline {
                            c.save_state().set_line_width(g.outline_width());
                            stroke_color(&mut c, g.color);
                        } else {
                            fill_color(&mut c, g.color);
                        }
                        c.begin_text();
                        if g.outline {
                            c.set_text_rendering_mode(TextRenderingMode::Stroke);
                        }
                        c.set_font(Name(&f.variants[variant].1), g.size)
                            .set_text_matrix(glyph_matrix(g, page.height))
                            .show(Str(&cid))
                            .end_text();
                        if g.outline {
                            c.restore_state();
                        }
                    }
                    Draw::GradientRect {
                        x,
                        y,
                        w,
                        h,
                        start,
                        end,
                    } => {
                        if *w > 0. && *h > 0. {
                            let (_, name) = &gradients[&(monochrome, *start, *end)];
                            c.save_state()
                                .transform([*w, 0., 0., *h, *x, page.height - y - h])
                                .rect(0., 0., 1., 1.)
                                .clip_nonzero()
                                .end_path()
                                .shading(Name(name))
                                .restore_state();
                        }
                    }
                    Draw::GradientFill {
                        bounds: [x, y, w, h],
                        geometry,
                        stops,
                        clip_path,
                    } => {
                        if let Some((_, name, _)) = gradient_shadings
                            [shading_index(monochrome, geometry.radial())]
                        .get(stops)
                            && let Some(matrix) = gradient_matrix(*geometry, page.height)
                            && *w > 0.
                            && *h > 0.
                        {
                            c.save_state();
                            if let Some(commands) = clip_path {
                                append_pdf_path(&mut c, commands, page.height);
                            } else {
                                c.rect(*x, page.height - y - h, *w, *h);
                            }
                            c.clip_nonzero().end_path();
                            if let Some((_, mask)) = gradient_masks.get(&draw_index) {
                                c.set_parameters(Name(mask));
                            }
                            c.transform(matrix).shading(Name(name)).restore_state();
                        }
                    }
                    Draw::Rect { x, y, w, h, color } => {
                        fill_color(&mut c, *color);
                        c.rect(*x, page.height - y - h, *w, *h).fill_nonzero();
                    }
                    Draw::Line {
                        x,
                        y,
                        x2,
                        y2,
                        width,
                        color,
                    } => {
                        stroke_color(&mut c, *color);
                        c.set_line_width(*width)
                            .move_to(*x, page.height - y)
                            .line_to(*x2, page.height - y2)
                            .stroke();
                    }
                }
            }
            let content = c.finish();
            let compressed = compress_stream(&content)?;
            let mut stream = pdf.stream(content_id, compressed.as_deref().unwrap_or(&content));
            if compressed.is_some() {
                stream.filter(Filter::FlateDecode);
            }
        }
    }
    let mut labels = Vec::new();
    if original_indices
        .iter()
        .copied()
        .ne(0..original_indices.len())
    {
        for (index, &original) in original_indices.iter().enumerate() {
            if index == 0 || original != original_indices[index - 1] + 1 {
                let reference = alloc(&mut counter);
                pdf.indirect(reference)
                    .start::<PageLabel>()
                    .style(NumberingStyle::Arabic)
                    .offset(original as i32 + 1);
                labels.push((index as i32, reference));
            }
        }
    }
    let mut outline_entries = Vec::new();
    let mut next_source_page = 0;
    let mut skipped_level = u8::MAX;
    for (index, (page, &target)) in pages.iter().zip(&page_ids).enumerate() {
        if let Some(original) = original_pages {
            let source = original_indices[index];
            for draw in original[next_source_page..source]
                .iter()
                .flat_map(|page| &page.draws)
            {
                if let Draw::OutlineHeading { level, .. } = draw {
                    skipped_level = skipped_level.min(*level);
                }
            }
            next_source_page = source + 1;
        }
        for draw in &page.draws {
            if let Draw::OutlineHeading {
                title,
                level,
                position: [x, y],
            } = draw
            {
                outline_entries.push(OutlineEntry {
                    title,
                    page: target,
                    level: *level,
                    ancestor_limit: (*level).min(skipped_level),
                    destination: Some([
                        x.clamp(0., page.width),
                        page.height - y.clamp(0., page.height),
                    ]),
                });
                skipped_level = u8::MAX;
            }
        }
    }
    if outline_entries.is_empty() {
        let mut previous = "";
        for (page, &target) in pages.iter().zip(&page_ids) {
            let label = page.label.as_str();
            if !label.trim().is_empty() && label != previous {
                outline_entries.push(OutlineEntry {
                    title: label,
                    page: target,
                    level: 0,
                    ancestor_limit: 0,
                    destination: None,
                });
            }
            previous = label;
        }
        if outline_entries.len() == 1 {
            outline_entries.clear();
        }
    }
    let outline = write_outline(&mut pdf, &mut counter, &outline_entries);
    let mut catalog = pdf.catalog(Ref::new(1));
    catalog.pages(Ref::new(2));
    if let Some(outline) = outline {
        catalog.outlines(outline);
    }
    if !labels.is_empty() {
        let mut tree = catalog.page_labels();
        let mut numbers = tree.nums();
        for (index, reference) in labels {
            numbers.insert(index, reference);
        }
    }
    drop(catalog);
    pdf.pages(Ref::new(2))
        .kids(page_ids)
        .count(pages.len() as i32);
    crate::formats::atomic_write_with_replacement(path, &pdf.finish(), replace)?;
    Ok(0)
}
