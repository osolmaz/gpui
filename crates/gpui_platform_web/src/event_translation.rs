use gpui::{Modifiers, ScrollDelta, TouchId, point, px};
use gpui_util::collections::FxHashMap;

#[derive(Default)]
pub(crate) struct TouchIds {
    next: u64,
    active: FxHashMap<i32, TouchId>,
}

impl TouchIds {
    pub(crate) fn start(&mut self, pointer_id: i32) -> Option<TouchId> {
        let next = self.next.checked_add(1)?;
        let touch_id = TouchId(self.next);
        self.next = next;
        self.active.insert(pointer_id, touch_id);
        Some(touch_id)
    }

    pub(crate) fn active(&self, pointer_id: i32) -> Option<TouchId> {
        self.active.get(&pointer_id).copied()
    }

    pub(crate) fn end(&mut self, pointer_id: i32) -> Option<TouchId> {
        self.active.remove(&pointer_id)
    }
}

/// Drops Shift from symbol keystrokes, as GPUI's Linux platform does.
pub(crate) fn keystroke_modifiers(key: &str, mut modifiers: Modifiers) -> Modifiers {
    // Browsers report the shifted character as the key (Shift+1 arrives as `!`),
    // so keeping Shift would produce `shift-!`, which never matches a `!`
    // binding. Shift stays on letters, where it distinguishes case, and on named
    // keys such as `tab` and `enter`.
    if modifiers.shift && key.chars().count() == 1 && key.to_lowercase() == key.to_uppercase() {
        modifiers.shift = false;
    }
    modifiers
}

/// Maps a DOM `KeyboardEvent`'s `key`, `code`, and raw `modifiers` to GPUI's
/// key name and effective modifiers.
///
/// On macOS, holding Option (`alt`) rewrites `event.key()` to composed symbols
/// or `"Dead"` (for example, `Cmd+Option+Shift+X` reports `"˛"` and
/// `Cmd+Option+M` reports `"µ"`), so `alt` bindings never match `event.key()`.
/// When `alt` is held on macOS, or when `alt` produces `"Dead"` or a non-ASCII
/// composed key on other platforms, recover the base key from `event.code()`
/// and keep `modifiers.shift` because the physical key has not absorbed Shift.
pub(crate) fn dom_key_and_modifiers(
    raw_key: &str,
    code: &str,
    modifiers: Modifiers,
    is_mac: bool,
) -> (String, Modifiers) {
    if let Some(named) = named_dom_key(raw_key) {
        return (named, modifiers);
    }

    if modifiers.alt
        && (is_mac || raw_key == "Dead" || !raw_key.is_ascii())
        && let Some(physical) = key_from_code(code)
    {
        return (physical, modifiers);
    }

    let key = raw_key.to_lowercase();
    let modifiers = keystroke_modifiers(&key, modifiers);
    (key, modifiers)
}

fn named_dom_key(raw_key: &str) -> Option<String> {
    let named = match raw_key {
        "Enter" => "enter",
        "Backspace" => "backspace",
        "Tab" => "tab",
        "Escape" => "escape",
        "Delete" => "delete",
        " " => "space",
        "ArrowLeft" => "left",
        "ArrowRight" => "right",
        "ArrowUp" => "up",
        "ArrowDown" => "down",
        "Home" => "home",
        "End" => "end",
        "PageUp" => "pageup",
        "PageDown" => "pagedown",
        "Insert" => "insert",
        "Control" => "control",
        "Alt" => "alt",
        "Shift" => "shift",
        "Meta" => "platform",
        "CapsLock" => "capslock",
        other => {
            if let Some(rest) = other.strip_prefix('F')
                && let Ok(number) = rest.parse::<u8>()
                && (1..=35).contains(&number)
            {
                return Some(format!("f{number}"));
            }
            return None;
        }
    };
    Some(named.to_string())
}

fn key_from_code(code: &str) -> Option<String> {
    if let Some(letter) = code.strip_prefix("Key")
        && letter.len() == 1
        && letter.as_bytes()[0].is_ascii_uppercase()
    {
        return Some(letter.to_ascii_lowercase());
    }
    if let Some(digit) = code.strip_prefix("Digit")
        && digit.len() == 1
        && digit.as_bytes()[0].is_ascii_digit()
    {
        return Some(digit.to_string());
    }
    let symbol = match code {
        "Slash" => "/",
        "Minus" => "-",
        "Equal" => "=",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Backslash" => "\\",
        "Semicolon" => ";",
        "Quote" => "'",
        "Comma" => ",",
        "Period" => ".",
        "Backquote" => "`",
        _ => return None,
    };
    Some(symbol.to_string())
}

/// Converts a DOM `WheelEvent`'s deltas, which are positive when scrolling down
/// or right, using its `deltaMode` as the unit.
pub(crate) fn wheel_scroll_delta(delta_mode: u32, delta_x: f32, delta_y: f32) -> ScrollDelta {
    const DOM_DELTA_LINE: u32 = 1;
    const DOM_DELTA_PAGE: u32 = 2;

    match delta_mode {
        DOM_DELTA_LINE => ScrollDelta::Lines(point(-delta_x, -delta_y)),
        DOM_DELTA_PAGE => ScrollDelta::Pages(point(-delta_x, -delta_y)),
        _ => ScrollDelta::Pixels(point(px(-delta_x), px(-delta_y))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_pointer_id_reuse_gets_a_new_touch_id() {
        let mut touch_ids = TouchIds::default();
        let first = touch_ids.start(7).expect("first touch id");
        let concurrent = touch_ids.start(8).expect("concurrent touch id");

        assert_ne!(first, concurrent);
        assert_eq!(touch_ids.active(7), Some(first));
        assert_eq!(touch_ids.end(7), Some(first));
        assert_eq!(touch_ids.active(7), None);

        let reused = touch_ids.start(7).expect("reused pointer touch id");
        assert_ne!(reused, first);
        assert_ne!(reused, concurrent);
    }

    #[test]
    fn wheel_delta_mode_selects_the_scroll_unit() {
        assert!(matches!(
            wheel_scroll_delta(0, 3., -4.),
            ScrollDelta::Pixels(delta) if delta == point(px(-3.), px(4.))
        ));
        assert!(matches!(
            wheel_scroll_delta(1, 3., -4.),
            ScrollDelta::Lines(delta) if delta == point(-3., 4.)
        ));
        assert!(matches!(
            wheel_scroll_delta(2, 0.5, -1.),
            ScrollDelta::Pages(delta) if delta == point(-0.5, 1.)
        ));
    }

    #[test]
    fn shift_is_dropped_only_from_symbol_keys() {
        let shift = Modifiers::shift();
        assert_eq!(keystroke_modifiers("!", shift), Modifiers::none());
        assert_eq!(keystroke_modifiers("?", shift), Modifiers::none());
        assert_eq!(keystroke_modifiers("a", shift), shift);
        assert_eq!(keystroke_modifiers("tab", shift), shift);
        let control_shift = Modifiers::control_shift();
        assert_eq!(
            keystroke_modifiers("!", control_shift),
            Modifiers::control()
        );
    }

    #[test]
    fn mac_option_shortcuts_resolve_from_physical_code() {
        let cmd_alt_shift = Modifiers {
            platform: true,
            alt: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            dom_key_and_modifiers("˛", "KeyX", cmd_alt_shift, true),
            ("x".to_string(), cmd_alt_shift)
        );
        assert_eq!(
            dom_key_and_modifiers("Ç", "KeyC", cmd_alt_shift, true),
            ("c".to_string(), cmd_alt_shift)
        );
        assert_eq!(
            dom_key_and_modifiers("¸", "KeyZ", cmd_alt_shift, true),
            ("z".to_string(), cmd_alt_shift)
        );
        assert_eq!(
            dom_key_and_modifiers("Å", "KeyA", cmd_alt_shift, true),
            ("a".to_string(), cmd_alt_shift)
        );

        let cmd_alt = Modifiers {
            platform: true,
            alt: true,
            ..Default::default()
        };
        assert_eq!(
            dom_key_and_modifiers("µ", "KeyM", cmd_alt, true),
            ("m".to_string(), cmd_alt)
        );
        assert_eq!(
            dom_key_and_modifiers("¡", "Digit1", cmd_alt, true),
            ("1".to_string(), cmd_alt)
        );
        // German macOS maps Option+5 to ASCII `[`, so physical code still recovers `5`.
        assert_eq!(
            dom_key_and_modifiers("[", "Digit5", cmd_alt, true),
            ("5".to_string(), cmd_alt)
        );

        let alt_shift = Modifiers {
            alt: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            dom_key_and_modifiers("ﬁ", "Digit5", alt_shift, true),
            ("5".to_string(), alt_shift)
        );

        let alt = Modifiers::alt();
        assert_eq!(
            dom_key_and_modifiers("÷", "Slash", alt, true),
            ("/".to_string(), alt)
        );
        assert_eq!(
            dom_key_and_modifiers("Dead", "KeyE", alt, true),
            ("e".to_string(), alt)
        );
        assert_eq!(
            dom_key_and_modifiers("ArrowLeft", "ArrowLeft", alt_shift, true),
            ("left".to_string(), alt_shift)
        );
        assert_eq!(
            dom_key_and_modifiers("Alt", "AltLeft", alt, true),
            ("alt".to_string(), alt)
        );
    }

    #[test]
    fn non_alt_and_non_mac_ascii_shortcuts_preserve_layout_key() {
        let cmd = Modifiers::command();
        // German QWERTZ presses Z at physical KeyY; without Option, keep layout key `z`.
        assert_eq!(
            dom_key_and_modifiers("z", "KeyY", cmd, true),
            ("z".to_string(), cmd)
        );

        let ctrl_alt_shift = Modifiers {
            control: true,
            alt: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            dom_key_and_modifiers("Z", "KeyY", ctrl_alt_shift, false),
            ("z".to_string(), ctrl_alt_shift)
        );

        let ctrl_alt = Modifiers {
            control: true,
            alt: true,
            ..Default::default()
        };
        // Non-ASCII AltGr output falls back to the physical code.
        assert_eq!(
            dom_key_and_modifiers("µ", "KeyM", ctrl_alt, false),
            ("m".to_string(), ctrl_alt)
        );

        assert_eq!(
            dom_key_and_modifiers("!", "Digit1", Modifiers::shift(), false),
            ("!".to_string(), Modifiers::none())
        );
    }
}
