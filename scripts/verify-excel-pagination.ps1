#Requires -Version 7.0

param(
    [Parameter(Mandatory)][string]$Workbook,
    [Parameter(Mandatory)][string]$ReferencePdf,
    [Parameter(Mandatory)][string]$Wxele,
    [string]$Sheet,
    [string[]]$IncludeSheet,
    [ValidateNotNullOrEmpty()][string]$Selection,
    [ValidateRange(1, [int]::MaxValue)][int]$Chart,
    [ValidateRange(1, [int]::MaxValue)][int]$GroupedChart,
    [ValidateNotNullOrEmpty()][string]$PageRange,
    [switch]$PrintLayout,
    [switch]$IgnorePrintArea,
    [ValidateNotNullOrEmpty()][string]$Locale,
    [ValidateRange(0., 100.)][double]$TolerancePt = 1.,
    [string]$VisualOutput,
    [ValidateRange(36, 200)][int]$Dpi = 96,
    [switch]$VisualDiff,
    [switch]$AllowVisualDifferences
)

$ErrorActionPreference = 'Stop'
if ($IncludeSheet -and ($Sheet -or $Selection -or $Chart -or $GroupedChart)) {
    throw '-IncludeSheet は単独のシート・範囲・グラフ指定と同時に指定できません。'
}
if (($Chart -and $GroupedChart) -or ($Selection -and ($Chart -or $GroupedChart))) {
    throw '-Selection、-Chart、-GroupedChart はいずれか一つを指定してください。'
}
foreach ($name in $IncludeSheet) {
    if ([string]::IsNullOrWhiteSpace($name)) { throw '-IncludeSheet にシート名を指定してください。' }
}
$workbookPath = (Resolve-Path -LiteralPath $Workbook).Path
$referencePath = (Resolve-Path -LiteralPath $ReferencePdf).Path
$exe = (Resolve-Path -LiteralPath $Wxele).Path
$pdfInfo = (Get-Command pdfinfo -CommandType Application).Source
$culture = [Globalization.CultureInfo]::InvariantCulture

function Get-PageSizes([string]$Path) {
    $summary = & $pdfInfo $Path
    if ($LASTEXITCODE -ne 0) { throw "PDF の概要を読み込めません。$Path" }
    $countLine = $summary | Select-String '^Pages:\s+(\d+)$' | Select-Object -First 1
    if ($null -eq $countLine) { throw "PDF のページ数を取得できません。$Path" }
    $count = [int]$countLine.Matches[0].Groups[1].Value
    if ($count -lt 1) { throw "PDF に印刷ページがありません。$Path" }
    $details = & $pdfInfo -f 1 -l $count $Path
    if ($LASTEXITCODE -ne 0) { throw "PDF のページ寸法を読み込めません。$Path" }
    $dims = @{}
    $rotation = @{}
    foreach ($line in $details) {
        if ($line -match '^Page\s+(\d+)\s+size:\s+(\d+(?:\.\d+)?)\s+x\s+(\d+(?:\.\d+)?)\s+pts') {
            $dims[[int]$Matches[1]] = @([double]::Parse($Matches[2], $culture), [double]::Parse($Matches[3], $culture))
        } elseif ($line -match '^Page\s+(\d+)\s+rot:\s+(-?\d+)\s*$') {
            $rotation[[int]$Matches[1]] = [int]$Matches[2]
        }
    }
    for ($page = 1; $page -le $count; $page++) {
        if (!$dims.ContainsKey($page) -or !$rotation.ContainsKey($page) -or $rotation[$page] % 90 -ne 0) {
            throw "PDF の $page ページ目の寸法または回転を取得できません。$Path"
        }
        $width, $height = $dims[$page]
        if ($rotation[$page] % 180 -ne 0) { $width, $height = $height, $width }
        [pscustomobject]@{ WidthPt = $width; HeightPt = $height }
    }
}

function Export-PageImage([string]$Path, [int]$Page, [string]$Prefix) {
    & $pdfRenderer -f $Page -l $Page -singlefile -r $Dpi -png $Path $Prefix | Out-Null
    $image = "$Prefix.png"
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $image -PathType Leaf)) {
        throw "PDF の $Page ページ目を画像化できません。$Path"
    }
    $image
}

function Invoke-WxeleExport([string[]]$ExportArguments) {
    $startInfo = [Diagnostics.ProcessStartInfo]::new($exe)
    $startInfo.UseShellExecute = $false
    $startInfo.CreateNoWindow = $true
    $startInfo.RedirectStandardOutput = $true
    $startInfo.RedirectStandardError = $true
    $startInfo.StandardErrorEncoding = [Text.Encoding]::UTF8
    foreach ($argument in $ExportArguments) { $startInfo.ArgumentList.Add($argument) }
    $process = [Diagnostics.Process]::Start($startInfo)
    try {
        $stdout = $process.StandardOutput.ReadToEndAsync()
        $stderr = $process.StandardError.ReadToEndAsync()
        $process.WaitForExit()
        $stdout.GetAwaiter().GetResult() | Out-Null
        $details = $stderr.GetAwaiter().GetResult().Trim()
        if ($process.ExitCode -ne 0) {
            throw "Wxele が PDF を出力できませんでした。終了コード $($process.ExitCode)。$details"
        }
    } finally {
        $process.Dispose()
    }
}

if ($VisualDiff -and !$VisualOutput) { throw '-VisualDiff には -VisualOutput を指定してください。' }
if ($VisualDiff) {
    $python = (Get-Command python -CommandType Application).Source
    $compareImages = Join-Path $PSScriptRoot 'compare-page-images.py'
}
if ($VisualOutput) {
    $pdfRenderer = (Get-Command pdftoppm -CommandType Application).Source
    $visualRoot = New-Item -ItemType Directory -Path $VisualOutput -Force
    $visualRun = New-Item -ItemType Directory -Path (Join-Path $visualRoot.FullName ('comparison-' + [guid]::NewGuid()))
}

$scratch = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('wxele-pagination-' + [guid]::NewGuid()))
$actualPath = Join-Path $scratch.FullName 'wxele.pdf'
$exportCommand = if ($PrintLayout) { '--export-print' } else { '--export' }
try {
    $arguments = @($exportCommand, $workbookPath, $actualPath)
    if ($Sheet) { $arguments += @('--sheet', $Sheet) }
    if ($Selection) { $arguments += @('--selection', $Selection) }
    if ($Chart) { $arguments += @('--chart', $Chart.ToString($culture)) }
    if ($GroupedChart) { $arguments += @('--grouped-chart', $GroupedChart.ToString($culture)) }
    foreach ($name in $IncludeSheet) {
        $arguments += @('--include-sheet', $name)
    }
    if ($PageRange) { $arguments += @('--pages', $PageRange) }
    if ($IgnorePrintArea) { $arguments += '--ignore-print-area' }
    if ($Locale) { $arguments += @('--locale', $Locale) }
    Invoke-WxeleExport $arguments
    $reference = @(Get-PageSizes $referencePath)
    $actual = @(Get-PageSizes $actualPath)
    $comparison = for ($i = 0; $i -lt [Math]::Max($reference.Count, $actual.Count); $i++) {
        $expected = if ($i -lt $reference.Count) { $reference[$i] }
        $observed = if ($i -lt $actual.Count) { $actual[$i] }
        $entry = [ordered]@{
            Page = $i + 1
            Reference = $expected
            Wxele = $observed
            Matches = ($null -ne $expected -and $null -ne $observed `
                -and [Math]::Abs($expected.WidthPt - $observed.WidthPt) -le $TolerancePt `
                -and [Math]::Abs($expected.HeightPt - $observed.HeightPt) -le $TolerancePt)
        }
        if ($VisualOutput) {
            $number = $i + 1
            $referenceImage = if ($expected) {
                Export-PageImage $referencePath $number (Join-Path $visualRun.FullName ('{0:D4}-reference' -f $number))
            }
            $wxeleImage = if ($observed) {
                Export-PageImage $actualPath $number (Join-Path $visualRun.FullName ('{0:D4}-wxele' -f $number))
            }
            $entry.ReferenceImage = $referenceImage
            $entry.WxeleImage = $wxeleImage
            $entry.RenderMatches = $referenceImage -and $wxeleImage -and (
                (Get-FileHash -LiteralPath $referenceImage).Hash -eq (Get-FileHash -LiteralPath $wxeleImage).Hash
            )
            if ($VisualDiff -and $referenceImage -and $wxeleImage -and !$entry.RenderMatches) {
                $diffImage = Join-Path $visualRun.FullName ('{0:D4}-diff.png' -f $number)
                $diff = & $python $compareImages $referenceImage $wxeleImage $diffImage
                if ($LASTEXITCODE -ne 0) { throw "ページ $number の画像差分を取得できません。" }
                $entry.PixelDiff = $diff | ConvertFrom-Json
                $entry.RenderMatches = $entry.PixelDiff.SamePixelSize -and ($entry.PixelDiff.ChangedPixels -eq 0)
            }
        }
        [pscustomobject]$entry
    }
    [pscustomobject]@{
        Workbook = $workbookPath
        Sheet = $Sheet
        IncludeSheet = @($IncludeSheet | Where-Object { $null -ne $_ })
        Selection = $Selection
        Chart = if ($Chart) { $Chart }
        GroupedChart = if ($GroupedChart) { $GroupedChart }
        PageRange = $PageRange
        IgnorePrintArea = $IgnorePrintArea.IsPresent
        ExportCommand = $exportCommand
        Locale = $Locale
        TolerancePt = $TolerancePt
        ReferencePageCount = $reference.Count
        WxelePageCount = $actual.Count
        VisualDpi = if ($VisualOutput) { $Dpi }
        VisualOutput = if ($VisualOutput) { $visualRun.FullName }
        RequireVisualMatch = [bool]($VisualOutput -and !$AllowVisualDifferences)
        Pages = @($comparison)
    } | ConvertTo-Json -Depth 5
    if ($comparison | Where-Object {
        !$_.Matches -or ($VisualOutput -and !$AllowVisualDifferences -and !$_.RenderMatches)
    }) { exit 1 }
} finally {
    if (Test-Path -LiteralPath $actualPath) { Remove-Item -LiteralPath $actualPath }
    Remove-Item -LiteralPath $scratch.FullName
}
