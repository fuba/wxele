param([switch]$CurrentTargetOnly)
$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    $sourceRoots = @('src', 'vendor', 'scripts', '.github', 'tests', 'examples' |
        ForEach-Object { Join-Path $repoRoot $_ })
    $blockedExtensions = @('.js', '.jsx', '.mjs', '.cjs', '.ts', '.tsx', '.mts', '.cts', '.c', '.cpp', '.cc', '.cxx', '.m', '.mm')
    $nodeManifests = @('package.json', 'package-lock.json', 'npm-shrinkwrap.json', 'yarn.lock', 'pnpm-lock.yaml', 'bun.lock', 'bun.lockb')
    $files = @(Get-ChildItem -LiteralPath $repoRoot -File -Force) +
        @(Get-ChildItem -LiteralPath $sourceRoots -Recurse -File -Force)
    $sources = @($files | Where-Object {
        $_.Extension -in $blockedExtensions -or $_.Name -in $nodeManifests
    })
    if ($sources.Count) { throw "Unexpected JS, Node or native engine sources in the application/build tree: $($sources.FullName -join ', ')" }

    $targets = @(
        'x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc',
        'x86_64-apple-darwin', 'aarch64-apple-darwin',
        'x86_64-unknown-linux-gnu', 'aarch64-unknown-linux-gnu'
    )
    if ($CurrentTargetOnly) { $targets = @((& rustc -vV | Select-String '^host: ').ToString().Substring(6)) }
    $blocked = '^(js-sys|web-sys|wasm-bindgen(-.*)?|nodejs|node-sys|napi(-.*)?|neon(-.*)?|deno_core|v8|rusty_v8|rquickjs(-.*)?|quick-js|libquickjs-sys|javascriptcore-rs(-sys)?|boa_engine|skia-safe|skia-bindings|freetype-sys|harfbuzz-sys|fontconfig-sys|libz-sys|libz-ng-sys|zstd-sys|bzip2-sys|shaderc(-sys)?|spirv-cross-sys|mach-dxcompiler-rs|openssl-sys|libsqlite3-sys)$'
    foreach ($target in $targets) {
        $tree = & cargo tree --locked --target $target --edges normal,build,dev --prefix none --format '{p}'
        if ($LASTEXITCODE -ne 0) { throw "Dependency resolution failed for $target" }
        $packages = @($tree | ForEach-Object { if ($_ -match '^([A-Za-z0-9_-]+) v([^ ]+)') { "$($Matches[1]) $($Matches[2])" } } | Sort-Object -Unique)
        $packageNames = @($packages | ForEach-Object { ($_ -split ' ')[0] })
        $violations = @($packageNames | Where-Object { $_ -match $blocked })
        if ($violations.Count) { throw "Forbidden dependencies in ${target}: $($violations -join ', ')" }
        $metadataJson = & cargo metadata --locked --format-version 1 --filter-platform $target
        if ($LASTEXITCODE -ne 0) { throw "Cannot inspect native link declarations in $target" }
        $metadata = $metadataJson | ConvertFrom-Json
        $nativeLinks = @($metadata.packages | Where-Object {
            $_.links -and !($_.name -eq 'objc-sys' -and $_.links -eq 'objc_0_3' -and $target -like '*-apple-darwin')
        } | ForEach-Object { "$($_.name) ($($_.links))" })
        if ($nativeLinks.Count) { throw "Unexpected native link declarations in ${target}: $($nativeLinks -join ', ')" }
        $features = & cargo tree --locked --target $target --edges features -i wgpu
        if ($LASTEXITCODE -ne 0) { throw 'Cannot inspect wgpu features' }
        if (($features -join "`n") -match 'wgpu feature "(web|webgpu|webgl|static-dxc)"') { throw "Forbidden wgpu feature in $target" }
        foreach ($entry in @(@{name='wayland-backend';feature='log'},@{name='objc-sys';feature='unstable-exception'})) {
            if ($entry.name -notin $packageNames) { continue }
            $featureTree = & cargo tree --locked --target $target --edges features -i $entry.name 2>&1
            if ($LASTEXITCODE -ne 0) { throw "Cannot inspect $($entry.name) features in $target" }
            if (($featureTree -join "`n") -match (' feature "' + $entry.feature + '"')) { throw "Native helper compilation enabled: $($entry.name) $($entry.feature)" }
        }
        if ('cc' -in $packageNames) {
            $compilerTree = & cargo tree --locked --target $target --edges normal,build,dev --depth 1 --prefix none --format '{p}' -i cc
            if ($LASTEXITCODE -ne 0) { throw "Cannot inspect native compiler consumers in $target" }
            # The Wayland backend calls cc only when its log feature is enabled.
            $otherConsumers = @($compilerTree | Where-Object { $_ -notmatch '^(cc|wayland-backend) v' })
            if ($otherConsumers.Count) { throw "Unexpected cc consumers in ${target}: $($otherConsumers -join ', ')" }
        }
        Write-Host "$target : $($packages.Count - 1) dependencies; JS/Node/native engine checks passed"
    }
    Write-Host 'OS bindings and GPU shaders are allowed. Upstream unused web/test sources can exist.'
} finally { Pop-Location }
