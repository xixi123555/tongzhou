# remoteFuture 同网络远程体验优化与量化对齐（2026-12-18）

## 结论

同一台 Windows 被控机、同一个 1920×1200 固定测试画面、同一 Mac 控制端、同一局域网条件下：

| 方案（被控端） | 条件 | 录屏可见 fps | 变化间隔 p50 / p95 | HUD 分辨率 |
| --- | --- | ---: | ---: | --- |
| remoteFuture 旧版（76e1ac0，Windows release） | 远程窗口置前 | **1.59** | 640 / 898 ms | 1728×1080 |
| UU 4.50 | 远程窗口置前 | **22.30** | 35 / 108 ms | UU 客户端 |
| remoteFuture 优化版（本次 Windows `tz-host` release） | 远程窗口置前，硬件 H.264 | **37.73** | 25 / 41.7 ms | **1920×1200** |

- 优化版相对旧版为 **23.7×**（37.73 / 1.59）；相对 UU 为 **1.69×**（37.73 / 22.30，注意两者不是同一分辨率与实现，仅作体验对齐）。
- 旧版“仅连接、窗口不置前”为 1.06 fps，UU 同条件为 22.45 fps；“原画”档旧版也只有 1.50 fps，说明旧版瓶颈不是档位码率。
- 新版本记录到窗口录屏全段（0–14.0s）35.33 fps；剔除连接起步与画面收尾后的稳态窗口（1–12s，11.0s，415 个像素变化帧）为 37.73 fps。UU 基线的 22.30 fps 采样窗口为 10.49s（3.0–13.49s），其变化帧数为 234。
- 固定测试画面由 Windows 本机绘制约 62.5–63.2 fps，因此测到的是远程链路的交付能力，不是画面源本身的上限。

## 新版本客户端侧统计（同一次新链路验证）

- headed Chrome 记录 14 秒：`inbound-rtp` 平均 40.36 fps（36–52），解码 518 帧、接收 518 帧、丢包 0、丢帧 0；1920×1200，平均约 5.53 Mbps；`requestVideoFrameCallback` 38.43 fps（p50 25ms / p95 34.6ms）。独立录屏的稳态可见 fps 为 37.73。
- 同参数无头 Chrome 记录 14 秒：`inbound-rtp` 平均 39.21 fps（37–41），接收 510、解码 508、丢包 0、丢帧 0；1920×1200，约 5.37 Mbps；jitter 9–15ms；HUD 延迟中位数 19ms（14 个样本）。
- 码流编码信息：`video/H264`, profile-level-id `42e01f`, 1920×1200。被控端日志：最终版本 3 次会话均输出 `使用 Media Foundation 硬件编码` / `已创建 Media Foundation 硬件编码器`，没有出现旧的 `编码视频帧失败` 反复兜底。
- 主机探针（活跃窗口 6 个 500ms 样本，实际 WMI 查询间隔约 1.5s）：`tz-host-msvc` CPU 平均 3.85% 总核数（峰值 5.75%）；GPU 引擎计数器 `3D` 平均 8.4% / 峰值 11%，`VideoDecode` 平均 19.4% / 峰值 32%。Windows GPU 计数器只暴露这两个名字，这里只按实际计数器记录；硬件编码器由 `MFTEnumEx(MFT_ENUM_FLAG_HARDWARE)` 选中并由 MF 日志确认。旧版基线约 6.5% 总 CPU、无视频 GPU 引擎活动。
- 两份客户端统计原始 JSON、录屏像素分析 JSON、主机探针 JSON 全部位于本目录。原始 `.mov`（约 219MB）留本机，已通过 `.gitignore` 排除，不纳入提交。

## 基线文件（同一目录上一级）

- `../20261218-baseline/both_rf_front_active.json`：旧版 remoteFuture 置前，1.59 fps（23 变化帧 / 14.468s）。
- `../20261218-baseline/both_uu_active.json`：UU 4.50 置前，22.30 fps（234 变化帧 / 10.492s）。
- `../20261218-baseline/rf_only.json` / `uu_only_active.json`：仅连接对照，1.06 / 22.45 fps。

## 时延与流畅度

- 旧版 remoteFuture 的 HUD RTT 采样为 7–109ms，旧版变化间隔 p50 为 640ms；优化版 HUD 延迟中位数约 18–19ms，变化间隔 p50 25ms、p95 41.7ms。
- 新版本同屏 1920×1200 原始像素直接输出，不再从 1728×1080 放大；静态小字/彩字/细线在 pattern 中保留在原尺寸。H.264 码流由硬件编码器输出，接收端丢帧/丢包为 0。
- 码率按 TWCC + GCC 的带宽估计自适应、每 250ms 更新一次；档位为 流畅 30fps/3Mbps、高清 60fps/10Mbps、原画 60fps/20Mbps、自动 60fps/8Mbps。

## 本次改动与根因对应

1. **Windows Media Foundation 硬件 H.264**（`crates/tz-codec/src/encode/mf.rs`）：枚举硬件 MFT、I420→NV12、CFR/low-latency、强制关键帧、码率动态调整；失败自动回退 OpenH264。记录了两个 Intel HMFT 的关键细节：必须先 `BeginGetEvent` 再 `MFT_MESSAGE_NOTIFY_BEGIN_STREAMING`（且用 `IMFAsyncCallback` 事件回调，而不是同步 `GetEvent` 轮询）；首帧输出前必须处理 `MF_E_TRANSFORM_STREAM_CHANGE`、重设输出类型并从新类型提取 SPS/PPS，等待下一个 `HaveOutput` 后再 `ProcessOutput`。
2. **同一网络链路带宽估计与自适应**（`crates/tz-host/src/adaptive.rs`、`session.rs`、`media.rs`）：自定义拦截器注册表接入 TWCC + GCC，把估计值共享给媒体线程；按估计值调整编码码率与低带宽下的 fps。
3. **旧版丢帧/时间戳链路的修复**（`media.rs`）：6 帧 FIFO 改为最新帧单槽；保持采集时间用于 duration/RTP 时间戳；去掉“每次丢帧强制 IDR”的拥塞反馈环；保留 2s 周期 IDR；修复 60fps 节流时把下一帧当成等待而丢弃的 bug（此前约 30fps 封顶）。
4. **采集端全分辨率与拷贝开销**（`tz-capture/src/frame.rs`、`windows.rs`）：短边上限 1080→1200，1920×1200 原样输出；复用 BGRA 缓冲并直接借用到 I420，避免每帧整帧 clone。
5. **可见信息**：前端 HUD 增加 bitrate（`apps/client/src/pages/SessionPage.tsx` 与中英文 i18n）。
6. 基准工具：`bench/remote-experience/{pattern.ps1,host_probe.ps1,analyze_video.swift}`；修复了 `analyze_video.swift` 上次统计 JSON 的引号与最大间隔优先级问题，并按原窗口重生成了基线 JSON，所有 `*.json` 现在可被 `json.load` 解析。

## 复现口径

- 主机：BGXJ，Windows 11，i5-13420H（8C12T），Intel UHD，1920×1200。
- 控制端：Mac en0 192.168.1.204，网关 192.168.1.1；Chrome 录屏窗口与 baseline 同一台机器。
- 被控端本次为工作区源码 cross-build 的 MSVC release `tz-host`（设备码临时测试实例，使用同一 Windows 目标机与同一局域网），不是已发布的桌面安装包。
- 可见 fps = `analyze_video.swift` 统计像素变化帧 / 稳态时间窗口。基线窗口见各 JSON 的 `steady_from_sec` / `steady_to_sec`；新版稳态为 1.0–12.0s，全段为 0–14.012s。
- 命令示例：

```bash
swiftc bench/remote-experience/analyze_video.swift -o /tmp/analyze_video
/tmp/analyze_video new.mov --from 1 --to 12
/tmp/analyze_video new.mov
```

## 验证

- `cargo fmt --all`（通过）。
- `cargo test -p tz-host -p tz-capture -p tz-codec --lib` 与 `cargo test --workspace`（通过）。
- `cargo clippy --workspace --all-targets -- -D warnings`（通过）。
- `pnpm lint`、`pnpm typecheck`（通过）。
- Windows 目标另做 `cargo xwin clippy -p tz-codec -p tz-capture -p tz-host --target x86_64-pc-windows-msvc --all-targets -- -D warnings`（通过）。
- 真实 Windows 11 上以 MSVC release 成功建立 1920×1200 硬件编码 WebRTC，录制/统计见上。

## 已知边界

- 新链接数字来自 **Web 控制端 + 独立 Windows `tz-host`** 的同网络实测；尚未用新的 Windows 安装包重复 UI 全流程。
- UU 的内部编码/码率不可观测，这里只对比同画面、同网络、同控制端的可见 fps 与变化间隔，不推断 UU 的内部实现。
- 新版本的硬件路径先尝试 Media Foundation；如果某台机器没有可用的硬件 MFT 或初始化失败，会记录原因并回退 OpenH264（安全兜底，性能不等同于硬件路径）。
