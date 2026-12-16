# 测试用 Windows 虚拟机池（P0-6）

目标：构建预装 Chrome、Edge、LibreOffice、VS Code、7-Zip、Notepad++ 与虚拟打印机的 Windows 11 镜像；每台 VM 可秒级重置到干净快照，并支持 ≥ 8 台并发。

## 当前状态

**未在本机验证（见 docs/blockers.md B-2）**：开发机为 Apple Silicon macOS，缺少 Packer、Windows 11 ISO 与可用的虚拟化/镜像文件。仓库提供了完整脚本与 Packer 模板，需在具备 KVM（或支持 HVF/TCG 的 qemu）与 ISO 的机器上落地验证。

## 前置条件

- Packer ≥ 1.10；qemu-system-x86_64 与 qemu-img；Linux 上需要 `/dev/kvm`，macOS 可用 HVF/TCG（性能较低）。
- Windows 11 ISO（含 Pro 版）与 virtio-win 驱动 ISO（从 https://fedorapeople.org/groups/virt/virtio-win/ 获取）。
- 首次安装完成后需开启 WinRM（`Enable-PSRemoting -Force`）；Packer 自带的 `powershell` provisioner 依赖 WinRM。

## 构建镜像

```bash
packer init bench/vm/windows11.pkr.hcl
packer build -var windows_iso=/path/to/Win11.iso -var virtio_win_iso=/path/to/virtio-win.iso bench/vm/windows11.pkr.hcl
```

产物：`bench/vm/output/win11/win11`（qcow2 基线镜像）。可用 `TZ_VM_BASE_IMAGE` 指定其他路径。

## 重置与并发

```bash
# 启动一台
bench/vm/start-vm.sh tz-vm-1 13390
# 秒级重置到干净快照（删除覆盖层并重新创建）
bench/vm/reset.sh tz-vm-1
# 重置后重启
TZ_VM_RESTART=1 bench/vm/reset.sh tz-vm-1
# 并发 8 台
bench/vm/start-pool.sh 8
```

每台 VM 共享只读基线，写入落在各自 qcow2 覆盖层，因此并发启动互不影响，重置只需删除并重建覆盖层（不复制 60GB 基线）。

## 完成判定记录

| 判定项 | 目标 | 本机实测 | 状态 |
|---|---|---|---|
| `reset.sh` 重置到干净快照 | ≤ 30s | 未验证（无镜像） | 阻塞，见 B-2 |
| 并发运行 VM | ≥ 8 台 | 未验证（无镜像） | 阻塞，见 B-2 |
| 预装软件清单 | Chrome/Edge/LibreOffice/VS Code/7-Zip/Notepad++/虚拟打印机 | 脚本已写，未在 Windows 中执行 | 阻塞，见 B-2 |
