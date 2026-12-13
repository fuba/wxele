param(
    [string]$Output = 'dist',
    [string]$FontDirectory,
    [Alias('UseExistingHostBuild')][switch]$ReuseHostBuildCache,
    [switch]$ArchiveOnly
)
$ErrorActionPreference = 'Stop'
if ($FontDirectory) {
    $fontSource = (Resolve-Path -LiteralPath $FontDirectory).Path
    $fontFiles = @(Get-ChildItem -LiteralPath $fontSource -File | Where-Object { $_.Extension -in '.ttf','.ttc','.otf','.otc' })
    $fontNotices = @(Get-ChildItem -LiteralPath $fontSource -File | Where-Object { $_.Name -match '^(LICENSE|LICENCE|COPYING|NOTICE|OFL|COPYRIGHT)(?:$|[-_.])' })
    if (-not $fontFiles.Count -or -not $fontNotices.Count) { throw 'FontDirectory must contain fonts and their license notices' }
}
Push-Location (Split-Path -Parent $PSScriptRoot)
$stage = $null
try {
    $osName = if ($IsWindows) {'windows'} elseif ($IsMacOS) {'macos'} elseif ($IsLinux) {'linux'} else { throw 'Unsupported operating system' }
    $hostLine = & rustc -vV | Select-String '^host: '
    if ($LASTEXITCODE -ne 0 -or -not $hostLine) { throw 'Cannot determine the Rust host target' }
    $hostTarget = $hostLine.Line.Substring(6)
    $buildArguments = @('--release', '--locked', '--bin', 'wxele')
    if (-not $ReuseHostBuildCache) { $buildArguments += @('--target', $hostTarget) }
    & (Join-Path $PSScriptRoot 'cargo-limited.ps1') build -PreferCachedBuild:$ReuseHostBuildCache -CargoArguments $buildArguments
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed' }
    $architecture = switch (($hostTarget -split '-')[0]) {
        'x86_64' { 'x64' }
        'aarch64' { 'arm64' }
        default { $_ }
    }
    $platform = "$osName-$architecture"
    $archiveExtension = if ($IsWindows) {'zip'} else {'tar.gz'}
    $metadata = & cargo metadata --locked --format-version 1 --filter-platform $hostTarget | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'Cannot collect Cargo metadata' }
    $version = ($metadata.packages | Where-Object { $_.name -eq 'wxele' }).version
    $outputRoot = (New-Item -ItemType Directory -Path $Output -Force).FullName
    $bundleName = "wxele-$version-$platform"
    if ((Test-Path -LiteralPath (Join-Path $Output $bundleName)) -or (Test-Path -LiteralPath (Join-Path $Output "$bundleName.$archiveExtension"))) {
        $bundleName += '-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '-' + [guid]::NewGuid().ToString('N').Substring(0,8)
    }
    if ($ArchiveOnly) {
        $stage = (New-Item -ItemType Directory -Path (
            Join-Path $outputRoot ('.wxele-package-' + [guid]::NewGuid().ToString('N'))
        )).FullName
    }
    $bundle = Join-Path ($stage ?? $outputRoot) $bundleName
    New-Item -ItemType Directory -Path $bundle | Out-Null
    $bundle = (Resolve-Path -LiteralPath $bundle).Path
    $sampleRoot = Join-Path $bundle 'examples'
    $auditLines = & (Join-Path $PSScriptRoot 'verify-dependencies.ps1') -CurrentTargetOnly 6>&1 | ForEach-Object { "$_" }
    $auditLines | Set-Content -LiteralPath (Join-Path $bundle 'dependency-audit.txt') -Encoding utf8
    $binary = if ($IsWindows) {'wxele.exe'} else {'wxele'}
    $binaryPath = if ($IsMacOS) { "Wxele.app/Contents/MacOS/$binary" } else { $binary }
    $buildDirectory = if ($ReuseHostBuildCache) { 'target/release' } else { "target/$hostTarget/release" }
    $builtBinary = (Resolve-Path -LiteralPath (Join-Path $buildDirectory $binary)).Path
    if ($IsWindows) {
        $generationLog = Join-Path ($stage ?? $outputRoot) "$bundleName-generation-error.txt"
        $generator = Start-Process -FilePath $builtBinary -ArgumentList @('--demo-dir', ('"' + $sampleRoot + '"')) -WorkingDirectory (Get-Location).Path -WindowStyle Hidden -Wait -PassThru -RedirectStandardError $generationLog
        if ($generator.ExitCode -ne 0) {
            $generationError = Get-Content -LiteralPath $generationLog -Raw -ErrorAction SilentlyContinue
            throw "Sample generation failed (exit $($generator.ExitCode)): $generationError"
        }
    }
    else { & $builtBinary --demo-dir $sampleRoot; if ($LASTEXITCODE -ne 0) { throw 'Sample generation failed' } }
    # These editable examples are maintained alongside the README.
    foreach ($name in '見積書.xlsx','見積書.xls','請求書.xlsx','案内状.docx','案内状.doc','月次報告書.docx') {
        Copy-Item -LiteralPath (Join-Path 'examples' $name) -Destination $sampleRoot
    }
    $packagedBinary = Join-Path $bundle $binaryPath
    if ($IsMacOS) {
        New-Item -ItemType Directory -Path (Split-Path -Parent $packagedBinary) -Force | Out-Null
        @"
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key>
    <string>org.wxele.wxele</string>
    <key>CFBundleName</key>
    <string>Wxele</string>
    <key>CFBundleExecutable</key>
    <string>$binary</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleVersion</key>
    <string>1</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key><string>Excel spreadsheet</string>
            <key>CFBundleTypeRole</key><string>Editor</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key><array>
                <string>org.openxmlformats.spreadsheetml.sheet</string>
                <string>com.microsoft.excel.xls</string>
            </array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key><string>Word document</string>
            <key>CFBundleTypeRole</key><string>Editor</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key><array>
                <string>org.openxmlformats.wordprocessingml.document</string>
                <string>com.microsoft.word.doc</string>
            </array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key><string>PowerPoint presentation</string>
            <key>CFBundleTypeRole</key><string>Editor</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key><array>
                <string>org.openxmlformats.presentationml.presentation</string>
                <string>com.microsoft.powerpoint.ppt</string>
            </array>
        </dict>
    </array>
</dict>
</plist>
"@ | Set-Content -LiteralPath (Join-Path $bundle 'Wxele.app/Contents/Info.plist') -Encoding utf8
    }
    Copy-Item -LiteralPath $builtBinary -Destination $packagedBinary
    if ($FontDirectory) {
        $fontPath = if ($IsMacOS) { 'Wxele.app/Contents/Resources/fonts' } else { 'fonts' }
        $destination = Join-Path $bundle $fontPath
        New-Item -ItemType Directory -Path $destination | Out-Null
        foreach ($file in ($fontFiles + $fontNotices)) {
            Copy-Item -LiteralPath $file.FullName -Destination $destination
        }
    }
    if (-not $IsWindows) {
        chmod +x $packagedBinary
        if ($LASTEXITCODE -ne 0) { throw 'Cannot set executable permissions' }
    }
    if ($IsMacOS) {
        & codesign --force --sign - (Join-Path $bundle 'Wxele.app')
        if ($LASTEXITCODE -ne 0) { throw 'Cannot sign Wxele.app' }
    }
    Copy-Item -LiteralPath 'README.md','LICENSE' -Destination $bundle
    if ($IsLinux) {
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'install-linux-desktop.sh') -Destination $bundle
    }
    if ($IsWindows) {
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'install-windows-open-with.ps1') -Destination $bundle
    }
    $notices = Join-Path $bundle 'third-party-licenses'
    New-Item -ItemType Directory -Path $notices -Force | Out-Null
    $pivotNotices = Join-Path $notices 'pivot-style-data'
    New-Item -ItemType Directory -Path $pivotNotices -Force | Out-Null
    Copy-Item -LiteralPath 'src/formats/pivot_cache/LICENSE-builtin-styles','src/formats/pivot_cache/NOTICE-builtin-styles' -Destination $pivotNotices
    foreach ($package in $metadata.packages) {
        if ($package.name -eq 'wxele') { continue }
        $folder = Split-Path -Parent $package.manifest_path
        $destination = Join-Path $notices "$($package.name)-$($package.version)"
        New-Item -ItemType Directory -Path $destination -Force | Out-Null
        foreach ($license in @(Get-ChildItem -LiteralPath $folder -Recurse -File | Where-Object { $_.Name -match '^(LICENSE|LICENCE|COPYING|NOTICE|UNLICENSE|OFL|WXELE-PATCH)' })) {
            $relative = [IO.Path]::GetRelativePath($folder,$license.FullName)
            $target = Join-Path $destination $relative
            New-Item -ItemType Directory -Path (Split-Path -Parent $target) -Force | Out-Null
            Copy-Item -LiteralPath $license.FullName -Destination $target
        }
        "$($package.name) $($package.version)`nLicense: $($package.license)`nRepository: $($package.repository)" | Set-Content -LiteralPath (Join-Path $destination 'package.txt') -Encoding utf8
    }
    $archive = Join-Path $outputRoot "$bundleName.$archiveExtension"
    $archiveDestination = if ($stage) { Join-Path $stage "$bundleName.$archiveExtension" } else { $archive }
    $files = @(Get-ChildItem -LiteralPath $bundle -Recurse -File | Sort-Object FullName | ForEach-Object {
        [ordered]@{ path = [IO.Path]::GetRelativePath($bundle,$_.FullName).Replace('\','/'); size = $_.Length; sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash }
    })
    [ordered]@{ formatVersion = 1; platform = $platform; target = $hostTarget; binary = $binaryPath; cargoLockSha256 = (Get-FileHash -LiteralPath 'Cargo.lock' -Algorithm SHA256).Hash; files = $files } |
        ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $bundle 'package-manifest.json') -Encoding utf8
    & (Join-Path $PSScriptRoot 'verify-package.ps1') -Bundle $bundle
    if ($IsWindows) {
        Get-ChildItem -LiteralPath $bundle -Recurse -File | Where-Object { $_.LastWriteTime.Year -lt 1980 } | ForEach-Object { $_.LastWriteTime = [datetime]'2000-01-01' }
        Compress-Archive -LiteralPath $bundle -DestinationPath $archiveDestination
    } else {
        tar -czf $archiveDestination -C (Split-Path -Parent $bundle) $bundleName
        if ($LASTEXITCODE -ne 0) { throw 'Cannot create tar.gz archive' }
    }
    if ($stage) { [IO.File]::Move($archiveDestination, $archive) }
    Write-Host "Package: $archive"
    # Retention applies only to this checkout's local distribution tree.
    $dist = [IO.Path]::GetFullPath((Join-Path (Split-Path -Parent $PSScriptRoot) 'dist'))
    if ($outputRoot -eq $dist -or $outputRoot.StartsWith($dist + [IO.Path]::DirectorySeparatorChar)) {
        try {
            & (Join-Path $PSScriptRoot 'prune-packages.ps1') -Apply
        } catch {
            Write-Warning "Package created, but retention cleanup failed: $_"
        }
    }
} finally {
    try {
        if ($stage) {
            $entry = Get-Item -LiteralPath $stage -Force
            if (!$entry.PSIsContainer -or ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
                $entry.Parent.FullName -cne $outputRoot -or $entry.Name -cnotmatch '^\.wxele-package-[0-9a-f]{32}$') {
                throw "Unexpected package staging directory: $stage"
            }
            Remove-Item -LiteralPath $entry.FullName -Recurse -Force
        }
    } finally {
        Pop-Location
    }
}
