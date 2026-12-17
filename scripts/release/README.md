# 发布工程脚本（P10-3）

- `sign-macos.sh`：对 `.app` 进行 Developer ID 运行时签名、公证并装订；需要 `MACOS_SIGNING_IDENTITY`、`APPLE_ID`、`APPLE_TEAM_ID`、`APPLE_APP_PASSWORD`。
- `sign-windows.ps1`：使用 signtool 对 MSI/EXE 做 Authenticode SHA256 签名与时间戳；需要 `WINDOWS_CERTIFICATE` 与 `WINDOWS_CERTIFICATE_PASSWORD`。
- `publish-artifacts.mjs`：把 Tauri 生成的 Windows MSI/NSIS 或 macOS DMG 复制到 `artifacts/desktop/<系统>-<架构>/`，写入 `latest.json`，自动提交并推送到 `origin/main`；Windows 与 macOS 的发布入口都调用它，日常构建无需手工上传。
- 渠道与灰度配置：`deploy/release/channels.json`（internal/beta/stable，beta/stable 为 1%→10%→50%→100%）。
- 崩溃报告：`tz-release` 的 panic hook 默认写入 `TZ_CRASH_DIR`（未设置时为系统临时目录下 `remotefuture-crash/`），只含版本、系统、panic 位置与回溯，不含屏幕截图/键入文本/剪贴板/panic payload。
- 当前没有真实签名证书、Apple 公证服务登录凭据与可用的更新/崩溃上报服务；这些流程无法在本机执行，已记录在 `docs/blockers.md`。
