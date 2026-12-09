#Requires -Version 7.0
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string[]]$InputFiles,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [string]$Locale,
    [ValidateRange(0., 100.)][double]$TolerancePt = 1.,
    [switch]$CompareDrawingBounds,
    [ValidateRange(0, 100)][int]$DrawingTolerancePx = 2,
    [ValidateRange(1, 600)][int]$DrawingDpi = 96
)

$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Microsoft Print to PDF requires Windows.' }
$program = (Resolve-Path -LiteralPath $Executable).Path
$expected = @('.xlsx', '.xls', '.docx', '.doc', '.pptx', '.ppt')
$fixtures = @{}
foreach ($file in $InputFiles) {
    $path = (Resolve-Path -LiteralPath $file).Path
    $extension = [IO.Path]::GetExtension($path).ToLowerInvariant()
    if ($extension -notin $expected -or $fixtures.ContainsKey($extension)) {
        throw "Expected one fixture per Office format. Unexpected or duplicate path: $file"
    }
    $fixtures[$extension] = $path
}
if ($fixtures.Count -ne $expected.Count) { throw 'Supply one fixture for each of XLSX, XLS, DOCX, DOC, PPTX and PPT.' }

$pdfInfo = (Get-Command pdfinfo -CommandType Application).Source
if ($CompareDrawingBounds) {
    $python = (Get-Command python -CommandType Application).Source
    $pdfRenderer = (Get-Command pdftoppm -CommandType Application).Source
}
$culture = [Globalization.CultureInfo]::InvariantCulture
. (Join-Path $PSScriptRoot 'pdf-page-sizes.ps1')
$directory = New-Item -ItemType Directory -Path $OutputDirectory
$localeArguments = @(if ($Locale) { '--locale'; $Locale })
function Invoke-Wxele([string[]]$Arguments) {
    $start = [Diagnostics.ProcessStartInfo]::new($program)
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    foreach ($argument in $Arguments) { $start.ArgumentList.Add($argument) }
    $process = [Diagnostics.Process]::Start($start)
    try {
        $stdout = $process.StandardOutput.ReadToEndAsync()
        $stderr = $process.StandardError.ReadToEndAsync()
        if (!$process.WaitForExit(60000)) {
            $process.Kill()
            $process.WaitForExit()
            throw "Wxele timed out running $($Arguments[0])."
        }
        if ($process.ExitCode -ne 0) {
            throw "Wxele failed running $($Arguments[0]) on $($Arguments[1]): $($stderr.GetAwaiter().GetResult())"
        }
        return $stdout.GetAwaiter().GetResult()
    } finally {
        $process.Dispose()
    }
}

$results = foreach ($extension in $expected) {
    $format = $extension.Substring(1)
    $export = Join-Path $directory.FullName "$format-export.pdf"
    $spooled = Join-Path $directory.FullName "$format-spooled.pdf"
    $summary = Invoke-Wxele (@('--export-print', $fixtures[$extension], $export) + $localeArguments)
    if ($summary -notmatch '(?m)^(\d+) pages, \d+ raster pages\s*$') {
        throw "Missing print export summary for $format."
    }
    $pages = [int]$Matches[1]
    $audit = @(Invoke-Wxele (@('--verify-printer-pdf', $fixtures[$extension], $spooled) + $localeArguments) | ConvertFrom-Json)
    if ($pages -lt 1 -or $audit.Count -ne $pages) {
        throw "Export and printer page counts differ for $format."
    }
    for ($index = 0; $index -lt $pages; $index++) {
        if ($audit[$index].source_page -ne ($index + 1)) {
            throw "Unexpected printer page order for $format."
        }
    }
    $exportPages = @(Get-PageSizes $export)
    $spooledPages = @(Get-PageSizes $spooled)
    if ($exportPages.Count -ne $pages -or $spooledPages.Count -ne $pages) {
        throw "PDF page counts for $format differ from the expected $pages pages (export: $($exportPages.Count), printer: $($spooledPages.Count))."
    }
    for ($index = 0; $index -lt $pages; $index++) {
        $exportPage = $exportPages[$index]
        $spooledPage = $spooledPages[$index]
        if ([Math]::Abs($exportPage.WidthPt - $spooledPage.WidthPt) -gt $TolerancePt -or
            [Math]::Abs($exportPage.HeightPt - $spooledPage.HeightPt) -gt $TolerancePt) {
            throw "PDF page $($index + 1) for $format differs in size by more than $TolerancePt pt."
        }
    }
    [ordered]@{
        format = $format
        input = $fixtures[$extension]
        export = $export
        printer_pdf = $spooled
        pages = $pages
        export_page_sizes = $exportPages
        printer_page_sizes = $spooledPages
        printer_pages = $audit
    }
}
$verification = Join-Path $directory.FullName 'verification.json'
ConvertTo-Json -InputObject @($results) -Depth 12 |
    Set-Content -LiteralPath $verification -Encoding utf8
$results | ForEach-Object { Write-Output "$($_.format): $($_.pages) pages verified" }
if ($CompareDrawingBounds) {
    $drawingReport = Join-Path $directory.FullName 'drawing-bounds.json'
    if (!$PSBoundParameters.ContainsKey('DrawingTolerancePx')) {
        $DrawingTolerancePx = [int][Math]::Round(2 * $DrawingDpi / 96)
    }
    & $python (Join-Path $PSScriptRoot 'compare-print-drawing-bounds.py') $pdfRenderer $verification $drawingReport $DrawingTolerancePx $DrawingDpi
    if ($LASTEXITCODE -ne 0) { throw "Drawing comparison failed. Report: $drawingReport" }
    Write-Output "Drawing bounds and ink verified at $DrawingDpi dpi. Report: $drawingReport"
}
