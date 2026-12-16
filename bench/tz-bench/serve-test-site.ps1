# 在 Windows 测试机上启动 TZ-Bench 本地测试站（http://127.0.0.1:8000）。
# 默认服务本文件同级 test-site 目录；需要监听 8000 端口。
param([int]$Port = 8000)
$ErrorActionPreference = 'Stop'
$root = Join-Path $PSScriptRoot 'test-site'
$listener = New-Object System.Net.HttpListener
$listener.Prefixes.Add("http://127.0.0.1:$Port/")
$listener.Start()
Write-Host "TZ-Bench test site listening on http://127.0.0.1:$Port (root: $root)"
$mime = @{
    '.html' = 'text/html; charset=utf-8'
    '.txt'  = 'text/plain; charset=utf-8'
    '.csv'  = 'text/csv; charset=utf-8'
    '.js'   = 'text/javascript; charset=utf-8'
    '.css'  = 'text/css; charset=utf-8'
}
try {
    while ($listener.IsListening) {
        $context = $listener.GetContext()
        $relative = [Uri]::UnescapeDataString($context.Request.Url.AbsolutePath.TrimStart('/'))
        if ([string]::IsNullOrWhiteSpace($relative)) { $relative = 'index.html' }
        $path = Join-Path $root $relative
        $resolved = [IO.Path]::GetFullPath($path)
        if (-not $resolved.StartsWith([IO.Path]::GetFullPath($root), [StringComparison]::OrdinalIgnoreCase) -or -not (Test-Path $resolved -PathType Leaf)) {
            $context.Response.StatusCode = 404
            $bytes = [Text.Encoding]::UTF8.GetBytes('Not Found')
        } else {
            $bytes = [IO.File]::ReadAllBytes($resolved)
            $ext = [IO.Path]::GetExtension($resolved).ToLowerInvariant()
            $context.Response.ContentType = if ($mime.ContainsKey($ext)) { $mime[$ext] } else { 'application/octet-stream' }
        }
        $context.Response.ContentLength64 = $bytes.Length
        $context.Response.OutputStream.Write($bytes, 0, $bytes.Length)
        $context.Response.OutputStream.Close()
    }
} finally {
    $listener.Stop()
}
