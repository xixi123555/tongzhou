//! P3-2 Set-of-Marks：在截图上绘制带编号的控件标记（元素边界与数字标签），返回 PNG 字节。
//! 使用 png crate 解码/编码，支持常见 8 位 RGB/RGBA/灰度 PNG；未知格式返回错误。

use sha2::{Digest, Sha256};
use std::io::Cursor;
use tz_types::tz::action::v1::{Element, Observation};

/// Set-of-Marks 渲染错误。
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MarkError {
    #[error("PNG 处理失败: {0}")]
    Png(String),
}

const COLORS: [[u8; 4]; 6] = [
    [255, 64, 64, 255],
    [64, 160, 255, 255],
    [64, 200, 100, 255],
    [255, 170, 40, 255],
    [190, 100, 255, 255],
    [255, 100, 190, 255],
];

const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b010, 0b010, 0b010],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

fn blend(pixel: &mut [u8], color: [u8; 4]) {
    if pixel.len() == 4 {
        let alpha = color[3] as u16;
        for channel in 0..3 {
            let base = pixel[channel] as u16;
            pixel[channel] = ((base * (255 - alpha) + color[channel] as u16 * alpha) / 255) as u8;
        }
        pixel[3] = 255;
    } else {
        pixel[..3].copy_from_slice(&color[..3]);
    }
}

#[allow(clippy::too_many_arguments)]
fn set_pixel(
    data: &mut [u8],
    stride: usize,
    channels: usize,
    width: usize,
    height: usize,
    x: i64,
    y: i64,
    color: [u8; 4],
) {
    if x < 0 || y < 0 || x >= width as i64 || y >= height as i64 {
        return;
    }
    let offset = y as usize * stride + x as usize * channels;
    if offset + channels > data.len() {
        return;
    }
    blend(&mut data[offset..offset + channels], color);
}

#[allow(clippy::too_many_arguments)]
fn draw_rect(
    data: &mut [u8],
    stride: usize,
    channels: usize,
    width: usize,
    height: usize,
    x: i64,
    y: i64,
    w: i64,
    h: i64,
    color: [u8; 4],
) {
    if w <= 0 || h <= 0 {
        return;
    }
    for xx in x..x + w {
        set_pixel(data, stride, channels, width, height, xx, y, color);
        set_pixel(data, stride, channels, width, height, xx, y + h - 1, color);
    }
    for yy in y..y + h {
        set_pixel(data, stride, channels, width, height, x, yy, color);
        set_pixel(data, stride, channels, width, height, x + w - 1, yy, color);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_digits(
    data: &mut [u8],
    stride: usize,
    channels: usize,
    width: usize,
    height: usize,
    x: i64,
    y: i64,
    number: usize,
    color: [u8; 4],
) {
    let text = number.to_string();
    let scale = 2i64;
    let mut cursor = x;
    for ch in text.chars() {
        let Some(digit) = ch.to_digit(10).map(|digit| digit as usize) else { continue };
        for (row, bits) in DIGITS[digit].iter().enumerate() {
            for col in 0..3 {
                if bits & (0b100 >> col) != 0 {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            set_pixel(
                                data,
                                stride,
                                channels,
                                width,
                                height,
                                cursor + col as i64 * scale + dx,
                                y + row as i64 * scale + dy,
                                color,
                            );
                        }
                    }
                }
            }
        }
        cursor += 4 * scale;
    }
}

/// 在 PNG 截图上标注元素编号；返回新的 PNG 字节。
pub fn render_set_of_marks(png_bytes: &[u8], elements: &[Element]) -> Result<Vec<u8>, MarkError> {
    let decoder = png::Decoder::new(Cursor::new(png_bytes));
    let mut reader = decoder.read_info().map_err(|error| MarkError::Png(format!("PNG 解码失败: {error}")))?;
    let mut buffer = vec![0; reader.output_buffer_size().unwrap_or_default()];
    let info =
        reader.next_frame(&mut buffer).map_err(|error| MarkError::Png(format!("PNG 读取失败: {error}")))?;
    let width = info.width as usize;
    let height = info.height as usize;
    let channels = match info.color_type {
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        other => return Err(MarkError::Png(format!("不支持的 PNG 颜色类型: {other:?}"))),
    };
    let stride = info.line_size;
    // 统一为 RGBA 以简化叠加。
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let offset = y * stride + x * channels;
            let pixel = &buffer[offset..offset + channels];
            match info.color_type {
                png::ColorType::Rgb => rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]),
                png::ColorType::Rgba => rgba.extend_from_slice(pixel),
                png::ColorType::Grayscale => rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], 255]),
                png::ColorType::GrayscaleAlpha => {
                    rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]])
                }
                _ => {}
            }
        }
    }
    let draw_stride = width * 4;
    for (index, element) in elements.iter().enumerate() {
        let Some(bounds) = element.bounds.as_ref() else { continue };
        let x = (bounds.x * width as f64).round() as i64;
        let y = (bounds.y * height as f64).round() as i64;
        let w = (bounds.width * width as f64).round() as i64;
        let h = (bounds.height * height as f64).round() as i64;
        let color = COLORS[index % COLORS.len()];
        draw_rect(&mut rgba, draw_stride, 4, width, height, x, y, w, h, color);
        let label_w = 2 + (index + 1).to_string().len() as i64 * 8;
        draw_rect(&mut rgba, draw_stride, 4, width, height, x, y, label_w, 14, color);
        draw_digits(&mut rgba, draw_stride, 4, width, height, x + 2, y + 2, index + 1, [0, 0, 0, 255]);
    }
    let mut output = Vec::new();
    let mut encoder = png::Encoder::new(&mut output, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer =
        encoder.write_header().map_err(|error| MarkError::Png(format!("PNG 编码失败: {error}")))?;
    writer.write_image_data(&rgba).map_err(|error| MarkError::Png(format!("PNG 写入失败: {error}")))?;
    writer.finish().map_err(|error| MarkError::Png(format!("PNG 结束失败: {error}")))?;
    Ok(output)
}

/// 将截图附加到 Observation：优先使用带编号标注的 PNG，失败时回退原图；同时写入 SHA-256。
pub fn attach_annotated_screenshot(observation: &mut Observation, png_bytes: &[u8]) {
    let annotated =
        render_set_of_marks(png_bytes, &observation.elements).unwrap_or_else(|_| png_bytes.to_vec());
    let mut hasher = Sha256::new();
    hasher.update(&annotated);
    observation.screenshot_sha256 = hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    observation.screenshot = annotated;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tz_types::tz::common::v1::Rect;

    fn sample_png() -> Vec<u8> {
        let mut output = Vec::new();
        let mut encoder = png::Encoder::new(&mut output, 120, 80);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("编码失败");
        let data = vec![30u8; 120 * 80 * 3];
        writer.write_image_data(&data).expect("写入失败");
        writer.finish().expect("结束失败");
        output
    }

    #[test]
    fn marks_change_border_pixels_and_keep_png_valid() {
        let png = sample_png();
        let element = Element {
            r#ref: "e1".into(),
            role: "button".into(),
            name: "确定".into(),
            bounds: Some(Rect { x: 0.25, y: 0.25, width: 0.5, height: 0.5 }),
            ..Default::default()
        };
        let marked = render_set_of_marks(&png, &[element]).expect("标注失败");
        let decoder = png::Decoder::new(Cursor::new(&marked));
        let mut reader = decoder.read_info().expect("解码失败");
        let mut buffer = vec![0; reader.output_buffer_size().unwrap_or_default()];
        let info = reader.next_frame(&mut buffer).expect("读取失败");
        assert_eq!(info.width, 120);
        assert_eq!(info.height, 80);
        assert_eq!(info.color_type, png::ColorType::Rgba);
        // 边框在 x=30,y=20 处应被着色。
        let offset = (20 * info.line_size) + 30 * 4;
        assert_ne!(&buffer[offset..offset + 3], &[30, 30, 30], "未绘制边框");
        assert!(render_set_of_marks(b"not png", &[]).is_err());
    }

    #[test]
    fn attach_annotation_sets_screenshot_and_sha256() {
        let png = sample_png();
        let element = Element {
            r#ref: "e1".into(),
            role: "button".into(),
            name: "确定".into(),
            bounds: Some(Rect { x: 0.25, y: 0.25, width: 0.5, height: 0.5 }),
            ..Default::default()
        };
        let mut observation = Observation { elements: vec![element], ..Default::default() };
        attach_annotated_screenshot(&mut observation, &png);
        assert!(observation.screenshot.starts_with(&[0x89, b'P', b'N', b'G']));
        assert_eq!(observation.screenshot_sha256.len(), 64);
        assert_ne!(observation.screenshot, png);
        let mut fallback = Observation::default();
        attach_annotated_screenshot(&mut fallback, b"not png");
        assert_eq!(fallback.screenshot, b"not png");
        assert_eq!(fallback.screenshot_sha256.len(), 64);
    }
}
