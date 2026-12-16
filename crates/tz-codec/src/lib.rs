//! 视频编码与解码：H.264（必须），硬件优先并自动降级到 OpenH264 软件编解码。
//!
//! 编码器输出 Annex-B 字节流（IDR 前带 SPS/PPS），解码器接受同格式输入。

pub mod decode;
pub mod encode;

pub use decode::{create_decoder, VideoDecoder};
pub use encode::{create_encoder, EncoderSettings, VideoEncoder};
pub use tz_capture::{target_dimensions, EncodedFrame, I420Frame, ScreenInfo};
