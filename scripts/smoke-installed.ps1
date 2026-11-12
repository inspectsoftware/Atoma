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
function Invoke-Installed([string]$Arguments) {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Exe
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
Write-Host "smoke: $Exe passed"
