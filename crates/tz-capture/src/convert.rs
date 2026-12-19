//! BGRA/NV12 与 I420 互转、BGRA 缩放。

use crate::frame::{I420Frame, Nv12Frame};
use anyhow::{anyhow, Result};
use dcp::{ColorSpace, ImageFormat, PixelFormat};
use dcv_color_primitives as dcp;

/// 用 dcv-color-primitives 把 BGRA 转成 BT.709 I420。
pub fn bgra_to_i420(bgra: &[u8], width: u32, height: u32, capture_us: u64) -> Result<I420Frame> {
    if width < 2 || height < 2 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return Err(anyhow!("分辨率必须为偶数: {width}x{height}"));
    }
    let expected = width as usize * height as usize * 4;
    if bgra.len() < expected {
        return Err(anyhow!("BGRA 数据不足: {} < {expected}", bgra.len()));
    }
    let (y_len, uv_len) = I420Frame::expected_sizes(width, height);
    let mut y = vec![0u8; y_len];
    let mut u = vec![0u8; uv_len];
    let mut v = vec![0u8; uv_len];
    let src_format =
        ImageFormat { pixel_format: PixelFormat::Bgra, color_space: ColorSpace::Rgb, num_planes: 1 };
    let dst_format =
        ImageFormat { pixel_format: PixelFormat::I420, color_space: ColorSpace::Bt709, num_planes: 3 };
    dcp::convert_image(
        width,
        height,
        &src_format,
        None,
        &[&bgra[..expected]],
        &dst_format,
        None,
        &mut [&mut y, &mut u, &mut v],
    )
    .map_err(|e| anyhow!("BGRA->I420 转换失败: {e:?}"))?;
    Ok(I420Frame::new(width, height, y, u, v, capture_us))
}

/// 用 dcv-color-primitives 把 BT.709 I420 转成 RGBA，供 egui 上传纹理。
pub fn i420_to_rgba(frame: &I420Frame) -> Result<Vec<u8>> {
    let width = frame.width;
    let height = frame.height;
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    let src_format =
        ImageFormat { pixel_format: PixelFormat::I420, color_space: ColorSpace::Bt709, num_planes: 3 };
    let dst_format =
        ImageFormat { pixel_format: PixelFormat::Rgba, color_space: ColorSpace::Rgb, num_planes: 1 };
    dcp::convert_image(
        width,
        height,
        &src_format,
        None,
        &[&frame.y, &frame.u, &frame.v],
        &dst_format,
        None,
        &mut [&mut rgba],
    )
    .map_err(|e| anyhow!("I420->RGBA 转换失败: {e:?}"))?;
    Ok(rgba)
}

/// NV12（Y 平面 + 交织 UV）解交织成 I420。ScreenCaptureKit 输出即为此格式。
pub fn nv12_to_i420(
    y_plane: &[u8],
    uv_plane: &[u8],
    y_stride: usize,
    uv_stride: usize,
    width: u32,
    height: u32,
    capture_us: u64,
) -> Result<I420Frame> {
    if width < 2 || height < 2 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return Err(anyhow!("NV12 分辨率必须为偶数: {width}x{height}"));
    }
    let w = width as usize;
    let h = height as usize;
    if y_plane.len() < y_stride * h || uv_plane.len() < uv_stride * (h / 2) {
        return Err(anyhow!("NV12 平面数据不足"));
    }
    let mut y = vec![0u8; w * h];
    for row in 0..h {
        y[row * w..(row + 1) * w].copy_from_slice(&y_plane[row * y_stride..row * y_stride + w]);
    }
    let cw = w / 2;
    let ch = h / 2;
    let mut u = vec![0u8; cw * ch];
    let mut v = vec![0u8; cw * ch];
    for row in 0..ch {
        let src = &uv_plane[row * uv_stride..row * uv_stride + cw * 2];
        for col in 0..cw {
            u[row * cw + col] = src[col * 2];
            v[row * cw + col] = src[col * 2 + 1];
        }
    }
    Ok(I420Frame::new(width, height, y, u, v, capture_us))
}

/// 把紧凑 NV12 帧拆成 I420；用于仅支持 I420 的软件编码器回退路径。
pub fn nv12_frame_to_i420(frame: &Nv12Frame) -> Result<I420Frame> {
    if !frame.validate() {
        return Err(anyhow!("NV12 帧尺寸或数据长度无效: {}x{}", frame.width, frame.height));
    }
    let width = frame.width as usize;
    let height = frame.height as usize;
    let y_len = width * height;
    nv12_to_i420(
        &frame.data[..y_len],
        &frame.data[y_len..],
        width,
        width,
        frame.width,
        frame.height,
        frame.capture_us,
    )
}

/// 把 BGRA 等比缩放到目标尺寸；尺寸相同直接复制。
pub fn resize_bgra(
    src: &[u8],
    src_width: u32,
    src_height: u32,
    dst_width: u32,
    dst_height: u32,
) -> Result<Vec<u8>> {
    if src_width == dst_width && src_height == dst_height {
        return Ok(src.to_vec());
    }
    use fast_image_resize::images::Image;
    use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
    let src_image = Image::from_vec_u8(src_width, src_height, src.to_vec(), PixelType::U8x4)
        .map_err(|e| anyhow!("创建源图像失败: {e}"))?;
    let mut dst_image = Image::new(dst_width, dst_height, PixelType::U8x4);
    let mut resizer = Resizer::new();
    resizer
        .resize(
            &src_image,
            &mut dst_image,
            &ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear)),
        )
        .map_err(|e| anyhow!("缩放失败: {e}"))?;
    Ok(dst_image.buffer().to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_roundtrip_keeps_dimensions() {
        let (w, h) = (64u32, 48u32);
        let mut bgra = vec![0u8; w as usize * h as usize * 4];
        for index in (0..bgra.len()).step_by(4) {
            bgra[index..index + 4].copy_from_slice(&[40, 120, 220, 255]);
        }
        let frame = bgra_to_i420(&bgra, w, h, 123).unwrap();
        assert!(frame.validate());
        let rgba = i420_to_rgba(&frame).unwrap();
        assert_eq!(rgba.len(), w as usize * h as usize * 4);
    }

    #[test]
    fn nv12_deinterleaves() {
        let (w, h) = (4u32, 2u32);
        let y = vec![1u8; 4 * 2];
        let uv = vec![10u8, 20, 30, 40, 11, 22, 33, 44];
        let frame = nv12_to_i420(&y, &uv, 4, 4, w, h, 0).unwrap();
        assert_eq!(frame.u, vec![10, 30]);
        assert_eq!(frame.v, vec![20, 40]);
    }

    #[test]
    fn nv12_frame_validates_size_and_converts_to_i420() {
        let frame = Nv12Frame::zeroed(4, 4, 9);
        assert!(frame.validate());
        let i420 = nv12_frame_to_i420(&frame).expect("NV12 转 I420 失败");
        assert!(i420.validate());
        assert_eq!(i420.capture_us, 9);
        assert!(!Nv12Frame::new(4, 4, vec![0; 3], 0).validate());
    }
}
