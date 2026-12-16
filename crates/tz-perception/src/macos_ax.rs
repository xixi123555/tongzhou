//! macOS 无障碍树适配器（AXUIElement / ApplicationServices）：
//! 读取前台应用窗口与元素树，转换为系统无关的 [`ElementSeed`]，再经
//! [`crate::build_observation`] 生成 6.2 的 Observation 与 compact_text。
//!
//! 坐标使用 AX 的全局屏幕坐标（左上角原点、单位点），按主显示器的
//! `CGDisplay::bounds()` 归一化到 0~1；读取不到位置/大小的节点不入树。

#![cfg(target_os = "macos")]

use crate::{build_observation, ElementSeed};
use core_foundation::base::TCFType;
use core_foundation::string::CFString;
use core_foundation_sys::array::{CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef};
use core_foundation_sys::base::{CFGetTypeID, CFRelease, CFTypeRef};
use core_foundation_sys::number::{CFBooleanGetTypeID, CFBooleanGetValue, CFBooleanRef};
use core_foundation_sys::string::CFStringRef;
use core_graphics::display::CGDisplay;
use objc2_app_kit::NSWorkspace;
use std::ffi::c_void;
use std::path::Path;
use tz_types::tz::action::v1::{Observation, PerceptionSource};
use tz_types::tz::common::v1::{Display, Rect, WindowInfo};

type AxError = i32;
const AX_ERROR_SUCCESS: AxError = 0;
const MAX_DEPTH: usize = 10;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct AxPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct AxSize {
    width: f64,
    height: f64,
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXUIElementCreateSystemWide() -> CFTypeRef;
    fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    fn AXUIElementCopyAttributeValue(
        element: CFTypeRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> AxError;
    fn AXUIElementGetPid(element: CFTypeRef, pid: *mut i32) -> AxError;
    fn AXUIElementSetMessagingTimeout(element: CFTypeRef, timeout_seconds: f32) -> AxError;
    fn AXValueGetValue(value: CFTypeRef, value_type: u32, value_ptr: *mut c_void) -> u8;
}

#[link(name = "System", kind = "dylib")]
extern "C" {
    fn proc_pidpath(pid: i32, buffer: *mut c_void, buffersize: u32) -> i32;
}

const AX_VALUE_CGPOINT: u32 = 1;
const AX_VALUE_CGSIZE: u32 = 2;

/// 感知适配器错误。
#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum PerceptionError {
    #[error("未获得 macOS 辅助功能权限，请在“系统设置 > 隐私与安全性 > 辅助功能”中授权")]
    PermissionDenied,
    #[error("AX 接口调用失败（{0}）")]
    Ax(String),
    #[error("无法读取前台应用/窗口（{0}）")]
    Platform(String),
}

/// 当前进程是否已被授予辅助功能权限。
pub fn is_trusted() -> bool {
    // SAFETY: AXIsProcessTrusted 无参数、无副作用。
    unsafe { AXIsProcessTrusted() != 0 }
}

/// 一个由 `AXUIElementCopyAttributeValue` 返回的 +1 引用；离开作用域自动释放。
struct CfOwned(CFTypeRef);

impl CfOwned {
    fn from_copy(value: CFTypeRef) -> Option<Self> {
        if value.is_null() {
            None
        } else {
            Some(Self(value))
        }
    }
}

impl Drop for CfOwned {
    fn drop(&mut self) {
        // SAFETY: 该引用由 Copy/Create 规则返回，由本结构体唯一持有，必须释放一次。
        unsafe { CFRelease(self.0) };
    }
}

fn copy_attribute(element: CFTypeRef, name: &'static str) -> Option<CfOwned> {
    let attribute = CFString::from_static_string(name);
    let mut value: CFTypeRef = std::ptr::null();
    // SAFETY: attribute 为静态 CFString，value 为有效输出指针；返回值非成功时不解除引用。
    let code = unsafe { AXUIElementCopyAttributeValue(element, attribute.as_concrete_TypeRef(), &mut value) };
    if code != AX_ERROR_SUCCESS {
        return None;
    }
    CfOwned::from_copy(value)
}

fn cf_string(value: CFTypeRef) -> Option<String> {
    // SAFETY: 仅当类型 ID 确为 CFString 时才包装，避免错误转换。
    if unsafe { CFGetTypeID(value) } != unsafe { core_foundation_sys::string::CFStringGetTypeID() } {
        return None;
    }
    // SAFETY: 已确认类型为 CFString；wrap_under_get_rule 增加引用计数，随后由 CFString 释放。
    let string = unsafe { CFString::wrap_under_get_rule(value as CFStringRef) };
    Some(string.to_string())
}

fn attribute_string(element: CFTypeRef, name: &'static str) -> Option<String> {
    let value = copy_attribute(element, name)?;
    cf_string(value.0)
}

fn attribute_bool(element: CFTypeRef, name: &'static str) -> Option<bool> {
    let value = copy_attribute(element, name)?;
    // SAFETY: 仅当类型 ID 为 CFBoolean 时读取布尔值。
    if unsafe { CFGetTypeID(value.0) } != unsafe { CFBooleanGetTypeID() } {
        return None;
    }
    // SAFETY: 已确认类型为 CFBoolean。
    Some(unsafe { CFBooleanGetValue(value.0 as CFBooleanRef) })
}

fn attribute_point(element: CFTypeRef, name: &'static str) -> Option<AxPoint> {
    let value = copy_attribute(element, name)?;
    let mut point = AxPoint::default();
    // SAFETY: AXPosition 返回 AXValue(CGPoint)；输出指针指向栈上同布局结构体。
    let ok = unsafe { AXValueGetValue(value.0, AX_VALUE_CGPOINT, &mut point as *mut _ as *mut c_void) };
    (ok != 0).then_some(point)
}

fn attribute_size(element: CFTypeRef, name: &'static str) -> Option<AxSize> {
    let value = copy_attribute(element, name)?;
    let mut size = AxSize::default();
    // SAFETY: AXSize 返回 AXValue(CGSize)；输出指针指向栈上同布局结构体。
    let ok = unsafe { AXValueGetValue(value.0, AX_VALUE_CGSIZE, &mut size as *mut _ as *mut c_void) };
    (ok != 0).then_some(size)
}

fn with_array_items(value: CFTypeRef, mut visit: impl FnMut(CFTypeRef)) {
    // SAFETY: 调用方只对 AXChildren/AXWindows 数组调用；元素指针仅在回调期间借用。
    if unsafe { CFGetTypeID(value) } != unsafe { core_foundation_sys::array::CFArrayGetTypeID() } {
        return;
    }
    // SAFETY: 已确认类型为 CFArray。
    let array = value as CFArrayRef;
    let count = unsafe { CFArrayGetCount(array) };
    for index in 0..count {
        // SAFETY: index 在 [0, count) 区间内，返回借用指针。
        let item = unsafe { CFArrayGetValueAtIndex(array, index) } as CFTypeRef;
        visit(item);
    }
}

fn normalized_rect(
    point: AxPoint,
    size: AxSize,
    bounds: &core_graphics::geometry::CGRect,
    window: bool,
) -> (Rect, bool) {
    let bx = bounds.origin.x;
    let by = bounds.origin.y;
    let bw = bounds.size.width.max(1.0);
    let bh = bounds.size.height.max(1.0);
    let x = (point.x - bx) / bw;
    let y = (point.y - by) / bh;
    let width = (size.width / bw).max(0.0);
    let height = (size.height / bh).max(0.0);
    let offscreen = !window
        && (width <= 0.0 || height <= 0.0 || x + width <= 0.0 || y + height <= 0.0 || x >= 1.0 || y >= 1.0);
    let x = x.clamp(0.0, 1.0);
    let y = y.clamp(0.0, 1.0);
    let width = width.min(1.0 - x).max(0.0);
    let height = height.min(1.0 - y).max(0.0);
    (Rect { x, y, width, height }, offscreen)
}

fn process_name(pid: i32) -> String {
    if pid <= 0 {
        return String::new();
    }
    let mut buffer = vec![0u8; 4096];
    // SAFETY: buffer 是有效可写内存且长度正确传入。
    let length = unsafe { proc_pidpath(pid, buffer.as_mut_ptr() as *mut c_void, buffer.len() as u32) };
    if length <= 0 {
        return String::new();
    }
    let path = String::from_utf8_lossy(&buffer[..length as usize]).into_owned();
    Path::new(&path).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or(path)
}

struct TreeWalker<'a> {
    display_bounds: &'a core_graphics::geometry::CGRect,
    seeds: Vec<ElementSeed>,
    max_elements: usize,
}

impl<'a> TreeWalker<'a> {
    fn walk(&mut self, element: CFTypeRef, depth: usize, parent: Option<usize>, window_id: &str) {
        if depth > MAX_DEPTH || self.seeds.len() >= self.max_elements {
            return;
        }
        let role = attribute_string(element, "AXRole").unwrap_or_default();
        let subrole = attribute_string(element, "AXSubrole").unwrap_or_default();
        let title = attribute_string(element, "AXTitle").unwrap_or_default();
        let description = attribute_string(element, "AXDescription").unwrap_or_default();
        let value = attribute_string(element, "AXValue").unwrap_or_default();
        let position = attribute_point(element, "AXPosition");
        let size = attribute_size(element, "AXSize");
        let enabled = attribute_bool(element, "AXEnabled").unwrap_or(false);
        let focused = attribute_bool(element, "AXFocused").unwrap_or(false);

        let mut pushed_index = None;
        if let (Some(point), Some(size), false) = (position, size, role.is_empty()) {
            let (bounds, offscreen) = normalized_rect(point, size, self.display_bounds, false);
            let name = if !title.is_empty() {
                title
            } else if !description.is_empty() {
                description
            } else if !value.is_empty()
                && matches!(role.as_str(), "AXStaticText" | "AXTextField" | "AXComboBox")
            {
                value.clone()
            } else {
                String::new()
            };
            let mut states = Vec::new();
            if enabled {
                states.push("enabled".to_owned());
            }
            if focused {
                states.push("focused".to_owned());
            }
            if subrole == "AXSecureTextField" || role == "AXSecureTextField" {
                states.push("secure".to_owned());
            }
            if offscreen {
                states.push("offscreen".to_owned());
            }
            // 大量无名称的 AXGroup 只是容器，保留会淹没 compact_text；其子节点上提到最近保留的祖先。
            let is_empty_group = role == "AXGroup" && name.is_empty() && value.is_empty();
            if !is_empty_group {
                let mut seed = ElementSeed::new(&role, &truncate(&name, 160), bounds, window_id);
                seed.value = truncate(&value, 200);
                seed.states = states;
                seed.confidence = 1.0;
                seed.parent = parent;
                self.seeds.push(seed);
                pushed_index = Some(self.seeds.len() - 1);
            }
        }
        if self.seeds.len() >= self.max_elements {
            return;
        }
        let next_parent = pushed_index.or(parent);
        if let Some(children) = copy_attribute(element, "AXChildren") {
            with_array_items(children.0, |child| {
                self.walk(child, depth + 1, next_parent, window_id);
            });
        }
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut result: String = text.chars().take(max_chars).collect();
    result.push('…');
    result
}

fn main_display() -> (Display, core_graphics::geometry::CGRect) {
    let display = CGDisplay::main();
    let bounds = display.bounds();
    let pixels_wide = display.pixels_wide().max(1) as u32;
    let pixels_high = display.pixels_high().max(1) as u32;
    let scale = if bounds.size.width > 0.0 { pixels_wide as f64 / bounds.size.width } else { 1.0 };
    (
        Display {
            display_id: "main".into(),
            name: "主屏".into(),
            width_px: pixels_wide,
            height_px: pixels_high,
            scale_factor: scale,
            primary: true,
        },
        bounds,
    )
}

/// 读取当前前台应用的无障碍树并生成 Observation。
///
/// `max_elements` 为 0 时默认保留 300 个元素；无辅助功能权限时返回
/// [`PerceptionError::PermissionDenied`]，不会静默返回空树。
pub fn observe_focused_application(max_elements: usize) -> Result<Observation, PerceptionError> {
    if !is_trusted() {
        return Err(PerceptionError::PermissionDenied);
    }
    let limit = if max_elements == 0 { 300 } else { max_elements.min(1000) };
    let (display, display_bounds) = main_display();
    // SAFETY: 返回系统级 AX 元素，使用后释放。
    let system_wide = CfOwned::from_copy(unsafe { AXUIElementCreateSystemWide() })
        .ok_or_else(|| PerceptionError::Platform("创建 AX 系统元素失败".into()))?;
    // 给 AX 调用设置超时，避免某个应用无响应时拖住感知线程。
    // SAFETY: system_wide 为有效 AXUIElement。
    unsafe {
        AXUIElementSetMessagingTimeout(system_wide.0, 1.0);
    }
    // 系统级 AXFocusedApplication 在部分 macOS 版本上返回 cannot_complete，退回 NSWorkspace 获取前台 PID。
    let app = match copy_attribute(system_wide.0, "AXFocusedApplication") {
        Some(app) => app,
        None => {
            let workspace = NSWorkspace::sharedWorkspace();
            let pid = workspace
                .frontmostApplication()
                .map(|application| application.processIdentifier())
                .filter(|pid| *pid > 0)
                .ok_or_else(|| PerceptionError::Platform("没有前台应用".into()))?;
            // SAFETY: pid 来自 NSWorkspace；AXUIElementCreateApplication 返回新引用。
            CfOwned::from_copy(unsafe { AXUIElementCreateApplication(pid) })
                .ok_or_else(|| PerceptionError::Platform("无法创建前台应用的 AX 元素".into()))?
        }
    };
    // 给前台应用元素设置消息超时，避免无响应应用拖住感知。
    // SAFETY: app 为有效 AXUIElement。
    unsafe {
        AXUIElementSetMessagingTimeout(app.0, 1.0);
    }
    let mut pid = 0i32;
    // SAFETY: app 为有效 AXUIElement，pid 为有效输出指针。
    if unsafe { AXUIElementGetPid(app.0, &mut pid) } != AX_ERROR_SUCCESS {
        pid = 0;
    }
    let app_name = process_name(pid);
    let focused_window = copy_attribute(app.0, "AXFocusedWindow");
    let focused_title =
        focused_window.as_ref().and_then(|window| attribute_string(window.0, "AXTitle")).unwrap_or_default();

    let mut windows = Vec::new();
    let mut seeds = Vec::new();
    let mut focused_window_id = String::new();
    if let Some(window_list) = copy_attribute(app.0, "AXWindows") {
        let mut window_index = 0usize;
        let handle_window = |window: CFTypeRef| {
            // 最小化的窗口不参与可操作树。
            if attribute_bool(window, "AXMinimized").unwrap_or(false) {
                return;
            }
            let title = attribute_string(window, "AXTitle").unwrap_or_default();
            let position = attribute_point(window, "AXPosition");
            let size = attribute_size(window, "AXSize");
            let bounds = match (position, size) {
                (Some(point), Some(size)) => {
                    let (rect, _) = normalized_rect(point, size, &display_bounds, true);
                    Some(rect)
                }
                _ => None,
            };
            window_index += 1;
            let window_id = format!("w{window_index}");
            if focused_window_id.is_empty()
                && (!focused_title.is_empty() && focused_title == title
                    || focused_window.is_none()
                    || window_index == 0)
            {
                focused_window_id = window_id.clone();
            }
            windows.push(WindowInfo {
                window_id: window_id.clone(),
                title: title.clone(),
                app_id: app_name.clone(),
                process_name: app_name.clone(),
                focused: focused_window_id == window_id,
                bounds,
                display_id: display.display_id.clone(),
            });
            if let Some(children) = copy_attribute(window, "AXChildren") {
                let mut walker = TreeWalker {
                    display_bounds: &display_bounds,
                    seeds: Vec::new(),
                    max_elements: limit.saturating_sub(seeds.len()),
                };
                with_array_items(children.0, |child| {
                    walker.walk(child, 0, None, &window_id);
                });
                seeds.extend(walker.seeds);
            }
        };
        with_array_items(window_list.0, handle_window);
    }
    // 如果没有窗口（部分应用在启动/关闭过程中），仍返回带显示器信息的空观测。
    if focused_window_id.is_empty() {
        if let Some(first) = windows.first() {
            focused_window_id = first.window_id.clone();
        }
    }
    for window in &mut windows {
        window.focused = window.window_id == focused_window_id;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0);
    let mut observation = build_observation(
        vec![display],
        windows,
        focused_window_id,
        PerceptionSource::A11y,
        seeds,
        limit,
        now,
    );
    // 观测里标出源为 A11y；build_observation 已设置 source。
    if observation.compact_text.is_empty() {
        observation.compact_text = format!("[window w1 \"{}\" focused]", app_name);
    }
    Ok(observation)
}

/// 便于测试/工具观察用的未知元素变体：仅暴露权限与错误类型。
pub fn trust_hint() -> &'static str {
    if is_trusted() {
        "已获得辅助功能权限"
    } else {
        "未获得辅助功能权限，请在系统设置中授权"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> core_graphics::geometry::CGRect {
        core_graphics::geometry::CGRect::new(
            &core_graphics::geometry::CGPoint::new(x, y),
            &core_graphics::geometry::CGSize::new(w, h),
        )
    }

    #[test]
    fn normalized_rect_clamps_and_marks_offscreen() {
        let display = rect(0.0, 0.0, 1000.0, 500.0);
        let (bounds, offscreen) = normalized_rect(
            AxPoint { x: 100.0, y: 50.0 },
            AxSize { width: 200.0, height: 100.0 },
            &display,
            false,
        );
        assert!(!offscreen);
        assert!((bounds.x - 0.1).abs() < 1e-6);
        assert!((bounds.y - 0.1).abs() < 1e-6);
        assert!((bounds.width - 0.2).abs() < 1e-6);
        let (_, offscreen) = normalized_rect(
            AxPoint { x: 1500.0, y: 50.0 },
            AxSize { width: 100.0, height: 50.0 },
            &display,
            false,
        );
        assert!(offscreen);
        let (bounds, _) = normalized_rect(
            AxPoint { x: 900.0, y: 450.0 },
            AxSize { width: 400.0, height: 200.0 },
            &display,
            true,
        );
        assert!(bounds.x + bounds.width <= 1.0 + f64::EPSILON);
        assert!(bounds.y + bounds.height <= 1.0 + f64::EPSILON);
    }

    #[test]
    fn truncation_is_unicode_safe() {
        assert_eq!(truncate("短文本", 10), "短文本");
        assert_eq!(truncate("你好世界", 2), "你好…");
    }

    #[test]
    fn observe_frontmost_application_when_permitted() {
        if !is_trusted() {
            eprintln!("跳过：当前进程没有辅助功能权限（{}）", trust_hint());
            return;
        }
        let observation = observe_focused_application(120).expect("读取前台应用 AX 树失败");
        assert!(!observation.snapshot_id.is_empty());
        assert_eq!(observation.source, PerceptionSource::A11y as i32);
        assert!(!observation.displays.is_empty());
        assert!(observation.elements.len() <= 120);
        eprintln!(
            "AX 观测：windows={} elements={} compact_chars={}",
            observation.windows.len(),
            observation.elements.len(),
            observation.compact_text.chars().count()
        );
    }
}
