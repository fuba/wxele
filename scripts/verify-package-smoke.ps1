#Requires -Version 7.0
param(
    [Parameter(Mandatory)][string]$Bundle,
    [Parameter(Mandatory, ParameterSetName='Files')][string[]]$InputFiles,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [string]$Locale,
    [string]$FitWorkbooks,
    [string]$EditedWorkbooks,
    [string]$MultiSelectionDirectory,
    [switch]$MultiSelectionEdits,
    [switch]$ChartColumns,
    [switch]$PrintBreaks,
    [string]$InvoiceDirectory,
    [switch]$RankedSales,
    [switch]$PhoneticSamples,
    [switch]$PortableFonts,
    [string]$SalesTableDirectory,
    [string]$TimeWorkbookDirectory,
    [switch]$MonthlySales,
    [switch]$PageParity,
    [switch]$PrintPreviews,
    [switch]$Headless,
    [switch]$IncludePrintLayout,
    [string]$PageSetupWorkbooks,
    [string]$DraggedMargins,
    [string]$EditedWordPicture,
    [switch]$LinkedReports,
    [switch]$ExtendedReports,
    [switch]$AppendedTables,
    [switch]$WidenedTables,
    [switch]$SeparatedSums,
    [switch]$ReturnedTables,
    [switch]$TableLayouts,
    [switch]$SelectionScales,
    [switch]$SelectionTitles,
    [Parameter(Mandatory, ParameterSetName='Ime')][string]$ImeDirectory
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath $Bundle).Path
& (Join-Path $PSScriptRoot 'verify-package.ps1') -Bundle $root
$manifest = Get-Content -Raw -LiteralPath (Join-Path $root 'package-manifest.json') | ConvertFrom-Json
$program = Join-Path $root $manifest.binary

$formats = @('xlsx', 'xls', 'docx', 'doc', 'pptx', 'ppt')
if ($PSCmdlet.ParameterSetName -eq 'Ime') {
    $InputFiles = @($formats | ForEach-Object { Join-Path $ImeDirectory "edited.$_" })
}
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
$outputs = @($formats | ForEach-Object { "$_.pdf" })
$examples = @('見積書.xlsx','見積書.xls','請求書.xlsx','案内状.docx','案内状.doc','月次報告書.docx')
$phoneticBooks = @('セルのふりがな.xls','セルのふりがな.xlsx')
if ($PhoneticSamples) { $examples += $phoneticBooks }
if ($MonthlySales -or $PageParity) { $examples += "売上月報.xlsx" }
$fitSamples = @("fit-wide.xlsx", "fit-one.xlsx", "fit-actual.xlsx")
if ($FitWorkbooks) { $examples += $fitSamples }
$editedSamples = @('edited-estimate.xlsx', 'edited-roster.xlsx', 'edited-monthly.xlsx', 'edited-legacy.xls', 'edited-summary.xlsx')
$linkedSamples = @('linked.xlsx', 'linked.xls')
if ($AppendedTables -and !$ExtendedReports) {
    throw 'Specify -ExtendedReports with -AppendedTables.'
}
if ($ExtendedReports) {
    $linkedSamples += @('refreshed.xlsx', 'refreshed.xls')
    $tableSamples = @('pasted-table.docx', 'edited-table.docx', 'edited-table.doc')
    if ($AppendedTables) { $tableSamples += @('appended-table.docx', 'appended-table.doc') }
    $editedSamples += $tableSamples
}
if ($LinkedReports -or $ExtendedReports) {
    if (!$EditedWorkbooks) { throw 'Specify -EditedWorkbooks with -LinkedReports or -ExtendedReports.' }
    $editedSamples += $linkedSamples
}
$returnedSamples = @('returned-docx.xlsx', 'returned-doc.xlsx')
if ($ReturnedTables) {
    if (!$EditedWorkbooks) { throw 'Specify -EditedWorkbooks with -ReturnedTables.' }
    $editedSamples += $returnedSamples
}
$layoutDocs = @('returned-docx.docx', 'returned-doc.docx')
$sizedBooks = @('sized-docx.xlsx', 'sized-doc.xlsx')
if ($TableLayouts) {
    if (!$EditedWorkbooks) { throw 'Specify -EditedWorkbooks with -TableLayouts.' }
    $editedSamples += $layoutDocs + $sizedBooks
}
if ($RankedSales) {
    if (!$EditedWorkbooks) { throw 'Specify -EditedWorkbooks with -RankedSales.' }
    $editedSamples += @('ranked-sales.xlsx', 'ranked-sales-stale.xlsx')
}
if ($WidenedTables -or $SeparatedSums) {
    if (!$EditedWorkbooks) { throw 'Specify -EditedWorkbooks for widened tables or separated sums.' }
    if ($WidenedTables) { $editedSamples += @('widened-table.docx', 'widened-table.doc') }
    if ($SeparatedSums) { $editedSamples += 'separated-sums.xlsx' }
}
if ($EditedWorkbooks) {
    $examples += $editedSamples
    $outputs += @($editedSamples | ForEach-Object { "$_.json" })
}
$invoices = @{}
if ($InvoiceDirectory) {
    foreach ($case in 'xls-pages', 'xlsx-pages', 'xls-calculated', 'xlsx-calculated') {
        $invoices["invoice-$case.xlsx"] = Join-Path $InvoiceDirectory $case '請求書.xlsx'
    }
    $examples += $invoices.Keys
    $outputs += @($invoices.Keys | ForEach-Object { "$_.json" })
}
$pictureSample = 'edited-picture.docx'
if ($EditedWordPicture) {
    $examples += $pictureSample
    $outputs += "$pictureSample.json"
}
$dragSamples = @('dragged.xlsx', 'dragged.xls')
if ($DraggedMargins) { $examples += $dragSamples }
$setupSamples = @()
if ($IncludePrintLayout -and !$PageSetupWorkbooks) { throw 'Specify -PageSetupWorkbooks with -IncludePrintLayout.' }
if ($PageSetupWorkbooks) {
    $routes = [ordered]@{
        paper = @('wide','one','actual')
        margins = @('wide','one','actual')
    }
    if ($IncludePrintLayout) {
        $routes['center'] = @('horizontal','both','vertical','off')
        $routes['titles'] = @('rows','both','columns','off')
    }
    foreach ($route in $routes.Keys) {
        foreach ($mode in $routes[$route]) {
            foreach ($ext in 'xlsx','xls') {
                $setupSamples += "$route-$mode.$ext"
            }
        }
    }
    $examples += $setupSamples
}
$timeSamples = @()
if ($TimeWorkbookDirectory) {
    $timeSamples = @('clock-entry.xlsx', 'clock-converted.xlsx', 'clock-summary.xlsx')
    $examples += $timeSamples
}
$selectionCases = [ordered]@{}
if ($SelectionScales -or $SelectionTitles) {
    if (!$EditedWorkbooks) { throw 'Specify -EditedWorkbooks for selection exports.' }
    $modes = @()
    if ($SelectionScales) { $modes += 'sheet', 'actual', 'width', 'page' }
    if ($SelectionTitles) { $modes += 'titles' }
    foreach ($sample in 'sized-docx.xlsx', 'sized-doc.xlsx', 'selection.xls') {
        foreach ($mode in $modes) {
            $selectionCases["selection-$mode-$sample"] = @{
                File = $sample
                Range = if ($sample -eq 'selection.xls') { 'A1:J131' } else { 'E1:G102' }
                Scale = if ($mode -eq 'titles') { 'actual' } else { $mode }
                Titles = $mode -eq 'titles'
            }
        }
    }
}
if ($PrintBreaks) {
    if (!$MultiSelectionDirectory) { throw 'Specify -MultiSelectionDirectory for print breaks.' }
    foreach ($extension in 'xls', 'xlsx') {
        foreach ($stage in 'split', 'removed', 'restored', 'titles', 'trailing') {
            $selectionCases["break-$stage.$extension"] = @{
                File = "$stage.$extension"
                Directory = Join-Path $MultiSelectionDirectory "break-$extension"
                SavedScope = $true
            }
        }
    }
}
if ($ChartColumns) {
    if (!$MultiSelectionDirectory) { throw 'Specify -MultiSelectionDirectory for chart columns.' }
    foreach ($mode in 'headers', 'plain', 'raw') {
        $selectionCases["chart-$mode.xlsx"] = @{
            File = 'saved-result.xlsx'
            Directory = Join-Path $MultiSelectionDirectory "chart-$mode"
            ChartMode = $mode
        }
    }
}
if ($MultiSelectionEdits -and !$MultiSelectionDirectory) {
    throw 'Specify -MultiSelectionDirectory for multi-selection edits.'
}
if ($MultiSelectionDirectory) {
    $stages = 'result', 'cleared', 'filled', 'widths', 'heights'
    if ($MultiSelectionEdits) {
        $stages += 'formulas', 'values', 'deleted', 'inserted', 'fitted', 'hidden'
        foreach ($extension in 'xlsx', 'xls') {
            foreach ($stage in 'selected', 'excluded') {
                $selectionCases["multi-$stage.$extension"] = @{
                    File = "$stage.$extension"
                    Directory = Join-Path $MultiSelectionDirectory $extension
                    SavedScope = $true
                }
            }
        }
    }
    foreach ($stage in $stages) {
        $selectionCases["multi-$stage.xlsx"] = @{
            File = "$stage.xlsx"
            Directory = $MultiSelectionDirectory
        }
    }
}
$outputs += @($selectionCases.Keys | ForEach-Object { "$_.pdf" })
if ($PageParity) { $outputs += @('monthly-odd.pdf', 'monthly-even.pdf') }
$outputs += @($examples | ForEach-Object { "$_.pdf" })
if (!$Headless) { $outputs += 'spreadsheet.png' }
foreach ($name in $outputs) {
    if (Test-Path -LiteralPath (Join-Path $output $name)) {
        throw "Output already exists: $(Join-Path $output $name)"
    }
}

function Invoke-PackagedWxele([string[]]$Arguments) {
    $start = [Diagnostics.ProcessStartInfo]::new($program)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.StandardOutputEncoding = [Text.Encoding]::UTF8
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    if ($PortableFonts) { $start.ArgumentList.Add("--portable-fonts") }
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

function Export-PrintPreviews([string]$SourceFile, [string]$Sample, [string]$Summary, [string[]]$Scope = @()) {
    if (!$PrintPreviews) { return }
    $count = [int]($Summary.Trim().Split(' ')[0])
    for ($page = 1; $page -le $count; $page++) {
        $preview = Join-Path $output "$Sample.page-$page.png"
        if (Test-Path -LiteralPath $preview) { throw "Output already exists: $preview" }
        $null = Invoke-PackagedWxele (@('--render', $SourceFile, $preview, '--print-layout', '--page', "$page") + $Scope + $localeArguments)
        Assert-FileHeader $preview '89504E470D0A1A0A'
    }
}

$localeArguments = @(if ($Locale) { '--locale'; $Locale })
foreach ($name in $selectionCases.Keys) {
    $case = $selectionCases[$name]
    $directory = $case.Directory ?? $EditedWorkbooks
    $source = (Get-Item -LiteralPath (Join-Path $directory $case.File)).FullName
    $before = (Get-FileHash -Algorithm SHA256 -LiteralPath $source).Hash
    if ($case.ChartMode) {
        $book = Invoke-PackagedWxele @('--inspect', $source) | ConvertFrom-Json -AsHashtable
        $charts = $book.content.Sheets[0].charts
        if ($charts.Count -ne 1 -or $charts[0].series.Count -ne 2) {
            throw "Expected a single chart with two series in $name"
        }
        $first = if ($case.ChartMode -eq 'raw') { 1 } else { 2 }
        foreach ($index in 0, 1) {
            $series = $charts[0].series[$index]
            $column = @('C', 'D')[$index]
            $title = if ($case.ChartMode -eq 'headers') { @('売上', '利益')[$index] } else { "系列$($index + 1)" }
            $cell = if ($case.ChartMode -eq 'headers') { "${column}1" } else { '' }
            if ($series.range -cne "A${first}:${column}4" -or $series.name -cne $title -or [string]$series.name_cell -cne $cell) {
                throw "Unexpected series $index in $name"
            }
        }
    } elseif ($case.Directory -and !$case.SavedScope) {
        $book = Invoke-PackagedWxele @('--inspect', $source) | ConvertFrom-Json -AsHashtable
        $sheet = $book.content.Sheets[0]
        $cells = $sheet.cells
        $keys = 'A3', 'B3', 'C3', 'D3', 'E3'
        $values = switch ($case.File) {
            'deleted.xlsx' {
                $keys = 'A3', 'B3', 'C3'
                '8', '100', '10'
            }
            'inserted.xlsx' {
                $keys = 'B3', 'C3', 'E3', 'F3', 'G3'
                '12', '8', '11', '100', '10'
            }
            'result.xlsx' { '100', '8', '10', '100', '10' }
            'cleared.xlsx' { '', '8', '', '100', '10' }
            default { '12', '8', '11', '100', '10' }
        }
        for ($i = 0; $i -lt $keys.Count; $i++) {
            $key = $keys[$i]
            if (!$cells.Contains($key) -or $cells[$key].value -cne $values[$i]) {
                throw "Incorrect value at $key in $name"
            }
        }
        if ($case.File -eq 'inserted.xlsx') {
            if ($cells.B3.input -cne '=E3+1' -or $cells.E3.input -cne '=G3+1') {
                throw "Incorrect references after column insertion in $name"
            }
        } elseif ($values[0] -eq '12' -and
            ($cells.A3.input -cne '=C3+1' -or $cells.C3.input -cne '=E3+1')) {
            throw "Incorrect relative formula in $name"
        }
        if ($case.File -eq 'formulas.xlsx' -and
            ($cells.A4.input -cne '=C4+1' -or $cells.C4.input -cne '=E4+1' -or
             $cells.A4.value -cne '2' -or $cells.C4.value -cne '1')) {
            throw "Incorrect pasted formulas in $name"
        }
        if ($case.File -eq 'values.xlsx' -and
            ($cells.A4.input -cne '11' -or $cells.C4.input -cne '11')) {
            throw "Expected constant values in $name"
        }
        if ($case.File -in 'fitted.xlsx', 'hidden.xlsx') {
            if ($sheet.widths['1'] -le 0 -or $sheet.widths['3'] -le 0 -or $sheet.widths.Contains('2')) {
                throw "Unexpected fitted widths in $name"
            }
            $expectedHidden = if ($case.File -eq 'hidden.xlsx') { '1,3' } else { '' }
            if (($sheet.hidden_columns -join ',') -ne $expectedHidden) {
                throw "Unexpected hidden columns in $name"
            }
        }
        if ($case.File -in 'widths.xlsx', 'heights.xlsx') {
            $axis = [IO.Path]::GetFileNameWithoutExtension($case.File)
            $sizes = $sheet[$axis]
            if ($sizes['1'] -le 0 -or $sizes['1'] -ne $sizes['3'] -or $sizes.Contains('2')) {
                throw "Incorrect disjoint resize in $name"
            }
        }
    }
    $scope = @()
    if ($case.Range) {
        $scope += '--selection', $case.Range, '--selection-scale', $case.Scale
    }
    if ($case.Titles) {
        $scope += '--selection-repeat-rows', '1', '--selection-repeat-columns', '1'
    }
    $pdf = Join-Path $output "$name.pdf"
    $summary = Invoke-PackagedWxele (@('--export-print', $source, $pdf) + $scope + $localeArguments)
    if ($summary.Trim() -notmatch '^[1-9][0-9]* pages, 0 raster pages$') {
        throw "Unexpected selection output for $name. Got $summary"
    }
    Assert-FileHeader $pdf '255044462D'
    Export-PrintPreviews $source $name $summary $scope
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $source).Hash -cne $before) {
        throw "Selection export modified $source"
    }
    Write-Output "$name $($summary.Trim())"
}
foreach ($name in $examples) {
    $source = Join-Path $root 'examples' $name
    if ($name -in $phoneticBooks) {
        $book = Invoke-PackagedWxele @('--inspect', $source) | ConvertFrom-Json -AsHashtable
        $cells = $book.content.Sheets[0].cells
        if ($cells.A2.input -cne '🦀 日本語' -or $cells.B2.input -cne '=PHONETIC(A2)' -or
            $cells.B2.value -cne '🦀 にほんご' -or !$cells.A2.show_phonetic) {
            throw "Invalid phonetic sample $name, B2=$($cells.B2.value)"
        }
        Write-Host "$name PHONETIC verified"
    }
    if ($name -in $timeSamples) {
        $source = (Get-Item -LiteralPath (Join-Path $TimeWorkbookDirectory $name)).FullName
    }
    if ($name -in $editedSamples -or $name -eq $pictureSample -or $invoices.ContainsKey($name)) {
        $inputPath = if ($invoices.ContainsKey($name)) { $invoices[$name] } elseif ($name -eq $pictureSample) { $EditedWordPicture } else { Join-Path $EditedWorkbooks $name }
        $source = (Get-Item -LiteralPath $inputPath).FullName
        $expectedHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $source).Hash
        $model = Invoke-PackagedWxele @('--inspect', $source)
        $inspected = $model | ConvertFrom-Json -AsHashtable
        if (!$inspected.source_sha256 -or [Convert]::ToHexString([byte[]]$inspected.source_sha256) -cne $expectedHash) {
            throw "Wrong source fingerprint for $name."
        }
        [IO.File]::WriteAllText((Join-Path $output "$name.json"), $model)
    }
    if ($name -in $dragSamples) { $source = (Get-Item -LiteralPath (Join-Path $DraggedMargins $name)).FullName }
    if ($name -in $fitSamples) { $source = (Get-Item -LiteralPath (Join-Path $FitWorkbooks $name)).FullName }
    if ($name -in $setupSamples) {
        $route, $filename = $name.Split('-', 2)
        $ext = [IO.Path]::GetExtension($filename).TrimStart('.')
        $source = (Get-Item -LiteralPath (Join-Path $PageSetupWorkbooks "$route-$ext" "fit-$filename")).FullName
    }
    $pdf = Join-Path $output "$name.pdf"
    $scopeArgs = @(if ($name -in $linkedSamples -or $name -eq 'clock-summary.xlsx') { '--sheet'; '集計' })
    $summary = Invoke-PackagedWxele (@('--export-print', $source, $pdf) + $scopeArgs + $localeArguments)
    $expected = if ($name -eq '月次報告書.docx') { '^2 pages, 0 raster pages$' } else { '^1 pages, [01] raster pages$' }
    if ($name -in $returnedSamples -or $name -in $linkedSamples -or $name -in @("売上月報.xlsx", "edited-monthly.xlsx")) { $expected = '^3 pages, 0 raster pages$' }
    if ($name -in $layoutDocs -or $name -in @('widened-table.docx', 'widened-table.doc')) { $expected = '^4 pages, 0 raster pages$' }
    if ($name -in $sizedBooks) { $expected = '^9 pages, 0 raster pages$' }
    if ($ExtendedReports -and $name -in $tableSamples) { $expected = '^4 pages, 0 raster pages$' }
    if ($name -in $fitSamples -or $name -in $setupSamples) {
        $expected = if ($name -like "*-one.*" -or $name -like "center-*") { "^1 pages, 0 raster pages$" } else { "^([2-9]|[1-9][0-9]+) pages, 0 raster pages$" }
    }
    if ($name -in @('ranked-sales.xlsx', 'ranked-sales-stale.xlsx')) { $expected = '^1 pages, 0 raster pages$' }
    if ($invoices.ContainsKey($name)) {
        $expected = if ($name -like '*-pages.xlsx') { '^4 pages, 0 raster pages$' } else { '^1 pages, 0 raster pages$' }
    }
    if ($summary.Trim() -notmatch $expected) {
        throw "Unexpected page count or rasterization for $name. Got $summary"
    }
    Assert-FileHeader $pdf '255044462D'
    Export-PrintPreviews $source $name $summary $scopeArgs
    if (($name -in $editedSamples -or $invoices.ContainsKey($name)) -and (Get-FileHash -Algorithm SHA256 -LiteralPath $source).Hash -cne $expectedHash) {
        throw "Source changed during export: $name"
    }
    Write-Output "$name $($summary.Trim())"
}
foreach ($format in $formats) {
    $expectedHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $fixtures[$format]).Hash
    $inspected = Invoke-PackagedWxele @('--inspect', $fixtures[$format]) | ConvertFrom-Json -AsHashtable
    if (!$inspected.source_sha256 -or [Convert]::ToHexString([byte[]]$inspected.source_sha256) -cne $expectedHash) {
        throw "Wrong source fingerprint for $format."
    }
    if ($PSCmdlet.ParameterSetName -eq 'Ime') {
        $value = switch -Wildcard ($format) {
            'xls*' { $inspected.content.Sheets[0].cells.A3.display }
            'doc*' { $inspected.content.Text[1].text }
            'ppt*' { $inspected.content.Slides[0].title }
        }
        if ($value -cne '東京') { throw "Missing IME edit in $format." }
        Write-Output "$format IME edit verified"
    }
    Write-Output "$format source SHA-256 verified"
    $pdf = Join-Path $output "$format.pdf"
    $summary = Invoke-PackagedWxele (@('--export-print', $fixtures[$format], $pdf) + $localeArguments)
    if ($summary.Trim() -notmatch '^[1-9]\d* pages, \d+ raster pages$') {
        throw "Missing print export summary for $format."
    }
    Assert-FileHeader $pdf '255044462D'
    Export-PrintPreviews $fixtures[$format] $format $summary
    Write-Output "$format $($summary.Trim())"
}

$scratch = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ([IO.Path]::GetRandomFileName()))
try {
    # No cached values. The package must calculate all three cells at open.
    $clockBook = Join-Path $scratch.FullName 'local-clock.xlsx'
    Copy-Item -LiteralPath (Join-Path $root 'examples' '見積書.xlsx') -Destination $clockBook
    $zip = [IO.Compression.ZipFile]::Open($clockBook, [IO.Compression.ZipArchiveMode]::Update)
    try {
        $sheet = @($zip.Entries | Where-Object { $_.FullName -match '^xl/worksheets/[^/]+[.]xml$' })
        if ($sheet.Count -ne 1) { throw 'Expected one worksheet in the estimate template' }
        $part = $sheet[0].FullName
        $sheet[0].Delete()
        $writer = [IO.StreamWriter]::new($zip.CreateEntry($part).Open(), [Text.UTF8Encoding]::new($false))
        try {
            $writer.Write(@'
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<sheetData><row r="1">
<c r="A1"><f>TODAY()</f></c>
<c r="B1"><f>NOW()</f></c>
<c r="C1"><f>ASC("ＡＢＣ１２３")&amp;DBCS("abc")</f></c>
</row></sheetData></worksheet>
'@)
        } finally { $writer.Dispose() }
    } finally { $zip.Dispose() }
    $before = [datetime]::Now.AddSeconds(-1).ToOADate()
    $clock = Invoke-PackagedWxele @('--inspect', $clockBook) | ConvertFrom-Json
    $after = [datetime]::Now.AddSeconds(1).ToOADate()
    $cells = $clock.content.Sheets[0].cells
    $today = [double]$cells.A1.value
    $now = [double]$cells.B1.value
    if ($today -notin @([math]::Floor($before), [math]::Floor($after)) -or
        -not ($now -ge $before -and $now -le $after) -or $cells.C1.value -cne 'ABC123ａｂｃ') {
        throw "Packaged formula check failed: TODAY=$today NOW=$now ASC/DBCS=$($cells.C1.value) expected local time $before..$after"
    }
    Write-Host 'Local TODAY/NOW and Japanese width conversions verified'
    foreach ($ext in 'csv','tsv') {
        $sep = if ($ext -eq 'csv') { ',' } else { "`t" }
        $file = Join-Path $scratch.FullName "sales.$ext"
        $data = "品番${sep}金額${sep}備考`r`n00123${sep}1200${sep}`"東京${sep}大阪`"`r`n"
        $encoding = if ($ext -eq 'csv') { [Text.Encoding]::UTF8 } else { [Text.Encoding]::Unicode }
        [IO.File]::WriteAllText($file, $data, $encoding)
        $book = Invoke-PackagedWxele @('--inspect', $file) | ConvertFrom-Json
        $cells = $book.content.Sheets[0].cells
        if ($null -ne $book.path -or $cells.A1.input -cne "'品番" -or
            $cells.A2.input -cne "'00123" -or $cells.B2.input -cne '1200' -or
            $cells.C2.input -cne "'東京${sep}大阪") {
            throw "Incorrect table import for $ext"
        }
        Write-Output "$ext import verified"
    }
} finally {
    $scratch.Delete($true)
}
if ($PageParity) {
    $source = Join-Path $root 'examples' '売上月報.xlsx'
    foreach ($sample in 'monthly-odd', 'monthly-even') {
        $pdf = Join-Path $output "$sample.pdf"
        $parity, $count = if ($sample -eq 'monthly-odd') { '奇数'; 2 } else { '偶数'; 1 }
        $summary = Invoke-PackagedWxele (@('--export-print', $source, $pdf, '--pages', $parity) + $localeArguments)
        if ($summary.Trim() -notmatch "^$count pages, 0 raster pages$") { throw "$sample returned $summary" }
        Assert-FileHeader $pdf '255044462D'
        Write-Output "$sample verified"
    }
}
if ($SalesTableDirectory) {
    foreach ($mode in 'append', 'paste', 'unique', 'header', 'sort') {
        $source = (Resolve-Path -LiteralPath (Join-Path $SalesTableDirectory "$mode.xlsx")).Path
        foreach ($part in 'sheet', 'chart') {
            $sample = "sales-$mode-$part"
            $scopeArgs = @(if ($part -eq 'chart') { '--chart'; '1' })
            $pdf = Join-Path $output "$sample.pdf"
            if (Test-Path -LiteralPath $pdf) { throw "Output already exists: $pdf" }
            $summary = Invoke-PackagedWxele (@('--export-print', $source, $pdf) + $scopeArgs + $localeArguments)
            if ($summary.Trim() -notmatch '^1 pages, [01] raster pages$') { throw "$sample returned $summary" }
            Assert-FileHeader $pdf '25504446'
            Export-PrintPreviews $source $sample $summary $scopeArgs
            Write-Output "$sample verified"
        }
    }
}
if ($Headless) { return }
$capture = Join-Path $output 'spreadsheet.png'
$null = Invoke-PackagedWxele @('--open', $fixtures.xlsx, '--capture-min-window', '--capture', $capture)
Assert-FileHeader $capture '89504E470D0A1A0A'
Write-Output "Packaged application launched and captured $capture"
