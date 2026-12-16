//! 日志隐私约束（方案 6.x / D8）：输入日志只记录事件类型，不记录键入文本、剪贴板内容、
//! 屏幕内容或密码。控制端输入统一经 [`handle_input_event`] 注入并记录脱敏日志。

use tz_input::InputInjector;
use tz_types::tz::input::v1::input_event::Kind as InputKind;
use tz_types::tz::input::v1::InputEvent;

/// 返回输入事件类型的静态标签；绝不包含事件负载。
pub fn input_kind_label(event: &InputEvent) -> &'static str {
    match event.kind.as_ref() {
        Some(InputKind::PointerMove(_)) => "pointer_move",
        Some(InputKind::PointerButton(_)) => "pointer_button",
        Some(InputKind::PointerWheel(_)) => "pointer_wheel",
        Some(InputKind::Key(_)) => "key",
        Some(InputKind::TextInput(_)) => "text_input",
        Some(InputKind::ReleaseAll(_)) => "release_all",
        None => "unknown",
    }
}

/// 记录脱敏日志并注入控制端输入。
pub fn handle_input_event(event: &InputEvent, injector: &mut Box<dyn InputInjector>) {
    tracing::debug!(input_kind = input_kind_label(event), "收到控制端输入");
    match event.kind.as_ref() {
        Some(InputKind::ReleaseAll(_)) => injector.release_all(),
        _ => {
            if let Err(error) = injector.inject(event) {
                tracing::warn!(%error, "输入注入失败");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tz_types::tz::input::v1::{input_event::Kind, TextInput};

    #[test]
    fn input_labels_never_include_payload() {
        let event = InputEvent {
            ts_ms: 1,
            display_id: "d1".into(),
            kind: Some(Kind::TextInput(TextInput { text: "密码 hunter2".into() })),
        };
        assert_eq!(input_kind_label(&event), "text_input");
        let empty = InputEvent { ts_ms: 0, display_id: String::new(), kind: None };
        assert_eq!(input_kind_label(&empty), "unknown");
    }
}
