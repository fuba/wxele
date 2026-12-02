use wxele::layout::{Draw, Page, TextEngine};
fn line(x: f32, y: f32, x2: f32, y2: f32, width: f32) -> Draw {
    Draw::Line {
        x,
        y,
        x2,
        y2,
        width,
        color: [0, 0, 0],
    }
}
fn raster(draws: Vec<Draw>) -> Vec<u8> {
    TextEngine::default()
        .raster(
            &Page {
                width: 40.,
                height: 40.,
                draws,
                label: String::new(),
            },
            1.,
        )
        .2
}
fn bounds(pixels: &[u8]) -> [usize; 4] {
    let mut bounds = [40, 40, 0, 0];
    for (i, p) in pixels.chunks_exact(4).enumerate() {
        if p[..3] != [255, 255, 255] {
            let (x, y) = (i % 40, i / 40);
            bounds[0] = bounds[0].min(x);
            bounds[1] = bounds[1].min(y);
            bounds[2] = bounds[2].max(x + 1);
            bounds[3] = bounds[3].max(y + 1);
        }
    }
    bounds
}
#[test]
fn stroke_width_is_centered_with_butt_caps_in_all_directions() {
    for (draw, expected) in [
        (line(10., 20., 30., 20., 4.), [10, 18, 30, 22]),
        (line(20., 10., 20., 30., 4.), [18, 10, 22, 30]),
        (line(10., 10., 30., 30., 4.), [8, 8, 32, 32]),
        (line(30., 30., 10., 10., 4.), [8, 8, 32, 32]),
    ] {
        assert_eq!(bounds(&raster(vec![draw])), expected);
    }
}
#[test]
fn stroke_overlap_is_clipped_even_when_centerline_is_outside_clip() {
    let pixels = raster(vec![
        Draw::Clip {
            x: 10.,
            y: 10.,
            w: 10.,
            h: 10.,
        },
        line(0., 8., 30., 8., 6.),
        Draw::EndClip,
    ]);
    assert_eq!(bounds(&pixels), [10, 10, 20, 11]);
    let pixels = raster(vec![
        Draw::Clip {
            x: 10.,
            y: 10.,
            w: 10.,
            h: 10.,
        },
        line(0., 8., 30., 8., 6.),
        Draw::EndClip,
        line(0., 30., 5., 30., 2.),
    ]);
    assert_eq!(&pixels[(30 * 40) * 4..(30 * 40) * 4 + 3], &[0, 0, 0]);
    assert_eq!(
        &pixels[(9 * 40 + 10) * 4..(9 * 40 + 10) * 4 + 3],
        &[255, 255, 255]
    );
}
#[test]
fn large_crossing_lines_are_bounded_and_invalid_geometry_has_no_ink() {
    assert_eq!(
        bounds(&raster(vec![line(-1e7, 20., 1e7, 20., 4.)])),
        [0, 18, 40, 22]
    );
    for draw in [
        line(0., 0., 30., 20., f32::NAN),
        line(f32::INFINITY, 0., 0., 0., 1.),
        line(0., 0., 10., 10., -1.),
    ] {
        assert!(
            raster(vec![draw])
                .chunks_exact(4)
                .all(|p| p == [255, 255, 255, 255])
        );
    }
}
