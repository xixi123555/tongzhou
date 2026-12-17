//! 被控端到信令服务的 WebSocket 长连接：登记、心跳、连接请求校验、Offer 派发与会话取消。

use crate::service::{now_ms, HostShared};
use crate::session::{self, SessionRequest};
use anyhow::{anyhow, Result};
use futures_util::{SinkExt, StreamExt};
use prost::Message as _;
use rand::RngCore;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::Connector;
use tz_types::tz::transport::v1::signaling_message::Kind;
use tz_types::tz::transport::v1::{
    ConnectResult, HostHeartbeat, HostRegister, SessionEnd, SignalErrorCode as ErrorCode, SignalingMessage,
};

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);

/// 连通性探测的握手超时；比常驻信令连接更短，避免界面长时间等待。
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) async fn run(shared: Arc<HostShared>) {
    let mut shutdown = shared.shutdown.subscribe();
    let mut reload = shared.signal_reload.subscribe();
    let mut backoff = 1u64;
    loop {
        if *shutdown.borrow() {
            break;
        }
        let url = normalize_signal_url(&shared.signal_url());
        let registered = match run_connection(&shared, &url, &mut shutdown, &mut reload).await {
            Ok(registered) => registered,
            Err(error) => {
                tracing::warn!(%url, error = %error, "被控端信令连接失败");
                shared.set_signal_state(false, Some(format!("信令连接失败: {error}")));
                false
            }
        };
        if *shutdown.borrow() {
            break;
        }
        // 地址在连接期间被修改：不进入退避，直接用新地址重连。
        if normalize_signal_url(&shared.signal_url()) != url {
            backoff = 1;
            shared.cancel_all("signal_disconnected");
            continue;
        }
        shared.set_signal_state(false, Some("信令连接已断开，正在重连".into()));
        shared.cancel_all("signal_disconnected");
        let delay = if registered { 1 } else { backoff.min(30) };
        backoff = (backoff * 2).min(30);
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(delay)) => {}
            changed = reload.changed() => {
                if changed.is_err() { break; }
                backoff = 1;
            }
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() { break; }
            }
        }
    }
    shared.set_signal_state(false, None);
}

/// 补全信令地址：没有路径（或只有 `/`）时默认走 `/ws`。
pub fn normalize_signal_url(raw: &str) -> String {
    let trimmed = raw.trim();
    let trimmed = trimmed.trim_end_matches('/');
    let rest = trimmed.strip_prefix("ws://").or_else(|| trimmed.strip_prefix("wss://")).unwrap_or("");
    if rest.is_empty() {
        return trimmed.to_owned();
    }
    if trimmed.starts_with("ws://") || trimmed.starts_with("wss://") {
        let after_scheme = if let Some(rest) = trimmed.strip_prefix("ws://") {
            rest
        } else {
            trimmed.strip_prefix("wss://").unwrap_or(rest)
        };
        // host:port 之后没有 `/` 或只有根路径时追加 /ws。
        if !after_scheme.contains('/') {
            return format!("{trimmed}/ws");
        }
    }
    trimmed.to_owned()
}

/// 主动探测中转服务器是否可达，返回握手耗时。
///
/// 只做 WebSocket 握手后立即关闭，不发送登记消息：重复登记会把本机正在使用的
/// 信令连接顶掉，探测必须与常驻连接互不影响。
pub async fn probe_signal(raw_url: &str) -> Result<Duration> {
    let url = normalize_signal_url(raw_url);
    let started = Instant::now();
    let connect = tokio::time::timeout(
        PROBE_TIMEOUT,
        tokio_tungstenite::connect_async_tls_with_config(&url, None, false, tls_connector(&url)),
    );
    let (mut ws, _response) = match connect.await {
        Ok(Ok(connected)) => connected,
        Ok(Err(error)) => {
            tracing::warn!(%url, error = %error, "探测中转服务器失败");
            return Err(anyhow!("无法连接到该地址"));
        }
        Err(_) => return Err(anyhow!("连接超时")),
    };
    let _ = ws.close(None).await;
    Ok(started.elapsed())
}

async fn run_connection(
    shared: &Arc<HostShared>,
    url: &str,
    shutdown: &mut watch::Receiver<bool>,
    reload: &mut watch::Receiver<()>,
) -> Result<bool> {
    let connect = tokio::time::timeout(
        Duration::from_secs(10),
        tokio_tungstenite::connect_async_tls_with_config(url, None, false, tls_connector(url)),
    );
    let (ws, _response) = tokio::select! {
        result = connect => result.map_err(|_| anyhow!("连接信令服务超时"))??,
        changed = shutdown.changed() => {
            changed.map_err(|_| anyhow!("信令任务已停止"))?;
            return Ok(false);
        }
        changed = reload.changed() => {
            changed.map_err(|_| anyhow!("信令任务已停止"))?;
            return Ok(false);
        }
    };
    tracing::info!(%url, "已连接信令服务器");
    let (mut sink, mut stream) = ws.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<SignalingMessage>();

    // 登记与本机 ICE 配置。
    let _ = out_tx.send(message(Kind::HostRegister(HostRegister {
        device_id: shared.device_id.clone(),
        device_token: String::new(),
        name: shared.host_name.clone(),
        protocol_version: 1,
    })));
    let _ = out_tx.send(message(Kind::GetIce(tz_types::tz::transport::v1::GetIceRequest {})));

    let mut heartbeat = tokio::time::interval(HEARTBEAT_INTERVAL);
    heartbeat.tick().await; // 跳过第一次立即触发的 tick
    let mut registered = false;

    loop {
        tokio::select! {
            incoming = stream.next() => {
                let Some(incoming) = incoming else {
                    return Ok(registered);
                };
                let frame = incoming.map_err(|error| anyhow!("读取被控端信令失败: {error}"))?;
                let WsMessage::Binary(bytes) = frame else {
                    continue;
                };
                let Some(parsed) = SignalingMessage::decode(bytes.as_ref()).ok() else {
                    tracing::warn!("被控端收到无法解码的信令消息");
                    continue;
                };
                let Some(kind) = parsed.kind else { continue };
                match kind {
                    Kind::HostRegistered(ok) => {
                        if !registered {
                            registered = true;
                            shared.set_signal_state(true, None);
                            tracing::info!(device_id = %shared.device_id, "被控端已在信令服务器上线");
                        }
                        *shared.ice_servers.write().unwrap_or_else(|e| e.into_inner()) = ok.ice_servers;
                    }
                    Kind::IceConfig(config) => {
                        *shared.ice_servers.write().unwrap_or_else(|e| e.into_inner()) = config.ice_servers;
                    }
                    Kind::HostHeartbeatAck(_) => {}
                    Kind::ConnectRequest(request) => {
                        handle_connect_request(shared, &out_tx, request);
                    }
                    Kind::SessionOffer(offer) => {
                        let Some((cancel, controller_name)) = shared.start_reserved(&offer.session_id) else {
                            tracing::warn!(session_id = %offer.session_id, "收到未占位或重复的 SessionOffer");
                            let _ = out_tx.send(message(Kind::SessionEnd(SessionEnd {
                                session_id: offer.session_id,
                                reason: "invalid_session".into(),
                            })));
                            continue;
                        };
                        let shared_clone = shared.clone();
                        let signal_tx = out_tx.clone();
                        let session_id = offer.session_id;
                        tokio::spawn(async move {
                            let request = SessionRequest {
                                session_id: session_id.clone(),
                                controller_name,
                                offer_sdp: offer.sdp,
                                cancel,
                                signal_tx,
                            };
                            if let Err(error) = session::run(shared_clone.clone(), request).await {
                                tracing::warn!(%session_id, error = %error, "被控端会话异常结束");
                            }
                        });
                    }
                    Kind::SessionEnd(end) => {
                        shared.cancel_session(&end.session_id);
                    }
                    Kind::Error(error) => {
                        tracing::warn!(code = error.code, message = %error.message, "信令服务返回错误");
                        if error.code == ErrorCode::AuthFailed as i32 {
                            shared.set_signal_state(false, Some(format!("被控端认证失败: {}", error.message)));
                        }
                    }
                    Kind::SessionAnswer(_) | Kind::ConnectResult(_) => {}
                    Kind::IceCandidate(_) => {
                        // P1 采用非 trickle 模式：SDP 在 ICE gathering 完成后整体交换。
                    }
                    Kind::HostRegister(_)
                    | Kind::HostHeartbeat(_)
                    | Kind::GetIce(_) => {}
                }
            }
            outgoing = out_rx.recv() => {
                let Some(outgoing) = outgoing else { break };
                let frame = WsMessage::Binary(outgoing.encode_to_vec().into());
                if let Err(error) = sink.send(frame).await {
                    tracing::debug!(%error, "发送被控端信令失败");
                    return Ok(registered);
                }
            }
            _ = heartbeat.tick() => {
                shared.expire_pending();
                let _ = out_tx.send(message(Kind::HostHeartbeat(HostHeartbeat { ts_ms: now_ms() })));
            }
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    return Ok(registered);
                }
            }
            _ = reload.changed() => {
                return Ok(registered);
            }
        }
    }
    Ok(registered)
}

/// 构造信令 WebSocket 的 TLS 连接器。
///
/// 只用 `wss://` 才需要 TLS。进程里同时存在 ring 与 aws-lc-rs 两种 provider，
/// 必须显式指定，不能依赖默认 provider；aws-lc-rs 的默认密钥交换包含
/// X25519MLKEM768，与主流浏览器的 ClientHello 一致，可避免部分网络链路
/// 对纯经典握手直接回 RST。
fn tls_connector(url: &str) -> Option<Connector> {
    if !url.starts_with("wss://") {
        return None;
    }
    static CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    let config = CONFIG.get_or_init(|| {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("rustls 默认协议版本必须与 aws-lc-rs 兼容")
            .with_root_certificates(roots)
            .with_no_client_auth();
        Arc::new(config)
    });
    Some(Connector::Rustls(config.clone()))
}

fn handle_connect_request(
    shared: &Arc<HostShared>,
    out_tx: &mpsc::UnboundedSender<SignalingMessage>,
    request: tz_types::tz::transport::v1::ConnectRequest,
) {
    if shared.emergency_stopped() {
        let _ = out_tx.send(connect_result(request.request_id, false, "stopped", "", &shared.host_name));
        return;
    }
    if !shared.incoming_allowed() {
        let _ = out_tx.send(connect_result(request.request_id, false, "disabled", "", &shared.host_name));
        return;
    }
    if request.access_code != shared.effective_access_code() {
        tracing::warn!(request_id = %request.request_id, "控制端访问码不正确");
        let _ = out_tx.send(connect_result(request.request_id, false, "invalid_code", "", &shared.host_name));
        return;
    }
    let session_id = random_session_id();
    if shared.reserve_active(session_id.clone(), request.controller_name.clone()).is_none() {
        let _ = out_tx.send(connect_result(request.request_id, false, "busy", "", &shared.host_name));
        return;
    }
    tracing::info!(request_id = %request.request_id, %session_id, "接受控制端连接请求");
    let _ = out_tx.send(connect_result(request.request_id, true, "", &session_id, &shared.host_name));
}

fn connect_result(
    request_id: String,
    accepted: bool,
    reason: &str,
    session_id: &str,
    host_name: &str,
) -> SignalingMessage {
    message(Kind::ConnectResult(ConnectResult {
        request_id,
        accepted,
        reason: reason.to_owned(),
        session_id: session_id.to_owned(),
        host_name: host_name.to_owned(),
    }))
}

fn message(kind: Kind) -> SignalingMessage {
    SignalingMessage { kind: Some(kind) }
}

fn random_session_id() -> String {
    let mut bytes = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_signal_url() {
        assert_eq!(normalize_signal_url("ws://127.0.0.1:7002"), "ws://127.0.0.1:7002/ws");
        assert_eq!(normalize_signal_url("ws://127.0.0.1:7002/"), "ws://127.0.0.1:7002/ws");
        assert_eq!(normalize_signal_url("ws://host/custom"), "ws://host/custom");
    }

    #[test]
    fn tls_connector_matches_scheme_and_offers_post_quantum_group() {
        assert!(tls_connector("ws://127.0.0.1:7002/ws").is_none());
        assert!(tls_connector("wss://tthh.top/remotefuture/ws").is_some());

        let provider = rustls::crypto::aws_lc_rs::default_provider();
        assert!(provider.kx_groups.iter().any(|group| group.name() == rustls::NamedGroup::X25519MLKEM768));
    }
}
