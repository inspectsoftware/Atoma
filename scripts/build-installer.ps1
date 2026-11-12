<#
.SYNOPSIS
  Builds the AtomaCode Windows installer: dist\AtomaCode-Setup-<version>.exe.

.DESCRIPTION
  Release-builds atomacode with the static C runtime (into target\installer, so the normal
  build cache is untouched), checks that the executable imports no Visual C++ runtime DLL,
  then compiles installer\AtomaCode.iss with Inno Setup 6. Prints the installer's path, size
  and SHA-256. Needs Rust (with the Build Tools' C++ workload) and Inno Setup 6
  (https://jrsoftware.org/isdl.php, or: winget install JRSoftware.InnoSetup).
  macOS and Linux: scripts/build-installer.sh.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1
#>

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

function Stop-Build([string]$What, [string]$Fix) {
    Write-Host "build-installer: $What" -ForegroundColor Red
    Write-Host "fix: $Fix"
    exit 1
}

# Runs a native command; its exit code, not its stderr, says whether it worked.
function Invoke-Native([string]$Exe, [string[]]$Arguments, [string]$Fix) {
    $ErrorActionPreference = 'Continue'
    & $Exe @Arguments
    if ($LASTEXITCODE -ne 0) {
        Stop-Build "$Exe $($Arguments -join ' ') failed (exit $LASTEXITCODE)" $Fix
    }
}

$version = [regex]::Match((Get-Content -Raw "$root\Cargo.toml"), '(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"').Groups[1].Value
if (-not $version) { Stop-Build 'Cargo.toml has no [workspace.package] version' 'add version = "x.y.z" under [workspace.package]' }

# Inno Setup first, so a missing compiler fails before the long build.
$iscc = @(
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { Stop-Build 'Inno Setup 6 (ISCC.exe) was not found' 'install it from https://jrsoftware.org/isdl.php (or: winget install JRSoftware.InnoSetup), then run this again' }

# The static C runtime: the installed exe then needs no vc_redist and no DLLs beside it.
$targetDir = Join-Path $root 'target\installer'
$oldFlags = $env:RUSTFLAGS
$env:RUSTFLAGS = '-C target-feature=+crt-static'
try {
    Invoke-Native 'cargo' @('build', '--release', '-p', 'atomacode', '--target-dir', $targetDir, '--manifest-path', "$root\Cargo.toml") 'run the cargo build yourself to see why'
} finally {
    $env:RUSTFLAGS = $oldFlags
}
$bin = Join-Path $targetDir 'release'
$exe = Join-Path $bin 'atomacode.exe'
$imports = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe))
if ($imports -match '(?i)(vcruntime140|msvcp140)[_0-9]*\.dll') {
    Stop-Build "$exe imports $($Matches[0])" 'the static C runtime did not take effect; check RUSTFLAGS and .cargo\config.toml'
}

Invoke-Native $iscc @('/Q', "/DAppVersion=$version", "/DBin=$bin", "$root\installer\AtomaCode.iss") 'run ISCC yourself on installer\AtomaCode.iss to see the error'

$setup = Get-Item (Join-Path $root "dist\AtomaCode-Setup-$version.exe")
$hash = (Get-FileHash $setup.FullName -Algorithm SHA256).Hash
Write-Host "built $($setup.FullName)"
Write-Host ("size  {0:N1} MB" -f ($setup.Length / 1MB))
Write-Host "sha256 $hash"
