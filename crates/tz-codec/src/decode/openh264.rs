//! OpenH264 软件解码器。

use super::VideoDecoder;
use anyhow::{anyhow, Result};
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use tz_capture::I420Frame;

pub struct OpenH264Decoder {
    inner: Decoder,
}

impl OpenH264Decoder {
    pub fn new() -> Result<Self> {
        let inner = Decoder::new().map_err(|e| anyhow!("创建 OpenH264 解码器失败: {e}"))?;
        Ok(Self { inner })
    }
}

impl VideoDecoder for OpenH264Decoder {
    fn decode(&mut self, annexb: &[u8]) -> Result<Option<I420Frame>> {
        let maybe = self.inner.decode(annexb).map_err(|e| anyhow!("OpenH264 解码失败: {e}"))?;
        let Some(yuv) = maybe else {
            return Ok(None);
        };
        let (w, h) = yuv.dimensions();
        if w < 2 || h < 2 || w % 2 != 0 || h % 2 != 0 {
            return Err(anyhow!("解码输出尺寸异常: {w}x{h}"));
        }
        let (ys, us, vs) = yuv.strides();
        let (y_src, u_src, v_src) = (yuv.y(), yuv.u(), yuv.v());
        let y_len = w * h;
        let cw = w / 2;
        let ch = h / 2;
        let mut y = vec![0u8; y_len];
        let mut u = vec![0u8; cw * ch];
        let mut v = vec![0u8; cw * ch];
        copy_plane(y_src, ys, &mut y, w, h)?;
        copy_plane(u_src, us, &mut u, cw, ch)?;
        copy_plane(v_src, vs, &mut v, cw, ch)?;
        Ok(Some(I420Frame::new(w as u32, h as u32, y, u, v, tz_capture::monotonic_us())))
    }
}

/// 从带 stride 的源平面逐行拷贝紧凑数据。
fn copy_plane(src: &[u8], stride: usize, dst: &mut [u8], width: usize, height: usize) -> Result<()> {
    if stride < width {
        return Err(anyhow!("平面 stride 小于宽度"));
    }
    let needed = stride * height;
    if src.len() < needed || dst.len() < width * height {
        return Err(anyhow!("平面数据长度不足"));
    }
    for row in 0..height {
        dst[row * width..(row + 1) * width].copy_from_slice(&src[row * stride..row * stride + width]);
    }
    Ok(())
}
