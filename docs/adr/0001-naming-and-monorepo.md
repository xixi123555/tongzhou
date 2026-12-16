# ADR-0001：命名约定与单仓根目录

- 状态：接受
- 背景：实施方案使用代号「同舟（TongZhou）/ TZ」和 `tongzhou/` 根目录；用户指定产品名称为 `remoteFuture`，图标使用工作区的 `emote-desktop-icon-v2.jpg`（工作区实际文件名为 `remote-desktop-icon-v2.jpg`）。
- 候选方案：
  1. 全仓改名为 `rf-*` / `remoteFuture.*` 协议包。与实施方案中的任务卡、协议契约和测试名称不一致，后续核对成本高。
  2. 产品名用 remoteFuture，代码内沿用 TZ 代号与 `tz-*` crate、`tz.*` proto 包。任务卡可直接对齐。
- 决定：采用方案 2。单仓根目录就是当前工作区根目录（等价于实施方案中的 `tongzhou/`）；应用显示名 `remoteFuture`，应用标识 `com.remotefuture.app`；Rust crate 名 `tz-*`，proto 包 `tz.<domain>.v1`，TS 包作用域 `@remotefuture/*`，Python 包 `tz_sdk`。图标使用工作区现有的 `remote-desktop-icon-v2.jpg`。
- 影响：任务卡中的 crate/服务/proto 名称不变；README、应用界面与安装包使用 remoteFuture 品牌；所有品牌图标从该源文件生成。
