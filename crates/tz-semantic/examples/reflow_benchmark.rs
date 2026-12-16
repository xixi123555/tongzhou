//! A3.3 基准：15 个合成的常用界面模板（系统设置/文件管理器/表格/浏览器设置/邮件/等），
//! 用 build_reflow_view 计算手机重排可用率（所有可交互控件均映射且无退回原因）。
//! 说明：模板为合成 UI 树，不含移动端渲染与真实 App 采样；仅验证重排映射核心。

use tz_semantic::{build_reflow_view, MirrorTree};
use tz_types::tz::action::v1::{Element, Observation};
use tz_types::tz::common::v1::{Display, Rect, WindowInfo};

fn element(ref_id: &str, role: &str, name: &str, index: usize) -> Element {
    Element {
        r#ref: ref_id.into(),
        role: role.into(),
        name: name.into(),
        bounds: Some(Rect {
            x: 0.05 + (index % 4) as f64 * 0.2,
            y: 0.1 + (index / 4) as f64 * 0.15,
            width: 0.17,
            height: 0.06,
        }),
        window_id: "w1".into(),
        ..Default::default()
    }
}

fn interface(title: &str, specs: &[(&str, &str)]) -> MirrorTree {
    let elements = specs
        .iter()
        .enumerate()
        .map(|(index, (role, name))| element(&format!("e{}", index + 1), role, name, index))
        .collect();
    let mut tree = MirrorTree::new();
    tree.apply_snapshot(&Observation {
        snapshot_id: format!("snap-{title}"),
        displays: vec![Display {
            display_id: "d1".into(),
            name: "主屏".into(),
            width_px: 1920,
            height_px: 1080,
            scale_factor: 1.0,
            primary: true,
        }],
        windows: vec![WindowInfo { window_id: "w1".into(), title: title.into(), ..Default::default() }],
        focused_window_id: "w1".into(),
        elements,
        ..Default::default()
    });
    tree
}

fn main() {
    let interfaces = [
        (
            "系统设置",
            vec![("AXMenu", "设置"), ("AXMenuItem", "隐私"), ("AXTextField", "搜索"), ("AXButton", "完成")],
        ),
        (
            "文件管理器",
            vec![("AXTable", "文件"), ("AXCell", "季度汇报.pptx"), ("AXButton", "打开"), ("AXMenu", "文件")],
        ),
        ("表格", vec![("AXTable", "Sheet1"), ("AXCell", "A1"), ("AXCell", "=SUM"), ("AXTextField", "名称")]),
        (
            "Chrome 设置",
            vec![
                ("AXMenu", "隐私"),
                ("AXMenuItem", "Cookie"),
                ("AXCheckbox", "阻止第三方"),
                ("AXButton", "保存"),
            ],
        ),
        (
            "打印机设置",
            vec![
                ("AXTable", "打印机"),
                ("AXCell", "HP LaserJet"),
                ("AXButton", "添加打印机"),
                ("AXButton", "确定"),
            ],
        ),
        (
            "网络设置",
            vec![
                ("AXMenu", "Wi-Fi"),
                ("AXMenuItem", "已连接"),
                ("AXTextField", "SSID"),
                ("AXButton", "连接"),
            ],
        ),
        (
            "显示设置",
            vec![
                ("AXTextField", "分辨率"),
                ("AXSlider", "亮度"),
                ("AXButton", "应用"),
                ("AXCheckbox", "夜间模式"),
            ],
        ),
        ("声音设置", vec![("AXSlider", "输出音量"), ("AXTextField", "输出设备"), ("AXCheckbox", "静音")]),
        ("蓝牙设备", vec![("AXTable", "设备"), ("AXCell", "耳机"), ("AXButton", "配对")]),
        (
            "邮件收件箱",
            vec![("AXMenu", "邮件"), ("AXTable", "收件箱"), ("AXCell", "王总"), ("AXButton", "回复")],
        ),
        (
            "日历",
            vec![("AXTable", "日程"), ("AXCell", "周一"), ("AXTextField", "标题"), ("AXButton", "保存")],
        ),
        ("媒体播放器", vec![("AXMenu", "播放"), ("AXButton", "播放"), ("AXSlider", "进度")]),
        (
            "聊天应用",
            vec![("AXTable", "会话"), ("AXCell", "家人"), ("AXTextField", "消息"), ("AXButton", "发送")],
        ),
        ("图片查看器", vec![("AXMenu", "缩放"), ("AXButton", "上一张"), ("AXButton", "下一张")]),
        ("终端", vec![("AXMenu", "编辑"), ("AXTextField", "命令"), ("AXButton", "运行")]),
    ];
    let total = interfaces.len();
    let mut usable = 0usize;
    for (title, specs) in interfaces {
        let view = build_reflow_view(&interface(title, &specs));
        if view.is_usable() {
            usable += 1;
        } else {
            eprintln!("不可用: {title} -> {:?}", view.fallback_reason);
        }
    }
    let rate = usable as f64 / total as f64;
    let pass = total == 15 && rate >= 0.80;
    println!(
        "{{\"metric_id\":\"A3.3\",\"name\":\"手机重排视图可用率（15 个合成界面模板）\",\"unit\":\"ratio\",\"target\":\">=0.80\",\"value\":{rate:.4},\"samples\":{total},\"scope\":\"synthetic_interface_templates\",\"pass\":{pass}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
