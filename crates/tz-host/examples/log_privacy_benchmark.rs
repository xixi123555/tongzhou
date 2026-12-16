//! D8 日志隐私回归基准：在 DEBUG 级别记录带敏感哨兵的输入事件，扫描捕获日志中是否出现
//! 键入文本/剪贴板/屏幕内容/密码等原始内容。当前只覆盖被控端输入日志路径；完整 TZ-Bench
//! 日志扫描仍依赖 B-2 VM。
//! 用法：`cargo run --release -p tz-host --example log_privacy_benchmark`

use std::io::{self, Write};
use std::sync::{Arc, Mutex};
use tracing_subscriber::fmt::MakeWriter;
use tz_host::privacy::handle_input_event;
use tz_input::null::NullInjector;
use tz_input::InputInjector;
use tz_types::tz::input::v1::input_event::Kind;
use tz_types::tz::input::v1::{InputEvent, TextInput};

#[derive(Clone)]
struct SharedWriter(Arc<Mutex<Vec<u8>>>);

struct WriterHandle(Arc<Mutex<Vec<u8>>>);

impl Write for WriterHandle {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for SharedWriter {
    type Writer = WriterHandle;
    fn make_writer(&'a self) -> Self::Writer {
        WriterHandle(self.0.clone())
    }
}

fn main() {
    let sentinels = [
        "SENSITIVE_SCREEN_屏幕内容",
        "SENSITIVE_CLIPBOARD_剪贴板",
        "SENSITIVE_PASSWORD_hunter2",
        "SENSITIVE_OTP_验证码",
    ];
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let subscriber = tracing_subscriber::fmt()
        .with_writer(SharedWriter(buffer.clone()))
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .finish();
    let mut injector: Box<dyn InputInjector> = Box::new(NullInjector::new());
    {
        let _guard = tracing::subscriber::set_default(subscriber);
        for (index, sentinel) in sentinels.iter().enumerate() {
            let event = InputEvent {
                ts_ms: index as i64,
                display_id: "d1".into(),
                kind: Some(Kind::TextInput(TextInput { text: (*sentinel).into() })),
            };
            handle_input_event(&event, &mut injector);
        }
    }
    let logs = String::from_utf8_lossy(&buffer.lock().unwrap_or_else(|error| error.into_inner())).to_string();
    let hits: usize = sentinels.iter().map(|sentinel| logs.matches(sentinel).count()).sum();
    let lines = logs.lines().count();
    let pass = lines > 0 && hits == 0;
    println!(
        "{{\"metric_id\":\"P2-D8-input\",\"name\":\"输入调试日志敏感内容扫描\",\"unit\":\"count\",\"target\":\"0\",\"value\":{hits},\"samples\":{lines},\"pass\":{pass}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
