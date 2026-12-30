# Run with Windows PowerShell and the in-box .NET Framework compiler.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $CliPath,
    [Parameter(Mandatory)][string] $OutputPath
)

$ErrorActionPreference = 'Stop'
$compiler = Join-Path ([Runtime.InteropServices.RuntimeEnvironment]::GetRuntimeDirectory()) 'csc.exe'
$cli = (Resolve-Path -LiteralPath $CliPath).ProviderPath
$output = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputPath)
if ($output -eq $cli -or [IO.Path]::GetExtension($output) -ne '.exe') {
    throw 'OutputPath must be a separate setup .exe.'
}

$work = Join-Path ([IO.Path]::GetTempPath()) ('rathole-x-build-' + [Guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $work
try {
    $source = [IO.File]::OpenRead($cli)
    try {
        if ($source.Length -eq 0) { throw 'Empty CLI executable.' }
        $hash = [Security.Cryptography.SHA256]::Create()
        try {
            [IO.File]::WriteAllBytes((Join-Path $work 'rathole-x.exe.sha256'), $hash.ComputeHash($source))
        } finally { $hash.Dispose() }
        $source.Position = 0
        $file = [IO.File]::Create((Join-Path $work 'rathole-x.exe.gz'))
        try {
            $gzip = [IO.Compression.GZipStream]::new($file, [IO.Compression.CompressionLevel]::Optimal)
            try { $source.CopyTo($gzip) } finally { $gzip.Dispose() }
        } finally { $file.Dispose() }
    } finally { $source.Dispose() }

    Push-Location -LiteralPath $work
    try {
        & $compiler /nologo /target:winexe /platform:anycpu /optimize+ /langversion:5 /codepage:65001 `
            /out:Setup.exe "/win32manifest:$PSScriptRoot\Setup.manifest" `
            /reference:System.Windows.Forms.dll /reference:System.Drawing.dll /reference:System.Web.Extensions.dll `
            /resource:rathole-x.exe.gz /resource:rathole-x.exe.sha256 `
            "$PSScriptRoot\Engine.cs" "$PSScriptRoot\Wizard.cs"
        if ($LASTEXITCODE -ne 0) { throw "Setup compilation failed (exit $LASTEXITCODE)." }
    } finally { Pop-Location }
    $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($output))
    [IO.File]::Copy((Join-Path $work 'Setup.exe'), $output, $true)
    Write-Output $output
} finally {
    Remove-Item -LiteralPath $work -Force -Recurse
}
