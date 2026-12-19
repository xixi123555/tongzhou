//! Windows 主屏采集：DXGI Desktop Duplication -> GPU 缩放/色彩转换到 NV12。

use crate::convert::{bgra_to_i420, nv12_frame_to_i420, resize_bgra};
use crate::frame::{monotonic_us, target_dimensions, CaptureFrame, I420Frame, Nv12Frame, ScreenInfo};
use crate::windows_video::GpuVideoConverter;
use crate::ScreenCapturer;
use anyhow::{anyhow, bail, Context, Result};
use std::time::Duration;
use windows::core::Interface;
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_FLAG, D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
    D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput, IDXGIOutput1, IDXGIOutput5,
    IDXGIOutputDuplication, IDXGIResource, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT,
    DXGI_OUTDUPL_FRAME_INFO,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

pub struct WindowsCapturer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    output: IDXGIOutput,
    duplication: Option<IDXGIOutputDuplication>,
    gpu: Option<GpuVideoConverter>,
    gpu_unavailable: bool,
    staging: Option<ID3D11Texture2D>,
    source_size: (u32, u32),
    info: ScreenInfo,
    bgra: Vec<u8>,
}

// COM 接口内部只在该采集器所属线程里访问，接口本身也标记了 Send。
impl WindowsCapturer {
    pub fn new() -> Result<Self> {
        unsafe {
            // 采集运行在独立线程里，DXGI/D3D11 需要 COM 初始化。
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
        let (adapter, output) = find_primary_output(&factory)?;
        let adapter_base: IDXGIAdapter = adapter.cast()?;
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        let mut level = D3D_FEATURE_LEVEL_11_0;
        unsafe {
            D3D11CreateDevice(
                Some(&adapter_base),
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT.0 | D3D11_CREATE_DEVICE_VIDEO_SUPPORT.0,
                ),
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                Some(&mut level),
                Some(&mut context),
            )
            .context("D3D11CreateDevice 失败")?;
        }
        let device = device.ok_or_else(|| anyhow!("D3D11 设备为空"))?;
        let context = context.ok_or_else(|| anyhow!("D3D11 上下文为空"))?;
        let mut capturer = Self {
            device,
            context,
            output,
            duplication: None,
            gpu: None,
            gpu_unavailable: false,
            staging: None,
            source_size: (0, 0),
            info: ScreenInfo {
                source_width: 0,
                source_height: 0,
                target_width: 0,
                target_height: 0,
                scale_factor: 1.0,
            },
            bgra: Vec::new(),
        };
        capturer.recreate_duplication()?;
        Ok(capturer)
    }

    fn recreate_duplication(&mut self) -> Result<()> {
        self.gpu = None;
        self.staging = None;
        let duplication = unsafe {
            match self.output.cast::<IDXGIOutput5>() {
                Ok(output5) => match output5.DuplicateOutput1(&self.device, 0, &[DXGI_FORMAT_B8G8R8A8_UNORM])
                {
                    Ok(duplication) => duplication,
                    Err(_) => {
                        let output1 = self.output.cast::<IDXGIOutput1>()?;
                        output1.DuplicateOutput(&self.device)?
                    }
                },
                Err(_) => {
                    let output1 = self.output.cast::<IDXGIOutput1>()?;
                    output1.DuplicateOutput(&self.device)?
                }
            }
        };
        let desc = unsafe { self.output.GetDesc()? };
        let RECT { left, top, right, bottom } = desc.DesktopCoordinates;
        let source_width = (right - left).max(1) as u32;
        let source_height = (bottom - top).max(1) as u32;
        let (target_width, target_height) = target_dimensions(source_width, source_height);
        if !self.gpu_unavailable {
            match GpuVideoConverter::new(
                &self.device,
                &self.context,
                (source_width, source_height),
                (target_width, target_height),
            ) {
                Ok(gpu) => {
                    tracing::info!(
                        source_width,
                        source_height,
                        target_width,
                        target_height,
                        "Windows 硬件视频处理已启用（D3D11 VideoProcessor，BGRA→NV12）"
                    );
                    self.gpu = Some(gpu);
                }
                Err(error) => {
                    tracing::warn!(%error, "GPU 视频处理不可用，回退 CPU 缩放/色彩转换");
                    self.gpu_unavailable = true;
                }
            }
        }
        if self.gpu.is_none() {
            let staging_desc = D3D11_TEXTURE2D_DESC {
                Width: source_width,
                Height: source_height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging: Option<ID3D11Texture2D> = None;
            unsafe {
                self.device
                    .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                    .context("创建 DXGI staging 纹理失败")?;
            }
            self.staging = staging;
            self.bgra.resize(source_width as usize * source_height as usize * 4, 0);
        } else {
            self.bgra.clear();
        }
        self.duplication = Some(duplication);
        self.source_size = (source_width, source_height);
        self.info =
            ScreenInfo { source_width, source_height, target_width, target_height, scale_factor: 1.0 };
        tracing::info!(
            source_width,
            source_height,
            target_width,
            target_height,
            "DXGI Desktop Duplication 已初始化"
        );
        Ok(())
    }

    /// 取到一帧仍未释放的桌面纹理。成功时调用方必须先处理纹理，再调用 `ReleaseFrame`。
    fn acquire_frame(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<(ID3D11Texture2D, IDXGIOutputDuplication)>> {
        if self.duplication.is_none() {
            self.recreate_duplication()?;
        }
        let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        let acquire = {
            let Some(duplication) = self.duplication.as_ref() else {
                return Err(anyhow!("DXGI duplication 尚未初始化"));
            };
            let timeout_ms = timeout.as_millis().clamp(1, 100) as u32;
            unsafe { duplication.AcquireNextFrame(timeout_ms, &mut frame_info, &mut resource) }
        };
        match acquire {
            Ok(()) => {}
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => {
                // 锁屏、切换桌面或分辨率变化：重建 duplication，下一帧继续。
                tracing::info!("DXGI ACCESS_LOST，重建采集对象");
                self.duplication = None;
                self.gpu = None;
                self.staging = None;
                self.recreate_duplication()?;
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        }
        let resource = resource.ok_or_else(|| anyhow!("DXGI 返回空帧资源"))?;
        let duplication =
            self.duplication.as_ref().ok_or_else(|| anyhow!("DXGI duplication 尚未初始化"))?.clone();
        let texture: ID3D11Texture2D = match resource.cast() {
            Ok(texture) => texture,
            Err(e) => {
                let _ = unsafe { duplication.ReleaseFrame() };
                return Err(e.into());
            }
        };
        Ok(Some((texture, duplication)))
    }

    /// CPU 回退路径：把桌面帧复制到 staging 再读入复用的 BGRA 缓冲。
    fn capture_bgra(&mut self) -> Result<bool> {
        let Some((texture, duplication)) = self.acquire_frame(Duration::from_millis(16))? else {
            return Ok(false);
        };
        let staging = self.staging.clone().ok_or_else(|| anyhow!("staging 纹理不存在"))?;
        unsafe {
            self.context.CopyResource(&staging, &texture);
        }
        let _ = unsafe { duplication.ReleaseFrame() };

        let context = self.context.clone();
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .context("映射 staging 纹理失败")?;
        }
        let (source_width, source_height) = self.source_size;
        let row_pitch = mapped.RowPitch as usize;
        let row_bytes = source_width as usize * 4;
        if mapped.pData.is_null() || row_pitch < row_bytes {
            unsafe {
                context.Unmap(&staging, 0);
            }
            bail!("DXGI 映射结果无效");
        }
        let source_len =
            row_pitch.checked_mul(source_height as usize).ok_or_else(|| anyhow!("DXGI 图像尺寸溢出"))?;
        let source = unsafe { std::slice::from_raw_parts(mapped.pData as *const u8, source_len) };
        for row in 0..source_height as usize {
            let dst_start = row * row_bytes;
            let src_start = row * row_pitch;
            self.bgra[dst_start..dst_start + row_bytes]
                .copy_from_slice(&source[src_start..src_start + row_bytes]);
        }
        unsafe {
            context.Unmap(&staging, 0);
        }
        Ok(true)
    }

    /// GPU 路径：VideoProcessor 缩放/转换到 NV12，再只读回一块紧凑 NV12。
    fn next_nv12_frame(&mut self, timeout: Duration) -> Result<Option<Nv12Frame>> {
        let Some((texture, duplication)) = self.acquire_frame(timeout)? else {
            return Ok(None);
        };
        let capture_us = monotonic_us();
        let mut frame = Nv12Frame::zeroed(self.info.target_width, self.info.target_height, capture_us);
        let converted = match self.gpu.as_mut() {
            Some(gpu) => gpu.convert(&texture, &mut frame),
            None => Err(anyhow!("GPU 视频处理路径未初始化")),
        };
        let released = unsafe { duplication.ReleaseFrame() };
        if let Err(error) = released {
            tracing::warn!(%error, "释放 DXGI 帧失败");
        }
        if let Err(error) = converted {
            // 转换失败后下次重建时固定走 CPU 路径，避免在未知 GPU 上反复报错。
            tracing::warn!(%error, "GPU 缩放/色彩转换失败，下一次采集回退 CPU");
            self.gpu = None;
            self.gpu_unavailable = true;
            self.duplication = None;
            self.staging = None;
            return Err(error.context("GPU 视频处理失败"));
        }
        Ok(Some(frame))
    }

    /// CPU 回退路径产出的 I420。硬件编码器仍会将其转成 NV12，但功能不受影响。
    fn next_i420_cpu(&mut self, _timeout: Duration) -> Result<Option<I420Frame>> {
        if !self.capture_bgra()? {
            return Ok(None);
        }
        let capture_us = monotonic_us();
        let source_width = self.source_size.0;
        let source_height = self.source_size.1;
        let target_width = self.info.target_width;
        let target_height = self.info.target_height;
        let frame = if source_width == target_width && source_height == target_height {
            bgra_to_i420(&self.bgra, target_width, target_height, capture_us)?
        } else {
            let resized = resize_bgra(&self.bgra, source_width, source_height, target_width, target_height)?;
            bgra_to_i420(&resized, target_width, target_height, capture_us)?
        };
        Ok(Some(frame))
    }
}

fn find_primary_output(factory: &IDXGIFactory1) -> Result<(IDXGIAdapter1, IDXGIOutput)> {
    let mut fallback: Option<(IDXGIAdapter1, IDXGIOutput)> = None;
    unsafe {
        for adapter_index in 0..16u32 {
            let Ok(adapter) = factory.EnumAdapters1(adapter_index) else { break };
            for output_index in 0..8u32 {
                let Ok(output) = adapter.EnumOutputs(output_index) else { break };
                let desc = output.GetDesc()?;
                if !desc.AttachedToDesktop.as_bool() {
                    continue;
                }
                let RECT { left, top, right, bottom } = desc.DesktopCoordinates;
                if left <= 0 && top <= 0 && right > 0 && bottom > 0 {
                    return Ok((adapter, output));
                }
                if fallback.is_none() {
                    fallback = Some((adapter.clone(), output));
                }
            }
        }
    }
    fallback.ok_or_else(|| anyhow!("未找到已连接的显示输出"))
}

/// 只通过 DXGI 枚举读取主屏尺寸和目标尺寸，不创建 D3D11 视频设备。
///
/// Windows 上必须先激活硬件编码 MFT，再创建带 VIDEO_SUPPORT 的 D3D11 设备；
/// 在同一进程里先创建视频设备会让 Intel 编码 MFT 的 `ActivateObject` 返回
/// `E_UNEXPECTED`。媒体线程用这里拿到的尺寸先建编码器，再建采集器。
pub fn primary_screen_info() -> Result<ScreenInfo> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
    let (_adapter, output) = find_primary_output(&factory)?;
    let desc = unsafe { output.GetDesc()? };
    let RECT { left, top, right, bottom } = desc.DesktopCoordinates;
    let source_width = (right - left).max(1) as u32;
    let source_height = (bottom - top).max(1) as u32;
    let (target_width, target_height) = target_dimensions(source_width, source_height);
    Ok(ScreenInfo { source_width, source_height, target_width, target_height, scale_factor: 1.0 })
}

impl ScreenCapturer for WindowsCapturer {
    fn next_frame(&mut self, timeout: Duration) -> Result<Option<I420Frame>> {
        Ok(match self.next_capture_frame(timeout)? {
            None => None,
            Some(CaptureFrame::I420(frame)) => Some(frame),
            Some(CaptureFrame::Nv12(frame)) => Some(nv12_frame_to_i420(&frame)?),
        })
    }

    fn next_capture_frame(&mut self, timeout: Duration) -> Result<Option<CaptureFrame>> {
        if self.gpu.is_some() {
            Ok(self.next_nv12_frame(timeout)?.map(CaptureFrame::Nv12))
        } else {
            Ok(self.next_i420_cpu(timeout)?.map(CaptureFrame::I420))
        }
    }

    fn screen_info(&self) -> ScreenInfo {
        self.info
    }
}
