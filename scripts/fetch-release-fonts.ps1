#Requires -Version 7.0

param([Parameter(Mandatory)][string]$Output)
$ErrorActionPreference = 'Stop'
$directory = (New-Item -ItemType Directory -Path $Output -Force).FullName

function Get-VerifiedFile([string]$Uri, [string]$Path, [string]$Sha256) {
    Invoke-WebRequest -Uri $Uri -OutFile $Path
    if ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $Sha256) {
        Remove-Item -LiteralPath $Path
        throw "SHA256 mismatch for $Uri"
    }
}

$cjk = 'https://raw.githubusercontent.com/notofonts/noto-cjk/Sans2.004'
$serif = 'https://raw.githubusercontent.com/notofonts/noto-cjk/Serif2.003'
$emoji = 'https://raw.githubusercontent.com/googlefonts/noto-emoji/v2.051/fonts'
$licenseHash = '6A73F9541C2DE74158C0E7CF6B0A58EF774F5A780BF191F2D7EC9CC53EFE2BF2'
$downloads = @(
    @("$cjk/Sans/OTC/NotoSansCJK-Regular.ttc", 'NotoSansCJK-Regular.ttc', 'B76B0433203017CA80401B2EE0DD69350349871C4B19D504C34DBDD80541690A'),
    @("$cjk/Sans/OTC/NotoSansCJK-Bold.ttc", 'NotoSansCJK-Bold.ttc', 'FAA5F3656A78B2E2D450D27FE8382C778BC2B6BB5EA29C986664A6A435056CEB'),
    @("$cjk/LICENSE", 'LICENSE-NotoSansCJK.txt', $licenseHash),
    @("$serif/Serif/OTC/NotoSerifCJK-Regular.ttc", 'NotoSerifCJK-Regular.ttc', '5D9C31A059600193C9D7968A998BDE886CCDC77E934006AD243B41794C496A7D'),
    @("$serif/Serif/OTC/NotoSerifCJK-Bold.ttc", 'NotoSerifCJK-Bold.ttc', '1505EE3B9C0890FAE6302EE0E9C6FD74D690F4A55A6ACE1D9944F3F6352D622D'),
    @("$serif/Serif/LICENSE", 'LICENSE-NotoSerifCJK.txt', $licenseHash),
    @("$emoji/NotoColorEmoji.ttf", 'NotoColorEmoji.ttf', '72A635CB3D2F3524C51620CDDE406B217204E8A6A06C6A096FF8ED4B5FD6E27B'),
    @("$emoji/LICENSE", 'LICENSE-NotoColorEmoji.txt', $licenseHash)
)
foreach ($file in $downloads) {
    Get-VerifiedFile $file[0] (Join-Path $directory $file[1]) $file[2]
}

$carlito = New-TemporaryFile
try {
    Get-VerifiedFile 'https://commondatastorage.googleapis.com/chromeos-localmirror/distfiles/crosextrafonts-carlito-20130920.tar.gz' $carlito.FullName '4BD12B6CBC321C1CF16DA76E2C585C925CE956A08067AE6F6C64EFF6CCFDAF5A'
    $root = 'crosextrafonts-carlito-20130920'
    $faces = @('Regular', 'Bold', 'Italic', 'BoldItalic' | ForEach-Object { "$root/Carlito-$_.ttf" })
    & tar -xzf $carlito.FullName -C $directory --strip-components 1 @faces
    if ($LASTEXITCODE -ne 0) { throw 'Cannot extract Carlito fonts' }
    $license = & tar -xOzf $carlito.FullName "$root/LICENSE"
    if ($LASTEXITCODE -ne 0 -or !$license) { throw 'Cannot extract the Carlito license' }
    $license | Set-Content -LiteralPath (Join-Path $directory 'LICENSE-Carlito.txt') -Encoding utf8
} finally {
    if (Test-Path -LiteralPath $carlito.FullName) { Remove-Item -LiteralPath $carlito.FullName }
}

$liberation = New-TemporaryFile
try {
    Get-VerifiedFile 'https://github.com/liberationfonts/liberation-fonts/files/7261482/liberation-fonts-ttf-2.1.5.tar.gz' $liberation.FullName '7191C669BF38899F73A2094ED00F7B800553364F90E2637010A69C0E268F25D0'
    $root = 'liberation-fonts-ttf-2.1.5'
    $faces = foreach ($family in 'Sans', 'Serif', 'Mono') {
        foreach ($face in 'Regular', 'Bold', 'Italic', 'BoldItalic') {
            "$root/Liberation$family-$face.ttf"
        }
    }
    & tar -xzf $liberation.FullName -C $directory --strip-components 1 @faces
    if ($LASTEXITCODE -ne 0) { throw 'Cannot extract Liberation fonts' }
    $license = & tar -xOzf $liberation.FullName "$root/LICENSE"
    if ($LASTEXITCODE -ne 0 -or !$license) { throw 'Cannot extract the Liberation fonts license' }
    $license | Set-Content -LiteralPath (Join-Path $directory 'LICENSE-Liberation.txt') -Encoding utf8
} finally {
    if (Test-Path -LiteralPath $liberation.FullName) { Remove-Item -LiteralPath $liberation.FullName }
}

$dejavu = New-TemporaryFile
try {
    Get-VerifiedFile 'https://github.com/dejavu-fonts/dejavu-fonts/releases/download/version_2_37/dejavu-fonts-ttf-2.37.zip' $dejavu.FullName '7576310B219E04159D35FF61DD4A4EC4CDBA4F35C00E002A136F00E96A908B0A'
    $archive = [IO.Compression.ZipFile]::OpenRead($dejavu.FullName)
    try {
        $entries = [ordered]@{
            'ttf/DejaVuSans.ttf' = 'DejaVuSans.ttf'
            'ttf/DejaVuSans-Bold.ttf' = 'DejaVuSans-Bold.ttf'
            'LICENSE' = 'LICENSE-DejaVuSans.txt'
        }
        foreach ($entry in $entries.GetEnumerator()) {
            $file = $archive.GetEntry("dejavu-fonts-ttf-2.37/$($entry.Key)")
            if (!$file) { throw "Missing DejaVu archive entry: $($entry.Key)" }
            [IO.Compression.ZipFileExtensions]::ExtractToFile($file, (Join-Path $directory $entry.Value), $true)
        }
    } finally {
        $archive.Dispose()
    }
} finally {
    if (Test-Path -LiteralPath $dejavu.FullName) { Remove-Item -LiteralPath $dejavu.FullName }
}
