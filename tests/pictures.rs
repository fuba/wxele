use image::ImageEncoder;
use std::{
    io::Cursor,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use wxele::{
    formats::{self, Element, Node, Package},
    layout::{self, Draw, Page, TextEngine},
    model::*,
    pictures::{self, RasterImage},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);

#[test]
fn two_cell_drawing_anchor_keeps_fractional_size_near_sheet_limits() {
    let mut sheet = Sheet::new("Sheet");
    sheet.heights.insert(1_048_574, 15.25);
    sheet.hidden_rows.insert(1_048_575);
    sheet.widths.insert(16_382, 20.015625);
    sheet.hidden_columns.insert(16_383);
    let from = AnchorPoint {
        row: 1_048_574,
        column: 16_382,
        x_offset: 0.125,
        y_offset: 0.25,
    };
    let to = AnchorPoint {
        row: 1_048_576,
        column: 16_384,
        x_offset: 0.25,
        y_offset: 0.5,
    };
    let [_, _, width, height] = DrawingAnchor::TwoCell { from, to }.bounds(&sheet).unwrap();
    assert_eq!([width, height], [20.140625, 15.5]);
}

#[test]
fn sheet_coordinates_round_after_applying_fractional_row_overrides() {
    let mut sheet = Sheet::new("Sheet");
    sheet.default_row_height = 16.25;
    sheet.heights.insert(1, 15.25);
    assert_eq!(sheet.row_y(1_048_575), 17_039_326.);
}

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "wxele-picture-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn png(w: u32, h: u32, data: &[u8]) -> Vec<u8> {
    let mut bytes = vec![];
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(data, w, h, image::ExtendedColorType::Rgba8)
        .unwrap();
    bytes
}
#[test]
fn xlsx_header_and_footer_pictures_survive_save_and_render_at_print_scale() {
    let temp = Temp::new();
    let input = temp.0.join("header-picture.xlsx");
    let mut document = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        panic!()
    };
    let print = &mut sheets[0].print;
    print.range = "A1:C1".into();
    print.column_breaks = vec![1, 2];
    print.fit_width = false;
    print.scale = 0.5;
    print.header = "&L日本語&G".into();
    print.footer = "&R&G".into();
    formats::save(&mut document, &input).unwrap();
    let mut package = Package::read(&input).unwrap();
    let sheet = "xl/worksheets/wxele-sheet1.xml";
    let mut worksheet = package.get(sheet).unwrap();
    let drawing = worksheet.new_child("legacyDrawingHF").with("r:id", "rId1");
    worksheet.push(drawing);
    let drawing = worksheet
        .new_child("drawingHF")
        .with("r:id", "rId2")
        .with("lho", " 7 ")
        .with("cho", "7")
        .with("chf", "7")
        .with("rhe", "7");
    worksheet.push(drawing);
    let header_footer = worksheet.child_mut("headerFooter").unwrap();
    header_footer.set("differentOddEven", "1");
    header_footer.set("differentFirst", "1");
    header_footer.push(header_footer.value_child("evenHeader", "&L日本語&G&R&G"));
    header_footer.push(header_footer.value_child("evenFooter", "&C&G"));
    header_footer.push(header_footer.value_child("firstHeader", "&R&G"));
    header_footer.push(header_footer.value_child("firstFooter", "&L&G"));
    package.put(sheet, &worksheet);
    let drawing = "xl/drawings/header.vml";
    let drawing_xml = br##"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office">
      <v:shape id="LH" style="width:40pt;height:20pt"><v:imagedata o:relid="rId1" cropleft="32768f"/></v:shape>
      <v:shape id="LHEVEN" style="width:40pt;height:20pt"><v:imagedata o:relid="rId1" cropleft="32768f" grayscale="True"/></v:shape>
      <v:shape id="CH" style="width:80pt;height:20pt"><v:imagedata o:relid="rId1"/></v:shape>
      <v:shapetype id="_x0000_t75" filled="f"/>
      <v:shape id="RF" fillcolor="#123456" style="width:30pt;height:12pt;rotation:-90;flip:x"><v:imagedata o:relid="rId1" cropright="-50%" bilevel="t" grayscale="1" chromakey="#14283c"/></v:shape>
      <v:shape id="CFEVEN" type="#_x0000_t75" style="width:36pt;height:16pt"><v:imagedata o:relid="rId1" cropleft="-32768f" chromakey="#00ff00"/></v:shape>
      <v:shape id="RHFIRST" style="width:48pt;height:24pt"><v:imagedata o:relid="rId1"/></v:shape>
      <v:shape id="LFFIRST" style="width:54pt;height:14pt"><v:imagedata o:relid="rId1"/></v:shape>
    </xml>"##;
    let rel = |kind, target| {
        format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{target}"/></Relationships>"#).into_bytes()
    };
    package.parts.insert(
        "xl/worksheets/_rels/wxele-sheet1.xml.rels".into(),
        br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
          <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/header.vml"/>
          <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/header.xml"/>
        </Relationships>"#.to_vec(),
    );
    package.parts.insert(
        "xl/drawings/_rels/header.vml.rels".into(),
        rel("image", "../media/logo.png"),
    );
    package.parts.insert(drawing.into(), drawing_xml.to_vec());
    let modern_drawing = "xl/drawings/header.xml";
    let modern_xml = br#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"
      xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
      <xdr:absoluteAnchor><xdr:pos x="0" y="0"/><xdr:ext cx=" 254000 " cy=" 152400 "/>
        <xdr:pic><xdr:nvPicPr><xdr:cNvPr id=" 7 " name="Logo"/><xdr:cNvPicPr/></xdr:nvPicPr>
          <xdr:blipFill><a:blip r:embed="rId1"><a:grayscl/><a:biLevel thresh="60000"/><a:alphaModFix amt="25000"/><a:alphaInv/><a:alphaBiLevel thresh="60%"/><a:alphaModFix amt="25000"/><a:clrChange useA="0"><a:clrFrom><a:srgbClr val="FFFFFF"/></a:clrFrom><a:clrTo><a:srgbClr val="0000FF"><a:alpha val="100000"/></a:srgbClr></a:clrTo></a:clrChange><a:clrChange><a:clrFrom><a:srgbClr val="0000FF"><a:alpha val="25000"/></a:srgbClr></a:clrFrom><a:clrTo><a:schemeClr val="accent1"><a:alpha val="20%"/></a:schemeClr></a:clrTo></a:clrChange></a:blip><a:srcRect l="-50%" r=" 50000 "/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill>
          <xdr:spPr><a:xfrm flipH=" 1 " rot=" 10800000 "/><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr>
        </xdr:pic><xdr:clientData/>
      </xdr:absoluteAnchor>
    </xdr:wsDr>"#;
    package
        .parts
        .insert(modern_drawing.into(), modern_xml.to_vec());
    package.parts.insert(
        "xl/drawings/_rels/header.xml.rels".into(),
        rel("image", "../media/logo.png"),
    );
    package.parts.insert(
        "xl/media/logo.png".into(),
        png(2, 1, &[0, 255, 0, 255, 20, 40, 60, 193]),
    );
    let theme_part = "xl/theme/theme1.xml";
    let theme = |rgb| {
        format!(r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:clrScheme name="Test"><a:accent1><a:srgbClr val="{rgb}"/></a:accent1></a:clrScheme></a:themeElements></a:theme>"#).into_bytes()
    };
    package.parts.insert(theme_part.into(), theme("FF0000"));
    package.write(&input).unwrap();
    let mut document = formats::open(&input).unwrap();
    let output = temp.0.join("saved.xlsx");
    formats::save(&mut document, &output).unwrap();
    let saved = Package::read(&output).unwrap();
    assert_eq!(saved.parts[drawing], drawing_xml);
    assert_eq!(saved.parts[modern_drawing], modern_xml);
    assert_eq!(
        saved.parts["xl/media/logo.png"],
        package.parts["xl/media/logo.png"]
    );
    let reopened = formats::open(&output).unwrap();
    let mut pictures_only = reopened.clone();
    let Content::Sheets(sheets) = &mut pictures_only.content else {
        unreachable!()
    };
    sheets[0].print = PrintSettings::default();
    let mut report = Sheet::new("集計");
    report.print.range = "A1".into();
    sheets.push(report);
    let mut engine = TextEngine::default();
    for pages in [
        layout::pages(&pictures_only, &mut engine).unwrap(),
        layout::print_pages_for(&pictures_only, &mut engine, layout::PrintScope::Workbook).unwrap(),
    ] {
        assert_eq!(pages.len(), 2);
        assert!(
            pages[0]
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Image { .. }))
        );
        assert_eq!(pages[1].label, "集計");
    }
    let Content::Sheets(sheets) = &mut pictures_only.content else {
        unreachable!()
    };
    sheets[0].print.draft = true;
    sheets[0].print.header = "&L&G".into();
    let draft =
        layout::print_pages_for(&pictures_only, &mut engine, layout::PrintScope::Workbook).unwrap();
    assert_eq!(draft.len(), 1);
    assert_eq!(draft[0].label, "集計");
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 3);
    for (index, page) in pages.into_iter().enumerate() {
        let mut images = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Image {
                    x,
                    y,
                    w,
                    h,
                    rotation,
                    image,
                } => Some((*x, *y, *w, *h, *rotation, image)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(images.len(), 3);
        let modern_index = images.iter().position(|image| image.2 == 10.).unwrap();
        let (x, _, width, height, rotation, raster) = images.remove(modern_index);
        assert_eq!((width, height, rotation), (10., 6., 180.));
        assert_eq!(raster.pixels, [255, 0, 0, 51, 0, 0, 0, 0]);
        let right = if index == 1 {
            page.width - 36.
        } else {
            (page.width + width) / 2.
        };
        assert!((x + width - right).abs() < 0.02);
        let [
            (header_x, header_y, hw, hh, _, logo),
            (footer_x, footer_y, fw, fh, angle, footer),
        ] = images.as_slice()
        else {
            panic!()
        };
        if index == 0 {
            assert_eq!((*hw, *hh, *fw, *fh), (24., 12., 27., 7.));
            assert!((header_x + hw - (page.width - 36.)).abs() < 0.02);
            assert!((*footer_x - 36.).abs() < 0.02);
            continue;
        }
        assert_eq!((logo.width, logo.height), (1, 1));
        assert_eq!((footer.width, footer.height), (3, 1));
        assert!(*header_x > 36. && *header_y < 36.);
        if index == 1 {
            assert_eq!((*hw, *hh, *fw, *fh), (20., 10., 18., 8.));
            assert!(matches!(logo.pixels.as_slice(), [r, g, b, 193]
                if r == g && g == b && (36..=38).contains(r)));
            assert_eq!(footer.pixels, [0, 0, 0, 0, 0, 0, 0, 0, 20, 40, 60, 193]);
            assert!((footer_x + fw / 2. - page.width / 2.).abs() < 0.02);
            continue;
        }
        assert_eq!(logo.pixels, [20, 40, 60, 193]);
        assert_eq!((*hw, *hh, *fw, *fh), (20., 10., 15., 6.));
        assert_eq!(
            footer.pixels,
            [
                0x12, 0x34, 0x56, 255, 0x12, 0x34, 0x56, 255, 255, 255, 255, 255
            ]
        );
        assert_eq!(*angle, 90.);
        assert!(*footer_x > page.width - 60. && *footer_y > page.height - 36.);
        let right = footer_x + fw / 2. + fh / 2.;
        assert!((right - (page.width - 36.)).abs() < 0.02);
    }
    let mut wide = saved.clone();
    let mut picture = wide.get(modern_drawing).unwrap();
    picture
        .child_mut("absoluteAnchor")
        .unwrap()
        .child_mut("ext")
        .unwrap()
        .set("cx", "16777221");
    wide.put(modern_drawing, &picture);
    let wide_path = temp.0.join("wide-header-picture.xlsx");
    wide.write(&wide_path).unwrap();
    let wide = formats::open(&wide_path).unwrap();
    let wide_pages = layout::pages(&wide, &mut TextEngine::default()).unwrap();
    let width = (16_777_221_f64 / 12_700.) as f32 * 0.5;
    assert!(wide_pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Image { w, h, .. } if *w == width && *h == 6.
    )));

    let mut recolored = saved;
    recolored.parts.insert(theme_part.into(), theme("123456"));
    let recolored_path = temp.0.join("recolored.xlsx");
    recolored.write(&recolored_path).unwrap();
    let recolored = formats::open(&recolored_path).unwrap();
    let recolored_pages = layout::pages(&recolored, &mut TextEngine::default()).unwrap();
    assert!(recolored_pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Image { image, .. } if image.pixels == [0x12, 0x34, 0x56, 51, 0, 0, 0, 0]
    )));
    let mut draft = reopened;
    let Content::Sheets(sheets) = &mut draft.content else {
        panic!()
    };
    sheets[0].print.draft = true;
    formats::save(&mut draft, &output).unwrap();
    let draft = formats::open(&output).unwrap();
    let pages = layout::pages(&draft, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 3);
    for (index, page) in pages.iter().enumerate() {
        assert!(
            !page
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Image { .. }))
        );
        let text: String = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, if index == 0 { "" } else { "日本語" });
    }
}
fn picture(data: Vec<u8>) -> Picture {
    Picture {
        name: "日本語の画像".into(),
        data: data.into(),
        grayscale: None,
        bilevel_thresholds: Vec::new(),
        alpha_multipliers: Vec::new(),
        alpha_effects: Vec::new(),
        color_pipeline: None,
        anchor: DrawingAnchor::Absolute {
            x: 100.,
            y: 100.,
            width: 200.,
            height: 200.,
        },
        rotation: 0.,
        crop: [0.; 4],
        flip_horizontal: false,
        flip_vertical: false,
        source_part: None,
        source_id: None,
        hidden: false,
        skip_print: false,
        z_order: 1,
    }
}
fn book(pic: Picture) -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].cells.insert(
        "A1".into(),
        Cell {
            input: "Searchable text".into(),
            ..Default::default()
        },
    );
    ss[0].pictures.push(pic);
    ss[0].print.grid = false;
    ss[0].print.fit_width = false;
    d.recalculate();
    d
}
fn pixel(image: &RasterImage, x: u32, y: u32) -> &[u8] {
    let offset = ((y * image.width + x) * 4) as usize;
    &image.pixels[offset..offset + 4]
}

#[test]
fn automatic_print_range_follows_the_final_picture_alpha() {
    let temp = Temp::new();
    let path = temp.0.join("alpha-print.xlsx");
    let mut pic = picture(png(1, 1, &[255, 0, 0, 255]));
    pic.anchor = DrawingAnchor::Absolute {
        x: 800.,
        y: 800.,
        width: 100.,
        height: 100.,
    };
    let mut transparent = pic.clone();
    transparent.data = png(1, 1, &[255, 0, 0, 0]).into();
    assert_eq!(
        layout::pages(&book(transparent), &mut TextEngine::default())
            .unwrap()
            .len(),
        1
    );
    formats::save(&mut book(pic), &path).unwrap();
    let original = Package::read(&path).unwrap();
    let part = "xl/drawings/wxele-drawing0.xml";
    for visible in [true, false] {
        let mut package = original.clone();
        let mut drawing = package.get(part).unwrap();
        let blip = drawing
            .elements_mut()
            .next()
            .unwrap()
            .child_mut("pic")
            .unwrap()
            .child_mut("blipFill")
            .unwrap()
            .child_mut("blip")
            .unwrap();
        blip.push(Element::new("a:alphaModFix").with("amt", "0"));
        let mut change = Element::new("a:clrChange");
        let mut from = Element::new("a:clrFrom");
        let mut red = Element::new("a:srgbClr").with("val", "FF0000");
        red.push(Element::new("a:alpha").with("val", "0"));
        from.push(red);
        change.push(from);
        let mut to = Element::new("a:clrTo");
        to.push(Element::new("a:srgbClr").with("val", "00FF00"));
        change.push(to);
        blip.push(change);
        if !visible {
            blip.push(Element::new("a:alphaModFix").with("amt", "0"));
        }
        package.put(part, &drawing);
        package.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len() > 1, visible);
        assert_eq!(
            pages
                .iter()
                .flat_map(|page| &page.draws)
                .any(|draw| matches!(
                    draw, Draw::Image { image, .. } if image.pixels == [0, 255, 0, 255]
                )),
            visible
        );
    }
}

#[test]
fn png_crop_and_both_flips_preserve_rgba_pixels() {
    let mut p = picture(png(
        4,
        2,
        &[
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255, 128,
            128, 128, 255, 255, 255, 0, 128, 0, 255, 255, 255,
        ],
    ));
    p.crop = [0.25, 0., 0.25, 0.];
    p.flip_horizontal = true;
    p.flip_vertical = true;
    let decoded = pictures::decode(&p).unwrap();
    assert_eq!((decoded.width, decoded.height), (2, 2));
    assert_eq!(pixel(&decoded, 0, 0), [255, 255, 0, 128]);
    assert_eq!(pixel(&decoded, 1, 0), [128, 128, 128, 255]);
    assert_eq!(pixel(&decoded, 0, 1), [0, 0, 255, 255]);
    assert_eq!(pixel(&decoded, 1, 1), [0, 255, 0, 255]);
}

#[test]
fn negative_picture_crop_pads_before_flipping_and_bounds_allocation() {
    let mut p = picture(png(2, 1, &[255, 0, 0, 255, 0, 255, 0, 128]));
    p.crop = [-0.5, 0., 0., 0.];
    p.flip_horizontal = true;
    let decoded = pictures::decode(&p).unwrap();
    assert_eq!([decoded.width, decoded.height], [3, 1]);
    assert_eq!(decoded.pixels, [0, 255, 0, 128, 255, 0, 0, 255, 0, 0, 0, 0]);
    p.crop = [-10_000., 0., 0., 0.];
    assert!(pictures::decode(&p).is_err());
}

#[test]
fn repeated_picture_assets_share_decoded_pixels_in_print_layout() {
    let mut d = book(picture(png(1, 1, &[255, 0, 0, 255])));
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    let mut second = ss[0].pictures[0].clone();
    second.z_order = 2;
    second.anchor = DrawingAnchor::Absolute {
        x: 100.,
        y: 320.,
        width: 200.,
        height: 200.,
    };
    ss[0].pictures.push(second);
    let pages = layout::pages(&d, &mut TextEngine::default()).unwrap();
    let images = pages
        .iter()
        .flat_map(|p| &p.draws)
        .filter_map(|d| {
            if let Draw::Image { image, .. } = d {
                Some(image)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(images.len(), 2);
    assert!(Arc::ptr_eq(images[0], images[1]));
}

#[test]
fn xlsx_picture_effects_keep_original_media_and_separate_print_pixels() {
    let temp = Temp::new();
    let path = temp.0.join("grayscale.xlsx");
    let bytes = png(1, 1, &[255, 0, 0, 128]);
    let mut doc = book(picture(bytes.clone()));
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let mut gray = sheets[0].pictures[0].clone();
    gray.grayscale = Some(true);
    gray.z_order = 2;
    gray.anchor = DrawingAnchor::Absolute {
        x: 100.,
        y: 320.,
        width: 200.,
        height: 200.,
    };
    let mut translucent = gray.clone();
    translucent.alpha_multipliers = vec![300_000, 25_000];
    translucent.z_order = 3;
    translucent.anchor = DrawingAnchor::Absolute {
        x: 350.,
        y: 100.,
        width: 100.,
        height: 100.,
    };
    let mut dark = translucent.clone();
    dark.bilevel_thresholds = vec![22_000];
    dark.z_order = 4;
    dark.anchor = DrawingAnchor::Absolute {
        x: 350.,
        y: 220.,
        width: 100.,
        height: 100.,
    };
    let mut light = dark.clone();
    light.bilevel_thresholds = vec![21_260];
    light.z_order = 5;
    light.anchor = DrawingAnchor::Absolute {
        x: 350.,
        y: 340.,
        width: 100.,
        height: 100.,
    };
    sheets[0].pictures.extend([gray, translucent, dark, light]);
    formats::save(&mut doc, &path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    formats::save(&mut reopened, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    assert_eq!(sheets[0].pictures[0].grayscale, None);
    assert_eq!(sheets[0].pictures[1].grayscale, Some(true));
    assert_eq!(sheets[0].pictures[2].alpha_multipliers, [300_000, 25_000]);
    assert_eq!(sheets[0].pictures[3].bilevel_thresholds, [22_000]);
    assert_eq!(sheets[0].pictures[4].bilevel_thresholds, [21_260]);
    assert_eq!(
        pictures::decode(&sheets[0].pictures[3]).unwrap().pixels,
        [0, 0, 0, 64]
    );
    assert_eq!(
        pictures::decode(&sheets[0].pictures[4]).unwrap().pixels,
        [255, 255, 255, 64]
    );
    assert!(sheets[0].pictures.iter().all(|p| *p.data == bytes));
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    let pixels = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Image { image, .. } => Some(pixel(image, 0, 0)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(
        matches!(pixels.as_slice(), [[255, 0, 0, 128], [r, g, b, 128], [rr, gg, bb, 64], [0, 0, 0, 64], [255, 255, 255, 64]]
        if r == g && g == b && *r > 0 && *r < 255 && [r, g, b] == [rr, gg, bb])
    );
}

#[test]
fn picture_move_crop_and_repeated_save_keep_original_media_and_unknown_extensions() {
    let t = Temp::new();
    let p = t.0.join("source.xlsx");
    let bytes = png(4, 2, &[255; 32]);
    let mut imported = picture(bytes.clone());
    imported.alpha_multipliers = vec![25_000, 50_000];
    imported.alpha_effects = vec![
        PictureAlphaEffect::Multiply(25_000),
        PictureAlphaEffect::Invert,
        PictureAlphaEffect::Multiply(50_000),
    ];
    let mut d = book(imported);
    formats::save(&mut d, &p).unwrap();
    let drawing = "xl/drawings/wxele-drawing0.xml";
    let mut pkg = Package::read(&p).unwrap();
    let mut root = pkg.get(drawing).unwrap();
    let picture = root
        .elements_mut()
        .next()
        .unwrap()
        .child_mut("pic")
        .unwrap();
    picture.push(Element::new("xdr:extLst").with("sentinel", "keep"));
    let blip = picture
        .child_mut("blipFill")
        .unwrap()
        .child_mut("blip")
        .unwrap();
    let mut change = blip.new_child("clrChange").with("useA", "0");
    for (name, rgb) in [("clrFrom", "FFFFFF"), ("clrTo", "123456")] {
        let mut color = change.new_child(name);
        color.push(color.new_child("srgbClr").with("val", rgb));
        change.push(color);
    }
    blip.push(change);
    let mut replacement = blip.new_child("clrRepl");
    let mut color = replacement.new_child("srgbClr").with("val", "606060");
    color.push(color.new_child("alpha").with("val", "10000"));
    replacement.push(color);
    blip.push(replacement);
    blip.push(
        blip.new_child("lum")
            .with("bright", "20%")
            .with("contrast", "50000"),
    );
    let mut duotone = blip.new_child("duotone");
    duotone.push(duotone.new_child("srgbClr").with("val", "0000FF"));
    duotone.push(duotone.new_child("srgbClr").with("val", "FF0000"));
    blip.push(duotone);
    pkg.put(drawing, &root);
    pkg.write(&p).unwrap();
    d = formats::open(&p).unwrap();
    for n in 0..3 {
        let Content::Sheets(ss) = &mut d.content else {
            panic!()
        };
        assert_eq!(ss[0].pictures.len(), 1);
        assert_eq!(ss[0].pictures[0].data.as_ref(), &bytes);
        match n {
            1 => ss[0].pictures[0].alpha_multipliers = vec![50_000],
            2 => ss[0].pictures[0].alpha_multipliers.clear(),
            _ => {}
        }
        let alpha = [96, 128, 0][n];
        assert_eq!(
            &pictures::decode(&ss[0].pictures[0]).unwrap().pixels[..4],
            &[103, 0, 152, alpha]
        );
        ss[0].pictures[0].anchor = DrawingAnchor::OneCell {
            from: AnchorPoint {
                row: 5,
                column: 3,
                x_offset: 2.,
                y_offset: 3.,
            },
            width: 120.,
            height: 80.,
        };
        ss[0].pictures[0].crop = [0.25, 0., 0., 0.];
        ss[0].pictures[0].flip_horizontal = true;
        ss[0].pictures[0].rotation = [90., 37.25, 335.][n];
        let out = t.0.join(format!("save-{n}.xlsx"));
        formats::save(&mut d, &out).unwrap();
        let pkg = Package::read(&out).unwrap();
        assert_eq!(
            pkg.parts
                .keys()
                .filter(|p| p.starts_with("xl/media/"))
                .count(),
            1
        );
        let root = pkg.get(drawing).unwrap();
        assert_eq!(root.elements().count(), 1);
        let node = root.elements().next().unwrap();
        assert_eq!(node.local(), "oneCellAnchor");
        assert_eq!(
            node.child("pic")
                .unwrap()
                .child("extLst")
                .unwrap()
                .attr("sentinel"),
            Some("keep")
        );
        d = formats::open(&out).unwrap();
        let Content::Sheets(ss) = &d.content else {
            panic!()
        };
        assert_eq!(
            &pictures::decode(&ss[0].pictures[0]).unwrap().pixels[..4],
            &[103, 0, 152, alpha]
        );
    }
    let Content::Sheets(ss) = d.content else {
        panic!()
    };
    assert_eq!(ss[0].pictures[0].crop, [0.25, 0., 0., 0.]);
    assert!(ss[0].pictures[0].flip_horizontal);
    assert_eq!(ss[0].pictures[0].rotation, 335.);
    let mut copied = ss[0].pictures[0].clone();
    copied.source_id = None;
    copied.source_part = None;
    let path = t.0.join("copied.xlsx");
    formats::save(&mut book(copied), &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    assert_eq!(
        &pictures::decode(&sheets[0].pictures[0]).unwrap().pixels[..4],
        &[103, 0, 152, 0],
    );
}

#[test]
fn transparent_images_blend_inside_clip_and_do_not_rasterize_pdf_text() {
    let image = Arc::new(RasterImage {
        width: 1,
        height: 1,
        pixels: vec![255, 0, 0, 128],
    });
    let page = Page {
        width: 40.,
        height: 40.,
        label: "alpha".into(),
        draws: vec![
            Draw::Rect {
                x: 0.,
                y: 0.,
                w: 40.,
                h: 40.,
                color: [0, 0, 255],
            },
            Draw::Clip {
                x: 15.,
                y: 15.,
                w: 10.,
                h: 10.,
            },
            Draw::Image {
                rotation: 0.,
                x: 10.,
                y: 10.,
                w: 20.,
                h: 20.,
                image,
            },
            Draw::EndClip,
        ],
    };
    let (_, _, data) = TextEngine::default().raster(&page, 1.);
    let offset = (20 * 40 + 20) * 4;
    assert_eq!(&data[offset..offset + 4], [128, 0, 127, 255]);
    let offset = (12 * 40 + 12) * 4;
    assert_eq!(&data[offset..offset + 4], [0, 0, 255, 255]);
    let d = book(picture(png(1, 1, &[255, 0, 0, 128])));
    let mut engine = TextEngine::default();
    let pages = layout::pages(&d, &mut engine).unwrap();
    let t = Temp::new();
    let p = t.0.join("alpha.pdf");
    assert_eq!(wxele::pdf::export(&pages, &mut engine, &p).unwrap(), 0);
    let bytes = std::fs::read(&p).unwrap();
    for name in [b"/SMask".as_slice(), b"/ToUnicode", b"/Subtype /Image"] {
        assert!(bytes.windows(name.len()).any(|w| w == name));
    }
    assert!(!bytes.windows(9).any(|w| w == b"PageImage"));
}

#[test]
fn images_are_clipped_across_four_pages_and_honor_explicit_print_range() {
    let mut pic = picture(png(1, 1, &[0, 0, 255, 255]));
    pic.anchor = DrawingAnchor::Absolute {
        x: 100.,
        y: 100.,
        width: 500.,
        height: 250.,
    };
    let mut d = book(pic);
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].print.range = "A1:J20".into();
    ss[0].print.row_breaks = vec![10];
    ss[0].print.column_breaks = vec![5];
    let mut engine = TextEngine::default();
    let pages = layout::pages(&d, &mut engine).unwrap();
    assert_eq!(pages.len(), 4);
    for p in &pages {
        assert_eq!(
            p.draws
                .iter()
                .filter(|d| matches!(d, Draw::Image { .. }))
                .count(),
            1
        );
        let (w, _, data) = engine.raster(p, 1.);
        let offset = ((150 * w + 400) * 4) as usize;
        assert_eq!(&data[offset..offset + 4], [255, 255, 255, 255]);
    }
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].print.range = "A1:A1".into();
    let pages = layout::pages(&d, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(
        !pages[0]
            .draws
            .iter()
            .any(|d| matches!(d, Draw::Image { .. }))
    );
}

#[test]
fn tiny_row_at_sheet_end_keeps_its_printed_image() {
    let mut pic = picture(png(1, 1, &[20, 80, 160, 255]));
    pic.anchor = DrawingAnchor::OneCell {
        from: AnchorPoint {
            row: 1_048_575,
            column: 2,
            x_offset: 0.,
            y_offset: 0.,
        },
        width: 10.,
        height: 0.25,
    };
    let mut doc = book(pic);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.default_row_height = 16.;
    sheet.heights.insert(1_048_575, 0.25);
    sheet.print.range = "B1048575:B1048576".into();
    sheet.print.fit_width = false;
    sheet.print.row_breaks = vec![1_048_575];
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    let has_image = |page: &Page| {
        page.draws
            .iter()
            .any(|draw| matches!(draw, Draw::Image { .. } | Draw::AffineImage { .. }))
    };
    assert!(has_image(&pages[0]));
    assert!(!has_image(&pages[1]));
    let mut rotated = doc.clone();
    let Content::Sheets(sheets) = &mut rotated.content else {
        unreachable!()
    };
    let picture = &mut sheets[0].pictures[0];
    let DrawingAnchor::OneCell {
        from,
        width,
        height,
    } = &mut picture.anchor
    else {
        unreachable!()
    };
    *width = 0.25;
    *height = 0.5;
    from.y_offset = -0.125;
    picture.rotation = 90.;
    let pages = layout::pages(&rotated, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(has_image(&pages[0]));
    assert!(!has_image(&pages[1]));
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.range = "B1048575".into();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(has_image(&pages[0]));
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.range = "B1048576".into();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(!has_image(&pages[0]));
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.range = "1048575:1048575".into();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(has_image(&pages[0]));
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    // Both row origins round to the same value in the drawing coordinate type.
    sheet.heights.insert(1_048_574, 0.25);
    let DrawingAnchor::OneCell { from, .. } = &mut sheet.pictures[0].anchor else {
        unreachable!()
    };
    from.y_offset = 0.125;
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(has_image(&pages[0]));
}

#[test]
fn rotated_picture_crossing_sheet_origin_is_clipped_in_print_after_save() {
    let temp = Temp::new();
    let path = temp.0.join("rotated-sheet-edge.xlsx");
    let mut pic = picture(png(1, 1, &[20, 80, 160, 255]));
    pic.anchor = DrawingAnchor::Absolute {
        x: 0.,
        y: 0.,
        width: 80.,
        height: 20.,
    };
    pic.rotation = 90.;
    let mut doc = book(pic);
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let margins = sheets[0].print.page_margins();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    let (width, _, pixels) = engine.raster(&pages[0], 1.);
    let x = margins.left as usize + 40;
    for (y, expected) in [
        (margins.top as usize - 5, [255; 4]),
        (margins.top as usize + 30, [20, 80, 160, 255]),
        (margins.top as usize + 55, [255; 4]),
    ] {
        let offset = (y * width as usize + x) * 4;
        assert_eq!(&pixels[offset..offset + 4], &expected);
    }
}

#[test]
fn overflowing_rotated_picture_bounds_are_rejected_before_pagination() {
    let mut pic = picture(png(1, 1, &[20, 80, 160, 255]));
    pic.anchor = DrawingAnchor::Absolute {
        x: 0.,
        y: 0.,
        width: f32::MAX,
        height: f32::MAX,
    };
    pic.rotation = 45.;
    let doc = book(pic);
    let error = layout::pages(&doc, &mut TextEngine::default()).unwrap_err();
    assert!(error.contains("画像の配置または角度"), "{error}");
}

#[test]
fn rtl_print_repeats_the_right_hand_image_fragment_without_flipping_pixels() {
    let temp = Temp::new();
    let path = temp.0.join("rtl-picture-print.xlsx");
    let mut pic = picture(png(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]));
    pic.anchor = DrawingAnchor::Absolute {
        x: 40.,
        y: 4.,
        width: 80.,
        height: 16.,
    };
    let mut doc = book(pic);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 1).input.clear();
    sheet.right_to_left = true;
    sheet.default_column_width = 60.;
    sheet.default_row_height = 24.;
    sheet.print.range = "A1:B1".into();
    sheet.print.repeat_columns = "A:A".into();
    sheet.print.column_breaks = vec![1];
    sheet.print.scale = 1.;
    sheet.print.margins = Some(PageMargins {
        left: 36.,
        right: 36.,
        top: 36.,
        bottom: 36.,
        header: 18.,
        footer: 18.,
    });
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    for (index, page) in pages.iter().enumerate() {
        let (width, _, pixels) = engine.raster(page, 1.);
        let from_right = |distance: usize| {
            let x = page.width.floor() as usize - 36 - distance;
            let i = (48 * width as usize + x) * 4;
            &pixels[i..i + 4]
        };
        assert_eq!(from_right(48), &[0, 0, 255, 255]);
        assert_eq!(
            from_right(112),
            if index == 0 {
                &[255; 4]
            } else {
                &[255, 0, 0, 255]
            }
        );
    }
}

#[test]
fn shared_media_is_not_overwritten_when_one_picture_changes() {
    let t = Temp::new();
    let p = t.0.join("shared.xlsx");
    let original = png(1, 1, &[255, 0, 0, 255]);
    let mut d = book(picture(original.clone()));
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    let mut second = ss[0].pictures[0].clone();
    second.z_order = 2;
    second.name = "second".into();
    ss[0].pictures.push(second);
    formats::save(&mut d, &p).unwrap();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    assert_eq!(ss[0].pictures[0].source_part, ss[0].pictures[1].source_part);
    assert!(Arc::ptr_eq(
        &ss[0].pictures[0].data,
        &ss[0].pictures[1].data
    ));
    let blue = png(1, 1, &[0, 0, 255, 255]);
    ss[0].pictures[0].data = blue.clone().into();
    let out = t.0.join("changed.xlsx");
    formats::save(&mut d, &out).unwrap();
    let d = formats::open(&out).unwrap();
    let Content::Sheets(ss) = d.content else {
        panic!()
    };
    assert_eq!(ss[0].pictures[0].data.as_ref(), &blue);
    assert_eq!(ss[0].pictures[1].data.as_ref(), &original);
    assert_ne!(ss[0].pictures[0].source_part, ss[0].pictures[1].source_part);
    use calamine::Reader;
    let mut independent = calamine::open_workbook_auto(&out).unwrap();
    assert_eq!(
        independent
            .worksheet_range("Sheet1")
            .unwrap()
            .get_value((0, 0))
            .unwrap()
            .to_string(),
        "Searchable text"
    );
}

#[test]
fn replacing_the_only_picture_releases_its_previous_media() {
    let t = Temp::new();
    let path = t.0.join("replacement.xlsx");
    let mut doc = book(picture(png(1, 1, &[255, 0, 0, 255])));
    formats::save(&mut doc, &path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let previous = sheets[0].pictures[0].source_part.clone().unwrap();
    let replacement = png(1, 1, &[0, 0, 255, 255]);
    sheets[0].pictures[0].data = replacement.clone().into();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    assert!(
        !reopened
            .package
            .as_deref()
            .unwrap()
            .parts
            .contains_key(&previous)
    );
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].pictures[0].data.as_ref(), &replacement);
}

#[test]
fn deleting_last_picture_reference_removes_media_from_xlsx() {
    let t = Temp::new();
    let path = t.0.join("picture-delete.xlsx");
    let mut doc = book(picture(png(1, 1, &[255, 0, 0, 255])));
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let mut second = sheets[0].pictures[0].clone();
    second.z_order = 2;
    sheets[0].pictures.push(second);
    formats::save(&mut doc, &path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let media = sheets[0].pictures[0].source_part.clone().unwrap();
    assert_eq!(
        sheets[0].pictures[1].source_part.as_deref(),
        Some(media.as_str())
    );
    sheets[0].pictures.remove(0);
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    assert!(doc.package.as_deref().unwrap().parts.contains_key(&media));
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].pictures.len(), 1);
    assert_eq!(
        sheets[0].pictures[0].source_part.as_deref(),
        Some(media.as_str())
    );
    sheets[0].pictures.clear();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    assert!(
        !reopened
            .package
            .as_deref()
            .unwrap()
            .parts
            .contains_key(&media)
    );
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert!(sheets[0].pictures.is_empty());
}

#[test]
fn deleting_a_picture_filled_shape_releases_its_shared_media() {
    let t = Temp::new();
    let path = t.0.join("shape-fill-delete.xlsx");
    let mut doc = book(picture(png(1, 1, &[255, 0, 0, 255])));
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let anchor = sheets[0].pictures[0].anchor.clone();
    sheets[0]
        .shapes
        .push(Shape::new("image fill", "rect", anchor, 2));
    formats::save(&mut doc, &path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let media = sheets[0].pictures[0].source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = package
        .parts
        .keys()
        .find(|name| name.starts_with("xl/drawings/") && name.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut drawing = package.get(&part).unwrap();
    let relationship = drawing
        .elements()
        .find_map(|anchor| anchor.child("pic"))
        .unwrap()
        .child("blipFill")
        .unwrap()
        .child("blip")
        .unwrap()
        .attr("r:embed")
        .unwrap()
        .to_owned();
    let properties = drawing
        .elements_mut()
        .find_map(|anchor| anchor.child_mut("sp"))
        .unwrap()
        .child_mut("spPr")
        .unwrap();
    properties.remove("solidFill");
    let mut fill = Element::new("a:blipFill");
    fill.push(
        Element::new("a:blip")
            .with(
                "xmlns:r",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
            )
            .with("r:embed", &relationship),
    );
    let mut stretch = Element::new("a:stretch");
    stretch.push(Element::new("a:fillRect"));
    fill.push(stretch);
    properties.push(fill);
    package.put(&part, &drawing);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].shapes.len(), 1);
    sheets[0].pictures.clear();
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    assert!(doc.package.as_deref().unwrap().parts.contains_key(&media));
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let (_, rendered) =
        layout::shape_surface(&sheets[0], &sheets[0].shapes[0], &mut TextEngine::default())
            .unwrap();
    assert!(
        rendered
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Image { .. }))
    );
    sheets[0].shapes.clear();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    assert!(
        !reopened
            .package
            .as_deref()
            .unwrap()
            .parts
            .contains_key(&media)
    );
}

#[test]
fn recovered_model_without_source_package_keeps_cells_formulas_charts_and_images() {
    let t = Temp::new();
    let mut d = book(picture(png(1, 1, &[0, 0, 255, 255])));
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].cells.insert(
        "B1".into(),
        Cell {
            input: "=3*4".into(),
            ..Default::default()
        },
    );
    ss[0].charts.push({
        let mut chart = Chart::new("Recovery", "棒", "A1:B1");
        chart.z_order = 2;
        chart.anchor = Some(DrawingAnchor::Absolute {
            x: 320.,
            y: 100.,
            width: 200.,
            height: 200.,
        });
        chart
    });
    ss[0].shapes.push(Shape::new(
        "Recovered shape",
        "ellipse",
        DrawingAnchor::Absolute {
            x: 100.,
            y: 350.,
            width: 200.,
            height: 120.,
        },
        3,
    ));
    formats::save(&mut d, &t.0.join("source.xlsx")).unwrap();
    let bytes = serde_json::to_vec(&d).unwrap();
    let mut recovered: Document = serde_json::from_slice(&bytes).unwrap();
    assert!(recovered.package.is_none());
    let out = t.0.join("recovered.xlsx");
    formats::save(&mut recovered, &out).unwrap();
    let loaded = formats::open(&out).unwrap();
    let Content::Sheets(ss) = loaded.content else {
        panic!()
    };
    assert_eq!(ss[0].cells["A1"].input, "Searchable text");
    assert_eq!(ss[0].cells["B1"].input, "=3*4");
    assert_eq!(ss[0].cells["B1"].value, "12");
    assert_eq!(ss[0].charts.len(), 1);
    assert_eq!(ss[0].charts[0].title, "Recovery");
    assert_eq!(ss[0].shapes.len(), 1);
    assert_eq!(ss[0].shapes[0].name, "Recovered shape");
    assert_eq!(ss[0].pictures.len(), 1);
    assert_eq!(
        ss[0].pictures[0].data.as_ref(),
        &png(1, 1, &[0, 0, 255, 255])
    );
}

#[test]
fn picture_and_chart_stacking_order_is_kept_in_drawing_xml_and_renderer() {
    let t = Temp::new();
    let mut d = book(picture(png(1, 1, &[0, 0, 255, 255])));
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].cells.insert(
        "B1".into(),
        Cell {
            input: "10".into(),
            ..Default::default()
        },
    );
    let anchor = ss[0].pictures[0].anchor.clone();
    ss[0].charts.push({
        let mut chart = Chart::new("Chart", "棒", "A1:B1");
        chart.z_order = 2;
        chart.anchor = Some(anchor);
        chart
    });
    for (n, z, expected) in [(0, 1, [248, 250, 252, 255]), (1, 3, [0, 0, 255, 255])] {
        let Content::Sheets(ss) = &mut d.content else {
            panic!()
        };
        ss[0].pictures[0].z_order = z;
        let path = t.0.join(format!("stack-{n}.xlsx"));
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        let mut engine = TextEngine::default();
        let pages = layout::pages(&d, &mut engine).unwrap();
        let (w, _, data) = engine.raster(&pages[0], 1.);
        let offset = ((137 * w + 137) * 4) as usize;
        assert_eq!(&data[offset..offset + 4], expected);
        let root = Package::read(&path)
            .unwrap()
            .get("xl/drawings/wxele-drawing0.xml")
            .unwrap();
        assert_eq!(
            root.elements().next().unwrap().child("pic").is_some(),
            n == 0
        );
    }
}

#[test]
fn removing_the_last_picture_does_not_restore_it_on_next_save() {
    let t = Temp::new();
    let mut d = book(picture(png(1, 1, &[0, 0, 255, 255])));
    let p = t.0.join("source.xlsx");
    formats::save(&mut d, &p).unwrap();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].pictures.clear();
    for n in 0..2 {
        let p = t.0.join(format!("deleted-{n}.xlsx"));
        formats::save(&mut d, &p).unwrap();
        d = formats::open(&p).unwrap();
        let Content::Sheets(ss) = &d.content else {
            panic!()
        };
        assert!(ss[0].pictures.is_empty());
    }
}

#[test]
fn jpeg_is_decoded_and_invalid_or_excessive_crop_is_rejected() {
    let mut encoded = Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, 95)
        .encode(
            &[255, 0, 0, 0, 255, 0],
            2,
            1,
            image::ExtendedColorType::Rgb8,
        )
        .unwrap();
    let mut p = picture(encoded.into_inner());
    let decoded = pictures::decode(&p).unwrap();
    assert_eq!((decoded.width, decoded.height), (2, 1));
    assert!(decoded.pixels.chunks_exact(4).all(|p| p[3] == 255));
    p.crop = [0.5, 0., 0.5, 0.];
    assert!(pictures::decode(&p).is_err());
    assert!(pictures::dimensions(b"not an image").is_err());
}

#[test]
fn a_new_sheet_does_not_reuse_an_orphaned_drawing_part() {
    let t = Temp::new();
    let p = t.0.join("source.xlsx");
    let mut d = book(picture(png(1, 1, &[255, 0, 0, 255])));
    formats::save(&mut d, &p).unwrap();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss.clear();
    let mut new = Sheet::new("New");
    new.pictures.push(picture(png(1, 1, &[0, 0, 255, 255])));
    ss.push(new);
    let out = t.0.join("new.xlsx");
    formats::save(&mut d, &out).unwrap();
    let Content::Sheets(ss) = d.content else {
        panic!()
    };
    assert_eq!(ss[0].pictures.len(), 1);
    assert_eq!(
        ss[0].pictures[0].data.as_ref(),
        &png(1, 1, &[0, 0, 255, 255])
    );
}

#[test]
fn inserting_and_deleting_pictures_keeps_unrecognized_shapes_in_place() {
    let t = Temp::new();
    let p = t.0.join("shapes.xlsx");
    let mut d = book(picture(png(1, 1, &[255, 0, 0, 255])));
    formats::save(&mut d, &p).unwrap();
    let mut pkg = Package::read(&p).unwrap();
    let part = "xl/drawings/wxele-drawing0.xml";
    let mut root = pkg.get(part).unwrap();
    let mut anchor = root.elements().next().unwrap().clone();
    anchor.remove("pic");
    let mut shape = Element::new("xdr:sp");
    let mut nv = Element::new("xdr:nvSpPr");
    nv.push(
        Element::new("xdr:cNvPr")
            .with("id", "99")
            .with("name", "Unknown shape"),
    );
    nv.push(Element::new("xdr:cNvSpPr"));
    shape.push(nv);
    let mut properties = Element::new("xdr:spPr");
    let mut geom = Element::new("a:prstGeom").with("prst", "rect");
    geom.push(Element::new("a:avLst"));
    properties.push(geom);
    shape.push(properties);
    anchor.children.insert(2, Node::Element(shape));
    root.push(anchor);
    pkg.put(part, &root);
    pkg.write(&p).unwrap();
    d = formats::open(&p).unwrap();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    assert_eq!(ss[0].source_drawing_count, 2);
    let mut new = picture(png(1, 1, &[0, 0, 255, 255]));
    new.z_order = ss[0].next_drawing_order();
    ss[0].pictures.push(new);
    let out = t.0.join("inserted.xlsx");
    formats::save(&mut d, &out).unwrap();
    let root = Package::read(&out).unwrap().get(part).unwrap();
    assert!(root.elements().nth(1).unwrap().child("sp").is_some());
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].pictures.clear();
    let out = t.0.join("removed.xlsx");
    formats::save(&mut d, &out).unwrap();
    let root = Package::read(&out).unwrap().get(part).unwrap();
    assert_eq!(root.elements().count(), 1);
    assert_eq!(
        root.elements()
            .next()
            .unwrap()
            .child("sp")
            .unwrap()
            .child("nvSpPr")
            .unwrap()
            .child("cNvPr")
            .unwrap()
            .attr("id"),
        Some("99")
    );
}

#[test]
fn rotated_non_square_image_uses_anchor_center_and_flip_before_rotation() {
    let mut rgba = vec![];
    for y in 0..8 {
        for x in 0..8 {
            rgba.extend_from_slice(match (x < 4, y < 4) {
                (true, true) => &[255, 0, 0, 255],
                (false, true) => &[0, 255, 0, 255],
                (true, false) => &[0, 0, 255, 255],
                _ => &[255, 255, 0, 255],
            });
        }
    }
    let mut p = picture(png(8, 8, &rgba));
    p.anchor = DrawingAnchor::Absolute {
        x: 100.,
        y: 100.,
        width: 80.,
        height: 40.,
    };
    p.rotation = 90.;
    let doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &doc.content else {
        panic!()
    };
    let sheet = ss[0].clone();
    assert_eq!(
        layout::picture_bounds(&sheet, &p),
        Some([120., 80., 40., 80.])
    );
    let mut engine = TextEngine::default();
    for flipped in [false, true] {
        p.flip_horizontal = flipped;
        p.flip_vertical = flipped;
        let (_, page) = layout::picture_surface(&sheet, &p, pictures::decode(&p).unwrap()).unwrap();
        let (w, h, bytes) = engine.raster(&page, 1.);
        assert_eq!((w, h), (40, 80));
        let expected = if flipped {
            [
                [0, 255, 0, 255],
                [255, 255, 0, 255],
                [255, 0, 0, 255],
                [0, 0, 255, 255],
            ]
        } else {
            [
                [0, 0, 255, 255],
                [255, 0, 0, 255],
                [255, 255, 0, 255],
                [0, 255, 0, 255],
            ]
        };
        for ((x, y), color) in [(8, 16), (30, 16), (8, 60), (30, 60)]
            .into_iter()
            .zip(expected)
        {
            let i = (y * w as usize + x) * 4;
            assert_eq!(&bytes[i..i + 4], color);
        }
    }
    p.rotation = 33.;
    let [x, y, w, h] = layout::picture_bounds(&sheet, &p).unwrap();
    assert!((x + w / 2. - 140.).abs() < 0.001 && (y + h / 2. - 120.).abs() < 0.001);
    let (_, page) = layout::picture_surface(&sheet, &p, pictures::decode(&p).unwrap()).unwrap();
    let (_, _, bytes) = engine.raster_transparent(&page, 2.);
    assert_eq!(bytes[3], 0);
}
#[test]
fn invalid_image_angles_refuse_save_atomically_and_bad_xml_stays_preserved() {
    let t = Temp::new();
    let path = t.0.join("invalid-rotation.xlsx");
    let mut d = book(picture(png(1, 1, &[255, 0, 0, 255])));
    formats::save(&mut d, &path).unwrap();
    let before = std::fs::read(&path).unwrap();
    if let Content::Sheets(ss) = &mut d.content {
        ss[0].pictures[0].rotation = f32::NAN;
    }
    assert!(formats::save(&mut d, &path).is_err());
    assert!(std::fs::read(&path).unwrap() == before);
    let mut pkg = Package::read(&path).unwrap();
    let part = "xl/drawings/wxele-drawing0.xml";
    let mut root = pkg.get(part).unwrap();
    root.elements_mut()
        .next()
        .unwrap()
        .child_mut("pic")
        .unwrap()
        .child_mut("spPr")
        .unwrap()
        .child_mut("xfrm")
        .unwrap()
        .set("rot", "invalid-angle");
    pkg.put(part, &root);
    pkg.write(&path).unwrap();
    d = formats::open(&path).unwrap();
    assert!(matches!(&d.content,Content::Sheets(ss) if ss[0].pictures.is_empty()));
    let out = t.0.join("preserved.xlsx");
    formats::save(&mut d, &out).unwrap();
    let root = Package::read(&out).unwrap().get(part).unwrap();
    assert_eq!(
        root.elements()
            .next()
            .unwrap()
            .child("pic")
            .unwrap()
            .child("spPr")
            .unwrap()
            .child("xfrm")
            .unwrap()
            .attr("rot"),
        Some("invalid-angle")
    );
}

#[test]
fn image_rotation_retains_precise_original_units_unknown_attributes_and_pdf_asset() {
    let t = Temp::new();
    let path = t.0.join("precise.xlsx");
    let mut d = book(picture(png(2, 1, &[255, 0, 0, 255, 0, 0, 255, 128])));
    formats::save(&mut d, &path).unwrap();
    let part = "xl/drawings/wxele-drawing0.xml";
    let mut pkg = Package::read(&path).unwrap();
    let mut root = pkg.get(part).unwrap();
    root.set("xmlns:z", "urn:wxele:rotation-test");
    let xfrm = root
        .elements_mut()
        .next()
        .unwrap()
        .child_mut("pic")
        .unwrap()
        .child_mut("spPr")
        .unwrap()
        .child_mut("xfrm")
        .unwrap();
    xfrm.set("rot", "21599999");
    xfrm.set("z:keep", "sentinel");
    pkg.put(part, &root);
    pkg.write(&path).unwrap();
    d = formats::open(&path).unwrap();
    formats::save(&mut d, &path).unwrap();
    let root = Package::read(&path).unwrap().get(part).unwrap();
    assert_eq!(
        root.elements()
            .next()
            .unwrap()
            .child("pic")
            .unwrap()
            .child("spPr")
            .unwrap()
            .child("xfrm")
            .unwrap()
            .attr("rot"),
        Some("21599999")
    );
    if let Content::Sheets(ss) = &mut d.content {
        ss[0].pictures[0].rotation = 90.;
    }
    formats::save(&mut d, &path).unwrap();
    let root = Package::read(&path).unwrap().get(part).unwrap();
    let xfrm = root
        .elements()
        .next()
        .unwrap()
        .child("pic")
        .unwrap()
        .child("spPr")
        .unwrap()
        .child("xfrm")
        .unwrap();
    assert_eq!(xfrm.attr("rot"), Some("5400000"));
    assert_eq!(xfrm.attr("z:keep"), Some("sentinel"));
    let mut engine = TextEngine::default();
    let pages = layout::pages(&d, &mut engine).unwrap();
    assert!(pages.iter().flat_map(|p| &p.draws).any(
        |d| matches!(d,Draw::Image {rotation:90.,image,..} if image.width==2 && image.height==1)
    ));
    let pdf = t.0.join("rotated.pdf");
    assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
    let bytes = std::fs::read(pdf).unwrap();
    assert!(bytes.windows(6).any(|w| w == b"/SMask"));
    assert!(!bytes.windows(9).any(|w| w == b"PageImage"));
}
