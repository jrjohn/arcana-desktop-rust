# Keeps the shared cargo build cache on the Windows agent within a limit. Dot-sourced by
# ci-windows.ps1. Cargo never removes old artifacts, so every dependency bump and toolchain
# change left another copy behind until the drive was full (336 GB, 2026-12-26).
# ASCII and Windows PowerShell 5.1 syntax only: the agent runs `powershell`, not `pwsh`.
# Tests: scripts/limit-build-cache.tests.ps1

# The one folder that may ever be emptied.
$BuildCacheDir = 'C:\jenkins-agent\cargo-target\arcana-desktop-rust'

function Get-FolderBytes([string]$Path) {
    $sum = (Get-ChildItem -LiteralPath $Path -Recurse -Force -File -ErrorAction SilentlyContinue |
        Measure-Object -Property Length -Sum).Sum
    if ($null -eq $sum) { return [long]0 }
    return [long]$sum
}

# $null when the drive does not report its free space.
function Get-FreeBytes([string]$Path) {
    return (Get-Item -LiteralPath $Path).PSDrive.Free
}

function Format-GB($Bytes) {
    if ($null -eq $Bytes) { return 'unknown' }
    return ('{0:N1} GB' -f ($Bytes / 1GB))
}

# Empties $Path when it is larger than $MaxGB or its drive has less than $MinFreeGB free.
# Throws for any path but $Allowed. Files in use are reported and left; they do not fail the build.
function Limit-BuildCache {
    param(
        [string]$Path,
        [string]$Allowed = $BuildCacheDir,
        [double]$MaxGB = 40,
        [double]$MinFreeGB = 40
    )
    if ([string]::IsNullOrWhiteSpace($Path) -or ($Path -cne $Allowed) -or
        ($Path -notmatch '[\\/]cargo-target[\\/][A-Za-z0-9._-]*[A-Za-z0-9]$') -or ($Path -match '\.\.')) {
        throw "build cache: refusing to clean '$Path' (only '$Allowed' may be cleaned)"
    }
    if (-not (Test-Path -LiteralPath $Path -PathType Container)) {
        Write-Host "build cache: $Path does not exist yet"
        return
    }
    if ((Get-Item -LiteralPath $Path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "build cache: refusing to clean '$Path': it is a link to another folder"
    }

    $size = Get-FolderBytes $Path
    $free = Get-FreeBytes $Path
    Write-Host "build cache: $Path is $(Format-GB $size), drive has $(Format-GB $free) free (limits: $MaxGB GB used, $MinFreeGB GB free)"
    $tooLarge = $size -gt ($MaxGB * 1GB)
    $driveLow = ($null -ne $free) -and ($free -lt ($MinFreeGB * 1GB))
    if (-not ($tooLarge -or $driveLow)) { return }

    $failed = @()
    foreach ($child in @(Get-ChildItem -LiteralPath $Path -Force -ErrorAction SilentlyContinue)) {
        # A link is not build output, and Remove-Item in PowerShell 5.1 may follow it.
        if ($child.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            Write-Host "build cache: left $($child.Name), it is a link"
            continue
        }
        $notDeleted = $null
        try {
            Remove-Item -LiteralPath $child.FullName -Recurse -Force -ErrorAction SilentlyContinue -ErrorVariable notDeleted
            if ($notDeleted) { $failed += @($notDeleted) }
        } catch {
            $failed += $_
        }
    }
    if ($failed.Count -gt 0) {
        Write-Host "build cache: $($failed.Count) item(s) could not be deleted (in use?), going on; first: $($failed[0])"
    }
    $free = Get-FreeBytes $Path
    Write-Host "build cache: now $(Format-GB (Get-FolderBytes $Path)), drive has $(Format-GB $free) free"
    if (($null -ne $free) -and ($free -lt ($MinFreeGB * 1GB))) {
        Write-Host "build cache: WARNING the drive is still low on space; something else is filling it"
    }
}
