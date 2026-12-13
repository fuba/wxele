# Only manage the repository's own dist tree. Preview by default.
[CmdletBinding()]
param([switch]$Apply)
$ErrorActionPreference = 'Stop'
$root = Join-Path (Split-Path -Parent $PSScriptRoot) 'dist'
if (-not (Test-Path -LiteralPath $root -PathType Container)) { return }
$cutoff = [datetime]::UtcNow.AddDays(-10)
$pattern = '^wxele-\d+\.\d+\.\d+-(windows|linux|macos)-(x64|arm64)(?:-\d{8}-\d{6}-[0-9a-f]{8})?$'
$allowed = @('wxele.exe','wxele','README.md','LICENSE','dependency-audit.txt','package-manifest.json',
    'install-windows-open-with.ps1','install-linux-desktop.sh','install-macos.sh','examples','fonts','third-party-licenses')
$stats = @{ bytes = [long]0; count = 0 }
function Test-LinkEntry($item) {
    return [bool]($item.Attributes -band [IO.FileAttributes]::ReparsePoint)
}
function Test-ExpiredEntry($item) {
    return $item.LastWriteTimeUtc -lt $cutoff -and $item.CreationTimeUtc -lt $cutoff
}
function Measure-ExpiredTree([IO.DirectoryInfo]$folder) {
    [long]$bytes = 0
    foreach ($entry in $folder.EnumerateFileSystemInfos()) {
        if (($entry.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $entry.LastWriteTimeUtc -ge $cutoff -or $entry.CreationTimeUtc -ge $cutoff) { return -1 }
        if ($entry -is [IO.DirectoryInfo]) {
            $size = Measure-ExpiredTree $entry
            if ($size -lt 0) { return -1 }
            $bytes += $size
        } else {
            $bytes += $entry.Length
        }
    }
    return $bytes
}
function Remove-ExpiredOutput($item, [long]$bytes) {
    $path = [IO.Path]::GetFullPath($item.FullName)
    $item.Refresh()
    if (!$item.Exists -or (Test-LinkEntry $item) -or !(Test-ExpiredEntry $item) -or
        !$path.StartsWith($prefix, [StringComparison]::Ordinal)) {
        throw "Unexpected output path: $path"
    }
    Write-Verbose "$bytes $path"
    if ($Apply) {
        if ($item -is [IO.DirectoryInfo]) {
            [IO.Directory]::Delete($path, $true)
        } else {
            [IO.File]::Delete($path)
        }
    }
    $stats.bytes += $bytes
    $stats.count++
}
function Invoke-DistributionRetention([IO.DirectoryInfo]$folder, [int]$depth) {
    if ((Test-LinkEntry $folder) -or $depth -gt 4) { return }
    foreach ($item in @($folder.EnumerateFileSystemInfos())) {
        if (Test-LinkEntry $item) { continue }
        if ($item -is [IO.DirectoryInfo]) {
            if ($item.Name -cnotmatch $pattern) {
                if ($item.Name -notlike '.wxele-package-*') {
                    Invoke-DistributionRetention $item ($depth + 1)
                }
                continue
            }
            if (!(Test-ExpiredEntry $item)) { continue }
            $names = @($item.EnumerateFileSystemInfos() | ForEach-Object { $_.Name })
            if (($names -cnotcontains 'wxele.exe' -and $names -cnotcontains 'wxele') -or
                $names -cnotcontains 'LICENSE' -or $names -cnotcontains 'README.md' -or
                @($names | Where-Object { $_ -cnotin $allowed }).Count) { continue }
            $bytes = Measure-ExpiredTree $item
            if ($bytes -ge 0) { Remove-ExpiredOutput $item $bytes }
        } elseif ($item.Name -cmatch '^(.+)\.(zip|tar\.gz)$' -and $Matches[1] -cmatch $pattern -and
            (Test-ExpiredEntry $item)) {
            Remove-ExpiredOutput $item $item.Length
        }
    }
}
$dir = Get-Item -LiteralPath $root -Force
if (Test-LinkEntry $dir) { throw 'Refusing linked dist directory' }
$prefix = $dir.FullName + [IO.Path]::DirectorySeparatorChar
Invoke-DistributionRetention $dir 0
$mode = if ($Apply) { 'Removed' } else { 'Preview' }
Write-Host "$mode $($stats.count) expired packages ($($stats.bytes) bytes). Retention: 10 days."
