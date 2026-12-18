//! Windows 主屏采集：DXGI Desktop Duplication -> 缩放 -> BT.709 I420。

use crate::convert::{bgra_to_i420, resize_bgra};
use crate::frame::{monotonic_us, target_dimensions, I420Frame, ScreenInfo};
use crate::ScreenCapturer;
use anyhow::{anyhow, bail, Context, Result};
use std::time::Duration;
use windows::core::Interface;
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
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
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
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
        self.duplication = Some(duplication);
        self.source_size = (source_width, source_height);
        self.info =
            ScreenInfo { source_width, source_height, target_width, target_height, scale_factor: 1.0 };
        self.bgra.resize(source_width as usize * source_height as usize * 4, 0);
        tracing::info!(
            source_width,
            source_height,
            target_width,
            target_height,
            "DXGI Desktop Duplication 已初始化"
        );
        Ok(())
    }

    /// 将最新桌面帧写入复用的 `self.bgra`。成功返回 `true`，超时或重建时返回 `false`。
    fn capture_bgra(&mut self) -> Result<bool> {
        if self.duplication.is_none() {
            self.recreate_duplication()?;
        }
        let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        let acquire = {
            let Some(duplication) = self.duplication.as_ref() else {
                return Err(anyhow!("DXGI duplication 尚未初始化"));
            };
            unsafe { duplication.AcquireNextFrame(16, &mut frame_info, &mut resource) }
        };
        match acquire {
            Ok(()) => {}
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => {
                // 锁屏、切换桌面或分辨率变化：重建 duplication，下一帧继续。
                tracing::info!("DXGI ACCESS_LOST，重建采集对象");
                self.duplication = None;
                self.staging = None;
                self.recreate_duplication()?;
                return Ok(false);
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

impl ScreenCapturer for WindowsCapturer {
    fn next_frame(&mut self, _timeout: Duration) -> Result<Option<I420Frame>> {
        if !self.capture_bgra()? {
            return Ok(None);
        }
        let capture_us = monotonic_us();
        let source_width = self.source_size.0;
        let source_height = self.source_size.1;
        let target_width = self.info.target_width;
        let target_height = self.info.target_height;
        let frame = if source_width == target_width && source_height == target_height {
            // 1920×1200 等常见桌面分辨率无需缩放，直接转换复用的 BGRA 缓冲，避免整帧 clone。
            bgra_to_i420(&self.bgra, target_width, target_height, capture_us)?
        } else {
            let resized = resize_bgra(&self.bgra, source_width, source_height, target_width, target_height)?;
            bgra_to_i420(&resized, target_width, target_height, capture_us)?
        };
        Ok(Some(frame))
    }

    fn screen_info(&self) -> ScreenInfo {
        self.info
    }
}
