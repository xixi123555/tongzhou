//! macOS 输入注入：CGEvent、逻辑坐标、拖拽/双击/修饰键状态。

use super::keymap::macos_virtual_keycode;
use super::InputInjector;
use anyhow::{anyhow, Result};
use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::display::CGDisplay;
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, EventField, ScrollEventUnit,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use std::collections::HashSet;
use std::time::{Duration, Instant};
use tz_types::tz::input::v1::{input_event::Kind, InputEvent, KeyCode, PointerButton};

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    static kAXTrustedCheckOptionPrompt: CFStringRef;
}

/// 检查辅助功能权限；prompt=true 时系统会弹出授权引导。
pub fn ensure_accessibility_permission(prompt: bool) -> bool {
    if !prompt {
        return unsafe { AXIsProcessTrusted() };
    }
    let key = unsafe { CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt) };
    let value = CFBoolean::true_value();
    let pairs = [(key.as_CFType(), value.as_CFType())];
    let dict = CFDictionary::from_CFType_pairs(&pairs);
    unsafe { AXIsProcessTrustedWithOptions(dict.as_concrete_TypeRef()) }
}

pub struct MacInjector {
    source: CGEventSource,
    flags: CGEventFlags,
    pressed_keys: HashSet<KeyCode>,
    pressed_buttons: HashSet<PointerButton>,
    cursor: CGPoint,
    last_click_time: Option<Instant>,
    last_click_pos: CGPoint,
    click_state: i64,
}

// CGEventSource 是 CoreGraphics 内部线程安全的对象，但 core-graphics 绑定没有实现 Send。
// 注入器在会话任务里串行使用，跨线程移动不会并发访问同一个实例。
unsafe impl Send for MacInjector {}

impl MacInjector {
    pub fn new() -> Result<Self> {
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
            .map_err(|_| anyhow!("创建 CGEventSource 失败"))?;
        let bounds = main_display_size();
        Ok(Self {
            source,
            flags: CGEventFlags::CGEventFlagNull,
            pressed_keys: HashSet::new(),
            pressed_buttons: HashSet::new(),
            cursor: CGPoint::new(bounds.width / 2.0, bounds.height / 2.0),
            last_click_time: None,
            last_click_pos: CGPoint::new(0.0, 0.0),
            click_state: 0,
        })
    }

    fn post_mouse(&self, event_type: CGEventType, button: CGMouseButton, button_number: i64) {
        if let Ok(event) = CGEvent::new_mouse_event(self.source.clone(), event_type, self.cursor, button) {
            event.set_flags(self.flags);
            event.set_integer_value_field(EventField::MOUSE_EVENT_BUTTON_NUMBER, button_number);
            event.post(CGEventTapLocation::HID);
        }
    }

    fn mouse_move(&self) {
        let event_type = if self.pressed_buttons.contains(&PointerButton::Left) {
            CGEventType::LeftMouseDragged
        } else if self.pressed_buttons.contains(&PointerButton::Right) {
            CGEventType::RightMouseDragged
        } else if !self.pressed_buttons.is_empty() {
            CGEventType::OtherMouseDragged
        } else {
            CGEventType::MouseMoved
        };
        let button = if self.pressed_buttons.contains(&PointerButton::Left) {
            (CGMouseButton::Left, 0)
        } else if self.pressed_buttons.contains(&PointerButton::Right) {
            (CGMouseButton::Right, 1)
        } else {
            (CGMouseButton::Center, 2)
        };
        self.post_mouse(event_type, button.0, button.1);
    }

    fn update_click_state(&mut self) {
        let now = Instant::now();
        let near = (self.cursor.x - self.last_click_pos.x).abs() <= 4.0
            && (self.cursor.y - self.last_click_pos.y).abs() <= 4.0;
        let recent =
            self.last_click_time.is_some_and(|t| now.duration_since(t) <= Duration::from_millis(500));
        if near && recent {
            self.click_state = self.click_state.saturating_add(1);
        } else {
            self.click_state = 1;
        }
        self.last_click_time = Some(now);
        self.last_click_pos = self.cursor;
    }

    fn mouse_button(&mut self, button: PointerButton, down: bool) {
        if down {
            self.pressed_buttons.insert(button);
            self.update_click_state();
        } else {
            self.pressed_buttons.remove(&button);
        }
        let (event_type, cg_button, number) = match (button, down) {
            (PointerButton::Unspecified, _) => return,
            (PointerButton::Left, true) => (CGEventType::LeftMouseDown, CGMouseButton::Left, 0),
            (PointerButton::Left, false) => (CGEventType::LeftMouseUp, CGMouseButton::Left, 0),
            (PointerButton::Right, true) => (CGEventType::RightMouseDown, CGMouseButton::Right, 1),
            (PointerButton::Right, false) => (CGEventType::RightMouseUp, CGMouseButton::Right, 1),
            (PointerButton::Middle, true) => (CGEventType::OtherMouseDown, CGMouseButton::Center, 2),
            (PointerButton::Middle, false) => (CGEventType::OtherMouseUp, CGMouseButton::Center, 2),
            (PointerButton::Back, true) => (CGEventType::OtherMouseDown, CGMouseButton::Center, 3),
            (PointerButton::Back, false) => (CGEventType::OtherMouseUp, CGMouseButton::Center, 3),
            (PointerButton::Forward, true) => (CGEventType::OtherMouseDown, CGMouseButton::Center, 4),
            (PointerButton::Forward, false) => (CGEventType::OtherMouseUp, CGMouseButton::Center, 4),
        };
        if let Ok(event) = CGEvent::new_mouse_event(self.source.clone(), event_type, self.cursor, cg_button) {
            event.set_flags(self.flags);
            event.set_integer_value_field(EventField::MOUSE_EVENT_BUTTON_NUMBER, number);
            event.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, self.click_state.max(1));
            event.post(CGEventTapLocation::HID);
        }
    }

    fn wheel(&self, dx: f32, dy: f32) {
        if let Ok(event) = CGEvent::new_scroll_event(
            self.source.clone(),
            ScrollEventUnit::PIXEL,
            2,
            dy.round() as i32,
            dx.round() as i32,
            0,
        ) {
            event.set_flags(self.flags);
            event.post(CGEventTapLocation::HID);
        }
    }

    /// 通过 CGEvent 的 Unicode 字符串字段直接输入文本（含中文输入法提交的结果）。
    /// 单个事件最多携带 20 个 UTF-16 码元，这里按字符安全拆分后逐段发送。
    fn type_text(&self, text: &str) {
        let mut chunk = String::new();
        let mut units = 0usize;
        let flush = |chunk: &mut String| {
            if chunk.is_empty() {
                return;
            }
            if let Ok(down) = CGEvent::new_keyboard_event(self.source.clone(), 0, true) {
                down.set_string(chunk);
                down.set_flags(self.flags);
                down.post(CGEventTapLocation::HID);
            }
            if let Ok(up) = CGEvent::new_keyboard_event(self.source.clone(), 0, false) {
                up.set_flags(self.flags);
                up.post(CGEventTapLocation::HID);
            }
            chunk.clear();
        };
        for ch in text.chars() {
            let len = ch.len_utf16();
            if units + len > 20 {
                flush(&mut chunk);
                units = 0;
            }
            chunk.push(ch);
            units += len;
        }
        flush(&mut chunk);
    }

    fn key(&mut self, code: KeyCode, down: bool) {
        if down {
            self.pressed_keys.insert(code);
        } else {
            self.pressed_keys.remove(&code);
        }
        let flag = modifier_flag(code);
        if flag.is_some() {
            // 左右修饰键会映射到同一个 CGEventFlag；按当前按下的键集合重算，
            // 避免同按 LeftShift+RightShift 后松开其一就把 Shift 整体清掉。
            self.flags = self
                .pressed_keys
                .iter()
                .filter_map(|pressed| modifier_flag(*pressed))
                .fold(CGEventFlags::CGEventFlagNull, |acc, flag| acc | flag);
        }
        if let Ok(event) = CGEvent::new_keyboard_event(self.source.clone(), macos_virtual_keycode(code), down)
        {
            event.set_flags(self.flags);
            event.post(CGEventTapLocation::HID);
        }
    }
}

fn main_display_size() -> core_graphics::geometry::CGSize {
    CGDisplay::main().bounds().size
}

fn modifier_flag(code: KeyCode) -> Option<CGEventFlags> {
    match code {
        KeyCode::LeftShift | KeyCode::RightShift => Some(CGEventFlags::CGEventFlagShift),
        KeyCode::LeftCtrl | KeyCode::RightCtrl => Some(CGEventFlags::CGEventFlagControl),
        KeyCode::LeftAlt | KeyCode::RightAlt => Some(CGEventFlags::CGEventFlagAlternate),
        KeyCode::LeftMeta | KeyCode::RightMeta => Some(CGEventFlags::CGEventFlagCommand),
        _ => None,
    }
}

impl InputInjector for MacInjector {
    fn inject(&mut self, event: &InputEvent) -> Result<()> {
        let Some(kind) = event.kind.as_ref() else {
            return Ok(());
        };
        match kind {
            Kind::PointerMove(location) => {
                let size = main_display_size();
                self.cursor = CGPoint::new(
                    location.x.clamp(0.0, 1.0) * size.width,
                    location.y.clamp(0.0, 1.0) * size.height,
                );
                self.mouse_move();
            }
            Kind::PointerButton(button_event) => {
                let Some(button) = PointerButton::try_from(button_event.button).ok() else {
                    return Ok(());
                };
                self.mouse_button(button, button_event.pressed);
            }
            Kind::PointerWheel(wheel) => self.wheel(wheel.dx as f32, wheel.dy as f32),
            Kind::Key(key) => {
                let Some(code) = KeyCode::try_from(key.code).ok() else {
                    return Ok(());
                };
                self.key(code, key.pressed);
            }
            Kind::TextInput(text) => self.type_text(&text.text),
            Kind::ReleaseAll(_) => self.release_all(),
        }
        Ok(())
    }

    fn release_all(&mut self) {
        let keys: Vec<KeyCode> = self.pressed_keys.iter().copied().collect();
        for key in keys {
            self.key(key, false);
        }
        let buttons: Vec<PointerButton> = self.pressed_buttons.iter().copied().collect();
        for button in buttons {
            self.mouse_button(button, false);
        }
        self.flags = CGEventFlags::CGEventFlagNull;
    }
}

#[allow(dead_code)]
fn _assert_send() {
    fn is_send<T: Send>() {}
    is_send::<MacInjector>();
}
