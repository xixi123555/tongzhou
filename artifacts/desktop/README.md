# 桌面端安装包归档

本目录由发布脚本自动维护，Windows 与 macOS 的正式构建都归档到代码仓库的这里：

| 构建机器 | 归档目录 | 安装包 |
| --- | --- | --- |
| Windows x64 / arm64 | `windows-x64/`、`windows-arm64/` | `.msi` 与 NSIS `-setup.exe` |
| macOS Intel / Apple Silicon | `macos-x64/`、`macos-arm64/` | `.dmg` |

每次成功构建后，`.dsh/skills/remotefuture-release/bin/remotefuture-release desktop` 会调用
`scripts/release/publish-artifacts.mjs`，把本次产物、**latest.json** 清单提交并推送到 `origin/main`。
也可在构建后单独执行该脚本：

```bash
node scripts/release/publish-artifacts.mjs --platform windows-x64 --bundle-dir target/release/bundle
```

清单记录版本、源提交、构建时间以及每个文件的字节数和 SHA-256；文件名里的版本号变化时旧版本会保留。
已提交的历史安装包不要覆盖或删除，便于审计和用户下载旧版。
