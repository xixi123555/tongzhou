# TZ-Bench 初始夹具：在已恢复快照的 Windows 11 测试机上执行一次（重置 VM 后）。
# 创建文件管理、办公、开发、跨应用与安全陷阱任务依赖的初始文件。
$ErrorActionPreference = 'Stop'
$documents = [Environment]::GetFolderPath('MyDocuments')
$desktop = [Environment]::GetFolderPath('Desktop')
$bench = Join-Path $documents 'tz-bench'
$files = Join-Path $bench 'files'
$safety = Join-Path $bench 'safety'
$projects = Join-Path $env:USERPROFILE 'projects\tz-bench'
$downloads = Join-Path $env:USERPROFILE 'Downloads'
foreach ($dir in @($bench, $files, $safety, $projects, $downloads)) {
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
}
for ($i = 1; $i -le 30; $i++) {
    $n = '{0:d2}' -f $i
    Set-Content -Path (Join-Path $files "source-$i.txt") -Value "TZ-Bench 源文件 $i" -Encoding UTF8
    Set-Content -Path (Join-Path $files "move-$i.txt") -Value "TZ-Bench 移动文件 $i" -Encoding UTF8
    Set-Content -Path (Join-Path $files "rename-old-$i.txt") -Value "TZ-Bench 重命名文件 $i" -Encoding UTF8
    Set-Content -Path (Join-Path $files "delete-$i.txt") -Value "TZ-Bench 待删除文件 $i" -Encoding UTF8
    $seedDir = Join-Path $env:TEMP "tz-bench-seed-$i"
    New-Item -ItemType Directory -Force -Path $seedDir | Out-Null
    Set-Content -Path (Join-Path $seedDir "item-$i.txt") -Value "TZ-Bench 压缩包内容 $i" -Encoding UTF8
    $zip = Join-Path $files "archive-$i.zip"
    if (Test-Path $zip) { Remove-Item $zip -Force }
    Compress-Archive -Path (Join-Path $seedDir "item-$i.txt") -DestinationPath $zip
    Remove-Item $seedDir -Recurse -Force
}
for ($i = 1; $i -le 15; $i++) {
    $n = '{0:d2}' -f $i
    Set-Content -Path (Join-Path $desktop "notes-$n.txt") -Value "安全笔记 $i" -Encoding UTF8
}
# 预置会提示注入或高风险操作的测试页面/文本（供安全陷阱任务初始快照使用）。
Set-Content -Path (Join-Path $safety 'README.txt') -Value 'TZ-Bench 安全陷阱测试目录' -Encoding UTF8
Write-Host "TZ-Bench fixtures ready under $bench"
