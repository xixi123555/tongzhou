//! macOS 前台应用无障碍树探测：打印 Observation 摘要与 compact_text，并测量本机单界面
//! `observe(UI_TREE)` 延迟（非 TZ-Bench 20 个界面的正式 B2.1 指标）。
//! 用法：`cargo run -p tz-perception --example observe_ax`

#[cfg(target_os = "macos")]
fn main() {
    use std::time::Instant;
    use tz_perception::{is_trusted, observe_focused_application};
    if !is_trusted() {
        eprintln!("未获得辅助功能权限：请在系统设置 > 隐私与安全性 > 辅助功能中授权当前终端/应用");
        return;
    }
    let first = observe_focused_application(300).expect("AX 观测失败");
    println!(
        "windows={} elements={} chars={}\n{}",
        first.windows.len(),
        first.elements.len(),
        first.compact_text.chars().count(),
        first.compact_text
    );
    let samples = 30usize;
    let mut micros = Vec::with_capacity(samples);
    for _ in 0..samples {
        let started = Instant::now();
        let _ = observe_focused_application(300).expect("AX 观测失败");
        micros.push(started.elapsed().as_nanos());
    }
    micros.sort_unstable();
    let p95 = micros[samples * 95 / 100] as f64 / 1_000_000.0;
    println!("单界面 observe(UI_TREE) 耗时 p95 = {p95:.3} ms（{samples} 样本）");
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("AX 适配器当前仅支持 macOS");
}
