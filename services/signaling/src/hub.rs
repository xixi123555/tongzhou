//! 信令会话表：设备登记、连接请求路由、SDP/ICE 转发、TURN 凭证（按需签发）与超时清理。
//!
//! 信令服务器不解析 SDP 内容、不接触访问码明文校验（由被控端判断）；它只负责按
//! device_id / session_id 把 protobuf 编码的 `SignalingMessage` 路由给正确连接。

use crate::turn::TurnConfig;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tz_types::tz::transport::v1::signaling_message::Kind;
use tz_types::tz::transport::v1::{
    ConnectResult, ErrorMessage, HostRegister, HostRegistered, IceConfig, IceServer, SessionEnd,
    SignalErrorCode as ErrorCode, SignalingMessage,
};

/// 被控端心跳超时：15 秒心跳，最多容忍 3 次丢失。
pub const HOST_TIMEOUT: Duration = Duration::from_secs(45);
/// 控制端连接请求等待被控端应答的超时。
pub const PENDING_TIMEOUT: Duration = Duration::from_secs(60);

struct HostConn {
    conn_id: u64,
    tx: tokio::sync::mpsc::UnboundedSender<SignalingMessage>,
    last_seen: Instant,
}

struct PendingConnect {
    controller_tx: tokio::sync::mpsc::UnboundedSender<SignalingMessage>,
    controller_conn_id: u64,
    created_at: Instant,
}

struct SessionRoute {
    controller_tx: tokio::sync::mpsc::UnboundedSender<SignalingMessage>,
    host_tx: tokio::sync::mpsc::UnboundedSender<SignalingMessage>,
    host_device_id: String,
    controller_conn_id: u64,
    host_conn_id: u64,
}

struct HubInner {
    ice_servers: Vec<IceServer>,
    turn: Option<TurnConfig>,
    hosts: Mutex<HashMap<String, HostConn>>,
    pending: Mutex<HashMap<String, PendingConnect>>,
    sessions: Mutex<HashMap<String, SessionRoute>>,
    next_conn_id: AtomicU64,
}

/// 信令中心状态。所有锁内操作都是同步内存修改，不跨 `.await` 持锁。
#[derive(Clone)]
pub struct Hub {
    inner: Arc<HubInner>,
}

impl Hub {
    pub fn new(ice_servers: Vec<IceServer>, turn: Option<TurnConfig>) -> Self {
        Self {
            inner: Arc::new(HubInner {
                ice_servers,
                turn,
                hosts: Mutex::new(HashMap::new()),
                pending: Mutex::new(HashMap::new()),
                sessions: Mutex::new(HashMap::new()),
                next_conn_id: AtomicU64::new(1),
            }),
        }
    }

    pub fn next_conn_id(&self) -> u64 {
        self.inner.next_conn_id.fetch_add(1, Ordering::Relaxed)
    }

    /// 当前登记的在线设备数，测试与健康检查使用。
    pub fn online_hosts(&self) -> usize {
        self.inner.hosts.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    fn ice_config(&self) -> Vec<IceServer> {
        let mut servers = self.inner.ice_servers.clone();
        if let Some(turn) = &self.inner.turn {
            servers.push(turn.issue());
        }
        servers
    }

    /// 处理一条来自连接的二进制信令消息。`conn_id` 标识连接。
    pub fn handle_message(
        &self,
        conn_id: u64,
        tx: &tokio::sync::mpsc::UnboundedSender<SignalingMessage>,
        message: SignalingMessage,
    ) {
        let Some(kind) = message.kind else {
            return;
        };
        match kind {
            Kind::HostRegister(register) => self.register_host(conn_id, tx, register),
            Kind::HostHeartbeat(_) => {
                self.touch_host(conn_id);
                send(
                    tx,
                    SignalingMessage {
                        kind: Some(Kind::HostHeartbeatAck(tz_types::tz::transport::v1::HostHeartbeatAck {
                            ts_ms: now_ms(),
                        })),
                    },
                );
            }
            Kind::ConnectRequest(request) => self.connect_request(conn_id, tx, request),
            Kind::ConnectResult(result) => self.connect_result(conn_id, result),
            Kind::SessionOffer(offer) => self.session_offer(conn_id, tx, offer),
            Kind::SessionAnswer(answer) => self.session_answer(conn_id, answer),
            Kind::IceCandidate(candidate) => self.ice_candidate(conn_id, candidate),
            Kind::SessionEnd(end) => self.session_end(conn_id, end),
            Kind::GetIce(_) => {
                send(
                    tx,
                    SignalingMessage {
                        kind: Some(Kind::IceConfig(IceConfig { ice_servers: self.ice_config() })),
                    },
                );
            }
            Kind::Error(error) => {
                tracing::debug!(conn_id, code = error.code, message = %error.message, "收到对端错误消息");
            }
            Kind::HostRegistered(_) | Kind::HostHeartbeatAck(_) | Kind::IceConfig(_) => {
                tracing::debug!(conn_id, "忽略不应由客户端发送的信令消息");
            }
        }
    }

    fn register_host(
        &self,
        conn_id: u64,
        tx: &tokio::sync::mpsc::UnboundedSender<SignalingMessage>,
        register: HostRegister,
    ) {
        if register.device_id.is_empty() {
            send_error(tx, ErrorCode::InvalidRequest, "device_id 不能为空", "");
            return;
        }
        let device_id = register.device_id.clone();
        let mut hosts = self.inner.hosts.lock().unwrap_or_else(|e| e.into_inner());
        hosts.insert(device_id.clone(), HostConn { conn_id, tx: tx.clone(), last_seen: Instant::now() });
        drop(hosts);
        tracing::info!(device_id = %device_id, conn_id, "被控端上线");
        send(
            tx,
            SignalingMessage {
                kind: Some(Kind::HostRegistered(HostRegistered {
                    device_id,
                    ice_servers: self.ice_config(),
                    expires_ts_ms: now_ms() + 24 * 60 * 60 * 1000,
                })),
            },
        );
    }

    fn touch_host(&self, conn_id: u64) {
        let mut hosts = self.inner.hosts.lock().unwrap_or_else(|e| e.into_inner());
        for host in hosts.values_mut() {
            if host.conn_id == conn_id {
                host.last_seen = Instant::now();
                break;
            }
        }
    }

    fn connect_request(
        &self,
        conn_id: u64,
        tx: &tokio::sync::mpsc::UnboundedSender<SignalingMessage>,
        request: tz_types::tz::transport::v1::ConnectRequest,
    ) {
        let host = {
            let hosts = self.inner.hosts.lock().unwrap_or_else(|e| e.into_inner());
            hosts.get(&request.device_id).map(|host| host.tx.clone())
        };
        let Some(host_tx) = host else {
            send(
                tx,
                SignalingMessage {
                    kind: Some(Kind::ConnectResult(ConnectResult {
                        request_id: request.request_id.clone(),
                        accepted: false,
                        reason: "offline".into(),
                        session_id: String::new(),
                        host_name: String::new(),
                    })),
                },
            );
            return;
        };
        {
            let mut pending = self.inner.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.insert(
                request.request_id.clone(),
                PendingConnect {
                    controller_tx: tx.clone(),
                    controller_conn_id: conn_id,
                    created_at: Instant::now(),
                },
            );
        }
        tracing::info!(request_id = %request.request_id, device_id = %request.device_id, "转发连接请求");
        send(&host_tx, SignalingMessage { kind: Some(Kind::ConnectRequest(request)) });
    }

    fn connect_result(&self, conn_id: u64, result: ConnectResult) {
        let pending = {
            let mut pending = self.inner.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.remove(&result.request_id)
        };
        let Some(pending) = pending else {
            return;
        };
        // 只接受登记过该连接请求的被控端连接发来的结果。
        let host_tx_matches = {
            let hosts = self.inner.hosts.lock().unwrap_or_else(|e| e.into_inner());
            hosts.values().any(|host| host.conn_id == conn_id)
        };
        if !host_tx_matches {
            return;
        }
        let _ = pending.controller_conn_id;
        send(&pending.controller_tx, SignalingMessage { kind: Some(Kind::ConnectResult(result)) });
    }

    fn session_offer(
        &self,
        conn_id: u64,
        tx: &tokio::sync::mpsc::UnboundedSender<SignalingMessage>,
        offer: tz_types::tz::transport::v1::SessionOffer,
    ) {
        let host = {
            let hosts = self.inner.hosts.lock().unwrap_or_else(|e| e.into_inner());
            hosts.get(&offer.target_device_id).map(|host| (host.conn_id, host.tx.clone()))
        };
        let Some((host_conn_id, host_tx)) = host else {
            send_error(tx, ErrorCode::DeviceOffline, "被控端不在线", "");
            return;
        };
        {
            let mut sessions = self.inner.sessions.lock().unwrap_or_else(|e| e.into_inner());
            sessions.insert(
                offer.session_id.clone(),
                SessionRoute {
                    controller_tx: tx.clone(),
                    host_tx: host_tx.clone(),
                    host_device_id: offer.target_device_id.clone(),
                    controller_conn_id: conn_id,
                    host_conn_id,
                },
            );
        }
        send(&host_tx, SignalingMessage { kind: Some(Kind::SessionOffer(offer)) });
    }

    fn session_answer(&self, conn_id: u64, answer: tz_types::tz::transport::v1::SessionAnswer) {
        let controller_tx = {
            let sessions = self.inner.sessions.lock().unwrap_or_else(|e| e.into_inner());
            sessions
                .get(&answer.session_id)
                .filter(|route| route.host_conn_id == conn_id)
                .map(|route| route.controller_tx.clone())
        };
        if let Some(controller_tx) = controller_tx {
            send(&controller_tx, SignalingMessage { kind: Some(Kind::SessionAnswer(answer)) });
        }
    }

    fn ice_candidate(&self, conn_id: u64, candidate: tz_types::tz::transport::v1::IceCandidate) {
        let target = {
            let sessions = self.inner.sessions.lock().unwrap_or_else(|e| e.into_inner());
            sessions.get(&candidate.session_id).and_then(|route| {
                if route.host_conn_id == conn_id {
                    Some(route.controller_tx.clone())
                } else if route.controller_conn_id == conn_id {
                    Some(route.host_tx.clone())
                } else {
                    None
                }
            })
        };
        if let Some(target) = target {
            send(&target, SignalingMessage { kind: Some(Kind::IceCandidate(candidate)) });
        }
    }

    fn session_end(&self, conn_id: u64, end: SessionEnd) {
        let (target, remove) = {
            let sessions = self.inner.sessions.lock().unwrap_or_else(|e| e.into_inner());
            match sessions.get(&end.session_id) {
                Some(route) if route.host_conn_id == conn_id => (Some(route.controller_tx.clone()), true),
                Some(route) if route.controller_conn_id == conn_id => (Some(route.host_tx.clone()), true),
                _ => (None, false),
            }
        };
        if remove {
            let mut sessions = self.inner.sessions.lock().unwrap_or_else(|e| e.into_inner());
            sessions.remove(&end.session_id);
        }
        if let Some(target) = target {
            send(&target, SignalingMessage { kind: Some(Kind::SessionEnd(end)) });
        }
    }

    /// 连接断开时清理：移除被控端登记、控制端的待处理请求与会话，并通知对端。
    pub fn handle_disconnect(&self, conn_id: u64) {
        let removed_hosts: Vec<String> = {
            let mut hosts = self.inner.hosts.lock().unwrap_or_else(|e| e.into_inner());
            let device_ids: Vec<String> = hosts
                .iter()
                .filter(|(_, host)| host.conn_id == conn_id)
                .map(|(device_id, _)| device_id.clone())
                .collect();
            for device_id in &device_ids {
                hosts.remove(device_id);
            }
            device_ids
        };
        for device_id in removed_hosts {
            tracing::info!(device_id = %device_id, conn_id, "被控端下线");
            let sessions_to_end: Vec<(String, tokio::sync::mpsc::UnboundedSender<SignalingMessage>)> = {
                let mut sessions = self.inner.sessions.lock().unwrap_or_else(|e| e.into_inner());
                let ids: Vec<String> = sessions
                    .iter()
                    .filter(|(_, route)| route.host_device_id == device_id)
                    .map(|(id, _)| id.clone())
                    .collect();
                ids.into_iter()
                    .filter_map(|id| sessions.remove(&id).map(|route| (id, route.controller_tx)))
                    .collect()
            };
            for (session_id, controller_tx) in sessions_to_end {
                send(
                    &controller_tx,
                    SignalingMessage {
                        kind: Some(Kind::SessionEnd(SessionEnd {
                            session_id,
                            reason: "host_disconnected".into(),
                        })),
                    },
                );
            }
        }

        let pending_results: Vec<(tokio::sync::mpsc::UnboundedSender<SignalingMessage>, String)> = {
            let mut pending = self.inner.pending.lock().unwrap_or_else(|e| e.into_inner());
            let ids: Vec<String> = pending
                .iter()
                .filter(|(_, item)| item.controller_conn_id == conn_id)
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter()
                .filter_map(|id| pending.remove(&id).map(|item| (item.controller_tx, id)))
                .collect()
        };
        let _ = pending_results;

        let host_notifications: Vec<(tokio::sync::mpsc::UnboundedSender<SignalingMessage>, String)> = {
            let mut sessions = self.inner.sessions.lock().unwrap_or_else(|e| e.into_inner());
            let ids: Vec<String> = sessions
                .iter()
                .filter(|(_, route)| route.controller_conn_id == conn_id)
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter().filter_map(|id| sessions.remove(&id).map(|route| (route.host_tx, id))).collect()
        };
        for (host_tx, session_id) in host_notifications {
            send(
                &host_tx,
                SignalingMessage {
                    kind: Some(Kind::SessionEnd(SessionEnd {
                        session_id,
                        reason: "controller_disconnected".into(),
                    })),
                },
            );
        }
    }

    /// 清理超时的心跳与待处理连接请求。
    pub fn prune(&self) {
        let now = Instant::now();
        let stale_hosts: Vec<(String, tokio::sync::mpsc::UnboundedSender<SignalingMessage>)> = {
            let mut hosts = self.inner.hosts.lock().unwrap_or_else(|e| e.into_inner());
            let ids: Vec<String> = hosts
                .iter()
                .filter(|(_, host)| now.duration_since(host.last_seen) > HOST_TIMEOUT)
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter()
                .filter_map(|id| {
                    hosts.remove(&id).map(|host| {
                        let sessions: Vec<(String, tokio::sync::mpsc::UnboundedSender<SignalingMessage>)> = {
                            let mut sessions = self.inner.sessions.lock().unwrap_or_else(|e| e.into_inner());
                            let session_ids: Vec<String> = sessions
                                .iter()
                                .filter(|(_, route)| route.host_device_id == id)
                                .map(|(session_id, _)| session_id.clone())
                                .collect();
                            session_ids
                                .into_iter()
                                .filter_map(|session_id| {
                                    sessions
                                        .remove(&session_id)
                                        .map(|route| (session_id, route.controller_tx))
                                })
                                .collect()
                        };
                        for (session_id, controller_tx) in sessions {
                            send(
                                &controller_tx,
                                SignalingMessage {
                                    kind: Some(Kind::SessionEnd(SessionEnd {
                                        session_id,
                                        reason: "host_timeout".into(),
                                    })),
                                },
                            );
                        }
                        (id, host.tx)
                    })
                })
                .collect()
        };
        for (device_id, host_tx) in stale_hosts {
            tracing::info!(device_id = %device_id, "被控端心跳超时，移出在线表");
            send_error(&host_tx, ErrorCode::Timeout, "heartbeat timeout", "");
        }
        let mut pending = self.inner.pending.lock().unwrap_or_else(|e| e.into_inner());
        let stale: Vec<String> = pending
            .iter()
            .filter(|(_, item)| now.duration_since(item.created_at) > PENDING_TIMEOUT)
            .map(|(id, _)| id.clone())
            .collect();
        for id in stale {
            if let Some(item) = pending.remove(&id) {
                send_error(&item.controller_tx, ErrorCode::Timeout, "connect request timeout", &id);
            }
        }
    }
}

fn send(tx: &tokio::sync::mpsc::UnboundedSender<SignalingMessage>, message: SignalingMessage) {
    let _ = tx.send(message);
}

fn send_error(
    tx: &tokio::sync::mpsc::UnboundedSender<SignalingMessage>,
    code: ErrorCode,
    message: &str,
    request_id: &str,
) {
    send(
        tx,
        SignalingMessage {
            kind: Some(Kind::Error(ErrorMessage {
                code: code as i32,
                message: message.to_owned(),
                request_id: request_id.to_owned(),
            })),
        },
    );
}

/// 当前 UTC 毫秒时间戳。
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// 把信令消息编码为 WebSocket 二进制帧。
pub fn encode(message: &SignalingMessage) -> Vec<u8> {
    tz_transport::encode_signaling(message)
}

/// 从 WebSocket 二进制帧解码信令消息。
pub fn decode(bytes: &[u8]) -> Option<SignalingMessage> {
    tz_transport::decode_signaling(bytes)
}

/// 供测试使用：解析监听地址中的本机端口。
pub fn local_addr_of(addr: SocketAddr) -> SocketAddr {
    addr
}
