<#
.SYNOPSIS
    Build & package a green portable ZIP (`dist-portable\steam-relay-portable-win64.zip`)
    as an instant no-installer distribution option (works 100% offline with zero NSIS dependency).
.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\scripts\build-portable.ps1
    powershell -ExecutionPolicy Bypass -File .\scripts\build-portable.ps1 -SkipBuild
#>
[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [string]$Version = "0.1.0"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$clientDir = Join-Path $repoRoot "client"
$exePath = Join-Path $clientDir "src-tauri\target\release\steam-relay.exe"

if (-not $SkipBuild) {
    Push-Location $clientDir
    try {
        Write-Host "=== Building release steam-relay.exe (no-bundle) ===" -ForegroundColor Cyan
        & pnpm tauri build --no-bundle
        if ($LASTEXITCODE -ne 0) {
            throw "pnpm tauri build --no-bundle failed (exit=$LASTEXITCODE)."
        }
    } finally {
        Pop-Location
    }
}

if (-not (Test-Path -LiteralPath $exePath)) {
    throw "Release binary not found: $exePath"
}

$outRoot = Join-Path $repoRoot "dist-portable"
$stageDir = Join-Path $outRoot "steam-relay-$Version-win64"
$zipOut = Join-Path $outRoot "steam-relay-$Version-portable-win64.zip"

if (Test-Path -LiteralPath $stageDir) { Remove-Item -LiteralPath $stageDir -Recurse -Force }
if (Test-Path -LiteralPath $zipOut) { Remove-Item -LiteralPath $zipOut -Force }

New-Item -ItemType Directory -Force -Path (Join-Path $stageDir "rules\games") | Out-Null
Copy-Item -LiteralPath $exePath -Destination (Join-Path $stageDir "steam-relay.exe") -Force
Copy-Item -Path (Join-Path $repoRoot "rules\games\*.toml") -Destination (Join-Path $stageDir "rules\games\") -Force

# Prepare & bundle all official sidecars (frpc.exe + easytier-core.exe + easytier-cli.exe + wintun.dll)
$sidecarScript = Join-Path $PSScriptRoot "prepare-sidecars.ps1"
& powershell.exe -ExecutionPolicy Bypass -File $sidecarScript
if ($LASTEXITCODE -ne 0) {
    throw "Sidecar preparation failed (exit=$LASTEXITCODE)."
}

$binSrc = Join-Path $clientDir "src-tauri\binaries"
$binDst = Join-Path $stageDir "binaries"
New-Item -ItemType Directory -Force -Path (Join-Path $binDst "easytier") | Out-Null
Copy-Item -LiteralPath (Join-Path $binSrc "frpc.exe") -Destination (Join-Path $binDst "frpc.exe") -Force
foreach ($f in @("easytier-core.exe", "easytier-cli.exe", "wintun.dll")) {
    Copy-Item -LiteralPath (Join-Path $binSrc "easytier\$f") -Destination (Join-Path $binDst "easytier\$f") -Force
}
Write-Host "[INCLUDED] Bundled official frpc.exe + easytier-core.exe + easytier-cli.exe + wintun.dll (zero WinDivert)" -ForegroundColor Green

$readme = @"
steam-relay Portable ($Version, Windows x64)
============================================
1. Double-click steam-relay.exe (requires Windows 10/11 WebView2 Runtime, built into Win11).
2. Open Settings ("中继与环境设置") to:
   - Enter your self-hosted frps auth.token (stored locally in %APPDATA%\steam-relay\settings.json).
   - Click "自动准备官方 frpc 0.69.1" if frpc.exe is not bundled.
   - Click "自动准备 EasyTier v2.6.4" if using Virtual LAN / DST Caves.
3. No game files are modified, no injection/hook/WinDivert is used.
"@
Set-Content -LiteralPath (Join-Path $stageDir "README-PORTABLE.txt") -Value $readme -Encoding UTF8

Compress-Archive -Path (Join-Path $stageDir "*") -DestinationPath $zipOut -Force
$mb = [math]::Round((Get-Item -LiteralPath $zipOut).Length / 1MB, 2)
Write-Host ("[DONE] Portable package: {0} ({1} MB)" -f $zipOut, $mb) -ForegroundColor Green
