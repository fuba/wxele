#Requires -Version 7.0

param(
    [Parameter(Mandatory, Position = 0)]
    [ValidateSet('build', 'check', 'test', 'clippy', 'run')]
    [string]$Command,

    [switch]$PreferCachedBuild,

    [Parameter(ValueFromRemainingArguments, Position = 1)]
    [string[]]$CargoArguments = @()
)

$ErrorActionPreference = 'Stop'
$workspace = (Resolve-Path -LiteralPath (Split-Path -Parent $PSScriptRoot)).Path
$target = Join-Path $workspace 'target'
$wslArguments = @('--exec')
if ($env:WXELE_CARGO_WSL_DISTRO) {
    if (!$env:WXELE_CARGO_WSL_TARGET -or $env:WXELE_CARGO_WSL_DISTRO -match '[\r\n]' -or
        [string]::IsNullOrWhiteSpace($env:WXELE_CARGO_WSL_DISTRO)) {
        throw 'WXELE_CARGO_WSL_DISTRO requires WXELE_CARGO_WSL_TARGET and a WSL distribution name.'
    }
    $wslArguments = @('--distribution', $env:WXELE_CARGO_WSL_DISTRO, '--exec')
}
$wslCacheDirs = @()
if ($env:WXELE_CARGO_WSL_CACHE_DIRS) {
    if (!$env:WXELE_CARGO_WSL_TARGET) {
        throw 'WXELE_CARGO_WSL_CACHE_DIRS requires WXELE_CARGO_WSL_TARGET.'
    }
    $wslCacheDirs = $env:WXELE_CARGO_WSL_CACHE_DIRS.Split(':')
    foreach ($path in $wslCacheDirs) {
        if ($path -notmatch '^/.+' -or $path -match '[\r\n]') {
            throw 'WXELE_CARGO_WSL_CACHE_DIRS requires existing absolute Linux directories.'
        }
    }
}
$cacheDirs = @()
$cargoRoot = if ($env:CARGO_HOME) {
    [IO.Path]::GetFullPath($env:CARGO_HOME, $workspace)
} else {
    Join-Path ([Environment]::GetFolderPath([Environment+SpecialFolder]::UserProfile)) '.cargo'
}
$optionalCacheCount = 0
if ($env:WXELE_CARGO_CACHE_DIRS) {
    $requestedCaches = $env:WXELE_CARGO_CACHE_DIRS.Split([IO.Path]::PathSeparator)
} else {
    $requestedCaches = @((Join-Path $cargoRoot 'registry'), (Join-Path $cargoRoot 'git'))
    $optionalCacheCount = $requestedCaches.Count
}
if ($env:WXELE_CARGO_EXTRA_CACHE_DIRS) {
    $requestedCaches += $env:WXELE_CARGO_EXTRA_CACHE_DIRS.Split([IO.Path]::PathSeparator)
}
for ($index = 0; $index -lt $requestedCaches.Count; $index++) {
    $path = $requestedCaches[$index]
    if (![IO.Path]::IsPathFullyQualified($path)) {
        throw 'WXELE_CARGO_CACHE_DIRS and WXELE_CARGO_EXTRA_CACHE_DIRS require existing absolute directories.'
    }
    $directory = Get-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
    if (($index -ge $optionalCacheCount -and !$directory) -or
        ($directory -and (!$directory.PSIsContainer -or $directory.Attributes -band [IO.FileAttributes]::ReparsePoint))) {
        throw "Unexpected Cargo cache directory: $path"
    }
    $absolutePath = if ($directory) { $directory.FullName } else { $path }
    $prefix = $absolutePath.TrimEnd([IO.Path]::DirectorySeparatorChar) + [IO.Path]::DirectorySeparatorChar
    foreach ($other in @($target) + $cacheDirs) {
        $otherPrefix = $other.TrimEnd([IO.Path]::DirectorySeparatorChar) + [IO.Path]::DirectorySeparatorChar
        if ($prefix.StartsWith($otherPrefix, [StringComparison]::OrdinalIgnoreCase) -or
            $otherPrefix.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) {
            throw 'Cargo target and cache directories must be disjoint.'
        }
    }
    $cacheDirs += $absolutePath
}
$totalBudgetBytes = 5000000000L
$reservedBytes = 0L
if ($env:WXELE_CARGO_RESERVED_BYTES -and
    (-not [long]::TryParse($env:WXELE_CARGO_RESERVED_BYTES, [Globalization.NumberStyles]::None,
        [Globalization.CultureInfo]::InvariantCulture, [ref]$reservedBytes) -or
        $reservedBytes -ge $totalBudgetBytes)) {
    throw 'WXELE_CARGO_RESERVED_BYTES must be an integer from 0 through 4999999999.'
}
$buildDirConfig = 'build.build-dir=' + (ConvertTo-Json -InputObject $target -Compress)
$outputOptions = @('--target-dir', $target, '--config', $buildDirConfig)

function Enter-WslBuildLock {
    param([string]$WslTarget)

    if (-not $IsWindows -or $WslTarget -notmatch '^/.+/target/?$' -or $WslTarget -match '[\r\n]') {
        throw 'WXELE_CARGO_WSL_TARGET must be the absolute Linux path to a workspace target directory.'
    }
    $startInfo = [Diagnostics.ProcessStartInfo]::new('wsl.exe')
    $startInfo.UseShellExecute = $false
    $startInfo.CreateNoWindow = $true
    $startInfo.RedirectStandardInput = $true
    $startInfo.RedirectStandardOutput = $true
    $holdLock = 'set -e; target=${1%/}; parent=$(realpath -e -- "${target%/*}"); test -d "$parent"; target="$parent/target"; test ! -L "$target"; if test -e "$target"; then test -d "$target"; fi; exec 9>>"$parent/.wxele-cargo-build.lock"; flock 9; printf "locked\n"; cat >/dev/null'
    foreach ($argument in ($wslArguments + @('bash', '-c', $holdLock, 'wxele', $WslTarget))) {
        $startInfo.ArgumentList.Add($argument)
    }
    $process = [Diagnostics.Process]::Start($startInfo)
    try {
        $ready = $process.StandardOutput.ReadLineAsync()
        if (-not $ready.Wait(1000)) {
            Write-Host 'Waiting for the WSL workspace Cargo lock.'
        }
        if ($ready.GetAwaiter().GetResult() -ne 'locked') {
            throw 'Could not acquire the WSL workspace Cargo lock.'
        }
        return $process
    } catch {
        $process.StandardInput.Close()
        $process.Dispose()
        throw
    }
}

function Get-TargetBudget {
    param([switch]$Report)

    $wslBytes = 0L
    $wslCacheBytes = 0L
    $wslTarget = $env:WXELE_CARGO_WSL_TARGET
    if ($wslTarget) {
        if (-not $IsWindows -or -not $wslTarget.StartsWith('/') -or $wslTarget -match '[\r\n]') {
            throw 'WXELE_CARGO_WSL_TARGET must be an absolute Linux path used from Windows.'
        }
        # A nonzero native exit is handled by the retry loop.
        $PSNativeCommandUseErrorActionPreference = $false
        $measured = $false
        for ($attempt = 1; $attempt -le 3; $attempt++) {
            # Match Linux's conservative accounting for a target managed by the other host.
            $measureTarget = @'
set -e
target=${1%/}
shift
test ! -L "$target"
target=$(realpath -m -- "$target")
optional=false
if (( $# == 0 )); then
    cargo_root=${CARGO_HOME:-"$HOME/.cargo"}
    [[ "$cargo_root" == /* ]] || cargo_root="${target%/*}/$cargo_root"
    set -- "$cargo_root/registry" "$cargo_root/git"
    optional=true
fi
measure() {
    local apparent allocated
    apparent=$(du --count-links --bytes --summarize -- "$1") || return 1
    allocated=$(du --count-links --block-size=1 --summarize -- "$1") || return 1
    apparent=${apparent%%[[:space:]]*}
    allocated=${allocated%%[[:space:]]*}
    [[ "$apparent" =~ ^[0-9]+$ && "$allocated" =~ ^[0-9]+$ ]] || return 1
    printf '%s' "$((apparent > allocated ? apparent : allocated))"
}
target_bytes=0
if test -e "$target"; then
    test -d "$target"
    target_bytes=$(measure "$target")
fi
cache_bytes=0
directories=("$target")
for path do
    if "$optional" && [[ ! -e "$path" && ! -L "$path" ]]; then
        continue
    fi
    cache=$(realpath -e -- "$path")
    test -d "$cache" && test "$cache" != / || exit 1
    for directory in "${directories[@]}"; do
        if [[ "$cache" == "$directory" || "$cache" == "$directory/"* || "$directory" == "$cache/"* ]]; then
            exit 1
        fi
    done
    directories+=("$cache")
    bytes=$(measure "$cache")
    cache_bytes=$((cache_bytes + bytes))
done
printf '%s %s\n' "$target_bytes" "$cache_bytes"
'@
            $measurement = & wsl.exe @wslArguments bash -c $measureTarget wxele $wslTarget @wslCacheDirs 2>&1
            if ($LASTEXITCODE -eq 0 -and $measurement -is [string] -and
                $measurement -match '^(\d+) (\d+)$' -and
                [long]::TryParse($Matches[1], [ref]$wslBytes) -and
                [long]::TryParse($Matches[2], [ref]$wslCacheBytes)) {
                $measured = $true
                break
            }
            if ($attempt -lt 3) { Start-Sleep -Milliseconds 200 }
        }
        if (-not $measured) {
            throw 'Could not measure the configured WSL Cargo directories. WSL target and cache directories must exist or be an uncreated target, and must be disjoint.'
        }
    }
    $cacheBytes = $wslCacheBytes
    foreach ($cache in $cacheDirs) { $cacheBytes += Get-TargetBytes -Path $cache }
    $remaining = [Math]::Max(0L, $totalBudgetBytes - $reservedBytes - $wslBytes - $cacheBytes)
    if ($wslTarget -and $Report) {
        Write-Host ("WSL Cargo target: {0:N2} GB." -f ($wslBytes / 1e9))
    }
    if ($Report -and ($wslTarget -or $cacheDirs.Count)) {
        Write-Host ("Additional cache: {0:N2} GB. Remaining workspace budget is {1:N2} GB." -f ($cacheBytes / 1e9), ($remaining / 1e9))
    }
    return $remaining
}

function Get-TargetBytes {
    param([int]$Retries = 3, [string]$Path = $target)
    $options = [IO.EnumerationOptions]::new()
    $options.RecurseSubdirectories = $true
    $options.IgnoreInaccessible = $false
    $options.AttributesToSkip = [IO.FileAttributes]::ReparsePoint
    $bytes = 0L
    try {
        if (-not (Test-Path -LiteralPath $Path)) { return 0L }
        $directory = Get-Item -LiteralPath $Path -Force
        if (-not $directory.PSIsContainer -or $directory.FullName -ne $Path -or
            ($directory.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Unexpected Cargo cache or target path: $Path"
        }
        # FileInfo from enumeration already carries the size reported by the filesystem.
        foreach ($file in $directory.EnumerateFiles('*', $options)) {
            $bytes += $file.Length
        }
    } catch {
        # On Windows a disappearing rustc directory can also briefly deny access.
        for ($cause = $_.Exception; $null -ne $cause; $cause = $cause.InnerException) {
            if ($Retries -gt 0 -and ($cause -is [Management.Automation.ItemNotFoundException] -or
                $cause -is [IO.FileNotFoundException] -or
                $cause -is [IO.DirectoryNotFoundException] -or
                $cause -is [UnauthorizedAccessException] -or
                $cause.HResult -in @(-2147024894, -2147024893))) {
                Start-Sleep -Milliseconds 50
                return Get-TargetBytes -Retries ($Retries - 1) -Path $Path
            }
        }
        throw
    }
    return [long]$bytes
}

function Clear-OverBudgetTarget {
    param([string[]]$Arguments = @())

    $bytes = Get-TargetBytes
    if ($bytes -le $limitBytes) { return $false }
    Write-Host ("Cargo target is {0:N2} GB. Cleaning wxele artifacts to stay within its {1:N2} GB budget." -f ($bytes / 1e9), ($limitBytes / 1e9))
    if ($Arguments.Count) {
        $scope = Get-CargoCleanupScope -Arguments $Arguments
        $cleanTargets = $scope.Targets
        if (Clear-IdleTargetsForBuild -Arguments $Arguments -CleanTargets $cleanTargets) {
            if ((Get-TargetBytes) -le $limitBytes) { return $true }
        }
        & cargo clean @outputOptions --package wxele --profile $scope.Profile @cleanTargets | Out-Host
        if ($LASTEXITCODE -eq 0 -and (Get-TargetBytes) -le $limitBytes) { return $true }
    }
    & cargo clean @outputOptions --package wxele | Out-Host
    if ($LASTEXITCODE -eq 0 -and (Get-TargetBytes) -le $limitBytes) { return $true }
    Write-Host 'Cleaning the remaining Cargo target because project cleanup did not meet the budget.'
    & cargo clean @outputOptions | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'Cargo cache cleanup failed' }
    return $true
}

function Assert-ManagedCargoArguments {
    param([string[]]$Arguments)
    # Only Cargo's arguments control output directories. Preserve application
    # and test-runner arguments after the separator as written.
    $separator = [Array]::IndexOf($Arguments, '--')
    if ($separator -lt 0) { $separator = $Arguments.Length }
    for ($i = 1; $i -lt $separator; $i++) {
        if ($Arguments[$i] -match '^--(?:target-dir|build-dir|artifact-dir|out-dir)(?:=|$)') {
            throw "$($Arguments[$i]) conflicts with the managed Cargo target directory: $target"
        }
    }
}

function Invoke-MonitoredCargo {
    param([string[]]$Arguments)

    $separator = [Array]::IndexOf($Arguments, '--')
    if ($separator -lt 0) { $separator = $Arguments.Length }
    Prepare-TargetCapacity -Arguments $Arguments

    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = (Get-Command cargo -CommandType Application).Source
    $start.WorkingDirectory = $workspace
    $start.UseShellExecute = $false
    if ($IsWindows -and $Arguments[0] -ne 'run') {
        $start.CreateNoWindow = $true
    }
    for ($i = 0; $i -lt $Arguments.Length; $i++) {
        if ($i -eq $separator) {
            foreach ($option in $outputOptions) { $start.ArgumentList.Add($option) }
        }
        $start.ArgumentList.Add($Arguments[$i])
    }
    if ($separator -eq $Arguments.Length) {
        foreach ($option in $outputOptions) { $start.ArgumentList.Add($option) }
    }

    $process = [Diagnostics.Process]::Start($start)
    $wslPoll = [Diagnostics.Stopwatch]::StartNew()
    try {
        while (-not $process.WaitForExit(500)) {
            if (($env:WXELE_CARGO_WSL_TARGET -or $cacheDirs.Count) -and $wslPoll.ElapsedMilliseconds -ge 5000) {
                $limitBytes = Get-TargetBudget
                $wslPoll.Restart()
            }
            if ($limitBytes -eq 0 -or (Get-TargetBytes) -gt $limitBytes) {
                throw "Cargo exceeded its $limitBytes byte target budget and was stopped."
            }
        }
        return $process.ExitCode
    } finally {
        try {
            if (-not $process.HasExited) {
                try {
                    $process.Kill($true)
                } catch [InvalidOperationException] {
                    if (-not $process.HasExited) { throw }
                }
                $process.WaitForExit()
            }
            try {
                if ($env:WXELE_CARGO_WSL_TARGET -or $cacheDirs.Count) { $limitBytes = Get-TargetBudget }
            } finally {
                $cleaned = Clear-OverBudgetTarget -Arguments $Arguments
            }
            if ($cleaned) {
                throw "Cargo exceeded its $limitBytes byte target budget. Its generated output was cleaned."
            }
            if ($limitBytes -eq 0) { throw 'Other reserved build output has used the entire 5 GB budget.' }
        } finally {
            $process.Dispose()
        }
    }
}

function Test-DefaultSuiteArguments {
    # Target selectors and arguments for individual test binaries go to Cargo unchanged.
    $remaining = $CargoArguments -join ' '
    return $remaining -match '^(?:(?:--locked|--offline|--frozen|--quiet|-q|-j\s+[1-9]\d*|--jobs\s+[1-9]\d*)(?:\s+|$))*$'
}

function Invoke-TestBatch {
    param([string[]]$Selectors)

    return (Invoke-MonitoredCargo -Arguments (@('test') + $CargoArguments + $Selectors))
}

function Clear-UnusedCrossTargets {
    param([string[]]$Keep = @())

    $directories = @(Get-ChildItem -LiteralPath $target -Directory -ErrorAction SilentlyContinue |
        Where-Object { $_.Name.Contains('-') -and -not ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) })
    if (!$directories.Count) { return }
    $triples = & rustc --print target-list
    if ($LASTEXITCODE -ne 0) { throw 'Cannot determine Rust target names.' }
    foreach ($directory in $directories) {
        if ($directory.Name -cnotin $triples -or $directory.Name -cin $Keep) { continue }
        $path = Join-Path $target $directory.Name
        if ($directory.FullName -cne $path) { throw "Unexpected Cargo target path: $path" }
        Write-Host "Reclaiming unused Cargo output for $($directory.Name)."
        $buildDir = 'build.build-dir=' + (ConvertTo-Json -InputObject $path -Compress)
        & cargo clean --target-dir $path --config $buildDir | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "Cannot clean unused Cargo output for $($directory.Name)." }
    }
}

function Test-ImplicitHostTarget {
    param([string[]]$Arguments)
    if ($env:CARGO_BUILD_TARGET) { return $false }
    foreach ($argument in $Arguments) {
        if ($argument -eq '--') { break }
        if ($argument -match '^--config(?:=|$)') { return $false }
    }
    $directories = @($cargoRoot)
    for ($directory = [IO.DirectoryInfo]::new($workspace); $directory; $directory = $directory.Parent) {
        $directories += Join-Path $directory.FullName '.cargo'
    }
    foreach ($directory in $directories) {
        if ((Test-Path -LiteralPath (Join-Path $directory 'config')) -or
            (Test-Path -LiteralPath (Join-Path $directory 'config.toml'))) { return $false }
    }
    return $true
}

function Get-CargoCleanupScope {
    param([string[]]$Arguments)

    $profile = if ($Arguments[0] -eq 'test') { 'test' } else { 'dev' }
    $cleanTargets = @()
    for ($i = 1; $i -lt $Arguments.Length -and $Arguments[$i] -ne '--'; $i++) {
        if ($Arguments[$i] -in @('--release', '-r')) { $profile = 'release' }
        elseif ($Arguments[$i] -eq '--profile' -and $i + 1 -lt $Arguments.Length) {
            $profile = $Arguments[++$i]
        }
        elseif ($Arguments[$i].StartsWith('--profile=')) {
            $profile = $Arguments[$i].Substring(10)
        }
        elseif ($Arguments[$i] -eq '--target' -and $i + 1 -lt $Arguments.Length) {
            $cleanTargets += @('--target', $Arguments[++$i])
        }
        elseif ($Arguments[$i].StartsWith('--target=')) {
            $cleanTargets += @('--target', $Arguments[$i].Substring(9))
        }
    }
    return @{ Profile = $profile; Targets = $cleanTargets }
}

function Clear-IdleTargetsForBuild {
    param([string[]]$Arguments, [string[]]$CleanTargets)

    $explicitTargets = @($CleanTargets | Where-Object { $_ -cne '--target' })
    if ($explicitTargets.Count) {
        if ($explicitTargets -cnotmatch '^[a-z0-9_]+(-[a-z0-9_]+)+$') { return $false }
    } elseif (!(Test-ImplicitHostTarget -Arguments $Arguments)) {
        return $false
    }
    Clear-UnusedCrossTargets -Keep $explicitTargets
    return $true
}

function Prepare-TargetCapacity {
    param([string[]]$Arguments)

    if ($env:WXELE_CARGO_WSL_TARGET -or $cacheDirs.Count) { $limitBytes = Get-TargetBudget }
    $cleanupBytes = [Math]::Min(3700000000L, [long]($limitBytes * 0.74))
    $bytes = Get-TargetBytes
    if ($limitBytes -eq 0) { throw 'Other reserved build output has used the entire 5 GB budget.' }
    # A cached test does not need linker headroom. Keep the hard limit for
    # any work Cargo chooses to do, including rebuilding a stale test.
    if ($Arguments[0] -eq 'test' -and $bytes -le $limitBytes) {
        $separator = [Array]::IndexOf($Arguments, '--')
        if ($separator -lt 0) { $separator = $Arguments.Length }
        if ($Arguments[0..($separator - 1)] -cnotcontains '--no-run') { return }
    }
    $hostRelease = $Arguments[0] -eq 'build' -and $Arguments -contains '--release' -and
        !($Arguments -match '^--target(?:=|$)') -and (Test-ImplicitHostTarget -Arguments $Arguments)
    if ($hostRelease -and ($limitBytes -lt 3700000000L -or $bytes -ge $cleanupBytes)) {
        # A cold host release can need the remaining capacity even when idle
        # cross-target caches have not crossed the general cleanup threshold.
        Clear-UnusedCrossTargets
        $bytes = Get-TargetBytes
    }
    # An existing executable can be stale. Leave room for Cargo to relink it
    # when the host and another target share a tight budget.
    $linkHeadroom = [Math]::Min(256000000L, [long]($limitBytes * 0.20))
    if ($PreferCachedBuild -and $hostRelease -and ($limitBytes - $bytes) -ge $linkHeadroom) {
        $hostBinary = if ($IsWindows) { 'wxele.exe' } else { 'wxele' }
        if (Test-Path -LiteralPath (Join-Path $target "release/$hostBinary") -PathType Leaf) {
            return
        }
    }
    if ($bytes -ge $cleanupBytes) {
        $scope = Get-CargoCleanupScope -Arguments $Arguments
        $profile = $scope.Profile
        $cleanTargets = $scope.Targets
        $explicitTargets = @($cleanTargets | Where-Object { $_ -cne '--target' })
        if (!$hostRelease -and (Clear-IdleTargetsForBuild -Arguments $Arguments -CleanTargets $cleanTargets)) {
            $bytes = Get-TargetBytes
            if ($bytes -lt $cleanupBytes) { return }
        }
        Write-Host ("Cargo target is {0:N2} GB. Cleaning wxele {1} artifacts to leave build headroom." -f ($bytes / 1e9), $profile)
        & cargo clean @outputOptions --package wxele --profile $profile @cleanTargets | Out-Host
        if ($LASTEXITCODE -ne 0) { throw 'Cargo project artifact cleanup failed' }
        $crossCheckHeadroom = [Math]::Min(384000000L, [long]($limitBytes * 0.20))
        if ($Arguments[0] -eq 'check' -and $profile -ceq 'release' -and
            $explicitTargets.Count -and !($explicitTargets -cnotmatch '^[a-z0-9_]+(-[a-z0-9_]+)+$') -and
            (Test-ImplicitHostTarget -Arguments $Arguments) -and
            ($limitBytes - (Get-TargetBytes)) -lt $crossCheckHeadroom) {
            # Free the previous host link before starting the foreign check.
            # Unlike a full clean, this leaves the host dependency cache reusable.
            Write-Host 'Reclaiming wxele host release artifacts for the cross-target check.'
            & cargo clean @outputOptions --package wxele --profile release | Out-Host
            if ($LASTEXITCODE -ne 0) { throw 'Cargo host release artifact cleanup failed' }
        }
        # The headroom threshold is for project artifacts. Dependencies can
        # already exceed it on their own, especially with a second platform
        # sharing the budget. Reuse them while the monitored build can fit.
        if ((Get-TargetBytes) -ge $limitBytes) {
            & cargo clean @outputOptions | Out-Host
            if ($LASTEXITCODE -ne 0) { throw 'Cargo cache cleanup failed' }
        }
    }
}

function Invoke-DefaultTestSuite {
    $code = Invoke-TestBatch -Selectors @('--lib', '--bins', '--examples')
    if ($code -ne 0) { return $code }

    $tests = @(Get-ChildItem -LiteralPath (Join-Path $workspace 'tests') -File -Filter '*.rs' |
        Sort-Object BaseName)
    for ($start = 0; $start -lt $tests.Count; $start += 6) {
        $selectors = @(
            foreach ($test in ($tests | Select-Object -Skip $start -First 6)) {
                '--test'
                $test.BaseName
            }
        )
        $code = Invoke-TestBatch -Selectors $selectors
        if ($code -ne 0) { return $code }
    }
    return (Invoke-TestBatch -Selectors @('--doc'))
}

$workspaceKey = $workspace
if ($IsWindows) { $workspaceKey = $workspaceKey.ToUpperInvariant() }
$workspaceHash = [Convert]::ToHexString(
    [Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($workspaceKey))
)
$buildLock = [Threading.Mutex]::new($false, "wxele-cargo-$workspaceHash")
$lockAcquired = $false
$wslLock = $null
Push-Location -LiteralPath $workspace
try {
    Assert-ManagedCargoArguments -Arguments (@($Command) + $CargoArguments)
    try {
        if (-not $buildLock.WaitOne(0)) {
            Write-Host 'Waiting for the other workspace Cargo command to finish.'
            $null = $buildLock.WaitOne()
        }
        $lockAcquired = $true
    } catch [Threading.AbandonedMutexException] {
        $lockAcquired = $true
    }
    if ($env:WXELE_CARGO_WSL_TARGET) {
        $wslLock = Enter-WslBuildLock $env:WXELE_CARGO_WSL_TARGET
    }
    $limitBytes = Get-TargetBudget -Report
    if ($limitBytes -eq 0) { throw 'Other reserved build output has used the entire 5 GB budget.' }
    $null = Clear-OverBudgetTarget -Arguments (@($Command) + $CargoArguments)
    if ($Command -eq 'test' -and (Test-DefaultSuiteArguments)) {
        exit (Invoke-DefaultTestSuite)
    }
    if ($Command -eq 'test') {
        exit (Invoke-TestBatch -Selectors @())
    }
    exit (Invoke-MonitoredCargo -Arguments (@($Command) + $CargoArguments))
} finally {
    if ($wslLock) {
        $wslLock.StandardInput.Close()
        $null = $wslLock.WaitForExit(3000)
        $wslLock.Dispose()
    }
    Pop-Location
    if ($lockAcquired) { $buildLock.ReleaseMutex() }
    $buildLock.Dispose()
}
