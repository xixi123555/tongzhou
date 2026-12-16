//! 算力网关首 token 额外延迟基准（P9-3）：在同一台机器上对比直连上游与经网关代理的首个 SSE
//! 数据块到达时间；本地测量只代表代理自身开销，真实 WAN/手机场景需部署后复测。
//! 用法：`cargo run --release -p tz-compute-gateway --example overhead_benchmark`

use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderMap};
use axum::response::Response;
use axum::routing::post;
use axum::Router;
use bytes::Bytes;
use futures_util::StreamExt;
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tz_compute_gateway::{ComputeGateway, ComputeGatewayConfig, DeviceCredential};

const UPSTREAM_TOKEN: &str = "bench-up-key";
const DEVICE_TOKEN: &str = "bench-phone-token";

async fn spawn(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("绑定失败");
    let addr = listener.local_addr().expect("地址缺失");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    format!("http://{addr}")
}

async fn upstream_stream(
    State(seen): State<Arc<std::sync::atomic::AtomicUsize>>,
    headers: HeaderMap,
) -> Response {
    seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if let Some(auth) = headers.get(header::AUTHORIZATION) {
        assert_eq!(auth.to_str().ok(), Some(concat!("Bearer ", "bench-up-key")), "网关必须注入上游密钥");
    }
    let first = futures_util::stream::once(async {
        Ok::<Bytes, std::io::Error>(Bytes::from_static(
            b"data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\n",
        ))
    });
    let finish = futures_util::stream::once(async {
        tokio::time::sleep(Duration::from_millis(20)).await;
        Ok::<Bytes, std::io::Error>(Bytes::from_static(b"data: [DONE]\n\n"))
    });
    Response::builder()
        .header(header::CONTENT_TYPE, "text/event-stream")
        .body(Body::from_stream(first.chain(finish)))
        .expect("构造上游流失败")
}

async fn time_first_chunk(client: &reqwest::Client, url: &str, token: Option<&str>) -> f64 {
    let body =
        json!({"model": "bench-model", "stream": true, "messages": [{"role": "user", "content": "hi"}]});
    let started = Instant::now();
    let mut request = client
        .post(url)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "text/event-stream")
        .body(body.to_string());
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.expect("请求失败");
    assert!(response.status().is_success(), "上游/网关返回 {}", response.status());
    let mut stream = response.bytes_stream();
    let _ = stream.next().await.expect("缺少首块").expect("读取首块失败");
    started.elapsed().as_secs_f64() * 1000.0
}

#[tokio::main]
async fn main() {
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let upstream =
        spawn(Router::new().route("/v1/chat/completions", post(upstream_stream)).with_state(calls.clone()))
            .await;
    let mut config = ComputeGatewayConfig::new(
        "user-bench",
        &upstream,
        vec![DeviceCredential {
            token: DEVICE_TOKEN.into(),
            user_id: "user-bench".into(),
            device_id: "bench-phone".into(),
        }],
    );
    config.upstream_api_key = Some(UPSTREAM_TOKEN.into());
    let gateway = Arc::new(ComputeGateway::new(config).expect("创建网关失败"));
    let gateway_base = spawn(gateway.router()).await;
    let client = reqwest::Client::new();

    // 预热。
    for _ in 0..5 {
        let _ = time_first_chunk(&client, &format!("{upstream}/v1/chat/completions"), None).await;
        let _ = time_first_chunk(&client, &format!("{gateway_base}/v1/chat/completions"), Some(DEVICE_TOKEN))
            .await;
    }
    let samples = 50usize;
    let mut direct_ms = Vec::with_capacity(samples);
    let mut proxied_ms = Vec::with_capacity(samples);
    let mut overhead = Vec::with_capacity(samples);
    for _ in 0..samples {
        let direct = time_first_chunk(&client, &format!("{upstream}/v1/chat/completions"), None).await;
        let proxied =
            time_first_chunk(&client, &format!("{gateway_base}/v1/chat/completions"), Some(DEVICE_TOKEN))
                .await;
        direct_ms.push(direct);
        proxied_ms.push(proxied);
        overhead.push((proxied - direct).max(0.0));
    }
    direct_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    proxied_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    overhead.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p95 = |values: &[f64]| values[(values.len() * 95 / 100).min(values.len() - 1)];
    let direct_p95 = p95(&direct_ms);
    let proxied_p95 = p95(&proxied_ms);
    let overhead_p95 = p95(&overhead);
    let pass = overhead_p95 <= 150.0 && samples >= 50;
    println!(
        "{{\"metric_id\":\"P9-3-overhead\",\"name\":\"算力网关首 token 额外延迟 p95（本机代理）\",\"unit\":\"ms\",\"target\":\"<=150\",\"value\":{overhead_p95:.4},\"direct_p95\":{direct_p95:.4},\"proxied_p95\":{proxied_p95:.4},\"samples\":{samples},\"pass\":{pass},\"env\":{{\"scope\":\"localhost_proxy_only\"}}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
