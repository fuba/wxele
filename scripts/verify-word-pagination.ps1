param([string]$Bundle = 'dist/word-pagination-final/wxele-0.1.0-windows-x64', [string]$Output = 'artifacts/word-pagination-release')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$bundleRoot = (Resolve-Path -LiteralPath (Join-Path $root $Bundle)).Path
$exe = Join-Path $bundleRoot 'wxele.exe'
$out = Join-Path $root $Output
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
$cases = @(
    @{name='keep'; file='段落の改ページ制御.docx'},
    @{name='keep-disabled'; file='段落の改ページ制御-分離を許可.docx'},
    @{name='widow'; file='段落の先頭末尾の分離防止.docx'},
    @{name='widow-disabled'; file='段落の先頭末尾の分離防止-分離を許可.docx'}
)
$results = @()
foreach ($case in $cases) {
    $inputPath = Join-Path $bundleRoot ('examples/' + $case.file)
    $model = Invoke-App @('--inspect', $inputPath) ($case.name + '-model')
    $pdf = Join-Path $out ($case.name + '.pdf')
    $export = Invoke-App @('--export', $inputPath, $pdf) ($case.name + '-export')
    if (-not (Test-Path -LiteralPath $pdf)) { throw "Missing PDF $pdf" }
    $results += [ordered]@{ name=$case.name; export=$export; pdf_bytes=(Get-Item -LiteralPath $pdf).Length; pagination=@($model.content.Text | ForEach-Object {$_.format.pagination}) }
}
$source = Join-Path $bundleRoot ('examples/' + $cases[0].file)
$capture = Join-Path $out 'ribbon-preview.png'
Invoke-App @('--open', $source, '--ribbon', '挿入', '--preview', '--capture', $capture) 'capture' | Out-Null
if (-not (Test-Path -LiteralPath $capture)) { throw 'Missing native capture' }
$printerPdf = Join-Path $out ('windows-print-' + [guid]::NewGuid().ToString('N') + '.pdf')
$printer = Invoke-App @('--verify-printer-pdf', $source, $printerPdf) 'windows-print'
[ordered]@{ cases=$results; native_capture=$capture; printer=$printer; printer_pdf=$printerPdf; printer_bytes=(Get-Item -LiteralPath $printerPdf).Length } |
    ConvertTo-Json -Depth 12 | Set-Content -LiteralPath (Join-Path $out 'verification.json') -Encoding utf8
Write-Output "Verified: $out"
