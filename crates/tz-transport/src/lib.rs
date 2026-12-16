//! WebRTC 封装与 DataChannel 协议：信令/数据消息的 protobuf 编解码与 H.264 协商参数。
//!
//! 信令服务与 `tz-host` 都通过这里编解码 `tz.transport.v1` 消息，避免两处各写一份
//! 媒体协商参数或消息格式。P1 已启用 `control`（可靠有序）与 `input`（低延迟）通道，
//! `file`/`semantic`/`event` 通道在后续阶段接入。

pub mod adaptation;

use prost::Message;
use rtc::peer_connection::configuration::media_engine::MIME_TYPE_H264;
use rtc::rtp_transceiver::rtp_sender::{RTCPFeedback, RTCRtpCodec, RTCRtpCodecParameters};
use tz_types::tz::transport::v1::{DataMessage, SignalingMessage};

/// 方案 6.8/P1-3 规定的 DataChannel 标签。
pub const DATA_CHANNEL_LABELS: [&str; 5] = ["control", "input", "file", "semantic", "event"];

/// 编码信令消息为 WebSocket 二进制帧。
pub fn encode_signaling(message: &SignalingMessage) -> Vec<u8> {
    message.encode_to_vec()
}

/// 解码 WebSocket 二进制帧为信令消息；格式错误返回 `None`。
pub fn decode_signaling(bytes: &[u8]) -> Option<SignalingMessage> {
    SignalingMessage::decode(bytes).ok()
}

/// 编码 DataChannel 消息。
pub fn encode_data(message: &DataMessage) -> Vec<u8> {
    message.encode_to_vec()
}

/// 解码 DataChannel 消息；格式错误返回 `None`。
pub fn decode_data(bytes: &[u8]) -> Option<DataMessage> {
    DataMessage::decode(bytes).ok()
}

/// 被控端与控制端协商的 H.264 参数。
///
/// 浏览器端要求 `level-asymmetry-allowed=1` 且 `packetization-mode=1`；profile 保持
/// constrained baseline，实际编码 profile 由 SPS 决定。Level 3.1 上限约 720p30，
/// 采集目标最高 1080p60，因此声明 Level 4.2（0x2a）。
pub fn h264_codec_parameters() -> RTCRtpCodecParameters {
    let feedback =
        |typ: &str, parameter: &str| RTCPFeedback { typ: typ.to_owned(), parameter: parameter.to_owned() };
    RTCRtpCodecParameters {
        rtp_codec: RTCRtpCodec {
            mime_type: MIME_TYPE_H264.to_owned(),
            clock_rate: 90_000,
            channels: 0,
            sdp_fmtp_line: "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e02a"
                .to_owned(),
            rtcp_feedback: vec![
                feedback("nack", ""),
                feedback("nack", "pli"),
                feedback("goog-remb", ""),
                feedback("transport-cc", ""),
            ],
        },
        payload_type: 102,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tz_types::tz::transport::v1::data_message::Kind as DataKind;
    use tz_types::tz::transport::v1::signaling_message::Kind as SignalKind;
    use tz_types::tz::transport::v1::{ConnectRequest, Ping};

    #[test]
    fn signaling_messages_roundtrip() {
        let message = SignalingMessage {
            kind: Some(SignalKind::ConnectRequest(ConnectRequest {
                request_id: "r1".into(),
                device_id: "123456789".into(),
                access_code: "abc234".into(),
                controller_name: "测试".into(),
                controller_token: String::new(),
            })),
        };
        let decoded = decode_signaling(&encode_signaling(&message)).expect("解码失败");
        assert_eq!(decoded, message);
        assert!(decode_signaling(&[0xff, 0x00]).is_none());
    }

    #[test]
    fn data_messages_roundtrip() {
        let message = DataMessage { kind: Some(DataKind::Ping(Ping { ts_ms: 123 })) };
        assert_eq!(decode_data(&encode_data(&message)), Some(message));
        assert!(decode_data(&[0xff]).is_none());
    }

    #[test]
    fn h264_parameters_match_browser_requirements() {
        let codec = h264_codec_parameters();
        assert_eq!(codec.rtp_codec.mime_type, "video/H264");
        assert!(codec.rtp_codec.sdp_fmtp_line.contains("packetization-mode=1"));
        assert!(codec.rtp_codec.sdp_fmtp_line.contains("level-asymmetry-allowed=1"));
        assert_eq!(codec.payload_type, 102);
        assert_eq!(DATA_CHANNEL_LABELS.len(), 5);
    }
}
