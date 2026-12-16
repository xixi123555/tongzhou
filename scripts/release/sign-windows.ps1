# Windows Authenticode 签名脚本（P10-3）。
# 需要：$env:WINDOWS_CERTIFICATE（.pfx 路径）、$env:WINDOWS_CERTIFICATE_PASSWORD、
#       $env:WINDOWS_TIMESTAMP_URL（可选，默认 DigiCert 时间戳）。
# 用法：pwsh scripts/release/sign-windows.ps1 -Path target\release\remoteFuture.msi
param(
  [Parameter(Mandatory = $true)][string]$Path,
  [string]$TimestampUrl = $(if ($env:WINDOWS_TIMESTAMP_URL) { $env:WINDOWS_TIMESTAMP_URL } else { "http://timestamp.digicert.com" })
)
$ErrorActionPreference = "Stop"
if (-not (Test-Path $Path)) { throw "目标不存在：$Path" }
if (-not $env:WINDOWS_CERTIFICATE) { throw "缺少 WINDOWS_CERTIFICATE（.pfx 路径）" }
if (-not $env:WINDOWS_CERTIFICATE_PASSWORD) { throw "缺少 WINDOWS_CERTIFICATE_PASSWORD" }
$signtool = Get-Command signtool.exe -ErrorAction SilentlyContinue
if (-not $signtool) { throw "找不到 signtool.exe，请在 Windows SDK 环境中运行" }
& $signtool.Source sign /fd SHA256 /tr $TimestampUrl /td SHA256 /f $env:WINDOWS_CERTIFICATE /p $env:WINDOWS_CERTIFICATE_PASSWORD $Path
& $signtool.Source verify /pa $Path
Write-Host "Windows 签名完成（需要真实代码签名证书与时间戳服务）。"
