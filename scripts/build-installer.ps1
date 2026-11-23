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
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$rustFlags = @(
    '-Ctarget-feature=+crt-static',
    "--remap-path-prefix=$env:USERPROFILE=~",
    "--remap-path-prefix=$cargoHome=cargo"
)
$oldFlags = $env:CARGO_ENCODED_RUSTFLAGS
$env:CARGO_ENCODED_RUSTFLAGS = $rustFlags -join [char]0x1f
try {
    Invoke-Native 'cargo' @('build', '--release', '-p', 'atomacode', '--target-dir', $targetDir, '--manifest-path', "$root\Cargo.toml") 'run the cargo build yourself to see why'
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $oldFlags
}
$bin = Join-Path $targetDir 'release'
$exe = Join-Path $bin 'atomacode.exe'

# Authenticode (ADR 0019): only when a certificate is given. WINDOWS_SIGN_PFX is the .pfx path,
# WINDOWS_SIGN_PASSWORD its password. Without them the installer is built unsigned.
function Invoke-Sign([string]$File) {
    if (-not $env:WINDOWS_SIGN_PFX) { return }
    $signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
        Sort-Object FullName -Descending | Select-Object -First 1
    if (-not $signtool) { Stop-Build 'signtool.exe was not found' 'install the Windows 10 SDK, or unset WINDOWS_SIGN_PFX' }
    Invoke-Native $signtool.FullName @('sign', '/fd', 'sha256', '/tr', 'http://timestamp.digicert.com', '/td', 'sha256',
        '/f', $env:WINDOWS_SIGN_PFX, '/p', $env:WINDOWS_SIGN_PASSWORD, $File) "check the certificate in WINDOWS_SIGN_PFX"
    Write-Host "signed $File"
}
$imports = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe))
if ($imports -match '(?i)(vcruntime140|msvcp140)[_0-9]*\.dll') {
    Stop-Build "$exe imports $($Matches[0])" 'the static C runtime did not take effect; check CARGO_ENCODED_RUSTFLAGS and .cargo\config.toml'
}

# The bundled luau-lsp (ADR 0012 decision 9): the pinned release, checked by SHA-256 before
# it goes in. installer\luau-lsp.txt holds the version and the hashes.
$pins = @{}
foreach ($line in Get-Content "$root\installer\luau-lsp.txt") {
    if ($line -match '^([^=]+)=(.+)$') { $pins[$Matches[1]] = $Matches[2] }
}
$asset = 'luau-lsp-win64.zip'
$lspDir = Join-Path $targetDir "luau-lsp-$($pins['version'])"
$zip = Join-Path $lspDir $asset
New-Item -ItemType Directory -Force $lspDir | Out-Null
$hashOk = { (Test-Path $zip) -and (Get-FileHash $zip -Algorithm SHA256).Hash -eq $pins[$asset].ToUpper() }
if (-not (& $hashOk)) {
    $url = "https://github.com/JohnnyMorganz/luau-lsp/releases/download/$($pins['version'])/$asset"
    Invoke-Native 'curl.exe' @('-fsSL', '--retry', '2', '-o', $zip, $url) "download $url yourself into $lspDir"
    if (-not (& $hashOk)) { Stop-Build "$asset does not match its SHA-256 in installer\luau-lsp.txt" 'check the download; never change the pinned hash without reviewing the new release' }
}
Expand-Archive -Force $zip $lspDir
$luauLsp = Join-Path $lspDir 'luau-lsp.exe'

# The terminal's console host (ADR 0013, amended 2026-11-15): Microsoft's conpty.dll and
# OpenConsole.exe from the pinned NuGet package, checked by SHA-256. The two files go into
# one folder: conpty.dll starts the OpenConsole.exe that is beside it.
$pins = @{}
foreach ($line in Get-Content "$root\installer\conpty.txt") {
    if ($line -match '^([^=]+)=(.+)$') { $pins[$Matches[1]] = $Matches[2] }
}
$conptyDir = Join-Path $targetDir "conpty-$($pins['version'])"
$zip = Join-Path $conptyDir 'conpty.zip'
New-Item -ItemType Directory -Force $conptyDir | Out-Null
$sha = { param($File, $Pin) (Test-Path $File) -and (Get-FileHash $File -Algorithm SHA256).Hash -eq $pins[$Pin].ToUpper() }
if (-not (& $sha $zip 'package')) {
    $id = 'microsoft.windows.console.conpty'
    $url = "https://api.nuget.org/v3-flatcontainer/$id/$($pins['version'])/$id.$($pins['version']).nupkg"
    Invoke-Native 'curl.exe' @('-fsSL', '--retry', '2', '-o', $zip, $url) "download $url yourself to $zip"
    if (-not (& $sha $zip 'package')) { Stop-Build 'the ConPTY package does not match its SHA-256 in installer\conpty.txt' 'check the download; never change the pinned hash without reviewing the new release' }
}
Expand-Archive -Force $zip (Join-Path $conptyDir 'package')
$console = Join-Path $conptyDir 'bin'
New-Item -ItemType Directory -Force $console | Out-Null
Copy-Item (Join-Path $conptyDir 'package\runtimes\win-x64\native\conpty.dll') $console -Force
Copy-Item (Join-Path $conptyDir 'package\build\native\runtimes\x64\OpenConsole.exe') $console -Force
foreach ($name in 'conpty.dll', 'OpenConsole.exe') {
    if (-not (& $sha (Join-Path $console $name) $name)) { Stop-Build "$name does not match its SHA-256 in installer\conpty.txt" 'the package holds other files than the pinned ones: review it' }
}

Invoke-Sign $exe
Invoke-Native $iscc @('/Q', "/DAppVersion=$version", "/DBin=$bin", "/DLuauLsp=$luauLsp", "/DConsole=$console", "/DNotices=$root\installer\third-party", "$root\installer\AtomaCode.iss") 'run ISCC yourself on installer\AtomaCode.iss to see the error'

$setup = Get-Item (Join-Path $root "dist\AtomaCode-Setup-$version.exe")
Invoke-Sign $setup.FullName
$hash = (Get-FileHash $setup.FullName -Algorithm SHA256).Hash
Write-Host "built $($setup.FullName)"
Write-Host ("size  {0:N1} MB" -f ($setup.Length / 1MB))
Write-Host "sha256 $hash"
