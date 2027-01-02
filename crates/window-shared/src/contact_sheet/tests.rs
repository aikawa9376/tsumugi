// The tables of the phone's `ContactSheetTest.kt`: both draw the same sheet.
use super::*;

fn grids(width: u32, height: u32) -> String {
    (1..=9)
        .map(|count| {
            let l = layout(count, width, height, 2048);
            assert!(
                l.width().max(l.height()) <= 2048,
                "{count} frames of {width}×{height}"
            );
            format!("{}x{}", l.columns, l.rows)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn the_grid_shows_the_frames_of_every_shape_as_large_as_it_can() {
    let table = [
        ((9000, 19500), "1x1 2x1 3x1 4x1 3x2 3x2 4x2 4x2 5x2"),
        ((16000, 10000), "1x1 1x2 2x2 2x2 2x3 2x3 2x4 2x4 3x3"),
        ((30000, 10000), "1x1 1x2 1x3 1x4 1x5 2x3 2x4 2x4 2x5"),
        ((10000, 10000), "1x1 2x1 2x2 2x2 3x2 3x2 3x3 3x3 3x3"),
    ];
    for ((width, height), grid) in table {
        assert_eq!(grids(width, height), grid, "{width}×{height}");
    }
}

#[test]
fn a_wider_strip_than_three_to_one_still_fits() {
    grids(50000, 1000);
    grids(1000, 50000);
}

#[test]
fn tiles_are_sized_to_the_sheet_in_whole_pixels() {
    let l = layout(6, 1080, 2340, 2048);
    assert_eq!((l.columns, l.rows), (3, 2));
    assert_eq!((l.tile_width, l.tile_height), (442, 957));
    assert_eq!((l.width(), l.height()), (1382, 2046));
    assert_eq!((l.tile_left(0), l.tile_top(0)), (16, 48));
    assert_eq!(
        (l.tile_left(4), l.tile_top(4)),
        (16 + 442 + 12, 48 + 28 + 957 + 12)
    );
}

#[test]
fn a_frame_is_never_enlarged_beyond_its_source() {
    let l = layout(4, 320, 240, 2048);
    assert_eq!((l.tile_width, l.tile_height), (320, 240));
}

#[test]
fn a_smaller_sheet_keeps_within_its_edge() {
    for edge in [1600, 1280] {
        let l = layout(6, 1080, 2340, edge);
        assert!(l.width().max(l.height()) <= edge);
    }
}

#[test]
fn a_time_is_told_in_minutes_seconds_and_tenths() {
    assert_eq!(stamp(0), "00:00.0");
    assert_eq!(stamp(1299), "00:01.2");
    assert_eq!(stamp(8400), "00:08.4");
    assert_eq!(stamp(60_000), "01:00.0");
    assert_eq!(stamp(6_000_000), "100:00.0");
}

#[test]
fn a_shorter_recording_gets_fewer_frames() {
    assert_eq!(most_frames(1500), 4);
    assert_eq!(most_frames(3000), 6);
    assert_eq!(most_frames(8000), 9);
    assert_eq!(most_frames(600_000), 9);
}

fn shade(value: u8) -> RgbaImage {
    RgbaImage::from_pixel(4, 4, Rgba([value, value, value, 255]))
}

fn chosen(values: &[u8], most: usize) -> Vec<usize> {
    let shades: Vec<_> = values.iter().copied().map(shade).collect();
    choose(&shades.iter().collect::<Vec<_>>(), most)
}

#[test]
fn a_change_of_a_part_of_the_screen_counts_and_a_blinking_cursor_does_not() {
    let still = RgbaImage::from_pixel(32, 32, Rgba([20, 20, 20, 255]));
    let mut menu = still.clone();
    fill(&mut menu, 4, 4, 8, 8, Rgba([32, 32, 32, 255]));
    let mut cursor = still.clone();
    fill(&mut cursor, 4, 4, 1, 1, Rgba([60, 60, 60, 255]));

    assert_eq!(difference(&still, &menu), 12.0);
    assert!(difference(&still, &cursor) < SAME_FRAME);
}

#[test]
fn frames_differ_by_the_mean_of_their_channels() {
    assert_eq!(difference(&shade(10), &shade(10)), 0.0);
    assert_eq!(difference(&shade(10), &shade(30)), 20.0);
    assert_eq!(difference(&shade(0), &RgbaImage::new(1, 1)), 255.0);
}

#[test]
fn frames_that_look_the_same_appear_once() {
    assert_eq!(chosen(&[50; 12], 9), [0]);
    assert_eq!(chosen(&[0, 0, 1, 90, 90], 9), [0, 3]);
    assert!(chosen(&[], 9).is_empty());
}

#[test]
fn a_slow_change_is_not_dropped_as_sameness() {
    assert_eq!(chosen(&[0, 1, 2, 3, 4], 9), [0, 3]);
}

#[test]
fn the_first_the_last_and_the_largest_changes_are_kept_in_order() {
    // Steps of 10, with jumps into frames 3 and 8.
    let values = [0, 10, 20, 100, 110, 120, 130, 140, 220, 230, 240];
    assert_eq!(chosen(&values, 4), [0, 3, 8, 10]);
}

#[test]
fn no_more_frames_are_chosen_than_asked_for() {
    let values: Vec<u8> = (0..24).map(|i| i * 10).collect();
    let chosen = chosen(&values, 9);
    assert_eq!(chosen.len(), 9);
    assert_eq!((chosen[0], chosen[8]), (0, 23));
    assert!(chosen.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn a_recording_keeps_its_last_frame_though_nothing_changed() {
    let shades: Vec<_> = [0, 90, 90, 90].into_iter().map(shade).collect();
    let refs: Vec<_> = shades.iter().collect();
    assert_eq!(choose_ending_on_last(&refs, 9), [0, 1, 3]);

    let shades: Vec<_> = (0..12).map(|i| shade(i * 20)).chain([shade(220)]).collect();
    let refs: Vec<_> = shades.iter().collect();
    let chosen = choose_ending_on_last(&refs, 4);
    assert_eq!(chosen.len(), 4);
    assert_eq!(chosen.last(), Some(&12));
}

fn times(frames: Frames) -> Vec<u64> {
    frames.into_all().iter().map(|f| f.milliseconds).collect()
}

#[test]
fn a_frame_like_the_last_kept_is_held_only_while_it_is_the_latest() {
    let mut frames = Frames::default();
    assert!(frames.is_empty());
    for (ms, value) in [(0, 0), (250, 0), (500, 90), (750, 90), (1000, 90)] {
        frames.push(ms, shade(value));
    }
    assert_eq!(times(frames), [0, 500, 1000]);
}

#[test]
fn a_large_frame_is_scaled_to_what_a_sheet_can_show() {
    let mut frames = Frames::default();
    frames.push(0, RgbaImage::new(4096, 1024));
    assert_eq!(frames.into_all()[0].image.dimensions(), (2048, 512));
}

#[test]
fn frames_past_the_room_lose_the_smallest_changes_between_the_ends() {
    // Room for four frames of 64 bytes.
    let mut frames = Frames {
        most_bytes: 4 * 64,
        ..Default::default()
    };
    for (ms, value) in [(0, 0), (1, 100), (2, 105), (3, 200), (4, 250)] {
        frames.push(ms, shade(value));
    }
    assert_eq!(times(frames), [0, 1, 3, 4]);
}

#[test]
fn a_caption_is_never_smaller_than_fourteen_pixels_and_drops_its_number_when_narrow() {
    assert_eq!(caption_size(100), 14);
    assert_eq!(caption_size(400), 15);
    assert_eq!(caption_size(800), 16);
    assert_eq!(caption(1, 1000, 170), (Some("#2".into()), "00:01.0".into()));
    assert_eq!(caption(1, 1000, 169), (None, "00:01.0".into()));
}

#[test]
fn the_summary_drops_the_size_on_a_narrow_sheet() {
    assert_eq!(
        summary(6, 8400, [1080, 2340], 480),
        (
            "6 frames · 00:08.4".into(),
            Some("1080×2340 · left → right".into())
        )
    );
    assert_eq!(summary(6, 8400, [1080, 2340], 479).1, None);
}

#[test]
fn the_sheet_is_encoded_smaller_step_by_step_until_it_fits() {
    let mut tried = Vec::new();
    let found = first_fitting(10, |step| {
        tried.push(step);
        let fits = step
            == Encoding {
                max_edge: 1600,
                quality: Some(86),
            };
        Ok(vec![0; if fits { 10 } else { 11 }])
    })
    .unwrap();
    assert_eq!(found.unwrap().0.max_edge, 1600);
    let step = |max_edge| move |quality| Encoding { max_edge, quality };
    let expected: Vec<_> = [None, Some(86), Some(80), Some(74)]
        .map(step(2048))
        .into_iter()
        .chain([None, Some(86)].map(step(1600)))
        .collect();
    assert_eq!(tried, expected);
}

#[test]
fn a_sheet_that_never_fits_is_given_up() {
    let mut tries = 0;
    let found = first_fitting(1, |_| {
        tries += 1;
        Ok(vec![0; 2])
    });
    assert_eq!(found, Ok(None));
    assert_eq!(tries, 12);
}

#[test]
fn a_sheet_is_composed_under_the_limit_a_work_host_takes() {
    let mut frames = Frames::default();
    for i in 0..12u32 {
        // Blocks of noise, more than a PNG can keep small.
        frames.push(
            u64::from(i) * 250,
            RgbaImage::from_fn(900, 700, |x, y| {
                let v = (x / 8 * 31 + y / 8 * 17 + i * 101).wrapping_mul(2_654_435_761) >> 13;
                Rgba([v as u8, (v >> 8) as u8, (i * 20) as u8, 255])
            }),
        );
    }
    let sheet = compose(frames, 3000, [900, 700]).unwrap();
    assert!(sheet.data.len() <= MAX_KEPT_FILE_BYTES as usize);
    let picture = image::load_from_memory(&sheet.data).unwrap();
    assert!(picture.width().max(picture.height()) <= 2048);
}

#[test]
fn a_sheet_of_one_small_frame_is_a_png_with_the_frame_untouched() {
    let mut frames = Frames::default();
    frames.push(0, RgbaImage::from_pixel(200, 100, Rgba([10, 200, 30, 255])));
    let sheet = compose(frames, 100, [200, 100]).unwrap();
    assert_eq!(sheet.mime, "image/png");
    let picture = image::load_from_memory(&sheet.data).unwrap().into_rgba8();
    // Under the header bar and the caption.
    assert_eq!(picture.get_pixel(16, 48 + 28).0, [10, 200, 30, 255]);
    assert_eq!(picture.get_pixel(15, 48).0, LINE.0);
}
