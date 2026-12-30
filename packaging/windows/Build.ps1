# Windows NSIS build. The installed application needs neither PowerShell nor .NET.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $CliPath,
    [Parameter(Mandatory)][string] $OutputPath,
    [switch] $UiPreview,
    [ValidateSet('en', 'zh')][string] $Language
)

$ErrorActionPreference = 'Stop'
$cli = (Resolve-Path -LiteralPath $CliPath).ProviderPath
$output = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputPath)
if ($output -eq $cli -or [IO.Path]::GetExtension($output) -ne '.exe') {
    throw 'OutputPath must be a separate setup .exe.'
}
if (!(Get-Item -LiteralPath $cli).Length) { throw 'Empty CLI executable.' }
if ($Language -and !$UiPreview) { throw 'Only smoke-test previews can override the display language.' }

# Keep a verified archive in Cargo's ignored output tree, not a machine-wide
# installation. NSISDIR permits an existing or offline Unicode NSIS 3 toolchain.
function Get-NsisDirectory($work) {
    if ($env:NSISDIR) { return (Resolve-Path -LiteralPath $env:NSISDIR).ProviderPath }
    $version = '3.13'
    $expected = 'ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8'
    $cache = [IO.Directory]::CreateDirectory((Join-Path $PSScriptRoot '..\..\target\tools'))
    $zip = Join-Path $cache.FullName "nsis-$version.zip"
    if (!(Test-Path -LiteralPath $zip)) {
        $download = Join-Path $work 'nsis.zip'
        $url = "https://downloads.sourceforge.net/project/nsis/NSIS%203/$version/nsis-$version.zip"
        & curl.exe --fail --silent --show-error --location --proto '=https' --max-time 120 --output $download $url
        if ($LASTEXITCODE -ne 0) { throw 'Could not download NSIS. Set NSISDIR to a local NSIS 3 installation.' }
        if ((Get-FileHash -LiteralPath $download).Hash -ne $expected) { throw 'NSIS download checksum mismatch.' }
        [IO.File]::Copy($download, $zip, $true)
    }
    if ((Get-FileHash -LiteralPath $zip).Hash -ne $expected) { throw "Invalid NSIS archive: $zip" }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::ExtractToDirectory($zip, $work)
    return Join-Path $work "nsis-$version"
}

$work = Join-Path ([IO.Path]::GetTempPath()) ('rathole-x-build-' + [Guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $work
try {
    $nsis = Get-NsisDirectory $work
    $compiler = Join-Path $nsis 'Bin\makensis.exe'
    if (!(Test-Path -LiteralPath $compiler)) { $compiler = Join-Path $nsis 'makensis.exe' }
    $options = @('/V2', '/NOCD', '/NOCONFIG', '/INPUTCHARSET', 'UTF8', "/DCLI=$cli", "/DOUTPUT=$work\RatholePackage.exe")
    if ($UiPreview) {
        $options += '/DUI_PREVIEW'
        if ($Language) { $options += "/DPREVIEW_LANG=$Language" }
    }
    Push-Location -LiteralPath $PSScriptRoot
    try {
        & $compiler @options 'Setup.nsi'
        if ($LASTEXITCODE -ne 0) { throw "NSIS compilation failed (exit $LASTEXITCODE)." }
    } finally { Pop-Location }
    $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($output))
    [IO.File]::Copy((Join-Path $work 'RatholePackage.exe'), $output, $true)
    Write-Output $output
} finally {
    Remove-Item -LiteralPath $work -Force -Recurse
}
