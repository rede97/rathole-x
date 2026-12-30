# The default run drives only user-level previews. Never launch the admin package locally.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $SetupPath,
    [Parameter(Mandatory)][string] $CliPath,
    [string] $ScreenshotDirectory,
    [switch] $VerifyServices
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($VerifyServices -and ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted')) {
    throw 'Service tests require a disposable GitHub-hosted Windows runner.'
}
$setup = (Resolve-Path -LiteralPath $SetupPath).ProviderPath
$cli = (Resolve-Path -LiteralPath $CliPath).ProviderPath
$cliHash = (Get-FileHash -LiteralPath $cli).Hash

# Test-only Win32 interop. Use the actual NSIS buttons and nsDialogs controls, not
# screen coordinates, clipboard contents, or a dependency on the foreground window.
if (!('NsisWindow' -as [type])) {
    Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Text;
public static class NsisWindow {
    const string User = "user32.dll";
    [DllImport(User)] static extern IntPtr GetDlgItem(IntPtr h, int id);
    [DllImport(User, CharSet=CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr h, IntPtr after, string cls, string title);
    [DllImport(User)] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport(User)] public static extern bool IsWindowEnabled(IntPtr h);
    [DllImport(User)] public static extern int GetWindowLong(IntPtr h, int index);
    [DllImport(User)] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport(User)] static extern bool GetWindowRect(IntPtr h, [Out] int[] rect);
    [DllImport(User)] static extern bool PrintWindow(IntPtr h, IntPtr dc, int flags);
    [DllImport(User)] static extern bool RedrawWindow(IntPtr h, IntPtr rect, IntPtr region, int flags);
    [DllImport(User)] public static extern bool PostMessage(IntPtr h, int msg, IntPtr w, IntPtr l);
    [DllImport(User, CharSet=CharSet.Unicode)] static extern IntPtr SendMessageTimeout(IntPtr h, int msg,
        IntPtr w, IntPtr l, int flags, int timeout, out IntPtr result);
    [DllImport(User, CharSet=CharSet.Unicode)] static extern IntPtr SendMessageTimeout(IntPtr h, int msg,
        IntPtr w, StringBuilder l, int flags, int timeout, out IntPtr result);

    public static IntPtr Find(IntPtr window, int id) {
        if (id < 4) return GetDlgItem(window, id);
        IntPtr page = IntPtr.Zero;
        while ((page = FindWindowEx(window, page, "#32770", null)) != IntPtr.Zero) {
            IntPtr control = GetDlgItem(page, id);
            if (control != IntPtr.Zero) return control;
        }
        return IntPtr.Zero;
    }
    public static int Send(IntPtr h, int msg, int value) {
        IntPtr result;
        if (SendMessageTimeout(h, msg, (IntPtr)value, IntPtr.Zero, 1, 5000, out result) == IntPtr.Zero)
            throw new InvalidOperationException("No response to UI message " + msg);
        return result.ToInt32();
    }
    public static string Text(IntPtr h) {
        var text = new StringBuilder(2048);
        IntPtr result;
        if (SendMessageTimeout(h, 13, (IntPtr)text.Capacity, text, 1, 5000, out result) == IntPtr.Zero)
            throw new InvalidOperationException("WM_GETTEXT failed");
        return text.ToString();
    }
    public static void SetText(IntPtr h, string value) {
        IntPtr result;
        if (SendMessageTimeout(h, 12, IntPtr.Zero, new StringBuilder(value), 1, 5000, out result) == IntPtr.Zero || result == IntPtr.Zero)
            throw new InvalidOperationException("WM_SETTEXT failed");
    }
    public static void Capture(IntPtr h, string path) {
        var rect = new int[4];
        // PrintWindow paints physical pixels, whereas a DPI-unaware PowerShell
        // process otherwise receives scaled-down window bounds.
        var previous = SetThreadDpiAwarenessContext((IntPtr)(-4));
        try {
            if (!GetWindowRect(h, rect)) throw new InvalidOperationException("Cannot measure window");
        } finally { SetThreadDpiAwarenessContext(previous); }
        // Flush the complete dialog, including transparent static controls.
        RedrawWindow(h, IntPtr.Zero, IntPtr.Zero, 0x185);
        using (var image = new Bitmap(rect[2]-rect[0], rect[3]-rect[1], System.Drawing.Imaging.PixelFormat.Format24bppRgb)) {
            using (var graphics = Graphics.FromImage(image)) {
                IntPtr dc = graphics.GetHdc();
                try {
                    if (!PrintWindow(h, dc, 2))
                        throw new InvalidOperationException("PrintWindow failed");
                } finally { graphics.ReleaseHdc(dc); }
            }
            image.Save(path, System.Drawing.Imaging.ImageFormat.Png);
        }
    }
}
'@
}

function Wait-For($description, [scriptblock] $probe, $seconds = 15) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $result = & $probe
        if ($result) { return $result }
        Start-Sleep -Milliseconds 100
    } while ($timer.Elapsed.TotalSeconds -lt $seconds)
    throw "Timed out waiting for $description"
}
function Control($id) {
    $handle = [NsisWindow]::Find($window, $id)
    if ($handle -eq [IntPtr]::Zero) { throw "Missing NSIS control $id" }
    return $handle
}
function Read-Field($id) { [NsisWindow]::Text((Control $id)) }
function Set-Field($id, $value) { [NsisWindow]::SetText((Control $id), $value) }
function Checked($id) { [NsisWindow]::Send((Control $id), 0xF0, 0) -eq 1 } # BM_GETCHECK
function Click($id) {
    $button = Control $id
    if (![NsisWindow]::IsWindowVisible($button) -or ![NsisWindow]::IsWindowEnabled($button)) { throw "Inactive button $id" }
    if ($id -gt 3) {
        $null = [NsisWindow]::Send($button, 0xF5, 0) # BM_CLICK
    } elseif (![NsisWindow]::PostMessage($button, 0xF5, [IntPtr]::Zero, [IntPtr]::Zero)) {
        throw "Could not click NSIS navigation button $id"
    }
}
function Check-ReadOnly($id) {
    if (!([NsisWindow]::GetWindowLong((Control $id), -16) -band 0x800)) { throw "Editable result/target $id" }
}
function Save-Window($label) {
    if (!$ScreenshotDirectory) { return }
    # Capture the settled control state, not an intermediate radio-button animation.
    $null = $ui.WaitForInputIdle(2000)
    Start-Sleep -Milliseconds 250
    $dir = [IO.Directory]::CreateDirectory($ScreenshotDirectory)
    [NsisWindow]::Capture($window, (Join-Path $dir.FullName "$label.png"))
}

function Invoke-Wizard($exe, [scriptblock] $action, $removeName, [switch] $Finish) {
    # CreateProcess (not ShellExecute) cannot prompt for elevation. Hosted service
    # tests already run elevated. NSIS normally re-launches Uninstall.exe in TEMP.
    $start = [Diagnostics.ProcessStartInfo]::new($exe)
    $start.UseShellExecute = $false
    if (!$VerifyServices -and !$removeName) {
        # Keep the preview's private NSIS extraction directory inside this test.
        $start.EnvironmentVariables['TMP'] = Split-Path -Parent $exe
        $start.EnvironmentVariables['TEMP'] = Split-Path -Parent $exe
    }
    $launcher = [Diagnostics.Process]::Start($start)
    $ui = $launcher
    try {
        if ($removeName) {
            $ui = Wait-For 'the NSIS uninstaller process' {
                $launcher.Refresh()
                if (!$launcher.HasExited -and $launcher.MainWindowHandle -ne [IntPtr]::Zero -and
                    [NsisWindow]::Find($launcher.MainWindowHandle, 1230) -ne [IntPtr]::Zero) { return $launcher }
                $child = Get-CimInstance Win32_Process -Filter "ParentProcessId = $($launcher.Id)" -OperationTimeoutSec 5
                if ($child) { Get-Process -Id $child.ProcessId }
            }
        }
        $first = if ($removeName) { 1230 } else { 1201 }
        $window = Wait-For "$exe (control $first)" {
            $ui.Refresh()
            if ($ui.HasExited) { throw "$exe exited before showing its page (exit $($ui.ExitCode))" }
            $h = $ui.MainWindowHandle
            # nsDialogs creates fields one by one. Wait for the last control
            # too, rather than reading a partly initialized dialog.
            if ($h -ne [IntPtr]::Zero -and [NsisWindow]::IsWindowVisible([NsisWindow]::Find($h, $first)) -and
                [NsisWindow]::IsWindowVisible([NsisWindow]::Find($h, 1212))) { $h }
        }
        $null = $ui.WaitForInputIdle(5000)
        if ($removeName) {
            Check-ReadOnly 1230
            $targetName = Wait-For 'the name on the uninstall confirmation' { Read-Field 1230 }
            if ($targetName -cne $removeName) { throw "Uninstaller targeted '$targetName', not '$removeName'" }
        }
        & $action
        $close = if ($Finish) { 1 } else { 2 }
        Click $close
        if (!$ui.WaitForExit(10000)) { throw "$exe did not close on button $close" }
    } finally {
        $processes = if ([object]::ReferenceEquals($ui, $launcher)) { @($launcher) } else { @($ui, $launcher) }
        foreach ($process in $processes) {
            if (!$process.HasExited) { $process.Kill(); $null = $process.WaitForExit(5000) }
            $process.Dispose()
        }
    }
}

function Check-Language($text, $field) {
    if (!$text -or ($text -match '[\u4e00-\u9fff]') -ne ($language -eq 'zh')) { throw "Wrong $language text: $field" }
}
function Check-Mask {
    if ((Checked 1209) -or ![NsisWindow]::Send((Control 1208), 0xD2, 0)) { throw 'Token is not masked' }
}
function Read-Token {
    Check-Mask
    Click 1209
    if ([NsisWindow]::Send((Control 1208), 0xD2, 0)) { throw 'Reveal did not unmask token' }
    $value = Read-Field 1208
    Click 1209
    Check-Mask
    return $value
}
function Expect-Rejection($field) {
    $before = Read-Field 1212
    Click 1
    $feedback = Wait-For "inline rejection: $field" {
        if ($ui.HasExited -or [NsisWindow]::Find($window, 1220) -ne [IntPtr]::Zero) { throw "Accepted $field" }
        $text = Read-Field 1212
        if ($text -and $text -ne $before -and [NsisWindow]::IsWindowVisible((Control 1212))) { $text }
    }
    if (!$VerifyServices) {
        Check-Language $feedback $field
        return $feedback
    }
}
function Go-Page($button, $firstControl) {
    Click $button
    $null = Wait-For "wizard page containing $firstControl" {
        if ($ui.HasExited) { throw 'Wizard closed during navigation' }
        [NsisWindow]::IsWindowVisible([NsisWindow]::Find($window, $firstControl)) -and
            [NsisWindow]::IsWindowVisible([NsisWindow]::Find($window, 1212))
    }
    $null = $ui.WaitForInputIdle(5000)
}
function Check-Labels([int[]] $ids) {
    foreach ($id in $ids) {
        if (![NsisWindow]::IsWindowVisible((Control $id))) { throw "Hidden field label $id" }
        Check-Language (Read-Field $id) "field label $id"
    }
}

function Check-Review($service, $controlAddress, $forward, $protocol, $address, $secret) {
    foreach ($id in 1240..1244) { Check-ReadOnly $id }
    if ((Read-Field 1240) -notlike "$service *" -or (Read-Field 1241) -ne $controlAddress -or
        (Read-Field 1242) -notlike "$forward *$protocol" -or (Read-Field 1243) -ne $address -or
        (Split-Path -Leaf (Read-Field 1244)) -ne "$service.toml") {
        throw 'Review does not match the selected settings'
    }
    foreach ($id in (1240..1245) + @(1212)) {
        if ((Read-Field $id).Contains($secret)) { throw 'Token exposed on review page' }
    }
    if ([NsisWindow]::Find($window, 1208) -ne [IntPtr]::Zero) { throw 'Token editor still open during review' }
}

function Test-Preview {
    Check-Language (Read-Field 1202) 'server'
    Check-Language (Read-Field 1203) 'client'
    Check-Labels @(1300,1301,1302,1303,1309,1310)
    if ((Read-Field 1201) -or !(Checked 1202) -or (Checked 1203) -or (Read-Field 1204) -ne '0.0.0.0:2333') {
        throw 'Wrong server defaults'
    }
    Set-Field 1201 'version'
    $null = Expect-Rejection 'reserved service name'
    Set-Field 1201 'relay'
    Set-Field 1204 '127.0.0.1:65536'
    $null = Expect-Rejection 'invalid control address'
    Set-Field 1204 '0.0.0.0:2333'
    Save-Window "$culture-server"
    Go-Page 1 1205
    Check-Labels @(1304,1305,1306,1307,1308,1311)
    if ((Read-Field 1205) -ne 'ssh' -or (Read-Field 1206) -ne 'TCP' -or (Read-Field 1207) -ne '0.0.0.0:2222') {
        throw 'Wrong server forward defaults'
    }
    $initial = Read-Token
    Click 1210
    $generated = Read-Token
    if ($initial.Length -lt 32 -or $generated.Length -lt 32 -or $initial -ceq $generated) { throw 'Token generation failed' }
    Set-Field 1207 '0.0.0.0:2333'
    $null = Expect-Rejection 'duplicate TCP listener'
    Set-Field 1207 '0.0.0.0:2222'
    Save-Window "$culture-server-forward"
    Go-Page 1 1240
    Check-Review 'relay' '0.0.0.0:2333' 'ssh' 'TCP' '0.0.0.0:2222' $generated
    Check-Labels @(1340,1341,1342,1343,1344,1345)
    Save-Window "$culture-server-review"
    Go-Page 3 1205
    if ((Read-Token) -cne $generated) { throw 'Back regenerated a token' }
    Set-Field 1205 'shell'
    Set-Field 1207 '127.0.0.1:2022'
    Go-Page 3 1201
    Click 1203
    if ((Checked 1202) -or !(Checked 1203) -or (Read-Field 1204) -or (Read-Field 1201)) { throw 'Client inherited server settings' }
    Set-Field 1201 'home'
    $null = Expect-Rejection 'missing client control address'
    Set-Field 1204 'relay.example.com:2333'
    Save-Window "$culture-client"
    Go-Page 1 1205
    if ((Read-Token) -or (Read-Field 1205) -ne 'ssh' -or (Read-Field 1206) -ne 'TCP' -or
        (Read-Field 1207) -ne '127.0.0.1:22') { throw 'Client inherited server forward or token' }
    $null = Expect-Rejection 'missing client token'
    $draft = [Guid]::NewGuid().ToString('N') + ';:"'
    Set-Field 1208 $draft
    Set-Field 1205 'game'
    Set-Field 1207 '127.0.0.1:7777'
    $null = [NsisWindow]::Send((Control 1206), 0x14E, 1) # CB_SETCURSEL
    Save-Window "$culture-client-forward"
    Go-Page 3 1201
    Click 1202
    if ((Read-Field 1201) -ne 'relay' -or (Read-Field 1204) -ne '0.0.0.0:2333') { throw 'Server connection was lost' }
    Go-Page 1 1205
    if ((Read-Token) -cne $generated -or (Read-Field 1205) -ne 'shell' -or
        (Read-Field 1207) -ne '127.0.0.1:2022') { throw 'Back discarded the edited server forward' }
    Go-Page 3 1201
    Click 1203
    Go-Page 1 1205
    if ((Read-Token) -cne $draft -or (Read-Field 1206) -ne 'UDP') { throw 'Client draft was lost' }
    Go-Page 1 1240
    Check-Review 'home' 'relay.example.com:2333' 'game' 'UDP' '127.0.0.1:7777' $draft
    Check-Language (Read-Field 1) 'finish preview'
    Save-Window "$culture-client-review"
}
if (!$VerifyServices) {
    foreach ($language in 'en', 'zh') {
        $culture = if ($language -eq 'en') { 'en-US' } else { 'zh-CN' }
        $dir = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid().ToString('N')))
        try {
            $preview = Join-Path $dir.FullName 'RatholePreview.exe'
            $null = & "$PSScriptRoot\Build.ps1" -CliPath $cli -OutputPath $preview -UiPreview -Language $language
            Invoke-Wizard $preview {
                Test-Preview
                $embedded = Get-ChildItem -LiteralPath $dir.FullName -Recurse -Force -File -Filter rathole-x.exe
                if (!$embedded -or (Get-FileHash -LiteralPath $embedded.FullName).Hash -ne $cliHash) { throw "Wrong $culture preview payload" }
                Invoke-Wizard (Join-Path $embedded.DirectoryName 'Uninstall.exe') {
                    Check-Language (Read-Field 1) 'uninstall'
                    Save-Window "$culture-uninstall"
                } -removeName 'home'
            } -Finish
            # Closing a preview must not prevent a second launch or leave a config.
            Invoke-Wizard $preview { Check-Language (Read-Field 1) 'next' }
            if (Test-Path -LiteralPath (Join-Path $dir.FullName 'rathole-x.exe')) { throw 'Preview wrote beside its executable' }
        } finally { $dir.Delete($true) }
    }
    Write-Output 'Verified NSIS payload, three-step navigation, backtracking, role drafts, protected tokens, review and cancellation (en-US, zh-CN).'
    return
}

function Submit($operation) {
    Click 1
    $null = Wait-For "$operation result page" {
        if ($ui.HasExited) { throw "Wizard exited during $operation" }
        [NsisWindow]::IsWindowVisible([NsisWindow]::Find($window, 1220))
    } 45
    Check-ReadOnly 1220
    return Read-Field 1220
}
function Listener {
    $socket = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $socket.Start()
    return $socket
}
function Status($name) {
    $start = [Diagnostics.ProcessStartInfo]::new($cli, "status $name --json")
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $start.StandardOutputEncoding = [Text.Encoding]::UTF8
    $query = [Diagnostics.Process]::Start($start)
    try {
        $output = $query.StandardOutput.ReadToEndAsync()
        if (!$query.WaitForExit(10000)) { $query.Kill(); throw "Status timed out: $name" }
        if ($query.ExitCode -ne 0) { throw "Unable to inspect $name" }
        $reply = $output.Result | ConvertFrom-Json
        if (!$reply.ok) { throw "Status failed: $name" }
        return $reply.result
    } finally { $query.Dispose() }
}
function Check-Backup($backup, $name, $hash) {
    if (!(Test-Path -LiteralPath $backup -PathType Leaf) -or (Split-Path -Leaf $backup) -ne "$name.toml" -or
        (Get-FileHash -LiteralPath $backup).Hash -ne $hash) { throw "Config backup mismatch: $name" }
    $parent = Split-Path -Parent $backup
    $allowed = @('S-1-5-18', [Security.Principal.WindowsIdentity]::GetCurrent().User.Value)
    foreach ($path in $parent, $backup) {
        $acl = Get-Acl -LiteralPath $path
        if ($path -eq $parent -and !$acl.AreAccessRulesProtected) { throw 'Backup directory inherits access' }
        $rules = $acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier])
        if (!$rules.Count) { throw 'Missing backup access rules' }
        foreach ($rule in $rules) {
            if ($rule.AccessControlType -eq 'Allow' -and $rule.IdentityReference.Value -notin $allowed) { throw "Non-private backup: $name" }
        }
    }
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
        $role = if ($name -eq $relay) { 'server' } else { 'client' }
        $key = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\rathole-x-$name"
        $dir = Join-Path $env:ProgramFiles "rathole-x-$name"
        $exe = Join-Path $dir 'Uninstall.exe'
        $path = Join-Path $env:ProgramData "rathole-x\$name.toml"
        $fill = {
            param($forwardName)
            if ($role -eq 'client') { Click 1203 }
            Set-Field 1201 $name
            Set-Field 1204 $tunnel
            Go-Page 1 1205
            Set-Field 1205 $forwardName
            $target = if ($role -eq 'server') { $entry } else { $app.LocalEndpoint }
            Set-Field 1207 $target.ToString()
            Set-Field 1208 $token
            Go-Page 1 1240
            Check-Review $name $tunnel $forwardName 'TCP' $target.ToString() $token
        }
        $result = Invoke-Wizard $setup {
            & $fill 'probe'
            $config = Submit "install $name"
            if ($role -eq 'server' -and ![NsisWindow]::IsWindowVisible((Control 1221))) { throw 'Missing copy token button' }
            $config
        } -Finish
        $metadata = Get-ItemProperty -LiteralPath $key
        if ($metadata.Role -ne $role -or $metadata.DisplayName -notlike "*$name*" -or $metadata.InstallLocation -ne $dir -or
            $metadata.UninstallString -ne "`"$exe`"" -or !(Test-Path -LiteralPath $exe -PathType Leaf) -or
            !(Test-Path -LiteralPath $metadata.Shortcut -PathType Leaf) -or
            (New-Object -ComObject WScript.Shell).CreateShortcut($metadata.Shortcut).TargetPath -ne $exe) {
            throw "Wrong uninstall entry or shortcut: $name"
        }
        $hash = (Get-FileHash -LiteralPath $path).Hash
        $management = Join-Path $dir 'rathole-x.exe'
        $registered[$name] = @{ Path=$path; Hash=$hash; Key=$key; Shortcut=$metadata.Shortcut; Exe=$exe; Management=$management }
        if ((Get-FileHash -LiteralPath $management).Hash -ne $cliHash) { throw "Wrong management executable: $name" }
        $status = Status $name
        $service = Get-CimInstance Win32_Service -Filter "Name = 'rathole-x-$role-$name'" -OperationTimeoutSec 5
        if ($result -ne $path -or $status.service.state -ne 'Running' -or !$status.config.valid -or $status.config.path -ne $path -or
            $service.StartMode -ne 'Auto') { throw "Wrong configuration or startup: $name" }
        $installed = Join-Path (Split-Path -Parent $path) 'rathole-x.exe'
        if ($service.PathName -notmatch ('^"?' + [regex]::Escape($installed) + '"?\s') -or
            (Get-FileHash -LiteralPath $installed).Hash -ne $cliHash) { throw "Wrong installed executable: $name" }
        Invoke-Wizard $setup {
            & $fill 'replacement'
            Expect-Rejection "duplicate $name"
        }
        if ((Get-FileHash -LiteralPath $path).Hash -ne $hash) { throw "Duplicate setup changed $name" }
    }
    $null = Wait-For 'client authentication' {
        $snapshot = (Status $relay).runtime
        $null -ne $snapshot -and $null -ne $snapshot.services.PSObject.Properties['probe'] -and $snapshot.services.probe.state -eq 'connected'
    } 20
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
        $item = $registered[$name]
        Invoke-Wizard $item.Exe {} -removeName $name
        if ((Status $name).service.state -ne 'Running' -or (Get-FileHash -LiteralPath $item.Path).Hash -ne $item.Hash) {
            throw "Uninstall cancellation changed $name"
        }
        $registered.Remove($name)
        $backup = Invoke-Wizard $item.Exe { Submit "uninstall $name" } -removeName $name -Finish
        if ((Test-Path -LiteralPath $item.Key) -or (Test-Path -LiteralPath $item.Shortcut) -or (Test-Path -LiteralPath $item.Path) -or
            (Test-Path -LiteralPath $item.Exe) -or (Test-Path -LiteralPath $item.Management) -or
            (Status $name).service.installed) { throw "Incomplete uninstall: $name" }
        Check-Backup $backup $name $item.Hash
        if ($name -eq $clientName -and (Status $relay).service.state -ne 'Running') { throw 'Removing the client affected its neighbor' }
        Remove-Item -LiteralPath $backup
    }
    Write-Output 'Verified packaged CLI, auto-start, duplicate rejection, live forwarding, isolated removal and private backups.'
} finally {
    $app.Stop()
    foreach ($name in $registered.Keys) {
        $exe = $registered[$name].Exe
        if (Test-Path -LiteralPath $exe -PathType Leaf) {
            $null = Invoke-Wizard $exe { Submit "cleanup $name" } -removeName $name -Finish
        }
    }
}
