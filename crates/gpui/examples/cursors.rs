#![cfg_attr(target_family = "wasm", no_main)]

//! Shows every `CursorStyle` and a custom cursor: point at a tile to see its cursor.

#[path = "example_support/fonts.rs"]
mod example_support;

use gpui::{
    App, Bounds, Context, CursorStyle, CustomCursor, Window, WindowBounds, WindowOptions, div,
    point, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use strum::IntoEnumIterator as _;

/// Black with a white outline, so that it shows on any background.
static PENCIL: CustomCursor = CustomCursor {
    name: "pencil",
    svg: "<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24'>\
          <path stroke='#fff' stroke-width='1.5' stroke-linejoin='round' \
          d='M3 21l1.5-5.5L16 4l4 4L8.5 19.5z'/>\
          <path fill='#fc0' d='M6.5 15.5L16 6l2 2-9.5 9.5z'/></svg>",
    size: size(24, 24),
    hotspot: point(3, 21),
};

struct Cursors;

impl Render for Cursors {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let styles = CursorStyle::iter().chain([CursorStyle::Custom(&PENCIL)]);
        div()
            .size_full()
            .flex()
            .flex_wrap()
            .content_start()
            .bg(rgb(0xffffff))
            .text_color(rgb(0x202020))
            .text_xs()
            .children(styles.enumerate().map(|(index, style)| {
                let name = match style {
                    CursorStyle::Custom(cursor) => format!("Custom: {}", cursor.name),
                    _ => format!("{style:?}"),
                };
                div()
                    .id(index)
                    .w(px(160.))
                    .h(px(60.))
                    .p_2()
                    .border_1()
                    .border_color(rgb(0xd0d0d0))
                    .cursor(style)
                    .child(name)
            }))
    }
}

fn run_example() {
    application().run(|cx: &mut App| {
        if !example_support::load_fonts(cx) {
            return;
        }
        let bounds = Bounds::centered(None, size(px(800.), px(360.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(|_| Cursors),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

#[cfg(not(target_family = "wasm"))]
fn main() {
    run_example();
}

#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    gpui_platform::web_init();
    run_example();
}
