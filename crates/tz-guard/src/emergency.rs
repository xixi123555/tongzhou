//! 急停：任何一端触发后以 watch 通道广播停止信号，被控端会话任务据此立即中止输入注入。
//!
//! 触发后必须重新授权（由 HostService 记录 STOPPED 状态，拒绝后续连接请求直到本地用户复位）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

/// 急停信号源；克隆后可在多处共享。
#[derive(Clone)]
pub struct EmergencyStop {
    stopped: Arc<AtomicBool>,
    tx: watch::Sender<bool>,
}

impl Default for EmergencyStop {
    fn default() -> Self {
        Self::new()
    }
}

impl EmergencyStop {
    pub fn new() -> Self {
        let (tx, _) = watch::channel(false);
        Self { stopped: Arc::new(AtomicBool::new(false)), tx }
    }

    /// 触发急停（幂等）：置位并唤醒所有等待者。
    pub fn trigger(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.tx.send_replace(true);
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    pub fn subscribe(&self) -> watch::Receiver<bool> {
        self.tx.subscribe()
    }

    /// 等待急停触发；已经触发时立即返回。
    pub async fn wait(&self) {
        if self.is_stopped() {
            return;
        }
        let mut rx = self.subscribe();
        while rx.changed().await.is_ok() {
            if *rx.borrow() {
                return;
            }
        }
    }
}

/// 在 `timeout` 内等待急停触发，测试与守卫超时控制使用。
pub async fn wait_with_timeout(stop: &EmergencyStop, timeout: Duration) -> bool {
    let mut rx = stop.subscribe();
    if *rx.borrow() {
        return true;
    }
    matches!(tokio::time::timeout(timeout, rx.changed()).await, Ok(Ok(())) if *rx.borrow())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn trigger_is_idempotent_and_visible_to_new_subscribers() {
        let stop = EmergencyStop::new();
        assert!(!stop.is_stopped());
        stop.trigger();
        stop.trigger();
        assert!(stop.is_stopped());
        assert!(*stop.subscribe().borrow());
    }

    #[tokio::test]
    async fn trigger_wakes_waiters_and_p99_under_200ms_for_100_runs() {
        let mut worst_ms = 0.0f64;
        for _ in 0..100 {
            let stop = EmergencyStop::new();
            let mut rx = stop.subscribe();
            let started = Instant::now();
            stop.trigger();
            rx.changed().await.expect("等待急停信号失败");
            assert!(*rx.borrow());
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            if elapsed_ms > worst_ms {
                worst_ms = elapsed_ms;
            }
        }
        assert!(worst_ms <= 200.0, "急停传播 p99 超过 200ms：{worst_ms}ms");
        let stop = EmergencyStop::new();
        assert!(!wait_with_timeout(&stop, std::time::Duration::from_millis(1)).await);
        stop.trigger();
        assert!(wait_with_timeout(&stop, std::time::Duration::from_millis(1)).await);
    }
}
