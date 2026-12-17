//! 被控端进程内状态与对外操作接口：信令连接、活动会话槽与事件广播。
//!
//! 桌面端壳与 `tz-host` 可执行程序都通过 [`HostService`] 驱动同一套信令与 WebRTC 会话。

use crate::signaling;
use anyhow::{Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;
use tokio::runtime::Handle;
use tokio::sync::{broadcast, watch};
use tz_types::tz::transport::v1::{IceServer, QualityPreset};

/// 启动被控端所需的配置快照。
#[derive(Clone, Debug)]
pub struct HostOptions {
    /// 9 位数字设备码，用于信令定位。
    pub device_id: String,
    pub host_name: String,
    /// 信令服务 WebSocket 地址，例如 `ws://127.0.0.1:7002/ws`。
    pub signal_url: String,
    /// 访问码；控制端连接时必须提供一致的访问码。
    pub access_code: String,
    pub allow_incoming: bool,
    /// 本机允许后续免访问码重连的控制端令牌摘要。
    pub trusted_controller_token_hashes: Vec<String>,
    pub quality: QualityPreset,
    pub force_software: bool,
    /// 端到端测试使用合成画面与空注入器；生产环境必须为 false。
    pub synthetic: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveSessionSnapshot {
    pub session_id: String,
    pub controller_name: String,
    pub started_ts_ms: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostSnapshot {
    pub device_id: String,
    pub host_name: String,
    pub access_code: String,
    pub signal_url: String,
    pub signal_connected: bool,
    pub signal_error: Option<String>,
    pub allow_incoming: bool,
    /// 当前控制端是否已被本机允许后续免访问码重连。
    pub reconnect_without_verification: bool,
    #[serde(serialize_with = "serialize_quality")]
    pub quality: QualityPreset,
    pub force_software: bool,
    pub emergency_stopped: bool,
    pub active_session: Option<ActiveSessionSnapshot>,
}

fn serialize_quality<S: serde::Serializer>(
    quality: &QualityPreset,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let value = match quality {
        QualityPreset::Smooth => "smooth",
        QualityPreset::Hd => "hd",
        QualityPreset::Original => "original",
        QualityPreset::Auto | QualityPreset::Unspecified => "auto",
    };
    serializer.serialize_str(value)
}

/// 供 UI 订阅的状态变化事件。
#[derive(Clone, Debug)]
pub enum HostEvent {
    StateChanged,
    SessionStarted { session_id: String, controller_name: String },
    SessionEnded { session_id: String, reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SignalState {
    pub connected: bool,
    pub error: Option<String>,
}

pub(crate) struct ActiveSessionSlot {
    pub session_id: String,
    pub controller_name: String,
    /// 本次会话控制端令牌的摘要；旧版控制端未发送令牌时为空，不能加入信任列表。
    pub controller_token_hash: Option<String>,
    pub cancel: watch::Sender<bool>,
    pub created_at: Instant,
    /// 是否已收到该会话的 SDP Offer（未收到前仍是待处理占位）。
    pub started: bool,
}

pub(crate) struct HostShared {
    pub device_id: String,
    pub host_name: String,
    pub synthetic: bool,
    pub force_software: bool,
    pub access_code: RwLock<String>,
    pub allow_incoming: RwLock<bool>,
    trusted_controller_token_hashes: RwLock<HashSet<String>>,
    pub signal_url: RwLock<String>,
    pub quality: RwLock<QualityPreset>,
    pub ice_servers: RwLock<Vec<IceServer>>,
    pub signal_state: Mutex<SignalState>,
    pub active: Mutex<Option<ActiveSessionSlot>>,
    /// 急停后为 true：拒绝新连接，直到本地用户显式复位（重新授权）。
    pub emergency_stopped: AtomicBool,
    pub events: broadcast::Sender<HostEvent>,
    pub shutdown: watch::Sender<bool>,
    /// 中转服务器地址变化时通知信令任务断开旧连接并立即重连。
    pub signal_reload: watch::Sender<()>,
}

impl HostShared {
    pub(crate) fn effective_access_code(&self) -> String {
        self.access_code.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn signal_url(&self) -> String {
        self.signal_url.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn ice_servers(&self) -> Vec<IceServer> {
        self.ice_servers.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn initial_quality(&self) -> QualityPreset {
        *self.quality.read().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn emergency_stopped(&self) -> bool {
        self.emergency_stopped.load(Ordering::SeqCst)
    }

    pub(crate) fn incoming_allowed(&self) -> bool {
        *self.allow_incoming.read().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn is_controller_trusted(&self, controller_token_hash: Option<&str>) -> bool {
        let Some(hash) = controller_token_hash else {
            return false;
        };
        self.trusted_controller_token_hashes.read().unwrap_or_else(|e| e.into_inner()).contains(hash)
    }

    pub(crate) fn publish(&self, event: HostEvent) {
        let _ = self.events.send(event);
    }

    pub(crate) fn set_signal_state(&self, connected: bool, error: Option<String>) {
        let changed = {
            let mut state = self.signal_state.lock().unwrap_or_else(|e| e.into_inner());
            let next = SignalState { connected, error };
            if *state == next {
                false
            } else {
                *state = next;
                true
            }
        };
        if changed {
            self.publish(HostEvent::StateChanged);
        }
    }

    /// 为一次已通过身份校验的连接请求占位；已有会话或待处理请求时返回 None。
    pub(crate) fn reserve_active(
        &self,
        session_id: String,
        controller_name: String,
        controller_token_hash: Option<String>,
    ) -> Option<watch::Receiver<bool>> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if active.is_some() {
            return None;
        }
        let (cancel_tx, cancel_rx) = watch::channel(false);
        *active = Some(ActiveSessionSlot {
            session_id,
            controller_name,
            controller_token_hash,
            cancel: cancel_tx,
            created_at: Instant::now(),
            started: false,
        });
        Some(cancel_rx)
    }

    /// 收到 SessionOffer 后把占位标记为已开始，并返回取消句柄。
    pub(crate) fn start_reserved(&self, session_id: &str) -> Option<(watch::Receiver<bool>, String)> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let slot = active.as_mut()?;
        if slot.session_id != session_id || slot.started {
            return None;
        }
        slot.started = true;
        Some((slot.cancel.subscribe(), slot.controller_name.clone()))
    }

    pub(crate) fn cancel_session(&self, session_id: &str) {
        let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = active.as_ref() {
            if slot.session_id == session_id {
                let _ = slot.cancel.send(true);
            }
        }
    }

    pub(crate) fn cancel_all(&self, reason: &str) {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = active.take() {
            let _ = slot.cancel.send(true);
            self.publish(HostEvent::SessionEnded { session_id: slot.session_id, reason: reason.to_owned() });
        }
    }

    /// 清掉长时间未收到 Offer 的待处理占位，避免被一次失败的连接请求永久占用。
    pub(crate) fn expire_pending(&self) {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = active.as_ref() {
            if !slot.started && slot.created_at.elapsed().as_secs() > 15 {
                if let Some(slot) = active.take() {
                    let _ = slot.cancel.send(true);
                    drop(active);
                    self.publish(HostEvent::SessionEnded {
                        session_id: slot.session_id,
                        reason: "offer_timeout".into(),
                    });
                }
            }
        }
    }

    pub(crate) fn finish_session(&self, session_id: &str, reason: &str) {
        let removed = {
            let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
            if active.as_ref().is_some_and(|slot| slot.session_id == session_id) {
                active.take()
            } else {
                None
            }
        };
        if let Some(slot) = removed {
            self.publish(HostEvent::SessionEnded { session_id: slot.session_id, reason: reason.to_owned() });
        }
    }

    pub(crate) fn snapshot(&self) -> HostSnapshot {
        let signal = self.signal_state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (active, active_controller_token_hash) = {
            let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let snapshot = active.as_ref().map(|slot| ActiveSessionSnapshot {
                session_id: slot.session_id.clone(),
                controller_name: slot.controller_name.clone(),
                started_ts_ms: now_ms(),
            });
            let hash = active.as_ref().and_then(|slot| slot.controller_token_hash.clone());
            (snapshot, hash)
        };
        let reconnect_without_verification =
            self.is_controller_trusted(active_controller_token_hash.as_deref());
        HostSnapshot {
            device_id: self.device_id.clone(),
            host_name: self.host_name.clone(),
            access_code: self.effective_access_code(),
            signal_url: self.signal_url(),
            signal_connected: signal.connected,
            signal_error: signal.error,
            allow_incoming: self.incoming_allowed(),
            reconnect_without_verification,
            quality: self.initial_quality(),
            force_software: self.force_software,
            emergency_stopped: self.emergency_stopped(),
            active_session: active,
        }
    }
}

/// 被控端服务句柄；克隆代价很低，可在多个任务间共享。
#[derive(Clone)]
pub struct HostService {
    shared: Arc<HostShared>,
}

impl HostService {
    /// 在给定的 tokio 运行时上启动信令任务。
    pub fn start(options: HostOptions, runtime: &Handle) -> Result<Self> {
        validate_device_id(&options.device_id).context("设备码必须是 9 位数字")?;
        let (events, _) = broadcast::channel(64);
        let (shutdown, _) = watch::channel(false);
        let (signal_reload, _) = watch::channel(());
        let shared = Arc::new(HostShared {
            device_id: options.device_id,
            host_name: options.host_name,
            synthetic: options.synthetic,
            force_software: options.force_software,
            access_code: RwLock::new(options.access_code),
            allow_incoming: RwLock::new(options.allow_incoming),
            trusted_controller_token_hashes: RwLock::new(normalize_controller_token_hashes(
                options.trusted_controller_token_hashes,
            )),
            signal_url: RwLock::new(options.signal_url),
            quality: RwLock::new(options.quality),
            ice_servers: RwLock::new(Vec::new()),
            signal_state: Mutex::new(SignalState { connected: false, error: None }),
            active: Mutex::new(None),
            emergency_stopped: AtomicBool::new(false),
            events,
            shutdown,
            signal_reload,
        });
        let task_shared = shared.clone();
        runtime.spawn(async move {
            signaling::run(task_shared).await;
        });
        Ok(Self { shared })
    }

    pub fn snapshot(&self) -> HostSnapshot {
        self.shared.snapshot()
    }

    pub fn events(&self) -> broadcast::Receiver<HostEvent> {
        self.shared.events.subscribe()
    }

    pub fn set_quality(&self, quality: QualityPreset) {
        *self.shared.quality.write().unwrap_or_else(|e| e.into_inner()) = quality;
    }

    pub fn set_allow_incoming(&self, allow: bool) {
        *self.shared.allow_incoming.write().unwrap_or_else(|e| e.into_inner()) = allow;
    }

    /// 返回当前活动会话控制端令牌的摘要，供桌面端把该控制端加入或移出信任列表。
    pub fn active_controller_token_hash(&self) -> Option<String> {
        let active = self.shared.active.lock().unwrap_or_else(|e| e.into_inner());
        active.as_ref()?.controller_token_hash.clone()
    }

    /// 用持久化后的完整信任列表替换内存状态；有变化时通知界面刷新。
    pub fn set_trusted_controller_token_hashes(&self, hashes: Vec<String>) {
        let next = normalize_controller_token_hashes(hashes);
        let changed = {
            let mut current =
                self.shared.trusted_controller_token_hashes.write().unwrap_or_else(|e| e.into_inner());
            if *current == next {
                false
            } else {
                *current = next;
                true
            }
        };
        if changed {
            self.shared.publish(HostEvent::StateChanged);
        }
    }

    /// 更新中转服务器地址并立即重连；地址由调用方校验并归一化。
    pub fn set_signal_url(&self, signal_url: String) {
        {
            let mut current = self.shared.signal_url.write().unwrap_or_else(|e| e.into_inner());
            if *current == signal_url {
                return;
            }
            *current = signal_url;
        }
        self.shared.set_signal_state(false, Some("正在连接新的中转服务器".into()));
        self.shared.signal_reload.send_replace(());
    }

    /// 主动结束当前会话。
    pub fn disconnect_active(&self) {
        self.shared.cancel_all("host_stopped");
    }

    /// 急停：立即取消所有会话并进入 STOPPED 状态，必须由本地用户复位后才能再次连接。
    pub fn emergency_stop(&self) {
        self.shared.emergency_stopped.store(true, Ordering::SeqCst);
        self.shared.cancel_all("emergency_stop");
        self.shared.publish(HostEvent::StateChanged);
    }

    /// 本地用户重新授权，解除急停状态。
    pub fn reset_emergency_stop(&self) {
        self.shared.emergency_stopped.store(false, Ordering::SeqCst);
        self.shared.publish(HostEvent::StateChanged);
    }

    pub fn is_emergency_stopped(&self) -> bool {
        self.shared.emergency_stopped()
    }

    /// 停止被控端服务：取消会话并结束信令任务。
    pub fn stop(&self) {
        self.shared.cancel_all("host_stopped");
        let _ = self.shared.shutdown.send(true);
    }
}

fn validate_device_id(device_id: &str) -> Result<()> {
    anyhow::ensure!(
        device_id.len() == 9 && device_id.chars().all(|c| c.is_ascii_digit()),
        "设备码必须是 9 位数字"
    );
    Ok(())
}

/// 将控制端安装级令牌转成不可逆摘要，配置文件中不保存可直接重放的原始令牌。
pub(crate) fn hash_controller_token(token: &str) -> Option<String> {
    if token.trim().is_empty() {
        return None;
    }
    let mut hasher = Sha256::new();
    hasher.update(b"remotefuture.controller-token.v1:");
    hasher.update(token.as_bytes());
    Some(hex::encode(hasher.finalize()))
}

fn normalize_controller_token_hashes(hashes: impl IntoIterator<Item = String>) -> HashSet<String> {
    hashes
        .into_iter()
        .map(|hash| hash.trim().to_ascii_lowercase())
        .filter(|hash| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .collect()
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}
