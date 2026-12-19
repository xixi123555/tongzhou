//! Windows D3D11 VideoProcessor 路径：在 GPU 内完成 BGRA→NV12 缩放与色彩转换。

use anyhow::{anyhow, bail, Context, Result};
use std::mem::ManuallyDrop;
use std::ptr;
use windows::core::Interface;
use windows::Win32::Foundation::{BOOL, RECT, TRUE};
use windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};

use crate::frame::Nv12Frame;

/// 把采集到的 BGRA 桌面纹理缩放到目标尺寸，并以 BT.709 有限范围 NV12 输出。
pub(super) struct GpuVideoConverter {
    video_device: ID3D11VideoDevice,
    video_context: ID3D11VideoContext,
    device_context: ID3D11DeviceContext,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    output_view: ID3D11VideoProcessorOutputView,
    output: ID3D11Texture2D,
    staging: ID3D11Texture2D,
    width: u32,
    height: u32,
}

impl GpuVideoConverter {
    pub fn new(
        device: &ID3D11Device,
        device_context: &ID3D11DeviceContext,
        source_size: (u32, u32),
        target_size: (u32, u32),
    ) -> Result<Self> {
        let (source_width, source_height) = source_size;
        let (width, height) = target_size;
        if source_width < 2
            || source_height < 2
            || width < 2
            || height < 2
            || !width.is_multiple_of(2)
            || !height.is_multiple_of(2)
        {
            bail!("视频处理器尺寸无效: {source_width}x{source_height} -> {width}x{height}");
        }
        unsafe {
            let video_device: ID3D11VideoDevice =
                device.cast().context("D3D11 设备不支持视频处理（请确认已启用 VIDEO_SUPPORT）")?;
            let video_context: ID3D11VideoContext =
                device_context.cast().context("D3D11 设备上下文不支持视频处理")?;

            let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
                InputWidth: source_width,
                InputHeight: source_height,
                OutputFrameRate: DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
                OutputWidth: width,
                OutputHeight: height,
                Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
            };
            let enumerator =
                video_device.CreateVideoProcessorEnumerator(&content).context("创建视频处理器枚举器失败")?;
            let input_caps = enumerator
                .CheckVideoProcessorFormat(DXGI_FORMAT_B8G8R8A8_UNORM)
                .context("查询 BGRA 输入能力失败")?;
            let output_caps =
                enumerator.CheckVideoProcessorFormat(DXGI_FORMAT_NV12).context("查询 NV12 输出能力失败")?;
            if input_caps & D3D11_VIDEO_PROCESSOR_FORMAT_SUPPORT_INPUT.0 as u32 == 0 {
                bail!("GPU 视频处理器不支持 BGRA 输入");
            }
            if output_caps & D3D11_VIDEO_PROCESSOR_FORMAT_SUPPORT_OUTPUT.0 as u32 == 0 {
                bail!("GPU 视频处理器不支持 NV12 输出");
            }
            let processor =
                video_device.CreateVideoProcessor(&enumerator, 0).context("创建 GPU 视频处理器失败")?;

            let source_rect =
                RECT { left: 0, top: 0, right: source_width as i32, bottom: source_height as i32 };
            let target_rect = RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 };
            video_context.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            video_context.VideoProcessorSetStreamSourceRect(
                &processor,
                0,
                TRUE,
                Some(ptr::from_ref(&source_rect)),
            );
            video_context.VideoProcessorSetStreamDestRect(
                &processor,
                0,
                TRUE,
                Some(ptr::from_ref(&target_rect)),
            );
            video_context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);

            // D3D11_VIDEO_PROCESSOR_COLOR_SPACE 的位域：Usage(0)、RGB_Range(1=limited)、
            // YCbCr_Matrix(2=BT.709)、YCbCr_xvYCC(3)、Nominal_Range(bits 4..5)。
            // 输入是完整范围 BGRA，输出固定为 BT.709、16–235，和 H.264 编码器预期一致。
            let input_space = D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 1 << 2 };
            let output_space = D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: (1 << 2) | (1 << 4) };
            video_context.VideoProcessorSetStreamColorSpace(&processor, 0, &input_space);
            video_context.VideoProcessorSetOutputColorSpace(&processor, &output_space);

            let output_desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_NV12,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut output: Option<ID3D11Texture2D> = None;
            device
                .CreateTexture2D(&output_desc, None, Some(&mut output))
                .context("创建 NV12 GPU 输出纹理失败")?;
            let output = output.ok_or_else(|| anyhow!("NV12 GPU 输出纹理为空"))?;

            let output_desc_for_view = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                },
            };
            let mut output_view: Option<ID3D11VideoProcessorOutputView> = None;
            video_device
                .CreateVideoProcessorOutputView(
                    &output,
                    &enumerator,
                    &output_desc_for_view,
                    Some(&mut output_view),
                )
                .context("创建 GPU 视频处理器输出视图失败")?;
            let output_view = output_view.ok_or_else(|| anyhow!("GPU 视频处理器输出视图为空"))?;

            let staging_desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_NV12,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging: Option<ID3D11Texture2D> = None;
            device
                .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                .context("创建 NV12 staging 纹理失败")?;
            let staging = staging.ok_or_else(|| anyhow!("NV12 staging 纹理为空"))?;

            Ok(Self {
                video_device,
                video_context,
                device_context: device_context.clone(),
                enumerator,
                processor,
                output_view,
                output,
                staging,
                width,
                height,
            })
        }
    }

    /// 把一帧 BGRA 纹理转换到 `frame`。调用方仍持有 DXGI 帧，返回后再 ReleaseFrame。
    pub fn convert(&mut self, source: &ID3D11Texture2D, frame: &mut Nv12Frame) -> Result<()> {
        if frame.width != self.width || frame.height != self.height || !frame.validate() {
            bail!(
                "GPU 视频处理器收到无效目标帧: {}x{}，期望 {}x{}",
                frame.width,
                frame.height,
                self.width,
                self.height
            );
        }
        unsafe {
            let input_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 },
                },
            };
            let mut input_view: Option<ID3D11VideoProcessorInputView> = None;
            self.video_device
                .CreateVideoProcessorInputView(source, &self.enumerator, &input_desc, Some(&mut input_view))
                .context("创建 GPU 视频处理器输入视图失败")?;
            let input_view = input_view.ok_or_else(|| anyhow!("GPU 视频处理器输入视图为空"))?;
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: BOOL(1),
                pInputSurface: ManuallyDrop::new(Some(input_view)),
                ..D3D11_VIDEO_PROCESSOR_STREAM::default()
            };
            let blt = self.video_context.VideoProcessorBlt(
                &self.processor,
                &self.output_view,
                0,
                std::slice::from_ref(&stream),
            );
            // D3D11_VIDEO_PROCESSOR_STREAM 用 ManuallyDrop 保存输入视图，必须主动释放 COM 引用。
            ManuallyDrop::drop(&mut stream.pInputSurface);
            blt.context("GPU 视频处理器缩放/色彩转换失败")?;

            self.device_context.CopyResource(&self.staging, &self.output);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.device_context
                .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .context("映射 NV12 staging 纹理失败")?;
            let copy_result = (|| -> Result<()> {
                let row_pitch = mapped.RowPitch as usize;
                let width = self.width as usize;
                let height = self.height as usize;
                if mapped.pData.is_null() || row_pitch < width {
                    bail!("NV12 staging 映射无效: pitch={row_pitch}, width={width}");
                }
                let y_len = width.checked_mul(height).ok_or_else(|| anyhow!("图像尺寸溢出"))?;
                if frame.data.len() < y_len + y_len / 2 {
                    bail!("NV12 输出缓冲不足");
                }
                let base = mapped.pData as *const u8;
                for row in 0..height {
                    ptr::copy_nonoverlapping(
                        base.add(row * row_pitch),
                        frame.data.as_mut_ptr().add(row * width),
                        width,
                    );
                }
                // D3D11 的 NV12 只有一个子资源：UV 平面跟在 Y 平面后，行距仍是 RowPitch。
                let chroma_base = base.add(row_pitch * height);
                let chroma_dst = frame.data.as_mut_ptr().add(y_len);
                for row in 0..height / 2 {
                    ptr::copy_nonoverlapping(
                        chroma_base.add(row * row_pitch),
                        chroma_dst.add(row * width),
                        width,
                    );
                }
                Ok(())
            })();
            self.device_context.Unmap(&self.staging, 0);
            copy_result
        }
    }
}
