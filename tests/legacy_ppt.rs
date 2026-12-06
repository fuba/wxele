use std::{
    io::{Read, Write},
    path::PathBuf,
};

use wxele::{
    formats, layout,
    model::{Content, SlidePrintColor},
    slides::{Handout, SlideSize},
};

#[path = "support/native_pdf.rs"]
mod native_pdf;

fn append(stream: &mut Vec<u8>, kind: u16, options: u16, data: &[u8]) -> u32 {
    let offset = stream.len() as u32;
    stream.extend(options.to_le_bytes());
    stream.extend(kind.to_le_bytes());
    stream.extend((data.len() as u32).to_le_bytes());
    stream.extend(data);
    offset
}

fn edit(stream: &mut Vec<u8>, previous: u32, objects: &[(u32, u32)]) -> u32 {
    let mut entries = Vec::new();
    for &(id, offset) in objects {
        entries.extend((id | (1 << 20)).to_le_bytes());
        entries.extend(offset.to_le_bytes());
    }
    let directory = append(stream, 6002, 0, &entries);
    let mut edit = [0; 28];
    edit[8..12].copy_from_slice(&previous.to_le_bytes());
    edit[12..16].copy_from_slice(&directory.to_le_bytes());
    edit[16..20].copy_from_slice(&1u32.to_le_bytes());
    append(stream, 4085, 0, &edit)
}

fn named_shows(shows: &[(&str, &[u32])]) -> Vec<u8> {
    let mut contents = Vec::new();
    for &(name, slides) in shows {
        let mut show = Vec::new();
        let name: Vec<_> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        append(&mut show, 0x0fba, 0, &name);
        if !slides.is_empty() {
            let ids: Vec<_> = slides.iter().copied().flat_map(u32::to_le_bytes).collect();
            append(&mut show, 0x0412, 0, &ids);
        }
        append(&mut contents, 0x0411, 0xf, &show);
    }
    let mut record = Vec::new();
    append(&mut record, 0x0410, 0xf, &contents);
    record
}

fn show_range(first: u16, last: u16) -> Vec<u8> {
    let mut data = [0; 80];
    data[8..10].copy_from_slice(&first.to_le_bytes());
    data[10..12].copy_from_slice(&last.to_le_bytes());
    data[76..78].copy_from_slice(&5u16.to_le_bytes());
    let mut record = Vec::new();
    append(&mut record, 0x0401, 1, &data);
    record
}

fn document(stream: &mut Vec<u8>) -> u32 {
    let mut sizes = [0; 40];
    sizes[..4].copy_from_slice(&5760u32.to_le_bytes());
    sizes[4..8].copy_from_slice(&4320u32.to_le_bytes());
    let mut document = Vec::new();
    append(&mut document, 1001, 1, &sizes);
    let mut master_list = Vec::new();
    let mut master_ref = [0; 20];
    master_ref[..4].copy_from_slice(&7u32.to_le_bytes());
    master_ref[12..16].copy_from_slice(&0x8000_0000u32.to_le_bytes());
    append(&mut master_list, 1011, 0, &master_ref);
    append(&mut document, 4080, 0x1f, &master_list);
    let mut notes = Vec::new();
    let mut persist = [0; 20];
    for (id, notes_id) in [(5u32, 400u32), (6, 401)] {
        persist[..4].copy_from_slice(&id.to_le_bytes());
        persist[12..16].copy_from_slice(&notes_id.to_le_bytes());
        append(&mut notes, 1011, 0, &persist);
    }
    append(&mut document, 4080, 0x2f, &notes);
    let mut slides = Vec::new();
    persist[..4].copy_from_slice(&3u32.to_le_bytes());
    persist[12..16].copy_from_slice(&257u32.to_le_bytes());
    append(&mut slides, 1011, 0, &persist);
    append(&mut slides, 3999, 0, &0u32.to_le_bytes());
    let title: Vec<_> = "日本語 中文 한국어 Tiếng Việt 🦀"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    append(&mut slides, 4000, 0, &title);
    append(&mut slides, 3999, 0, &4u32.to_le_bytes());
    append(&mut slides, 4008, 0, b"Hidden outline body");
    persist[..4].copy_from_slice(&2u32.to_le_bytes());
    persist[12..16].copy_from_slice(&256u32.to_le_bytes());
    append(&mut slides, 1011, 0, &persist);
    append(&mut document, 4080, 0xf, &slides);
    document.extend(show_range(2, 2));
    document.extend(named_shows(&[
        ("発表", &[256, 257, 256]),
        ("短縮版", &[257]),
    ]));
    append(stream, 1000, 0xf, &document)
}

fn background_shape(art: &mut Vec<u8>, color: [u8; 4]) {
    let mut shape = Vec::new();
    let shape_atom = [1u32.to_le_bytes(), (1u32 << 10).to_le_bytes()].concat();
    append(&mut shape, 0xf00a, 2, &shape_atom);
    let fill = [&[0x81, 1], color.as_slice()].concat();
    append(&mut shape, 0xf00b, 0x13, &fill);
    append(art, 0xf004, 0xf, &shape);
}

fn background_drawing(drawing: &mut Vec<u8>, color: [u8; 4]) {
    let mut art = Vec::new();
    background_shape(&mut art, color);
    append(drawing, 0xf002, 0xf, &art);
}

fn master(stream: &mut Vec<u8>) -> u32 {
    let mut master = Vec::new();
    append(&mut master, 1007, 2, &[0; 24]);
    let mut drawing = Vec::new();
    background_drawing(&mut drawing, [5, 0, 0, 8]);
    append(&mut master, 1036, 0xf, &drawing);
    let mut scheme = [0; 32];
    scheme[20..24].copy_from_slice(&[220, 200, 170, 0]);
    append(&mut master, 0x07f0, 0x10, &scheme);
    append(stream, 1016, 0xf, &master)
}

fn text_slide(stream: &mut Vec<u8>, text: &[u8], hidden: bool, notes_id: u32) -> u32 {
    let mut contents = Vec::new();
    let mut atom = [0; 24];
    atom[16..20].copy_from_slice(&notes_id.to_le_bytes());
    if notes_id == 400 {
        atom[12..16].copy_from_slice(&0x8000_0000u32.to_le_bytes());
        atom[20] = 6; // Inherit both background and color scheme.
    }
    append(&mut contents, 1007, 2, &atom);
    if hidden {
        let mut transition = [0; 16];
        transition[10] = 5;
        append(&mut contents, 1017, 0, &transition);
    }
    let mut textbox = Vec::new();
    append(&mut textbox, 3999, 0, &4u32.to_le_bytes());
    append(&mut textbox, 4008, 0, text);
    let mut drawing = Vec::new();
    if notes_id == 401 {
        let mut hidden_box = Vec::new();
        append(&mut hidden_box, 3998, 0, &1u32.to_le_bytes());
        append(&mut hidden_box, 3999, 0, &4u32.to_le_bytes());
        append(&mut hidden_box, 4008, 0, b"Hidden direct body");
        hidden_text_shape(&mut drawing, &hidden_box);
        let mut title = Vec::new();
        append(&mut title, 3998, 0, &0u32.to_le_bytes());
        let mut shape = Vec::new();
        append(&mut shape, 0xf00b, 0x13, &[0x88, 0, 2, 0, 0, 0]);
        append(&mut shape, 0xf00d, 0, &title);
        append(&mut drawing, 0xf004, 0xf, &shape);
        let mut shape = Vec::new();
        append(&mut shape, 0xf00d, 0, &title);
        append(&mut drawing, 0xf004, 0xf, &shape);
    }
    append(&mut drawing, 0xf00d, 0, &textbox);
    if !text.is_empty() {
        let mut second = Vec::new();
        append(&mut second, 3999, 0, &4u32.to_le_bytes());
        append(&mut second, 4008, 0, b"Separate box");
        append(&mut drawing, 0xf00d, 0, &second);
    }
    if notes_id == 401 {
        let mut group = Vec::new();
        for (preset, anchor, color) in [
            (1, [2800i16, 1600, 3200, 4400], [200, 80, 30]),
            (3, [3200i16, 2400, 4000, 4400], [4, 0, 0]),
        ] {
            let mut shape = Vec::new();
            let mut shape_atom = [0; 8];
            shape_atom[..4].copy_from_slice(&1025u32.to_le_bytes());
            if preset == 3 {
                shape_atom[..4].copy_from_slice(&1027u32.to_le_bytes());
            }
            append(&mut shape, 0xf00a, preset << 4 | 2, &shape_atom);
            let mut props = vec![
                0x81,
                1,
                color[0],
                color[1],
                color[2],
                if preset == 3 { 8 } else { 0 },
            ];
            let extra: &[(u16, u32)] = if preset == 1 {
                &[(0x182, 32_768)]
            } else {
                &[
                    (4, 90 * 65_536),
                    (0x1c0, 0x0800_0006),
                    (0x1cb, 25_400),
                    (0x1ce, 6),
                ]
            };
            for &(id, value) in extra {
                props.extend(id.to_le_bytes());
                props.extend(value.to_le_bytes());
            }
            append(
                &mut shape,
                0xf00b,
                ((1 + extra.len()) as u16) << 4 | 3,
                &props,
            );
            append(
                &mut shape,
                0xf010,
                0,
                &anchor.map(i16::to_le_bytes).concat(),
            );
            append(&mut group, 0xf004, 0xf, &shape);
        }
        let mut outer_header = Vec::new();
        append(
            &mut outer_header,
            0xf009,
            1,
            &[100i32, 200, 600, 600].map(i32::to_le_bytes).concat(),
        );
        append(&mut outer_header, 0xf00a, 2, &[0, 0, 0, 0, 1, 2, 0, 0]);
        let mut group_rotation = vec![4, 0];
        group_rotation.extend((90i32 * 65_536).to_le_bytes());
        append(&mut outer_header, 0xf00b, 0x13, &group_rotation);
        append(
            &mut outer_header,
            0xf010,
            0,
            &[2700i16, 1600, 2400, 3700].map(i16::to_le_bytes).concat(),
        );
        let mut inner_header = Vec::new();
        append(
            &mut inner_header,
            0xf009,
            1,
            &[0i32, 0, 100, 100].map(i32::to_le_bytes).concat(),
        );
        append(&mut inner_header, 0xf00a, 2, &[0, 0, 0, 0, 0x43, 2, 0, 0]);
        append(
            &mut inner_header,
            0xf00f,
            0,
            &[150i32, 250, 350, 450].map(i32::to_le_bytes).concat(),
        );
        let mut child = Vec::new();
        append(&mut child, 0xf00a, 0x12, &[2, 4, 0, 0, 2, 2, 0, 0]);
        let mut child_props = vec![0x81, 1, 180, 35, 150, 0, 4, 0];
        child_props.extend((30i32 * 65_536).to_le_bytes());
        append(&mut child, 0xf00b, 0x23, &child_props);
        append(
            &mut child,
            0xf00f,
            0,
            &[10i32, 20, 60, 70].map(i32::to_le_bytes).concat(),
        );
        let mut inner = Vec::new();
        append(&mut inner, 0xf004, 0xf, &inner_header);
        append(&mut inner, 0xf004, 0xf, &child);
        let mut outer = Vec::new();
        append(&mut outer, 0xf004, 0xf, &outer_header);
        append(&mut outer, 0xf003, 0xf, &inner);
        append(&mut group, 0xf003, 0xf, &outer);
        let mut stretch_header = Vec::new();
        append(
            &mut stretch_header,
            0xf009,
            1,
            &[0i32, 0, 100, 100].map(i32::to_le_bytes).concat(),
        );
        append(&mut stretch_header, 0xf00a, 2, &[0, 0, 0, 0, 1, 2, 0, 0]);
        append(
            &mut stretch_header,
            0xf010,
            0,
            &[3200i16, 400, 1200, 3600].map(i16::to_le_bytes).concat(),
        );
        let mut oval = Vec::new();
        append(&mut oval, 0xf00a, 0x32, &[0, 0, 0, 0, 2, 2, 0, 0]);
        child_props[2..5].copy_from_slice(&[40, 90, 220]);
        append(&mut oval, 0xf00b, 0x23, &child_props);
        append(
            &mut oval,
            0xf00f,
            0,
            &[10i32, 20, 60, 90].map(i32::to_le_bytes).concat(),
        );
        let mut stretch = Vec::new();
        append(&mut stretch, 0xf004, 0xf, &stretch_header);
        append(&mut stretch, 0xf004, 0xf, &oval);
        append(&mut group, 0xf003, 0xf, &stretch);
        let mut triangle = Vec::new();
        append(&mut triangle, 0xf00a, 0x62, &[0, 0, 0, 0, 0x40, 2, 0, 0]);
        append(&mut triangle, 0xf00b, 0x13, &[0x81, 1, 33, 55, 201, 0]);
        append(
            &mut triangle,
            0xf010,
            0,
            &[2800i16, 800, 1440, 3200].map(i16::to_le_bytes).concat(),
        );
        append(&mut group, 0xf004, 0xf, &triangle);
        let mut adjusted_triangle = Vec::new();
        append(&mut adjusted_triangle, 0xf00a, 0x52, &[0; 8]);
        let mut properties = vec![0x81, 1, 200, 50, 140, 0, 0x47, 1];
        properties.extend(5_400u32.to_le_bytes());
        append(&mut adjusted_triangle, 0xf00b, 0x23, &properties);
        append(
            &mut adjusted_triangle,
            0xf010,
            0,
            &[3200i16, 800, 1440, 3600].map(i16::to_le_bytes).concat(),
        );
        append(&mut group, 0xf004, 0xf, &adjusted_triangle);
        let mut rounded = Vec::new();
        append(&mut rounded, 0xf00a, 0x22, &[6, 4, 0, 0, 0, 0, 0, 0]);
        let mut properties = vec![0x81, 1, 110, 65, 215, 0, 0x47, 1];
        properties.extend(10_800u32.to_le_bytes());
        for (id, value) in [(0x8151u16, 22u32), (0x8152, 14), (0x8156, 30), (0x158, 2)] {
            properties.extend(id.to_le_bytes());
            properties.extend(value.to_le_bytes());
        }
        properties.extend([2, 0, 2, 0, 8, 0]);
        properties.extend(
            [5400u32, 0, 0x8000_0001, 0x8000_0002]
                .map(u32::to_le_bytes)
                .concat(),
        );
        properties.extend([2, 0, 2, 0, 4, 0]);
        properties.extend(
            [270i32 * 65_536, 90 * 65_536]
                .map(i32::to_le_bytes)
                .concat(),
        );
        properties.extend([3, 0, 3, 0, 8, 0]);
        for guide in [
            [0x2001u16, 0x142, 1, 2],
            [0x2000, 0x400, 5400, 0],
            [0x2000, 0x143, 0, 0],
        ] {
            properties.extend(guide.map(u16::to_le_bytes).concat());
        }
        append(&mut rounded, 0xf00b, 0x63, &properties);
        append(
            &mut rounded,
            0xf010,
            0,
            &[3600i16, 800, 1440, 3920].map(i16::to_le_bytes).concat(),
        );
        append(&mut group, 0xf004, 0xf, &rounded);
        let mut arrow = Vec::new();
        append(&mut arrow, 0xf00a, 0xd2, &[0; 8]);
        let mut properties = vec![0x81, 1, 40, 125, 215, 0, 0x47, 1];
        properties.extend(5_400u32.to_le_bytes());
        properties.extend([0x48, 1]);
        properties.extend(8_100u32.to_le_bytes());
        append(&mut arrow, 0xf00b, 0x33, &properties);
        append(
            &mut arrow,
            0xf010,
            0,
            &[3600i16, 4480, 5120, 3920].map(i16::to_le_bytes).concat(),
        );
        append(&mut group, 0xf004, 0xf, &arrow);
        let mut double_arrow = Vec::new();
        append(&mut double_arrow, 0xf00a, 0x452, &[0; 8]);
        let mut properties = vec![0x81, 1, 35, 130, 190, 0, 0x47, 1];
        properties.extend(6_480u32.to_le_bytes());
        properties.extend([0x48, 1]);
        properties.extend(8_100u32.to_le_bytes());
        append(&mut double_arrow, 0xf00b, 0x33, &properties);
        append(
            &mut double_arrow,
            0xf010,
            0,
            &[4000i16, 4480, 5120, 4240].map(i16::to_le_bytes).concat(),
        );
        append(&mut group, 0xf004, 0xf, &double_arrow);
        for (kind, flags, anchor) in [
            (0x142, 0, [3600i16, 320, 640, 3600]),
            (0x202, 1, [3040i16, 4800, 4800, 3440]),
        ] {
            let mut line = Vec::new();
            append(&mut line, 0xf00a, kind, &[0, 0, 0, 0, 0, flags, 0, 0]);
            let mut properties = vec![0xc0, 1, 190, 30, 70, 0, 0xcb, 1];
            properties.extend(38_100u32.to_le_bytes());
            if kind == 0x142 {
                for (id, value) in [
                    (0x1d0u16, 1u32),
                    (0x1d1, 3),
                    (0x1d2, 2),
                    (0x1d5, 0),
                    (0x1d7, 1),
                ] {
                    properties.extend(id.to_le_bytes());
                    properties.extend(value.to_le_bytes());
                }
            }
            let count = properties.len() / 6 + usize::from(kind == 0x202);
            if kind == 0x202 {
                properties.extend(0x81cfu16.to_le_bytes());
                properties.extend(22u32.to_le_bytes());
                properties.extend([4, 0, 4, 0, 4, 0]);
                properties.extend([3u32, 2, 1, 4].map(u32::to_le_bytes).concat());
            }
            append(&mut line, 0xf00b, (count as u16) << 4 | 3, &properties);
            append(&mut line, 0xf010, 0, &anchor.map(i16::to_le_bytes).concat());
            append(&mut group, 0xf004, 0xf, &line);
        }
        let mut elbow = Vec::new();
        append(&mut elbow, 0xf00a, 0x222, &[4, 4, 0, 0, 0, 1, 0, 0]);
        let mut properties = vec![0xc0, 1, 30, 70, 205, 0];
        for (id, value) in [
            (0x1cbu16, 38_100u32),
            (0x1cc, 2 * 65_536),
            (0x1d6, 1),
            (0x147, 5_400),
            (0x1d1, 1),
            (0x1d4, 2),
        ] {
            properties.extend(id.to_le_bytes());
            properties.extend(value.to_le_bytes());
        }
        append(&mut elbow, 0xf00b, 0x73, &properties);
        append(
            &mut elbow,
            0xf010,
            0,
            &[3040i16, 5280, 5600, 3440].map(i16::to_le_bytes).concat(),
        );
        append(&mut group, 0xf004, 0xf, &elbow);
        let mut curved = Vec::new();
        append(&mut curved, 0xf00a, 0x262, &[5, 4, 0, 0, 0, 1, 0, 0]);
        let mut properties = vec![0xc0, 1, 180, 45, 90, 0];
        for (id, value) in [
            (0x1cbu16, 38_100u32),
            (0x147, 5_400),
            (0x1d1, 1),
            (0x1d4, 2),
        ] {
            properties.extend(id.to_le_bytes());
            properties.extend(value.to_le_bytes());
        }
        append(&mut curved, 0xf00b, 0x53, &properties);
        append(
            &mut curved,
            0xf010,
            0,
            &[3600i16, 5200, 5520, 3920].map(i16::to_le_bytes).concat(),
        );
        append(&mut group, 0xf004, 0xf, &curved);
        let mut freeform = Vec::new();
        append(&mut freeform, 0xf00a, 2, &[0; 8]);
        let mut properties = vec![0x81, 1, 170, 65, 120, 0];
        for (id, value) in [(0x144u16, 4u32), (0x8145, 46), (0x8146, 16)] {
            properties.extend(id.to_le_bytes());
            properties.extend(value.to_le_bytes());
        }
        properties.extend([5, 0, 5, 0, 8, 0]);
        properties.extend(
            [0i32, 0, 21600, 0, 21600, 21600, 10800, 21600, 0, 21600]
                .map(i32::to_le_bytes)
                .concat(),
        );
        properties.extend([5, 0, 5, 0, 2, 0]);
        properties.extend(
            [0x4000u16, 1, 0x2001, 0x6001, 0x8000]
                .map(u16::to_le_bytes)
                .concat(),
        );
        append(&mut freeform, 0xf00b, 0x43, &properties);
        append(
            &mut freeform,
            0xf010,
            0,
            &[3840i16, 320, 720, 4160].map(i16::to_le_bytes).concat(),
        );
        append(&mut group, 0xf004, 0xf, &freeform);
        let mut quadrant = Vec::new();
        append(&mut quadrant, 0xf00a, 2, &[0; 8]);
        let mut properties = vec![0x81, 1, 45, 160, 110, 0];
        for (id, value) in [(0x144u16, 4u32), (0x8145, 18), (0x8146, 14)] {
            properties.extend(id.to_le_bytes());
            properties.extend(value.to_le_bytes());
        }
        properties.extend([3, 0, 3, 0, 0xf0, 0xff]);
        properties.extend(
            [0i16, 0, 21600, 10800, 0, 21600]
                .map(i16::to_le_bytes)
                .concat(),
        );
        properties.extend([4, 0, 4, 0, 2, 0]);
        properties.extend(
            [0x4000u16, 0xa702, 0x6001, 0x8000]
                .map(u16::to_le_bytes)
                .concat(),
        );
        append(&mut quadrant, 0xf00b, 0x43, &properties);
        append(
            &mut quadrant,
            0xf010,
            0,
            &[3920i16, 800, 1200, 4240].map(i16::to_le_bytes).concat(),
        );
        append(&mut group, 0xf004, 0xf, &quadrant);
        let mut arc = Vec::new();
        append(&mut arc, 0xf00a, 2, &[0; 8]);
        let mut properties = vec![0x81, 1, 190, 110, 35, 0];
        for (id, value) in [(0x144u16, 4u32), (0x8145, 46), (0x8146, 14)] {
            properties.extend(id.to_le_bytes());
            properties.extend(value.to_le_bytes());
        }
        properties.extend([5, 0, 5, 0, 8, 0]);
        properties.extend(
            [
                10800i32, 10800, 0, 0, 21600, 21600, 32400, 10800, -10800, 10800,
            ]
            .map(i32::to_le_bytes)
            .concat(),
        );
        properties.extend([4, 0, 4, 0, 2, 0]);
        properties.extend(
            [0x4000u16, 0xa504, 0x6001, 0x8000]
                .map(u16::to_le_bytes)
                .concat(),
        );
        append(&mut arc, 0xf00b, 0x43, &properties);
        append(
            &mut arc,
            0xf010,
            0,
            &[3840i16, 1280, 1680, 4160].map(i16::to_le_bytes).concat(),
        );
        append(&mut group, 0xf004, 0xf, &arc);
        let mut angled_arc = Vec::new();
        append(&mut angled_arc, 0xf00a, 2, &[0; 8]);
        let mut properties = vec![0x81, 1, 40, 150, 185, 0];
        for (id, value) in [(0x144u16, 4u32), (0x8145, 30), (0x8146, 12)] {
            properties.extend(id.to_le_bytes());
            properties.extend(value.to_le_bytes());
        }
        properties.extend([3, 0, 3, 0, 8, 0]);
        properties.extend(
            [10800i32, 10800, 10800, 8640, 45 * 65_536, -180 * 65_536]
                .map(i32::to_le_bytes)
                .concat(),
        );
        properties.extend([3, 0, 3, 0, 2, 0]);
        properties.extend([0xa203u16, 0x6001, 0x8000].map(u16::to_le_bytes).concat());
        append(&mut angled_arc, 0xf00b, 0x43, &properties);
        append(
            &mut angled_arc,
            0xf010,
            0,
            &[3840i16, 1760, 2320, 4160].map(i16::to_le_bytes).concat(),
        );
        append(&mut group, 0xf004, 0xf, &angled_arc);
        let mut styled_paths = Vec::new();
        append(&mut styled_paths, 0xf00a, 2, &[0; 8]);
        let mut properties = vec![0x81, 1, 205, 100, 50, 0, 0xc0, 1, 20, 100, 210, 0];
        for (id, value) in [(0x1cbu16, 38100u32), (0x144, 4), (0x8145, 70), (0x8146, 26)] {
            properties.extend(id.to_le_bytes());
            properties.extend(value.to_le_bytes());
        }
        properties.extend([8, 0, 8, 0, 8, 0]);
        properties.extend(
            [
                0i32, 0, 9600, 0, 9600, 21600, 0, 21600, 12000, 0, 21600, 0, 21600, 21600, 12000,
                21600,
            ]
            .map(i32::to_le_bytes)
            .concat(),
        );
        properties.extend([10, 0, 10, 0, 2, 0]);
        properties.extend(
            [
                0x4000u16, 3, 0x6001, 0xab00, 0x8000, 0x4000, 3, 0x6001, 0xaa00, 0x8000,
            ]
            .map(u16::to_le_bytes)
            .concat(),
        );
        append(&mut styled_paths, 0xf00b, 0x63, &properties);
        append(
            &mut styled_paths,
            0xf010,
            0,
            &[3920i16, 2400, 3120, 4240].map(i16::to_le_bytes).concat(),
        );
        append(&mut group, 0xf004, 0xf, &styled_paths);
        let mut gradient_oval = Vec::new();
        append(&mut gradient_oval, 0xf00a, 0x32, &[0; 8]);
        let mut properties = Vec::new();
        for (id, value) in [
            (0x180u16, 4u32),
            (0x181, u32::from_le_bytes([230, 35, 20, 0])),
            (0x183, u32::from_le_bytes([20, 35, 230, 0])),
        ] {
            properties.extend(id.to_le_bytes());
            properties.extend(value.to_le_bytes());
        }
        append(&mut gradient_oval, 0xf00b, 0x33, &properties);
        append(
            &mut gradient_oval,
            0xf010,
            0,
            &[4000i16, 3840, 4320, 4280].map(i16::to_le_bytes).concat(),
        );
        append(&mut group, 0xf004, 0xf, &gradient_oval);
        let mut radial_oval = Vec::new();
        append(&mut radial_oval, 0xf00a, 0x32, &[0; 8]);
        let mut properties = Vec::new();
        for (id, value) in [
            (0x180u16, 5u32),
            (0x181, u32::from_le_bytes([240, 20, 10, 0])),
            (0x183, u32::from_le_bytes([10, 20, 240, 0])),
            (0x18d, 16_384),
            (0x18e, 32_768),
            (0x18f, 16_384),
            (0x190, 32_768),
        ] {
            properties.extend(id.to_le_bytes());
            properties.extend(value.to_le_bytes());
        }
        append(&mut radial_oval, 0xf00b, 0x73, &properties);
        append(
            &mut radial_oval,
            0xf010,
            0,
            &[4000i16, 3200, 3760, 4280].map(i16::to_le_bytes).concat(),
        );
        append(&mut group, 0xf004, 0xf, &radial_oval);
        let mut hidden = Vec::new();
        append(&mut hidden, 0xf00a, 0x12, &[0; 8]);
        append(&mut hidden, 0xf00b, 0x13, &[0x81, 1, 220, 40, 75, 0]);
        append(&mut hidden, 0xf122, 0x13, &[0xbf, 3, 2, 0, 2, 0]);
        append(
            &mut hidden,
            0xf010,
            0,
            &[4000i16, 160, 280, 4160].map(i16::to_le_bytes).concat(),
        );
        append(&mut group, 0xf004, 0xf, &hidden);
        let mut hidden_header = Vec::new();
        append(
            &mut hidden_header,
            0xf009,
            1,
            &[0i32, 0, 120, 160].map(i32::to_le_bytes).concat(),
        );
        append(&mut hidden_header, 0xf00a, 2, &[0, 0, 0, 0, 1, 2, 0, 0]);
        append(&mut hidden_header, 0xf00b, 0x13, &[0xbf, 3, 2, 0, 2, 0]);
        append(
            &mut hidden_header,
            0xf010,
            0,
            &[3680i16, 160, 280, 3840].map(i16::to_le_bytes).concat(),
        );
        let mut child = Vec::new();
        append(&mut child, 0xf00a, 0x12, &[0, 0, 0, 0, 2, 2, 0, 0]);
        append(
            &mut child,
            0xf00b,
            0x23,
            &[0x81, 1, 220, 40, 75, 0, 0xbf, 3, 0, 0, 2, 0],
        );
        append(
            &mut child,
            0xf00f,
            0,
            &[0i32, 0, 120, 160].map(i32::to_le_bytes).concat(),
        );
        let mut hidden_group = Vec::new();
        append(&mut hidden_group, 0xf004, 0xf, &hidden_header);
        append(&mut hidden_group, 0xf004, 0xf, &child);
        append(&mut group, 0xf003, 0xf, &hidden_group);
        let mut art = Vec::new();
        append(&mut art, 0xf003, 0xf, &group);
        background_shape(&mut art, [18, 80, 140, 0]);
        let mut solver = Vec::new();
        for rule in [
            [1u32, 1025, 1026, 1028, 3, 1],
            [2u32, 9999, 1030, 1029, 0, 1],
        ] {
            append(&mut solver, 0xf012, 1, &rule.map(u32::to_le_bytes).concat());
        }
        append(&mut art, 0xf005, 0xf, &solver);
        append(&mut drawing, 0xf002, 0xf, &art);
    } else if notes_id == 400 {
        background_drawing(&mut drawing, [1, 1, 1, 0]);
    }
    append(&mut contents, 1036, 0xf, &drawing);
    if notes_id == 401 {
        let mut scheme = [0; 32];
        scheme[16..20].copy_from_slice(&[20, 180, 80, 0]);
        scheme[24..28].copy_from_slice(&[16, 32, 48, 0]);
        append(&mut contents, 0x07f0, 0x10, &scheme);
    }
    append(stream, 1006, 0xf, &contents)
}

fn hidden_text_shape(drawing: &mut Vec<u8>, textbox: &[u8]) {
    let mut shape = Vec::new();
    append(&mut shape, 0xf00d, 0, textbox);
    append(&mut shape, 0xf122, 0x13, &[0xbf, 3, 2, 0, 2, 0]);
    append(drawing, 0xf004, 0xf, &shape);
}

fn notes_slide(stream: &mut Vec<u8>, owner: u32, note: &str) -> u32 {
    let mut contents = Vec::new();
    let mut atom = [0; 8];
    atom[..4].copy_from_slice(&owner.to_le_bytes());
    append(&mut contents, 1009, 1, &atom);
    let mut body = Vec::new();
    append(&mut body, 3999, 0, &2u32.to_le_bytes());
    let utf16: Vec<_> = note.encode_utf16().flat_map(u16::to_le_bytes).collect();
    append(&mut body, 4000, 0, &utf16);
    let mut footer = Vec::new();
    append(&mut footer, 3999, 0, &4u32.to_le_bytes());
    append(&mut footer, 4008, 0, b"Footer");
    let mut drawing = Vec::new();
    let mut hidden_box = Vec::new();
    append(&mut hidden_box, 3999, 0, &2u32.to_le_bytes());
    append(&mut hidden_box, 4008, 0, b"Hidden notes body");
    hidden_text_shape(&mut drawing, &hidden_box);
    append(&mut drawing, 0xf00d, 0, &body);
    append(&mut drawing, 0xf00d, 0, &footer);
    if owner == 256 {
        let mut second = Vec::new();
        append(&mut second, 3999, 0, &2u32.to_le_bytes());
        append(&mut second, 4008, 0, b"Other note");
        append(&mut drawing, 0xf00d, 0, &second);
    }
    append(&mut contents, 1036, 0xf, &drawing);
    append(stream, 1008, 0xf, &contents)
}

struct Temp(PathBuf);
impl Temp {
    fn new(ext: &str) -> Self {
        Self(std::env::temp_dir().join(format!("wxele-ppt-history-{}.{ext}", std::process::id())))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn right_to_left_presentation_prints_handouts_from_the_upper_right_in_both_formats() {
    use wxele::model::{Document, Kind};
    let temp = Temp::new("rtl-handout.ppt");
    let modern = Temp::new("rtl-handout.pptx");
    let mut doc = Document::new(Kind::Presentation);
    doc.print.slide_handout = Handout::Four;
    doc.slide_right_to_left = true;
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    let template = slides[0].clone();
    slides.clear();
    for index in 1..=4 {
        let mut slide = template.clone();
        slide.title = format!("Slide {index}");
        slides.push(slide);
    }
    formats::save(&mut doc, &temp.0).unwrap();
    let mut doc = formats::open(&temp.0).unwrap();
    let assert_order = |doc: &Document| {
        assert!(doc.slide_right_to_left);
        let pages = layout::print_pages_for(
            doc,
            &mut layout::TextEngine::default(),
            layout::PrintScope::Workbook,
        )
        .unwrap();
        assert_eq!(pages.len(), 1);
        let positions: Vec<_> = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                layout::Draw::OutlineHeading { position, .. } => Some(*position),
                _ => None,
            })
            .collect();
        assert_eq!(positions.len(), 4);
        assert!(positions[0][0] > positions[1][0]);
        assert_eq!(positions[0][1], positions[1][1]);
        assert!(positions[0][1] < positions[2][1]);
    };
    assert_order(&doc);
    formats::save(&mut doc, &modern.0).unwrap();
    assert_order(&formats::open(&modern.0).unwrap());

    for path in [&temp.0, &modern.0] {
        let mut saved = formats::open(path).unwrap();
        let print = saved.print.clone();
        let size = saved.slide_size;
        saved.slide_right_to_left = false;
        formats::save(&mut saved, path).unwrap();
        let mut saved = formats::open(path).unwrap();
        assert!(!saved.slide_right_to_left);
        assert_eq!(saved.print, print);
        assert_eq!(saved.slide_size, size);

        saved.slide_right_to_left = true;
        formats::save(&mut saved, path).unwrap();
        assert_order(&formats::open(path).unwrap());
    }
}

#[test]
fn vertical_handout_order_round_trips_without_rewriting_native_print_options() {
    use wxele::model::{Document, Kind};
    let temp = Temp::new("handout-order.ppt");
    let mut doc = Document::new(Kind::Presentation);
    doc.print.slide_handout = Handout::Four;
    formats::save(&mut doc, &temp.0).unwrap();
    let native_streams = || {
        let mut compound = cfb::open(&temp.0).unwrap();
        ["/PowerPoint Document", "/Current User"].map(|name| {
            let mut bytes = Vec::new();
            compound
                .open_stream(name)
                .unwrap()
                .read_to_end(&mut bytes)
                .unwrap();
            bytes
        })
    };
    let native = native_streams();
    let mut doc = formats::open(&temp.0).unwrap();
    assert!(!doc.print.slide_handout_vertical);
    doc.print.slide_handout_vertical = true;
    formats::save(&mut doc, &temp.0).unwrap();
    assert_eq!(native_streams(), native);
    let mut reopened = formats::open(&temp.0).unwrap();
    assert_eq!(reopened.print.slide_handout, Handout::Four);
    assert!(reopened.print.slide_handout_vertical);
    reopened.print.slide_handout_vertical = false;
    formats::save(&mut reopened, &temp.0).unwrap();
    assert_eq!(native_streams(), native);
    assert!(!cfb::open(&temp.0).unwrap().exists("/Wxele.HandoutOrder"));
    assert!(!formats::open(&temp.0).unwrap().print.slide_handout_vertical);

    let fresh = Temp::new("handout-order-new.ppt");
    let mut doc = Document::new(Kind::Presentation);
    doc.print.slide_handout = Handout::Six;
    doc.print.slide_handout_vertical = true;
    formats::save(&mut doc, &fresh.0).unwrap();
    let reopened = formats::open(&fresh.0).unwrap();
    assert!(reopened.print.slide_handout_vertical);
    assert_eq!(reopened.print.slide_handout, Handout::Six);
}

#[test]
fn ppt_uses_active_slide_list_and_newest_persist_records() {
    let mut bytes = Vec::new();
    let deck = document(&mut bytes);
    let blank = text_slide(&mut bytes, b"", false, 400);
    let obsolete = text_slide(&mut bytes, b"obsolete", false, 401);
    let removed = text_slide(&mut bytes, b"removed", false, 0);
    let visible_notes = notes_slide(
        &mut bytes,
        256,
        "Speaker notes 日本語 中文 한국어 Tiếng Việt 🦀\rSecond line",
    );
    let obsolete_notes = notes_slide(&mut bytes, 257, "obsolete notes");
    let master = master(&mut bytes);
    let previous = edit(
        &mut bytes,
        0,
        &[
            (1, deck),
            (2, blank),
            (3, obsolete),
            (4, removed),
            (5, visible_notes),
            (6, obsolete_notes),
            (7, master),
        ],
    );
    let updated = text_slide(&mut bytes, b"Caf\xe9\rR\xe9sum\xe9", true, 401);
    let current_notes = notes_slide(&mut bytes, 257, "Hidden slide note");
    let latest = edit(&mut bytes, previous, &[(3, updated), (6, current_notes)]);
    let mut user = [0; 24];
    user[0..4].copy_from_slice(&20u32.to_le_bytes());
    user[4..8].copy_from_slice(&0xe391_c05fu32.to_le_bytes());
    user[8..12].copy_from_slice(&latest.to_le_bytes());
    let mut current_user = Vec::new();
    append(&mut current_user, 4086, 0, &user);
    let input = Temp::new("ppt");
    let output = Temp::new("pptx");
    let mut file = cfb::create(&input.0).unwrap();
    file.create_stream("/PowerPoint Document")
        .unwrap()
        .write_all(&bytes)
        .unwrap();
    file.create_stream("/Current User")
        .unwrap()
        .write_all(&current_user)
        .unwrap();
    file.create_stream("/Pictures")
        .unwrap()
        .write_all(b"preserved pictures stream")
        .unwrap();
    file.flush().unwrap();
    drop(file);
    native_pdf::verify(&input.0);
    let edited = Temp::new("edited.ppt");
    native_pdf::verify_replacement(&input.0, &edited.0, "日本語=台北語", |document| {
        let Content::Slides(slides) = document.content else {
            panic!("expected slides")
        };
        assert!(slides[0].title.starts_with("台北語"));
        assert!(slides[0].title.contains('🦀'));
    });

    let mut doc = formats::open(&input.0).unwrap();
    let size = SlideSize {
        width: 9_144_000,
        height: 6_858_000,
    };
    assert_eq!(doc.slide_size, size);
    let Content::Slides(slides) = &mut doc.content else {
        panic!("expected slides");
    };
    assert_eq!(slides.len(), 2);
    assert_eq!(slides[0].title, "日本語 中文 한국어 Tiếng Việt 🦀");
    assert_eq!(slides[0].legacy_text_flow, [2, 0]);
    assert_eq!(slides[0].body, "Café\nRésumé\nSeparate box");
    assert!(slides[0].hidden);
    assert_eq!(slides[0].background, Some([18, 80, 140]));
    assert_eq!(slides[0].legacy_shapes.len(), 22);
    assert!(
        slides[0].legacy_shapes[20..]
            .iter()
            .all(|shape| shape.hidden)
    );
    assert_eq!(
        slides[0].legacy_shapes[2].bounds,
        [2020., 2960., 200., 200.]
    );
    assert_eq!(slides[0].legacy_shapes[2].rotation, 60.);
    assert!(slides[0].legacy_shapes[3].outline.is_some());
    assert_eq!(slides[0].legacy_shapes[0].opacity, 128);
    assert_eq!(slides[0].legacy_shapes[1].rotation, 90.);
    assert_eq!(slides[0].legacy_shapes[1].color, Some([20, 180, 80]));
    let stroke = slides[0].legacy_shapes[1].stroke.as_ref().unwrap();
    assert_eq!(
        (stroke.color, stroke.width, stroke.dash.as_slice()),
        ([16, 32, 48, 255], 2., &[8., 6.][..])
    );
    assert_eq!(slides[0].notes, "Hidden slide note");
    assert!(slides[1].title.is_empty() && slides[1].body.is_empty());
    assert_eq!(slides[1].inherited_background, Some([220, 200, 170]));
    assert_eq!(
        slides[1].notes,
        "Speaker notes 日本語 中文 한국어 Tiếng Việt 🦀\nSecond line\nOther note"
    );
    assert!(!slides[1].hidden);
    let native = Temp::new("copy.ppt");
    slides[0].background = Some([90, 140, 25]);
    slides[0].title.push_str(" 更新");
    slides[0].body = "本文 🦀\nTiếng Việt\n別の欄も更新".into();
    slides[0].notes.clear();
    slides[0].hidden = false;
    slides[1].notes = "更新 日本語 中文 한국어 Tiếng Việt 🦀\nSecond line\nNative update 🦀".into();
    slides[1].hidden = true;
    slides.swap(0, 1);
    doc.slide_size = SlideSize {
        width: 9_145_000,
        height: 7_938_000,
    };
    formats::save(&mut doc, &native.0).unwrap();
    native_pdf::verify(&native.0);
    let adjusted = SlideSize {
        width: 9_145_588,
        height: 7_937_500,
    };
    assert_eq!(doc.slide_size, adjusted);
    let mut file = cfb::open(&native.0).unwrap();
    let mut pictures = Vec::new();
    file.open_stream("/Pictures")
        .unwrap()
        .read_to_end(&mut pictures)
        .unwrap();
    assert_eq!(pictures, b"preserved pictures stream");
    let mut updated_stream = Vec::new();
    file.open_stream("/PowerPoint Document")
        .unwrap()
        .read_to_end(&mut updated_stream)
        .unwrap();
    assert!(updated_stream.starts_with(&bytes) && updated_stream.len() > bytes.len());
    let reordered_range = show_range(1, 1);
    assert!(
        updated_stream[bytes.len()..]
            .windows(reordered_range.len())
            .any(|record| record == reordered_range)
    );
    assert!(
        updated_stream[bytes.len()..]
            .windows(b"Hidden direct body".len())
            .any(|window| window == b"Hidden direct body")
    );
    drop(file);
    let mut doc = formats::open(&native.0).unwrap();
    assert_eq!(doc.slide_size, adjusted);
    let mut engine = layout::TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    let (width, _, pixels) = engine.raster(&pages[0], 1.);
    assert_eq!(&pixels[..3], &[90, 140, 25]);
    for (x, y, expected) in [
        (210, 360, [145, 110, 28]),
        (350, 450, [20, 180, 80]),
        (265, 382, [180, 35, 150]),
        (95, 414, [40, 90, 220]),
        (165, 365, [33, 55, 201]),
        (115, 365, [90, 140, 25]),
        (120, 406, [200, 50, 140]),
        (141, 406, [90, 140, 25]),
        (104, 456, [90, 140, 25]),
        (125, 456, [110, 65, 215]),
        (565, 462, [90, 140, 25]),
        (565, 470, [40, 125, 215]),
        (585, 458, [40, 125, 215]),
        (600, 509, [90, 140, 25]),
        (600, 515, [35, 130, 190]),
        (582, 505, [35, 130, 190]),
        (60, 450, [190, 30, 70]),
        (39, 450, [190, 30, 70]),
        (47, 446, [190, 30, 70]),
        (81, 450, [190, 30, 70]),
        (600, 410, [190, 30, 70]),
        (600, 396, [190, 30, 70]),
        (600, 392, [90, 140, 25]),
        (670, 402, [30, 70, 205]),
        (680, 402, [90, 140, 25]),
        (693, 426, [30, 70, 205]),
        (660, 470, [180, 45, 90]),
        (670, 470, [90, 140, 25]),
        (683, 486, [180, 45, 90]),
        (55, 499, [170, 65, 120]),
        (137, 500, [45, 160, 110]),
        (137, 520, [45, 160, 110]),
        (138, 492, [90, 140, 25]),
        (185, 510, [190, 110, 35]),
        (185, 490, [90, 140, 25]),
        (255, 510, [40, 150, 185]),
        (280, 500, [40, 150, 185]),
        (320, 515, [205, 100, 50]),
        (350, 515, [20, 100, 210]),
        (27, 470, [90, 140, 25]),
        (27, 510, [90, 140, 25]),
        (87, 515, [90, 140, 25]),
    ] {
        let offset = ((y * width + x) * 4) as usize;
        assert!(
            pixels[offset..offset + 3]
                .iter()
                .zip(expected)
                .all(|(actual, expected)| actual.abs_diff(expected) <= 1),
            "pixel ({x}, {y}): got {:?}, expected {expected:?}",
            &pixels[offset..offset + 3],
        );
    }
    for (x, y) in [(255, 490), (229, 501)] {
        let offset = ((y * width + x) * 4) as usize;
        assert_ne!(&pixels[offset..offset + 3], &[40, 150, 185]);
    }
    let offset = ((515 * width + 370) * 4) as usize;
    assert_ne!(&pixels[offset..offset + 3], &[205, 100, 50]);
    let verify_gradient = |width, pixels: &[u8]| {
        let pixel = |x, y| {
            let offset = ((y * width + x) * 4) as usize;
            &pixels[offset..offset + 3]
        };
        let top = pixel(510, 507);
        let bottom = pixel(510, 528);
        assert!(
            top[2] > top[0] && bottom[0] > bottom[2],
            "{top:?} {bottom:?}"
        );
        assert_eq!(pixel(481, 503), pixel(479, 503));
        let focus = pixel(417, 517);
        let edge = pixel(465, 517);
        assert!(focus[0] > 220 && edge[2] > edge[0], "{focus:?} {edge:?}");
        assert_eq!(pixel(401, 502), pixel(399, 502));
    };
    verify_gradient(width, &pixels);
    let pdf = Temp::new("background.pdf");
    assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf.0).unwrap(), 0);
    let pdf_bytes = std::fs::read(&pdf.0).unwrap();
    assert!(pdf_bytes.starts_with(b"%PDF"));
    for command in [b"2 J\n", b"2 M\n"] {
        assert!(
            pdf_bytes
                .windows(command.len())
                .any(|window| window == command)
        );
    }
    assert_eq!(
        [pages[0].width, pages[0].height],
        adjusted.points().unwrap()
    );
    let Content::Slides(slides) = &mut doc.content else {
        panic!("expected slides");
    };
    assert_eq!(slides[0].legacy_ppt_id, Some(256));
    assert!(slides[0].title.is_empty());
    assert_eq!(slides[1].legacy_ppt_id, Some(257));
    assert_eq!(slides[1].title, "日本語 中文 한국어 Tiếng Việt 🦀 更新");
    assert_eq!(slides[1].body, "本文 🦀\nTiếng Việt\n別の欄も更新");
    assert!(slides[1].notes.is_empty());
    assert!(slides[0].hidden && !slides[1].hidden);
    assert_eq!(
        slides[0].notes,
        "更新 日本語 中文 한국어 Tiếng Việt 🦀\nSecond line\nNative update 🦀"
    );
    slides.swap(0, 1);
    slides[0].background = Some([18, 80, 140]);
    slides[0].title = "日本語 中文 한국어 Tiếng Việt 🦀".into();
    slides[0].body = "Café\nRésumé\nSeparate box".into();
    slides[0].notes = "Hidden slide note".into();
    slides[0].hidden = true;
    slides[1].notes =
        "Speaker notes 日本語 中文 한국어 Tiếng Việt 🦀\nSecond line\nOther note".into();
    slides[1].hidden = false;
    doc.slide_size = size;
    formats::save(&mut doc, &native.0).unwrap();
    let mut doc = formats::open(&native.0).unwrap();
    let Content::Slides(slides) = &mut doc.content else {
        panic!("expected slides");
    };
    assert_eq!(slides[0].notes, "Hidden slide note");
    assert!(slides[1].notes.ends_with("Other note"));
    slides[1].background = Some([1, 2, 3]);
    formats::save(&mut doc, &native.0).unwrap();
    let mut doc = formats::open(&native.0).unwrap();
    let Content::Slides(slides) = &mut doc.content else {
        panic!("expected slides");
    };
    assert_eq!(slides[1].background, Some([1, 2, 3]));
    assert_eq!(slides[1].inherited_background, Some([220, 200, 170]));
    slides[1].background = None;
    formats::save(&mut doc, &native.0).unwrap();
    let mut doc = formats::open(&native.0).unwrap();
    let Content::Slides(slides) = &mut doc.content else {
        panic!("expected slides");
    };
    assert_eq!(slides[1].background, None);
    assert_eq!(slides[1].inherited_background, Some([220, 200, 170]));
    slides[0].background = None;
    let before = std::fs::read(&native.0).unwrap();
    assert!(
        formats::save(&mut doc, &native.0)
            .unwrap_err()
            .contains("継承できる単色背景")
    );
    assert_eq!(std::fs::read(&native.0).unwrap(), before);
    let Content::Slides(slides) = &mut doc.content else {
        panic!("expected slides");
    };
    slides[0].background = Some([18, 80, 140]);
    slides[0].body = "This edit crosses the box boundary".into();
    let before = std::fs::read(&native.0).unwrap();
    assert!(
        formats::save(&mut doc, &native.0)
            .unwrap_err()
            .contains("複数の文字欄")
    );
    assert_eq!(std::fs::read(&native.0).unwrap(), before);
    let Content::Slides(slides) = &mut doc.content else {
        panic!("expected slides");
    };
    slides[0].body = "Café\nRésumé\nSeparate box".into();
    slides[1].title = "No existing title box".into();
    let before = std::fs::read(&native.0).unwrap();
    assert!(formats::save(&mut doc, &native.0).is_err());
    assert_eq!(std::fs::read(&native.0).unwrap(), before);
    let Content::Slides(slides) = &mut doc.content else {
        panic!("expected slides");
    };
    slides[1].title.clear();
    slides[0].title.push_str(" 編集");
    slides[1].notes.push_str("\nEdited note");
    doc.print.slide_handout = Handout::SpeakerNotes;
    doc.print.slide_print_hidden = true;
    doc.print.slide_print_frame = true;
    doc.print.slide_print_color = SlidePrintColor::Grayscale;
    formats::save(&mut doc, &native.0).unwrap();
    doc = formats::open(&native.0).unwrap();
    assert_eq!(doc.print.slide_handout, Handout::SpeakerNotes);
    assert!(doc.print.slide_print_hidden && doc.print.slide_print_frame);
    assert_eq!(doc.print.slide_print_color, SlidePrintColor::Grayscale);
    assert_eq!(layout::pages(&doc, &mut engine).unwrap().len(), 1);
    let print = layout::print_pages_for(&doc, &mut engine, layout::PrintScope::Workbook).unwrap();
    assert_eq!(print.len(), 2);
    assert!(print.iter().all(wxele::print_color::is_grayscale));
    assert!(
        print
            .iter()
            .all(|page| page.draws.iter().any(|draw| matches!(
                draw,
                layout::Draw::Path { fill: None, stroke: Some(stroke), .. } if stroke.width == 0.5
            )))
    );
    doc.print.slide_print_hidden = false;
    doc.print.slide_print_fit = false;
    doc.print.slide_print_color = SlidePrintColor::BlackWhite;
    formats::save(&mut doc, &native.0).unwrap();
    doc = formats::open(&native.0).unwrap();
    assert!(!doc.print.slide_print_hidden && doc.print.slide_print_frame);
    assert!(!doc.print.slide_print_fit);
    let mut deleted = doc.clone();
    let Content::Slides(slides) = &mut deleted.content else {
        unreachable!()
    };
    assert_eq!(slides[0].legacy_ppt_id, Some(257));
    slides.remove(0);
    slides[0].notes.push_str("\n削除後の追記");
    slides[0].hidden = false;
    let deletion = Temp::new("deleted.ppt");
    let old_stream_len = cfb::open(&native.0)
        .unwrap()
        .open_stream("/PowerPoint Document")
        .unwrap()
        .len() as usize;
    formats::save(&mut deleted, &deletion.0).unwrap();
    let mut stream = Vec::new();
    cfb::open(&deletion.0)
        .unwrap()
        .open_stream("/PowerPoint Document")
        .unwrap()
        .read_to_end(&mut stream)
        .unwrap();
    let updated_shows = named_shows(&[("発表", &[256, 256]), ("短縮版", &[])]);
    let updated_range = show_range(1, 1);
    assert!(
        stream[old_stream_len..]
            .windows(updated_range.len())
            .any(|record| record == updated_range)
    );
    assert!(
        stream[old_stream_len..]
            .windows(updated_shows.len())
            .any(|window| window == updated_shows)
    );
    let mut reopened = formats::open(&deletion.0).unwrap();
    let Content::Slides(slides) = &reopened.content else {
        unreachable!()
    };
    let Content::Slides(expected) = &deleted.content else {
        unreachable!()
    };
    assert_eq!(slides, expected);
    assert_eq!(slides.len(), 1);
    assert_eq!(slides[0].legacy_ppt_id, Some(256));
    assert!(slides[0].notes.ends_with("削除後の追記"));
    assert_eq!(
        layout::print_pages_for(&reopened, &mut engine, layout::PrintScope::Workbook)
            .unwrap()
            .len(),
        1
    );
    let contents = std::fs::read(&deletion.0).unwrap();
    formats::save(&mut reopened, &deletion.0).unwrap();
    assert_eq!(std::fs::read(&deletion.0).unwrap(), contents);
    let mut removed_range = doc.clone();
    let Content::Slides(slides) = &mut removed_range.content else {
        unreachable!()
    };
    slides.remove(1);
    let fallback = Temp::new("deleted-range.ppt");
    formats::save(&mut removed_range, &fallback.0).unwrap();
    stream.clear();
    cfb::open(&fallback.0)
        .unwrap()
        .open_stream("/PowerPoint Document")
        .unwrap()
        .read_to_end(&mut stream)
        .unwrap();
    assert!(
        stream[old_stream_len..]
            .windows(updated_range.len())
            .any(|record| record == updated_range)
    );
    formats::save(&mut doc, &output.0).unwrap();
    let saved = formats::open(&output.0).unwrap();
    let mut visible = saved.clone();
    let Content::Slides(slides) = &mut visible.content else {
        unreachable!()
    };
    slides[0].hidden = false;
    let rotated_pages = layout::pages(&visible, &mut layout::TextEngine::default()).unwrap();
    assert!(
        rotated_pages
            .iter()
            .flat_map(|page| &page.draws)
            .any(|draw| matches!(
                draw, layout::Draw::Glyph(glyph) if glyph.unicode == "日" && glyph.rotation == 270.
            ))
    );
    assert_eq!(saved.print.slide_handout, Handout::SpeakerNotes);
    assert!(saved.print.slide_print_frame && !saved.print.slide_print_hidden);
    assert!(!saved.print.slide_print_fit);
    assert_eq!(saved.print.slide_print_color, SlidePrintColor::BlackWhite);
    let package = wxele::formats::Package::read(&output.0).unwrap();
    let presentation = package.get("ppt/presentation.xml").unwrap();
    let slide_ids: Vec<_> = presentation
        .child("sldIdLst")
        .unwrap()
        .elements()
        .map(|slide| slide.attr("r:id").unwrap())
        .collect();
    let shows: Vec<_> = presentation
        .child("custShowLst")
        .unwrap()
        .elements()
        .collect();
    assert_eq!(shows[0].attr("name"), Some("発表"));
    let references: Vec<_> = shows[0]
        .child("sldLst")
        .unwrap()
        .elements()
        .map(|slide| slide.attr("r:id").unwrap())
        .collect();
    assert_eq!(references, [slide_ids[1], slide_ids[0], slide_ids[1]]);
    assert_eq!(shows[1].attr("name"), Some("短縮版"));
    let pres_props = package
        .parts
        .keys()
        .find(|part| part.contains("presProps"))
        .unwrap();
    let properties = package.get(pres_props).unwrap();
    let range = properties.child("showPr").unwrap().child("sldRg").unwrap();
    assert_eq!(
        (range.attr("st"), range.attr("end")),
        (Some("2"), Some("2"))
    );
    let mut reordered = formats::open(&output.0).unwrap();
    let Content::Slides(slides) = &mut reordered.content else {
        unreachable!()
    };
    slides.swap(0, 1);
    let reordered_path = Temp::new("reordered.pptx");
    formats::save(&mut reordered, &reordered_path.0).unwrap();
    let reordered_package = wxele::formats::Package::read(&reordered_path.0).unwrap();
    let properties = reordered_package.get(pres_props).unwrap();
    let range = properties.child("showPr").unwrap().child("sldRg").unwrap();
    assert_eq!(
        (range.attr("st"), range.attr("end")),
        (Some("1"), Some("1"))
    );

    let mut range_package = package.clone();
    let mut properties = range_package.get(pres_props).unwrap();
    properties
        .child_mut("showPr")
        .unwrap()
        .child_mut("sldRg")
        .unwrap()
        .set("st", "1");
    range_package.put(pres_props, &properties);
    let split_path = Temp::new("split-range.pptx");
    range_package.write(&split_path.0).unwrap();
    let mut split = formats::open(&split_path.0).unwrap();
    let fresh = wxele::model::Document::new(wxele::model::Kind::Presentation);
    let (Content::Slides(slides), Content::Slides(mut new_slides)) =
        (&mut split.content, fresh.content)
    else {
        unreachable!()
    };
    slides.insert(1, new_slides.remove(0));
    formats::save(&mut split, &split_path.0).unwrap();
    let split_package = wxele::formats::Package::read(&split_path.0).unwrap();
    let properties = split_package.get(pres_props).unwrap();
    let show_id = properties
        .child("showPr")
        .unwrap()
        .child("custShow")
        .unwrap()
        .attr("id");
    let presentation = split_package.get("ppt/presentation.xml").unwrap();
    let show = presentation
        .child("custShowLst")
        .unwrap()
        .elements()
        .find(|show| show.attr("id") == show_id)
        .unwrap();
    let listed: Vec<_> = show
        .child("sldLst")
        .unwrap()
        .elements()
        .map(|slide| slide.attr("r:id").unwrap())
        .collect();
    assert_eq!(listed, slide_ids);
    let mut named_doc = formats::open(&native.0).unwrap();
    named_doc.legacy_ppt_shows.as_mut().unwrap().selection = Some(
        wxele::slides::LegacyPptShowSelection::Named("短縮版".into()),
    );
    let named_path = Temp::new("named.pptx");
    formats::save(&mut named_doc, &named_path.0).unwrap();
    let named_package = wxele::formats::Package::read(&named_path.0).unwrap();
    let properties = named_package.get(pres_props).unwrap();
    assert_eq!(
        properties
            .child("showPr")
            .unwrap()
            .child("custShow")
            .unwrap()
            .attr("id"),
        shows[1].attr("id")
    );
    let mut repeat = formats::open(&native.0).unwrap();
    repeat.legacy_ppt_shows.as_mut().unwrap().selection =
        Some(wxele::slides::LegacyPptShowSelection::Named("発表".into()));
    let repeat_path = Temp::new("repeat.pptx");
    formats::save(&mut repeat, &repeat_path.0).unwrap();
    let exported = Temp::new("saved-show.pdf");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_wxele"))
        .args(["--export"])
        .arg(&repeat_path.0)
        .arg(&exported.0)
        .arg("--saved-show")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).starts_with("2 pages,"));
    assert!(std::fs::read(&exported.0).unwrap().starts_with(b"%PDF-"));
    let export_show = |name: &str, extra: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_wxele"))
            .arg("--export")
            .arg(&repeat_path.0)
            .arg(&exported.0)
            .args(["--show", name])
            .args(extra)
            .output()
            .unwrap()
    };
    for (name, pages, extra) in [
        ("短縮版", "1 pages,", &["--include-hidden-slides"][..]),
        ("発表", "3 pages,", &["--include-hidden-slides"][..]),
        (
            "発表",
            "2 pages,",
            &["--include-hidden-slides", "--pages", "2-3"][..],
        ),
    ] {
        let exported = export_show(name, extra);
        assert!(
            exported.status.success(),
            "{}",
            String::from_utf8_lossy(&exported.stderr)
        );
        assert!(String::from_utf8_lossy(&exported.stdout).starts_with(pages));
    }
    let before = std::fs::read(&exported.0).unwrap();
    let invalid = export_show("存在しないショー", &[]);
    assert!(!invalid.status.success());
    assert_eq!(std::fs::read(&exported.0).unwrap(), before);
    let rendered = Temp::new("saved-show.png");
    let render_show = |name: &str, page: &str| {
        std::process::Command::new(env!("CARGO_BIN_EXE_wxele"))
            .arg("--render")
            .arg(&repeat_path.0)
            .arg(&rendered.0)
            .args(["--show", name, "--include-hidden-slides", "--page", page])
            .output()
            .unwrap()
    };
    let render_page = |name, page| {
        let output = render_show(name, page);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        std::fs::read(&rendered.0).unwrap()
    };
    let first = render_page("発表", "1");
    let second = render_page("発表", "2");
    assert!(first.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_ne!(first, second);
    assert_eq!(first, render_page("発表", "3"));
    assert_eq!(second, render_page("短縮版", "1"));
    assert!(!render_show("発表", "4").status.success());
    assert_eq!(std::fs::read(&rendered.0).unwrap(), second);
    let mut edited_pptx = formats::open(&named_path.0).unwrap();
    let Content::Slides(slides) = &mut edited_pptx.content else {
        unreachable!()
    };
    slides.remove(0);
    formats::save(&mut edited_pptx, &named_path.0).unwrap();
    let updated = wxele::formats::Package::read(&named_path.0).unwrap();
    let root = updated.get("ppt/presentation.xml").unwrap();
    let active: Vec<_> = root.child("custShowLst").unwrap().elements().collect();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].attr("name"), Some("発表"));
    let listed: Vec<_> = active[0]
        .child("sldLst")
        .unwrap()
        .elements()
        .map(|slide| slide.attr("r:id").unwrap())
        .collect();
    assert_eq!(listed, [slide_ids[1], slide_ids[1]]);
    let settings = updated.get(pres_props).unwrap();
    assert!(settings.child("showPr").unwrap().child("sldAll").is_some());
    assert_eq!(settings.child("prnPr").unwrap().attr("clrMode"), Some("bw"));
    for hidden in [
        "Hidden direct body",
        "Hidden outline body",
        "Hidden notes body",
    ] {
        assert!(
            !package
                .parts
                .values()
                .any(|part| String::from_utf8_lossy(part).contains(hidden))
        );
    }
    assert!(package.parts.iter().any(|(part, bytes)| {
        let xml = String::from_utf8_lossy(bytes);
        part.starts_with("ppt/slides/")
            && part.ends_with(".xml")
            && xml.contains("prst=\"ellipse\"")
            && xml.contains("14B450")
            && xml.contains("102030")
            && xml.contains("a:custDash")
            && xml.contains("rot=\"5400000\"")
            && xml.contains("cx=\"1905000\"")
            && xml.contains("x=\"3206750\" y=\"4699000\"")
            && xml.contains("rot=\"3600000\"")
            && xml.contains("a:custGeom")
            && xml.contains("a:cubicBezTo")
            && xml.contains("285ADC")
            && xml.contains("prst=\"rtTriangle\"")
            && xml.contains("flipH=\"1\"")
            && xml.contains("x=\"250000\" y=\"0\"")
            && xml.contains("C8328C")
            && xml.contains("6E41D7")
            && xml.contains("287DD7")
            && xml.contains("2382BE")
            && xml.matches("<p:cxnSp>").count() == 4
            && xml.matches("<a:stCxn").count() == 1
            && xml.matches("<a:endCxn").count() == 2
            && xml.contains("<a:stCxn id=\"4\" idx=\"3\"")
            && xml.contains("<a:endCxn id=\"6\" idx=\"1\"")
            && xml.contains("<a:endCxn id=\"10\" idx=\"1\"")
            && xml.contains("<a:cxn ang=\"5400000\"><a:pos x=\"762000\" y=\"508000\"")
            && xml.contains("B42D5A")
            && xml.contains("AA4178")
            && xml.contains("2DA06E")
            && xml.contains("BE6E23")
            && xml.contains("2896B9")
            && xml.contains("<a:gradFill rotWithShape=\"0\"")
            && xml.contains("<a:gradFill rotWithShape=\"1\"")
            && xml.matches("name=\"rect\" hidden=\"1\"").count() == 2
            && xml.contains("<a:fillToRect l=\"25000\" t=\"50000\" r=\"75000\" b=\"50000\"")
            && xml.contains("<a:path w=\"1000000\" h=\"1000000\" stroke=\"0\"")
            && xml.contains("<a:path w=\"1000000\" h=\"1000000\" fill=\"none\"")
            && xml.contains("prst=\"line\"")
            && xml.contains("<a:headEnd type=\"triangle\" w=\"lg\" len=\"med\"")
            && xml.contains("<a:ln w=\"38100\" cap=\"sq\"")
            && xml.contains("<a:miter lim=\"200000\"")
            && xml.contains("<a:ds d=\"300000\" sp=\"200000\"")
            && xml.contains("<a:ds d=\"100000\" sp=\"400000\"")
            && xml.contains("<a:tailEnd type=\"diamond\" w=\"med\" len=\"sm\"")
            && xml.contains("x=\"250000\" y=\"375000\"")
            && xml
                .find("14B450")
                .zip(xml.find("B42396"))
                .is_some_and(|(ellipse, child)| ellipse < child)
    }));
    assert_eq!(saved.slide_size, size);
    let Content::Slides(slides) = &saved.content else {
        panic!("expected slides");
    };
    assert_eq!(slides.len(), 2);
    assert_eq!(slides[1].background, Some([220, 200, 170]));
    assert_eq!(slides[0].title, "日本語 中文 한국어 Tiếng Việt 🦀 編集");
    assert_eq!(slides[0].body, "Café\nRésumé\nSeparate box");
    assert!(slides[0].hidden);
    assert_eq!(slides[0].notes, "Hidden slide note");
    assert_eq!(
        slides[1].notes,
        "Speaker notes 日本語 中文 한국어 Tiếng Việt 🦀\nSecond line\nOther note\nEdited note"
    );
    let pages = layout::pages(&saved, &mut layout::TextEngine::default()).unwrap();
    assert_eq!((pages[0].width, pages[0].height), (720., 540.));
    let mut visible = saved.clone();
    let Content::Slides(slides) = &mut visible.content else {
        panic!("expected slides");
    };
    slides[0].hidden = false;
    let pages = layout::pages(&visible, &mut engine).unwrap();
    let (width, _, pixels) = engine.raster(&pages[0], 1.);
    verify_gradient(width, &pixels);
    for y in [470, 510] {
        let offset = ((y * width + 27) * 4) as usize;
        assert_eq!(&pixels[offset..offset + 3], &[18, 80, 140]);
    }
    let offset = ((414 * width + 95) * 4) as usize;
    assert_eq!(&pixels[offset..offset + 3], &[40, 90, 220]);
    let offset = ((365 * width + 165) * 4) as usize;
    assert_eq!(&pixels[offset..offset + 3], &[33, 55, 201]);
    let offset = ((406 * width + 120) * 4) as usize;
    assert_eq!(&pixels[offset..offset + 3], &[200, 50, 140]);
    let offset = ((456 * width + 125) * 4) as usize;
    assert_eq!(&pixels[offset..offset + 3], &[110, 65, 215]);
    let offset = ((456 * width + 104) * 4) as usize;
    assert_eq!(&pixels[offset..offset + 3], &[18, 80, 140]);
    let offset = ((458 * width + 585) * 4) as usize;
    assert_eq!(&pixels[offset..offset + 3], &[40, 125, 215]);
    let offset = ((505 * width + 582) * 4) as usize;
    assert_eq!(&pixels[offset..offset + 3], &[35, 130, 190]);
    for (x, y) in [
        (60, 450),
        (39, 450),
        (47, 446),
        (81, 450),
        (600, 410),
        (600, 396),
    ] {
        let offset = ((y * width + x) * 4) as usize;
        assert_eq!(&pixels[offset..offset + 3], &[190, 30, 70]);
    }
    let offset = ((392 * width + 600) * 4) as usize;
    assert_eq!(&pixels[offset..offset + 3], &[18, 80, 140]);
    for (x, y) in [(670, 402), (693, 426)] {
        let offset = ((y * width + x) * 4) as usize;
        assert_eq!(&pixels[offset..offset + 3], &[30, 70, 205]);
    }
    for (x, y) in [(660, 470), (683, 486)] {
        let offset = ((y * width + x) * 4) as usize;
        assert_eq!(&pixels[offset..offset + 3], &[180, 45, 90]);
    }
    let offset = ((499 * width + 55) * 4) as usize;
    assert_eq!(&pixels[offset..offset + 3], &[170, 65, 120]);
    for (x, y) in [(137, 500), (137, 520)] {
        let offset = ((y * width + x) * 4) as usize;
        assert_eq!(&pixels[offset..offset + 3], &[45, 160, 110]);
    }
    let offset = ((510 * width + 185) * 4) as usize;
    assert_eq!(&pixels[offset..offset + 3], &[190, 110, 35]);
    for (x, y) in [(255, 510), (280, 500)] {
        let offset = ((y * width + x) * 4) as usize;
        assert_eq!(&pixels[offset..offset + 3], &[40, 150, 185]);
    }
    for (x, expected) in [(320, [205, 100, 50]), (350, [20, 100, 210])] {
        let offset = ((515 * width + x) * 4) as usize;
        assert_eq!(&pixels[offset..offset + 3], &expected);
    }
    let printed = layout::print_pages_for(
        &saved,
        &mut layout::TextEngine::default(),
        layout::PrintScope::Workbook,
    )
    .unwrap();
    let printed_text: String = printed
        .iter()
        .flat_map(|page| &page.draws)
        .filter_map(|draw| match draw {
            layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(printed_text.contains("Edited note"));
    assert!(!printed_text.contains("Hidden slide note"));

    // A bad edit pointer must not silently import obsolete or removed slides.
    let mut file = cfb::open_rw(&input.0).unwrap();
    current_user[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
    file.create_stream("/Current User")
        .unwrap()
        .write_all(&current_user)
        .unwrap();
    file.flush().unwrap();
    drop(file);
    assert!(formats::open(&input.0).is_err());
}

#[test]
fn legacy_linear_background_reaches_preview_pdf_and_pptx() {
    let recovered: wxele::model::SlideBackgroundGradient = serde_json::from_str(
        r#"{"angle":270.0,"scaled":false,"colors":[[255,0,0,255],[0,0,255,128]]}"#,
    )
    .unwrap();
    assert_eq!(
        recovered.stops,
        [(0, [255, 0, 0, 255]), (100_000, [0, 0, 255, 128])]
    );
    verify_gradient_background(false, 0, false);
    verify_gradient_background(true, 0, false);
    verify_gradient_background(true, 25, false);
    verify_gradient_background(false, -25, false);
    verify_gradient_background(false, 100, false);
    verify_gradient_background(false, 0, true);
}

fn verify_gradient_background(custom_stops: bool, focus: i32, radial: bool) {
    let mut bytes = Vec::new();
    let mut sizes = [0; 40];
    sizes[..4].copy_from_slice(&5760u32.to_le_bytes());
    sizes[4..8].copy_from_slice(&4320u32.to_le_bytes());
    let mut deck = Vec::new();
    append(&mut deck, 1001, 1, &sizes);
    let mut list = Vec::new();
    let mut persist = [0; 20];
    persist[..4].copy_from_slice(&2u32.to_le_bytes());
    persist[12..16].copy_from_slice(&256u32.to_le_bytes());
    append(&mut list, 1011, 0, &persist);
    append(&mut deck, 4080, 0xf, &list);
    let deck = append(&mut bytes, 1000, 0xf, &deck);

    let mut shape = Vec::new();
    let shape_atom = [1u32.to_le_bytes(), (1u32 << 10).to_le_bytes()].concat();
    append(&mut shape, 0xf00a, 2, &shape_atom);
    let mut props = Vec::new();
    for (id, value) in [
        (0x180u16, if radial { 5u32 } else { 4 }),
        (0x181, u32::from_le_bytes([255, 0, 0, 0])),
        (0x183, u32::from_le_bytes([0, 0, 255, 0])),
        (0x184, 32768),
        (0x18c, focus as u32),
    ] {
        props.extend(id.to_le_bytes());
        props.extend(value.to_le_bytes());
    }
    if radial {
        for (id, value) in [
            (0x18du16, 16_384u32),
            (0x18e, 32_768),
            (0x18f, 16_384),
            (0x190, 32_768),
        ] {
            props.extend(id.to_le_bytes());
            props.extend(value.to_le_bytes());
        }
    }
    let options = if radial {
        0x93
    } else if custom_stops {
        let mut stops = vec![3, 0, 3, 0, 8, 0];
        for (position, color) in [
            (65_536u32, [0, 0, 255, 0]),
            (16_384, [0, 255, 0, 0]),
            (0, [255, 0, 0, 0]),
        ] {
            stops.extend(color);
            stops.extend(position.to_le_bytes());
        }
        // A different complex property precedes the custom color array.
        props.extend(0x8189u16.to_le_bytes());
        props.extend(4u32.to_le_bytes());
        props.extend(0x8197u16.to_le_bytes());
        props.extend((stops.len() as u32).to_le_bytes());
        props.extend([65, 0, 0, 0]);
        props.extend(stops);
        0x73
    } else {
        0x53
    };
    append(&mut shape, 0xf00b, options, &props);
    let mut art = Vec::new();
    append(&mut art, 0xf004, 0xf, &shape);
    let mut drawing = Vec::new();
    append(&mut drawing, 0xf002, 0xf, &art);
    let mut textbox = Vec::new();
    append(&mut textbox, 3999, 0, &0u32.to_le_bytes());
    append(&mut textbox, 4008, 0, b"Gradient");
    let mut text_shape = Vec::new();
    append(&mut text_shape, 0xf00b, 0x13, &[0x88, 0, 2, 0, 0, 0]);
    append(&mut text_shape, 0xf00d, 0, &textbox);
    append(&mut drawing, 0xf004, 0xf, &text_shape);
    let mut slide = Vec::new();
    append(&mut slide, 1007, 2, &[0; 24]);
    append(&mut slide, 1036, 0xf, &drawing);
    let slide = append(&mut bytes, 1006, 0xf, &slide);
    let latest = edit(&mut bytes, 0, &[(1, deck), (2, slide)]);
    let mut user = [0; 24];
    user[..4].copy_from_slice(&20u32.to_le_bytes());
    user[4..8].copy_from_slice(&0xe391_c05fu32.to_le_bytes());
    user[8..12].copy_from_slice(&latest.to_le_bytes());
    let mut current_user = Vec::new();
    append(&mut current_user, 4086, 0, &user);
    let input = Temp::new("gradient.ppt");
    let mut file = cfb::create(&input.0).unwrap();
    file.create_stream("/PowerPoint Document")
        .unwrap()
        .write_all(&bytes)
        .unwrap();
    file.create_stream("/Current User")
        .unwrap()
        .write_all(&current_user)
        .unwrap();
    file.flush().unwrap();
    drop(file);

    let mut doc = formats::open(&input.0).unwrap();
    let output = Temp::new("gradient.pptx");
    formats::save(&mut doc, &output.0).unwrap();
    for path in [&input.0, &output.0] {
        let mut engine = layout::TextEngine::default();
        let reopened = formats::open(path).unwrap();
        let pages = layout::pages(&reopened, &mut engine).unwrap();
        assert_eq!(
            pages[0]
                .draws
                .iter()
                .filter(|draw| matches!(draw, layout::Draw::GradientFill { .. }))
                .count(),
            1
        );
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw, layout::Draw::Glyph(glyph) if glyph.unicode == "G" && glyph.rotation == 270.
        )));
        let layout::Draw::GradientFill {
            geometry, stops, ..
        } = &pages[0].draws[1]
        else {
            panic!("expected gradient");
        };
        if radial {
            assert!(
                matches!(geometry, layout::GradientGeometry::Radial { center: [x, y], .. }
                if (*x - 180.).abs() < 0.01 && (*y - 270.).abs() < 0.01)
            );
        } else {
            assert!(
                matches!(geometry, layout::GradientGeometry::Linear([[x1, y1], [x2, y2]]) if (x1-x2).abs()<0.01 && y1>y2)
            );
        }
        let red = [255, 0, 0, 255];
        let blue = [0, 0, 255, 128];
        let green = [0, 255, 0, 223];
        let expected = match focus {
            25 => vec![
                (0, red),
                (18_750, green),
                (75_000, blue),
                (93_750, green),
                (100_000, red),
            ],
            -25 => vec![(0, blue), (25_000, red), (100_000, blue)],
            100 => vec![(0, blue), (100_000, red)],
            _ if custom_stops => vec![(0, red), (25_000, green), (100_000, blue)],
            _ => vec![(0, red), (100_000, blue)],
        };
        assert_eq!(*stops, expected);
        let (width, height, rgb) = engine.raster(&pages[0], 1.);
        let top = &rgb[0..3];
        let bottom_at = ((height as usize - 1) * width as usize) * 4;
        let bottom = &rgb[bottom_at..bottom_at + 3];
        let dominant = |rgb: &[u8], color: [u8; 4]| {
            if color == red {
                rgb[0] > rgb[2]
            } else {
                rgb[2] > rgb[0]
            }
        };
        if radial {
            let center_at = ((height as usize / 2) * width as usize + width as usize / 4) * 4;
            let corner_at = (width as usize * height as usize - 1) * 4;
            assert!(dominant(&rgb[center_at..center_at + 3], red));
            assert!(dominant(&rgb[corner_at..corner_at + 3], blue));
        } else {
            assert!(dominant(top, expected.last().unwrap().1));
            assert!(dominant(bottom, expected[0].1));
        }
        if custom_stops {
            let position = expected[1].0 as usize;
            let sample = (height as usize * (100_000 - position) / 100_000) * width as usize * 4;
            let [r, g, b] = rgb[sample..sample + 3] else {
                unreachable!()
            };
            assert!(g > 240 && r < 50 && b < 50);
        }
        let pdf = Temp::new("gradient.pdf");
        assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf.0).unwrap(), 0);
        let shading = if radial {
            b"/ShadingType 3"
        } else {
            b"/ShadingType 2"
        };
        assert!(
            std::fs::read(&pdf.0)
                .unwrap()
                .windows(shading.len())
                .any(|bytes| bytes == shading)
        );
    }
}

#[test]
fn legacy_ppt_keeps_custom_handout_paper_when_editing_and_converting() {
    use wxele::model::{Document, Kind, PageMargins};

    let binary = Temp::new("handout-paper.ppt");
    let modern = Temp::new("handout-paper.pptx");
    let mut doc = Document::new(Kind::Presentation);
    doc.print.slide_handout = Handout::Four;
    doc.print.slide_handout_vertical = true;
    doc.print.copies = 3;
    doc.print.custom_paper = Some([432., 612.]);
    doc.print.landscape = true;
    doc.print.margins = Some(PageMargins {
        left: 20.,
        right: 41.,
        top: 31.,
        bottom: 51.,
        header: 6.,
        footer: 8.,
    });
    formats::save(&mut doc, &binary.0).unwrap();

    let mut doc = formats::open(&binary.0).unwrap();
    assert_eq!(doc.print.custom_paper, Some([432., 612.]));
    assert_eq!(doc.print.copies, 3);
    let streams = || {
        let mut compound = cfb::open(&binary.0).unwrap();
        ["/PowerPoint Document", "/Current User"].map(|name| {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut compound.open_stream(name).unwrap(), &mut bytes)
                .unwrap();
            bytes
        })
    };
    let original_streams = streams();
    doc.print.landscape = false;
    doc.print.copies = 4;
    formats::save(&mut doc, &binary.0).unwrap();
    assert_eq!(streams(), original_streams);
    let expected = doc.print.clone();
    let mut doc = formats::open(&binary.0).unwrap();
    assert_eq!(doc.print, expected);
    formats::save(&mut doc, &modern.0).unwrap();

    for path in [&binary.0, &modern.0] {
        let doc = formats::open(path).unwrap();
        assert_eq!(doc.print, expected);
        let pages = layout::print_pages_for(
            &doc,
            &mut layout::TextEngine::default(),
            layout::PrintScope::Workbook,
        )
        .unwrap();
        assert_eq!((pages[0].width, pages[0].height), (432., 612.));
        assert_eq!(pages.len(), 1);
    }

    let mut doc = formats::open(&binary.0).unwrap();
    doc.print = Document::new(Kind::Presentation).print;
    formats::save(&mut doc, &binary.0).unwrap();
    assert_eq!(
        formats::open(&binary.0).unwrap().print,
        Document::new(Kind::Presentation).print
    );
    assert!(!cfb::open(&binary.0).unwrap().exists("/Wxele.PrintPaper"));
}

#[test]
fn canonical_pptx_list_paragraphs_convert_to_native_ppt() {
    use wxele::model::{Document, Kind};

    let modern = Temp::new("outline.pptx");
    let legacy = Temp::new("outline.ppt");
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    let slide = &mut slides[0];
    slide.title = "項目".into();
    let body = "日本語 🦀\n한국어\nTiếng Việt\n ";
    slide.body = body.into();
    slide.legacy_outline_levels = vec![2, 0, 1, 3];
    slide.legacy_outline_bullets = vec![Some('◆'), None, Some('○'), Some('■')];
    formats::save(&mut doc, &modern.0).unwrap();
    let mut doc = formats::open(&modern.0).unwrap();
    formats::save(&mut doc, &legacy.0).unwrap();
    let reopened = formats::open(&legacy.0).unwrap();
    let Content::Slides(slides) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(slides[0].body, body);
    assert_eq!(slides[0].legacy_outline_levels, [2, 0, 1, 3]);
    assert_eq!(
        slides[0].legacy_outline_bullets,
        [Some('◆'), None, Some('○'), Some('■')]
    );
    let mut engine = layout::TextEngine::default();
    for path in [&modern.0, &legacy.0] {
        let mut saved = formats::open(path).unwrap();
        for handout in [Handout::Single, Handout::Outline] {
            saved.print.slide_handout = handout;
            let pages =
                layout::print_pages_for(&saved, &mut engine, layout::PrintScope::Workbook).unwrap();
            assert_eq!(pages.len(), 1);
            let glyph = |text| {
                pages[0]
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        layout::Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing {text} for {path:?}, {handout:?}"))
            };
            let first = glyph("◆");
            let last = glyph("○");
            let unmarked = glyph("한");
            assert!(first.y < unmarked.y && unmarked.y < last.y);
            if handout == Handout::Outline {
                let trailing = glyph("■");
                assert!(trailing.y > last.y && trailing.x > first.x);
                assert!(first.x > last.x && last.x > unmarked.x);
            }
        }
    }
}
