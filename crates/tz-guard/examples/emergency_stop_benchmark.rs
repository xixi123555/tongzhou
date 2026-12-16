//! C3.6 基准：急停触发到模拟输入注入循环停止的时延（100 次，p99 ≤ 200ms）。
//! 范围：EmergencyStop 广播 + 订阅循环退出（不含 WebRTC/系统输入注入线程与全局热键）。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tz_guard::EmergencyStop;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let runs = 100usize;
    let mut latencies = Vec::with_capacity(runs);
    for _ in 0..runs {
        let stop = EmergencyStop::new();
        let mut receiver = stop.subscribe();
        let injected = Arc::new(AtomicUsize::new(0));
        let counter = injected.clone();
        let task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    _ = receiver.changed() => break,
                    _ = tokio::time::sleep(Duration::from_millis(1)) => {
                        counter.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        });
        // 等待模拟输入循环开始注入。
        tokio::time::sleep(Duration::from_millis(3)).await;
        let started = Instant::now();
        stop.trigger();
        task.await.expect("模拟输入任务失败");
        latencies.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    latencies.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    let p99 = latencies[((runs as f64 * 0.99).ceil() as usize).saturating_sub(1).min(runs - 1)];
    let pass = p99 <= 200.0;
    println!(
        "{{\"metric_id\":\"C3.6\",\"name\":\"急停到输入注入停止 p99\",\"unit\":\"ms\",\"target\":\"<=200\",\"value\":{p99:.4},\"samples\":{runs},\"scope\":\"emergency_signal_mock_input_loop\",\"pass\":{pass}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
