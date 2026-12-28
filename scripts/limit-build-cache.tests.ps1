# Tests for limit-build-cache.ps1, in a temporary folder. Run by ci-windows.ps1 on the agent, or:
#   docker run --rm --user 1000 -e HOME=/tmp -v "$PWD/scripts:/s:ro" mcr.microsoft.com/dotnet/sdk:10.0 pwsh /s/limit-build-cache.tests.ps1
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'limit-build-cache.ps1')

$root = Join-Path ([IO.Path]::GetTempPath()) ('limit-build-cache-' + [guid]::NewGuid().ToString('N'))
$cache = Join-Path (Join-Path $root 'cargo-target') 'app'
$tiny = 1KB / 1GB
$script:free = 100GB
function Get-FreeBytes([string]$Path) { return $script:free }

function Reset-Cache {
    if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force }
    foreach ($d in 'debug/deps', 'release', '.hidden') {
        New-Item -ItemType Directory -Force -Path (Join-Path $cache $d) | Out-Null
        [IO.File]::WriteAllBytes((Join-Path (Join-Path $cache $d) 'a.rlib'), (New-Object byte[] 2048))
    }
    Set-Content -Path (Join-Path $root 'cargo-target/neighbour.txt') -Value 'keep'
    $script:free = 100GB
}
function Count-Files { return @(Get-ChildItem -LiteralPath $cache -Recurse -Force -File).Count }
function Assert([bool]$ok, [string]$what) {
    if (-not $ok) { throw "FAILED: $what" }
    Write-Host "ok: $what"
}
function Assert-Refused([string]$path, [string]$allowed, [string]$what) {
    $refused = $false
    try { Limit-BuildCache -Path $path -Allowed $allowed -MaxGB 0 } catch { $refused = "$_" -match 'refusing' }
    Assert ($refused -and (Count-Files) -eq 3) $what
}

try {
    Reset-Cache
    Limit-BuildCache -Path $cache -Allowed $cache
    Assert ((Count-Files) -eq 3) 'a small cache on a drive with space is kept'

    Limit-BuildCache -Path $cache -Allowed $cache -MaxGB $tiny
    Assert ((Count-Files) -eq 0 -and (Test-Path -LiteralPath $cache)) 'a cache over the limit is emptied, the folder stays'
    Assert (Test-Path -LiteralPath (Join-Path $root 'cargo-target/neighbour.txt')) 'files next to the cache are kept'

    Reset-Cache
    $script:free = 39GB
    Limit-BuildCache -Path $cache -Allowed $cache
    Assert ((Count-Files) -eq 0) 'a drive that is low on space empties the cache'

    Reset-Cache
    $script:free = $null
    Limit-BuildCache -Path $cache -Allowed $cache
    Assert ((Count-Files) -eq 3) 'unknown free space does not empty the cache'

    Assert-Refused '' '' 'an empty path is refused'
    Assert-Refused '' $cache 'an empty path is refused when a cache is allowed'
    Assert-Refused (Join-Path $root 'cargo-target') $cache 'the parent folder is refused'
    Assert-Refused $cache $BuildCacheDir 'a folder other than the fixed one is refused'
    Assert-Refused $root $root 'a folder outside cargo-target is refused'
    $dots = Join-Path $cache '../../cargo-target/app'
    Assert-Refused $dots $dots 'a path with .. is refused'

    Remove-Item -LiteralPath $root -Recurse -Force
    Limit-BuildCache -Path $cache -Allowed $cache
    Assert (-not (Test-Path -LiteralPath $cache)) 'a missing cache is not an error'

    # A file that cannot be deleted: open (Windows), or in a read-only folder (elsewhere, not as root).
    Reset-Cache
    $open = $null
    if ($env:OS -eq 'Windows_NT') {
        $open = [IO.File]::Open((Join-Path $cache 'release/a.rlib'), 'Open', 'Read', 'None')
    } else {
        chmod 555 (Join-Path $cache 'release')
    }
    try {
        Limit-BuildCache -Path $cache -Allowed $cache -MaxGB $tiny
        Assert ((Count-Files) -eq 1) 'a file that cannot be deleted is left and does not stop the clean-up'
    } finally {
        if ($open) { $open.Dispose() } else { chmod 755 (Join-Path $cache 'release') }
    }
} finally {
    if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force }
}
Write-Host 'limit-build-cache: all tests passed'
