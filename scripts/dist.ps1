# Build a local Windows Debug kit. Release payloads are built by GitHub Actions.
[CmdletBinding()]
param([string] $OutputDirectory)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (!$OutputDirectory) { $OutputDirectory = Join-Path $root 'dist\windows-debug' }
$packaging = Join-Path $root 'packaging\windows'
$destination = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
$windowsPowerShell = Join-Path ([Environment]::SystemDirectory) 'WindowsPowerShell\v1.0\powershell.exe'
if (!(Test-Path -LiteralPath $windowsPowerShell)) { throw 'Run this script on Windows with Windows PowerShell 5.1 installed.' }

Push-Location -LiteralPath $root
try {
    # Use Cargo's actual artifact path, including custom target directories.
    $cli = & cargo build --locked --bin rathole-x --message-format=json-render-diagnostics |
        ForEach-Object {
            $artifact = $_ | ConvertFrom-Json
            if ($artifact.reason -eq 'compiler-artifact' -and $artifact.target.name -eq 'rathole-x' -and $artifact.executable) {
                $artifact.executable
            }
        }
    if ($LASTEXITCODE -ne 0 -or !$cli) { throw 'Cargo did not build rathole-x.exe.' }
} finally { Pop-Location }

$stage = Join-Path ([IO.Path]::GetTempPath()) ('rathole-x-dist-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $stage
try {
    $setup = Join-Path $stage 'rathole-x-debug-setup.exe'
    $preview = Join-Path $stage 'rathole-x-preview.exe'
    $portable = Join-Path $stage 'rathole-x-debug.zip'
    & (Join-Path $packaging 'Portable.ps1') -CliPath $cli -OutputPath $portable | Out-Null
    # Build the admin package, then exercise non-elevating NSIS previews.
    $ps = @('-NoProfile', '-NonInteractive', '-STA', '-File')
    & $windowsPowerShell @ps (Join-Path $packaging 'Build.ps1') -CliPath $cli -OutputPath $setup | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Windows setup build failed.' }
    & $windowsPowerShell @ps (Join-Path $packaging 'Build.ps1') -CliPath $cli -OutputPath $preview -UiPreview | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Windows preview build failed.' }
    & $windowsPowerShell @ps (Join-Path $packaging 'Smoke.ps1') -CliPath $cli -SetupPath $setup
    if ($LASTEXITCODE -ne 0) { throw 'Windows setup verification failed.' }

    $checksums = Join-Path $stage 'sha256sums.txt'
    $lines = foreach ($path in $setup, $preview, $portable) {
        '{0}  {1}' -f (Get-FileHash -LiteralPath $path).Hash.ToLowerInvariant(), [IO.Path]::GetFileName($path)
    }
    [IO.File]::WriteAllLines($checksums, $lines, [Text.Encoding]::ASCII)
    $null = [IO.Directory]::CreateDirectory($destination)
    foreach ($path in $setup, $preview, $portable, $checksums) {
        $output = Join-Path $destination ([IO.Path]::GetFileName($path))
        [IO.File]::Copy($path, $output, $true)
        Write-Output $output
    }
} finally {
    Remove-Item -LiteralPath $stage -Recurse -Force
}
