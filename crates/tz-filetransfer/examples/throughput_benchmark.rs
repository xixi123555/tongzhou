//! P9-2 文件传输基准：100MB 文件经本机回环 TCP 发送到接收端临时目录并校验 SHA-256。
//! 本机回环只代表传输实现吞吐，不等于真实 LAN/WAN；真实多设备需在 P0-6 VM 池验证。
//! 用法：`cargo run --release -p tz-filetransfer --example throughput_benchmark`

use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::net::TcpListener;
use tz_filetransfer::{send_file_to, serve_one};

#[tokio::main]
async fn main() {
    let size = 100usize * 1024 * 1024;
    let data = vec![0x5au8; size];
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|duration| duration.as_nanos()).unwrap_or(0);
    let directory = std::env::temp_dir().join(format!("tz-throughput-{}-{stamp}", std::process::id()));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("绑定失败");
    let address = listener.local_addr().expect("地址缺失");
    let server_dir = directory.clone();
    let server = tokio::spawn(async move { serve_one(&listener, &server_dir).await });
    let started = Instant::now();
    let mut source: &[u8] = &data;
    let ack = send_file_to(address, "bench-100mb", "payload-100mb.bin", size as u64, "", &mut source)
        .await
        .expect("发送失败");
    let received = server.await.expect("服务器任务失败").expect("接收失败");
    let elapsed = started.elapsed().as_secs_f64();
    let megabytes = size as f64 / 1_000_000.0;
    let throughput = megabytes / elapsed.max(f64::EPSILON);
    let verified = ack.complete
        && received.bytes == size as u64
        && std::fs::metadata(&received.path).map(|meta| meta.len()).unwrap_or(0) == size as u64;
    let _ = std::fs::remove_dir_all(&directory);
    let pass = verified && throughput >= 80.0;
    eprintln!("100MB 回环传输：{elapsed:.3}s，{throughput:.1} MB/s，校验={verified}");
    println!(
        "{{\"metric_id\":\"P9-2-loopback\",\"name\":\"100MB 文件本机回环传输吞吐\",\"unit\":\"MB/s\",\"target\":\">=80\",\"value\":{throughput:.2},\"samples\":1,\"bytes\":{size},\"sha256\":\"{}\",\"pass\":{pass},\"env\":{{\"scope\":\"loopback_tcp\"}}}}",
        received.sha256
    );
    if !pass {
        std::process::exit(1);
    }
}
