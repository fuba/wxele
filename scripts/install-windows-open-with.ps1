#Requires -Version 7.0
[CmdletBinding(SupportsShouldProcess)]
param([switch]$Remove)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'This registration is available on Windows.' }

$registration = 'Software\Classes\Applications\wxele.exe'
$owner = 'WxeleManagedRegistration'
$registry = [Microsoft.Win32.Registry]::CurrentUser
if ($Remove) {
    $existing = $registry.OpenSubKey($registration)
    if ($null -eq $existing) { return }
    try {
        if ($existing.GetValue($owner) -ne 'org.wxele.wxele') { return }
    } finally { $existing.Dispose() }
    if ($PSCmdlet.ShouldProcess("HKCU\$registration", 'Remove Wxele Open with registration')) {
        $registry.DeleteSubKeyTree($registration, $false)
    }
    return
}

$executable = Get-Item -LiteralPath (Join-Path $PSScriptRoot 'wxele.exe')
if ($executable.PSIsContainer) { throw 'Run this script from the unpacked Windows distribution.' }
if (-not $PSCmdlet.ShouldProcess("HKCU\$registration", 'Register Wxele for Open with')) { return }

$existing = $registry.OpenSubKey($registration)
if ($null -ne $existing) {
    try {
        if ($existing.GetValue($owner) -ne 'org.wxele.wxele') {
            throw 'An Open with registration for wxele.exe already exists and is managed by another installer.'
        }
    } finally { $existing.Dispose() }
}

$key = $registry.CreateSubKey($registration)
try {
    $key.SetValue($owner, 'org.wxele.wxele')
    $key.SetValue('FriendlyAppName', 'Wxele')
    $types = $key.CreateSubKey('SupportedTypes')
    try {
        foreach ($extension in '.xlsx', '.xls', '.docx', '.doc', '.pptx', '.ppt') {
            $types.SetValue($extension, '')
        }
    } finally { $types.Dispose() }
    $command = $key.CreateSubKey('shell\open\command')
    try {
        $command.SetValue('', ('"{0}" "%1"' -f $executable.FullName))
    } finally { $command.Dispose() }
} finally { $key.Dispose() }
