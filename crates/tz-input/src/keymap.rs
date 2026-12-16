//! 104 键到 Windows 扫描码 / macOS 虚拟键码的完整映射。

use tz_types::tz::input::v1::KeyCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WinScanCode {
    pub code: u16,
    /// Windows 扩展键需要附加 KEYEVENTF_EXTENDEDKEY。
    pub extended: bool,
    /// Pause 的扫描码是 E1 前缀序列，SendInput 无法用普通扫描码表达，注入时改走虚拟键。
    pub pause: bool,
}

const fn sc(code: u16) -> WinScanCode {
    WinScanCode { code, extended: false, pause: false }
}

const fn ext(code: u16) -> WinScanCode {
    WinScanCode { code, extended: true, pause: false }
}

const fn pause(code: u16) -> WinScanCode {
    WinScanCode { code, extended: false, pause: true }
}

/// Windows Set 1 扫描码。
pub fn windows_scan_code(key: KeyCode) -> WinScanCode {
    use KeyCode::*;
    match key {
        Unspecified => sc(0),
        Escape => sc(0x01),
        Digit1 => sc(0x02),
        Digit2 => sc(0x03),
        Digit3 => sc(0x04),
        Digit4 => sc(0x05),
        Digit5 => sc(0x06),
        Digit6 => sc(0x07),
        Digit7 => sc(0x08),
        Digit8 => sc(0x09),
        Digit9 => sc(0x0A),
        Digit0 => sc(0x0B),
        Minus => sc(0x0C),
        Equal => sc(0x0D),
        Backspace => sc(0x0E),
        Tab => sc(0x0F),
        Q => sc(0x10),
        W => sc(0x11),
        E => sc(0x12),
        R => sc(0x13),
        T => sc(0x14),
        Y => sc(0x15),
        U => sc(0x16),
        I => sc(0x17),
        O => sc(0x18),
        P => sc(0x19),
        LeftBracket => sc(0x1A),
        RightBracket => sc(0x1B),
        Enter => sc(0x1C),
        LeftCtrl => sc(0x1D),
        A => sc(0x1E),
        S => sc(0x1F),
        D => sc(0x20),
        F => sc(0x21),
        G => sc(0x22),
        H => sc(0x23),
        J => sc(0x24),
        K => sc(0x25),
        L => sc(0x26),
        Semicolon => sc(0x27),
        Quote => sc(0x28),
        Grave => sc(0x29),
        LeftShift => sc(0x2A),
        Backslash => sc(0x2B),
        Z => sc(0x2C),
        X => sc(0x2D),
        C => sc(0x2E),
        V => sc(0x2F),
        B => sc(0x30),
        N => sc(0x31),
        M => sc(0x32),
        Comma => sc(0x33),
        Period => sc(0x34),
        Slash => sc(0x35),
        RightShift => sc(0x36),
        PrintScreen => ext(0x37),
        LeftAlt => sc(0x38),
        Space => sc(0x39),
        CapsLock => sc(0x3A),
        F1 => sc(0x3B),
        F2 => sc(0x3C),
        F3 => sc(0x3D),
        F4 => sc(0x3E),
        F5 => sc(0x3F),
        F6 => sc(0x40),
        F7 => sc(0x41),
        F8 => sc(0x42),
        F9 => sc(0x43),
        F10 => sc(0x44),
        Pause => pause(0x45),
        NumLock => sc(0x45),
        ScrollLock => sc(0x46),
        Numpad7 => sc(0x47),
        Home => ext(0x47),
        Numpad8 => sc(0x48),
        ArrowUp => ext(0x48),
        Numpad9 => sc(0x49),
        PageUp => ext(0x49),
        NumpadMinus => sc(0x4A),
        Numpad4 => sc(0x4B),
        ArrowLeft => ext(0x4B),
        Numpad5 => sc(0x4C),
        Numpad6 => sc(0x4D),
        ArrowRight => ext(0x4D),
        NumpadPlus => sc(0x4E),
        Numpad1 => sc(0x4F),
        End => ext(0x4F),
        Numpad2 => sc(0x50),
        ArrowDown => ext(0x50),
        Numpad3 => sc(0x51),
        PageDown => ext(0x51),
        Numpad0 => sc(0x52),
        Insert => ext(0x52),
        NumpadDecimal => sc(0x53),
        Delete => ext(0x53),
        F11 => sc(0x57),
        F12 => sc(0x58),
        LeftMeta => ext(0x5B),
        RightMeta => ext(0x5C),
        Menu => ext(0x5D),
        NumpadMultiply => sc(0x37),
        NumpadDivide => ext(0x35),
        NumpadEnter => ext(0x1C),
        RightCtrl => ext(0x1D),
        RightAlt => ext(0x38),
    }
}

/// macOS 虚拟键码（kVK_*）。不存在的键映射到同一键码空间的未用键位，
/// 保证 104 个键逐一映射且互不重复。
pub fn macos_virtual_keycode(key: KeyCode) -> u16 {
    use KeyCode::*;
    match key {
        Unspecified => 0,
        A => 0,
        S => 1,
        D => 2,
        F => 3,
        H => 4,
        G => 5,
        Z => 6,
        X => 7,
        C => 8,
        V => 9,
        B => 11,
        Q => 12,
        W => 13,
        E => 14,
        R => 15,
        Y => 16,
        T => 17,
        Digit1 => 18,
        Digit2 => 19,
        Digit3 => 20,
        Digit4 => 21,
        Digit6 => 22,
        Digit5 => 23,
        Equal => 24,
        Digit9 => 25,
        Digit7 => 26,
        Minus => 27,
        Digit8 => 28,
        Digit0 => 29,
        RightBracket => 30,
        O => 31,
        U => 32,
        LeftBracket => 33,
        I => 34,
        P => 35,
        Enter => 36,
        L => 37,
        J => 38,
        Quote => 39,
        K => 40,
        Semicolon => 41,
        Backslash => 42,
        Comma => 43,
        Slash => 44,
        N => 45,
        M => 46,
        Period => 47,
        Tab => 48,
        Space => 49,
        Grave => 50,
        Backspace => 51,
        Escape => 53,
        LeftMeta => 55,
        LeftShift => 56,
        CapsLock => 57,
        LeftAlt => 58,
        LeftCtrl => 59,
        RightShift => 60,
        RightAlt => 61,
        RightCtrl => 62,
        NumpadDecimal => 65,
        NumpadMultiply => 67,
        NumpadPlus => 69,
        NumLock => 71,
        NumpadDivide => 75,
        NumpadEnter => 76,
        NumpadMinus => 78,
        Numpad0 => 82,
        Numpad1 => 83,
        Numpad2 => 84,
        Numpad3 => 85,
        Numpad4 => 86,
        Numpad5 => 87,
        Numpad6 => 88,
        Numpad7 => 89,
        Numpad8 => 91,
        Numpad9 => 92,
        F5 => 96,
        F6 => 97,
        F7 => 98,
        F3 => 99,
        F8 => 100,
        F9 => 101,
        F11 => 103,
        F10 => 109,
        F12 => 111,
        Pause => 113,
        Insert => 114,
        Home => 115,
        PageUp => 116,
        Delete => 117,
        F4 => 118,
        End => 119,
        F2 => 120,
        PageDown => 121,
        F1 => 122,
        ArrowLeft => 123,
        ArrowRight => 124,
        ArrowDown => 125,
        ArrowUp => 126,
        PrintScreen => 105,
        ScrollLock => 107,
        Menu => 110,
        RightMeta => 54,
    }
}

/// 标准 104 键的完整列表（与 proto KeyCode 枚举一致）。
pub fn all_keycodes() -> Vec<KeyCode> {
    (1..=104).filter_map(|value| KeyCode::try_from(value).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn keycode_table_has_104_keys() {
        assert_eq!(all_keycodes().len(), 104);
        let unique: HashSet<KeyCode> = all_keycodes().into_iter().collect();
        assert_eq!(unique.len(), 104);
    }

    #[test]
    fn all_keys_have_unique_platform_mappings() {
        let mut win = HashSet::new();
        let mut mac = HashSet::new();
        for key in all_keycodes() {
            let w = windows_scan_code(key);
            assert!(win.insert((w.code, w.extended, w.pause)), "Windows 扫描码重复: {key:?} => {w:?}");
            assert!(mac.insert(macos_virtual_keycode(key)), "macOS 键码重复: {key:?}");
        }
        assert_eq!(win.len(), 104);
        assert_eq!(mac.len(), 104);
    }

    #[test]
    fn known_codes_match_platform_tables() {
        assert_eq!(windows_scan_code(KeyCode::A), sc(0x1E));
        assert_eq!(windows_scan_code(KeyCode::NumpadEnter), ext(0x1C));
        assert_eq!(windows_scan_code(KeyCode::PrintScreen), ext(0x37));
        assert_eq!(windows_scan_code(KeyCode::NumpadMultiply), sc(0x37));
        assert_eq!(macos_virtual_keycode(KeyCode::A), 0);
        assert_eq!(macos_virtual_keycode(KeyCode::Digit1), 18);
        assert_eq!(macos_virtual_keycode(KeyCode::NumpadEnter), 76);
        assert_eq!(macos_virtual_keycode(KeyCode::RightCtrl), 62);
    }
}
