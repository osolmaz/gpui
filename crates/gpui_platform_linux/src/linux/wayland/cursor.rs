use crate::linux::Globals;
use crate::linux::{
    DEFAULT_CURSOR_ICON_NAME, cursor_style_to_icon_names, log_cursor_icon_warning,
    rasterize_custom_cursor, wayland::client::WaylandClientStatePtr,
};
use anyhow::{Context as _, Result, anyhow};
use gpui::{CursorStyle, CustomCursor, CustomCursorBitmap};
use gpui_util::{ResultExt, collections::FxHashMap};
use std::fs::File;
use std::io::{self, Write as _};
use std::os::fd::{AsFd as _, FromRawFd as _};

use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::protocol::{
    wl_buffer::WlBuffer,
    wl_pointer::WlPointer,
    wl_shm::{self, WlShm},
};
use wayland_client::{Connection, QueueHandle};
use wayland_cursor::{CursorImageBuffer, CursorTheme};

pub(crate) struct Cursor {
    loaded_theme: Option<LoadedTheme>,
    /// The buffer of each custom cursor at each scale it was shown at, or `None` when making it
    /// failed. The compositor may read a buffer at any time, so they stay until the client ends.
    custom_cursors: FxHashMap<(&'static CustomCursor, i32), Option<CustomCursorBuffer>>,
    size: u32,
    scaled_size: u32,
    surface: WlSurface,
    shm: WlShm,
    connection: Connection,
    qh: QueueHandle<WaylandClientStatePtr>,
}

struct CustomCursorBuffer {
    buffer: WlBuffer,
    width: i32,
    height: i32,
}

pub(crate) struct LoadedTheme {
    theme: CursorTheme,
    name: Option<String>,
    scaled_size: u32,
}

impl Drop for Cursor {
    fn drop(&mut self) {
        self.loaded_theme.take();
        for cursor in self.custom_cursors.values().flatten() {
            cursor.buffer.destroy();
        }
        self.surface.destroy();
    }
}

impl Cursor {
    pub fn new(connection: &Connection, globals: &Globals, size: u32) -> Self {
        let mut this = Self {
            loaded_theme: None,
            custom_cursors: FxHashMap::default(),
            size,
            scaled_size: size,
            surface: globals.compositor.create_surface(&globals.qh, ()),
            shm: globals.shm.clone(),
            connection: connection.clone(),
            qh: globals.qh.clone(),
        };
        this.set_theme_internal(None);
        this
    }

    fn set_theme_internal(&mut self, theme_name: Option<String>) {
        if let Some(loaded_theme) = self.loaded_theme.as_ref()
            && loaded_theme.name == theme_name
            && loaded_theme.scaled_size == self.scaled_size
        {
            return;
        }
        let result = if let Some(theme_name) = theme_name.as_ref() {
            CursorTheme::load_from_name(
                &self.connection,
                self.shm.clone(),
                theme_name,
                self.scaled_size,
            )
        } else {
            CursorTheme::load(&self.connection, self.shm.clone(), self.scaled_size)
        };
        if let Some(theme) = result
            .context("Wayland: Failed to load cursor theme")
            .log_err()
        {
            self.loaded_theme = Some(LoadedTheme {
                theme,
                name: theme_name,
                scaled_size: self.scaled_size,
            });
        }
    }

    pub fn set_theme(&mut self, theme_name: String) {
        self.set_theme_internal(Some(theme_name));
    }

    fn set_scaled_size(&mut self, scaled_size: u32) {
        self.scaled_size = scaled_size;
        let theme_name = self
            .loaded_theme
            .as_ref()
            .and_then(|loaded_theme| loaded_theme.name.clone());
        self.set_theme_internal(theme_name);
    }

    pub fn set_size(&mut self, size: u32) {
        self.size = size;
        self.set_scaled_size(size);
    }

    pub fn set_style(
        &mut self,
        wl_pointer: &WlPointer,
        serial_id: u32,
        style: CursorStyle,
        scale: i32,
    ) {
        if let CursorStyle::Custom(cursor) = style
            && self.set_custom(wl_pointer, serial_id, cursor, scale)
        {
            return;
        }
        self.set_icon(
            wl_pointer,
            serial_id,
            cursor_style_to_icon_names(style),
            scale,
        );
    }

    /// Returns whether the cursor could be drawn.
    fn set_custom(
        &mut self,
        wl_pointer: &WlPointer,
        serial_id: u32,
        cursor: &'static CustomCursor,
        scale: i32,
    ) -> bool {
        let Some(CustomCursorBuffer {
            buffer,
            width,
            height,
        }) = self
            .custom_cursors
            .entry((cursor, scale))
            .or_insert_with(|| {
                rasterize_custom_cursor(cursor, scale as f32)
                    .and_then(|bitmap| create_buffer(&self.shm, &self.qh, &bitmap))
                    .log_err()
            })
        else {
            return false;
        };

        self.surface.set_buffer_scale(scale);
        wl_pointer.set_cursor(
            serial_id,
            Some(&self.surface),
            cursor.hotspot.x.into(),
            cursor.hotspot.y.into(),
        );
        self.surface.attach(Some(buffer), 0, 0);
        self.surface.damage(0, 0, *width, *height);
        self.surface.commit();
        true
    }

    fn set_icon(
        &mut self,
        wl_pointer: &WlPointer,
        serial_id: u32,
        cursor_icon_names: &[&str],
        scale: i32,
    ) {
        self.set_scaled_size(self.size * scale as u32);

        let Some(loaded_theme) = &mut self.loaded_theme else {
            log::warn!("Wayland: Unable to load cursor themes");
            return;
        };
        let theme = &mut loaded_theme.theme;

        let buffer: &CursorImageBuffer;
        'outer: {
            for cursor_icon_name in cursor_icon_names {
                if let Some(cursor) = theme.get_cursor(cursor_icon_name) {
                    buffer = &cursor[0];
                    break 'outer;
                }
            }

            if let Some(cursor) = theme.get_cursor(DEFAULT_CURSOR_ICON_NAME) {
                buffer = &cursor[0];
                log_cursor_icon_warning(anyhow!(
                    "wayland: Unable to get cursor icon {:?}. \
                    Using default cursor icon: '{}'",
                    cursor_icon_names,
                    DEFAULT_CURSOR_ICON_NAME
                ));
            } else {
                log_cursor_icon_warning(anyhow!(
                    "wayland: Unable to fallback on default cursor icon '{}' for theme '{}'",
                    DEFAULT_CURSOR_ICON_NAME,
                    loaded_theme.name.as_deref().unwrap_or("default")
                ));
                return;
            }
        }

        let (width, height) = buffer.dimensions();
        let (hot_x, hot_y) = buffer.hotspot();

        self.surface.set_buffer_scale(scale);

        wl_pointer.set_cursor(
            serial_id,
            Some(&self.surface),
            hot_x as i32 / scale,
            hot_y as i32 / scale,
        );

        self.surface.attach(Some(buffer), 0, 0);
        self.surface.damage(0, 0, width as i32, height as i32);
        self.surface.commit();
    }
}

fn create_buffer(
    shm: &WlShm,
    qh: &QueueHandle<WaylandClientStatePtr>,
    bitmap: &CustomCursorBitmap,
) -> Result<CustomCursorBuffer> {
    let file = shared_memory_file(&bitmap.rgba).context("failed to share a cursor's pixels")?;
    let width = bitmap.size.width.0;
    let height = bitmap.size.height.0;
    let stride = width * 4;
    let pool = shm.create_pool(file.as_fd(), stride * height, qh, ());
    let buffer = pool.create_buffer(0, width, height, stride, wl_shm::Format::Argb8888, qh, ());
    // The buffer keeps the memory of the pool.
    pool.destroy();
    Ok(CustomCursorBuffer {
        buffer,
        width,
        height,
    })
}

/// Writes `contents` to a file in memory, which the compositor can map.
fn shared_memory_file(contents: &[u8]) -> io::Result<File> {
    // SAFETY: The name is a C string, and the call doesn't keep it.
    let fd = unsafe { libc::memfd_create(c"gpui-cursor".as_ptr(), libc::MFD_CLOEXEC) };
    if fd == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: The call above opened `fd`, and nothing else owns it.
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(contents)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};
    use std::os::unix::fs::FileExt as _;

    #[test]
    fn shares_the_pixels_of_a_custom_cursor() {
        static CURSOR: CustomCursor = CustomCursor {
            name: "orange",
            svg: "<svg xmlns='http://www.w3.org/2000/svg' width='3' height='2'>\
                  <path fill='#ff8000' d='M0 0h3v2H0z'/></svg>",
            size: size(3, 2),
            hotspot: point(0, 0),
        };
        let bitmap = rasterize_custom_cursor(&CURSOR, 2.).unwrap();
        let file = shared_memory_file(&bitmap.rgba).unwrap();
        assert_eq!(file.metadata().unwrap().len(), 6 * 4 * 4);
        let mut pixel = [0; 4];
        file.read_exact_at(&mut pixel, 5 * 4).unwrap();
        // The word 0xffff8000 in the little-endian order of `wl_shm::Format::Argb8888`.
        assert_eq!(pixel, [0x00, 0x80, 0xff, 0xff]);
    }
}
