$ErrorActionPreference = 'Stop'
$temp = [IO.Directory]::CreateTempSubdirectory('wxele-retention-')
try {
    $scripts = [IO.Directory]::CreateDirectory((Join-Path $temp.FullName 'scripts'))
    $output = [IO.Directory]::CreateDirectory((Join-Path $temp.FullName 'dist/build'))
    $script = Join-Path $scripts.FullName 'prune-packages.ps1'
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'prune-packages.ps1') -Destination $script
    $old = Join-Path $output.FullName 'wxele-0.1.0-windows-x64.zip'
    $recent = Join-Path $output.FullName 'wxele-0.1.0-linux-x64.tar.gz'
    $other = Join-Path $output.FullName 'personal.zip'
    $bundle = Join-Path $output.FullName 'wxele-0.1.0-windows-x64'
    [void][IO.Directory]::CreateDirectory($bundle)
    foreach ($path in @($old, $recent, $other)) { [IO.File]::WriteAllText($path, 'test') }
    foreach ($name in @('LICENSE', 'README.md', 'wxele.exe', 'keep.txt')) {
        [IO.File]::WriteAllText((Join-Path $bundle $name), 'test')
    }
    # Advance time only in the temporary copy. Unix birth times can be immutable.
    $source = [IO.File]::ReadAllText($script)
    $stamp = [datetime]::UtcNow.AddMinutes(1)
    [IO.File]::SetLastWriteTimeUtc($old, $stamp)
    $stamp = [IO.File]::GetLastWriteTimeUtc($old)
    [IO.File]::SetLastWriteTimeUtc($recent, $stamp.AddDays(2))
    function Set-TestClock([datetime]$now) {
        $clock = '[datetime]::new(' + $now.Ticks + ', [DateTimeKind]::Utc)'
        [IO.File]::WriteAllText($script, $source.Replace('[datetime]::UtcNow', $clock))
    }
    foreach ($hours in @(239, 240)) {
        Set-TestClock $stamp.AddHours($hours)
        & $script -Apply
        if (!(Test-Path -LiteralPath $old)) { throw "Removed archive at $hours hours" }
    }
    Set-TestClock $stamp.AddHours(241)
    & $script
    if (!(Test-Path -LiteralPath $old)) { throw 'Preview modified an archive' }
    & $script -Apply
    if (Test-Path -LiteralPath $old) { throw 'Expired archive survived' }
    foreach ($path in @($recent, $other, (Join-Path $bundle 'keep.txt'))) {
        if (!(Test-Path -LiteralPath $path)) { throw "Unexpected removal: $path" }
    }
    [IO.File]::Delete((Join-Path $bundle 'keep.txt'))
    & $script -Apply
    if (Test-Path -LiteralPath $bundle) { throw 'Expired bundle survived' }
} finally {
    $temp.Delete($true)
}
