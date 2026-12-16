# ADR-0002：本地验证平台以 macOS 为先，Windows 仍为生产主目标

- 状态：接受
- 背景：实施方案要求被控端优先 Windows，测试基线为 Windows 11。当前开发机为 macOS（Apple Silicon），没有 Windows 虚拟机与 Docker 守护进程可用。任务卡的完成判定需要在当前机器上尽可能实测。
- 候选方案：
  1. 严格只做 Windows，所有依赖平台的能力都停在未验证状态，阻塞整个 P0/P1。
  2. 跨平台设计、按平台 feature 切分；本机优先打通 macOS 端到端链路并实测，Windows 实现保持同一接口并纳入 CI 与后续真机/VM 验证。
- 决定：采用方案 2。被控端平台能力统一放在 `tz-capture` / `tz-input` / `tz-perception` 的 `cfg` 模块中；本机以 macOS 路径跑通端到端验证，Windows 路径按实施方案保留并持续编译检查（`x86_64-pc-windows-gnu` target 目前可用，MSVC 专属依赖以 CI 的 windows-latest 为准）。
- 影响：P1 的完成判定若必须 Windows 真机/虚拟机，则用 macOS 实测结果先证明同一链路，并在 `docs/blockers.md` 记录 Windows 真机项待验证；不得因此修改验收目标值。
