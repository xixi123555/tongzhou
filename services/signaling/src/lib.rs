//! 信令服务：WebSocket 设备登记、连接请求路由、WebRTC SDP/ICE 转发与 TURN 凭证签发。
//!
//! 信令帧为 protobuf 编码的 `tz.transport.v1.SignalingMessage` 二进制 WebSocket 消息。

pub mod hub;
pub mod turn;

use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use hub::{decode, encode, Hub};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
pub use turn::TurnConfig;
use tz_types::tz::transport::v1::IceServer;

/// 服务名，用于日志、指标与 trace。
pub const SERVICE_NAME: &str = "signaling";

/// 信令服务启动配置。
#[derive(Clone, Debug, Default)]
pub struct SignalingConfig {
    pub ice_servers: Vec<IceServer>,
    pub turn: Option<TurnConfig>,
}

/// 启动后的服务句柄。
pub struct ServerHandle {
    pub addr: SocketAddr,
    shutdown: watch::Sender<bool>,
    join: JoinHandle<()>,
}

impl ServerHandle {
    /// 请求优雅关闭。
    pub fn shutdown(&self) {
        let _ = self.shutdown.send(true);
    }

    /// 等待服务任务结束。
    pub async fn wait(self) {
        let _ = self.join.await;
    }
}

/// 绑定地址并启动信令服务（后台任务）。
pub async fn bind(addr: SocketAddr, config: SignalingConfig) -> anyhow::Result<ServerHandle> {
    let listener = TcpListener::bind(addr).await?;
    let local_addr = listener.local_addr()?;
    let hub = Hub::new(config.ice_servers, config.turn);
    let app = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/ws", get(ws_handler))
        .with_state(hub.clone());

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let mut serve_shutdown = shutdown_rx.clone();
    let mut prune_shutdown = shutdown_rx;

    let prune_hub = hub.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(5));
        loop {
            tokio::select! {
                _ = interval.tick() => prune_hub.prune(),
                changed = prune_shutdown.changed() => {
                    if changed.is_err() || *prune_shutdown.borrow() {
                        break;
                    }
                }
            }
        }
    });

    let join = tokio::spawn(async move {
        let server = axum::serve(listener, app).with_graceful_shutdown(async move {
            let _ = serve_shutdown.changed().await;
        });
        if let Err(error) = server.await {
            tracing::error!(%error, "信令服务退出");
        }
    });

    Ok(ServerHandle { addr: local_addr, shutdown: shutdown_tx, join })
}

async fn ws_handler(ws: WebSocketUpgrade, State(hub): State<Hub>) -> Response {
    ws.on_upgrade(move |socket| handle_socket(socket, hub))
}

async fn handle_socket(socket: WebSocket, hub: Hub) {
    let conn_id = hub.next_conn_id();
    let (mut sink, mut stream) = socket.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel();
    let writer = tokio::spawn(async move {
        while let Some(message) = out_rx.recv().await {
            let frame = WsMessage::Binary(encode(&message).into());
            if sink.send(frame).await.is_err() {
                break;
            }
        }
    });

    while let Some(frame) = stream.next().await {
        match frame {
            Ok(WsMessage::Binary(bytes)) => {
                if let Some(message) = decode(bytes.as_ref()) {
                    hub.handle_message(conn_id, &out_tx, message);
                } else {
                    tracing::debug!(conn_id, "收到无法解码的信令帧");
                }
            }
            Ok(WsMessage::Close(_)) => break,
            Ok(_) => {}
            Err(error) => {
                tracing::debug!(conn_id, %error, "信令连接读取失败");
                break;
            }
        }
    }
    hub.handle_disconnect(conn_id);
    drop(out_tx);
    writer.abort();
}
