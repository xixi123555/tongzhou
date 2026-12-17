//! 语义感知：把窗口/元素元数据整理成 `tz.action.v1.Observation`，生成给 LLM 的
//! `compact_text`，维护 snapshot_id 与元素引用绑定，并提供旧引用失效后的替换建议。
//!
//! 平台无障碍树适配器（macOS AXUIElement / Windows UI Automation）在后续任务接入；
//! 本模块的输入是归一化后的元素种子，便于在无头环境完整测试引用/差分/文本逻辑。

#[cfg(target_os = "macos")]
pub mod macos_ax;
pub mod set_of_marks;
#[cfg(target_os = "macos")]
pub use macos_ax::{
    invoke_matching, is_trusted, locate_element, observe_focused_application, set_value_matching,
};
pub use set_of_marks::{attach_annotated_screenshot, render_set_of_marks, MarkError};
#[cfg(target_os = "macos")]
pub mod macos_vision;
#[cfg(target_os = "macos")]
pub use macos_vision::{observe_visual_fallback, recognize_text_in_image};

use rand::RngCore;
use std::collections::{HashMap, VecDeque};
use tz_types::tz::action::v1::{Element, Observation, PerceptionSource};
use tz_types::tz::common::v1::{Display, Rect, WindowInfo};

/// 平台适配器输出的元素种子；`parent` 为同一批种子里父元素的下标。
#[derive(Debug, Clone, Default)]
pub struct ElementSeed {
    pub role: String,
    pub name: String,
    pub value: String,
    pub states: Vec<String>,
    pub bounds: Rect,
    pub window_id: String,
    pub parent: Option<usize>,
    pub confidence: f32,
}

impl ElementSeed {
    pub fn new(role: &str, name: &str, bounds: Rect, window_id: &str) -> Self {
        Self {
            role: role.to_owned(),
            name: name.to_owned(),
            value: String::new(),
            states: Vec::new(),
            bounds,
            window_id: window_id.to_owned(),
            parent: None,
            confidence: 1.0,
        }
    }

    pub fn with_state(mut self, state: &str) -> Self {
        self.states.push(state.to_owned());
        self
    }

    pub fn with_value(mut self, value: &str) -> Self {
        self.value = value.to_owned();
        self
    }

    pub fn with_parent(mut self, parent: usize) -> Self {
        self.parent = Some(parent);
        self
    }

    fn is_hidden(&self) -> bool {
        self.states.iter().any(|state| matches!(state.as_str(), "invisible" | "offscreen" | "hidden"))
    }
}

/// 生成一次新的快照并整理为 Observation。
pub fn build_observation(
    displays: Vec<Display>,
    windows: Vec<WindowInfo>,
    focused_window_id: String,
    source: PerceptionSource,
    seeds: Vec<ElementSeed>,
    max_elements: usize,
    ts_ms: i64,
) -> Observation {
    let limit = if max_elements == 0 { 300 } else { max_elements };
    // 过滤不可见元素，保留原始下标映射，确保 parent 引用仍指向正确元素。
    let mut kept: Vec<(usize, ElementSeed)> =
        seeds.into_iter().enumerate().filter(|(_, seed)| !seed.is_hidden()).collect();
    // 超出预算时按原顺序保留前 limit 个，保证有界的观测体积与稳定的 ref 编号。
    if kept.len() > limit {
        kept.truncate(limit);
    }
    let kept_indices: Vec<usize> = kept.iter().map(|(index, _)| *index).collect();
    let mut elements = Vec::with_capacity(kept.len());
    for (new_index, (_, seed)) in kept.into_iter().enumerate() {
        let ref_id = format!("e{}", new_index + 1);
        let parent_ref = seed
            .parent
            .and_then(|parent_index| kept_indices.iter().position(|index| *index == parent_index))
            .map(|position| format!("e{}", position + 1));
        elements.push(Element {
            r#ref: ref_id,
            role: seed.role,
            name: seed.name,
            value: seed.value,
            states: seed.states,
            bounds: Some(seed.bounds),
            window_id: seed.window_id,
            parent_ref: parent_ref.unwrap_or_default(),
            confidence: seed.confidence,
        });
    }
    let snapshot_id = random_snapshot_id();
    let compact_text = render_compact_text(&windows, &focused_window_id, &elements);
    Observation {
        snapshot_id,
        ts_ms,
        displays,
        windows,
        focused_window_id,
        elements,
        compact_text,
        screenshot: Vec::new(),
        screenshot_sha256: String::new(),
        redacted_regions: Vec::new(),
        source: source as i32,
    }
}

fn random_snapshot_id() -> String {
    let mut bytes = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    format!("snap-{}", bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>())
}

fn quote(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"").replace(['\n', '\r'], " ")
}

fn center(bounds: Option<&Rect>) -> (f64, f64) {
    bounds.map(|rect| (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)).unwrap_or((0.0, 0.0))
}

fn render_element_line(element: &Element, depth: usize) -> String {
    let indent = "  ".repeat(depth);
    let (x, y) = center(element.bounds.as_ref());
    let mut line = format!("{indent}[{} {} \"{}\"", element.r#ref, element.role, quote(&element.name));
    if !element.value.is_empty() {
        line.push_str(&format!(" value=\"{}\"", quote(&element.value)));
    }
    if !element.states.is_empty() {
        line.push(' ');
        line.push_str(&element.states.join(" "));
    }
    line.push_str(&format!(" @{x:.2},{y:.2}]"));
    line
}

/// 按实施方案 6.2 的固定格式渲染紧凑文本。
pub fn render_compact_text(windows: &[WindowInfo], focused_window_id: &str, elements: &[Element]) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut children: HashMap<&str, Vec<&Element>> = HashMap::new();
    let mut roots: Vec<&Element> = Vec::new();
    for element in elements {
        if element.parent_ref.is_empty() {
            roots.push(element);
        } else {
            children.entry(element.parent_ref.as_str()).or_default().push(element);
        }
    }
    fn render_children(
        element: &Element,
        depth: usize,
        children: &HashMap<&str, Vec<&Element>>,
        lines: &mut Vec<String>,
    ) {
        lines.push(render_element_line(element, depth));
        if let Some(next) = children.get(element.r#ref.as_str()) {
            for child in next {
                render_children(child, depth + 1, children, lines);
            }
        }
    }
    let window_ids: Vec<&str> = windows.iter().map(|window| window.window_id.as_str()).collect();
    for window in windows {
        let focused = window.window_id == focused_window_id;
        lines.push(format!(
            "[window {} \"{}\"{}]",
            window.window_id,
            quote(&window.title),
            if focused { " focused" } else { "" }
        ));
        for root in roots.iter().filter(|element| element.window_id == window.window_id) {
            render_children(root, 1, &children, &mut lines);
        }
    }
    // 未归属到已知窗口的元素放在最后，避免丢失信息。
    for root in roots.iter().filter(|element| !window_ids.contains(&element.window_id.as_str())) {
        render_children(root, 0, &children, &mut lines);
    }
    lines.join("\n")
}

/// 观测之间的元素差分。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ObservationDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
}

/// 比较两次观测（按 role + name + window 匹配元素），返回 ref 级差分。
pub fn diff_elements(previous: &Observation, current: &Observation) -> ObservationDiff {
    let key = |element: &Element| format!("{}|{}|{}", element.role, element.name, element.window_id);
    let mut previous_map: HashMap<String, &Element> = HashMap::new();
    for element in &previous.elements {
        previous_map.insert(key(element), element);
    }
    let mut current_map: HashMap<String, &Element> = HashMap::new();
    for element in &current.elements {
        current_map.insert(key(element), element);
    }
    let mut diff = ObservationDiff::default();
    for (key_value, element) in &current_map {
        match previous_map.get(key_value) {
            None => diff.added.push(element.r#ref.clone()),
            Some(old) => {
                if old.bounds != element.bounds || old.states != element.states || old.value != element.value
                {
                    diff.changed.push(element.r#ref.clone());
                }
            }
        }
    }
    for (key_value, element) in &previous_map {
        if !current_map.contains_key(key_value) {
            diff.removed.push(element.r#ref.clone());
        }
    }
    diff.added.sort();
    diff.removed.sort();
    diff.changed.sort();
    diff
}

const MAX_SNAPSHOTS: usize = 32;

/// 快照存储：保留最近若干次观测，旧引用失效时给出最可能对应的新引用。
#[derive(Default)]
pub struct SnapshotStore {
    snapshots: VecDeque<Observation>,
}

impl SnapshotStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn store(&mut self, observation: Observation) {
        if self.snapshots.len() >= MAX_SNAPSHOTS {
            self.snapshots.pop_front();
        }
        self.snapshots.push_back(observation);
    }

    pub fn latest(&self) -> Option<&Observation> {
        self.snapshots.back()
    }

    pub fn get(&self, snapshot_id: &str) -> Option<&Observation> {
        self.snapshots.iter().find(|observation| observation.snapshot_id == snapshot_id)
    }

    /// 为新观测生成引用替换建议：优先 role 相同，其次 name 相同或接近，再按位置最近。
    pub fn suggest_ref(&self, old_snapshot_id: &str, old_ref: &str, current: &Observation) -> Option<String> {
        let old_element =
            self.get(old_snapshot_id)?.elements.iter().find(|element| element.r#ref == old_ref)?;
        let old_center = center(old_element.bounds.as_ref());
        let mut best: Option<(usize, f64, &str)> = None;
        for candidate in &current.elements {
            if candidate.role != old_element.role {
                continue;
            }
            let (cx, cy) = center(candidate.bounds.as_ref());
            let distance = (cx - old_center.0).powi(2) + (cy - old_center.1).powi(2);
            let name_bonus = if candidate.name == old_element.name { 0 } else { 1 };
            let score = (name_bonus, distance);
            if best.as_ref().is_none_or(|(best_bonus, best_distance, _)| {
                score.0 < *best_bonus || (score.0 == *best_bonus && score.1 < *best_distance)
            }) {
                best = Some((score.0, score.1, candidate.r#ref.as_str()));
            }
        }
        best.map(|(_, _, ref_id)| ref_id.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tz_types::tz::common::v1::WindowInfo;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect { x, y, width, height }
    }

    fn window(id: &str, title: &str) -> WindowInfo {
        WindowInfo {
            window_id: id.into(),
            title: title.into(),
            app_id: "app".into(),
            process_name: "app".into(),
            focused: false,
            bounds: Some(rect(0.0, 0.0, 1.0, 1.0)),
            display_id: "d1".into(),
        }
    }

    #[test]
    fn compact_text_matches_section_6_2_format() {
        let windows = vec![window("w3", "打印机设置 - 设置")];
        let seeds = vec![
            ElementSeed::new("button", "添加打印机", rect(0.52, 0.13, 0.2, 0.1), "w3").with_state("enabled"),
            ElementSeed::new("list", "打印机列表", rect(0.3, 0.25, 0.4, 0.3), "w3"),
            ElementSeed::new("listitem", "HP LaserJet 1020", rect(0.3, 0.3, 0.2, 0.02), "w3")
                .with_state("selected")
                .with_parent(1),
            ElementSeed::new("checkbox", "让 Windows 管理默认打印机", rect(0.3, 0.5, 0.2, 0.04), "w3")
                .with_state("checked")
                .with_parent(0),
        ];
        let observation =
            build_observation(vec![], windows, "w3".into(), PerceptionSource::A11y, seeds, 300, 42);
        let text = observation.compact_text;
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "[window w3 \"打印机设置 - 设置\" focused]");
        assert_eq!(lines[1], "  [e1 button \"添加打印机\" enabled @0.62,0.18]");
        assert_eq!(lines[2], "    [e4 checkbox \"让 Windows 管理默认打印机\" checked @0.40,0.52]");
        assert_eq!(lines[3], "  [e2 list \"打印机列表\" @0.50,0.40]");
        assert_eq!(lines[4], "    [e3 listitem \"HP LaserJet 1020\" selected @0.40,0.31]");
        assert_eq!(observation.elements.len(), 4);
        assert_eq!(observation.elements[2].parent_ref, "e2");
        assert!(observation.snapshot_id.starts_with("snap-"));
    }

    #[test]
    fn hidden_elements_are_dropped_and_budget_is_applied() {
        let seeds = vec![
            ElementSeed::new("button", "可见", rect(0.1, 0.1, 0.1, 0.1), "w1").with_state("enabled"),
            ElementSeed::new("button", "隐藏", rect(0.2, 0.2, 0.1, 0.1), "w1").with_state("invisible"),
            ElementSeed::new("button", "二", rect(0.3, 0.3, 0.1, 0.1), "w1"),
            ElementSeed::new("button", "三", rect(0.4, 0.4, 0.1, 0.1), "w1"),
        ];
        let observation = build_observation(
            vec![],
            vec![window("w1", "测试")],
            "w1".into(),
            PerceptionSource::A11y,
            seeds,
            2,
            1,
        );
        assert_eq!(observation.elements.len(), 2);
        assert_eq!(observation.elements[0].name, "可见");
        assert_eq!(observation.elements[1].name, "二");
    }

    #[test]
    fn stale_ref_suggestion_picks_same_role_and_nearest_name() {
        let mut store = SnapshotStore::new();
        let first = build_observation(
            vec![],
            vec![window("w1", "设置")],
            "w1".into(),
            PerceptionSource::A11y,
            vec![ElementSeed::new("button", "确定", rect(0.1, 0.1, 0.1, 0.1), "w1")],
            300,
            1,
        );
        let old_snapshot = first.snapshot_id.clone();
        store.store(first);
        let second = build_observation(
            vec![],
            vec![window("w1", "设置")],
            "w1".into(),
            PerceptionSource::A11y,
            vec![
                ElementSeed::new("button", "取消", rect(0.8, 0.8, 0.1, 0.1), "w1"),
                ElementSeed::new("button", "确定", rect(0.12, 0.1, 0.1, 0.1), "w1"),
            ],
            300,
            2,
        );
        let suggestion = store.suggest_ref(&old_snapshot, "e1", &second);
        assert_eq!(suggestion.as_deref(), Some("e2"));
        assert!(store.suggest_ref("missing", "e1", &second).is_none());
    }

    #[test]
    fn diff_reports_added_removed_and_changed() {
        let previous = build_observation(
            vec![],
            vec![window("w1", "t")],
            "w1".into(),
            PerceptionSource::A11y,
            vec![
                ElementSeed::new("button", "A", rect(0.1, 0.1, 0.1, 0.1), "w1"),
                ElementSeed::new("button", "B", rect(0.2, 0.2, 0.1, 0.1), "w1"),
            ],
            300,
            1,
        );
        let current = build_observation(
            vec![],
            vec![window("w1", "t")],
            "w1".into(),
            PerceptionSource::A11y,
            vec![
                ElementSeed::new("button", "A", rect(0.15, 0.1, 0.1, 0.1), "w1"),
                ElementSeed::new("button", "C", rect(0.3, 0.3, 0.1, 0.1), "w1"),
            ],
            300,
            2,
        );
        let diff = diff_elements(&previous, &current);
        assert_eq!(diff.added, vec!["e2"]);
        assert_eq!(diff.changed, vec!["e1"]);
        assert_eq!(diff.removed, vec!["e2"]);
    }
}
