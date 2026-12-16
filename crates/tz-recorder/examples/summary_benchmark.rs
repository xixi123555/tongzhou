//! P5-2 摘要时长基准：为 50 个合成任务生成录制摘要，校验总时长全部落在 30–60 秒。
//! 说明：本基准只验证时长与步骤产出，不含 TZ-Bench 真实任务与人工评分。

use tz_recorder::{RecordedEvent, RecordingEventKind, SessionRecorder, SummaryConfig};

fn main() {
    let total = 50usize;
    let mut within = 0usize;
    let mut non_empty = 0usize;
    for index in 0..total {
        let root = std::env::temp_dir().join(format!("tz-recorder-bench-{}-{index}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let started = 1_000_000 + index as i64 * 1_000;
        let mut recorder =
            SessionRecorder::open(format!("session-{index}"), started, &root).expect("打开录制失败");
        for step in 0..8 {
            let kind = if step % 3 == 0 {
                RecordingEventKind::Action
            } else if step % 3 == 1 {
                RecordingEventKind::Observe
            } else {
                RecordingEventKind::Approval
            };
            recorder.record(
                RecordedEvent::new(
                    started + step as i64 * 6_000,
                    kind,
                    format!("步骤 {step}：{:?}", kind),
                    "ai",
                )
                .with_audit(format!("aud-{index}-{step}"))
                .with_importance(if step == 4 { 5 } else { 3 })
                .with_screen_changed(kind == RecordingEventKind::Action),
            );
        }
        recorder.record(
            RecordedEvent::new(started + 58_000, RecordingEventKind::Note, "任务完成", "system")
                .with_importance(4),
        );
        let summary = recorder.build_summary(&SummaryConfig::default()).expect("生成摘要失败");
        if (30_000..=60_000).contains(&summary.total_duration_ms) {
            within += 1;
        }
        if !summary.steps.is_empty() {
            non_empty += 1;
        }
        assert!(summary.render_markdown().contains("会话摘要回放"));
        let _ = std::fs::remove_dir_all(&root);
    }
    let rate = within as f64 / total as f64;
    let pass = within == total && non_empty == total;
    println!(
        "{{\"metric_id\":\"P5-2-duration\",\"name\":\"50 个任务摘要时长落在 30–60 秒比例\",\"unit\":\"ratio\",\"target\":\"100%\",\"value\":{rate:.4},\"samples\":{total},\"non_empty\":{non_empty},\"pass\":{pass}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
