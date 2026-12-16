//! Windows 输入注入：SendInput 扫描码、绝对坐标鼠标、滚轮与释放。

use super::keymap::windows_scan_code;
use super::InputInjector;
use anyhow::{bail, Result};
use std::collections::HashSet;
use tz_types::tz::input::v1::{input_event::Kind, InputEvent, KeyCode, PointerButton};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE,
    MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL,
    MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, MOUSE_EVENT_FLAGS, VIRTUAL_KEY, VK_PAUSE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNORMAL, XBUTTON1, XBUTTON2};

#[derive(Default)]
pub struct WindowsInjector {
    pressed_keys: HashSet<KeyCode>,
    pressed_buttons: HashSet<PointerButton>,
}

impl WindowsInjector {
    pub fn new() -> Self {
        Self::default()
    }

    fn send(inputs: &[INPUT]) -> Result<()> {
        if inputs.is_empty() {
            return Ok(());
        }
        let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
        if sent != inputs.len() as u32 {
            bail!("SendInput 被拒绝（可能没有桌面会话权限）");
        }
        Ok(())
    }

    fn mouse_event(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: u32) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT { dx, dy, mouseData: data, dwFlags: flags, time: 0, dwExtraInfo: 0 },
            },
        }
    }

    fn key_event(scan: u16, vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 },
            },
        }
    }

    fn mouse_move(&self, x: f32, y: f32) -> Result<()> {
        let dx = (x.clamp(0.0, 1.0) * 65535.0).round() as i32;
        let dy = (y.clamp(0.0, 1.0) * 65535.0).round() as i32;
        Self::send(&[Self::mouse_event(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, dx, dy, 0)])
    }

    fn mouse_button(&mut self, button: PointerButton, down: bool) -> Result<()> {
        if down {
            self.pressed_buttons.insert(button);
        } else {
            self.pressed_buttons.remove(&button);
        }
        let (flags, data, is_x) = match (button, down) {
            (PointerButton::Unspecified, _) => return Ok(()),
            (PointerButton::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0, false),
            (PointerButton::Left, false) => (MOUSEEVENTF_LEFTUP, 0, false),
            (PointerButton::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0, false),
            (PointerButton::Right, false) => (MOUSEEVENTF_RIGHTUP, 0, false),
            (PointerButton::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0, false),
            (PointerButton::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0, false),
            (PointerButton::Back, true) => (MOUSEEVENTF_XDOWN, XBUTTON1 as u32, true),
            (PointerButton::Back, false) => (MOUSEEVENTF_XUP, XBUTTON1 as u32, true),
            (PointerButton::Forward, true) => (MOUSEEVENTF_XDOWN, XBUTTON2 as u32, true),
            (PointerButton::Forward, false) => (MOUSEEVENTF_XUP, XBUTTON2 as u32, true),
        };
        let _ = is_x;
        Self::send(&[Self::mouse_event(flags, 0, 0, data)])
    }

    fn wheel(&self, dx: f32, dy: f32) -> Result<()> {
        let mut inputs = Vec::new();
        if dy.abs() >= 0.5 {
            let delta = (dy / 40.0 * 120.0).round() as i32;
            if delta != 0 {
                inputs.push(Self::mouse_event(MOUSEEVENTF_WHEEL, 0, 0, delta as u32));
            }
        }
        if dx.abs() >= 0.5 {
            let delta = (dx / 40.0 * 120.0).round() as i32;
            if delta != 0 {
                inputs.push(Self::mouse_event(MOUSEEVENTF_HWHEEL, 0, 0, delta as u32));
            }
        }
        Self::send(&inputs)
    }

    /// 使用 KEYEVENTF_UNICODE 直接输入 Unicode 文本，支持中文输入法提交的内容。
    fn text(&self, text: &str) -> Result<()> {
        let mut inputs = Vec::new();
        for unit in text.encode_utf16() {
            inputs.push(Self::key_event(unit, VIRTUAL_KEY(0), KEYEVENTF_UNICODE));
            inputs.push(Self::key_event(unit, VIRTUAL_KEY(0), KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        }
        // SendInput 单次调用输入数组不能过大，按 200 个事件分块。
        for chunk in inputs.chunks(200) {
            Self::send(chunk)?;
        }
        Ok(())
    }

    fn key(&mut self, code: KeyCode, down: bool) -> Result<()> {
        if code == KeyCode::Unspecified {
            return Ok(());
        }
        if down {
            self.pressed_keys.insert(code);
        } else {
            self.pressed_keys.remove(&code);
        }
        let scan = windows_scan_code(code);
        if scan.pause {
            let flags = if down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
            Self::send(&[Self::key_event(0, VK_PAUSE, flags)])
        } else {
            let mut flags = KEYEVENTF_SCANCODE;
            if scan.extended {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            if !down {
                flags |= KEYEVENTF_KEYUP;
            }
            Self::send(&[Self::key_event(scan.code, VIRTUAL_KEY(0), flags)])
        }
    }
}

impl InputInjector for WindowsInjector {
    fn inject(&mut self, event: &InputEvent) -> Result<()> {
        let Some(kind) = event.kind.as_ref() else {
            return Ok(());
        };
        match kind {
            Kind::PointerMove(location) => self.mouse_move(location.x as f32, location.y as f32),
            Kind::PointerButton(button_event) => {
                let Some(button) = PointerButton::try_from(button_event.button).ok() else {
                    return Ok(());
                };
                self.mouse_button(button, button_event.pressed)
            }
            Kind::PointerWheel(wheel) => self.wheel(wheel.dx as f32, wheel.dy as f32),
            Kind::Key(key) => {
                let Some(code) = KeyCode::try_from(key.code).ok() else {
                    return Ok(());
                };
                self.key(code, key.pressed)
            }
            Kind::TextInput(text) => self.text(&text.text),
            Kind::ReleaseAll(_) => {
                self.release_all();
                Ok(())
            }
        }
    }

    fn release_all(&mut self) {
        let keys: Vec<KeyCode> = self.pressed_keys.iter().copied().collect();
        let buttons: Vec<PointerButton> = self.pressed_buttons.iter().copied().collect();
        for code in keys {
            let _ = self.key(code, false);
        }
        for button in buttons {
            let _ = self.mouse_button(button, false);
        }
        self.pressed_keys.clear();
        self.pressed_buttons.clear();
    }
}

/// 通过 UAC 提示以管理员身份重启当前程序。
pub fn restart_as_admin() -> Result<()> {
    let exe = std::env::current_exe()?;
    let exe_wide: Vec<u16> = exe.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    let verb_wide: Vec<u16> = "runas".encode_utf16().chain(std::iter::once(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            HWND::default(),
            PCWSTR(verb_wide.as_ptr()),
            PCWSTR(exe_wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        bail!("无法启动提权进程");
    }
    Ok(())
}
