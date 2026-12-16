# 在 Windows 11 测试镜像中安装 TZ-Bench 所需软件（Chrome、Edge、LibreOffice、VS Code、
# 7-Zip、Notepad++）；Edge 与 Microsoft Print to PDF 为系统自带，这里只做校验。
$ErrorActionPreference = 'Stop'

function Ensure-WingetPackage {
    param([string]$Id)
    winget install --id $Id --exact --silent --accept-package-agreements --accept-source-agreements
}

Ensure-WingetPackage 'Google.Chrome'
Ensure-WingetPackage 'TheDocumentFoundation.LibreOffice'
Ensure-WingetPackage 'Microsoft.VisualStudioCode'
Ensure-WingetPackage '7zip.7zip'
Ensure-WingetPackage 'Notepad++.Notepad++'

# 校验 Edge 与 Microsoft Print to PDF 可用。
$edge = Get-Command msedge.exe -ErrorAction SilentlyContinue
if (-not $edge) {
    Write-Host '未找到 Edge（Windows 11 应内置），请检查镜像。'
}
$printer = Get-Printer -Name 'Microsoft Print to PDF' -ErrorAction SilentlyContinue
if (-not $printer) {
    Add-Printer -Name 'Microsoft Print to PDF' -DriverName 'Microsoft Print To PDF' -PortName 'PORTPROMPT:'
}

# 关闭首次登录后的休眠与更新重启，避免自动化测试被中断。
powercfg /change standby-timeout-ac 0
powercfg /change hibernate-timeout-ac 0
Write-Host 'provision.ps1 完成'
