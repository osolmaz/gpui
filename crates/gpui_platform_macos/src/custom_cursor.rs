use std::{cell::RefCell, ptr};

use anyhow::{Context as _, Result};
use gpui::{CustomCursor, point, size};
use gpui_util::{ResultExt, collections::FxHashMap};
use objc2::{AnyThread, rc::Retained};
use objc2_app_kit::{NSBitmapImageRep, NSCursor, NSDeviceRGBColorSpace, NSImage};
use objc2_foundation::{NSInteger, NSPoint, NSSize};

/// The cursor for `CursorStyle::Move`, black with a white outline.
pub(crate) static MOVE: CustomCursor = CustomCursor {
    name: "move",
    svg: "<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24'>\
          <path stroke='#fff' stroke-width='2' stroke-linejoin='round' \
          d='M12 4l3 3h-2v4h4V9l3 3-3 3v-2h-4v4h2l-3 3-3-3h2v-4H7v2l-3-3 3-3v2h4V7H9z'/>\
          <path d='M12 4l3 3h-2v4h4V9l3 3-3 3v-2h-4v4h2l-3 3-3-3h2v-4H7v2l-3-3 3-3v2h4V7H9z'/>\
          </svg>",
    size: size(24, 24),
    hotspot: point(12, 12),
};

/// Returns the native cursor of `cursor`, or `None` when it can't be made.
///
/// Each is made once, with a bitmap for standard and one for Retina displays, and kept. So a
/// style always has the same `NSCursor`.
pub(crate) fn load_custom_cursor(cursor: &'static CustomCursor) -> Option<Retained<NSCursor>> {
    thread_local! {
        static CURSORS: RefCell<FxHashMap<&'static CustomCursor, Option<Retained<NSCursor>>>> =
            RefCell::default();
    }
    CURSORS.with_borrow_mut(|cursors| {
        cursors
            .entry(cursor)
            .or_insert_with(|| create_custom_cursor(cursor).log_err())
            .clone()
    })
}

fn create_custom_cursor(cursor: &CustomCursor) -> Result<Retained<NSCursor>> {
    let size = NSSize::new(cursor.size.width.into(), cursor.size.height.into());
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    for scale_factor in [1., 2.] {
        let bitmap = cursor.rasterize(scale_factor)?;
        let width = bitmap.size.width.0 as NSInteger;
        let height = bitmap.size.height.0 as NSInteger;
        // SAFETY: Null planes ask AppKit to allocate the pixels itself. The other arguments
        // describe rows of 8-bit RGBA without padding.
        let representation = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                ptr::null_mut(),
                width,
                height,
                8,
                4,
                true,
                false,
                NSDeviceRGBColorSpace,
                width * 4,
                32,
            )
        }
        .context("failed to create a cursor bitmap")?;
        let pixels = representation.bitmapData();
        anyhow::ensure!(!pixels.is_null(), "a cursor bitmap has no pixels");
        // SAFETY: The bitmap above holds `height` rows of `width * 4` bytes, which is the length
        // of `rgba`, and nothing else refers to it yet.
        unsafe { ptr::copy_nonoverlapping(bitmap.rgba.as_ptr(), pixels, bitmap.rgba.len()) };
        representation.setSize(size);
        image.addRepresentation(&representation);
    }
    Ok(NSCursor::initWithImage_hotSpot(
        NSCursor::alloc(),
        &image,
        NSPoint::new(cursor.hotspot.x.into(), cursor.hotspot.y.into()),
    ))
}
