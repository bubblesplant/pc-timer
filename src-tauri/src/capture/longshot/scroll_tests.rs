use image::{Rgba, RgbaImage};

use super::{Axis, Longshot, Match};

const VIEW_WIDTH: u32 = 768;
const VIEW_LENGTH: u32 = 480;
const PANE_LEFT: u32 = 98;
const PANE_WIDTH: u32 = 478;
const PAGE_LENGTH: u32 = 1_320;
const PAPER: Rgba<u8> = Rgba([250, 245, 228, 255]);
const PANEL: Rgba<u8> = Rgba([247, 241, 223, 255]);
const BORDERS: Rgba<u8> = Rgba([227, 221, 202, 255]);
const INK: Rgba<u8> = Rgba([98, 113, 120, 255]);
const STICKY_VIEW_WIDTH: u32 = 982;
const STICKY_VIEW_LENGTH: u32 = 510;
const STICKY_PANE_LEFT: u32 = 358;
const STICKY_PANE_WIDTH: u32 = 228;
const STICKY_TITLE_LENGTH: u32 = 48;

fn rectangle(image: &mut RgbaImage, left: u32, top: u32, width: u32, height: u32, color: Rgba<u8>) {
    for row in top..top + height {
        for column in left..left + width {
            image.put_pixel(column, row, color);
        }
    }
}

fn text(image: &mut RgbaImage, left: u32, top: u32, width: u32, seed: u32) {
    for glyph in 0..width / 7 {
        let code = seed
            .wrapping_mul(0x9e37_79b9)
            .wrapping_add(glyph * 12_347)
            .rotate_left(glyph % 23);
        if code.is_multiple_of(7) {
            continue;
        }
        for row in 0..9 {
            for column in 0..5 {
                if code.rotate_left(row * 5 + column) & 7 < 4 {
                    image.put_pixel(left + glyph * 7 + column, top + row, INK);
                }
            }
        }
    }
}

fn document() -> RgbaImage {
    let mut page = RgbaImage::from_pixel(PANE_WIDTH, PAGE_LENGTH, PAPER);
    let mut top = 13;
    for card in 0..9 {
        let card_height = 85 + card * 13 % 41;
        let card_width = 420 - card * 37 % 119;
        let left = 21 + card * 11 % 30;
        rectangle(&mut page, left, top, card_width, card_height, BORDERS);
        rectangle(
            &mut page,
            left + 1,
            top + 1,
            card_width - 2,
            card_height - 2,
            PANEL,
        );
        for line in 0..(card_height - 22) / 16 {
            let width = card_width - 34 - (card * 29 + line * 63) % 135;
            text(
                &mut page,
                left + 10,
                top + 9 + line * 16,
                width,
                card * 17 + line,
            );
        }
        top += card_height + 23;
    }
    page
}

fn repeated_document() -> RgbaImage {
    let mut tile = RgbaImage::from_pixel(PANE_WIDTH, 61, PANEL);
    rectangle(&mut tile, 14, 10, PANE_WIDTH - 28, 1, BORDERS);
    text(&mut tile, 39, 22, 270, 4);
    text(&mut tile, 39, 40, 188, 7);
    RgbaImage::from_fn(PANE_WIDTH, PAGE_LENGTH, |column, row| {
        *tile.get_pixel(column, row % tile.height())
    })
}

fn view(page: &RgbaImage, axis: Axis, offset: u32, toast: bool) -> RgbaImage {
    let mut frame = RgbaImage::from_pixel(VIEW_WIDTH, VIEW_LENGTH, PAPER);
    for row in 0..VIEW_LENGTH {
        for column in 0..PANE_WIDTH {
            frame.put_pixel(
                PANE_LEFT + column,
                row,
                *page.get_pixel(column, offset + row),
            );
        }
    }
    rectangle(&mut frame, 0, 0, 72, VIEW_LENGTH, PANEL);
    rectangle(&mut frame, 72, 0, 1, VIEW_LENGTH, BORDERS);
    rectangle(&mut frame, 606, 0, VIEW_WIDTH - 606, VIEW_LENGTH, PANEL);
    rectangle(&mut frame, 605, 0, 1, VIEW_LENGTH, BORDERS);
    rectangle(&mut frame, 607, 143, VIEW_WIDTH - 607, 27, BORDERS);
    for item in 0..11 {
        text(&mut frame, 12, 13 + item * 31, 43, item + 12);
        let top = 9 + item * 41;
        rectangle(&mut frame, 618, top, 9, 9, Rgba([177, 129, 88, 255]));
        text(&mut frame, 639, top, 82 + item * 13 % 39, item + 73);
        rectangle(&mut frame, 607, top + 23, 160, 1, BORDERS);
    }
    rectangle(&mut frame, 590, 0, 4, VIEW_LENGTH, PANEL);
    rectangle(&mut frame, 590, 8 + offset / 4, 4, 92, BORDERS);
    if toast {
        rectangle(&mut frame, 240, 166, 168, 86, Rgba([64, 61, 56, 255]));
        text(&mut frame, 263, 207, 116, 43);
    }
    let (width, height) = axis.orient(VIEW_WIDTH, VIEW_LENGTH);
    RgbaImage::from_fn(width, height, |column, row| {
        let (across, along) = axis.orient(column, row);
        *frame.get_pixel(across, along)
    })
}

fn gradient_view(page: &RgbaImage, axis: Axis, offset: u32) -> RgbaImage {
    let mut frame = view(page, axis, offset, false);
    for along in 0..VIEW_LENGTH {
        for across in 0..PANE_WIDTH {
            let (column, row) = axis.orient(PANE_LEFT + across, along);
            let color = frame.get_pixel_mut(column, row);
            if *color != INK {
                let shade = ((11 * along + 3 * across) / VIEW_LENGTH) as u8;
                for channel in &mut color.0[..3] {
                    *channel = channel.saturating_sub(shade);
                }
            }
        }
    }
    frame
}

fn sticky_title_view(page: &RgbaImage, axis: Axis, offset: u32) -> RgbaImage {
    let mut frame = RgbaImage::from_pixel(STICKY_VIEW_WIDTH, STICKY_VIEW_LENGTH, PAPER);
    let pane = image::imageops::crop_imm(page, 0, offset, STICKY_PANE_WIDTH, STICKY_VIEW_LENGTH);
    image::imageops::replace(&mut frame, &*pane, i64::from(STICKY_PANE_LEFT), 0);
    rectangle(&mut frame, 0, 0, 330, STICKY_VIEW_LENGTH, PANEL);
    rectangle(&mut frame, 620, 0, 362, STICKY_VIEW_LENGTH, PANEL);
    for item in 0..11 {
        text(&mut frame, 29, 19 + item * 42, 192, item + 71);
        text(&mut frame, 705, 21 + item * 43, 224, item + 134);
    }
    rectangle(&mut frame, 602, 0, 5, STICKY_VIEW_LENGTH, PANEL);
    rectangle(&mut frame, 602, 17 + offset / 4, 5, 86, BORDERS);
    rectangle(
        &mut frame,
        STICKY_PANE_LEFT,
        0,
        STICKY_PANE_WIDTH,
        STICKY_TITLE_LENGTH,
        Rgba([202, 218, 239, 255]),
    );
    for column in (14..STICKY_PANE_WIDTH).step_by(20) {
        rectangle(
            &mut frame,
            STICKY_PANE_LEFT + column,
            0,
            8,
            STICKY_TITLE_LENGTH,
            Rgba([154, 170, 211, 255]),
        );
    }
    for item in 0..3 {
        text(
            &mut frame,
            STICKY_PANE_LEFT + 8,
            6 + item * 13,
            208,
            item + 17,
        );
    }
    let (width, height) = axis.orient(STICKY_VIEW_WIDTH, STICKY_VIEW_LENGTH);
    RgbaImage::from_fn(width, height, |column, row| {
        let (across, along) = axis.orient(column, row);
        *frame.get_pixel(across, along)
    })
}

fn shot(axis: Axis, first: RgbaImage) -> Longshot {
    Longshot::new("scroll-fixture".to_owned(), axis, first)
}

fn assert_pane(shot: &Longshot, page: &RgbaImage, axis: Axis, final_offset: u32) {
    let result = shot.stitch.render();
    let length = VIEW_LENGTH + final_offset;
    assert_eq!(result.dimensions(), axis.orient(VIEW_WIDTH, length));
    for row in 0..length {
        for column in 0..PANE_WIDTH {
            let (result_column, result_row) = axis.orient(PANE_LEFT + column, row);
            assert_eq!(
                result.get_pixel(result_column, result_row),
                page.get_pixel(column, row),
                "拼接后的滚动内容与原文档在 ({column}, {row}) 不一致"
            );
        }
    }
}

#[test]
fn adds_real_content_between_fixed_sidebars_on_both_axes() {
    let page = document();
    for axis in [Axis::Vertical, Axis::Horizontal] {
        let mut shot = shot(axis, view(&page, axis, 0, false));
        for (offset, sections) in [(106, 2), (248, 3)] {
            let snapshot = shot.add(&view(&page, axis, offset, false));
            assert_eq!(snapshot.alignment, Match::Added);
            assert_eq!(snapshot.sections, sections);
            assert_eq!(snapshot.viewport_offset_px, Some(offset));
        }
        assert_pane(&shot, &page, axis, 248);
    }
}

#[test]
fn adds_new_content_when_a_toast_temporarily_obscures_the_overlap() {
    let page = document();
    let axis = Axis::Vertical;
    let mut shot = shot(axis, view(&page, axis, 0, false));
    for (offset, toast) in [(111, true), (205, false)] {
        let snapshot = shot.add(&view(&page, axis, offset, toast));
        assert_eq!(snapshot.alignment, Match::Added);
        assert_eq!(snapshot.viewport_offset_px, Some(offset));
    }
    assert_eq!(shot.snapshot.sections, 3);
    assert_pane(&shot, &page, axis, 205);
}

#[test]
fn returning_to_stitched_content_or_showing_a_toast_does_not_add_sections() {
    let page = document();
    let axis = Axis::Vertical;
    let mut shot = shot(axis, view(&page, axis, 0, false));
    for offset in [137, 251] {
        assert_eq!(
            shot.add(&view(&page, axis, offset, false)).alignment,
            Match::Added
        );
    }
    let before = shot.stitch.render();
    let rewind = shot.add(&view(&page, axis, 115, false));
    assert_eq!(rewind.alignment, Match::Unchanged);
    assert_eq!(rewind.viewport_offset_px, Some(115));
    assert_eq!(rewind.sections, 3);
    assert_eq!(shot.add(&view(&page, axis, 115, true)).sections, 3);
    assert!(shot.stitch.render() == before);

    let forward = shot.add(&view(&page, axis, 308, false));
    assert_eq!(forward.alignment, Match::Added);
    assert_eq!(forward.sections, 4);
    assert_eq!(forward.viewport_offset_px, Some(308));
    assert_pane(&shot, &page, axis, 308);
}

#[test]
fn scroll_thumb_does_not_resolve_repeated_content_ambiguity() {
    let page = repeated_document();
    let axis = Axis::Vertical;
    let first = view(&page, axis, 0, false);
    let mut shot = shot(axis, first.clone());
    let candidate = shot.add(&view(&page, axis, 37, false));
    assert_eq!(candidate.sections, 1);
    assert!(shot.stitch.render() == first);
}

#[test]
fn appends_and_rewinds_text_through_a_fixed_gradient_on_both_axes() {
    let page = document();
    for axis in [Axis::Vertical, Axis::Horizontal] {
        let mut shot = shot(axis, gradient_view(&page, axis, 0));
        for (offset, sections) in [(106, 2), (248, 3)] {
            let snapshot = shot.add(&gradient_view(&page, axis, offset));
            assert_eq!(snapshot.alignment, Match::Added, "滚动位置 {offset}");
            assert_eq!(snapshot.sections, sections);
            assert_eq!(snapshot.viewport_offset_px, Some(offset));
            assert_eq!(
                (snapshot.width_px, snapshot.height_px),
                axis.orient(VIEW_WIDTH, VIEW_LENGTH + offset)
            );
        }

        let result = shot.stitch.render();
        for along in 0..VIEW_LENGTH + 248 {
            for across in 0..PANE_WIDTH {
                let (column, row) = axis.orient(PANE_LEFT + across, along);
                assert_eq!(
                    *result.get_pixel(column, row) == INK,
                    *page.get_pixel(across, along) == INK,
                    "文字像素在 ({across}, {along}) 没有对齐"
                );
            }
        }

        for offset in [123, 0] {
            let snapshot = shot.add(&gradient_view(&page, axis, offset));
            assert_eq!(snapshot.alignment, Match::Unchanged, "回滚位置 {offset}");
            assert_eq!(snapshot.viewport_offset_px, Some(offset));
            assert_eq!(snapshot.sections, 3);
        }
        assert!(shot.stitch.render() == result);
    }
}

#[test]
fn a_gradient_and_moving_scroll_thumb_do_not_add_blank_content() {
    let page = RgbaImage::from_pixel(PANE_WIDTH, PAGE_LENGTH, PAPER);
    let axis = Axis::Vertical;
    let first = gradient_view(&page, axis, 120);
    let mut shot = shot(axis, first.clone());
    let candidate = shot.add(&gradient_view(&page, axis, 48));
    assert_eq!(candidate.sections, 1);
    assert!(shot.stitch.render() == first);
}

#[test]
fn advances_past_four_sections_with_a_fixed_title_on_a_narrow_pane() {
    let page = document();
    for axis in [Axis::Vertical, Axis::Horizontal] {
        let first = sticky_title_view(&page, axis, 0);
        let mut shot = shot(axis, first.clone());
        for (offset, sections) in [(52, 2), (124, 3), (213, 4), (431, 5), (467, 6)] {
            let snapshot = shot.add(&sticky_title_view(&page, axis, offset));
            assert_eq!(snapshot.alignment, Match::Added, "滚动位置 {offset}");
            assert_eq!(snapshot.viewport_offset_px, Some(offset));
            assert_eq!(snapshot.sections, sections);
            assert_eq!(
                (snapshot.width_px, snapshot.height_px),
                axis.orient(STICKY_VIEW_WIDTH, STICKY_VIEW_LENGTH + offset)
            );
        }
        let before_rewind = shot.stitch.render();
        let rewind = shot.add(&sticky_title_view(&page, axis, 241));
        assert_eq!(rewind.alignment, Match::Unchanged);
        assert_eq!(rewind.viewport_offset_px, Some(241));
        assert_eq!(rewind.sections, 6);
        assert!(shot.stitch.render() == before_rewind);

        let resumed = shot.add(&sticky_title_view(&page, axis, 540));
        assert_eq!(resumed.alignment, Match::Added);
        assert_eq!(resumed.viewport_offset_px, Some(540));
        assert_eq!(resumed.sections, 7);
        let result = shot.stitch.render();
        let length = STICKY_VIEW_LENGTH + 540;
        assert_eq!(result.dimensions(), axis.orient(STICKY_VIEW_WIDTH, length));
        for along in 0..length {
            for across in 0..STICKY_PANE_WIDTH {
                let (column, row) = axis.orient(STICKY_PANE_LEFT + across, along);
                let original = if along < STICKY_TITLE_LENGTH {
                    first.get_pixel(column, row)
                } else {
                    page.get_pixel(across, along)
                };
                assert_eq!(result.get_pixel(column, row), original);
            }
        }
    }
}

#[test]
fn repeated_content_below_a_fixed_title_does_not_prove_a_new_section() {
    let page = repeated_document();
    let axis = Axis::Vertical;
    let first = sticky_title_view(&page, axis, 0);
    let mut shot = shot(axis, first.clone());
    let snapshot = shot.add(&sticky_title_view(&page, axis, 37));
    assert_eq!(snapshot.sections, 1);
    assert!(shot.stitch.render() == first);
}

#[test]
fn a_bottom_popup_and_moving_scroll_thumb_do_not_add_to_a_stationary_pane() {
    let page = document();
    let axis = Axis::Vertical;
    let first = sticky_title_view(&page, axis, 0);
    let mut candidate = first.clone();
    rectangle(&mut candidate, 602, 0, 5, STICKY_VIEW_LENGTH, PANEL);
    rectangle(&mut candidate, 602, 45, 5, 86, BORDERS);
    rectangle(&mut candidate, 407, 403, 164, 77, Rgba([64, 61, 56, 255]));
    text(&mut candidate, 416, 427, 146, 169);
    text(&mut candidate, 416, 448, 132, 203);

    let mut shot = shot(axis, first.clone());
    assert_eq!(shot.add(&candidate).sections, 1);
    assert!(shot.stitch.render() == first);
}
