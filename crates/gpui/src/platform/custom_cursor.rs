use crate::{DevicePixels, Point, Size, point, size};
use anyhow::{Context as _, Result};

/// A cursor that an application draws itself, shown with [`CursorStyle::Custom`].
///
/// Declare it as a `static`:
///
/// ```
/// use gpui::{CursorStyle, CustomCursor, point, size};
///
/// static DOT: CustomCursor = CustomCursor {
///     name: "dot",
///     svg: "<svg xmlns='http://www.w3.org/2000/svg' width='16' height='16'>\
///           <circle cx='8' cy='8' r='5' stroke='white' stroke-width='2'/></svg>",
///     size: size(16, 16),
///     hotspot: point(8, 8),
/// };
///
/// let style = CursorStyle::Custom(&DOT);
/// ```
///
/// The platform turns the SVG into a native cursor the first time a window shows it at a scale
/// factor, and keeps that cursor until the application ends. When it can't, it logs the error
/// and shows the default arrow.
///
/// [`CursorStyle::Custom`]: crate::CursorStyle::Custom
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CustomCursor {
    /// A name for log messages and debug output.
    pub name: &'static str,
    /// The source of an SVG document without text or embedded pictures. Its root element gives
    /// the same `width` and `height` as [`CustomCursor::size`], because a browser takes the
    /// size of the cursor from there.
    pub svg: &'static str,
    /// The size in logical pixels. Browsers ignore cursors above 128 by 128, and Chrome shows
    /// those above 32 by 32 only where they lie inside the page as a whole.
    pub size: Size<u16>,
    /// The point of the image that lies on the mouse position, in logical pixels from the top
    /// left corner.
    pub hotspot: Point<u16>,
}

/// A [`CustomCursor`] drawn for one scale factor.
pub struct CustomCursorBitmap {
    /// The size of the bitmap.
    pub size: Size<DevicePixels>,
    /// The pixel of the bitmap that lies on the mouse position.
    pub hotspot: Point<DevicePixels>,
    /// Rows of RGBA pixels with premultiplied alpha, from the top and without padding.
    pub rgba: Vec<u8>,
}

impl CustomCursor {
    /// Draws the cursor for a display with `scale_factor` device pixels to a logical pixel.
    ///
    /// Platform backends call this to make a native cursor.
    pub fn rasterize(&self, scale_factor: f32) -> Result<CustomCursorBitmap> {
        self.try_rasterize(scale_factor)
            .with_context(|| format!("failed to draw the cursor {:?}", self.name))
    }

    fn try_rasterize(&self, scale_factor: f32) -> Result<CustomCursorBitmap> {
        let tree = usvg::Tree::from_str(self.svg, &usvg::Options::default())?;
        let logical = self.size.map(f32::from);
        anyhow::ensure!(
            tree.size().width() == logical.width && tree.size().height() == logical.height,
            "the SVG is {} by {}, but the cursor is {} by {}",
            tree.size().width(),
            tree.size().height(),
            self.size.width,
            self.size.height,
        );

        let bitmap_size = logical.map(|length| (length * scale_factor).round().max(1.) as u32);
        let mut pixmap = resvg::tiny_skia::Pixmap::new(bitmap_size.width, bitmap_size.height)
            .context("the size is out of range")?;
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(
                bitmap_size.width as f32 / logical.width,
                bitmap_size.height as f32 / logical.height,
            ),
            &mut pixmap.as_mut(),
        );

        // The pixel that holds the hotspot. One on the far edge of the image belongs to the last.
        let pixel_at = |logical: u16, length: u32| {
            DevicePixels(((f32::from(logical) * scale_factor) as u32).min(length - 1) as i32)
        };
        Ok(CustomCursorBitmap {
            size: size(
                DevicePixels(bitmap_size.width as i32),
                DevicePixels(bitmap_size.height as i32),
            ),
            hotspot: point(
                pixel_at(self.hotspot.x, bitmap_size.width),
                pixel_at(self.hotspot.y, bitmap_size.height),
            ),
            rgba: pixmap.take(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CursorStyle;

    /// The left half is opaque red and the right half is half transparent white.
    static HALVES: CustomCursor = CustomCursor {
        name: "halves",
        svg: "<svg xmlns='http://www.w3.org/2000/svg' width='20' height='10'>\
              <path fill='#f00' d='M0 0h10v10H0z'/>\
              <path fill='#fff' fill-opacity='.5' d='M10 0h10v10H10z'/></svg>",
        size: size(20, 10),
        hotspot: point(5, 10),
    };

    #[test]
    fn draws_at_each_scale_factor() {
        for (scale_factor, width, height, hotspot) in [
            (1., 20, 10, (5, 9)),
            (1.25, 25, 13, (6, 12)),
            (1.5, 30, 15, (7, 14)),
            (2., 40, 20, (10, 19)),
        ] {
            let bitmap = HALVES.rasterize(scale_factor).unwrap();
            assert_eq!(bitmap.size, size(DevicePixels(width), DevicePixels(height)));
            assert_eq!(
                bitmap.hotspot,
                point(DevicePixels(hotspot.0), DevicePixels(hotspot.1)),
                "at scale factor {scale_factor}"
            );
            assert_eq!(bitmap.rgba.len(), (width * height * 4) as usize);
            assert_eq!(bitmap.rgba[..4], [255, 0, 0, 255]);
            assert_eq!(
                bitmap.rgba[bitmap.rgba.len() - 4..],
                [128, 128, 128, 128],
                "the alpha is premultiplied"
            );
        }
    }

    #[test]
    fn reports_what_it_cannot_draw() {
        let error = |cursor: CustomCursor, scale_factor| {
            format!("{:#}", cursor.rasterize(scale_factor).err().unwrap())
        };
        let wrong_size = CustomCursor {
            size: size(24, 24),
            ..HALVES
        };
        assert_eq!(
            error(wrong_size, 1.),
            "failed to draw the cursor \"halves\": the SVG is 20 by 10, but the cursor is 24 by 24"
        );
        let broken = CustomCursor {
            svg: "<svg",
            ..HALVES
        };
        assert!(error(broken, 1.).starts_with("failed to draw the cursor \"halves\": "));
        assert!(error(HALVES, f32::INFINITY).ends_with("the size is out of range"));
    }

    #[test]
    fn equal_cursors_make_equal_styles() {
        static COPY: CustomCursor = HALVES;
        static OTHER: CustomCursor = CustomCursor {
            hotspot: point(0, 0),
            ..HALVES
        };
        assert_eq!(CursorStyle::Custom(&HALVES), CursorStyle::Custom(&COPY));
        assert_ne!(CursorStyle::Custom(&HALVES), CursorStyle::Custom(&OTHER));
    }
}
