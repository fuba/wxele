#Requires -Version 7.0
param(
    [Parameter(Mandatory)][string]$Bundle,
    [Parameter(Mandatory)][string[]]$InputFiles,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [string]$Locale
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath $Bundle).Path
& (Join-Path $PSScriptRoot 'verify-package.ps1') -Bundle $root
$manifest = Get-Content -Raw -LiteralPath (Join-Path $root 'package-manifest.json') | ConvertFrom-Json
$program = Join-Path $root $manifest.binary

$formats = @('xlsx', 'xls', 'docx', 'doc', 'pptx', 'ppt')
$fixtures = @{}
foreach ($inputFile in $InputFiles) {
    $file = Get-Item -LiteralPath $inputFile
    $format = $file.Extension.TrimStart('.').ToLowerInvariant()
    if ($file.PSIsContainer -or $format -notin $formats -or $fixtures.ContainsKey($format)) {
        throw "Supply one file for each Office format. Unexpected or duplicate input: $inputFile"
    }
    $fixtures[$format] = $file.FullName
}
if ($fixtures.Count -ne $formats.Count) {
    throw 'Supply one XLSX, XLS, DOCX, DOC, PPTX and PPT fixture.'
}
$output = (New-Item -ItemType Directory -Path $OutputDirectory -Force).FullName
$outputs = @($formats | ForEach-Object { "$_.pdf" }) + @('spreadsheet.png')
foreach ($name in $outputs) {
    if (Test-Path -LiteralPath (Join-Path $output $name)) {
        throw "Output already exists: $(Join-Path $output $name)"
    }
}

function Invoke-PackagedWxele([string[]]$Arguments) {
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
        if ($process.ExitCode) {
            throw "Wxele failed running $($Arguments[0]): $($stderr.GetAwaiter().GetResult())"
        }
        return $stdout.GetAwaiter().GetResult()
    } finally {
        $process.Dispose()
    }
}

function Assert-FileHeader([string]$Path, [string]$Header) {
    $expected = [Convert]::FromHexString($Header)
    $actual = [byte[]]::new($expected.Length)
    $stream = [IO.File]::OpenRead($Path)
    try {
        $read = $stream.Read($actual, 0, $actual.Length)
        if ($read -ne $actual.Length -or [Convert]::ToHexString($actual) -cne $Header) {
            throw "Unexpected output format: $Path"
        }
    } finally {
        $stream.Dispose()
    }
}

$localeArguments = @(if ($Locale) { '--locale'; $Locale })
foreach ($format in $formats) {
    $pdf = Join-Path $output "$format.pdf"
    $summary = Invoke-PackagedWxele (@('--export-print', $fixtures[$format], $pdf) + $localeArguments)
    if ($summary.Trim() -notmatch '^[1-9]\d* pages, \d+ raster pages$') {
        throw "Missing print export summary for $format."
    }
    Assert-FileHeader $pdf '255044462D'
    Write-Output "$format $($summary.Trim())"
}

$capture = Join-Path $output 'spreadsheet.png'
$null = Invoke-PackagedWxele @('--open', $fixtures.xlsx, '--capture-min-window', '--capture', $capture)
Assert-FileHeader $capture '89504E470D0A1A0A'
Write-Output "Packaged application launched and captured $capture"
