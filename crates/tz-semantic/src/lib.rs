//! 语义传输（P8-1）：UI 树快照/增量帧的 protobuf + zstd 编码，以及接收端镜像树维护。
//!
//! 首帧发送完整 `Observation`（不含截图像素），后续帧只发送新增/变化元素与移除的 ref；
//! 接收端按 `base_snapshot_id` 校验连续性并维护 `MirrorTree`，可直接用于镜像展示与
//! 移动端重排。HYBRID 模式的低码率视频由视频通道承载，本模块负责 semantic 通道。

pub mod reflow;

use prost::Message;
use std::collections::{BTreeMap, HashMap};
use tz_types::tz::action::v1::{Element, Observation};
use tz_types::tz::common::v1::WindowInfo;
use tz_types::tz::semantic::v1::semantic_frame::Payload;
use tz_types::tz::semantic::v1::{SemanticFrame, UiTreeDelta};

/// 解压后允许的最大字节数，防止压缩炸弹。
pub const MAX_DECOMPRESSED_BYTES: usize = 16 * 1024 * 1024;
const ZSTD_LEVEL: i32 = 3;

pub use reflow::{build_reflow_view, ReflowAction, ReflowActionKind, ReflowCard, ReflowSection, ReflowView};

/// 语义帧类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    Snapshot,
    Delta,
}

/// 编码后的语义帧。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedFrame {
    pub kind: FrameKind,
    pub bytes: Vec<u8>,
    pub base_snapshot_id: Option<String>,
    pub snapshot_id: String,
}

/// 语义传输错误。
#[derive(Debug, thiserror::Error)]
pub enum SemanticError {
    #[error("压缩失败: {0}")]
    Compress(#[from] std::io::Error),
    #[error("语义帧解码失败: {0}")]
    Decode(#[from] prost::DecodeError),
    #[error("语义帧缺少 payload")]
    MissingPayload,
    #[error("接收端尚未收到完整快照")]
    NeedSnapshot,
    #[error("增量帧基准快照不匹配（期望 {expected}，收到 {actual}）")]
    BaseMismatch { expected: String, actual: String },
}

/// 接收端维护的镜像 UI 树。
#[derive(Debug, Clone, Default)]
pub struct MirrorTree {
    initialized: bool,
    snapshot_id: String,
    elements: BTreeMap<String, Element>,
    windows: Vec<WindowInfo>,
    focused_window_id: String,
}

impl MirrorTree {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    pub fn snapshot_id(&self) -> &str {
        &self.snapshot_id
    }

    pub fn elements(&self) -> &BTreeMap<String, Element> {
        &self.elements
    }

    pub fn windows(&self) -> &[WindowInfo] {
        &self.windows
    }

    pub fn focused_window_id(&self) -> &str {
        &self.focused_window_id
    }

    pub fn apply_snapshot(&mut self, observation: &Observation) {
        self.initialized = true;
        self.snapshot_id = observation.snapshot_id.clone();
        self.elements =
            observation.elements.iter().map(|element| (element.r#ref.clone(), element.clone())).collect();
        self.windows = observation.windows.clone();
        self.focused_window_id = observation.focused_window_id.clone();
    }

    /// 应用增量帧：先移除旧 ref，再插入新增/变化的元素。
    pub fn apply_delta(&mut self, delta: &UiTreeDelta) -> Result<(), SemanticError> {
        if !self.initialized {
            return Err(SemanticError::NeedSnapshot);
        }
        if delta.base_snapshot_id != self.snapshot_id {
            return Err(SemanticError::BaseMismatch {
                expected: self.snapshot_id.clone(),
                actual: delta.base_snapshot_id.clone(),
            });
        }
        for removed in &delta.removed_refs {
            self.elements.remove(removed);
        }
        for element in &delta.added {
            self.elements.insert(element.r#ref.clone(), element.clone());
        }
        self.windows = delta.windows.clone();
        self.focused_window_id = delta.focused_window_id.clone();
        self.snapshot_id = delta.snapshot_id.clone();
        Ok(())
    }

    pub fn apply_frame(&mut self, frame: &SemanticFrame) -> Result<(), SemanticError> {
        match frame.payload.as_ref().ok_or(SemanticError::MissingPayload)? {
            Payload::Snapshot(observation) => self.apply_snapshot(observation),
            Payload::Delta(delta) => self.apply_delta(delta)?,
        }
        Ok(())
    }

    /// 镜像树与观测是否完全一致（元素集合、窗口、焦点窗口与 snapshot_id）。
    pub fn matches(&self, observation: &Observation) -> bool {
        if !self.initialized
            || self.snapshot_id != observation.snapshot_id
            || self.focused_window_id != observation.focused_window_id
            || self.windows != observation.windows
            || self.elements.len() != observation.elements.len()
        {
            return false;
        }
        let observed: HashMap<&str, &Element> =
            observation.elements.iter().map(|element| (element.r#ref.as_str(), element)).collect();
        self.elements
            .iter()
            .all(|(ref_id, element)| observed.get(ref_id.as_str()).is_some_and(|other| *other == element))
    }
}

/// 计算从镜像树到新观测的增量（完整元素相等才视为未变化）。
pub fn build_delta(session_id: &str, observation: &Observation, mirror: &MirrorTree) -> UiTreeDelta {
    let old_elements: Vec<&Element> = mirror.elements.values().collect();
    let mut matched = vec![false; old_elements.len()];
    let mut added = Vec::new();
    for new_element in &observation.elements {
        let mut found = false;
        for (index, old_element) in old_elements.iter().enumerate() {
            if !matched[index] && *old_element == new_element {
                matched[index] = true;
                found = true;
                break;
            }
        }
        if !found {
            added.push(new_element.clone());
        }
    }
    let removed_refs = old_elements
        .iter()
        .enumerate()
        .filter(|(index, _)| !matched[*index])
        .map(|(_, element)| element.r#ref.clone())
        .collect();
    UiTreeDelta {
        session_id: session_id.to_owned(),
        base_snapshot_id: mirror.snapshot_id.clone(),
        snapshot_id: observation.snapshot_id.clone(),
        ts_ms: observation.ts_ms,
        removed_refs,
        added,
        windows: observation.windows.clone(),
        focused_window_id: observation.focused_window_id.clone(),
    }
}

/// 对语义帧执行 protobuf + zstd 编码。
pub fn encode_frame(frame: &SemanticFrame) -> Result<Vec<u8>, SemanticError> {
    let raw = frame.encode_to_vec();
    Ok(zstd::bulk::compress(&raw, ZSTD_LEVEL)?)
}

/// 解码 zstd + protobuf 语义帧。
pub fn decode_frame(bytes: &[u8]) -> Result<SemanticFrame, SemanticError> {
    let raw = zstd::bulk::decompress(bytes, MAX_DECOMPRESSED_BYTES)?;
    Ok(SemanticFrame::decode(raw.as_slice())?)
}

/// 编码端统计。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SemanticStats {
    pub full_frames: u64,
    pub delta_frames: u64,
    pub bytes_sent: u64,
}

/// 语义流编码器：保存本端已发送状态，自动选择快照帧或增量帧。
pub struct SemanticEncoder {
    session_id: String,
    mirror: Option<MirrorTree>,
    stats: SemanticStats,
}

impl SemanticEncoder {
    pub fn new(session_id: impl Into<String>) -> Self {
        Self { session_id: session_id.into(), mirror: None, stats: SemanticStats::default() }
    }

    pub fn mirror(&self) -> Option<&MirrorTree> {
        self.mirror.as_ref()
    }

    pub fn stats(&self) -> SemanticStats {
        self.stats
    }

    /// 编码一帧；首帧为快照（不含截图），后续为增量帧。
    pub fn encode(&mut self, observation: &Observation) -> Result<EncodedFrame, SemanticError> {
        let (frame, kind, base_snapshot_id) = match &self.mirror {
            None => {
                // 语义通道只传 UI 树，不传截图像素，避免占满带宽。
                let mut snapshot = observation.clone();
                snapshot.screenshot.clear();
                snapshot.screenshot_sha256.clear();
                (SemanticFrame { payload: Some(Payload::Snapshot(snapshot)) }, FrameKind::Snapshot, None)
            }
            Some(mirror) => (
                SemanticFrame {
                    payload: Some(Payload::Delta(build_delta(&self.session_id, observation, mirror))),
                },
                FrameKind::Delta,
                Some(mirror.snapshot_id.clone()),
            ),
        };
        let bytes = encode_frame(&frame)?;
        let mut mirror = self.mirror.take().unwrap_or_default();
        mirror.apply_frame(&frame)?;
        self.mirror = Some(mirror);
        self.stats.bytes_sent += bytes.len() as u64;
        match kind {
            FrameKind::Snapshot => self.stats.full_frames += 1,
            FrameKind::Delta => self.stats.delta_frames += 1,
        }
        Ok(EncodedFrame { kind, bytes, base_snapshot_id, snapshot_id: observation.snapshot_id.clone() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tz_perception::{build_observation, ElementSeed};
    use tz_types::tz::action::v1::PerceptionSource;
    use tz_types::tz::common::v1::{Display, Rect, WindowInfo};

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect { x, y, width, height }
    }

    fn window() -> WindowInfo {
        WindowInfo {
            window_id: "w1".into(),
            title: "文档".into(),
            app_id: "app".into(),
            process_name: "app".into(),
            focused: true,
            bounds: Some(rect(0.0, 0.0, 1.0, 1.0)),
            display_id: "d1".into(),
        }
    }

    fn observation(value: &str, extra: bool) -> Observation {
        let mut seeds = vec![
            ElementSeed::new("button", "保存", rect(0.1, 0.1, 0.1, 0.05), "w1").with_state("enabled"),
            ElementSeed::new("textbox", "正文", rect(0.2, 0.2, 0.4, 0.2), "w1").with_value(value),
        ];
        if extra {
            seeds.push(ElementSeed::new("button", "取消", rect(0.3, 0.1, 0.1, 0.05), "w1"));
        }
        build_observation(
            vec![Display {
                display_id: "d1".into(),
                name: "主屏".into(),
                width_px: 1920,
                height_px: 1080,
                scale_factor: 1.0,
                primary: true,
            }],
            vec![window()],
            "w1".into(),
            PerceptionSource::A11y,
            seeds,
            300,
            1,
        )
    }

    #[test]
    fn snapshot_then_delta_keeps_mirror_consistent() {
        let mut encoder = SemanticEncoder::new("s1");
        let mut mirror = MirrorTree::new();
        let first = observation("第一版", false);
        let frame = encoder.encode(&first).expect("编码首帧失败");
        assert_eq!(frame.kind, FrameKind::Snapshot);
        let decoded = decode_frame(&frame.bytes).expect("解码失败");
        mirror.apply_frame(&decoded).expect("应用首帧失败");
        assert!(mirror.matches(&first));

        let second = observation("第二版内容更长一些", true);
        let frame = encoder.encode(&second).expect("编码增量失败");
        assert_eq!(frame.kind, FrameKind::Delta);
        assert_eq!(frame.base_snapshot_id.as_deref(), Some(first.snapshot_id.as_str()));
        let decoded = decode_frame(&frame.bytes).expect("解码失败");
        mirror.apply_frame(&decoded).expect("应用增量失败");
        assert!(mirror.matches(&second));
        assert_eq!(encoder.stats().full_frames, 1);
        assert_eq!(encoder.stats().delta_frames, 1);
        assert!(matches!(decoded.payload, Some(Payload::Delta(_))));
    }

    #[test]
    fn stale_base_and_missing_snapshot_are_rejected() {
        let first = observation("a", false);
        let second = observation("b", true);
        let mut mirror = MirrorTree::new();
        let delta = UiTreeDelta {
            session_id: "s1".into(),
            base_snapshot_id: first.snapshot_id.clone(),
            snapshot_id: second.snapshot_id.clone(),
            ts_ms: 1,
            removed_refs: Vec::new(),
            added: Vec::new(),
            windows: Vec::new(),
            focused_window_id: String::new(),
        };
        assert!(matches!(mirror.apply_delta(&delta), Err(SemanticError::NeedSnapshot)));
        mirror.apply_snapshot(&first);
        let mismatch = UiTreeDelta { base_snapshot_id: "snap-wrong".into(), ..delta };
        assert!(matches!(mirror.apply_delta(&mismatch), Err(SemanticError::BaseMismatch { .. })));
    }

    #[test]
    fn snapshot_frame_excludes_screenshot_and_bad_bytes_fail() {
        let mut observation = observation("x", false);
        observation.screenshot = vec![7u8; 64 * 1024];
        observation.screenshot_sha256 = "abc".into();
        let mut encoder = SemanticEncoder::new("s1");
        let frame = encoder.encode(&observation).expect("编码失败");
        let decoded = decode_frame(&frame.bytes).expect("解码失败");
        match decoded.payload.expect("缺少 payload") {
            Payload::Snapshot(snapshot) => {
                assert!(snapshot.screenshot.is_empty());
                assert!(snapshot.screenshot_sha256.is_empty());
                assert_eq!(snapshot.snapshot_id, observation.snapshot_id);
            }
            other => panic!("期望快照帧，收到 {other:?}"),
        }
        assert!(decode_frame(b"not-a-zstd-frame").is_err());
    }
}
