//! Self-authored Type 3 charprocs paint raster glyphs and carry their Unicode.
//! No outlines or font programs from the original face are embedded here.
use super::{glyph_matrix, logical_width};
use crate::layout::{Draw, Glyph};
use pdf_writer::{Content, Name, Pdf, Rect, Ref, Str, types::FontFlags};
use std::collections::{BTreeMap, HashMap};
pub(super) struct RasterGlyph {
    pub glyph: Glyph,
    pub text_origin: [f32; 2],
    pub image: Option<Draw>,
}

fn image_placement(raster: &RasterGlyph) -> Option<(usize, [f32; 6])> {
    let Some(Draw::Image {
        x, y, w, h, image, ..
    }) = &raster.image
    else {
        return None;
    };
    // The bitmap already includes the glyph transform. Undo the text
    // matrix so the bitmap retains its original physical coordinates.
    let matrix = text_matrix(raster, 0.);
    let unit = 1000. / raster.glyph.size;
    let (e, f) = ((x - matrix[4]) * unit, (-matrix[5] - y - h) * unit);
    Some((
        std::sync::Arc::as_ptr(image) as usize,
        bitmap_matrix(matrix, [w * unit, h * unit, e, f]),
    ))
}

pub(super) struct Fonts {
    variants: Vec<(Ref, Vec<u8>)>,
    lookup: Vec<(usize, u8)>,
}
impl Fonts {
    pub fn build(
        pdf: &mut Pdf,
        counter: &mut i32,
        glyphs: &[RasterGlyph],
        images: &HashMap<usize, (Ref, Vec<u8>)>,
    ) -> Self {
        fn alloc(counter: &mut i32) -> Ref {
            let id = Ref::new(*counter);
            *counter += 1;
            id
        }
        // Use homogeneous advance widths. Some readers consult Type 3's
        // MissingWidth for non-ASCII text even when ToUnicode is supplied;
        // grouping by the exact logical advance keeps those metrics correct.
        let mut groups = BTreeMap::<u32, Vec<usize>>::new();
        let mut codes = HashMap::new();
        let mut aliases = Vec::new();
        for (i, raster) in glyphs.iter().enumerate() {
            let width = logical_width(&raster.glyph);
            let placement =
                image_placement(raster).map(|(image, matrix)| (image, matrix.map(f32::to_bits)));
            let key = (raster.glyph.unicode.as_str(), width, placement);
            if let Some(&original) = codes.get(&key) {
                aliases.push((i, original));
                continue;
            }
            codes.insert(key, i);
            groups.entry(width).or_default().push(i);
        }
        let groups = groups
            .into_iter()
            .flat_map(|(width, indices)| {
                indices
                    .chunks(254)
                    .map(|part| (width, part.to_vec()))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let mut result = Self {
            variants: vec![],
            lookup: vec![(0, 0); glyphs.len()],
        };
        let mut shared_procs = HashMap::new();
        // Poppler estimates Type 3 text size from the width of `m`, or
        // from the first nonzero advance when `m` is missing. Reserve an
        // unused glyph with its expected width so wide emoji and narrow
        // combining marks do not distort reading-order geometry.
        let metric_width = 600.;
        let metric_proc = (!groups.is_empty()).then(|| {
            let id = alloc(counter);
            let mut content = Content::new();
            content.start_color_glyph(metric_width);
            pdf.stream(id, &content.finish());
            id
        });
        for (width, indices) in groups {
            let chunk = indices.iter().map(|i| &glyphs[*i]).collect::<Vec<_>>();
            let id = alloc(counter);
            let cmap = alloc(counter);
            let descriptor = alloc(counter);
            let names = (0..chunk.len())
                .map(|i| format!("g{}", i + 1).into_bytes())
                .collect::<Vec<_>>();
            let mut bounds = [0f32, -250., 1000., 1000.];
            let procs = chunk
                .iter()
                .map(|raster| {
                    let g = &raster.glyph;
                    let mut content = Content::new();
                    content.start_color_glyph(f32::from_bits(logical_width(g)));
                    if let Some((image, matrix)) = image_placement(raster) {
                        for [x, y] in [[0., 0.], [1., 0.], [0., 1.], [1., 1.]] {
                            let px = matrix[0] * x + matrix[2] * y + matrix[4];
                            let py = matrix[1] * x + matrix[3] * y + matrix[5];
                            bounds[0] = bounds[0].min(px);
                            bounds[1] = bounds[1].min(py);
                            bounds[2] = bounds[2].max(px);
                            bounds[3] = bounds[3].max(py);
                        }
                        let (_, name) = &images[&image];
                        content
                            .save_state()
                            .transform(matrix)
                            .x_object(Name(name))
                            .restore_state();
                    }
                    let bytes = content.finish().into_vec();
                    *shared_procs.entry(bytes).or_insert_with_key(|bytes| {
                        let id = alloc(counter);
                        pdf.stream(id, bytes);
                        id
                    })
                })
                .collect::<Vec<_>>();
            let resource = format!("RasterText{}", id.get()).into_bytes();
            {
                let mut desc = pdf.font_descriptor(descriptor);
                desc.name(Name(&resource))
                    .flags(FontFlags::SYMBOLIC | FontFlags::FIXED_PITCH)
                    .bbox(Rect::new(bounds[0], bounds[1], bounds[2], bounds[3]))
                    .ascent(bounds[3])
                    .descent(bounds[1])
                    .cap_height(bounds[3])
                    .stem_v(80.)
                    .missing_width(f32::from_bits(width))
                    .avg_width(f32::from_bits(width))
                    .max_width(f32::from_bits(width));
            }
            {
                let mut font = pdf.type3_font(id);
                font.name(Name(&resource))
                    .bbox(Rect::new(bounds[0], bounds[1], bounds[2], bounds[3]))
                    .matrix([0.001, 0., 0., 0.001, 0., 0.])
                    .first_char(1)
                    .last_char((chunk.len() + 1) as u8)
                    .widths(
                        std::iter::repeat_n(f32::from_bits(width), chunk.len())
                            .chain([metric_width]),
                    )
                    .font_descriptor(descriptor)
                    .to_unicode(cmap);
                {
                    let mut encoding = font.encoding_custom();
                    let mut differences = encoding.differences();
                    differences.consecutive(1, names.iter().map(|n| Name(n)).chain([Name(b"m")]));
                    if chunk.len() + 1 < usize::from(b'm') {
                        // Shadow the default encoding's second `m` name.
                        differences.consecutive(b'm', [Name(b".notdef")]);
                    }
                }
                {
                    let mut procedures = font.char_procs();
                    for (name, id) in names.iter().zip(procs) {
                        procedures.pair(Name(name), id);
                    }
                    procedures.pair(Name(b"m"), metric_proc.unwrap());
                }
                let mut resources = font.resources();
                let mut objects = resources.x_objects();
                let mut used_images = std::collections::BTreeSet::new();
                for r in &chunk {
                    if let Some(Draw::Image { image, .. }) = &r.image {
                        let (id, name) = &images[&(std::sync::Arc::as_ptr(image) as usize)];
                        if used_images.insert(id.get()) {
                            objects.pair(Name(name), *id);
                        }
                    }
                }
            }
            let mut mapping = format!(
                "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /WxeleRaster{} def\n/CMapType 2 def\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n",
                id.get()
            );
            for (offset, part) in chunk.chunks(100).enumerate() {
                mapping.push_str(&format!("{} beginbfchar\n", part.len()));
                for (i, raster) in part.iter().enumerate() {
                    let code = offset * 100 + i + 1;
                    // Non-carrier combining glyphs paint but add no text.
                    let unicode = raster
                        .glyph
                        .unicode
                        .encode_utf16()
                        .map(|u| format!("{u:04X}"))
                        .collect::<String>();
                    mapping.push_str(&format!("<{code:02X}> <{unicode}>\n"));
                }
                mapping.push_str("endbfchar\n");
            }
            mapping.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
            pdf.stream(cmap, mapping.as_bytes());
            let variant = result.variants.len();
            for (i, original) in indices.iter().enumerate() {
                result.lookup[*original] = (variant, (i + 1) as u8);
            }
            result.variants.push((id, resource));
        }
        for (alias, original) in aliases {
            result.lookup[alias] = result.lookup[original];
        }
        result
    }
    pub fn resource(&self, index: usize) -> &(Ref, Vec<u8>) {
        &self.variants[self.lookup[index].0]
    }

    pub fn emit(
        &self,
        content: &mut Content,
        index: usize,
        raster: &RasterGlyph,
        page_height: f32,
    ) {
        let (variant, code) = self.lookup[index];
        content
            .begin_text()
            .set_font(Name(&self.variants[variant].1), raster.glyph.size)
            .set_text_matrix(text_matrix(raster, page_height))
            .show(Str(&[code]))
            .end_text();
    }
}

fn text_matrix(raster: &RasterGlyph, height: f32) -> [f32; 6] {
    let mut matrix = glyph_matrix(&raster.glyph, height);
    matrix[4] = raster.text_origin[0];
    matrix[5] = height - raster.text_origin[1];
    matrix
}

fn bitmap_matrix([a, b, c, d, _, _]: [f32; 6], [w, h, x, y]: [f32; 4]) -> [f32; 6] {
    let det = a * d - b * c;
    [
        d * w / det,
        -b * w / det,
        -c * h / det,
        a * h / det,
        (d * x - c * y) / det,
        (a * y - b * x) / det,
    ]
}

#[cfg(test)]
mod tests {
    use super::bitmap_matrix;

    #[test]
    fn type3_bitmap_cancels_reflected_and_scaled_text_transforms() {
        for text @ [a, b, c, d, _, _] in [
            [-1., 0., 0., 1., 5., 6.],
            [-2., 0.5, 0.25, 1.5, 5., 6.],
            [1., 0.25, 0.5, 1.5, 5., 6.],
        ] {
            let [u, v, w, z, tx, ty] = bitmap_matrix(text, [12., 8., -3., 4.]);
            for [x, y] in [[0., 0.], [1., 0.], [0., 1.], [1., 1.]] {
                let (px, py) = (u * x + w * y + tx, v * x + z * y + ty);
                assert!((a * px + c * py - (12. * x - 3.)).abs() < 0.0001);
                assert!((b * px + d * py - (8. * y + 4.)).abs() < 0.0001);
            }
        }
    }
}
