use alacritty_terminal::term::TermMode;
use gpui::{Keystroke, Modifiers, MouseButton};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Shortcut {
    Copy,
    CopyOrInterrupt,
    Paste,
    SelectAll,
}

pub(super) fn shortcut(key: &Keystroke, mode: TermMode) -> Option<Shortcut> {
    use Shortcut::*;
    let modifiers = key.modifiers;
    if modifiers.alt || modifiers.platform || modifiers.function {
        return None;
    }
    match (modifiers.control, modifiers.shift, key.key.as_str()) {
        (true, false, "c") => Some(CopyOrInterrupt),
        (true, true, "c") | (true, false, "insert") => Some(Copy),
        (true, false, "v") if !mode.contains(TermMode::ALT_SCREEN) => Some(Paste),
        (true, true, "v") | (false, true, "insert") => Some(Paste),
        (true, true, "a") => Some(SelectAll),
        _ => None,
    }
}

// GPUI reports the letter from the active layout, including Cyrillic, for Ctrl shortcuts.
#[cfg(windows)]
pub(super) fn normalize_ctrl(key: &mut Keystroke) {
    if !key.modifiers.control || key.modifiers.alt || key.key.is_ascii() {
        return;
    }
    let mut units = key.key.encode_utf16();
    if let (Some(unit), None) = (units.next(), units.next()) {
        let vk = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::VkKeyScanW(unit) } as u8;
        if vk.is_ascii_uppercase() {
            key.key = char::from(vk.to_ascii_lowercase()).to_string();
            key.key_char = None;
        }
    }
}

pub(super) fn key_bytes(key: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    let modifiers = key.modifiers;
    let modifier = 1
        + u8::from(modifiers.shift)
        + 2 * u8::from(modifiers.alt)
        + 4 * u8::from(modifiers.control);
    let name = key.key.as_str();
    let cursor = match name {
        "up" => Some('A'),
        "down" => Some('B'),
        "right" => Some('C'),
        "left" => Some('D'),
        "home" => Some('H'),
        "end" => Some('F'),
        "f1" => Some('P'),
        "f2" => Some('Q'),
        "f3" => Some('R'),
        "f4" => Some('S'),
        _ => None,
    };
    if let Some(cursor) = cursor {
        let sequence = if modifier > 1 {
            format!("\x1b[1;{modifier}{cursor}")
        } else if mode.contains(TermMode::APP_CURSOR) || name.starts_with('f') {
            format!("\x1bO{cursor}")
        } else {
            format!("\x1b[{cursor}")
        };
        return Some(sequence.into_bytes());
    }

    let function = match name {
        "insert" => Some(2),
        "delete" => Some(3),
        "pageup" => Some(5),
        "pagedown" => Some(6),
        "f5" => Some(15),
        "f6" => Some(17),
        "f7" => Some(18),
        "f8" => Some(19),
        "f9" => Some(20),
        "f10" => Some(21),
        "f11" => Some(23),
        "f12" => Some(24),
        _ => None,
    };
    if let Some(function) = function {
        return Some(
            if modifier > 1 {
                format!("\x1b[{function};{modifier}~")
            } else {
                format!("\x1b[{function}~")
            }
            .into_bytes(),
        );
    }
    if name == "tab" && modifiers.shift {
        return Some(b"\x1b[Z".to_vec());
    }
    let byte = match name {
        "enter" => b'\r',
        "tab" => b'\t',
        "escape" => 0x1b,
        "backspace" if modifiers.control => 8,
        "backspace" => 0x7f,
        "space" if modifiers.control => 0,
        "space" => b' ',
        _ if modifiers.control => match key.key_char.as_deref().unwrap_or(name).as_bytes() {
            [byte @ (b'a'..=b'z' | b'A'..=b'Z' | b'@'..=b'_')] => byte & 0x1f,
            [b'2'] => 0,
            [b'3'] => 0x1b,
            [b'4'] => 0x1c,
            [b'5'] => 0x1d,
            [b'6'] => 0x1e,
            [b'7' | b'/'] => 0x1f,
            [b'8' | b'?'] => 0x7f,
            _ => return None,
        },
        _ if modifiers.alt => {
            let text = key.key_char.as_deref().unwrap_or(name);
            if text.chars().count() != 1 {
                return None;
            }
            return Some(format!("\x1b{text}").into_bytes());
        }
        // The platform input handler receives printable text and IME commits.
        _ => return None,
    };
    Some(if modifiers.alt {
        vec![0x1b, byte]
    } else {
        vec![byte]
    })
}

pub(super) fn button_code(button: MouseButton) -> Option<u8> {
    match button {
        MouseButton::Left => Some(0),
        MouseButton::Middle => Some(1),
        MouseButton::Right => Some(2),
        _ => None,
    }
}

pub(super) fn mouse_bytes(
    mode: TermMode,
    code: u8,
    column: usize,
    row: usize,
    release: bool,
    modifiers: Modifiers,
) -> Option<Vec<u8>> {
    let flags = 4 * u8::from(modifiers.shift)
        + 8 * u8::from(modifiers.alt)
        + 16 * u8::from(modifiers.control);
    let column = column + 1;
    let row = row + 1;
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{};{column};{row}{end}", code + flags).into_bytes());
    }
    let code = if release { 3 } else { code };
    let mut bytes = vec![0x1b, b'[', b'M', code + flags + 32];
    if mode.contains(TermMode::UTF8_MOUSE) {
        for coordinate in [column, row] {
            let character = char::from_u32(u32::try_from(coordinate + 32).ok()?)?;
            bytes.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
        }
    } else {
        bytes.extend([
            u8::try_from(column + 32).ok()?,
            u8::try_from(row + 32).ok()?,
        ]);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_bindings_leave_editor_and_shell_controls_available() {
        use Shortcut::*;
        let key = |value| Keystroke::parse(value).unwrap();
        let plain = TermMode::empty();
        for (binding, action) in [
            ("ctrl-c", CopyOrInterrupt),
            ("ctrl-shift-c", Copy),
            ("ctrl-insert", Copy),
            ("ctrl-v", Paste),
            ("ctrl-shift-v", Paste),
            ("shift-insert", Paste),
            ("ctrl-shift-a", SelectAll),
        ] {
            assert_eq!(shortcut(&key(binding), plain), Some(action));
        }
        assert_eq!(shortcut(&key("ctrl-v"), TermMode::ALT_SCREEN), None);
        assert_eq!(
            shortcut(&key("ctrl-shift-v"), TermMode::ALT_SCREEN),
            Some(Paste)
        );
        for (binding, byte) in [
            ("ctrl-a", 1),
            ("ctrl-r", 18),
            ("ctrl-v", 22),
            ("ctrl-z", 26),
        ] {
            assert_eq!(shortcut(&key(binding), TermMode::ALT_SCREEN), None);
            assert_eq!(
                key_bytes(&key(binding), TermMode::ALT_SCREEN),
                Some(vec![byte])
            );
        }
    }

    #[test]
    fn encodes_terminal_navigation_and_shortcuts() {
        let key = |value| Keystroke::parse(value).unwrap();
        assert_eq!(
            key_bytes(&key("up"), TermMode::APP_CURSOR).unwrap(),
            b"\x1bOA"
        );
        assert_eq!(
            key_bytes(&key("ctrl-left"), TermMode::APP_CURSOR).unwrap(),
            b"\x1b[1;5D"
        );
        assert_eq!(
            key_bytes(&key("ctrl-x"), TermMode::empty()).unwrap(),
            b"\x18"
        );
        assert_eq!(
            key_bytes(&key("shift-tab"), TermMode::empty()).unwrap(),
            b"\x1b[Z"
        );
        assert!(key_bytes(&key("a"), TermMode::empty()).is_none());
    }
}
