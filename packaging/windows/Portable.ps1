# Bundle the same executable used by setup. Do not include configs or logs.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $CliPath,
    [Parameter(Mandatory)][string] $OutputPath
)

$ErrorActionPreference = 'Stop'
$cli = (Resolve-Path -LiteralPath $CliPath).ProviderPath
if ([IO.Path]::GetFileName($cli) -ne 'rathole-x.exe') {
    throw 'The guide requires an executable named rathole-x.exe.'
}
$archive = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputPath)
if ([IO.Path]::GetExtension($archive) -ne '.zip') { throw 'OutputPath must end in .zip.' }
$files = @($cli, (Join-Path $PSScriptRoot 'guide.cmd'), (Join-Path $PSScriptRoot '..\..\LICENSE'))
$null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($archive))
Compress-Archive -LiteralPath $files -DestinationPath $archive -Force

Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead($archive)
try {
    if ($zip.Entries.Count -ne $files.Count) { throw 'Unexpected portable archive contents.' }
    foreach ($file in $files) {
        $entry = $zip.GetEntry([IO.Path]::GetFileName($file))
        if (!$entry) { throw "Missing $file in portable archive." }
        $stream = $entry.Open()
        try {
            if ((Get-FileHash -InputStream $stream).Hash -ne (Get-FileHash -LiteralPath $file).Hash) {
                throw "Portable archive verification failed for $file."
            }
        } finally { $stream.Dispose() }
    }
} finally { $zip.Dispose() }
Write-Output $archive
