// Worksheet drawings use the same OfficeArt blip store as header images, but
// their anchors are cell coordinates and their print flag lives in BIFF Obj.
use super::{BLIP_STORE, DRAWING, DRAWING_GROUP, PROPERTIES, SHAPE, SHAPE_GROUP,
    image_bytes, property_values, records};
use crate::model::{DrawingAnchor, Picture, Sheet};
use std::{collections::BTreeMap, sync::Arc};

type Asset = Option<Arc<Vec<u8>>>;

pub(in crate::formats::xls_print) fn images(group: &[u8]) -> Vec<Asset> {
    records(group)
        .filter(|r| r.kind == DRAWING_GROUP)
        .flat_map(|r| records(r.data))
        .filter(|r| r.kind == BLIP_STORE)
        .flat_map(|r| records(r.data))
        // Preserve holes: picture references are one-based store positions.
        .take(4095)
        .map(|r| {
            let bytes = image_bytes(r)?;
            crate::pictures::dimensions(bytes).ok()?;
            Some(Arc::new(bytes.to_vec()))
        })
        .collect()
}

fn placement(data: &[u8], sheet: &Sheet) -> Option<DrawingAnchor> {
    let anchor = crate::formats::xls_notes::sheet_anchor(data, sheet)?;
    let [x, y, width, height] = anchor.bounds(sheet)?;
    match data[0] & 3 {
        0 => Some(anchor),
        2 => {
            let DrawingAnchor::TwoCell { from, .. } = anchor else { return None };
            Some(DrawingAnchor::OneCell { from, width, height })
        }
        3 => Some(DrawingAnchor::Absolute { x, y, width, height }),
        _ => None,
    }
}

pub(in crate::formats::xls_print) fn load(
    sheet: &mut Sheet,
    assets: &[Asset],
    drawing: &[u8],
    objects: &BTreeMap<usize, bool>,
) {
    if objects.is_empty() {
        return;
    }
    let mut loaded = 0;
    for (order, shape) in records(drawing)
        .filter(|r| r.kind == DRAWING)
        .flat_map(|r| records(r.data))
        .filter(|r| r.kind == SHAPE_GROUP)
        .flat_map(|r| records(r.data))
        .enumerate()
        .filter(|(_, r)| r.kind == SHAPE)
    {
        let mut anchor = None;
        let mut flags = None;
        let mut properties = None;
        let mut skip_print = None;
        let mut hidden = false;
        let mut unsupported = false;
        for child in records(shape.data) {
            match child.kind {
                0xf00a if child.instance == 75 && child.data.len() == 8 => {
                    flags = Some(u32::from_le_bytes(child.data[4..].try_into().unwrap()));
                }
                PROPERTIES => {
                    for entry in child.data.chunks_exact(6).take(child.instance.into()) {
                        let id = u16::from_le_bytes([entry[0], entry[1]]) & 0x3fff;
                        let value = u32::from_le_bytes(entry[2..].try_into().unwrap());
                        match id {
                            959 => hidden = value & 0x20002 == 0x20002,
                            4 | 256..=261 | 896 => {}
                            _ => unsupported = true,
                        }
                    }
                    properties = property_values(child, false, true);
                }
                0xf010 => anchor = placement(child.data, sheet),
                0xf011 => {
                    // The OBJ follows the matching ClientData in the joined drawing stream.
                    let end = child.data.as_ptr() as usize - drawing.as_ptr() as usize + child.data.len();
                    skip_print = objects.get(&end).copied();
                }
                _ => unsupported = true,
            }
        }
        let (Some(anchor), Some(flags), Some((name, index, rotation, crop)), Some(skip_print)) =
            (anchor, flags, properties, skip_print) else { continue };
        let Some(Some(data)) = assets.get(index) else { continue };
        if flags & 0x38 != 0 {
            continue;
        }
        let crop = crop.map(|v| v as f32 / 65536.);
        if crop[0] + crop[2] >= 1. || crop[1] + crop[3] >= 1. {
            continue;
        }
        sheet.pictures.push(Picture {
            name: if name.is_empty() { format!("画像 {order}") } else { name },
            hidden,
            data: data.clone(),
            anchor,
            rotation,
            crop,
            flip_horizontal: flags & 0x40 != 0,
            flip_vertical: flags & 0x80 != 0,
            grayscale: None,
            bilevel_thresholds: vec![],
            alpha_multipliers: vec![],
            alpha_effects: vec![],
            color_pipeline: None,
            source_part: None,
            source_id: None,
            z_order: order as u32,
            skip_print,
        });
        sheet.unsupported_xls_pictures |= unsupported;
        loaded += 1;
    }
    sheet.unsupported_xls_pictures |= loaded != objects.len();
}

#[test]
fn worksheet_stamp_survives_split_store_resave_and_xlsx_export() {
    use crate::model::{Content, Document, DrawingAnchor, Kind, new_chart_id};
    use image::ImageEncoder;
    let mut data = Vec::new();
    let mut seed = 17u32;
    let pixels: Vec<_> = (0..128 * 128 * 4).map(|_| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 24) as u8
    }).collect();
    image::codecs::png::PngEncoder::new(&mut data)
        .write_image(&pixels, 128, 128, image::ExtendedColorType::Rgba8).unwrap();
    assert!(data.len() > 8224 * 2);
    let data = Arc::new(data);
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    for i in 0..2 {
        sheets[0].pictures.push(Picture {
            name: format!("印影 🦀 {i}"),
            hidden: false,
            data: data.clone(),
            anchor: DrawingAnchor::Absolute {
                x: 30. + 120. * i as f32, y: 45., width: 65., height: 65.,
            },
            rotation: 15.,
            crop: [0.125, 0., 0., 0.25],
            flip_horizontal: true,
            flip_vertical: false,
            grayscale: None,
            bilevel_thresholds: vec![],
            alpha_multipliers: vec![],
            alpha_effects: vec![],
            color_pipeline: None,
            source_part: None,
            source_id: None,
            z_order: i,
            skip_print: i == 1,
        });
    }
    for ext in ["xls", "xls", "xlsx"] {
        let path = std::env::temp_dir().join(format!("{}.{ext}", new_chart_id()));
        crate::formats::save(&mut doc, &path).unwrap();
        let result = crate::formats::open(&path);
        std::fs::remove_file(path).unwrap();
        doc = result.unwrap();
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        let sheet = &mut sheets[0];
        assert!(!sheet.unsupported_xls_pictures, "{ext}: {:?}", doc.warnings);
        assert_eq!(sheet.pictures.len(), 2, "{ext}");
        if ext == "xls" {
            assert!(Arc::ptr_eq(&sheet.pictures[0].data, &sheet.pictures[1].data));
        }
        for (i, p) in sheet.pictures.iter().enumerate() {
            assert_eq!(p.name, format!("印影 🦀 {i}"));
            assert!(p.data == data);
            if ext == "xls" {
                assert!(matches!(p.anchor, DrawingAnchor::Absolute { .. }));
            }
            assert_eq!(p.rotation, 15.);
            assert_eq!(p.crop, [0.125, 0., 0., 0.25]);
            assert!(p.flip_horizontal && !p.flip_vertical);
            assert_eq!(p.skip_print, i == 1);
            let bounds = p.anchor.bounds(sheet).unwrap();
            for (a, b) in bounds.into_iter().zip([30. + 120. * i as f32, 45., 65., 65.]) {
                assert!((a - b).abs() < 0.2, "{ext}: {bounds:?}");
            }
        }
        sheet.ensure_cell(1, 1).set_input("見積書".into());
    }
}

#[test]
fn linked_picture_preview_cannot_replace_original_xls_object() {
    use crate::formats::xls_notes::Notes;
    use crate::model::{Content, Document, Kind, new_chart_id};
    let mut obj = vec![0x15, 0, 0x12, 0, 8, 0, 1, 0, 0x11, 0x60];
    obj.resize(22, 0);
    obj.extend([7, 0, 2, 0, 255, 255, 8, 0, 2, 0, 3, 0, 0, 0, 0, 0]);
    let mut notes = Notes::default();
    let mut position = 0;
    notes.record(0xec, &[0; 8], &[], &mut position).unwrap();
    notes.record(0x5d, &obj, &[], &mut position).unwrap();
    assert!(notes.unsupported_picture_object);
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    sheets[0].unsupported_xls_pictures = notes.unsupported_picture_object;
    let path = std::env::temp_dir().join(format!("{}.xls", new_chart_id()));
    std::fs::write(&path, b"original").unwrap();
    let result = crate::formats::save(&mut doc, &path);
    let after = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(result.unwrap_err().contains("画像"));
    assert_eq!(after, b"original");
}
