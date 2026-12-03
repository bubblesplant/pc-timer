use std::ptr::null_mut;

use windows_sys::Win32::{
    Foundation::POINT,
    Graphics::Gdi::{DeleteObject, GdiFlush, HDC},
    UI::WindowsAndMessaging::{
        CURSOR_SHOWING, CURSOR_SUPPRESSED, CURSORINFO, CopyImage, DI_NOMIRROR, DI_NORMAL,
        DestroyCursor, DrawIconEx, GetCursorInfo, GetIconInfo, HCURSOR, ICONINFO, IMAGE_CURSOR,
    },
};

use super::Rect;

struct CursorImage(HCURSOR);

impl Drop for CursorImage {
    fn drop(&mut self) {
        unsafe { DestroyCursor(self.0) };
    }
}

pub(super) struct FrameCursor {
    image: CursorImage,
    point: POINT,
    hotspot: (u32, u32),
}

fn visible_in(info: &CURSORINFO, selection: Rect) -> bool {
    info.flags & (CURSOR_SHOWING | CURSOR_SUPPRESSED) == CURSOR_SHOWING
        && !info.hCursor.is_null()
        && selection.contains(info.ptScreenPos)
}

fn draw_origin(point: POINT, hotspot: (u32, u32), tile: Rect) -> Option<(i32, i32)> {
    let left = i64::from(point.x) - i64::from(hotspot.0);
    let top = i64::from(point.y) - i64::from(hotspot.1);
    if left >= tile.right() || top >= tile.bottom() {
        return None;
    }
    let x = i32::try_from(left - i64::from(tile.x)).ok()?;
    let y = i32::try_from(top - i64::from(tile.y)).ok()?;
    Some((x, y))
}

impl FrameCursor {
    pub(super) fn capture(selection: Rect) -> Option<Self> {
        let mut info = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetCursorInfo(&mut info) } == 0 {
            return None;
        }
        Self::from_info(info, selection)
    }

    fn from_info(info: CURSORINFO, selection: Rect) -> Option<Self> {
        if !visible_in(&info, selection) {
            return None;
        }
        let copied = unsafe { CopyImage(info.hCursor, IMAGE_CURSOR, 0, 0, 0) };
        if copied.is_null() {
            return None;
        }
        let image = CursorImage(copied);
        let mut icon = ICONINFO::default();
        if unsafe { GetIconInfo(image.0, &mut icon) } == 0 {
            return None;
        }
        for bitmap in [icon.hbmMask, icon.hbmColor] {
            if !bitmap.is_null() {
                unsafe { DeleteObject(bitmap) };
            }
        }
        Some(Self {
            image,
            point: info.ptScreenPos,
            hotspot: (icon.xHotspot, icon.yHotspot),
        })
    }

    pub(super) fn draw(&self, memory: HDC, tile: Rect) -> bool {
        let Some((x, y)) = draw_origin(self.point, self.hotspot, tile) else {
            return true;
        };
        let drawn = unsafe {
            DrawIconEx(
                memory,
                x,
                y,
                self.image.0,
                0,
                0,
                0,
                null_mut(),
                DI_NORMAL | DI_NOMIRROR,
            )
        } != 0;
        (unsafe { GdiFlush() } != 0) && drawn
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Bitmap, MemoryDc, SelectedBitmap};
    use super::*;
    use windows_sys::Win32::{
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
            DIB_RGB_COLORS, GetPixel, SelectObject, SetPixelV,
        },
        UI::WindowsAndMessaging::CreateCursor,
    };

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn only_an_unsuppressed_cursor_within_the_selection_is_captured() {
        let selection = rect(-1600, -200, 1600, 1080);
        let mut info = CURSORINFO {
            flags: CURSOR_SHOWING,
            hCursor: std::ptr::dangling_mut(),
            ptScreenPos: POINT { x: -1600, y: -200 },
            ..Default::default()
        };
        assert!(visible_in(&info, selection));
        info.ptScreenPos.x = 0;
        assert!(!visible_in(&info, selection));
        info.ptScreenPos.x = -1;
        info.ptScreenPos.y = 880;
        assert!(!visible_in(&info, selection));
        info.ptScreenPos.y = 879;
        assert!(visible_in(&info, selection));
        info.flags = CURSOR_SHOWING | CURSOR_SUPPRESSED;
        assert!(!visible_in(&info, selection));
        info.flags = 0;
        assert!(!visible_in(&info, selection));
    }

    #[test]
    fn tiles_on_either_side_of_a_monitor_boundary_share_the_native_hotspot() {
        let point = POINT { x: 2, y: -46 };
        let hotspot = (8, 12);
        let left = rect(-100, -50, 100, 100);
        let right = rect(0, -50, 100, 100);
        assert_eq!(draw_origin(point, hotspot, left), Some((94, -8)));
        assert_eq!(draw_origin(point, hotspot, right), Some((-6, -8)));
        assert_eq!(draw_origin(point, hotspot, rect(-200, -50, 100, 100)), None);
    }

    #[test]
    fn native_cursor_clips_to_the_bitmap_and_preserves_the_and_xor_mask() {
        let mut and_mask = [255u8; 128];
        let mut xor_mask = [0u8; 128];
        and_mask[0] = 0b0110_1111;
        xor_mask[0] = 0b1010_0000;
        let original = unsafe {
            CreateCursor(
                null_mut(),
                1,
                0,
                32,
                32,
                and_mask.as_ptr().cast(),
                xor_mask.as_ptr().cast(),
            )
        };
        assert!(!original.is_null());
        let original = CursorImage(original);
        let tile = rect(-30, 40, 4, 2);
        let cursor = FrameCursor::from_info(
            CURSORINFO {
                flags: CURSOR_SHOWING,
                hCursor: original.0,
                ptScreenPos: POINT { x: -30, y: 40 },
                ..Default::default()
            },
            tile,
        )
        .unwrap();
        drop(original);

        let memory = MemoryDc(unsafe { CreateCompatibleDC(null_mut()) });
        assert!(!memory.0.is_null());
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: tile.width as i32,
                biHeight: -(tile.height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = null_mut();
        let bitmap = Bitmap(unsafe {
            CreateDIBSection(memory.0, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0)
        });
        assert!(!bitmap.0.is_null());
        let previous = unsafe { SelectObject(memory.0, bitmap.0) };
        assert!(!previous.is_null() && previous as isize != -1);
        let _selected = SelectedBitmap(&memory, previous);
        let background = 0x0019_327a;
        for x in 0..tile.width as i32 {
            assert_ne!(unsafe { SetPixelV(memory.0, x, 0, background) }, 0);
        }
        assert!(cursor.draw(memory.0, tile));
        let color = |x| unsafe { GetPixel(memory.0, x, 0) };
        assert_eq!(color(0), background);
        assert_eq!(color(1), background ^ 0x00ff_ffff);
        assert_eq!(color(2), 0);
        assert_eq!(color(3), background);
    }
}
