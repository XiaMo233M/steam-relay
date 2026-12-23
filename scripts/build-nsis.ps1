<#
.SYNOPSIS
    Build the Windows NSIS installer (`steam-relay_*_x64-setup.exe`) on host without requiring direct GitHub access.
.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\scripts\build-nsis.ps1
    powershell -ExecutionPolicy Bypass -File .\scripts\build-nsis.ps1 -MirrorPrefix "https://gh-proxy.com/"
#>
[CmdletBinding()]
param(
    [string]$MirrorPrefix = "",
    [switch]$SkipCachePrep
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$clientDir = Join-Path $repoRoot "client"

# Always prepare bundled sidecar binaries (frpc.exe + easytier-core.exe + easytier-cli.exe + wintun.dll)
$sidecarScript = Join-Path $PSScriptRoot "prepare-sidecars.ps1"
$sidecarArgs = @("-ExecutionPolicy", "Bypass", "-File", $sidecarScript)
if (-not [string]::IsNullOrWhiteSpace($MirrorPrefix)) {
    $sidecarArgs += @("-MirrorPrefix", $MirrorPrefix)
}
& powershell.exe @sidecarArgs
if ($LASTEXITCODE -ne 0) {
    throw "Sidecar preparation failed (exit=$LASTEXITCODE)."
}

if (-not $SkipCachePrep) {
    $prepScript = Join-Path $PSScriptRoot "prepare-nsis-cache.ps1"
    $prepArgs = @("-ExecutionPolicy", "Bypass", "-File", $prepScript)
    if (-not [string]::IsNullOrWhiteSpace($MirrorPrefix)) {
        $prepArgs += @("-MirrorPrefix", $MirrorPrefix)
    }
    & powershell.exe @prepArgs
    if ($LASTEXITCODE -ne 0) {
        throw "NSIS offline cache preparation failed (exit=$LASTEXITCODE)."
    }
}

if (-not [string]::IsNullOrWhiteSpace($MirrorPrefix)) {
    $env:TAURI_BUNDLER_TOOLS_GITHUB_MIRROR = $MirrorPrefix.TrimEnd("/") + "/"
}

Push-Location $clientDir
try {
    Write-Host "=== Running pnpm tauri build --bundles nsis ===" -ForegroundColor Cyan
    & pnpm tauri build --bundles nsis
    if ($LASTEXITCODE -ne 0) {
        throw "pnpm tauri build failed (exit=$LASTEXITCODE)."
    }
} finally {
    Pop-Location
}

$nsisDir = Join-Path $clientDir "src-tauri\target\release\bundle\nsis"
$setups = @(Get-ChildItem -LiteralPath $nsisDir -Filter "*-setup.exe" -ErrorAction SilentlyContinue)
if ($setups.Count -eq 0) {
    throw "Build finished but no NSIS *-setup.exe found in $nsisDir"
}

foreach ($f in $setups) {
    $mb = [math]::Round($f.Length / 1MB, 2)
    Write-Host ("[DONE] NSIS Installer: {0} ({1} MB)" -f $f.FullName, $mb) -ForegroundColor Green
}
