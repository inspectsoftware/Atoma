<#
.SYNOPSIS
  Smoke-tests an installed AtomaCode executable.

.DESCRIPTION
  Runs the installed binary without opening a window: --help must print the usage and exit 2,
  and an unknown option must be rejected the same way. That proves the installer put the
  executable in place and that it loads (all its libraries resolve) and runs. It does not
  open the window: CI runners have no reliable GPU. Runs in PowerShell 7 on every OS and in
  Windows PowerShell 5.1.

.EXAMPLE
  pwsh scripts/smoke-installed.ps1 /usr/bin/atomacode
#>
param([Parameter(Mandatory = $true)][string]$Exe)
$ErrorActionPreference = 'Stop'

if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) { throw "smoke: nothing installed at $Exe" }

# Exit code and combined output of one run, with a timeout so a window that opens fails fast.
function Invoke-Installed([string]$Arguments, [string]$Program = $Exe) {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Program
    $psi.Arguments = $Arguments
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $p = [System.Diagnostics.Process]::Start($psi)
    $err = $p.StandardError.ReadToEndAsync()
    $out = $p.StandardOutput.ReadToEndAsync()
    if (-not $p.WaitForExit(30000)) {
        $p.Kill()
        throw "smoke: '$Exe $Arguments' did not exit within 30 s"
    }
    return @{ Code = $p.ExitCode; Text = $out.Result + $err.Result }
}

$checks = @(
    @{ Args = '--help'; Expect = 'usage: atomacode \[FOLDER\]' },
    @{ Args = '--no-such-option'; Expect = 'unknown option --no-such-option' }
)
foreach ($c in $checks) {
    $r = Invoke-Installed $c.Args
    if ($r.Code -ne 2 -or $r.Text -notmatch $c.Expect) {
        throw "smoke: '$($c.Args)' exited $($r.Code) with: $($r.Text)"
    }
    Write-Host "smoke: $($c.Args) ok"
}

# The MCP bridge (ADR 0017): with no window to reach it answers the handshake itself.
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = $Exe
$psi.Arguments = '--mcp-stdio'
$psi.UseShellExecute = $false
$psi.RedirectStandardInput = $true
$psi.RedirectStandardOutput = $true
$psi.EnvironmentVariables.Remove('ATOMACODE_MCP_PORT')
$psi.EnvironmentVariables.Remove('ATOMACODE_MCP_TOKEN')
$p = [System.Diagnostics.Process]::Start($psi)
$out = $p.StandardOutput.ReadToEndAsync()
$p.StandardInput.WriteLine('{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}')
$p.StandardInput.WriteLine('{"jsonrpc":"2.0","id":2,"method":"tools/list"}')
$p.StandardInput.Close()
if (-not $p.WaitForExit(30000)) {
    $p.Kill()
    throw "smoke: '$Exe --mcp-stdio' did not exit within 30 s"
}
$text = $out.Result
if ($p.ExitCode -ne 0 -or $text -notmatch '"serverInfo"' -or $text -notmatch '"get_diagnostics"') {
    throw "smoke: '--mcp-stdio' exited $($p.ExitCode) with: $text"
}
Write-Host "smoke: --mcp-stdio handshake ok"

# The bundled luau-lsp (ADR 0012): where AtomaCode looks for it, at the pinned version.
$pinned = (Get-Content (Join-Path $PSScriptRoot '..\installer\luau-lsp.txt') | Where-Object { $_ -like 'version=*' }) -replace '^version=', ''
$dir = Split-Path -Parent $Exe
$name = if ($IsWindows -or $env:OS -eq 'Windows_NT') { 'luau-lsp.exe' } else { 'luau-lsp' }
$lsp = @((Join-Path $dir $name), (Join-Path $dir "../lib/atomacode/$name")) | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
if (-not $lsp) { throw "smoke: no bundled $name next to $Exe or in ../lib/atomacode" }
$r = Invoke-Installed '--version' $lsp
if ($r.Code -ne 0 -or $r.Text.Trim() -ne $pinned) {
    throw "smoke: '$lsp --version' exited $($r.Code) with: $($r.Text) (want $pinned)"
}
Write-Host "smoke: bundled luau-lsp $pinned ok"

# The terminal's console host (ADR 0013, amended): Windows only, beside the program, where
# the terminal loads it from, at the pinned version.
if ($IsWindows -or $env:OS -eq 'Windows_NT') {
    $pinned = (Get-Content (Join-Path $PSScriptRoot '..\installer\conpty.txt') | Where-Object { $_ -like 'version=*' }) -replace '^version=', ''
    foreach ($name in 'conpty.dll', 'OpenConsole.exe') {
        $file = Join-Path $dir $name
        if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw "smoke: no bundled $name next to $Exe" }
        $found = (Get-Item -LiteralPath $file).VersionInfo.ProductVersion
        if ($found -ne $pinned) { throw "smoke: $file is version $found (want $pinned)" }
    }
    Write-Host "smoke: bundled console host $pinned ok"
}
Write-Host "smoke: $Exe passed"
