//! 被控端 WebRTC 会话：视频轨道、control/input DataChannel、输入注入与媒体启动。
//!
//! 会话由信令已鉴权的连接请求触发：收到 SDP Offer 后创建 PeerConnection 并回传 Answer，
//! 等待控制端建立 `control`（可靠有序）与 `input`（低延迟）通道，随后启动采集编码与输入注入。

use crate::adaptive::SharedGcc;
use crate::media::{quality_params, start_media, MediaOptions, MediaSession};
use crate::service::{now_ms, HostShared};
use anyhow::{anyhow, bail, Context, Result};
use bytes::BytesMut;
use rtc::interceptor::Registry;
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::configuration::interceptor_registry::{
    configure_congestion_control, configure_nack, configure_rtcp_reports, CongestionFeedback,
};
use rtc::peer_connection::configuration::media_engine::MediaEngine;
use rtc::peer_connection::configuration::RTCConfigurationBuilder;
use rtc::peer_connection::sdp::RTCSessionDescription;
use rtc::peer_connection::transport::RTCIceServer;
use rtc::rtp_transceiver::rtp_sender::{RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind};
use rtc::rtp_transceiver::PayloadType;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tokio::time::timeout;
use tz_input::null::NullInjector;
use tz_input::{create_injector, InputInjector};
use tz_types::tz::transport::v1::data_message::Kind as DataKind;
use tz_types::tz::transport::v1::signaling_message::Kind as SignalKind;
use tz_types::tz::transport::v1::{
    DataMessage, Pong, QualityPreset, SessionAnswer, SessionEnd, SignalingMessage,
};
use webrtc::data_channel::{DataChannel, DataChannelEvent};
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCIceGatheringState,
    RTCPeerConnectionState,
};
use webrtc::rtp_transceiver::RtpSender;
use webrtc::runtime::default_runtime;

pub(crate) struct SessionRequest {
    pub session_id: String,
    pub controller_name: String,
    pub offer_sdp: String,
    pub cancel: watch::Receiver<bool>,
    pub signal_tx: mpsc::UnboundedSender<SignalingMessage>,
}

#[derive(Clone)]
struct SessionHandler {
    dc_tx: mpsc::UnboundedSender<Arc<dyn DataChannel>>,
    gather_tx: mpsc::UnboundedSender<()>,
    state_tx: mpsc::UnboundedSender<RTCPeerConnectionState>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for SessionHandler {
    async fn on_data_channel(&self, dc: Arc<dyn DataChannel>) {
        let _ = self.dc_tx.send(dc);
    }

    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            let _ = self.gather_tx.send(());
        }
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        tracing::debug!(?state, "被控端 WebRTC 连接状态变化");
        let _ = self.state_tx.send(state);
    }
}

pub(crate) async fn run(shared: Arc<HostShared>, request: SessionRequest) -> Result<()> {
    let session_id = request.session_id.clone();
    let result = run_inner(shared.clone(), request).await;
    let reason = match &result {
        Ok(()) => "ended".to_string(),
        Err(error) => error.to_string(),
    };
    tracing::debug!(%session_id, %reason, "被控端会话结束");
    shared.finish_session(&session_id, &reason);
    shared.publish(crate::service::HostEvent::StateChanged);
    result
}

async fn run_inner(shared: Arc<HostShared>, request: SessionRequest) -> Result<()> {
    let SessionRequest { session_id, controller_name, offer_sdp, mut cancel, signal_tx } = request;

    let (dc_tx, mut dc_rx) = mpsc::unbounded_channel::<Arc<dyn DataChannel>>();
    let (gather_tx, mut gather_rx) = mpsc::unbounded_channel::<()>();
    let (state_tx, mut state_rx) = mpsc::unbounded_channel::<RTCPeerConnectionState>();
    let handler = SessionHandler { dc_tx, gather_tx, state_tx };

    let mut media_engine = MediaEngine::default();
    let video_codec = tz_transport::h264_codec_parameters();
    media_engine.register_codec(video_codec.clone(), RtpCodecKind::Video)?;
    let initial_quality = shared.initial_quality();
    let initial_bitrate = quality_params(initial_quality).1;
    let network = Arc::new(AtomicU64::new(u64::from(initial_bitrate)));
    // 默认拦截器只生成 TWCC 反馈；发送端要额外接入带宽估计、pacer 和 TWCC sender，
    // 否则码率永远停在用户档位的静态上限，弱网时只会堆帧和丢帧。
    let registry = configure_nack(Registry::new(), &mut media_engine);
    let registry = configure_rtcp_reports(registry);
    let registry = configure_congestion_control(
        registry,
        SharedGcc::new(initial_bitrate, Arc::clone(&network)),
        CongestionFeedback::Twcc,
        &mut media_engine,
    )?;
    let ice_servers = shared
        .ice_servers()
        .into_iter()
        .map(|server| RTCIceServer {
            urls: server.urls,
            username: server.username,
            credential: server.credential,
        })
        .collect();
    let config = RTCConfigurationBuilder::new().with_ice_servers(ice_servers).build();
    let runtime = default_runtime().ok_or_else(|| anyhow!("WebRTC 运行时不可用"))?;

    let pc = PeerConnectionBuilder::new()
        .with_configuration(config)
        .with_media_engine(media_engine)
        .with_interceptor_registry(registry)
        .with_handler(Arc::new(handler))
        .with_runtime(runtime)
        .with_udp_addrs(vec!["0.0.0.0:0".to_string()])
        .build()
        .await
        .map_err(|error| anyhow!("创建 WebRTC PeerConnection 失败: {error}"))?;

    let monitor = {
        let shared = shared.clone();
        let session_id = session_id.clone();
        tokio::spawn(async move {
            monitor_connection_state(shared, session_id, &mut state_rx).await;
        })
    };

    let result = async {
        let offer = RTCSessionDescription::offer(offer_sdp).context("控制端 Offer SDP 无效")?;
        pc.set_remote_description(offer).await.map_err(|error| anyhow!("设置远端 Offer 失败: {error}"))?;

        let ssrc = rand::random::<u32>();
        let track = Arc::new(TrackLocalStaticSample::new(
            Instant::now(),
            MediaStreamTrack::new(
                "tz-video-stream".to_owned(),
                "tz-video-track".to_owned(),
                "screen".to_owned(),
                RtpCodecKind::Video,
                vec![RTCRtpEncodingParameters {
                    rtp_coding_parameters: RTCRtpCodingParameters { ssrc: Some(ssrc), ..Default::default() },
                    codec: video_codec.rtp_codec.clone(),
                    ..Default::default()
                }],
            ),
        )?);
        let sender = pc
            .add_track(Arc::clone(&track) as Arc<dyn TrackLocal>)
            .await
            .map_err(|error| anyhow!("添加视频轨道失败: {error}"))?;

        let answer = pc.create_answer(None).await.map_err(|error| anyhow!("创建 Answer 失败: {error}"))?;
        pc.set_local_description(answer).await.map_err(|error| anyhow!("设置本地 Answer 失败: {error}"))?;
        if !wait_gather_complete(&mut gather_rx, &mut cancel).await {
            bail!("会话在 ICE gathering 完成前被取消");
        }
        let local = pc.local_description().await.ok_or_else(|| anyhow!("WebRTC 本地描述缺失"))?;
        let _ = signal_tx.send(SignalingMessage {
            kind: Some(SignalKind::SessionAnswer(SessionAnswer {
                session_id: session_id.clone(),
                sdp: local.sdp,
            })),
        });

        let (control_dc, _input_dc, mut msg_rx, readers) =
            collect_data_channels(&mut dc_rx, &mut cancel).await?;
        tracing::info!(%session_id, controller = %controller_name, "被控端数据通道已就绪");

        let payload_type = negotiated_payload_type(&sender).await?;
        let force_software = shared.force_software;
        let synthetic = shared.synthetic;
        let mut media = start_media(
            track.clone(),
            ssrc,
            payload_type,
            initial_quality,
            network.clone(),
            MediaOptions { synthetic, force_software },
        )
        .await?;
        let mut injector: Box<dyn InputInjector> = if synthetic {
            Box::new(NullInjector::default())
        } else {
            create_injector().context("创建输入注入器失败")?
        };

        let control_result = control_loop(&control_dc, &mut msg_rx, &mut cancel, &media, &mut injector).await;
        injector.release_all();
        media.stop().await;
        for reader in readers {
            reader.abort();
        }
        control_result
    }
    .await;

    monitor.abort();
    let _ = pc.close().await;
    // 无论成功还是失败都让信令服务清理会话路由。
    let _ = signal_tx.send(SignalingMessage {
        kind: Some(SignalKind::SessionEnd(SessionEnd {
            session_id: session_id.clone(),
            reason: match &result {
                Ok(()) => "ended".into(),
                Err(error) => error.to_string(),
            },
        })),
    });
    result
}

async fn monitor_connection_state(
    shared: Arc<HostShared>,
    session_id: String,
    state_rx: &mut mpsc::UnboundedReceiver<RTCPeerConnectionState>,
) {
    while let Some(state) = state_rx.recv().await {
        match state {
            RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed => {
                tracing::info!(%session_id, ?state, "WebRTC 连接失败，结束被控端会话");
                shared.cancel_session(&session_id);
                return;
            }
            RTCPeerConnectionState::Disconnected => {
                let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
                let mut recovered = false;
                loop {
                    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(remaining) => break,
                        next = state_rx.recv() => {
                            match next {
                                Some(RTCPeerConnectionState::Connected) => {
                                    recovered = true;
                                    break;
                                }
                                Some(RTCPeerConnectionState::Failed)
                                | Some(RTCPeerConnectionState::Closed)
                                | None => break,
                                Some(_) => {}
                            }
                        }
                    }
                }
                if !recovered {
                    tracing::info!(%session_id, "WebRTC 断线超过 8 秒，结束被控端会话");
                    shared.cancel_session(&session_id);
                    return;
                }
            }
            _ => {}
        }
    }
}

async fn negotiated_payload_type(sender: &Arc<dyn RtpSender>) -> Result<PayloadType> {
    sender
        .get_parameters()
        .await?
        .rtp_parameters
        .codecs
        .first()
        .map(|codec| codec.payload_type)
        .ok_or_else(|| anyhow!("视频发送器没有协商出编码器"))
}

async fn wait_gather_complete(
    gather_rx: &mut mpsc::UnboundedReceiver<()>,
    cancel: &mut watch::Receiver<bool>,
) -> bool {
    tokio::select! {
        _ = wait_cancel(cancel) => false,
        result = tokio::time::timeout(Duration::from_secs(8), gather_rx.recv()) => {
            if result.is_err() {
                tracing::warn!("等待 ICE gathering 完成超时，使用当前候选发送 Answer");
            }
            true
        }
    }
}

async fn wait_cancel(cancel: &mut watch::Receiver<bool>) {
    if *cancel.borrow() {
        return;
    }
    loop {
        if cancel.changed().await.is_err() {
            return;
        }
        if *cancel.borrow() {
            return;
        }
    }
}

async fn collect_data_channels(
    dc_rx: &mut mpsc::UnboundedReceiver<Arc<dyn DataChannel>>,
    cancel: &mut watch::Receiver<bool>,
) -> Result<(
    Arc<dyn DataChannel>,
    Arc<dyn DataChannel>,
    mpsc::UnboundedReceiver<DataMessage>,
    Vec<tokio::task::JoinHandle<()>>,
)> {
    let (msg_tx, msg_rx) = mpsc::unbounded_channel::<DataMessage>();
    let mut control: Option<Arc<dyn DataChannel>> = None;
    let mut input: Option<Arc<dyn DataChannel>> = None;
    let mut readers = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);

    loop {
        if control.is_some() && input.is_some() {
            break;
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            break;
        }
        let remaining = deadline - now;
        tokio::select! {
            _ = wait_cancel(cancel) => bail!("会话在数据通道打开前被取消"),
            maybe = timeout(remaining, dc_rx.recv()) => {
                match maybe {
                    Ok(Some(dc)) => {
                        let label = dc.label().await.unwrap_or_default();
                        if label == "input" {
                            if input.is_none() {
                                input = Some(dc.clone());
                            }
                        } else if control.is_none() {
                            control = Some(dc.clone());
                        } else if input.is_none() {
                            input = Some(dc.clone());
                        }
                        let reader_dc = dc.clone();
                        let reader_tx = msg_tx.clone();
                        let mut reader_cancel = cancel.clone();
                        readers.push(tokio::spawn(async move {
                            loop {
                                tokio::select! {
                                    _ = wait_cancel(&mut reader_cancel) => break,
                                    event = reader_dc.poll() => {
                                        match event {
                                            Some(DataChannelEvent::OnMessage(message)) => {
                                                if let Some(decoded) =
                                                    tz_transport::decode_data(message.data.as_ref())
                                                {
                                                    let _ = reader_tx.send(decoded);
                                                }
                                            }
                                            Some(DataChannelEvent::OnClose) | None => break,
                                            Some(_) => {}
                                        }
                                    }
                                }
                            }
                        }));
                    }
                    Ok(None) => bail!("数据通道事件流结束"),
                    Err(_) => break,
                }
            }
        }
    }

    let Some(control) = control else {
        bail!("等待 control 数据通道超时");
    };
    let input = input.unwrap_or_else(|| control.clone());
    Ok((control, input, msg_rx, readers))
}

async fn send_dc(dc: &Arc<dyn DataChannel>, message: &DataMessage) -> Result<()> {
    let bytes = tz_transport::encode_data(message);
    dc.send(BytesMut::from(bytes.as_slice()))
        .await
        .map_err(|error| anyhow!("发送 DataChannel 消息失败: {error}"))
}

async fn control_loop(
    control_dc: &Arc<dyn DataChannel>,
    msg_rx: &mut mpsc::UnboundedReceiver<DataMessage>,
    cancel: &mut watch::Receiver<bool>,
    media: &MediaSession,
    injector: &mut Box<dyn InputInjector>,
) -> Result<()> {
    loop {
        tokio::select! {
            _ = wait_cancel(cancel) => return Ok(()),
            message = msg_rx.recv() => {
                let Some(message) = message else { return Ok(()) };
                let Some(kind) = message.kind else { continue };
                match kind {
                    DataKind::Input(event) => {
                        crate::privacy::handle_input_event(&event, injector);
                    }
                    DataKind::Quality(request) => {
                        let preset = QualityPreset::try_from(request.preset)
                            .unwrap_or(QualityPreset::Auto);
                        media.set_quality(preset);
                        tracing::info!(quality = crate::media::quality_label(preset), "控制端切换画质");
                    }
                    DataKind::KeyframeRequest(_) => media.request_keyframe(),
                    DataKind::Ping(ping) => {
                        let reply = DataMessage {
                            kind: Some(DataKind::Pong(Pong {
                                ts_ms: ping.ts_ms,
                                host_ts_ms: now_ms(),
                            })),
                        };
                        if let Err(error) = send_dc(control_dc, &reply).await {
                            tracing::debug!(%error, "回复 Ping 失败");
                            return Ok(());
                        }
                    }
                    DataKind::Clipboard(_) | DataKind::Pong(_) | DataKind::Stats(_) => {}
                }
            }
        }
    }
}
