# Windows 11 测试镜像（P0-6）Packer 模板。
# 未在本机验证：需要 KVM（Linux）或可在 macOS 上使用 qemu-system-x86_64 + HVF/TCG，
# 以及 Windows 11 ISO 与 virtio-win ISO。详细前置条件见 bench/vm/README.md。
packer {
  required_plugins {
    qemu = {
      version = ">= 1.1.0"
      source  = "github.com/hashicorp/qemu"
    }
  }
}

variable "windows_iso" {
  type        = string
  description = "Windows 11 安装 ISO 路径。"
}

variable "virtio_win_iso" {
  type        = string
  default     = ""
  description = "virtio-win ISO 路径（使用 virtio 磁盘/网卡时必填）。"
}

variable "output_dir" {
  type        = string
  default     = "output/win11"
  description = "输出镜像目录。"
}

variable "admin_password" {
  type        = string
  default     = "TzTest!2026"
  sensitive   = true
  description = "测试镜像 Administrator 密码。"
}

source "qemu" "win11" {
  accelerator      = "kvm"
  iso_url          = var.windows_iso
  iso_checksum     = "none"
  output_directory = var.output_dir
  disk_size        = "60000M"
  format           = "qcow2"
  memory           = 8192
  cpus             = 4
  net_device       = "e1000e"
  disk_interface   = "ide"
  cd_files         = [var.virtio_win_iso]
  floppy_files     = ["autounattend.xml", "scripts/provision.ps1"]
  communicator     = "winrm"
  winrm_username   = "Administrator"
  winrm_password   = var.admin_password
  winrm_timeout    = "4h"
  shutdown_command = "shutdown /s /t 5 /f"
  headless         = true
  boot_wait        = "5s"
  boot_command     = ["<wait><wait><wait>"]
}

build {
  name    = "remoteFuture-win11-base"
  sources = ["source.qemu.win11"]

  # 安装应用、开启 WinRM、开启 Windows 11 虚拟打印机，最后做一次 sysprep 前的清理。
  provisioner "powershell" {
    script = "scripts/provision.ps1"
  }

  post-processor "manifest" {
    output = "output/win11-manifest.json"
  }
}
