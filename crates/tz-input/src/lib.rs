//! 输入注入与物理/注入事件区分（macOS CGEvent、Windows SendInput、Linux libei/uinput）。
//!
//! 输入事件统一使用 `tz.input.v1.InputEvent`（proto），平台适配层负责把归一化坐标与
//! 104 键物理键位注入本机。

use anyhow::Result;
use tz_types::tz::input::v1::{
    input_event::Kind, InputEvent, KeyCode, KeyEvent, PointerButton, PointerButtonEvent, PointerMove,
    PointerWheel, ReleaseAll, TextInput,
};

pub mod keymap;
pub mod null;

#[cfg(target_os = "macos")]
pub mod inject_macos;
#[cfg(target_os = "windows")]
pub mod inject_windows;

pub trait InputInjector: Send {
    fn inject(&mut self, event: &InputEvent) -> Result<()>;
    fn release_all(&mut self);
}

/// 按平台创建真实输入注入器。
pub fn create_injector() -> Result<Box<dyn InputInjector>> {
    #[cfg(target_os = "macos")]
    {
        Ok(Box::new(inject_macos::MacInjector::new()?))
    }
    #[cfg(target_os = "windows")]
    {
        Ok(Box::new(inject_windows::WindowsInjector::new()))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        anyhow::bail!("当前平台不支持输入注入")
    }
}

/// 向所有键鼠状态发送释放事件，避免断开后按键卡住。
pub fn release_all_safe(injector: &mut dyn InputInjector) {
    injector.release_all();
}

/// 检查辅助功能/输入注入权限（macOS 为辅助功能授权，其他平台恒为 true）。
pub fn input_permission_ok() -> bool {
    #[cfg(target_os = "macos")]
    {
        inject_macos::ensure_accessibility_permission(false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// 构造归一化指针移动事件。
pub fn pointer_move(x: f64, y: f64, display_id: &str) -> InputEvent {
    InputEvent {
        ts_ms: 0,
        display_id: display_id.to_owned(),
        kind: Some(Kind::PointerMove(PointerMove { x, y })),
    }
}

/// 构造鼠标按键事件。
pub fn pointer_button(button: PointerButton, pressed: bool) -> InputEvent {
    InputEvent {
        ts_ms: 0,
        display_id: String::new(),
        kind: Some(Kind::PointerButton(PointerButtonEvent { button: button as i32, pressed })),
    }
}

/// 构造滚轮事件。
pub fn pointer_wheel(dx: f64, dy: f64) -> InputEvent {
    InputEvent {
        ts_ms: 0,
        display_id: String::new(),
        kind: Some(Kind::PointerWheel(PointerWheel { dx, dy })),
    }
}

/// 构造按键事件。
pub fn key_event(code: KeyCode, pressed: bool) -> InputEvent {
    InputEvent {
        ts_ms: 0,
        display_id: String::new(),
        kind: Some(Kind::Key(KeyEvent { code: code as i32, pressed })),
    }
}

/// 构造文本输入事件（含中文输入法提交的文本）。
pub fn text_input(text: &str) -> InputEvent {
    InputEvent {
        ts_ms: 0,
        display_id: String::new(),
        kind: Some(Kind::TextInput(TextInput { text: text.to_owned() })),
    }
}

/// 构造释放全部按键事件。
pub fn release_all_event() -> InputEvent {
    InputEvent { ts_ms: 0, display_id: String::new(), kind: Some(Kind::ReleaseAll(ReleaseAll {})) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::null::{EventLog, NullInjector};
    use prost::Message;

    #[test]
    fn input_event_roundtrips_over_protobuf() {
        let event = pointer_move(0.25, 0.75, "display-1");
        let decoded = InputEvent::decode(event.encode_to_vec().as_slice()).expect("解码失败");
        assert_eq!(event, decoded);
        let text = text_input("你好世界");
        let decoded = InputEvent::decode(text.encode_to_vec().as_slice()).expect("解码失败");
        assert_eq!(text, decoded);
    }

    #[test]
    fn null_injector_logs_events_and_release_all() {
        let log = EventLog::new();
        let mut injector = NullInjector::with_log(log.clone());
        injector.inject(&key_event(KeyCode::A, true)).expect("记录按键失败");
        injector.release_all();
        let events = log.snapshot();
        assert_eq!(events.len(), 2);
        assert!(matches!(events[0].kind, Some(Kind::Key(_))));
        assert!(matches!(events[1].kind, Some(Kind::ReleaseAll(_))));
    }
}
