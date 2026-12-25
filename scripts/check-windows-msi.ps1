# Install a built .msi silently, check what it put on disk, uninstall it. Needs an elevated
# session (the package is per-machine): the release workflow's hosted runner has one.
param([Parameter(Mandatory)][string]$Msi)
$ErrorActionPreference = 'Stop'
function Msiexec([string[]]$argv) {
    $p = Start-Process msiexec.exe -ArgumentList $argv -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "msiexec $($argv -join ' ') exited with $($p.ExitCode)" }
}
$file = (Resolve-Path $Msi).Path
$exe = Join-Path $env:ProgramFiles 'arcana-app\bin\arcana-app.exe'
if (Test-Path $exe) { throw "$exe exists before the install" }
Msiexec @('/i', "`"$file`"", '/qn', '/norestart')
if (-not (Test-Path $exe)) { throw "$exe missing after the install" }
if ((Get-Item $exe).Length -lt 1MB) { throw "$exe is too small" }
Msiexec @('/x', "`"$file`"", '/qn', '/norestart')
if (Test-Path $exe) { throw "$exe still there after the uninstall" }
Write-Host "check-windows-msi: OK ($file)"
