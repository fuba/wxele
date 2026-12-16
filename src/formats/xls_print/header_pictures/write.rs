use super::{
    BLIP_ENTRY, BLIP_STORE, DRAWING, DRAWING_GROUP, HEADER_ANCHOR, PROPERTIES, SHAPE, SHAPE_GROUP,
    convert,
};
use crate::{Result, model::*};
use md4::{Digest, Md4};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

fn record(flags: u16, kind: u16, payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(8 + payload.len());
    bytes.extend(flags.to_le_bytes());
    bytes.extend(kind.to_le_bytes());
    bytes.extend((payload.len() as u32).to_le_bytes());
    bytes.extend(payload);
    bytes
}

fn dwords(values: impl IntoIterator<Item = u32>) -> Vec<u8> {
    values.into_iter().flat_map(u32::to_le_bytes).collect()
}

fn fragments(kind: u8, data: &[u8]) -> Vec<Vec<u8>> {
    const PAYLOAD: usize = 8224 - 14;
    data.chunks(PAYLOAD)
        .enumerate()
        .map(|(index, chunk)| {
            let mut output = vec![0; 14];
            output[..2].copy_from_slice(&super::super::HF_PICTURE.to_le_bytes());
            output[12] = kind | if index == 0 { 0 } else { 4 };
            output.extend(chunk);
            output
        })
        .collect()
}

pub(in crate::formats) fn blip(data: &[u8], refs: u32) -> Result<Vec<u8>> {
    let (format, kind, flags) = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        (6, 0xf01e, 0x6e00)
    } else if data.starts_with(b"\xff\xd8\xff") {
        (5, 0xf01d, 0x46a0)
    } else {
        return Err("XLS の画像は PNG または JPEG で指定してください".into());
    };
    let uid = Md4::digest(data);
    let mut bytes = Vec::from(uid.as_slice());
    bytes.push(0xff);
    bytes.extend(data);
    let image = record(flags, kind, &bytes);
    let mut entry = vec![format; 2];
    entry.extend(uid);
    entry.extend(0x00ffu16.to_le_bytes());
    entry.extend(dwords([image.len() as u32, refs, 0]));
    entry.extend([0; 4]);
    entry.extend(image);
    Ok(record((u16::from(format) << 4) | 2, BLIP_ENTRY, &entry))
}

fn picture(id: u32, index: u32, slot: &str, image: &HeaderImageEdit) -> Result<Vec<u8>> {
    if !matches!(slot, "LH" | "CH" | "RH" | "LF" | "CF" | "RF") {
        return Err("先頭・偶数ページ専用の画像は XLSX 形式で保存してください".into());
    }
    if !crate::paper::valid([image.width, image.height]) || !image.rotation.is_finite() {
        return Err("ヘッダー／フッター画像の寸法または回転が不正です".into());
    }
    let [width, height] = [image.width, image.height].map(|p| (p * 4. / 3.).round().max(1.) as u32);
    let flags = 0xa00 | (u32::from(image.flip[0]) << 6) | (u32::from(image.flip[1]) << 7);
    let mut shape = record(0x4b2, 0xf00a, &dwords([id, flags]));
    let name: Vec<_> = slot
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let mut options = Vec::new();
    let mut count = 0;
    let mut option = |key: u16, value: u32| {
        options.extend(key.to_le_bytes());
        options.extend(value.to_le_bytes());
        count += 1;
    };
    let rotation = (image.rotation.rem_euclid(360.) * 65_536.).round() as u32;
    if rotation != 0 {
        option(4, rotation);
    }
    for (key, side) in (256..=259).zip([1, 3, 0, 2]) {
        if image.crop[side] != 0 {
            option(key, image.crop[side] as u32);
        }
    }
    option(0x4104, index);
    option(0x8380, name.len() as u32);
    options.extend(name);
    shape.extend(record((count << 4) | 3, PROPERTIES, &options));
    shape.extend(record(0, HEADER_ANCHOR, &dwords([width, height])));
    Ok(record(0x0f, SHAPE, &shape))
}

pub(in crate::formats) fn has_edits(sheets: &[Sheet]) -> bool {
    sheets.iter().any(|sheet| {
        !sheet.header_images.is_empty()
            || !sheet.xls_header_pictures.is_empty()
                && (!sheet.removed_header_images.is_empty()
                    || sheet
                        .charts
                        .iter()
                        .any(|chart| inherits_sheet_pictures(sheet, chart)))
    })
}

fn inherits_sheet_pictures(sheet: &Sheet, chart: &Chart) -> bool {
    sheet.chart_sheet_print.is_none()
        && chart.xls_header_pictures.is_empty()
        && super::super::super::charts::chart_print_settings(sheet, chart)
            .is_none_or(|settings| !settings.own_header)
}

#[test]
fn shared_header_asset_reuses_bytes_and_matching_rasters() {
    use image::ImageEncoder;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &[255, 0, 0, 255, 0, 0, 255, 255],
            2,
            1,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    let image = HeaderImageEdit {
        data: png.into(),
        width: 30.,
        height: 15.,
        rotation: 0.,
        crop: [0; 4],
        flip: [false; 2],
    };
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].header_images.insert("LH".into(), image.clone());
    sheets[0].header_images.insert(
        "CH".into(),
        HeaderImageEdit {
            width: 60.,
            ..image.clone()
        },
    );
    sheets[0].header_images.insert(
        "RH".into(),
        HeaderImageEdit {
            flip: [true, false],
            ..image
        },
    );
    prepare(&mut doc).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let rendered: BTreeMap<_, _> = super::read(
        &doc.xls_header_picture_groups,
        &sheets[0].xls_header_pictures,
    )
    .into_iter()
    .collect();
    assert_eq!(rendered["CH"].width, 60.);
    assert_eq!(rendered["LH"].width, 30.);
    assert!(Arc::ptr_eq(&rendered["CH"].image, &rendered["LH"].image));
    assert_eq!(
        rendered["RH"].image.pixels,
        [0, 0, 255, 255, 255, 0, 0, 255]
    );
    let converted: BTreeMap<_, _> = convert(
        &doc.xls_header_picture_groups,
        &sheets[0].xls_header_pictures,
    )
    .unwrap()
    .into_iter()
    .collect();
    assert!(Arc::ptr_eq(&converted["LH"].data, &converted["CH"].data));
    assert!(Arc::ptr_eq(&converted["LH"].data, &converted["RH"].data));
    assert_eq!(converted["CH"].width, 60.);
    assert_eq!(converted["RH"].flip, [true, false]);
}

pub(in crate::formats) fn prepare(doc: &mut Document) -> Result<Vec<(usize, usize)>> {
    prepare_with_chart_images(doc, &BTreeMap::new())
}

pub(in crate::formats) fn prepare_with_chart_images(
    doc: &mut Document,
    chart_images: &BTreeMap<String, BTreeMap<String, HeaderImageEdit>>,
) -> Result<Vec<(usize, usize)>> {
    let Content::Sheets(sheets) = &mut doc.content else {
        return Ok(Vec::new());
    };
    let mut index_by_bytes = HashMap::new();
    let mut validated = HashSet::new();
    let mut assets: Vec<(Arc<Vec<u8>>, u32)> = Vec::new();
    let mut clusters = Vec::new();
    let mut shape_count = 0;
    let mut last_shape = 0;
    let mut sheet_images = BTreeMap::new();
    let mut inherited = Vec::new();
    for (pictures, edits, chart_part, inheritance) in
        sheets
            .iter_mut()
            .enumerate()
            .flat_map(|(sheet_index, sheet)| {
                let inheriting = sheet
                    .charts
                    .iter()
                    .map(|chart| inherits_sheet_pictures(sheet, chart))
                    .collect::<Vec<_>>();
                std::iter::once((
                    &mut sheet.xls_header_pictures,
                    Some((
                        &mut sheet.header_images,
                        &mut sheet.removed_header_images,
                        sheet.inherited_even_images,
                    )),
                    None,
                    None,
                ))
                .chain(sheet.charts.iter_mut().zip(inheriting).enumerate().map(
                    move |(chart_index, (chart, inherit))| {
                        (
                            &mut chart.xls_header_pictures,
                            None,
                            chart.source_part.as_deref(),
                            inherit.then_some((sheet_index, chart_index)),
                        )
                    },
                ))
            })
    {
        let mut images: BTreeMap<_, _> = if pictures.is_empty() {
            BTreeMap::new()
        } else {
            convert(&doc.xls_header_picture_groups, pictures)
                .ok_or("元の XLS のヘッダー／フッター画像の書式を保持できないため、画像の変更を保存できません")?
                .into_iter().collect()
        };
        if let Some(imported) = chart_part.and_then(|part| chart_images.get(part)) {
            images.extend(imported.clone());
        }
        if let Some((added, removed, inherited_even)) = edits {
            for slot in std::mem::take(removed) {
                images.remove(&slot);
            }
            images.append(added);
            if !images.is_empty() && inherited_even.contains(&true) {
                return Err(
                    "偶数ページ用のヘッダー／フッター画像は XLSX 形式で保存してください".into(),
                );
            }
            sheet_images.clone_from(&images);
        } else if let Some(chart) = inheritance {
            if !sheet_images.is_empty() {
                inherited.push(chart);
            }
            images.extend(sheet_images.clone());
        }
        pictures.clear();
        if images.is_empty() {
            continue;
        }
        let drawing = clusters.len() as u16 + 1;
        if drawing > 0x0fff {
            return Err("XLS のヘッダー／フッター画像付きシート数が上限を超えています".into());
        }
        let first = u32::from(drawing) * 1024;
        let count = images.len() as u32 + 1;
        last_shape = first + count - 1;
        shape_count += count;
        clusters.push([u32::from(drawing), count]);
        let mut group = record(1, 0xf009, &[0; 16]);
        group.extend(record(2, 0xf00a, &dwords([first, 5])));
        let mut group = record(0x0f, SHAPE, &group);
        for (offset, (slot, image)) in images.iter().enumerate() {
            let index = *index_by_bytes.entry(image.data.clone()).or_insert_with(|| {
                assets.push((image.data.clone(), 0));
                assets.len() - 1
            });
            if index >= 0x0fff {
                return Err("XLS のヘッダー／フッター画像数が上限を超えています".into());
            }
            if validated.insert((index, image.crop, image.flip)) {
                super::super::super::xlsx_header_images::render_header_bitmap(
                    &image.data,
                    image.crop,
                    image.flip,
                )?;
            }
            assets[index].1 += 1;
            group.extend(picture(
                first + offset as u32 + 1,
                index as u32 + 1,
                slot,
                image,
            )?);
        }
        let mut contents = record(drawing << 4, 0xf008, &dwords([count, last_shape]));
        contents.extend(record(0x0f, SHAPE_GROUP, &group));
        *pictures = fragments(1, &record(0x0f, DRAWING, &contents));
    }
    doc.xls_header_picture_groups.clear();
    if !assets.is_empty() {
        let count = clusters.len() as u32;
        let mut metadata = dwords([last_shape + 1, count + 1, shape_count, count]);
        metadata.extend(dwords(clusters.into_iter().flatten()));
        let mut group = record(0, 0xf006, &metadata);
        let image_count = assets.len() as u16;
        let mut image_store = Vec::new();
        for (asset, refs) in assets {
            image_store.extend(blip(&asset, refs)?);
        }
        group.extend(record((image_count << 4) | 0x0f, BLIP_STORE, &image_store));
        doc.xls_header_picture_groups = fragments(2, &record(0x0f, DRAWING_GROUP, &group));
    }
    Ok(inherited)
}

pub(in crate::formats) fn restore_sheet_picture_inheritance(
    doc: &mut Document,
    inherited: Vec<(usize, usize)>,
) {
    let Content::Sheets(sheets) = &mut doc.content else {
        return;
    };
    for (sheet, chart) in inherited {
        sheets[sheet].charts[chart].xls_header_pictures.clear();
    }
}
