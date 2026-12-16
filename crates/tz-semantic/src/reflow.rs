//! P8-2 手机重排视图核心：把镜像 UI 树按角色归类为菜单底部弹层、卡片列表与纵向表单，
//! 并为每个可交互控件生成优先 Invoke/SetValue 的操作映射；无可重排控件时给出退回视频的原因。
//!
//! 当前为纯布局/操作映射层，不含移动端渲染与真实设备时延测量；手机端 UI 接入后可直接消费
//! [`ReflowView`]。

use crate::MirrorTree;
use tz_types::tz::action::v1::Element;

/// 重排后控件优先使用的映射动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReflowActionKind {
    Invoke,
    SetValue,
}

/// 单个可操作控件在重排视图中的映射。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReflowAction {
    pub element_ref: String,
    pub label: String,
    pub role: String,
    pub action: ReflowActionKind,
}

/// 表格/列表卡片；不可操作的标签卡片 action 为 None。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReflowCard {
    pub label: String,
    pub action: Option<ReflowAction>,
}

/// 重排视图分区。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReflowSection {
    MenuSheet { title: String, items: Vec<ReflowAction> },
    CardList { title: String, cards: Vec<ReflowCard> },
    Form { title: String, fields: Vec<ReflowAction> },
}

/// 重排结果；`fallback_reason` 非空时应退回视频视图。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReflowView {
    pub window_id: String,
    pub title: String,
    pub sections: Vec<ReflowSection>,
    pub interactive_total: usize,
    pub interactive_represented: usize,
    pub fallback_reason: Option<String>,
}

impl ReflowView {
    /// 所有可交互控件都可在重排视图中操作，且没有触发退回条件。
    pub fn is_usable(&self) -> bool {
        self.fallback_reason.is_none()
            && self.interactive_total > 0
            && self.interactive_represented == self.interactive_total
    }
}

fn normalized_role(role: &str) -> String {
    role.trim().trim_start_matches("AX").to_ascii_lowercase()
}

fn is_menu_role(role: &str) -> bool {
    matches!(role, "menu" | "menubar" | "menuitem" | "popupmenu" | "contextmenu")
        || role.ends_with("menuitem")
}

fn is_table_role(role: &str) -> bool {
    matches!(
        role,
        "table"
            | "grid"
            | "treegrid"
            | "list"
            | "listbox"
            | "outline"
            | "row"
            | "cell"
            | "columnheader"
            | "rowheader"
    )
}

fn is_input_role(role: &str) -> bool {
    matches!(
        role,
        "textbox"
            | "searchfield"
            | "textfield"
            | "combobox"
            | "popupbutton"
            | "slider"
            | "spinbutton"
            | "togglebutton"
    )
}

fn is_interactive_role(role: &str) -> bool {
    is_menu_role(role)
        || matches!(
            role,
            "button"
                | "checkbox"
                | "radio"
                | "switch"
                | "textbox"
                | "searchfield"
                | "textfield"
                | "combobox"
                | "popupbutton"
                | "slider"
                | "spinbutton"
                | "togglebutton"
                | "listitem"
                | "link"
                | "tab"
                | "menuitem"
        )
}

fn action_kind(role: &str) -> ReflowActionKind {
    if is_input_role(role) {
        ReflowActionKind::SetValue
    } else {
        ReflowActionKind::Invoke
    }
}

fn label_of(element: &Element) -> String {
    let name = element.name.trim();
    if !name.is_empty() {
        return name.to_owned();
    }
    let value = element.value.trim();
    if !value.is_empty() {
        return value.to_owned();
    }
    format!("（未命名 {}）", element.role)
}

fn action_for(element: &Element, role: &str) -> ReflowAction {
    ReflowAction {
        element_ref: element.r#ref.clone(),
        label: label_of(element),
        role: element.role.clone(),
        action: action_kind(role),
    }
}

/// 把镜像树重排为手机视图。
pub fn build_reflow_view(tree: &MirrorTree) -> ReflowView {
    let window_id = tree.focused_window_id().to_owned();
    let title = tree
        .windows()
        .iter()
        .find(|window| window.window_id == window_id)
        .map(|window| window.title.clone())
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| "当前界面".into());
    if !tree.is_initialized() {
        return ReflowView {
            window_id,
            title,
            sections: Vec::new(),
            interactive_total: 0,
            interactive_represented: 0,
            fallback_reason: Some("尚未收到完整 UI 快照".into()),
        };
    }
    let elements: Vec<&Element> = tree.elements().values().collect();
    let interactive: Vec<&Element> = elements
        .iter()
        .copied()
        .filter(|element| is_interactive_role(&normalized_role(&element.role)))
        .collect();
    if interactive.is_empty() {
        return ReflowView {
            window_id,
            title,
            sections: Vec::new(),
            interactive_total: 0,
            interactive_represented: 0,
            fallback_reason: Some("界面没有可重排的交互控件，退回视频视图".into()),
        };
    }
    let mut menu_items = Vec::new();
    let mut cards = Vec::new();
    let mut fields = Vec::new();
    for element in &elements {
        let role = normalized_role(&element.role);
        if is_interactive_role(&role) {
            let action = action_for(element, &role);
            if is_menu_role(&role) {
                menu_items.push(action);
            } else if is_table_role(&role) {
                cards.push(ReflowCard { label: action.label.clone(), action: Some(action) });
            } else {
                fields.push(action);
            }
        } else if is_table_role(&role) && !element.name.trim().is_empty() {
            cards.push(ReflowCard { label: element.name.trim().to_owned(), action: None });
        }
    }
    let mut sections = Vec::new();
    if !menu_items.is_empty() {
        sections.push(ReflowSection::MenuSheet { title: "菜单".into(), items: menu_items });
    }
    if !cards.is_empty() {
        sections.push(ReflowSection::CardList { title: "列表".into(), cards });
    }
    if !fields.is_empty() {
        sections.push(ReflowSection::Form { title: "表单".into(), fields });
    }
    let represented = sections
        .iter()
        .map(|section| match section {
            ReflowSection::MenuSheet { items, .. } => items.len(),
            ReflowSection::CardList { cards, .. } => {
                cards.iter().filter(|card| card.action.is_some()).count()
            }
            ReflowSection::Form { fields, .. } => fields.len(),
        })
        .sum::<usize>();
    let fallback_reason = if represented != interactive.len() {
        Some("存在未映射的可交互控件，退回视频视图".into())
    } else {
        None
    };
    ReflowView {
        window_id,
        title,
        sections,
        interactive_total: interactive.len(),
        interactive_represented: represented,
        fallback_reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tz_types::tz::action::v1::{Element, Observation};
    use tz_types::tz::common::v1::WindowInfo;

    fn element(ref_id: &str, role: &str, name: &str) -> Element {
        Element {
            r#ref: ref_id.into(),
            role: role.into(),
            name: name.into(),
            window_id: "w1".into(),
            ..Default::default()
        }
    }

    fn tree(elements: Vec<Element>) -> MirrorTree {
        let mut tree = MirrorTree::new();
        tree.apply_snapshot(&Observation {
            snapshot_id: "snap-1".into(),
            elements,
            windows: vec![WindowInfo {
                window_id: "w1".into(),
                title: "系统设置".into(),
                ..Default::default()
            }],
            focused_window_id: "w1".into(),
            ..Default::default()
        });
        tree
    }

    #[test]
    fn menu_table_and_form_are_reflowed_with_priority_actions() {
        let view = build_reflow_view(&tree(vec![
            element("e1", "AXMenu", "文件"),
            element("e2", "AXMenuItem", "打印"),
            element("e3", "AXTable", "打印机"),
            element("e4", "AXCell", "HP LaserJet"),
            element("e5", "AXTextField", "名称"),
            element("e6", "AXButton", "确定"),
        ]));
        assert!(view.is_usable());
        assert_eq!(view.interactive_total, 4);
        assert_eq!(view.interactive_represented, 4);
        let menu = view.sections.iter().find_map(|section| match section {
            ReflowSection::MenuSheet { items, .. } => Some(items),
            _ => None,
        });
        assert!(menu.expect("缺少菜单分区").iter().any(|item| item.label == "打印"));
        let form = view.sections.iter().find_map(|section| match section {
            ReflowSection::Form { fields, .. } => Some(fields),
            _ => None,
        });
        let fields = form.expect("缺少表单分区");
        assert_eq!(
            fields.iter().find(|field| field.label == "名称").expect("缺少名称").action,
            ReflowActionKind::SetValue
        );
        assert_eq!(
            fields.iter().find(|field| field.label == "确定").expect("缺少确定").action,
            ReflowActionKind::Invoke
        );
        let cards = view.sections.iter().find_map(|section| match section {
            ReflowSection::CardList { cards, .. } => Some(cards),
            _ => None,
        });
        assert!(cards.expect("缺少卡片分区").iter().any(|card| card.label == "HP LaserJet"));
    }

    #[test]
    fn empty_or_uninitialized_tree_falls_back_to_video() {
        let uninitialized = build_reflow_view(&MirrorTree::new());
        assert!(!uninitialized.is_usable());
        assert!(uninitialized.fallback_reason.is_some());
        let empty = build_reflow_view(&tree(vec![element("e1", "AXImage", "背景")]));
        assert!(!empty.is_usable());
        assert!(empty.fallback_reason.expect("应给出退回原因").contains("视频"));
    }
}
