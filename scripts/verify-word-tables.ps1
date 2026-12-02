param([string]$Bundle = 'dist/word-table-final/wxele-0.1.0-windows-x64', [string]$Output = 'artifacts/word-table-release', [switch]$Editing, [switch]$VerticalMerges, [switch]$MergeFlow, [switch]$RowFlow)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$bundleRoot = (Resolve-Path -LiteralPath (Join-Path $root $Bundle)).Path
$exe = Join-Path $bundleRoot 'wxele.exe'
$out = Join-Path $root $Output
New-Item -ItemType Directory -Path $out -Force | Out-Null
function Invoke-App([string[]]$Arguments, [string]$Name) {
    $stdout = Join-Path $out "$Name.txt"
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
$cases = @(
    @{name='basic';file='表のセルと罫線.docx';pages=1},
    @{name='basic-edited';file='表のセルと罫線-本文編集.docx';pages=1},
    @{name='pagination';file='表の行の改ページ.docx';pages=2},
    @{name='headers';file='表の見出し行の繰り返し.docx';pages=2},
    @{name='headers-edited';file='表の見出し行の繰り返し-本文編集.docx';pages=2},
    @{name='character-indents';file='文字数単位のインデント.docx';pages=1}
)
if ($Editing) {
    $cases += @(
        @{name='inserted';file='リボンから挿入した表.docx';pages=1},
        @{name='row-added';file='表の行の追加.docx';pages=1},
        @{name='row-deleted';file='表の行の削除.docx';pages=1},
        @{name='column-added';file='表の列の追加.docx';pages=1},
        @{name='column-deleted';file='表の列の削除.docx';pages=1}
    )
}
if ($VerticalMerges) {
    $cases += @(
        @{name='vertical-before';file='縦結合の行編集-操作前.docx';pages=1},
        @{name='vertical-row-added';file='縦結合の行編集-行追加.docx';pages=1},
        @{name='vertical-origin-deleted';file='縦結合の行編集-開始行削除.docx';pages=1},
        @{name='vertical-column-added';file='縦結合の列編集-列追加.docx';pages=1},
        @{name='vertical-column-deleted';file='縦結合の列編集-列削除.docx';pages=1}
    )
}
if ($MergeFlow) {
    $cases += @{name='vertical-merge-flow';file='ページをまたぐ縦結合.docx';pages=2}
}
if ($RowFlow) {
    $cases += @(
        @{name='row-flow';file='長い表の行の改ページ.docx';pages=2},
        @{name='row-flow-cant-split';file='長い表の行の改ページ-分割禁止.docx';pages=3},
        @{name='row-flow-allow-split';file='長い表の行の改ページ-分割許可.docx';pages=2}
    )
}
foreach ($case in $cases) {
    $inputPath = Join-Path $bundleRoot ('examples/' + $case.file)
    $model = Invoke-App @('--inspect', $inputPath) ($case.name + '-model')
    if ($model.content.Text.Count -lt 1) { throw 'Missing document paragraphs' }
    $pdf = Join-Path $out ($case.name + '.pdf')
    $export = Invoke-App @('--export', $inputPath, $pdf) ($case.name + '-export')
    if ($export -ne "$($case.pages) pages, 0 raster pages") { throw "Unexpected export: $export" }
    $results += [ordered]@{name=$case.name;export=$export;paragraphs=$model.content.Text.Count;pdf_bytes=(Get-Item -LiteralPath $pdf).Length}
}
$source = Join-Path $bundleRoot $(if ($RowFlow) {'examples/長い表の行の改ページ.docx'} elseif ($MergeFlow) {'examples/ページをまたぐ縦結合.docx'} elseif ($VerticalMerges) {'examples/縦結合の列編集-列追加.docx'} elseif ($Editing) {'examples/表の列の追加.docx'} else {'examples/表の見出し行の繰り返し.docx'})
$paragraph = if ($RowFlow -or $MergeFlow) {'5'} elseif ($VerticalMerges) {'6'} elseif ($Editing) {'4'} else {'2'}
$capture = Join-Path $out 'header-control-preview.png'
Invoke-App @('--open', $source, '--ribbon', '挿入', '--capture-word-paragraph', $paragraph, '--preview', '--capture', $capture) 'capture' | Out-Null
if (-not (Test-Path -LiteralPath $capture)) { throw 'Missing native capture' }
$printerPdf = Join-Path $out ('windows-print-' + [guid]::NewGuid().ToString('N') + '.pdf')
$printer = @(Invoke-App @('--verify-printer-pdf', $source, $printerPdf) 'windows-print')
$expectedPrinterPages = if ($RowFlow -or $MergeFlow) {2} elseif ($Editing -or $VerticalMerges) {1} else {2}
if ($printer.Count -ne $expectedPrinterPages) { throw 'Unexpected virtual-printer page count' }
[ordered]@{cases=$results;capture=$capture;printer=$printer;printer_pdf=$printerPdf;printer_bytes=(Get-Item -LiteralPath $printerPdf).Length} |
    ConvertTo-Json -Depth 12 | Set-Content -LiteralPath (Join-Path $out 'verification.json') -Encoding utf8
Write-Output "Verified: $out"
