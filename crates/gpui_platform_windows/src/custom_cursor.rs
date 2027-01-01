use std::{cell::RefCell, ptr};

use anyhow::{Context as _, Result};
use gpui::{CustomCursor, swap_rgba_pa_to_bgra};
use gpui_util::{ResultExt, collections::FxHashMap};
use windows::{
    Win32::{
        Foundation::POINT,
        Graphics::Gdi::{
            BI_BITFIELDS, BITMAPINFO, BITMAPV5HEADER, CreateBitmap, CreateDIBSection,
            DIB_RGB_COLORS, MONITOR_DEFAULTTONEAREST, MonitorFromPoint,
        },
        UI::WindowsAndMessaging::{CreateIconIndirect, GetCursorPos, HCURSOR, ICONINFO},
    },
    core::{BOOL, Owned},
};

use crate::display::get_scale_factor_for_monitor;

/// Returns the native cursor of `cursor` for the monitor under the mouse, or `None` when it
/// can't be made.
///
/// Each is made once for a scale factor and never destroyed, because a window can show it at
/// any time.
pub(crate) fn load_custom_cursor(cursor: &'static CustomCursor) -> Option<HCURSOR> {
    thread_local! {
        static CURSORS: RefCell<FxHashMap<(&'static CustomCursor, u32), Option<HCURSOR>>> =
            RefCell::default();
    }
    let scale_factor = scale_factor_at_mouse().log_err().unwrap_or(1.);
    CURSORS.with_borrow_mut(|cursors| {
        *cursors
            .entry((cursor, scale_factor.to_bits()))
            .or_insert_with(|| create_custom_cursor(cursor, scale_factor).log_err())
    })
}

fn scale_factor_at_mouse() -> Result<f32> {
    let mut position = POINT::default();
    // SAFETY: The call writes one point to `position`, which outlives it.
    unsafe { GetCursorPos(&mut position) }?;
    // SAFETY: The call takes no pointers. It always finds a monitor with this flag.
    let monitor = unsafe { MonitorFromPoint(position, MONITOR_DEFAULTTONEAREST) };
    Ok(get_scale_factor_for_monitor(monitor)?)
}

fn create_custom_cursor(cursor: &CustomCursor, scale_factor: f32) -> Result<HCURSOR> {
    let mut bitmap = cursor.rasterize(scale_factor)?;
    // Windows multiplies the colors of a cursor by their alpha itself.
    for pixel in bitmap.rgba.chunks_exact_mut(4) {
        swap_rgba_pa_to_bgra(pixel);
    }
    let width = bitmap.size.width.0;
    let height = bitmap.size.height.0;

    let header = BITMAPV5HEADER {
        bV5Size: size_of::<BITMAPV5HEADER>() as u32,
        bV5Width: width,
        // A negative height puts the first row at the top.
        bV5Height: -height,
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5RedMask: 0x00ff_0000,
        bV5GreenMask: 0x0000_ff00,
        bV5BlueMask: 0x0000_00ff,
        bV5AlphaMask: 0xff00_0000,
        ..Default::default()
    };
    let mut bits = ptr::null_mut();
    // SAFETY: A BITMAPV5HEADER is a valid header for this call, which reads it and writes the
    // address of the pixels to `bits`. Both outlive the call. `Owned` frees the new bitmap once.
    let color = unsafe {
        Owned::new(CreateDIBSection(
            None,
            ptr::from_ref(&header).cast::<BITMAPINFO>(),
            DIB_RGB_COLORS,
            &mut bits,
            None,
            0,
        )?)
    };
    anyhow::ensure!(!bits.is_null(), "a cursor bitmap has no pixels");
    // SAFETY: The bitmap holds `height` rows of `width` 4-byte pixels, which need no padding.
    // That is the length of `rgba`, and `color` keeps the pixels alive.
    unsafe { ptr::copy_nonoverlapping(bitmap.rgba.as_ptr(), bits.cast(), bitmap.rgba.len()) };

    // Windows needs a mask but takes the transparency from the alpha. The rows of the mask have
    // one bit per pixel and end on 16 bits.
    let mask_bits = vec![0u16; (width as usize).div_ceil(16) * height as usize];
    // SAFETY: `mask_bits` holds all rows of the mask, and the call copies them. `Owned` frees
    // the new bitmap once.
    let mask = unsafe {
        Owned::new(CreateBitmap(
            width,
            height,
            1,
            1,
            Some(mask_bits.as_ptr().cast()),
        ))
    };
    anyhow::ensure!(!mask.is_invalid(), "failed to create a cursor mask");

    let info = ICONINFO {
        fIcon: BOOL::from(false),
        xHotspot: bitmap.hotspot.x.0 as u32,
        yHotspot: bitmap.hotspot.y.0 as u32,
        hbmMask: *mask,
        hbmColor: *color,
    };
    // SAFETY: `info` and its two bitmaps outlive the call, which copies them.
    let icon = unsafe { CreateIconIndirect(&info) }.context("failed to create a cursor")?;
    Ok(HCURSOR(icon.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};
    use windows::Win32::{
        Graphics::Gdi::{BITMAP, GetBitmapBits, GetObjectW},
        UI::WindowsAndMessaging::{DestroyCursor, GetIconInfo, HICON},
    };

    #[test]
    fn creates_a_cursor_for_each_scale_factor() {
        static CURSOR: CustomCursor = CustomCursor {
            name: "orange",
            svg: "<svg xmlns='http://www.w3.org/2000/svg' width='17' height='10'>\
                  <path fill='#ff8000' fill-opacity='.5' d='M0 0h17v10H0z'/></svg>",
            size: size(17, 10),
            hotspot: point(4, 9),
        };
        for (scale_factor, width, height, hotspot) in [(1., 17, 10, (4, 9)), (2., 34, 20, (8, 18))]
        {
            let cursor = create_custom_cursor(&CURSOR, scale_factor).unwrap();
            let mut info = ICONINFO::default();
            // SAFETY: `cursor` is valid, and the call writes `info`, whose bitmaps are then ours.
            let (mask, color) = unsafe {
                GetIconInfo(HICON(cursor.0), &mut info).unwrap();
                (Owned::new(info.hbmMask), Owned::new(info.hbmColor))
            };
            assert!(!info.fIcon.as_bool());
            assert!(!mask.is_invalid());
            assert_eq!((info.xHotspot, info.yHotspot), hotspot);

            let mut bitmap = BITMAP::default();
            let mut pixel = [0u8; 4];
            // SAFETY: Each call writes at most the size that it is given to a value of that size.
            unsafe {
                GetObjectW(
                    (*color).into(),
                    size_of::<BITMAP>() as i32,
                    Some(ptr::from_mut(&mut bitmap).cast()),
                );
                GetBitmapBits(*color, 4, pixel.as_mut_ptr().cast());
            }
            assert_eq!((bitmap.bmWidth, bitmap.bmHeight), (width, height));
            assert_eq!(pixel[3], 128, "the cursor keeps its alpha");
            assert!(pixel[2] >= 254, "the colors are not premultiplied");

            // SAFETY: Nothing uses the cursor after this.
            unsafe { DestroyCursor(cursor) }.unwrap();
        }
    }
}
