#Requires -Version 7.0

param([switch]$WithWsl, [string]$WslDistribution)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
if ($WithWsl -and -not $IsWindows) { throw '-WithWsl requires Windows with WSL.' }
if ($WslDistribution -and -not $WithWsl) { throw '-WslDistribution requires -WithWsl.' }
$wslArguments = @(if ($WslDistribution) { '--distribution'; $WslDistribution }; '--exec')

$scratchPath = Join-Path ([IO.Path]::GetTempPath()) ('wxele-budget-' + [guid]::NewGuid())
$scratch = New-Item -ItemType Directory -Path $scratchPath
$wslScratch = $null
try {
    $scriptDir = $scratch.CreateSubdirectory('scripts')
    $guard = Join-Path $scriptDir.FullName 'cargo-limited.ps1'
    $cargoRoot = $scratch.CreateSubdirectory('cargo')
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'cargo-limited.ps1') -Destination $guard

    function Assert-GuardError {
        param([string]$Expected, [string]$Reserved, [string]$WslTarget = '', [string]$WslCaches = '',
            [string]$Distribution = '', [string]$ExtraCaches = '')

        $start = [Diagnostics.ProcessStartInfo]::new((Get-Process -Id $PID).Path)
        $start.UseShellExecute = $false
        $start.RedirectStandardError = $true
        $flag = if ($Expected -like '*conflicts with the managed Cargo target directory*') {
            '--target-dir=outside'
        } else {
            '--wxele-invalid-check-option'
        }
        foreach ($arg in @('-NoProfile', '-File', $guard, 'check', $flag)) {
            $start.ArgumentList.Add($arg)
        }
        $start.Environment['WXELE_CARGO_RESERVED_BYTES'] = $Reserved
        $start.Environment['WXELE_CARGO_WSL_TARGET'] = $WslTarget
        $start.Environment['WXELE_CARGO_WSL_CACHE_DIRS'] = $WslCaches
        if ($WslTarget) {
            $start.Environment['BASH_ENV'] = "$wslScratch/cargo-environment"
            $start.Environment['WSLENV'] = (@($env:WSLENV, 'BASH_ENV') -ne '') -join ':'
        }
        $start.Environment['WXELE_CARGO_WSL_DISTRO'] = if ($WslTarget -and !$Distribution) {
            $WslDistribution
        } else {
            $Distribution
        }
        $start.Environment['CARGO_HOME'] = $cargoRoot.FullName
        $null = $start.Environment.Remove('WXELE_CARGO_CACHE_DIRS')
        $start.Environment['WXELE_CARGO_EXTRA_CACHE_DIRS'] = $ExtraCaches
        $process = [Diagnostics.Process]::Start($start)
        try {
            $errorText = $process.StandardError.ReadToEnd()
            $process.WaitForExit()
            if ($process.ExitCode -eq 0 -or -not $errorText.Contains($Expected)) {
                throw "Expected error '$Expected', got '$errorText'."
            }
        } finally {
            $process.Dispose()
        }
    }

    Assert-GuardError -Expected 'conflicts with the managed Cargo target directory' -Reserved '0'
    Assert-GuardError -Expected 'WXELE_CARGO_RESERVED_BYTES must be an integer' -Reserved '5000000000'
    Assert-GuardError -Expected 'WXELE_CARGO_WSL_DISTRO requires WXELE_CARGO_WSL_TARGET' -Reserved '0' -Distribution 'Ubuntu'
    $registry = $cargoRoot.CreateSubdirectory('registry')
    $git = $cargoRoot.CreateSubdirectory('git')
    foreach ($cache in $registry, $git) {
        [IO.File]::WriteAllBytes((Join-Path $cache.FullName 'probe'), [byte[]]::new(600000))
    }
    $existingTarget = $scratch.CreateSubdirectory('target')
    $existingArtifact = Join-Path $existingTarget.FullName 'existing-artifact'
    [IO.File]::WriteAllText($existingArtifact, 'keep existing Cargo output')
    Assert-GuardError -Expected 'entire 5 GB budget' -Reserved '4999000000'
    if ([IO.File]::ReadAllText($existingArtifact) -cne 'keep existing Cargo output') {
        throw 'The target was modified when the other caches used the entire budget.'
    }
    Remove-Item -LiteralPath $existingArtifact
    [IO.Directory]::Delete($existingTarget.FullName)
    $extraCache = $scratch.CreateSubdirectory('extra cache')
    $extraProbe = Join-Path $extraCache.FullName 'probe'
    [IO.File]::WriteAllBytes($extraProbe, [byte[]]::new(600000))
    Assert-GuardError -Expected 'conflicts with the managed Cargo target directory' -Reserved '4998500000'
    Assert-GuardError -Expected 'entire 5 GB budget' -Reserved '4998500000' -ExtraCaches $extraCache.FullName
    Assert-GuardError -Expected 'must be disjoint' -Reserved '0' -ExtraCaches $registry.FullName
    Assert-GuardError -Expected 'Unexpected Cargo cache directory' -Reserved '0' -ExtraCaches (Join-Path $scratch.FullName 'missing')
    if ((Get-Item -LiteralPath $extraProbe).Length -ne 600000) { throw 'The extra Cargo cache was modified.' }
    Remove-Item -LiteralPath $extraProbe
    [IO.Directory]::Delete($extraCache.FullName)
    foreach ($cache in $registry, $git) {
        $probe = Join-Path $cache.FullName 'probe'
        if ((Get-Item -LiteralPath $probe).Length -ne 600000) { throw 'The Cargo cache was modified.' }
        Remove-Item -LiteralPath $probe
        [IO.Directory]::Delete($cache.FullName)
    }
    if ($WithWsl) {
        $wslScratch = wsl.exe @wslArguments mktemp -d /tmp/wxele-budget.XXXXXXXX
        if ($LASTEXITCODE -ne 0 -or $wslScratch -cnotmatch '^/tmp/wxele-budget\.[A-Za-z0-9]+$') {
            throw 'Could not create a WSL test directory.'
        }
        $setupWslCargoHome = @'
mkdir -p -- "$1/cargo"
printf '%s\n' 'export CARGO_HOME="${BASH_ENV%/*}/cargo"' > "$1/cargo-environment"
'@
        wsl.exe @wslArguments bash -ec $setupWslCargoHome wxele $wslScratch
        if ($LASTEXITCODE -ne 0) { throw 'Could not configure the isolated WSL Cargo home.' }
        $wslTarget = "$wslScratch/target"
        wsl.exe @wslArguments bash -ec 'mkdir -- "$1"; truncate -s 600000 -- "$1/first"' wxele $wslTarget
        if ($LASTEXITCODE -ne 0) { throw 'Could not create the WSL test file.' }
        $missingDistro = "wxele-missing-$([guid]::NewGuid().ToString('N'))"
        Assert-GuardError -Expected 'Could not acquire the WSL workspace Cargo lock' -Reserved '0' -WslTarget $wslTarget -Distribution $missingDistro
        Assert-GuardError -Expected 'conflicts with the managed Cargo target directory' -Reserved '4999000000' -WslTarget $wslTarget
        $wslCache = "$wslScratch/registry test"
        wsl.exe @wslArguments bash -ec 'mkdir -- "$1"; truncate -s 500000 -- "$1/cache"' wxele $wslCache
        if ($LASTEXITCODE -ne 0) { throw 'Could not create the WSL test cache.' }
        Assert-GuardError -Expected 'entire 5 GB budget' -Reserved '4999000000' -WslTarget $wslTarget -WslCaches $wslCache
        wsl.exe @wslArguments bash -ec 'mkdir -- "$1/registry"; truncate -s 500000 -- "$1/registry/probe"' wxele "$wslScratch/cargo"
        if ($LASTEXITCODE -ne 0) { throw 'Could not create the default WSL cache probe.' }
        Assert-GuardError -Expected 'entire 5 GB budget' -Reserved '4999000000' -WslTarget $wslTarget
        wsl.exe @wslArguments rm -- "$wslScratch/cargo/registry/probe"
        if ($LASTEXITCODE -ne 0) { throw 'Could not remove the default WSL cache probe.' }
        Assert-GuardError -Expected 'must be disjoint' -Reserved '0' -WslTarget $wslTarget -WslCaches $wslTarget
        wsl.exe @wslArguments test -f "$wslCache/cache"
        if ($LASTEXITCODE -ne 0) { throw 'The shared WSL cache file was modified.' }
        $allocatedBudget = wsl.exe @wslArguments bash -ec '
            printf x >"$2/cache"
            target=$(du --bytes --summarize -- "$1")
            apparent=$(du --bytes --summarize -- "$2")
            allocated=$(du --block-size=1 --summarize -- "$2")
            target=${target%%[[:space:]]*}
            apparent=${apparent%%[[:space:]]*}
            allocated=${allocated%%[[:space:]]*}
            test "$allocated" -gt "$apparent"
            printf "%s\n" "$((5000000000 - target - (apparent + allocated) / 2))"
        ' wxele $wslTarget $wslCache
        if ($LASTEXITCODE -ne 0) { throw 'Could not measure the allocated WSL test cache.' }
        Assert-GuardError -Expected 'entire 5 GB budget' -Reserved $allocatedBudget -WslTarget $wslTarget -WslCaches $wslCache

        wsl.exe @wslArguments ln -- "$wslTarget/first" "$wslTarget/second"
        if ($LASTEXITCODE -ne 0) { throw 'Could not create the WSL test hard link.' }
        Assert-GuardError -Expected 'entire 5 GB budget' -Reserved '4999000000' -WslTarget $wslTarget
        wsl.exe @wslArguments test "$wslTarget/first" -ef "$wslTarget/second"
        if ($LASTEXITCODE -ne 0) { throw 'The WSL target files were modified.' }
    }
    if (Test-Path -LiteralPath (Join-Path $scratch.FullName 'target')) {
        throw 'The build guard unexpectedly started Cargo.'
    }

    # Fill the target past the headroom threshold but below the hard limit.
    # A subsequent check must keep its reusable files.
    $targetDir = $scratch.CreateSubdirectory('target')
    $sourceDir = $scratch.CreateSubdirectory('src')
    $manifest = Join-Path $scratch.FullName 'Cargo.toml'
    @'
[package]
name = "wxele"
version = "0.0.0"
edition = "2024"
'@ | Set-Content -LiteralPath $manifest
    'pub fn probe() {}' | Set-Content -LiteralPath (Join-Path $sourceDir.FullName 'lib.rs')
    $probe = Join-Path $targetDir.FullName 'cache-probe'
    [IO.File]::WriteAllBytes($probe, [byte[]]::new(4000000))
    $start = [Diagnostics.ProcessStartInfo]::new((Get-Process -Id $PID).Path)
    $start.UseShellExecute = $false
    foreach ($arg in @('-NoProfile', '-File', $guard, 'check', '--offline')) {
        $start.ArgumentList.Add($arg)
    }
    $start.Environment['WXELE_CARGO_RESERVED_BYTES'] = '4995000000'
    $start.Environment['WXELE_CARGO_CACHE_DIRS'] = $cargoRoot.FullName
    $null = $start.Environment.Remove('WXELE_CARGO_EXTRA_CACHE_DIRS')
    $null = $start.Environment.Remove('WXELE_CARGO_WSL_TARGET')
    $null = $start.Environment.Remove('WXELE_CARGO_WSL_CACHE_DIRS')
    $null = $start.Environment.Remove('WXELE_CARGO_WSL_DISTRO')
    $process = [Diagnostics.Process]::Start($start)
    try {
        $process.WaitForExit()
        if ($process.ExitCode -ne 0 -or (Get-Item -LiteralPath $probe).Length -ne 4000000) {
            throw 'The build guard discarded usable cache below its limit.'
        }
    } finally {
        $process.Dispose()
    }

    # A second platform check should reclaim the idle platform cache before
    # reaching the hard limit, while retaining the host and selected output.
    $hostTriple = (& rustc -vV | Select-String '^host: ').ToString().Substring(6)
    $idleTriple = if ($hostTriple -ceq 'aarch64-apple-darwin') { 'x86_64-apple-darwin' } else { 'aarch64-apple-darwin' }
    $idle = $targetDir.CreateSubdirectory($idleTriple)
    $active = $targetDir.CreateSubdirectory($hostTriple)
    [IO.File]::WriteAllBytes((Join-Path $idle.FullName 'cache-probe'), [byte[]]::new(800000))
    $activeProbe = Join-Path $active.FullName 'cache-probe'
    [IO.File]::WriteAllBytes($activeProbe, [byte[]]::new(1024))
    $start.ArgumentList.Add("--target=$hostTriple")
    $process = [Diagnostics.Process]::Start($start)
    try {
        $process.WaitForExit()
        if ($process.ExitCode -ne 0 -or (Test-Path -LiteralPath $idle.FullName) -or
            !(Test-Path -LiteralPath $activeProbe) -or !(Test-Path -LiteralPath $probe)) {
            throw 'Cross-target cleanup did not preserve the requested and host outputs.'
        }
    } finally {
        $process.Dispose()
    }
    # Put the current target just above its hard limit. Reclaiming wxele's
    # compiled artifacts should suffice and preserve unrelated target files.
    $targetBytes = (Get-ChildItem -LiteralPath $targetDir.FullName -Recurse -Force -File |
        Measure-Object -Property Length -Sum).Sum
    $start.Environment['WXELE_CARGO_RESERVED_BYTES'] = [string][long](5000000000 - $targetBytes + 1)
    Assert-GuardError -Expected 'conflicts with the managed Cargo target directory' -Reserved $start.Environment['WXELE_CARGO_RESERVED_BYTES']
    $remainingTargetBytes = (Get-ChildItem -LiteralPath $targetDir.FullName -Recurse -Force -File |
        Measure-Object -Property Length -Sum).Sum
    if ($remainingTargetBytes -ne $targetBytes) { throw 'A rejected output override changed the target.' }
    $start.ArgumentList.Add('--wxele-invalid-check-option')
    $start.RedirectStandardError = $true
    $process = [Diagnostics.Process]::Start($start)
    try {
        $errorText = $process.StandardError.ReadToEnd()
        $process.WaitForExit()
        if ($process.ExitCode -eq 0 -or !$errorText.Contains('--wxele-invalid-check-option') -or
            !(Test-Path -LiteralPath $probe) -or !(Test-Path -LiteralPath $activeProbe)) {
            throw "Hard-limit cleanup did not preserve reusable files: $errorText"
        }
    } finally {
        $process.Dispose()
    }
    # Hard-limit recovery must also find project artifacts in a release
    # profile under an explicit target triple.
    $start.ArgumentList.RemoveAt($start.ArgumentList.Count - 1)
    $start.ArgumentList.Add('--release')
    $start.Environment['WXELE_CARGO_RESERVED_BYTES'] = '4995000000'
    $process = [Diagnostics.Process]::Start($start)
    try {
        $errorText = $process.StandardError.ReadToEnd()
        $process.WaitForExit()
        if ($process.ExitCode -ne 0) { throw "Could not populate the release target: $errorText" }
    } finally {
        $process.Dispose()
    }
    $release = Join-Path $active.FullName 'release/deps'
    if (!(Get-ChildItem -LiteralPath $release -Filter 'libwxele-*.rmeta')) {
        throw 'Expected a release artifact for the explicit target.'
    }
    $targetBytes = (Get-ChildItem -LiteralPath $targetDir.FullName -Recurse -Force -File |
        Measure-Object -Property Length -Sum).Sum
    $start.Environment['WXELE_CARGO_RESERVED_BYTES'] = [string][long](5000000000 - $targetBytes + 1)
    $start.ArgumentList.Add('--wxele-invalid-check-option')
    $process = [Diagnostics.Process]::Start($start)
    try {
        $errorText = $process.StandardError.ReadToEnd()
        $process.WaitForExit()
        if ($process.ExitCode -eq 0 -or !$errorText.Contains('--wxele-invalid-check-option') -or
            (Get-ChildItem -LiteralPath $release -Filter 'libwxele-*.rmeta' -ErrorAction SilentlyContinue) -or
            !(Test-Path -LiteralPath $probe) -or !(Test-Path -LiteralPath $activeProbe)) {
            throw "Release cleanup failed to reclaim project output while preserving reusable files: $errorText"
        }
    } finally {
        $process.Dispose()
    }
    $start.ArgumentList.RemoveAt($start.ArgumentList.Count - 1)
    # Return to the implicit host build. Cross-target output can be reclaimed
    # without discarding the host cache when Cargo has no target override.
    $start.ArgumentList.RemoveAt($start.ArgumentList.Count - 1)
    $start.ArgumentList.RemoveAt($start.ArgumentList.Count - 1)
    $start.RedirectStandardError = $false
    $start.Environment['WXELE_CARGO_RESERVED_BYTES'] = '4995000000'
    $null = $start.Environment.Remove('CARGO_BUILD_TARGET')
    $idle = $targetDir.CreateSubdirectory($idleTriple)
    [IO.File]::WriteAllBytes((Join-Path $idle.FullName 'cache-probe'), [byte[]]::new(800000))
    $start.ArgumentList.Add('--config')
    $start.ArgumentList.Add("build.target='$hostTriple'")
    $process = [Diagnostics.Process]::Start($start)
    try {
        $process.WaitForExit()
        if ($process.ExitCode -ne 0 -or !(Test-Path -LiteralPath $activeProbe)) {
            throw 'Implicit host cleanup ran despite a Cargo configuration override.'
        }
    } finally {
        $process.Dispose()
    }
    $start.ArgumentList.RemoveAt($start.ArgumentList.Count - 1)
    $start.ArgumentList.RemoveAt($start.ArgumentList.Count - 1)
    $process = [Diagnostics.Process]::Start($start)
    try {
        $process.WaitForExit()
        if ($process.ExitCode -ne 0 -or (Test-Path -LiteralPath $idle.FullName) -or !(Test-Path -LiteralPath $probe)) {
            throw 'Implicit host cleanup did not reclaim the cross-target output and retain the host files.'
        }
    } finally {
        $process.Dispose()
    }
    # Packaging can reuse a release executable, but an empty executable slot
    # must get the same preflight cleanup as a regular release build.
    $start.Environment['WXELE_CARGO_RESERVED_BYTES'] = '4984000000'
    [IO.File]::WriteAllBytes($probe, [byte[]]::new(12000000))
    'fn main() {}' | Set-Content -LiteralPath (Join-Path $sourceDir.FullName 'main.rs')
    $start.ArgumentList.Add('--release')
    $process = [Diagnostics.Process]::Start($start)
    try {
        $process.WaitForExit()
        if ($process.ExitCode -ne 0) { throw 'Could not populate the uncached host release.' }
    } finally {
        $process.Dispose()
    }
    $start.ArgumentList[3] = 'build'
    $start.ArgumentList.Insert(4, '-PreferCachedBuild')
    $start.RedirectStandardOutput = $true
    function Invoke-GuardedCargo {
        $process = [Diagnostics.Process]::Start($start)
        try {
            $output = $process.StandardOutput.ReadToEnd()
            $process.WaitForExit()
            if ($process.ExitCode -ne 0) { throw "Guarded Cargo command failed: $output" }
            return $output
        } finally {
            $process.Dispose()
        }
    }
    $output = Invoke-GuardedCargo
    $hostBinary = if ($IsWindows) { 'wxele.exe' } else { 'wxele' }
    $executable = Join-Path $targetDir.FullName "release/$hostBinary"
    if ($output -notmatch 'Cleaning wxele release artifacts' -or
        !(Test-Path -LiteralPath $executable -PathType Leaf) -or !(Test-Path -LiteralPath $probe)) {
        throw "Cold package build skipped scoped cleanup: $output"
    }
    $built = (Get-Item -LiteralPath $executable).LastWriteTimeUtc
    $targetBytes = (Get-ChildItem -LiteralPath $targetDir.FullName -Recurse -Force -File |
        Measure-Object -Property Length -Sum).Sum
    # Exercise reuse between the general cleanup threshold and the link reserve.
    $start.Environment['WXELE_CARGO_RESERVED_BYTES'] = [string][long](5000000000 - $targetBytes / 0.77)
    $output = Invoke-GuardedCargo
    if ($output -match 'Cleaning wxele release artifacts' -or
        (Get-Item -LiteralPath $executable).LastWriteTimeUtc -ne $built) {
        throw "Warm package build discarded the release executable: $output"
    }
    # A stale release file must not bypass preflight under a tight shared budget.
    $targetBytes = (Get-ChildItem -LiteralPath $targetDir.FullName -Recurse -Force -File |
        Measure-Object -Property Length -Sum).Sum
    $start.Environment['WXELE_CARGO_RESERVED_BYTES'] = [string][long](5000000000 - $targetBytes - 1000000)
    'fn main() { println!("rebuilt package"); }' | Set-Content -LiteralPath (Join-Path $sourceDir.FullName 'main.rs')
    $output = Invoke-GuardedCargo
    if ($output -notmatch 'Cleaning wxele release artifacts' -or
        !(Test-Path -LiteralPath $probe) -or (& $executable) -cne 'rebuilt package') {
        throw "Tight package rebuild did not reclaim scoped output before rebuilding: $output"
    }
    $built = (Get-Item -LiteralPath $executable).LastWriteTimeUtc
    # A cross-target cache below the usual cleanup threshold can still
    # prevent the next full host release from fitting alongside WSL.
    $idle = $targetDir.CreateSubdirectory($idleTriple)
    [IO.File]::WriteAllBytes((Join-Path $idle.FullName 'cache-probe'), [byte[]]::new(800000))
    $targetBytes = (Get-ChildItem -LiteralPath $targetDir.FullName -Recurse -Force -File |
        Measure-Object -Property Length -Sum).Sum
    $start.Environment['WXELE_CARGO_RESERVED_BYTES'] = [string][long](5000000000 - 2 * $targetBytes)
    $output = Invoke-GuardedCargo
    if ((Test-Path -LiteralPath $idle.FullName) -or !(Test-Path -LiteralPath $probe) -or
        (Get-Item -LiteralPath $executable).LastWriteTimeUtc -ne $built) {
        throw "Constrained host release did not reclaim only the idle cross-target output: $output"
    }
    # When the idle target alone puts the cache over the hard limit, reclaim
    # it before cleaning the selected profile's already built executable.
    $targetBytes = (Get-ChildItem -LiteralPath $targetDir.FullName -Recurse -Force -File |
        Measure-Object -Property Length -Sum).Sum
    $idle = $targetDir.CreateSubdirectory($idleTriple)
    [IO.File]::WriteAllBytes((Join-Path $idle.FullName 'cache-probe'), [byte[]]::new(8000000))
    $start.Environment['WXELE_CARGO_RESERVED_BYTES'] = [string][long](5000000000 - $targetBytes - 4000000)
    $output = Invoke-GuardedCargo
    if ((Test-Path -LiteralPath $idle.FullName) -or !(Test-Path -LiteralPath $probe) -or
        (Get-Item -LiteralPath $executable).LastWriteTimeUtc -ne $built) {
        throw "Hard-limit cleanup did not retain the cached host executable: $output"
    }
    # Use the installed triple explicitly to exercise the cross-target layout
    # without needing to download another Rust standard library.
    $targetBytes = (Get-ChildItem -LiteralPath $targetDir.FullName -Recurse -Force -File |
        Measure-Object -Property Length -Sum).Sum
    $start.Environment['WXELE_CARGO_RESERVED_BYTES'] = [string][long](5000000000 - $targetBytes - 250000)
    $start.ArgumentList[3] = 'check'
    $start.ArgumentList.Add('--target')
    $start.ArgumentList.Add($hostTriple)
    $output = Invoke-GuardedCargo
    if ($output -notmatch 'Reclaiming wxele host release artifacts' -or
        (Test-Path -LiteralPath $executable) -or !(Test-Path -LiteralPath $probe)) {
        throw "Constrained cross-target check did not preserve the host dependency cache: $output"
    }
    $start.ArgumentList.RemoveAt($start.ArgumentList.Count - 1)
    $start.ArgumentList.RemoveAt($start.ArgumentList.Count - 1)
    $start.ArgumentList[3] = 'test'
    $start.ArgumentList.RemoveAt(4)
    $start.ArgumentList.Add('--lib')
    $start.ArgumentList.Add('--no-run')
    $start.Environment['WXELE_CARGO_RESERVED_BYTES'] = '0'
    $null = Invoke-GuardedCargo
    $testExtension = if ($IsWindows) { '.exe' } else { '' }
    $testDeps = Join-Path $targetDir.FullName 'release/deps'
    $testBinary = Get-ChildItem -LiteralPath $testDeps -File -Filter 'wxele-*' |
        Where-Object Extension -EQ $testExtension | Select-Object -First 1
    if (!$testBinary) { throw 'Expected a compiled test executable.' }
    $testBuilt = $testBinary.LastWriteTimeUtc
    $targetBytes = (Get-ChildItem -LiteralPath $targetDir.FullName -Recurse -Force -File |
        Measure-Object -Property Length -Sum).Sum
    $start.Environment['WXELE_CARGO_RESERVED_BYTES'] = [string][long](5000000000 - $targetBytes - 3000000)
    $start.ArgumentList.RemoveAt($start.ArgumentList.Count - 1)
    $output = Invoke-GuardedCargo
    if ($output -match 'Cleaning wxele release artifacts' -or
        (Get-Item -LiteralPath $testBinary.FullName).LastWriteTimeUtc -ne $testBuilt) {
        throw "Warm tests discarded their compiled executable: $output"
    }
    $start.ArgumentList.Add('--no-run')
    $output = Invoke-GuardedCargo
    if ($output -notmatch 'Cleaning wxele release artifacts') {
        throw "Explicit test compilation skipped preflight cleanup: $output"
    }
    Write-Host 'PowerShell build-budget checks passed.'
} finally {
    if ($wslScratch -cmatch '^/tmp/wxele-budget\.[A-Za-z0-9]+$') {
        wsl.exe @wslArguments rm -f -- "$wslScratch/cargo/registry/probe" "$wslScratch/cargo-environment"
        wsl.exe @wslArguments bash -c 'for path do if test -d "$path"; then rmdir -- "$path" || exit 1; fi; done' wxele "$wslScratch/cargo/registry" "$wslScratch/cargo"
        wsl.exe @wslArguments rm -f -- "$wslScratch/registry test/cache"
        wsl.exe @wslArguments bash -c 'if test -d "$1"; then rmdir -- "$1"; fi' wxele "$wslScratch/registry test"
        wsl.exe @wslArguments rm -f -- "$wslScratch/target/first" "$wslScratch/target/second" "$wslScratch/.wxele-cargo-build.lock"
        wsl.exe @wslArguments rmdir -- "$wslScratch/target" "$wslScratch"
    }
    if (Test-Path -LiteralPath (Join-Path $scratch.FullName 'scripts/cargo-limited.ps1')) {
        Remove-Item -LiteralPath (Join-Path $scratch.FullName 'scripts/cargo-limited.ps1')
    }
    if (Test-Path -LiteralPath (Join-Path $scratch.FullName 'scripts')) {
        [IO.Directory]::Delete((Join-Path $scratch.FullName 'scripts'))
    }
    if (Test-Path -LiteralPath (Join-Path $scratch.FullName 'cargo')) {
        [IO.Directory]::Delete((Join-Path $scratch.FullName 'cargo'))
    }
    if ($targetDir) {
        & cargo clean --manifest-path $manifest --target-dir $targetDir.FullName | Out-Host
        foreach ($path in @($manifest, (Join-Path $scratch.FullName 'Cargo.lock'),
                (Join-Path $sourceDir.FullName 'lib.rs'), (Join-Path $sourceDir.FullName 'main.rs'))) {
            if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path }
        }
        [IO.Directory]::Delete($sourceDir.FullName)
    }
    [IO.Directory]::Delete($scratch.FullName)
}
