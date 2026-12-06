# 在笔记本上跑一次快速验证（由 build 脚本复制过来）
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$exe = Join-Path $root 'micasa.exe'
$img = 'C:\Windows\Web\Wallpaper\Windows\img0.jpg'

Get-Process micasa -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 300

Start-Process -FilePath $exe -ArgumentList "`"$img`""
Start-Sleep -Seconds 3

$p = Get-Process micasa -ErrorAction SilentlyContinue
if ($p) {
    "RUNNING pid=$($p.Id) title='$($p.MainWindowTitle)'"
} else {
    "NOT RUNNING"
}

"--- log ---"
$log = Join-Path $env:TEMP 'micasa.log'
if (Test-Path $log) { Get-Content $log } else { "(no log)" }
