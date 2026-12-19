---
name: desktop-version-bump
description: remoteFuture 桌面端构建、打包与发布前的版本判定和升级入口。按改动影响把产品版本按 patch（1.0.1）/ minor（1.1.0）/ major（2.0.0）升级，同步 Cargo、Tauri 与 npm 清单，并在构建、发布前校验版本确实已升级。
whenToUse: 准备构建、打包或发布 remoteFuture 桌面端（remotefuture-release 的 desktop / all，或任何 tauri build）时；需要判断下一次桌面端产品版本号、升级版本，或核对当前版本与已归档桌面版本时。仅发布服务端时不需要使用。
---

# 桌面端版本升级

## 硬性规则

- 每次桌面端打包构建或发布前先完成本技能的版本判定；没有判定、没有按规则升版时，不得执行 `remotefuture-release desktop`、`remotefuture-release all` 或直接的 `tauri build`。只发布服务端不升桌面版本。
- 产品版本固定为 `主.次.修订` 三段数字，每次只升一段并清零低位：`1.0.0 → 1.0.1`、`1.0.0 → 1.1.0`、`1.0.0 → 2.0.0`。不要跳级（除非用户明确指定版本）。
- 以「上一次已归档桌面版本之后，本次准备交付的全部改动」为判定范围，包含未提交改动；不要只看最后一条 commit，也不要按改动行数判断。多处改动取影响级别最高的一项。
- 一批改动只对应一次升版。已经为本次待发布版本升过级、仅重跑构建或修构建问题时，保持当前版本；跨平台发布同一版本时也不在第二个平台重复升版。
- 版本号统一用本技能的脚本修改，不手改散落的清单。不要改 `packages/ui/tokens.json` 里的设计令牌版本、第三方依赖版本或工具自身版本。

## 判定升多少

| 级别 | 适用情况 | 示例 | 版本变化 |
| --- | --- | --- | --- |
| `major` | 很大的改动：整个应用外观或交互大改、核心能力重构、新增其他核心模块、破坏兼容 | 全站视觉与导航重做、重写核心远程控制链路、新增另一套核心系统 | 主版本 +1，次版本与修订归零：`1.4.9 → 2.0.0` |
| `minor` | 新增用户可感知的能力或普通模块，或重要流程得到优化，且向后兼容 | 添加用户系统、新增一种独立功能、重做登录/连接等重要流程 | 次版本 +1，修订归零：`1.4.9 → 1.5.0` |
| `patch` | 小功能优化、小 bug 修复、文案与样式微调、不改变能力范围的小改进 | 修复按钮状态、提升连接稳定性、微调提示文字 | 修订 +1：`1.4.9 → 1.4.10` |
| 不升 | 纯文档/测试/CI 调整等无产品行为变化，或同一批改动已升过版且尚未发布 | 只改 README；升到 1.0.1 后修构建脚本再重跑 | 保持当前版本 |

判定顺序：

1. 出现任意一项 `major` 影响，取 `major`；仅当用户确认这只是局部优化时，才按 `minor` 或 `patch`。
2. 没有 `major`，但新增了用户可感知的能力/模块或优化了重要流程，取 `minor`。
3. 只有小范围优化和修复，取 `patch`。
4. 纯文档、测试、CI 等无产品改动的提交本身不升版；但如果目标平台已经归档了当前版本、仍必须重新产出安装包，按至少 `patch` 升一次并告知用户原因。
5. 级别拿不准时先向用户确认，给出建议级别与理由，不要猜。例如区分「新增普通功能」与「新增核心模块」、或「重要流程优化」与「局部优化」。

## 执行步骤

1. **看现状和待发布改动**

   ```bash
   node .dsh/skills/desktop-version-bump/bin/desktop-version.mjs status
   git status --short
   git log --oneline --decorate -10
   ```

   `status` 会给出当前版本、各平台已归档版本与三个候选下一版本。按改动记录（以及未提交的 diff）完成上面的判级。若当前版本已经高于所有已归档版本，说明本次待发布版本已经升过级：同一批改动不要再升；只有后续又加入更高影响的改动时，才按新的级别用 `--force` 重新定版（例如已在 `1.0.1`、又加入必须算 `minor` 的新能力，执行 `bump minor --force` 到 `1.1.0`）。

2. **执行升版**（需要升时；把 `patch` 换成判定的级别）

   ```bash
   node .dsh/skills/desktop-version-bump/bin/desktop-version.mjs bump patch
   ```

   脚本只会修改版本号：根清单、pnpm workspace 包清单、Tauri 配置、Cargo workspace 版本，以及 `Cargo.lock` 中对应的本地包版本。它不会提交，也不会构建。

3. **核对并提交**

   ```bash
   node .dsh/skills/desktop-version-bump/bin/desktop-version.mjs check
   git diff --stat
   git diff -- Cargo.toml Cargo.lock package.json apps/client/src-tauri/tauri.conf.json
   ```

   确认所有版本源同步到新版本、没有无关改动。然后按 `commit` 技能把版本变更单独提交为例如 `chore(release): 将桌面端版本升级到 1.0.1`，并按该技能推送到远程。工作区必须干净后再进入构建。

4. **构建或发布**

   ```bash
   bash .dsh/skills/remotefuture-release/bin/remotefuture-release desktop
   ```

   发布全部时走 `... all`。入口脚本会在构建前自动核对版本文件，并运行 `guard --platform <当前平台>`：当前版本必须高于目标平台已归档的版本；目标平台尚未归档当前版本时，允许沿用同一版本补齐另一平台。`guard` 失败就回到判级步骤，不要改归档清单绕过。只发布服务端时执行 `... server`，不升桌面版本。

5. **汇报**

   说明旧版本 → 新版本、判定级别与关键依据、同步了哪些文件，以及构建/发布入口的实际结果。同一批改动的重试只需说明「版本已升过，保持当前版本」。

## 脚本命令

```text
node .dsh/skills/desktop-version-bump/bin/desktop-version.mjs <命令>

status                      当前版本、已归档各平台版本、下一版本候选
current                     只输出当前版本
check                       校验所有版本源与 Cargo.lock 一致
guard --platform <平台>      构建/发布前一关：目标平台不能已归档当前版本
bump <patch|minor|major>    升一级并同步所有版本源
bump ... --force            确认应升级别高于当前待发布版本时，重新定版
```

- `--platform` 取 `macos-arm64`、`macos-x64`、`windows-x64`、`windows-arm64`。
- `bump` 不会修改 `artifacts/desktop/*/latest.json`；这些归档清单是发布事实来源。发现版本文件不一致时脚本会拒绝升版，先把差异原因查清并修复。
- 若将来新增了别的版本存储位置，必须同时更新脚本的发现/校验逻辑与测试，确保 `check` 覆盖它。
