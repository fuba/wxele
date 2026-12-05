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
