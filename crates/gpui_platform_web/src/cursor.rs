use gpui::{CursorStyle, CustomCursor};
use std::borrow::Cow;
use std::fmt::Write as _;

/// A cursor style with the CSS `cursor` value that shows it.
///
/// The browser draws a [`CustomCursor`] itself, at the scale factor of the display.
pub(crate) struct CssCursor {
    style: CursorStyle,
    value: Cow<'static, str>,
}

impl CssCursor {
    pub(crate) fn new(style: CursorStyle) -> Self {
        Self {
            style,
            value: css_cursor(style),
        }
    }

    /// Changes to `style`. Keeps the value when it has not changed, so that moving the mouse
    /// doesn't encode a [`CustomCursor`] again.
    pub(crate) fn set(&mut self, style: CursorStyle) {
        if self.style != style {
            *self = Self::new(style);
        }
    }

    pub(crate) fn value(&self) -> &str {
        &self.value
    }
}

fn css_cursor(style: CursorStyle) -> Cow<'static, str> {
    Cow::Borrowed(match style {
        CursorStyle::Arrow => "default",
        CursorStyle::IBeam => "text",
        CursorStyle::Crosshair => "crosshair",
        CursorStyle::ClosedHand => "grabbing",
        CursorStyle::OpenHand => "grab",
        CursorStyle::PointingHand => "pointer",
        CursorStyle::ResizeLeft | CursorStyle::ResizeRight | CursorStyle::ResizeLeftRight => {
            "ew-resize"
        }
        CursorStyle::ResizeUp | CursorStyle::ResizeDown | CursorStyle::ResizeUpDown => "ns-resize",
        CursorStyle::ResizeUpLeftDownRight => "nwse-resize",
        CursorStyle::ResizeUpRightDownLeft => "nesw-resize",
        CursorStyle::ResizeColumn => "col-resize",
        CursorStyle::ResizeRow => "row-resize",
        CursorStyle::IBeamCursorForVerticalLayout => "vertical-text",
        CursorStyle::OperationNotAllowed => "not-allowed",
        CursorStyle::DragLink => "alias",
        CursorStyle::DragCopy => "copy",
        CursorStyle::ContextualMenu => "context-menu",
        CursorStyle::Move => "move",
        CursorStyle::Custom(cursor) => return Cow::Owned(css_custom_cursor(cursor)),
    })
}

/// The CSS `cursor` value of `cursor`, with the default cursor for when the browser refuses it.
fn css_custom_cursor(cursor: &CustomCursor) -> String {
    let mut value = String::from("url(\"data:image/svg+xml,");
    for byte in cursor.svg.bytes() {
        // These can't end the CSS string or the URL, and they make up most of an SVG.
        if byte.is_ascii_alphanumeric() || b"-_.,:;=/'()".contains(&byte) {
            value.push(char::from(byte));
        } else {
            write!(value, "%{byte:02X}").expect("writing to a string can't fail");
        }
    }
    let hotspot = cursor.hotspot;
    write!(value, "\") {} {}, default", hotspot.x, hotspot.y)
        .expect("writing to a string can't fail");
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn custom_cursors_are_data_urls_with_a_fallback() {
        static CURSOR: CustomCursor = CustomCursor {
            name: "test",
            svg: "<svg fill=\"#00f\"><!-- 50% \\ é\n--></svg>",
            size: size(16, 24),
            hotspot: point(3, 21),
        };
        let mut cursor = CssCursor::new(CursorStyle::Arrow);
        cursor.set(CursorStyle::Custom(&CURSOR));
        assert_eq!(
            cursor.value(),
            "url(\"data:image/svg+xml,%3Csvg%20fill=%22%2300f%22%3E%3C%21--%2050%25%20%5C%20\
             %C3%A9%0A--%3E%3C/svg%3E\") 3 21, default"
        );
        cursor.set(CursorStyle::IBeam);
        assert_eq!(cursor.value(), "text");
    }

    #[test]
    fn diagonal_resize_cursors_follow_the_named_corners() {
        // CSS names the corners by compass point: nw is up-left and se is down-right.
        assert_eq!(
            css_cursor(CursorStyle::ResizeUpLeftDownRight),
            "nwse-resize"
        );
        assert_eq!(
            css_cursor(CursorStyle::ResizeUpRightDownLeft),
            "nesw-resize"
        );
    }
}
