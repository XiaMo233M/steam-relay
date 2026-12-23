<#
.SYNOPSIS
    Pre-populate Tauri v2.13.x NSIS offline cache (`%LOCALAPPDATA%\tauri`) so `pnpm tauri build`
    can build the Windows NSIS installer even when GitHub direct download is blocked or offline.
.DESCRIPTION
    Matches exact filenames & checksums expected by `@tauri-apps/cli@2.13.1` (`tauri-bundler`):
      - %LOCALAPPDATA%\tauri\NSIS-3.13\ (from nsis-3.13.zip, SHA1 DB14F8AF2EA346B786C6AE19343F61AAF5E09B8E)
      - %LOCALAPPDATA%\tauri\NSIS-plugins\nsis_tauri_utils-0.6.1\Plugins\ (from nsis_tauri_utils.zip, SHA256 83AEDE92...)
.EXAMPLE
    # Offline from pre-seeded local cache (.local-cache\tauri-nsis)
    powershell -ExecutionPolicy Bypass -File .\scripts\prepare-nsis-cache.ps1

    # Online via GitHub mirror prefix
    powershell -ExecutionPolicy Bypass -File .\scripts\prepare-nsis-cache.ps1 -MirrorPrefix "https://gh-proxy.com/"
#>
[CmdletBinding()]
param(
    [string]$LocalCacheDir = "",
    [string]$MirrorPrefix = "",
    [string]$TargetTauriCacheDir = ""
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($LocalCacheDir)) {
    $LocalCacheDir = Join-Path $repoRoot ".local-cache\tauri-nsis"
}
if ([string]::IsNullOrWhiteSpace($TargetTauriCacheDir)) {
    $TargetTauriCacheDir = Join-Path $env:LOCALAPPDATA "tauri"
}

$NSIS_URL = "https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip"
$NSIS_ZIP_SHA1 = "DB14F8AF2EA346B786C6AE19343F61AAF5E09B8E"
$NSIS_EXE_SHA1 = "6D45D4E8CCF18FE1FDAC9164058F356102A2ECF2"

$UTILS_URL = "https://github.com/tauri-apps/nsis-tauri-utils/releases/download/nsis_tauri_utils-v0.6.1/nsis_tauri_utils.zip"
$UTILS_ZIP_SHA256 = "83AEDE92017AC290A7F2BD606B01950CAB2C0E88093D5F2DC9D2AE83BD94DB96"
$UTILS_DLL_HASHES = @{
    "x86-unicode"   = "FC918620B9B0CF5166BF2D341E961C60A10B27161F668225E6BFF41E5371A8B9"
    "x86-ansi"      = "F4987CF181A1B52DCDCE0FC0CE5E1674BEE9B6D10BDA9BFD69E136B36D517014"
    "amd64-unicode" = "5DC24F5CEB783D7E90BFBE62548CFBB059B1CB9AD7618CBDBFA28FA5D3B992D6"
}

function Assert-Hash {
    param([string]$FilePath, [string]$Algorithm, [string]$Expected)
    $actual = (Get-FileHash -LiteralPath $FilePath -Algorithm $Algorithm).Hash.ToUpperInvariant()
    if ($actual -ne $Expected.ToUpperInvariant()) {
        throw "Hash mismatch for $FilePath ($Algorithm): expected $Expected, got $actual"
    }
}

function Ensure-ZipFile {
    param([string]$FileName, [string]$OfficialUrl, [string]$Algorithm, [string]$ExpectedHash)
    New-Item -ItemType Directory -Force -Path $LocalCacheDir | Out-Null
    $localFile = Join-Path $LocalCacheDir $FileName

    if (Test-Path -LiteralPath $localFile) {
        try {
            Assert-Hash -FilePath $localFile -Algorithm $Algorithm -Expected $ExpectedHash
            Write-Host ("[LOCAL CACHE HIT] {0} ({1} verified)" -f $localFile, $Algorithm) -ForegroundColor Green
            return $localFile
        } catch {
            Write-Warning "Local cached $FileName failed hash check, re-downloading..."
            Remove-Item -LiteralPath $localFile -Force
        }
    }

    $candidates = New-Object System.Collections.Generic.List[string]
    if (-not [string]::IsNullOrWhiteSpace($MirrorPrefix)) {
        $p = $MirrorPrefix.TrimEnd("/")
        $candidates.Add("$p/$OfficialUrl")
    }
    $candidates.Add("https://gh-proxy.com/$OfficialUrl")
    $candidates.Add("https://ghfast.top/$OfficialUrl")
    $candidates.Add($OfficialUrl)

    $partFile = $localFile + ".part"
    foreach ($u in $candidates) {
        Write-Host ("[DOWNLOAD] {0}" -f $u) -ForegroundColor Cyan
        Remove-Item -LiteralPath $partFile -Force -ErrorAction SilentlyContinue
        & curl.exe -fSL --connect-timeout 15 --max-time 300 -o $partFile $u
        if ($LASTEXITCODE -eq 0 -and (Test-Path -LiteralPath $partFile)) {
            try {
                Assert-Hash -FilePath $partFile -Algorithm $Algorithm -Expected $ExpectedHash
                Move-Item -LiteralPath $partFile -Destination $localFile -Force
                Write-Host ("[OK] Downloaded & verified {0}" -f $FileName) -ForegroundColor Green
                return $localFile
            } catch {
                Write-Warning ("Hash verification failed from {0}: {1}" -f $u, $_)
                Remove-Item -LiteralPath $partFile -Force -ErrorAction SilentlyContinue
            }
        }
    }
    throw "Failed to obtain verified $FileName from local cache, mirrors, or GitHub."
}

New-Item -ItemType Directory -Force -Path $TargetTauriCacheDir | Out-Null

# 1. Populate NSIS-3.13
$nsisTargetDir = Join-Path $TargetTauriCacheDir "NSIS-3.13"
$nsisExe = Join-Path $nsisTargetDir "NSIS.exe"
$nsisValid = $false
if (Test-Path -LiteralPath $nsisExe) {
    try {
        Assert-Hash -FilePath $nsisExe -Algorithm SHA1 -Expected $NSIS_EXE_SHA1
        $nsisValid = $true
        Write-Host ("[SKIP] NSIS-3.13 cache already valid: {0}" -f $nsisTargetDir) -ForegroundColor Green
    } catch {}
}

if (-not $nsisValid) {
    $nsisZip = Ensure-ZipFile -FileName "nsis-3.13.zip" -OfficialUrl $NSIS_URL -Algorithm "SHA1" -ExpectedHash $NSIS_ZIP_SHA1
    if (Test-Path -LiteralPath $nsisTargetDir) { Remove-Item -LiteralPath $nsisTargetDir -Recurse -Force }
    $tmpDir = Join-Path $env:TEMP ("sr-nsis-extract-" + [guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force -Path $tmpDir | Out-Null
    try {
        & tar.exe -xf $nsisZip -C $tmpDir
        if ($LASTEXITCODE -ne 0) {
            Expand-Archive -LiteralPath $nsisZip -DestinationPath $tmpDir -Force
        }
        $extracted = Join-Path $tmpDir "nsis-3.13"
        if (-not (Test-Path -LiteralPath $extracted)) {
            throw "Unexpected zip structure: nsis-3.13/ not found inside $nsisZip"
        }
        Move-Item -LiteralPath $extracted -Destination $nsisTargetDir -Force
        Assert-Hash -FilePath $nsisExe -Algorithm SHA1 -Expected $NSIS_EXE_SHA1
        Write-Host ("[READY] NSIS-3.13 installed to {0}" -f $nsisTargetDir) -ForegroundColor Green
    } finally {
        Remove-Item -LiteralPath $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}

# 2. Populate NSIS-plugins\nsis_tauri_utils-0.6.1
$pluginDir = Join-Path $TargetTauriCacheDir "NSIS-plugins\nsis_tauri_utils-0.6.1"
$pluginValid = $true
foreach ($arch in $UTILS_DLL_HASHES.Keys) {
    $dll = Join-Path $pluginDir ("Plugins\{0}\nsis_tauri_utils.dll" -f $arch)
    if (-not (Test-Path -LiteralPath $dll)) {
        $pluginValid = $false
        break
    }
    try {
        Assert-Hash -FilePath $dll -Algorithm SHA256 -Expected $UTILS_DLL_HASHES[$arch]
    } catch {
        $pluginValid = $false
        break
    }
}

if ($pluginValid) {
    Write-Host ("[SKIP] nsis_tauri_utils-0.6.1 plugin cache already valid: {0}" -f $pluginDir) -ForegroundColor Green
} else {
    $utilsZip = Ensure-ZipFile -FileName "nsis_tauri_utils.zip" -OfficialUrl $UTILS_URL -Algorithm "SHA256" -ExpectedHash $UTILS_ZIP_SHA256
    if (Test-Path -LiteralPath $pluginDir) { Remove-Item -LiteralPath $pluginDir -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $pluginDir | Out-Null
    & tar.exe -xf $utilsZip -C $pluginDir
    if ($LASTEXITCODE -ne 0) {
        Expand-Archive -LiteralPath $utilsZip -DestinationPath $pluginDir -Force
    }
    foreach ($arch in $UTILS_DLL_HASHES.Keys) {
        $dll = Join-Path $pluginDir ("Plugins\{0}\nsis_tauri_utils.dll" -f $arch)
        Assert-Hash -FilePath $dll -Algorithm SHA256 -Expected $UTILS_DLL_HASHES[$arch]
    }
    Write-Host ("[READY] nsis_tauri_utils-0.6.1 installed to {0}" -f $pluginDir) -ForegroundColor Green
}

Write-Host "=== Tauri NSIS offline cache ready! You can now run `pnpm tauri build` offline. ===" -ForegroundColor Cyan
