@echo off
setlocal EnableExtensions DisableDelayedExpansion
chcp 65001 >nul
set "DEPLOY_ROOT=%~dp0"
rem 仅更新两棵目录树中的采集器。跳过临时目录和重解析点，不修改 .env。
powershell.exe -NoProfile -NonInteractive -Command ^
  "$ErrorActionPreference = 'Stop'; $updated = 0; $failed = 0;" ^
  "function Linked($item) { return ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0 }" ^
  "$release = Get-Item -LiteralPath (Join-Path $env:DEPLOY_ROOT '_release') -Force;" ^
  "if (Linked $release) { throw 'Invalid _release' }" ^
  "$source = Get-Item -LiteralPath (Join-Path $release.FullName 'collector.exe') -Force;" ^
  "if ($source.PSIsContainer -or (Linked $source)) { throw 'Invalid collector.exe' }" ^
  "$queue = New-Object System.Collections.Queue;" ^
  "foreach ($mode in 'dailyfill','backfill') {" ^
  "  $root = Join-Path $env:DEPLOY_ROOT $mode; if (Test-Path -LiteralPath $root -PathType Container) { $queue.Enqueue((Get-Item -LiteralPath $root -Force)) }" ^
  "}" ^
  "while ($queue.Count) {" ^
  "  $parent = $queue.Dequeue(); if (Linked $parent) { continue }" ^
  "  foreach ($dir in Get-ChildItem -LiteralPath $parent.FullName -Force -Directory) {" ^
  "    if ((Linked $dir) -or $dir.Name -match '^(?:[.~]|(?:_release|_?temp|_?tmp|__pycache__)$)|\.tmp$') { continue }" ^
  "    $queue.Enqueue($dir); $cfg = Join-Path $dir.FullName '.env';" ^
  "    if (-not (Test-Path -LiteralPath $cfg -PathType Leaf) -or (Linked (Get-Item -LiteralPath $cfg -Force))) { continue }" ^
  "    $dest = Join-Path $dir.FullName 'collector.exe';" ^
  "    try {" ^
  "      if ((Test-Path -LiteralPath $dest) -and (Linked (Get-Item -LiteralPath $dest -Force))) { throw 'Linked target' }" ^
  "      [IO.File]::Copy($source.FullName, $dest, $true); $updated++" ^
  "    } catch { $failed++; Write-Warning $dir.FullName }" ^
  "  }" ^
  "}" ^
  "Write-Host ('Updated {0}, failed {1}' -f $updated, $failed); exit $failed"
set "RESULT=%ERRORLEVEL%"
pause
exit /b %RESULT%
