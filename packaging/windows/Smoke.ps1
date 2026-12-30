# The default path renders both languages without elevation or machine changes.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $SetupPath,
    [Parameter(Mandatory)][string] $CliPath,
    [string] $ScreenshotDirectory,
    [switch] $VerifyServices
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$setup = [Reflection.Assembly]::LoadFrom((Resolve-Path -LiteralPath $SetupPath).ProviderPath)
$engine = $setup.GetType('RatholeXSetup.Engine', $true)
$cli = (Resolve-Path -LiteralPath $CliPath).ProviderPath
function Invoke-Engine($method, $arg) {
    $engine.GetMethod($method, [Reflection.BindingFlags]'Static,NonPublic').Invoke($null, @($arg.PSObject.BaseObject))
}
function New-Window($type, [object[]] $arguments) {
    $window = [Activator]::CreateInstance($setup.GetType("RatholeXSetup.$type", $true),
        [Reflection.BindingFlags]'Instance,NonPublic', $null, $arguments, $null)
    $window.StartPosition = 'Manual'
    $window.Location = [Drawing.Point]::new(-30000, -30000)
    $window.ShowInTaskbar = $false
    $window.Show()
    [Windows.Forms.Application]::DoEvents()
    return $window
}
function Save-Window($window, $label) {
    if (!$ScreenshotDirectory) { return }
    $dir = [IO.Directory]::CreateDirectory($ScreenshotDirectory)
    $bitmap = [Drawing.Bitmap]::new($window.Width, $window.Height)
    try {
        $window.DrawToBitmap($bitmap, [Drawing.Rectangle]::new(0, 0, $window.Width, $window.Height))
        $bitmap.Save((Join-Path $dir.FullName "$label.png"), [Drawing.Imaging.ImageFormat]::Png)
    } finally { $bitmap.Dispose() }
}
function Control($window, $name) { $window.Controls.Find($name, $true)[0] }
function Read-Request($window) {
    $window.GetType().GetMethod('ReadRequest', [Reflection.BindingFlags]'Instance,NonPublic').Invoke($window, @())
}
if (!$VerifyServices) {
    $dir = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid().ToString('N'))))
    $payload = Join-Path $dir.FullName 'rathole-x.exe'
    try {
        Invoke-Engine 'Extract' $payload
        if ((Get-FileHash $payload).Hash -ne (Get-FileHash $cli).Hash) { throw 'Wrong embedded executable' }
    } finally { $dir.Delete($true) }
    [Windows.Forms.Application]::EnableVisualStyles()
    foreach ($culture in 'en-US', 'zh-CN') {
        [Threading.Thread]::CurrentThread.CurrentUICulture = [Globalization.CultureInfo]::GetCultureInfo($culture)
        $form = New-Window 'InstallForm' @()
        try {
            if (($form.Text -match '[\u4e00-\u9fff]') -ne ($culture -eq 'zh-CN')) { throw 'Wrong setup language' }
            $name = Control $form 'serviceName'
            $name.Text = 'version'
            if ($null -ne (Read-Request $form)) { throw 'Accepted a reserved name' }
            $name.Text = 'relay'
            $server = Read-Request $form
            if ($server.Role -ne 'server' -or !$server.Token -or !(Control $form 'token').UseSystemPasswordChar) {
                throw 'Missing server role or generated, masked token'
            }
            Save-Window $form "$culture-server"
            (Control $form 'client').Checked = $true
            if ((Control $form 'token').Text -or (Control $form 'controlAddress').Text) { throw 'Client inherited server credentials or address' }
            $name.Text = 'home'
            (Control $form 'controlAddress').Text = 'relay.example.com:2333'
            if ($null -ne (Read-Request $form)) { throw 'Accepted a client without a token' }
            (Control $form 'token').Text = $server.Token
            (Control $form 'protocol').SelectedIndex = 1
            $client = Read-Request $form
            if ($client.Role -ne 'client' -or $client.Protocol -ne 'udp' -or $client.ForwardAddress -ne '127.0.0.1:22') { throw 'Wrong client target' }
            Save-Window $form "$culture-client"
        } finally { $form.Dispose() }
        $remove = New-Window 'UninstallForm' @('home')
        try {
            $target = Control $remove 'serviceName'
            if ($target.Text -ne 'home' -or !$target.ReadOnly -or (($remove.Text -match '[\u4e00-\u9fff]') -ne ($culture -eq 'zh-CN'))) { throw 'Wrong uninstall target or language' }
            Save-Window $remove "$culture-uninstall"
            (Control $remove 'cancel').PerformClick()
            if ($remove.Visible) { throw 'Uninstall cancellation failed' }
        } finally { $remove.Dispose() }
    }
    Write-Output 'Verified payload, install fields, token handling and uninstall confirmation (en-US, zh-CN).'
    return
}

# Never exercise SCM or machine-wide registration on a developer computer.
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Service tests require a disposable GitHub-hosted Windows runner.'
}
function Listener {
    $socket = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $socket.Start()
    return $socket
}
function Status($name) {
    $reply = & $cli status $name --json | ConvertFrom-Json
    if (!$reply.ok) { throw "Unable to inspect $name" }
    return $reply.result
}
$prefix = 'rxci' + [Guid]::NewGuid().ToString('N').Substring(0, 12)
$relay = $prefix + 'relay'
$clientName = $prefix + 'home'
$control = Listener
$forward = Listener
$app = Listener
$tunnel = $control.LocalEndpoint.ToString()
$entry = $forward.LocalEndpoint
$control.Stop()
$forward.Stop()
$token = [Guid]::NewGuid().ToString('N') + ';:"'
$registered = @{}
try {
    foreach ($name in $relay, $clientName) {
        $request = [Activator]::CreateInstance($setup.GetType('RatholeXSetup.InstallRequest'), $true)
        $request.ServiceName = $name
        $request.Role = if ($name -eq $relay) { 'server' } else { 'client' }
        $request.ControlAddress = $tunnel
        $request.ForwardName = 'probe'
        $request.Protocol = 'tcp'
        $request.ForwardAddress = if ($name -eq $relay) { $entry.ToString() } else { $app.LocalEndpoint.ToString() }
        $request.Token = $token
        $path = Invoke-Engine 'Install' $request
        $registered[$name] = $path
        $status = Status $name
        if ($status.service.state -ne 'Running' -or !$status.config.valid -or $status.config.path -ne $path) { throw "Failed to start $name" }
        $key = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\rathole-x-$name"
        $metadata = Get-ItemProperty -LiteralPath $key
        $exe = $metadata.UninstallString.Trim('"')
        if (!(Test-Path -LiteralPath $exe) -or !(Test-Path -LiteralPath $metadata.Shortcut) -or (Invoke-Engine 'UninstallName' $exe) -ne $name) {
            throw 'Uninstall entry missing or pointing to wrong service'
        }
        $hash = (Get-FileHash $path).Hash
        $rejected = $false
        try { $null = Invoke-Engine 'Install' $request } catch { $rejected = $true }
        if (!$rejected -or (Get-FileHash $path).Hash -ne $hash) { throw 'Duplicate setup changed an existing service' }
    }
    $deadline = [DateTime]::UtcNow.AddSeconds(20)
    do {
        $snapshot = (Status $relay).runtime
        $ready = $null -ne $snapshot -and $null -ne $snapshot.services.PSObject.Properties['probe'] -and $snapshot.services.probe.state -eq 'connected'
        if (!$ready) { Start-Sleep -Milliseconds 250 }
    } until ($ready -or [DateTime]::UtcNow -ge $deadline)
    if (!$ready) { throw 'Client never authenticated' }
    $visitor = [Net.Sockets.TcpClient]::new()
    try {
        $visitor.Connect($entry)
        $visitor.GetStream().WriteByte(73)
        $accepted = $app.AcceptTcpClientAsync()
        if (!$accepted.Wait(5000)) { throw 'Forwarding timed out' }
        $peer = $accepted.Result
        try {
            $peer.ReceiveTimeout = 5000
            if ($peer.GetStream().ReadByte() -ne 73) { throw 'Forwarding payload mismatch' }
        } finally { $peer.Dispose() }
    } finally { $visitor.Dispose() }
    foreach ($name in $clientName, $relay) {
        $path = $registered[$name]
        $hash = (Get-FileHash $path).Hash
        $key = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\rathole-x-$name"
        $metadata = Get-ItemProperty -LiteralPath $key
        $backup = Invoke-Engine 'Uninstall' $name
        $registered.Remove($name)
        if ((Test-Path -LiteralPath $key) -or (Test-Path -LiteralPath $metadata.Shortcut) -or (Test-Path -LiteralPath $path) -or (Status $name).service.installed) { throw "Incomplete uninstall: $name" }
        if ((Get-FileHash $backup).Hash -ne $hash) { throw 'Config backup mismatch' }
        if ($name -eq $clientName -and (Status $relay).service.state -ne 'Running') { throw 'Removing the client affected its neighbor' }
        Remove-Item -LiteralPath $backup
    }
    Write-Output 'Verified installation, duplicate rejection, live forwarding, isolated removal and backups.'
} finally {
    $app.Stop()
    foreach ($name in $registered.Keys) { $null = Invoke-Engine 'Uninstall' $name }
}
