param([string]$Bundle = 'dist/word-indent-final/wxele-0.1.0-windows-x64')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$bundleRoot = (Resolve-Path -LiteralPath (Join-Path $root $Bundle)).Path
$exe = Join-Path $bundleRoot 'wxele.exe'
$out = Join-Path $root 'artifacts/word-indent-release'
New-Item -ItemType Directory -Path $out -Force | Out-Null
function Invoke-App([string[]]$Arguments, [string]$Name) {
    $stdout = Join-Path $out "$Name.json"
    $stderr = Join-Path $out "$Name-error.txt"
    $quoted = @($Arguments | ForEach-Object { '"' + $_ + '"' })
    $process = Start-Process -FilePath $exe -ArgumentList $quoted -WorkingDirectory $root -WindowStyle Hidden -Wait -PassThru -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    if ($process.ExitCode -ne 0) { throw "Application failed ($Name): $(Get-Content -LiteralPath $stderr -Raw)" }
    if ((Get-Item -LiteralPath $stdout).Length) {
        $value = Get-Content -LiteralPath $stdout -Raw
        if ($value.TrimStart().StartsWith('{') -or $value.TrimStart().StartsWith('[')) { return $value | ConvertFrom-Json }
        return $value.Trim()
    }
}
$results = @()
foreach ($case in @(@{name='sides';file='段落の左右インデント.docx'}, @{name='first';file='先頭行とぶら下げインデント.docx'})) {
    $inputPath = Join-Path $bundleRoot ('examples/' + $case.file)
    $model = Invoke-App @('--inspect', $inputPath) ($case.name + '-model')
    $indents = @($model.content.Text | ForEach-Object {$_.format.indent})
    if ($indents.Count -ne 4) { throw 'Expected four example paragraphs' }
    if ($case.name -eq 'first' -and (($indents.first_line -join ',') -ne '24,-24,36,-36')) { throw 'Unexpected first-line indents' }
    if ($case.name -eq 'sides' -and (($indents.left -join ',') -ne '0,36,36,-18')) { throw 'Unexpected side indents' }
    $pdf = Join-Path $out ($case.name + '.pdf')
    $export = Invoke-App @('--export', $inputPath, $pdf) ($case.name + '-export')
    if ($export -ne '1 pages, 0 raster pages') { throw "Unexpected export: $export" }
    $capture = Join-Path $out ($case.name + '-preview.png')
    Invoke-App @('--open', $inputPath, '--ribbon', 'ホーム', '--preview', '--capture', $capture) ($case.name + '-capture') | Out-Null
    if (-not (Test-Path -LiteralPath $capture)) { throw 'Missing native capture' }
    $results += [ordered]@{name=$case.name;indents=$indents;export=$export;pdf_bytes=(Get-Item -LiteralPath $pdf).Length;capture=$capture}
}
$source = Join-Path $bundleRoot 'examples/先頭行とぶら下げインデント.docx'
$printerPdf = Join-Path $out ('windows-print-' + [guid]::NewGuid().ToString('N') + '.pdf')
$printer = @(Invoke-App @('--verify-printer-pdf', $source, $printerPdf) 'windows-print')
if ($printer.Count -ne 1) { throw 'Expected one virtual-printer page' }
[ordered]@{cases=$results;printer=$printer;printer_pdf=$printerPdf;printer_bytes=(Get-Item -LiteralPath $printerPdf).Length} |
    ConvertTo-Json -Depth 12 | Set-Content -LiteralPath (Join-Path $out 'verification.json') -Encoding utf8
Write-Output "Verified: $out"
