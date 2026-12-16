//! 只记录事件的注入器，用于无头测试与回放验证。

use super::InputInjector;
use anyhow::Result;
use std::sync::{Arc, Mutex};
use tz_types::tz::input::v1::{input_event::Kind, InputEvent, ReleaseAll};

#[derive(Clone, Default)]
pub struct EventLog {
    events: Arc<Mutex<Vec<InputEvent>>>,
}

impl EventLog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&self, event: InputEvent) {
        let mut events = self.events.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        events.push(event);
    }

    pub fn snapshot(&self) -> Vec<InputEvent> {
        let events = self.events.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        events.clone()
    }

    pub fn wait_for(&self, timeout: std::time::Duration, predicate: impl Fn(&InputEvent) -> bool) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            if self.snapshot().iter().any(&predicate) {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    pub fn clear(&self) {
        let mut events = self.events.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        events.clear();
    }
}

pub struct NullInjector {
    log: EventLog,
}

impl NullInjector {
    pub fn new() -> Self {
        Self { log: EventLog::new() }
    }

    pub fn with_log(log: EventLog) -> Self {
        Self { log }
    }

    pub fn log(&self) -> EventLog {
        self.log.clone()
    }
}

impl Default for NullInjector {
    fn default() -> Self {
        Self::new()
    }
}

impl InputInjector for NullInjector {
    fn inject(&mut self, event: &InputEvent) -> Result<()> {
        self.log.push(event.clone());
        Ok(())
    }

    fn release_all(&mut self) {
        self.log.push(InputEvent {
            ts_ms: 0,
            display_id: String::new(),
            kind: Some(Kind::ReleaseAll(ReleaseAll {})),
        });
    }
}
