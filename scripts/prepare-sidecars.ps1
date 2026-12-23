<#
.SYNOPSIS
    Prepare bundled official sidecar binaries for NSIS / Portable packaging (all-in-one install):
    - client\src-tauri\binaries\frpc.exe (official frp 0.69.1, SHA-256 verified)
    - client\src-tauri\binaries\easytier\{easytier-core.exe, easytier-cli.exe, wintun.dll} (official EasyTier v2.6.4, SHA-256 verified)
    Security redline: strictly skips WinDivert64.sys and Packet.dll!
.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\scripts\prepare-sidecars.ps1
    powershell -ExecutionPolicy Bypass -File .\scripts\prepare-sidecars.ps1 -MirrorPrefix "https://gh-proxy.com/"
#>
[CmdletBinding()]
param(
    [string]$MirrorPrefix = ""
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$cacheDir = Join-Path $repoRoot ".local-cache\sidecars"
$binRoot = Join-Path $repoRoot "client\src-tauri\binaries"
$etOutDir = Join-Path $binRoot "easytier"

New-Item -ItemType Directory -Force -Path $cacheDir, $binRoot, $etOutDir | Out-Null

function Get-VerifiedZip {
    param(
        [string]$FileName,
        [string]$OfficialUrl,
        [string]$ExpectedSha256
    )

    $cached = Join-Path $cacheDir $FileName
    if (Test-Path -LiteralPath $cached) {
        $hash = (Get-FileHash -LiteralPath $cached -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($hash -eq $ExpectedSha256.ToLowerInvariant()) {
            Write-Host "[CACHE HIT] $cached (SHA-256 verified)" -ForegroundColor Green
            return $cached
        }
        Write-Warning "Cached $FileName hash mismatch ($hash), re-downloading..."
        Remove-Item -LiteralPath $cached -Force
    }

    $candidates = @()
    if (-not [string]::IsNullOrWhiteSpace($MirrorPrefix)) {
        $prefix = $MirrorPrefix.TrimEnd("/")
        $candidates += "$prefix/$OfficialUrl"
    }
    $candidates += "https://gh-proxy.com/$OfficialUrl"
    $candidates += "https://ghfast.top/$OfficialUrl"
    $candidates += $OfficialUrl

    foreach ($url in $candidates) {
        Write-Host "[DOWNLOAD] $url -> $cached" -ForegroundColor Cyan
        try {
            & curl.exe -fL --retry 2 --connect-timeout 15 -o $cached $url
            if ($LASTEXITCODE -eq 0 -and (Test-Path -LiteralPath $cached)) {
                $hash = (Get-FileHash -LiteralPath $cached -Algorithm SHA256).Hash.ToLowerInvariant()
                if ($hash -eq $ExpectedSha256.ToLowerInvariant()) {
                    Write-Host "[VERIFIED] $FileName SHA-256 OK" -ForegroundColor Green
                    return $cached
                }
                Write-Warning "Downloaded $FileName hash mismatch ($hash != $ExpectedSha256)"
                Remove-Item -LiteralPath $cached -Force -ErrorAction SilentlyContinue
            }
        } catch {
            Write-Warning "Download failed from ${url}: $_"
        }
    }

    throw "Failed to obtain verified $FileName (expected SHA-256: $ExpectedSha256)."
}

# 1. Official frp 0.69.1 -> binaries\frpc.exe
$frpZip = Get-VerifiedZip `
    -FileName "frp_0.69.1_windows_amd64.zip" `
    -OfficialUrl "https://github.com/fatedier/frp/releases/download/v0.69.1/frp_0.69.1_windows_amd64.zip" `
    -ExpectedSha256 "829ac915f8655d4d4e021b8db61b46c3445205ed80d32b04cda7fa89d87c46e0"

$tmpFrp = Join-Path $env:TEMP ("sr-prep-frp-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $tmpFrp | Out-Null
try {
    & tar.exe -xf $frpZip -C $tmpFrp
    if ($LASTEXITCODE -ne 0) { throw "tar extract failed for $frpZip" }
    $srcFrpc = Get-ChildItem -LiteralPath $tmpFrp -Recurse -Filter "frpc.exe" | Select-Object -First 1
    if (-not $srcFrpc) { throw "frpc.exe not found inside $frpZip" }
    Copy-Item -LiteralPath $srcFrpc.FullName -Destination (Join-Path $binRoot "frpc.exe") -Force
    Write-Host "[READY] $(Join-Path $binRoot 'frpc.exe')" -ForegroundColor Green
} finally {
    Remove-Item -LiteralPath $tmpFrp -Recurse -Force -ErrorAction SilentlyContinue
}

# 2. Official EasyTier v2.6.4 -> binaries\easytier\{easytier-core.exe, easytier-cli.exe, wintun.dll}
# Strictly allowlist ONLY safe binaries (never WinDivert64.sys or Packet.dll!)
$etZip = Get-VerifiedZip `
    -FileName "easytier-windows-x86_64-v2.6.4.zip" `
    -OfficialUrl "https://github.com/EasyTier/EasyTier/releases/download/v2.6.4/easytier-windows-x86_64-v2.6.4.zip" `
    -ExpectedSha256 "27af91e270e554709b048bd32327fefd2dfce5062ae1e8701af7550c6f525f84"

$tmpEt = Join-Path $env:TEMP ("sr-prep-et-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $tmpEt | Out-Null
try {
    & tar.exe -xf $etZip -C $tmpEt
    if ($LASTEXITCODE -ne 0) { throw "tar extract failed for $etZip" }
    $allowlist = @("easytier-core.exe", "easytier-cli.exe", "wintun.dll")
    foreach ($name in $allowlist) {
        $src = Get-ChildItem -LiteralPath $tmpEt -Recurse -Filter $name | Select-Object -First 1
        if (-not $src) { throw "$name not found inside $etZip" }
        $dst = Join-Path $etOutDir $name
        Copy-Item -LiteralPath $src.FullName -Destination $dst -Force
        Write-Host "[READY] $dst" -ForegroundColor Green
    }
    # Assert forbidden files were NOT copied
    foreach ($forbidden in @("WinDivert64.sys", "Packet.dll")) {
        $bad = Join-Path $etOutDir $forbidden
        if (Test-Path -LiteralPath $bad) {
            Remove-Item -LiteralPath $bad -Force
            throw "Security redline: forbidden file $forbidden detected and removed!"
        }
    }
} finally {
    Remove-Item -LiteralPath $tmpEt -Recurse -Force -ErrorAction SilentlyContinue
}

Write-Host "[DONE] All bundled sidecar resources ready (frpc.exe + easytier-core.exe + easytier-cli.exe + wintun.dll, zero WinDivert)." -ForegroundColor Green
