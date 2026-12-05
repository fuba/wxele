param(
    [Parameter(Mandatory)][string]$Bundle,
    [string]$ReleaseFontDirectory
)
$ErrorActionPreference = 'Stop'
$bundleRoot = (Resolve-Path -LiteralPath $Bundle).ProviderPath
$prefix = $bundleRoot.TrimEnd([IO.Path]::DirectorySeparatorChar,[IO.Path]::AltDirectorySeparatorChar) + [IO.Path]::DirectorySeparatorChar
$comparison = if ($IsWindows) { [StringComparison]::OrdinalIgnoreCase } else { [StringComparison]::Ordinal }
$comparer = if ($IsWindows) { [StringComparer]::OrdinalIgnoreCase } else { [StringComparer]::Ordinal }
$manifestPath = Join-Path $bundleRoot 'package-manifest.json'
$manifest = Get-Content -LiteralPath $manifestPath -Raw -Encoding utf8 | ConvertFrom-Json
if ($manifest.formatVersion -ne 1 -or @($manifest.files).Count -eq 0) { throw 'Unsupported or empty package manifest' }
$platforms = @{
    'windows-x64'   = @{ target = 'x86_64-pc-windows-msvc'; binary = 'wxele.exe'; machine = 0x8664 }
    'windows-arm64' = @{ target = 'aarch64-pc-windows-msvc'; binary = 'wxele.exe'; machine = 0xaa64 }
    'linux-x64'     = @{ target = 'x86_64-unknown-linux-gnu'; binary = 'wxele'; machine = 62 }
    'linux-arm64'   = @{ target = 'aarch64-unknown-linux-gnu'; binary = 'wxele'; machine = 183 }
    'macos-x64'     = @{ target = 'x86_64-apple-darwin'; binary = 'Wxele.app/Contents/MacOS/wxele'; machine = '07000001' }
    'macos-arm64'   = @{ target = 'aarch64-apple-darwin'; binary = 'Wxele.app/Contents/MacOS/wxele'; machine = '0C000001' }
}
$profile = $platforms[[string]$manifest.platform]
if (-not $profile) { throw "Unsupported package platform: $($manifest.platform)" }
if ($manifest.target -cne $profile.target) { throw 'Package target does not match its platform' }
if ($manifest.binary -cne $profile.binary) { throw 'Package executable path does not match its platform' }
if ($manifest.cargoLockSha256 -notmatch '^[0-9A-Fa-f]{64}$') { throw 'Invalid Cargo.lock fingerprint' }
$items = @(Get-ChildItem -LiteralPath $bundleRoot -Recurse -Force)
if ($items | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint }) { throw 'Package links are not allowed' }
$forbiddenNames = @('node_modules', 'node', 'node.exe', 'nodejs', 'npm', 'npx', 'npm.cmd', 'npx.cmd', 'package.json', 'package-lock.json', 'npm-shrinkwrap.json', 'yarn.lock', 'pnpm-lock.yaml')
$forbiddenExtensions = @('.js', '.jsx', '.mjs', '.cjs', '.ts', '.tsx', '.mts', '.cts', '.node', '.dll', '.dylib', '.so')
$forbidden = @($items | Where-Object {
    $_.Name -in $forbiddenNames -or
    (-not $_.PSIsContainer -and ($_.Extension -in $forbiddenExtensions -or $_.Name -match '\.so(?:\.\d+)+$'))
})
if ($forbidden.Count) { throw "Unexpected JS, Node or shared-library payloads: $($forbidden.FullName -join ', ')" }
$expected = [Collections.Generic.HashSet[string]]::new($comparer)
foreach ($entry in $manifest.files) {
    $relative = [string]$entry.path
    if ([string]::IsNullOrWhiteSpace($relative) -or [IO.Path]::IsPathRooted($relative) -or $relative.Contains('\') -or $relative.Contains(':')) { throw "Invalid package path: $relative" }
    $segments = $relative.Split('/')
    if ($segments | Where-Object { $_ -in @('','..','.') -or $_ -ne $_.TrimEnd(' ','.') }) { throw "Invalid package path: $relative" }
    if ($IsWindows -and ($segments | Where-Object { $_ -match '^(CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(?:\.|$)' })) { throw "Invalid package path: $relative" }
    if (-not $expected.Add($relative)) { throw "Duplicate package path: $relative" }
    $fullPath = [IO.Path]::GetFullPath((Join-Path $bundleRoot $relative))
    if (-not $fullPath.StartsWith($prefix,$comparison)) { throw "Path outside package: $relative" }
    $file = Get-Item -LiteralPath $fullPath
    if ($file.PSIsContainer -or $file.Length -ne $entry.size -or $entry.sha256 -notmatch '^[0-9A-Fa-f]{64}$') { throw "Invalid package file: $relative" }
    if ((Get-FileHash -LiteralPath $fullPath -Algorithm SHA256).Hash -ne $entry.sha256) { throw "Package hash mismatch: $relative" }
}
if (-not $expected.Contains([string]$manifest.binary)) { throw 'Package executable is absent from manifest' }
$executablePath = Join-Path $bundleRoot $manifest.binary
if (-not $IsWindows -and $manifest.platform -match '^(linux|macos)-') {
    & /usr/bin/test -x $executablePath
    if ($LASTEXITCODE -ne 0) { throw 'Package executable is missing its executable permission' }
}
$actual = @($items | Where-Object { -not $_.PSIsContainer -and $_.FullName -ne $manifestPath } | ForEach-Object { [IO.Path]::GetRelativePath($bundleRoot,$_.FullName).Replace('\','/') })
if ($actual.Count -ne $expected.Count -or @($actual | Where-Object { -not $expected.Contains($_) }).Count) { throw 'Package has unexpected or missing files' }
if ($ReleaseFontDirectory) {
    $fontRoot = if ($manifest.platform -like 'macos-*') { 'Wxele.app/Contents/Resources/fonts' } else { 'fonts' }
    $source = @(Get-ChildItem -LiteralPath $ReleaseFontDirectory -File)
    $releaseFiles = @(
        foreach ($family in 'Carlito','LiberationSans','LiberationSerif','LiberationMono') {
            foreach ($face in 'Regular','Bold','Italic','BoldItalic') { "$family-$face.ttf" }
        }
        foreach ($family in 'NotoSansCJK','NotoSerifCJK') {
            foreach ($face in 'Regular','Bold') { "$family-$face.ttc" }
        }
        'DejaVuSans.ttf','DejaVuSans-Bold.ttf','NotoColorEmoji.ttf'
        foreach ($family in 'Carlito','DejaVuSans','Liberation','NotoColorEmoji','NotoSansCJK','NotoSerifCJK') {
            "LICENSE-$family.txt"
        }
    )
    $missing = @($releaseFiles | Where-Object { $_ -cnotin $source.Name })
    if ($missing.Count) { throw "Incomplete release font directory. Missing fonts or licenses: $($missing -join ', ')" }
    foreach ($font in $source) {
        $relative = "$fontRoot/$($font.Name)"
        if (!$expected.Contains($relative)) { throw "Missing release font or license: $relative" }
        $original = (Get-FileHash -LiteralPath $font.FullName -Algorithm SHA256).Hash
        $packaged = (Get-FileHash -LiteralPath (Join-Path $bundleRoot $relative) -Algorithm SHA256).Hash
        if ($original -ne $packaged) { throw "Release font or license differs from its source: $relative" }
    }
    Write-Host "Verified release fonts and licenses: $($source.Count) files"
}
if ($manifest.platform -match '^(windows|linux)-') {
    $expectedMachine = $profile.machine
    $file = [IO.File]::OpenRead($executablePath)
    $reader = [IO.BinaryReader]::new($file)
    try {
        if ($manifest.platform -like 'windows-*') {
            if ($file.Length -lt 64 -or $reader.ReadUInt16() -ne 0x5a4d) { throw 'Package executable is missing its DOS header' }
            $file.Position = 60
            $peOffset = $reader.ReadUInt32()
            if ($peOffset -lt 64 -or $peOffset -gt $file.Length - 26) { throw 'Invalid PE header offset' }
            $file.Position = $peOffset
            if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne $expectedMachine) {
                throw 'Packaged Windows executable does not match the advertised architecture'
            }
            $file.Position = $peOffset + 20
            $optionalSize = $reader.ReadUInt16()
            $flags = $reader.ReadUInt16()
            if (($flags -band 0x2002) -ne 0x0002 -or $optionalSize -lt 2 -or
                $file.Position + $optionalSize -gt $file.Length -or $reader.ReadUInt16() -ne 0x20b) {
                throw 'Package must contain a 64-bit Windows executable'
            }
        } else {
            if ($file.Length -lt 64 -or [Convert]::ToHexString($reader.ReadBytes(6)) -ne '7F454C460201') {
                throw 'Package must contain a little-endian 64-bit ELF executable'
            }
            $file.Position = 16
            if ($reader.ReadUInt16() -notin @(2, 3) -or $reader.ReadUInt16() -ne $expectedMachine) {
                throw 'Packaged Linux executable does not match the advertised architecture'
            }
        }
    } finally {
        $reader.Dispose()
    }
}
if ($manifest.platform -like 'macos-*') {
    $app = Join-Path $bundleRoot 'Wxele.app'
    $plist = Join-Path $app 'Contents/Info.plist'
    $expectedCpu = $profile.machine
    $header = [byte[]]::new(32)
    $binary = [IO.File]::OpenRead($executablePath)
    try {
        if ($binary.Read($header, 0, $header.Length) -ne $header.Length -or
            [Convert]::ToHexString($header[0..3]) -ne 'CFFAEDFE' -or
            [Convert]::ToHexString($header[4..7]) -ne $expectedCpu -or
            [Convert]::ToHexString($header[12..15]) -ne '02000000') {
            throw 'Packaged macOS executable does not match the advertised architecture'
        }
    } finally {
        $binary.Dispose()
    }
    $settings = [Xml.XmlReaderSettings]::new()
    $settings.DtdProcessing = [Xml.DtdProcessing]::Ignore
    $settings.XmlResolver = $null
    $reader = [Xml.XmlReader]::Create($plist, $settings)
    try {
        $metadata = [Xml.XmlDocument]::new()
        $metadata.Load($reader)
    } finally {
        $reader.Dispose()
    }
    $executable = $metadata.SelectSingleNode('/plist/dict/key[.="CFBundleExecutable"]/following-sibling::*[1][self::string]')
    if (-not $executable -or "Wxele.app/Contents/MacOS/$($executable.InnerText)" -cne $manifest.binary) {
        throw 'macOS application metadata does not match the package executable'
    }
    $identifier = $metadata.SelectSingleNode('/plist/dict/key[.="CFBundleIdentifier"]/following-sibling::*[1][self::string]')
    $bundleType = $metadata.SelectSingleNode('/plist/dict/key[.="CFBundlePackageType"]/following-sibling::*[1][self::string]')
    if ($identifier.InnerText -cne 'org.wxele.wxele' -or $bundleType.InnerText -cne 'APPL') {
        throw 'macOS package must declare the Wxele application identifier and type'
    }
    $documentTypes = $metadata.SelectNodes('/plist/dict/key[.="CFBundleDocumentTypes"]/following-sibling::*[1][self::array]/dict')
    $types = @($documentTypes | ForEach-Object {
        $entry = $_
        $entry.SelectNodes('key[.="LSItemContentTypes"]/following-sibling::*[1][self::array]/string') |
            ForEach-Object { $_.InnerText }
    } | Sort-Object)
    $supported = @(
        'com.microsoft.excel.xls', 'com.microsoft.powerpoint.ppt', 'com.microsoft.word.doc',
        'org.openxmlformats.presentationml.presentation', 'org.openxmlformats.spreadsheetml.sheet',
        'org.openxmlformats.wordprocessingml.document'
    )
    if (($types -join ' ') -cne ($supported -join ' ') -or
        @($documentTypes | Where-Object {
            $_.SelectSingleNode('key[.="CFBundleTypeRole"]/following-sibling::*[1][self::string]').InnerText -cne 'Editor' -or
            $_.SelectSingleNode('key[.="LSHandlerRank"]/following-sibling::*[1][self::string]').InnerText -cne 'Alternate'
        }).Count) {
        throw 'macOS bundle must declare all supported Office document types as alternate editors'
    }
    if ($IsMacOS) {
        & codesign --verify --strict $app
        if ($LASTEXITCODE -ne 0) { throw 'Wxele.app signature verification failed' }
    }
}
Write-Host "Verified package: $($expected.Count) files; SHA256, file inventory and payload checks passed"
