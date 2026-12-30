//! Windows service (SCM) integration for rathole-x.
//!
//! Whole-module cfg: compiled only on Windows. Provides:
//!
//! - the UAC elevation relay (`is_elevated`, `relaunch_elevated_wait`,
//!   `redirect_stdio_to_file`),
//! - SCM registration (`install`/`uninstall`) plus the CLI flow wrappers
//!   (`install_service`/`prepare_uninstall`/`elevate_for_config_if_needed`),
//! - the service entry point (`run_service`) dispatched via the hidden
//!   `service run` subcommand when the Service Control Manager starts us.
#![cfg(windows)]

mod inventory;
pub(crate) use inventory::installed_services;

use super::{same_path, InstalledService};
use crate::cli::InstallArgs;
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::RawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::runtime_status::{
    endpoint_for_config, snapshot, RuntimeRegistry, RuntimeSnapshot, MAX_STATUS_RESPONSE,
    STATUS_REQUEST,
};
use anyhow::{anyhow, bail, Context, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::sync::broadcast;
use tracing::{error, info, warn};
use windows_service::service::{
    ServiceAccess, ServiceControl, ServiceControlAccept, ServiceErrorControl, ServiceExitCode,
    ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_dispatcher, Error as ServiceError};
use windows_sys::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_CANCELLED, ERROR_SERVICE_EXISTS, ERROR_SERVICE_MARKED_FOR_DELETE,
    HANDLE,
};
use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TokenRestrictedSids, TokenUser, SECURITY_ATTRIBUTES,
    TOKEN_ELEVATION, TOKEN_GROUPS, TOKEN_QUERY, TOKEN_USER,
};

use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
    PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject, INFINITE,
};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

// Platform actions report progress through this module. In JSON mode stdout
// belongs exclusively to the top-level envelope, including across UAC relay.
macro_rules! println {
    ($($arg:tt)*) => {{
        if crate::is_json_mode() {
            eprintln!($($arg)*);
        } else {
            ::std::println!($($arg)*);
        }
    }};
}

/// Default service name, also used as the name registered with the SCM
/// dispatcher. For `SERVICE_WIN32_OWN_PROCESS` services the name passed to
/// `RegisterServiceCtrlHandlerW` is ignored by the SCM, so a custom
/// `--name` at install time does not need to be threaded through here.
const SERVICE_NAME: &str = "rathole-x";

/// How long `uninstall` waits for the service to report `Stopped` before
/// attempting deletion anyway.
const STOP_WAIT_TIMEOUT: Duration = Duration::from_secs(15);

/// Poll interval while waiting for the service to stop.
const STOP_POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Options for [`install`].
pub struct ServiceInstallOptions {
    /// Short service name (SCM name becomes rathole-x-<role>-<name>).
    pub name: String,
    /// The role the service runs as.
    pub role: crate::config_edit::ServiceRole,
    /// Resolved absolute config path passed to `service run --config`.
    pub config_path: PathBuf,
    /// Allow non-admin users to modify the config (ACL) and have the CLI
    /// write it without elevation. Permissions live in the file's ACL.
    pub allow_user_config: bool,
    /// The setup success page promises a running service, not just an accepted start.
    pub wait_for_start: bool,
}

/// The SCM service name for an installed rathole-x service.
pub fn scm_name(role: crate::config_edit::ServiceRole, name: &str) -> String {
    format!("rathole-x-{}-{}", role.key(), name)
}

pub(crate) fn enable_console_colors(stdout: bool, stderr: bool) {
    use windows_sys::Win32::System::Console::{
        GetConsoleMode, GetStdHandle, SetConsoleMode, ENABLE_PROCESSED_OUTPUT,
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
    };
    for (enabled, stream) in [(stdout, STD_OUTPUT_HANDLE), (stderr, STD_ERROR_HANDLE)] {
        if !enabled {
            continue;
        }
        // SAFETY: these are borrowed standard handles. GetConsoleMode fails
        // for files and pipes, including an explicitly colored UAC relay.
        unsafe {
            let handle = GetStdHandle(stream);
            let mut mode = 0;
            if GetConsoleMode(handle, &mut mode) != 0 {
                SetConsoleMode(
                    handle,
                    mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING,
                );
            }
        }
    }
}

/// Returns `true` if the current process token is elevated (running as
/// administrator). Failures are treated as "not elevated" so callers fall
/// back to the UAC relaunch path.
pub fn is_elevated() -> bool {
    // SAFETY: `GetCurrentProcess` returns a pseudo-handle that is always
    // valid for the current process and must NOT be closed.
    let process = unsafe { GetCurrentProcess() };

    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: `process` is a valid process (pseudo-)handle; `token` points to
    // writable storage for a HANDLE that OpenProcessToken initializes on
    // success.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return false;
    }

    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut return_length: u32 = 0;
    // SAFETY: `token` is a valid token handle opened above. `elevation` is a
    // properly aligned, writable TOKEN_ELEVATION buffer whose exact size is
    // passed; `return_length` is writable. TokenElevation has no
    // variable-length tail, so the fixed-size query cannot truncate.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut TOKEN_ELEVATION as *mut core::ffi::c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut return_length,
        )
    };
    // SAFETY: `token` is a valid handle we own; it is closed exactly once.
    unsafe { CloseHandle(token) };

    ok != 0 && elevation.TokenIsElevated != 0
}

/// Encode an `OsStr` as a nul-terminated wide (UTF-16) buffer for Win32 APIs.
fn to_wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Quote a single command-line argument following the Windows C runtime
/// argument parsing rules (the convention `CommandLineToArgvW` uses).
fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| c == ' ' || c == '\t' || c == '"') {
        return arg.to_owned();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                // Backslashes before a quote are doubled, then the quote is escaped.
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(backslashes));
                backslashes = 0;
                out.push(c);
            }
        }
    }
    // Trailing backslashes before the closing quote are doubled.
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

/// The parent supplies fresh relay options and the resolved color policy.
fn strip_relay_flags(args: &[OsString]) -> Vec<OsString> {
    let mut out = Vec::with_capacity(args.len());
    let mut iter = args.iter();
    while let Some(a) = iter.next() {
        if a == "--" {
            out.push(a.clone());
            out.extend(iter.cloned());
            break;
        }
        if a == "--elevated-log" || a == "--color" {
            // Drop the flag and its value.
            let _ = iter.next();
            continue;
        }
        if a == "--confirmed"
            || a.to_str()
                .is_some_and(|s| s.starts_with("--color=") || s.starts_with("--elevated-log="))
        {
            continue;
        }
        out.push(a.clone());
    }
    out
}

/// Pick a free, unpredictable temp log path for the elevation relay.
/// `create_new` never follows a pre-planted file or reparse point; a
/// collision retries with a fresh random name. The reserved file is removed
/// again so the elevated child can re-create it with `create_new` too (see
/// [`redirect_stdio_to_file`]).
fn pick_elevated_log_path() -> Result<PathBuf> {
    for attempt in 0..8u32 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let candidate = std::env::temp_dir().join(format!(
            "rathole-x-elev-{}-{}-{}.log",
            std::process::id(),
            nanos,
            attempt
        ));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(_) => {
                let _ = std::fs::remove_file(&candidate);
                return Ok(candidate);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(anyhow!(e)).context("failed to create the elevation log file"),
        }
    }
    bail!("failed to pick a free elevation log path after 8 attempts");
}

/// Relaunch the current executable with `args` under UAC elevation, hidden,
/// wait for it to finish, and replay its output in this process.
///
/// The elevated child writes all output to a temp log (via the hidden
/// `--elevated-log` flag handled in main.rs) so nothing shows up in a
/// separate console window. Returns the child's output on success; errors on
/// a cancelled UAC prompt or a failing child.
pub fn relaunch_elevated_wait(args: &[OsString]) -> Result<String> {
    relaunch_elevated(args, None)
}

fn relaunch_elevated(
    args: &[OsString],
    started: Option<tokio::sync::oneshot::Sender<u32>>,
) -> Result<String> {
    let exe = std::env::current_exe().context("failed to resolve current executable path")?;

    let log_path = pick_elevated_log_path()?;

    // The hidden writer has no terminal. Replay using the parent's choice.
    let params = format!(
        "--color={} --elevated-log {} --confirmed {}",
        if crate::output::stdout_color() {
            "always"
        } else {
            "never"
        },
        quote_arg(&log_path.to_string_lossy()),
        strip_relay_flags(args)
            .iter()
            .map(|a| quote_arg(&a.to_string_lossy()))
            .collect::<Vec<_>>()
            .join(" ")
    );

    let verb_w = to_wide(OsStr::new("runas"));
    let exe_w = to_wide(exe.as_os_str());
    let params_w = to_wide(OsStr::new(&params));

    // SAFETY: `verb_w`, `exe_w` and `params_w` are valid nul-terminated
    // UTF-16 buffers that outlive the call. The struct is zero-initialized
    // with the correct cbSize. ShellExecuteExW does not retain the pointers.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb_w.as_ptr();
    info.lpFile = exe_w.as_ptr();
    info.lpParameters = params_w.as_ptr();
    info.nShow = SW_HIDE;

    let ok = unsafe { ShellExecuteExW(&mut info) };
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(ERROR_CANCELLED as i32) {
            bail!("UAC elevation cancelled by user");
        }
        return Err(anyhow!("failed to relaunch elevated: {}", err));
    }

    if let Some(started) = started {
        // SAFETY: SEE_MASK_NOCLOSEPROCESS keeps this handle alive until the wait below.
        let pid = unsafe { windows_sys::Win32::System::Threading::GetProcessId(info.hProcess) };
        let _ = started.send(pid);
    }

    // SAFETY: `hProcess` is a valid process handle from ShellExecuteExW when
    // SEE_MASK_NOCLOSEPROCESS is set.
    let exit_code = unsafe {
        // WAIT_OBJECT_0 (0) is the only success state for a process wait;
        // WAIT_FAILED (0xFFFFFFFF) and abandoned states must not be treated
        // as a successful elevated run.
        let waited = WaitForSingleObject(info.hProcess, INFINITE);
        if waited != 0 {
            let err = std::io::Error::last_os_error();
            CloseHandle(info.hProcess);
            return Err(anyhow!(
                "failed waiting on the elevated process (WaitForSingleObject returned {}: {})",
                waited,
                err
            ));
        }
        let mut code: u32 = 0;
        if GetExitCodeProcess(info.hProcess, &mut code) == 0 {
            let err = std::io::Error::last_os_error();
            CloseHandle(info.hProcess);
            return Err(anyhow!(
                "failed to read the elevated process exit code: {}",
                err
            ));
        }
        CloseHandle(info.hProcess);
        code
    };

    // Native tools are decoded at the subprocess boundary. Never try to
    // guess the encoding of an entire log containing multiple producers.
    let output = std::fs::read_to_string(&log_path)
        .with_context(|| format!("failed to read UTF-8 elevation log {}", log_path.display()))?;
    if exit_code != 0 {
        // Keep the log file for diagnosis: it holds everything the hidden
        // child printed before failing.
        bail!(
            "elevated command failed (exit code {}); full output kept at {}:\n{}",
            exit_code,
            log_path.display(),
            output.trim()
        );
    }
    let _ = std::fs::remove_file(&log_path);
    Ok(output)
}

/// The SCM launch arguments: hidden `service run` entry + config flag.
/// The --config flag is load-bearing: without it the service exits at
/// startup and the SCM reports error 1053.
fn launch_arguments(config_path: &Path) -> Vec<OsString> {
    vec![
        OsString::from("service"),
        OsString::from("run"),
        OsString::from("--config"),
        config_path.as_os_str().to_os_string(),
    ]
}

/// icacls grant for one service's virtual account. Service names are fixed
/// by `scm_name` (rathole-x-<role>-<name>), so the account form is safe to
/// embed and is locale-independent (NT SERVICE is a fixed namespace).
fn service_account_grant(service: &str, perm: &str) -> OsString {
    OsString::from(format!("NT SERVICE\\{}:{}", service, perm))
}

/// Only registered neighbors share directory / binary permissions. The
/// new SID is supplied after CreateService succeeds, never from a TOML.
fn managed_service_names(services: &[InstalledService], dir: &Path, current: &str) -> Vec<String> {
    let mut names: Vec<_> = services
        .iter()
        .filter(|s| s.config.parent().is_some_and(|p| same_path(p, dir)))
        .map(|s| scm_name(s.role, &s.name))
        .collect();
    names.push(current.to_owned());
    names
}

/// Build the icacls invocations that lock down the service config directory,
/// the installed binary, the config file and the log directory.
/// Administrators and SYSTEM keep full control; each service's virtual
/// account (NT SERVICE\<scm-name>, required by its write-restricted token)
/// gets exactly the access the relay needs: traverse/read the directory,
/// execute the binary, read the config and write its own logs. Local users
/// get read-only access to the installed directory/config so `status --name`
/// can render the configured ports without UAC. With `allow_user_config`
/// the directory additionally grants Users create-files and the config
/// Users modify.
fn lockdown_icacls_args(
    dir: &Path,
    exe: &Path,
    config: &Path,
    logs: &Path,
    services: &[String],
    owner: &str,
    allow_user_config: bool,
) -> Vec<Vec<OsString>> {
    let admins_full = OsString::from("*S-1-5-32-544:F");
    let mut cmds: Vec<Vec<OsString>> = Vec::new();

    let system_read = OsString::from("*S-1-5-18:R");
    let users_read = OsString::from("*S-1-5-32-545:R");
    let users_create = OsString::from("*S-1-5-32-545:WD");
    let users_modify = OsString::from("*S-1-5-32-545:M");

    // Directory grants MUST carry (OI)(CI): rewriting the directory DACL
    // (SetNamedSecurityInfo) auto-propagates to the children, and the
    // binary/config are created BEFORE the lockdown with purely inherited
    // ACEs. Non-inheritable directory grants propagate as "remove every
    // inherited ACE" — the children end up with an EMPTY DACL (not even
    // an elevated process can open them; observed on a real machine).
    // Inheritable grants propagate into valid child ACEs instead, and each
    // child is then locked individually below.
    let admins_dir_full = OsString::from("*S-1-5-32-544:(OI)(CI)F");
    let system_dir_full = OsString::from("*S-1-5-18:(OI)(CI)F");
    let users_dir_read = OsString::from("*S-1-5-32-545:(OI)(CI)R");
    let mut dir_grants: Vec<&OsStr> = vec![&admins_dir_full, &system_dir_full, &users_dir_read];
    let service_dir_grants: Vec<OsString> = services
        .iter()
        .map(|s| service_account_grant(s, "(OI)(CI)RX"))
        .collect();
    dir_grants.extend(service_dir_grants.iter().map(|g| g.as_os_str()));
    if allow_user_config {
        // Directory-local only: Users may create files here; the files
        // themselves are owned (and thus writable) by their creator.
        dir_grants.push(&users_create);
    }
    cmds.extend(path_lockdown_args(dir, &dir_grants, "/grant"));

    cmds.extend(exe_lockdown_args(exe, services));

    // A config belongs to one service, not every SID sharing the executable.
    let config_reader = service_account_grant(owner, "(R)");
    let user_access = if allow_user_config {
        &users_modify
    } else {
        &users_read
    };
    // Replace legacy Users modify grants when reinstalling the same service.
    cmds.extend(path_lockdown_args(
        config,
        &[&admins_full, &system_read, user_access, &config_reader],
        "/grant:r",
    ));

    // The log directory is the only place the service writes: Modify for
    // each service SID, inheritable so rotated log files keep write access.
    let admins_logs_full = OsString::from("*S-1-5-32-544:(OI)(CI)F");
    let system_logs_full = OsString::from("*S-1-5-18:(OI)(CI)F");
    let mut logs_grants: Vec<&OsStr> = vec![&admins_logs_full, &system_logs_full];
    let service_logs_grants: Vec<OsString> = services
        .iter()
        .map(|s| service_account_grant(s, "(OI)(CI)M"))
        .collect();
    logs_grants.extend(service_logs_grants.iter().map(|g| g.as_os_str()));
    cmds.extend(path_lockdown_args(logs, &logs_grants, "/grant"));

    cmds
}

/// The two icacls invocations that lock one path down: take ownership
/// (the pre-creation owner implicitly holds WRITE_DAC and could otherwise
/// silently undo the grants), then — in ONE atomic command — strip the
/// inherited ACEs and grant exactly `grants`.
///
/// Deliberately no `/reset`: resetting the DACL to "inherit from the
/// parent" while the parent directory is already locked (its grants carry
/// no OI/CI flags, nothing is inheritable) leaves an EMPTY DACL as an
/// intermediate state — an empty DACL denies everyone but the owner's
/// implicit READ_CONTROL/WRITE_DAC, so not even an elevated process can
/// read the file. If the grant command then fails, that state is permanent.
/// A single `/inheritance:r + grants` invocation is applied atomically, so
/// a failure leaves the previous (readable) DACL untouched.
fn path_lockdown_args(path: &Path, grants: &[&OsStr], grant_mode: &str) -> Vec<Vec<OsString>> {
    let mut cmds = vec![vec![
        path.as_os_str().to_os_string(),
        OsString::from("/setowner"),
        OsString::from("*S-1-5-32-544"),
    ]];
    let mut cmd = vec![
        path.as_os_str().to_os_string(),
        OsString::from("/inheritance:r"),
    ];
    for grant in grants {
        cmd.push(OsString::from(grant_mode));
        cmd.push(grant.to_os_string());
    }
    cmds.push(cmd);
    cmds
}

/// The binary lockdown, shared by `install` (via `lockdown_icacls_args`)
/// and `upgrade` (re-applied after the binary is replaced: the replacement
/// inherits the temp file's security descriptor, which would leave a
/// user-replaceable service binary behind). Each service SID gets RX so
/// its write-restricted token can execute it.
fn exe_lockdown_args(exe: &Path, services: &[String]) -> Vec<Vec<OsString>> {
    let admins = OsString::from("*S-1-5-32-544:F");
    let system = OsString::from("*S-1-5-18:F");
    let mut grants: Vec<OsString> = vec![admins, system];
    grants.extend(services.iter().map(|s| service_account_grant(s, "(RX)")));
    let grant_refs: Vec<&OsStr> = grants.iter().map(|g| g.as_os_str()).collect();
    path_lockdown_args(exe, &grant_refs, "/grant")
}

/// Decode bytes printed by a console child process. Windows command-line
/// tools (icacls, sc.exe) emit localized text in the process ANSI codepage
/// (GBK on zh-CN, CP1252 on en-US, ...), so the raw bytes are not valid
/// UTF-8; transcode via the system MultiByteToWideChar API so everything
/// this process itself prints — terminals and the UAC elevation log
/// included — stays standard UTF-8.
fn console_text(bytes: &[u8], codepage: u32) -> std::borrow::Cow<'_, str> {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.into();
    }
    use windows_sys::Win32::Globalization::MultiByteToWideChar;
    // SAFETY: `bytes` outlives both calls; the wide buffer is sized by the
    // query call and only the reported length is read back.
    unsafe {
        let len = MultiByteToWideChar(
            codepage,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            std::ptr::null_mut(),
            0,
        );
        if len <= 0 {
            return String::from_utf8_lossy(bytes);
        }
        let mut wide = vec![0u16; len as usize];
        let written = MultiByteToWideChar(
            codepage,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            wide.as_mut_ptr(),
            len,
        );
        if written <= 0 {
            return String::from_utf8_lossy(bytes);
        }
        String::from_utf16_lossy(&wide[..written as usize]).into()
    }
}

/// Success is reported by the CLI, not the OS utility. Some tools
/// put errors on stdout, so retain both diagnostic streams on failure.
fn echo_child_output(output: &std::process::Output) {
    use windows_sys::Win32::Globalization::CP_ACP;
    let emit = |bytes: &[u8]| {
        let text = console_text(bytes, CP_ACP);
        if !text.trim().is_empty() {
            eprintln!("{}", text.trim_end());
        }
    };
    if !output.status.success() {
        emit(&output.stdout);
    }
    emit(&output.stderr);
}

/// Run one `sc.exe` invocation; failures are fatal to the caller.
fn run_sc(args: &[&str]) -> Result<()> {
    let output = std::process::Command::new("sc.exe")
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .args(args)
        .output()
        .with_context(|| format!("failed to run `sc.exe {}`", args.join(" ")))?;
    echo_child_output(&output);
    if !output.status.success() {
        bail!(
            "`sc.exe {}` failed (exit {})",
            args.join(" "),
            output.status
        );
    }
    Ok(())
}

/// Least-privilege token hardening for one installed service: a
/// write-restricted per-service SID plus exactly the privileges the relay
/// needs (SeChangeNotifyPrivilege is required by every Win32 process).
/// The service account itself (NT AUTHORITY\LocalService) is set at
/// creation time in `install`.
fn configure_service_hardening(service: &str) -> Result<()> {
    run_sc(&["sidtype", service, "restricted"])?;
    run_sc(&["privs", service, "SeChangeNotifyPrivilege"])
}

/// Best-effort migration of a service installed before the least-privilege
/// change (LocalSystem, unrestricted SID). Called during upgrade; failures
/// are logged, never fatal to the binary upgrade.
fn migrate_service_hardening(service: &str) {
    for args in [
        vec!["config", service, "obj=", "NT AUTHORITY\\LocalService"],
        vec!["sidtype", service, "restricted"],
        vec!["privs", service, "SeChangeNotifyPrivilege"],
    ] {
        if let Err(e) = run_sc(&args) {
            warn!(
                "failed to migrate service '{}' to the least-privilege account: {:#}",
                service, e
            );
        }
    }
}

/// Atomically replace `replaced` with `replacement` while KEEPING the
/// security descriptor, owner and attributes of `replaced`.
///
/// `std::fs::rename` (MoveFileEx REPLACE_EXISTING) makes the new file
/// inherit the *replacement's* security descriptor: a config written by an
/// un-elevated CLI would lose the install-time ACL lockdown and hand
/// ownership to the writing user (an NTFS owner implicitly holds
/// WRITE_DAC). `ReplaceFileW` is the Windows API built for exactly this
/// swap — only the content changes.
///
/// When `replaced` does not exist yet (first write) there is nothing to
/// preserve and a plain rename is used. On any other failure the
/// replacement file is removed (it may contain secrets) and the error is
/// returned.
pub fn replace_file_preserving_security(replacement: &Path, replaced: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{
        GetLastError, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND,
    };
    use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }
    let replaced_w = wide(replaced);
    let replacement_w = wide(replacement);
    // No library calls between ReplaceFileW and GetLastError — they would
    // clobber the thread's last error.
    let ok = unsafe {
        ReplaceFileW(
            replaced_w.as_ptr(),
            replacement_w.as_ptr(),
            std::ptr::null(),
            0,
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    let err = unsafe { GetLastError() };
    if ok != 0 {
        return Ok(());
    }
    if err == ERROR_FILE_NOT_FOUND || err == ERROR_PATH_NOT_FOUND {
        // First write: no security descriptor to preserve.
        if let Err(e) = std::fs::rename(replacement, replaced) {
            let _ = std::fs::remove_file(replacement);
            return Err(anyhow!(e)).with_context(|| {
                format!(
                    "failed to create {} from {}",
                    replaced.display(),
                    replacement.display()
                )
            });
        }
        return Ok(());
    }
    // On failure the replacement file is in an undefined state (it may
    // already have been consumed); best-effort cleanup — never leave a
    // secret-bearing temp file behind.
    let _ = std::fs::remove_file(replacement);
    bail!(
        "failed to replace {} preserving its security descriptor (winerror {})",
        replaced.display(),
        err
    );
}

/// Run one icacls invocation; failures are fatal: an install that cannot
/// lock down its files must not proceed (LocalSystem escalation risk).
fn run_icacls(args: &[OsString]) -> Result<()> {
    let output = std::process::Command::new("icacls")
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .args(args)
        .output()
        .context("failed to run icacls")?;
    echo_child_output(&output);
    if !output.status.success() {
        bail!(
            "icacls failed (exit {}) on `{}`",
            output.status,
            Path::new(&args[0]).display()
        );
    }
    Ok(())
}

/// Create and start a Windows service that runs
/// `"<current_exe>" service run --config "<config_path>"` at boot.
/// Also writes the `version.toml` policy and locks the config directory,
/// binary and config down to Administrators + SYSTEM (plus Users write on
/// the config only when `allow_user_config`). The service runs as
/// NT AUTHORITY\LocalService with a write-restricted per-service SID, so
/// its token can only touch the paths explicitly granted to it.
pub fn install(opts: &ServiceInstallOptions) -> Result<()> {
    let dir = opts
        .config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .to_path_buf();
    if !dir.exists() {
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("failed to create config directory {}", dir.display()))?;
    }

    let peers = crate::config_edit::list_installed_services()?;
    crate::config_edit::check_install_target(&opts.name, &opts.config_path, &peers)?;
    let has_neighbors = peers
        .iter()
        .any(|s| s.config.parent().is_some_and(|p| same_path(p, &dir)));
    if has_neighbors {
        crate::config_edit::check_version_compat(&opts.config_path)?;
    }
    let stamp = crate::config_edit::version_path(&opts.config_path);
    if !has_neighbors || !stamp.try_exists()? {
        crate::config_edit::write_atomic(
            &stamp,
            &format!(
                "# Written by rathole-x service install.\nversion = {}\n",
                crate::cli::major_version()
            ),
            crate::config_edit::WriteMode::Replace,
        )
        .context("failed to write version.toml")?;
    }

    let exe = std::env::current_exe().context("failed to resolve current executable path")?;
    let exe_name = exe
        .file_name()
        .context("current executable has no file name")?;
    let installed_exe = dir.join(exe_name);
    // Installing a second service is not an upgrade. Windows may also
    // lock the deployed image while a neighboring service is running.
    if !peers
        .iter()
        .any(|s| same_path(&s.executable, &installed_exe))
        || !installed_exe.try_exists()?
    {
        ensure_binary_copy(&exe, &installed_exe)?;
    }

    let service_name = scm_name(opts.role, &opts.name);

    // The log directory is pre-created so the write-restricted service
    // token never needs to create directories.
    let log_dir = dir.join("logs");
    std::fs::create_dir_all(&log_dir)
        .with_context(|| format!("failed to create log directory {}", log_dir.display()))?;

    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )
    .context("failed to open the service control manager (elevated rights required)")?;

    let service_info = ServiceInfo {
        name: OsString::from(&service_name),
        display_name: OsString::from(format!("rathole-x ({})", service_name)),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: installed_exe.clone(),
        launch_arguments: launch_arguments(&opts.config_path),
        dependencies: vec![],
        // Least privilege: a built-in non-interactive account, never
        // LocalSystem. The SCM grants it "log on as a service" at start.
        account_name: Some(OsString::from("NT AUTHORITY\\LocalService")),
        account_password: None,
    };

    let service = manager
        .create_service(
            &service_info,
            // DELETE is needed for the rollback path when start() fails.
            ServiceAccess::QUERY_STATUS | ServiceAccess::START | ServiceAccess::DELETE,
        )
        .map_err(|e| match e {
            ServiceError::Winapi(io_err)
                if io_err.raw_os_error() == Some(ERROR_SERVICE_EXISTS as i32) =>
            {
                anyhow!(
                    "service '{}' already exists; run `rathole-x service uninstall --yes --name {}` first",
                    service_name, opts.name
                )
            }
            other => anyhow!(other)
                .context(format!("failed to create service '{}'", service_name)),
        })?;

    // Restrict the token BEFORE the first start; a service that cannot be
    // hardened is rolled back rather than left running over-privileged.
    if let Err(e) = configure_service_hardening(&service_name) {
        let _ = service.delete();
        return Err(e).context(format!(
            "failed to harden service '{}'; rolled back its SCM registration",
            service_name
        ));
    }

    // Lock down the directory, the service binary, the config and the log
    // directory AFTER registration+hardening but BEFORE the first start:
    // per-service SID grants (NT SERVICE\<name>) only resolve once the SCM
    // knows the service (a fresh name fails icacls with ERROR_NONE_MAPPED
    // 1332), and nothing executes the binary before start, so registering
    // first does not weaken the lockdown. A lockdown failure rolls back the
    // registration so a retry does not hit ERROR_SERVICE_EXISTS.
    let services = managed_service_names(&peers, &dir, &service_name);
    let lockdown = (|| -> Result<()> {
        for args in lockdown_icacls_args(
            &dir,
            &installed_exe,
            &opts.config_path,
            &log_dir,
            &services,
            &service_name,
            opts.allow_user_config,
        ) {
            run_icacls(&args)?;
        }
        Ok(())
    })();
    if let Err(e) = lockdown {
        let _ = service.delete();
        return Err(e).context(format!(
            "failed to lock down files for service '{}'; rolled back its SCM registration",
            service_name
        ));
    }

    if let Err(e) = service.start::<&OsStr>(&[]) {
        // Best-effort rollback: leaving the registration behind would make a
        // retry fail with ERROR_SERVICE_EXISTS (half-installed state).
        return match service.delete() {
            Ok(()) => Err(anyhow!(e)).context(format!(
                "failed to start service '{}'; rolled back its SCM registration",
                service_name
            )),
            Err(de) => Err(anyhow!(e)).context(format!(
                "failed to start service '{}' (and failed to roll back the registration: {}); run `rathole-x service uninstall --yes --name {}` before retrying",
                service_name, de, opts.name
            )),
        };
    }

    write_uninstall_bat(&installed_exe, &opts.config_path, &opts.name, opts.role);
    if opts.wait_for_start {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let state = service.query_status()?.current_state;
            match state {
                ServiceState::Running => break,
                ServiceState::StartPending if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(200));
                }
                _ => bail!("service '{service_name}' is installed but not running ({state:?}); check its status"),
            }
        }
    }

    info!(
        "service '{}' installed and started (binary: {}, config: {})",
        service_name,
        installed_exe.display(),
        opts.config_path.display()
    );
    Ok(())
}

/// Copy `source` to `dest` unless they are the same file (reinstalling from
/// the installed location). Overwrites a stale copy. The copy lands in a
/// sibling temp file first and is then renamed over `dest`, so a failed copy
/// never leaves a truncated binary behind.
fn ensure_binary_copy(source: &Path, dest: &Path) -> Result<()> {
    // Compare canonical paths so aliases (`dir/./x.exe`, 8.3 names, symlinks
    // to the same file) are also recognized as "same file".
    let same = match (source.canonicalize(), dest.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => source == dest,
    };
    if same {
        return Ok(());
    }
    let file_name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "rathole-x.exe".to_owned());
    let tmp = dest.with_file_name(format!("{}.tmp{}", file_name, std::process::id()));
    let copy_err = match std::fs::copy(source, &tmp) {
        // ReplaceFileW keeps the destination's security descriptor and
        // owner (a plain rename would let the temp file's descriptor win);
        // `upgrade` re-applies the exe lockdown afterwards.
        Ok(_) => match replace_file_preserving_security(&tmp, dest) {
            Ok(()) => return Ok(()),
            Err(e) => e,
        },
        Err(e) => anyhow!(e),
    };
    let _ = std::fs::remove_file(&tmp);
    Err(anyhow!(copy_err)).with_context(|| {
        format!(
            "failed to copy {} to {} (is the service running from {}? run `rathole-x service uninstall --yes` first)",
            source.display(),
            dest.display(),
            dest.display()
        )
    })
}

/// Write an `uninstall-<name>.bat` next to the installed binary so the
/// service can be removed without the original binary. Read the whole
/// command block before uninstall deletes this script, then pause so the
/// user can copy the backup path.
fn write_uninstall_bat(
    installed_exe: &Path,
    config_path: &Path,
    name: &str,
    role: crate::config_edit::ServiceRole,
) {
    let exe_name = installed_exe
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or(std::borrow::Cow::Borrowed("rathole-x.exe"));
    let config_name = config_path
        .file_name()
        .expect("validated config filename")
        .to_string_lossy();
    let bat = installed_exe.with_file_name(format!("uninstall-{}.bat", name));
    let service = scm_name(role, name);
    let content = format!(
        "@echo off\r\n\
         setlocal\r\n\
         echo Uninstalling {service} ...\r\n\
         (\r\n\
         \"%~dp0{exe}\" service uninstall --name \"{name}\" --config \"%~dp0{config}\"\r\n\
         if errorlevel 1 echo Uninstall did not complete.\r\n\
         pause\r\n\
         )\r\n",
        service = service,
        name = name,
        exe = exe_name,
        config = config_name,
    );
    if let Err(e) = std::fs::write(&bat, content) {
        warn!("failed to write {}: {}", bat.display(), e);
    }
}

/// Stop and remove exactly the registered role, even if the file has been
/// changed, deleted or made unreadable since installation.
pub(crate) fn uninstall(target: &InstalledService) -> Result<()> {
    let name = scm_name(target.role, &target.name);
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .context("failed to open the service control manager (elevated rights required)")?;
    let service = manager
        .open_service(
            &name,
            ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE,
        )
        .with_context(|| format!("failed to open service '{name}'"))?;

    let status = service
        .query_status()
        .context("failed to query service status")?;

    if status.current_state != ServiceState::Stopped {
        // Best-effort stop: even if sending STOP fails we still try to
        // delete below, which marks the service for deletion once it exits.
        match service.stop() {
            Ok(_) => {
                let deadline = Instant::now() + STOP_WAIT_TIMEOUT;
                loop {
                    let current = service
                        .query_status()
                        .context("failed to poll service status while stopping")?;
                    if current.current_state == ServiceState::Stopped {
                        break;
                    }
                    if Instant::now() >= deadline {
                        warn!(
                            "service did not stop within {:?}; deleting anyway",
                            STOP_WAIT_TIMEOUT
                        );
                        break;
                    }
                    std::thread::sleep(STOP_POLL_INTERVAL);
                }
            }
            Err(e) => {
                warn!("failed to send STOP to the service: {}; deleting anyway", e);
            }
        }
    }

    match service.delete() {
        Ok(()) => {}
        Err(ServiceError::Winapi(io_err))
            if io_err.raw_os_error() == Some(ERROR_SERVICE_MARKED_FOR_DELETE as i32) => {}
        Err(e) => return Err(anyhow!(e)).context("failed to delete service"),
    }

    info!("service '{}' uninstalled", name);
    Ok(())
}

/// Configuration deletion is handled by the shared backup-first workflow.
pub(crate) fn remove_service_files(
    config_path: &Path,
    name: &str,
    last_in_dir: bool,
) -> Result<()> {
    // Bare relative paths (`-c x.toml`) have an empty parent: fall back to
    // the current directory so temp-file cleanup and the version.toml
    // last-service check still run.
    let dir = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));

    // The per-service uninstall helper bat is useless once the service is
    // gone; delete it rather than leaving a user-modifiable script behind.
    let stem = config_path
        .file_stem()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let bat = dir.join(format!("uninstall-{name}.bat"));
    match std::fs::remove_file(&bat) {
        Ok(()) => info!("removed helper script {}", bat.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => warn!("failed to remove {}: {}", bat.display(), e),
    }

    // Remove only the exact <stem>.tmp<pid> pattern from write_atomic.
    let prefix = format!("{stem}.tmp");
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .strip_prefix(&prefix)
                .is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()))
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    if last_in_dir {
        let vp = crate::config_edit::version_path(config_path);
        match std::fs::remove_file(&vp) {
            Ok(()) => info!("removed version stamp {}", vp.display()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => warn!("failed to remove {}: {}", vp.display(), e),
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Service entry point (invoked by the SCM via `service run`)
// ---------------------------------------------------------------------------

define_windows_service!(ffi_service_main, service_main);

/// Config path handed from `run_service` to `service_main`, which the SCM
/// invokes on a different thread with no way to pass user data.
static SERVICE_CONFIG_PATH: OnceLock<PathBuf> = OnceLock::new();

/// Entry point of the hidden `service run` subcommand. Connects this process
/// to the SCM dispatcher and blocks until the service stops.
pub fn run_service(config_path: PathBuf) -> Result<()> {
    SERVICE_CONFIG_PATH
        .set(config_path)
        .map_err(|_| anyhow!("service config path already initialized"))?;
    service_dispatcher::start(SERVICE_NAME, ffi_service_main)
        .context("failed to connect to the service control manager; `service run` must be started by the SCM")?;
    Ok(())
}

/// High-level service entry point, invoked on a background thread by the
/// dispatcher once the SCM starts the service.
fn service_main(_arguments: Vec<OsString>) {
    let config_path = SERVICE_CONFIG_PATH
        .get()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("rathole-x.toml"));
    if let Err(e) = service_main_inner(config_path) {
        // Tracing may not be initialized yet if we failed early; this is
        // best-effort before the process exits.
        error!("rathole-x service failed: {:#}", e);
    }
}

/// Report a service status transition to the SCM.
fn report_status(
    status_handle: &windows_service::service_control_handler::ServiceStatusHandle,
    current_state: ServiceState,
    controls_accepted: ServiceControlAccept,
    exit_code: ServiceExitCode,
    checkpoint: u32,
    wait_hint: Duration,
) -> std::result::Result<(), ServiceError> {
    status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state,
        controls_accepted,
        exit_code,
        checkpoint,
        wait_hint,
        process_id: None,
    })
}

fn service_main_inner(config_path: PathBuf) -> Result<()> {
    // Channel the control handler uses to ask the main thread to shut down.
    // Status transitions are reported from the main thread only; the handler
    // stays cheap and never blocks on rathole's shutdown.
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    // Shutdown broadcast consumed by `rathole::run`.
    let (shutdown_tx, shutdown_rx) = broadcast::channel::<bool>(1);

    let status_handle = service_control_handler::register(SERVICE_NAME, move |control_event| {
        match control_event {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                // If the main thread is gone there is nothing to notify.
                let _ = stop_tx.send(());
                ServiceControlHandlerResult::NoError
            }
            // Interrogate must always be answered, even as a no-op.
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        }
    })
    .context("failed to register service control handler")?;

    report_status(
        &status_handle,
        ServiceState::StartPending,
        ServiceControlAccept::empty(),
        ServiceExitCode::Win32(0),
        1,
        Duration::from_secs(10),
    )
    .context("failed to report StartPending")?;

    // File logging: <config_dir>\logs\rathole-x.log (daily rotation).
    let log_dir = config_path
        .parent()
        .map(|dir| dir.join("logs"))
        .unwrap_or_else(|| PathBuf::from("logs"));
    std::fs::create_dir_all(&log_dir)
        .with_context(|| format!("failed to create log directory {}", log_dir.display()))?;
    let file_appender = tracing_appender::rolling::daily(&log_dir, "rathole-x.log");
    let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);
    // Keep the guard alive for the whole function scope so buffered log
    // records are flushed on shutdown.
    let _guard = guard;
    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    // try_init: never panic if a subscriber is somehow already installed.
    let _ = tracing_subscriber::fmt()
        .with_writer(non_blocking)
        .with_env_filter(env_filter)
        .with_ansi(false)
        .try_init();

    info!(
        "rathole-x service starting; config: {}",
        config_path.display()
    );

    report_status(
        &status_handle,
        ServiceState::Running,
        ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        ServiceExitCode::Win32(0),
        0,
        Duration::ZERO,
    )
    .context("failed to report Running")?;

    // Run rathole on a dedicated thread with its own multi-threaded tokio
    // runtime so this thread stays free to react to SCM stop requests.
    let cli = crate::Cli {
        command: Some(crate::Commands::Run(crate::RunArgs {
            config: Some(config_path),
            ..Default::default()
        })),
        ..Default::default()
    };
    let worker = std::thread::spawn(move || -> Result<()> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .context("failed to build tokio runtime")?;
        runtime.block_on(crate::run(cli, shutdown_rx))
    });

    // Wait for either an SCM stop request or rathole exiting on its own.
    let run_result = loop {
        match stop_rx.recv_timeout(Duration::from_millis(200)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                info!("stop requested by the service control manager");
                if let Err(e) = report_status(
                    &status_handle,
                    ServiceState::StopPending,
                    ServiceControlAccept::empty(),
                    ServiceExitCode::Win32(0),
                    2,
                    Duration::from_secs(30),
                ) {
                    warn!("failed to report StopPending: {}", e);
                }
                // A broadcast send only fails when there are no receivers,
                // i.e. rathole already exited; joining below handles that.
                let _ = shutdown_tx.send(true);
                break worker
                    .join()
                    .unwrap_or_else(|_| Err(anyhow!("rathole worker thread panicked")));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if worker.is_finished() {
                    break worker
                        .join()
                        .unwrap_or_else(|_| Err(anyhow!("rathole worker thread panicked")));
                }
            }
        }
    };

    let exit_code = match &run_result {
        Ok(()) => {
            info!("rathole-x service stopped cleanly");
            ServiceExitCode::Win32(0)
        }
        Err(e) => {
            error!("rathole-x service exiting with error: {:#}", e);
            ServiceExitCode::ServiceSpecific(1)
        }
    };
    report_status(
        &status_handle,
        ServiceState::Stopped,
        ServiceControlAccept::empty(),
        exit_code,
        0,
        Duration::ZERO,
    )
    .context("failed to report Stopped")?;

    run_result
}

/// Relay helper for the un-elevated CLI flows: elevate, wait for the
/// child, then REPLAY its output verbatim. The elevated child prints every
/// user-visible line (including the final success or failure message), so
/// the parent must not invent its own summary on top — a failed child
/// surfaces through the returned error, never as a success line.
fn replay_elevated_output(output: &str) -> Result<()> {
    if !crate::is_json_mode() {
        print!("{}", output);
        return Ok(());
    }
    let mut envelope = None;
    for line in output.lines() {
        match serde_json::from_str::<serde_json::Value>(line) {
            Ok(value) if value.get("ok").is_some() => envelope = Some(line),
            _ => eprintln!("{}", line),
        }
    }
    let envelope = envelope
        .ok_or_else(|| anyhow!("elevated command completed without a JSON result envelope"))?;
    std::env::set_var("RATHOLE_X_JSON_RELAYED", "1");
    ::std::println!("{}", envelope);
    Ok(())
}

fn elevate_and_replay() -> Result<()> {
    let output = relaunch_elevated_wait(&std::env::args_os().skip(1).collect::<Vec<_>>())?;
    replay_elevated_output(&output)
}

/// CLI flow for `rathole-x service install`: print the plan in the caller's window,
/// elevate if needed (the elevated phase runs hidden), and run the SCM
/// registration. Every user-visible line is printed from this process.
pub fn install_service(
    args: &InstallArgs,
    role: crate::config_edit::ServiceRole,
    name: &str,
    config_path: &Path,
) -> Result<()> {
    let service_name = scm_name(role, name);
    if !is_elevated() {
        ui_println!(
            Warning,
            "Requesting administrator rights (UAC) to install the service..."
        );
        return elevate_and_replay();
    }
    ui_println!(
        Command,
        "Installing {} service '{}' with automatic startup.",
        role.key(),
        name
    );
    ui_println!(Muted, "Config: {}", config_path.display());
    if args.allow_user_config {
        ui_println!(Warning, "Non-admin users can edit this config.");
    } else {
        ui_println!(
            Muted,
            "Only administrators can edit the config; changes may request UAC."
        );
    }

    install(&ServiceInstallOptions {
        name: name.to_owned(),
        role,
        config_path: config_path.to_path_buf(),
        allow_user_config: args.allow_user_config,
        wait_for_start: args.setup_stdin,
    })?;
    ui_println!(Success, "Service '{}' installed and started.", service_name);
    ui_println!(Example, "Inspect: rathole-x status {name}");
    ui_println!(Example, "Add forwards: rathole-x guide add --name {name}");
    Ok(())
}

/// Only the process performing the uninstall creates backups. In particular
/// the caller must not stage a second copy before launching the UAC child.
pub(crate) fn prepare_uninstall(
    registered: bool,
    config: &Path,
    args: &crate::cli::UninstallArgs,
) -> Result<bool> {
    if is_elevated() {
        return Ok(false);
    }
    if !registered {
        match std::fs::symlink_metadata(config) {
            Ok(m) if m.is_file() => {}
            Ok(_) => return Ok(false),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => {
                return Err(e).with_context(|| format!("cannot inspect {}", config.display()))
            }
        };
        match open_uninstall_file(config, true) {
            Ok(_) => return Ok(false),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {}
            Err(e) => return Err(e).with_context(|| format!("cannot open {}", config.display())),
        }
    }
    ui_println!(
        Warning,
        "Requesting administrator rights (UAC) to back up and uninstall..."
    );
    // A selection made inside the terminal guide isn't in the original argv.
    if let Some(name) = &args.name {
        let mut command = vec![
            "service".into(),
            "uninstall".into(),
            "--name".into(),
            OsString::from(name),
        ];
        if let Some(config) = &args.config {
            command.extend([
                "--config".into(),
                std::path::absolute(config)?.into_os_string(),
            ]);
        }
        if args.json {
            command.push("--json".into());
        }
        let output = relaunch_elevated_wait(&command)?;
        replay_elevated_output(&output)?;
    } else {
        elevate_and_replay()?;
    }
    Ok(true)
}

/// Set the DACL at creation, before any plaintext is written. Unlike a
/// default temp directory, this also protects backups under a shared TEMP.
pub(crate) fn create_backup_dir(path: &Path) -> Result<()> {
    use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;
    let sid = token_user_sid_string().context("cannot identify the backup owner")?;
    let sddl = to_wide(OsStr::new(&format!(
        "D:P(A;OICI;FA;;;{sid})(A;OICI;FA;;;SY)"
    )));
    let path = to_wide(path.as_os_str());
    let mut descriptor = std::ptr::null_mut();
    // SAFETY: both strings are nul-terminated. CreateDirectoryW copies the
    // descriptor, which we free exactly once after capturing any OS error.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut descriptor,
            std::ptr::null_mut(),
        ) == 0
        {
            return Err(std::io::Error::last_os_error()).context("failed to build backup ACL");
        }
        let security = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let result = if CreateDirectoryW(path.as_ptr(), &security) == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        };
        LocalFree(descriptor);
        result.context("failed to create private backup directory")
    }
}

pub(crate) fn open_uninstall_file(
    path: &Path,
    for_deletion: bool,
) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_SHARE_READ,
    };
    // Hold the file stable during comparison; delete the verified handle,
    // not a potentially different file resolved by path a second time.
    std::fs::OpenOptions::new()
        .access_mode(FILE_GENERIC_READ | if for_deletion { DELETE } else { 0 })
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

pub(crate) fn delete_config(_path: &Path, verified: &std::fs::File) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FileDispositionInfoEx, SetFileInformationByHandle, FILE_DISPOSITION_FLAG_DELETE,
        FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_INFO_EX,
    };
    let disposition = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    };
    // SAFETY: the live file owns a DELETE-capable handle and the buffer
    // matches FileDispositionInfoEx. This does not change the file's ACL.
    let ok = unsafe {
        SetFileInformationByHandle(
            verified.as_raw_handle(),
            FileDispositionInfoEx,
            std::ptr::from_ref(&disposition).cast(),
            std::mem::size_of_val(&disposition) as u32,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

pub(crate) fn remove_shared_binaries(services: &[InstalledService]) -> Result<()> {
    for (index, target) in services.iter().enumerate() {
        let remaining = &services[index + 1..];
        if !remaining
            .iter()
            .any(|s| same_path(&s.executable, &target.executable))
        {
            if let Err(e) = std::fs::remove_file(&target.executable) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    warn!("failed to remove {}: {}", target.executable.display(), e);
                }
            }
        }
    }
    Ok(())
}

/// `rathole-x service start|stop|restart` — drive the SCM state of installed
/// services. Requires elevation (SCM Start/Stop are admin-only).
pub(crate) fn control_service(action: &str, targets: &[InstalledService]) -> Result<()> {
    let label = match action {
        "start" => "Start",
        "stop" => "Stop",
        "restart" => "Restart",
        _ => unreachable!(),
    };
    if !is_elevated() {
        let names = targets
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        ui_println!(
            Warning,
            "{} requires administrator rights (UAC): {}",
            label,
            names
        );
        elevate_and_replay()?;
        return Ok(());
    }

    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .context("failed to open the service control manager (elevated rights required)")?;
    for target in targets {
        let scm = scm_name(target.role, &target.name);
        let service = manager
            .open_service(
                &scm,
                ServiceAccess::QUERY_STATUS | ServiceAccess::START | ServiceAccess::STOP,
            )
            .with_context(|| format!("failed to open service '{}'", scm))?;
        match action {
            "start" => {
                service
                    .start::<&OsStr>(&[])
                    .with_context(|| format!("failed to start service '{}'", scm))?;
            }
            "stop" => stop_and_wait(&service, &scm)?,
            "restart" => {
                stop_and_wait(&service, &scm)?;
                service
                    .start::<&OsStr>(&[])
                    .with_context(|| format!("failed to restart service '{}'", scm))?;
            }
            _ => unreachable!(),
        }
        ui_println!(Success, "{} completed for '{}'.", label, scm);
    }
    Ok(())
}

/// `rathole-x upgrade`: stop every service, replace the shared binary with
/// the running one, start every service again.
pub fn upgrade_binary() -> Result<()> {
    let services = crate::config_edit::list_installed_services()?;
    if services.is_empty() {
        ui_println!(Warning, "No installed services; nothing to upgrade.");
        return Ok(());
    }
    if !is_elevated() {
        ui_println!(
            Warning,
            "Requesting administrator rights (UAC) to update the installed binary..."
        );
        elevate_and_replay()?;
        return Ok(());
    }

    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .context("failed to open the service control manager (elevated rights required)")?;

    // Stop everything so the shared binary can be replaced.
    for target in &services {
        let scm = scm_name(target.role, &target.name);
        if let Ok(service) = manager.open_service(
            &scm,
            ServiceAccess::QUERY_STATUS | ServiceAccess::START | ServiceAccess::STOP,
        ) {
            if let Err(e) = stop_and_wait(&service, &scm) {
                warn!("failed to stop '{}': {:#}", scm, e);
            }
        }
    }

    // Migrate services installed before the least-privilege change
    // (LocalSystem, unrestricted SID) while they are stopped. Best-effort:
    // a failed migration must not block the binary upgrade.
    for target in &services {
        migrate_service_hardening(&scm_name(target.role, &target.name));
    }

    // Replace the shared binary. On failure, best-effort restart the
    // services we just stopped before returning the error, so a failed
    // upgrade never leaves every service down.
    let exe = std::env::current_exe().context("failed to resolve current executable path")?;
    let update_result = (|| {
        for (index, target) in services.iter().enumerate() {
            grant_service_access(&scm_name(target.role, &target.name), &target.config)?;
            let installed = &target.executable;
            if services[..index]
                .iter()
                .any(|s| same_path(&s.executable, installed))
            {
                continue;
            }
            let names: Vec<_> = services
                .iter()
                .filter(|s| same_path(&s.executable, installed))
                .map(|s| scm_name(s.role, &s.name))
                .collect();
            ensure_binary_copy(&exe, installed)?;
            for args in exe_lockdown_args(installed, &names) {
                run_icacls(&args)?;
            }
        }
        Ok(())
    })();
    if let Err(e) = update_result {
        warn!(
            "binary update failed: {:#}; restarting services best-effort",
            e
        );
        let restarted = start_services_best_effort(&manager, &services);
        warn!("restarted {} service(s) after the failed update", restarted);
        return Err(e);
    }

    // Start everything again.
    let started = start_services_best_effort(&manager, &services);

    ui_println!(
        Success,
        "Updated the installed binary and restarted {} service(s).",
        started
    );
    Ok(())
}

/// Start every listed service, logging failures without stopping. Returns
/// the number of services successfully started.
fn start_services_best_effort(manager: &ServiceManager, services: &[InstalledService]) -> usize {
    let mut started = 0usize;
    for target in services {
        let scm = scm_name(target.role, &target.name);
        if let Ok(service) = manager.open_service(
            &scm,
            ServiceAccess::QUERY_STATUS | ServiceAccess::START | ServiceAccess::STOP,
        ) {
            match service.start::<&OsStr>(&[]) {
                Ok(()) => started += 1,
                Err(e) => warn!("failed to start '{}': {}", scm, e),
            }
        }
    }
    started
}

/// Stop a service and wait until it reports Stopped (bounded).
fn stop_and_wait(service: &windows_service::service::Service, name: &str) -> Result<()> {
    let status = service
        .query_status()
        .with_context(|| format!("failed to query status of '{}'", name))?;
    if status.current_state == ServiceState::Stopped {
        return Ok(());
    }
    service
        .stop()
        .with_context(|| format!("failed to send STOP to '{}'", name))?;
    let deadline = Instant::now() + STOP_WAIT_TIMEOUT;
    loop {
        let current = service
            .query_status()
            .with_context(|| format!("failed to poll status of '{}'", name))?;
        if current.current_state == ServiceState::Stopped {
            return Ok(());
        }
        if Instant::now() >= deadline {
            bail!(
                "service '{}' did not stop within {:?}",
                name,
                STOP_WAIT_TIMEOUT
            );
        }
        std::thread::sleep(STOP_POLL_INTERVAL);
    }
}

/// Additive icacls grants giving one service's virtual account exactly the
/// filesystem access it needs: traverse the config directory, read its own
/// config, write its own logs. Used by `upgrade_binary` after migrating a
/// pre-hardening service to the restricted account. Additive (`/grant`
/// only, no `/setowner`, no inheritance reset), so existing ACLs — including
/// `--allow-user-config` grants — stay untouched.
fn service_access_grant_args(service: &str, config: &Path) -> Vec<Vec<OsString>> {
    let dir = config
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let logs = dir.join("logs");
    [
        (dir.to_path_buf(), "(OI)(CI)RX"),
        (config.to_path_buf(), "(R)"),
        (logs, "(OI)(CI)M"),
    ]
    .into_iter()
    .map(|(path, perm)| {
        vec![
            path.as_os_str().to_os_string(),
            OsString::from("/grant"),
            service_account_grant(service, perm),
        ]
    })
    .collect()
}

fn grant_service_access(service: &str, config: &Path) -> Result<()> {
    // The log directory may not exist on pre-hardening installs (the old
    // account created it at service start); create it while elevated so the
    // restricted token never needs directory-creation rights.
    if let Some(dir) = config.parent() {
        std::fs::create_dir_all(dir.join("logs"))
            .with_context(|| format!("failed to create log directory for {}", config.display()))?;
    }
    for args in service_access_grant_args(service, config) {
        run_icacls(&args)?;
    }
    Ok(())
}

// The launch command contains only the absolute target and a random pipe ID.
// Credentials never enter the elevated command line or the relay's log.
const MAX_ADD_PLAN: usize = 1024 * 1024;
const ADD_PIPE_TIMEOUT: Duration = Duration::from_secs(15);

fn add_pipe_name(id: u128) -> String {
    format!(r"\\.\pipe\rathole-x-add-{id:032x}")
}

fn create_add_pipe(id: u128) -> Result<NamedPipeServer> {
    tokio::net::windows::named_pipe::ServerOptions::new()
        .first_pipe_instance(true)
        .max_instances(1)
        .access_inbound(false)
        .reject_remote_clients(true)
        .create(add_pipe_name(id))
        .context("failed to create the interactive configuration pipe")
}

async fn send_add_plan(pipe: &mut NamedPipeServer, child: u32, bytes: &[u8]) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Pipes::GetNamedPipeClientProcessId;

    pipe.connect().await?;
    let mut pid = 0;
    // SAFETY: the connected pipe owns its handle and pid is a writable DWORD.
    if unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
        return Err(std::io::Error::last_os_error()).context("cannot identify the elevated writer");
    }
    if child == 0 || pid != child {
        bail!("refusing to send configuration to an unexpected process");
    }
    pipe.write_u32(bytes.len() as u32).await?;
    pipe.write_all(bytes).await?;
    pipe.flush().await?;
    Ok(())
}

pub(crate) async fn receive_add_plan<T: serde::de::DeserializeOwned>(id: u128) -> Result<T> {
    use tokio::net::windows::named_pipe::ClientOptions;
    use windows_sys::Win32::Storage::FileSystem::SECURITY_ANONYMOUS;

    // Never let a lower-privilege pipe server impersonate this process.
    let mut pipe = ClientOptions::new()
        .write(false)
        .security_qos_flags(SECURITY_ANONYMOUS)
        .open(add_pipe_name(id))
        .context("failed to connect to the interactive configuration window")?;
    tokio::time::timeout(ADD_PIPE_TIMEOUT, async {
        let len = pipe.read_u32().await? as usize;
        if len > MAX_ADD_PLAN {
            bail!("interactive configuration exceeds the size limit");
        }
        let mut bytes = vec![0; len];
        pipe.read_exact(&mut bytes).await?;
        serde_json::from_slice(&bytes).map_err(|_| anyhow!("invalid interactive configuration"))
    })
    .await
    .context("timed out receiving the interactive configuration")?
}

pub(crate) async fn elevate_add_if_needed(
    path: &Path,
    plan: &impl serde::Serialize,
    install: Option<(&str, crate::config_edit::ServiceRole)>,
) -> Result<bool> {
    if is_elevated() || (install.is_none() && crate::config_edit::writable_by_current_user(path)) {
        return Ok(false);
    }
    let bytes = serde_json::to_vec(plan)?;
    if bytes.len() > MAX_ADD_PLAN {
        bail!("Too many forwards for one request; split them into smaller batches");
    }
    let id = rand::random::<u128>();
    let mut pipe = create_add_pipe(id)?;
    let args: Vec<OsString> = if let Some((name, role)) = install {
        vec![
            "service".into(),
            "install".into(),
            role.key().into(),
            "--name".into(),
            name.into(),
            "--yes".into(),
            "--setup-pipe".into(),
            id.to_string().into(),
        ]
    } else {
        vec![
            "config".into(),
            "add".into(),
            "--config".into(),
            std::path::absolute(path)?.into_os_string(),
            "--yes".into(),
            "--add-pipe".into(),
            id.to_string().into(),
        ]
    };
    ui_println!(
        Warning,
        "Administrator rights are required. Approve the Windows UAC prompt to save."
    );
    let (started, pid) = tokio::sync::oneshot::channel();
    let mut child = tokio::task::spawn_blocking(move || relaunch_elevated(&args, Some(started)));
    // Time only the transfer, not the human answering UAC. A cancelled
    // launch drops the sender; propagate its original error below.
    if let Ok(pid) = pid.await {
        tokio::select! {
            result = &mut child => {
                result??;
                return Ok(true);
            }
            sent = tokio::time::timeout(ADD_PIPE_TIMEOUT, send_add_plan(&mut pipe, pid, &bytes)) => {
                sent.context("timed out sending the interactive configuration")??;
            }
        }
    }
    child.await??;
    Ok(true)
}

/// Elevate (UAC) before the caller writes `path`, when its auth policy
/// forbids user writes. Returns `true` when the elevated child already did
/// the work (its output is replayed here) and the caller must exit without
/// doing it again.
pub fn elevate_for_config_if_needed(path: &Path) -> Result<bool> {
    elevate_config(path, || std::env::args_os().skip(1).collect())
}

// The interactive selection isn't in argv. Never relaunch `guide` in the
// hidden child. `--` protects forward names that look like relay flags.
fn remove_command(path: &Path, entry: &str, endpoint: &str) -> Vec<OsString> {
    vec![
        "config".into(),
        "remove".into(),
        "--config".into(),
        path.into(),
        "--yes".into(),
        "--expect-forward".into(),
        endpoint.into(),
        "--".into(),
        entry.into(),
    ]
}

pub(crate) fn elevate_remove_if_needed(path: &Path, args: &crate::cli::RemoveArgs) -> Result<bool> {
    match &args.expect_forward {
        Some(endpoint) => elevate_config(path, || remove_command(path, &args.entry, endpoint)),
        None => elevate_for_config_if_needed(path),
    }
}

fn elevate_config(path: &Path, args: impl FnOnce() -> Vec<OsString>) -> Result<bool> {
    if !crate::config_edit::writable_by_current_user(path) && !is_elevated() {
        ui_println!(
            Warning,
            "Requesting administrator rights (UAC) to modify the service config..."
        );
        let output = relaunch_elevated_wait(&args())?;
        replay_elevated_output(&output)?;
        return Ok(true);
    }
    Ok(false)
}

/// Redirect stdout and stderr of this process to `path`. Must run before any
/// output happens: Rust's stdio fetches the OS handle lazily on first use.
///
/// The file is opened with `create_new` semantics so a pre-planted file or
/// reparse point at the (predictable-ish) relay path is never followed; on a
/// collision a fresh random suffix is tried. When every attempt fails the
/// process keeps its original stdio (the parent then just replays nothing).
pub fn redirect_stdio_to_file(path: &Path) {
    use std::io::Write;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Console::{SetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};

    let mut candidate = path.to_path_buf();
    let file = 'attempts: {
        for attempt in 0..8u32 {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(f) => break 'attempts f,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let nanos = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0);
                    let stem = candidate
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "rathole-x-elev".to_owned());
                    candidate =
                        candidate.with_file_name(format!("{}-{}-{}.log", stem, nanos, attempt));
                }
                Err(_) => return,
            }
        }
        return;
    };
    let handle = file.as_raw_handle() as HANDLE;
    // SAFETY: `handle` is a valid file handle owned by `file`, which is
    // intentionally leaked so the handle stays valid for the process
    // lifetime. SetStdHandle only fails on invalid handles.
    unsafe {
        SetStdHandle(STD_OUTPUT_HANDLE, handle);
        SetStdHandle(STD_ERROR_HANDLE, handle);
    }
    let mut file = file;
    let _ = file.write_all(b"");
    std::mem::forget(file);
}
/// The local status pipe has no command surface: every authenticated caller
/// can request exactly one bounded snapshot.
///
/// SDDL for the status pipe: any local authenticated user may connect
/// (read-only snapshot), Administrators and SYSTEM have full access. Remote
/// clients are rejected separately by the pipe creation flag.
///
/// The creator's SIDs — the token user AND every restricted SID — MUST be
/// in the DACL: creating a follow-up instance of an existing pipe name is
/// access-checked against the existing pipe object, and for a hardened
/// service account (LocalService + write-restricted per-service SID) the
/// restricted SIDs must pass the check too. Granting only the user SID
/// still fails with ERROR_ACCESS_DENIED, killing the accept loop on the
/// first client connection.
fn status_pipe_sddl() -> String {
    let mut sddl = String::from("D:P");
    for sid in pipe_creator_sids() {
        sddl.push_str(&format!("(A;;GA;;;{sid})"));
    }
    sddl.push_str("(A;;GRGW;;;AU)(A;;GA;;;BA)(A;;GA;;;SY)");
    sddl
}

/// SIDs that must hold full access to the status pipe: the process token's
/// user plus every restricted SID (the per-service SID for a hardened
/// service; none for a normal foreground process).
fn pipe_creator_sids() -> Vec<String> {
    let mut out = Vec::new();
    if let Some(sid) = token_user_sid_string() {
        out.push(sid);
    }
    out.extend(token_restricted_sid_strings());
    out
}

/// Render a SID as its SDDL string form (S-1-5-...).
fn sid_to_string(sid: *mut core::ffi::c_void) -> Option<String> {
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    // SAFETY: `sid` is a valid SID provided by the caller; the returned
    // string is LocalAlloc'ed and freed here after copying.
    unsafe {
        let mut wide: windows_sys::core::PWSTR = std::ptr::null_mut();
        if ConvertSidToStringSidW(sid as *mut _, &mut wide) == 0 {
            return None;
        }
        let mut chars = 0usize;
        while *wide.add(chars) != 0 {
            chars += 1;
        }
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(wide, chars));
        LocalFree(wide as *mut _);
        Some(out)
    }
}

/// Open the current process token with TOKEN_QUERY and run `f` on it.
fn with_process_token<T>(f: impl FnOnce(HANDLE) -> Option<T>) -> Option<T> {
    // SAFETY: the process pseudo-handle is always valid; the opened token is
    // closed exactly once.
    unsafe {
        let process = GetCurrentProcess();
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let result = f(token);
        CloseHandle(token);
        result
    }
}

/// The current process token's user SID in SDDL string form.
fn token_user_sid_string() -> Option<String> {
    with_process_token(|token| unsafe {
        let mut len = 0u32;
        let _ = GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut len);
        let mut buf = vec![0u8; len as usize];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr() as *mut core::ffi::c_void,
            len,
            &mut len,
        );
        if ok == 0 {
            return None;
        }
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        sid_to_string(user.User.Sid)
    })
}

/// Every restricted SID of the current process token, in SDDL string form.
fn token_restricted_sid_strings() -> Vec<String> {
    with_process_token(|token| unsafe {
        let mut len = 0u32;
        let _ = GetTokenInformation(
            token,
            TokenRestrictedSids,
            std::ptr::null_mut(),
            0,
            &mut len,
        );
        if len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len as usize];
        let ok = GetTokenInformation(
            token,
            TokenRestrictedSids,
            buf.as_mut_ptr() as *mut core::ffi::c_void,
            len,
            &mut len,
        );
        if ok == 0 {
            return None;
        }
        let groups = &*(buf.as_ptr() as *const TOKEN_GROUPS);
        let sids = std::slice::from_raw_parts(groups.Groups.as_ptr(), groups.GroupCount as usize);
        Some(
            sids.iter()
                .filter_map(|g| sid_to_string(g.Sid))
                .collect::<Vec<_>>(),
        )
    })
    .unwrap_or_default()
}

fn create_status_pipe(endpoint: &str, first_instance: bool) -> Result<NamedPipeServer> {
    let pipe_name: Vec<u16> = OsStr::new(endpoint).encode_wide().chain(Some(0)).collect();
    let mut descriptor = std::ptr::null_mut();
    // SAFETY: both the pipe name and SDDL are nul-terminated. Windows copies
    // the descriptor while creating the pipe, so it is released immediately
    // after CreateNamedPipeW returns.
    let sddl_text = status_pipe_sddl();
    let sddl: Vec<u16> = sddl_text.encode_utf16().chain(Some(0)).collect();
    let descriptor_ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    };
    if descriptor_ok == 0 {
        return Err(std::io::Error::last_os_error()).context("failed to build status pipe ACL");
    }
    let security = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let access = PIPE_ACCESS_DUPLEX
        | FILE_FLAG_OVERLAPPED
        | if first_instance {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
    let mode = PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    let handle = unsafe {
        CreateNamedPipeW(
            pipe_name.as_ptr(),
            access,
            mode,
            PIPE_UNLIMITED_INSTANCES,
            MAX_STATUS_RESPONSE as u32 + 4,
            STATUS_REQUEST.len() as u32,
            0,
            &security,
        )
    };
    // SAFETY: descriptor was allocated by ConvertStringSecurityDescriptor...
    unsafe { LocalFree(descriptor) };
    if handle == -1isize as HANDLE {
        return Err(std::io::Error::last_os_error())
            .with_context(|| format!("failed to create runtime status endpoint {}", endpoint));
    }
    // SAFETY: CreateNamedPipeW returned an owned, overlapped named-pipe
    // handle; Tokio takes ownership and closes it on drop.
    unsafe { NamedPipeServer::from_raw_handle(handle as RawHandle) }
        .with_context(|| format!("failed to adopt runtime status endpoint {}", endpoint))
}

async fn answer_status_request(
    mut pipe: tokio::net::windows::named_pipe::NamedPipeServer,
    registry: RuntimeRegistry,
) {
    let mut request = [0u8; STATUS_REQUEST.len()];
    if pipe.read_exact(&mut request).await.is_err() || request != STATUS_REQUEST {
        return;
    }
    let response = match serde_json::to_vec(&snapshot(&registry)) {
        Ok(response) if response.len() <= MAX_STATUS_RESPONSE => response,
        Ok(_) => {
            error!("runtime status snapshot exceeds its bounded response size");
            return;
        }
        Err(error) => {
            error!("failed to serialize runtime status snapshot: {}", error);
            return;
        }
    };
    let len = (response.len() as u32).to_le_bytes();
    if pipe.write_all(&len).await.is_ok() {
        let _ = pipe.write_all(&response).await;
    }
}

/// Start the ACL-protected, local-only status endpoint for this runtime
/// generation. Failure to expose status never interrupts proxy traffic.
pub fn spawn_runtime_status_server(
    config_path: PathBuf,
    registry: RuntimeRegistry,
    mut shutdown_rx: broadcast::Receiver<bool>,
) -> Result<()> {
    let endpoint = endpoint_for_config(&config_path);
    let initial = create_status_pipe(&endpoint, true)?;
    tokio::spawn(async move {
        let mut listener = initial;
        loop {
            tokio::select! {
                result = listener.connect() => {
                    if let Err(error) = result {
                        warn!("runtime status pipe connection failed: {}", error);
                        break;
                    }
                    let connected = listener;
                    match create_status_pipe(&endpoint, false) {
                        Ok(next) => listener = next,
                        Err(error) => {
                            error!("runtime status pipe cannot accept another request: {:#}", error);
                            break;
                        }
                    }
                    tokio::spawn(answer_status_request(connected, registry.clone()));
                }
                _ = shutdown_rx.recv() => break,
            }
        }
    });
    Ok(())
}

/// Query the fixed local pipe verb. A missing/stopped endpoint is returned as
/// an error so `status` can render `runtime: null` without failing the static
/// SCM/config query.
pub fn query_runtime_status(config_path: &Path) -> Result<RuntimeSnapshot> {
    let endpoint = endpoint_for_config(config_path);
    let mut pipe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&endpoint)
        .with_context(|| format!("runtime status unavailable at {}", endpoint))?;
    pipe.write_all(STATUS_REQUEST)
        .context("failed to request runtime status")?;
    pipe.flush()
        .context("failed to flush runtime status request")?;
    let mut length = [0u8; 4];
    pipe.read_exact(&mut length)
        .context("failed to read runtime status response length")?;
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX_STATUS_RESPONSE {
        bail!("runtime status response exceeds the maximum size");
    }
    let mut response = vec![0; length];
    pipe.read_exact(&mut response)
        .context("failed to read runtime status response")?;
    serde_json::from_slice(&response).context("invalid runtime status response")
}

#[cfg(test)]
mod tests {

    use super::*;

    #[tokio::test]
    async fn confirmed_add_reaches_a_noninteractive_writer_without_losing_fields() {
        let id = rand::random();
        let mut pipe = create_add_pipe(id).unwrap();
        let dir = std::env::temp_dir().join(format!("rathole add {id}"));
        let path = dir.join("home.toml");
        let args = crate::cli::AddArgs {
            config: Some(path.clone()),
            add_pipe: Some(id),
            yes: true,
            ..Default::default()
        };
        let bytes = serde_json::to_vec(&serde_json::json!({
            "side": "Client", "control_addr": "relay.example.com:2333", "noise": "None",
            "entries": [
                {"name":"ssh", "address":"127.0.0.1:22", "udp":false, "token":"a;b:c \"d\""},
                {"name":"game", "address":"127.0.0.1:7777", "udp":true, "token":"other"}
            ]
        }))
        .unwrap();
        let (sent, saved) = tokio::join!(
            send_add_plan(&mut pipe, std::process::id(), &bytes),
            crate::config_edit::run_add(&args)
        );
        sent.unwrap();
        saved.unwrap();
        let config: crate::Config =
            toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        let client = config.client.unwrap();
        assert_eq!(client.remote_addr, "relay.example.com:2333");
        assert_eq!(
            client.services["ssh"].token.as_deref().unwrap(),
            "a;b:c \"d\""
        );
        assert_eq!(
            client.services["game"].service_type,
            crate::config::ServiceType::Udp
        );
    }

    #[tokio::test]
    async fn add_pipe_refuses_an_unexpected_reader_before_sending_credentials() {
        let id = rand::random();
        let mut pipe = create_add_pipe(id).unwrap();
        let mut reader = tokio::net::windows::named_pipe::ClientOptions::new()
            .write(false)
            .open(add_pipe_name(id))
            .unwrap();
        let result = send_add_plan(&mut pipe, std::process::id() + 1, b"secret").await;
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("unexpected process"));
        drop(pipe);
        let mut buf = [0; 8];
        assert_eq!(reader.read(&mut buf).await.unwrap_or(0), 0);
    }

    /// Regression probe for the hardened service account: a service running
    /// as LocalService with a write-restricted per-service SID
    /// (`sc sidtype restricted`) must still be able to create the runtime
    /// status pipe AND its follow-up instances. Simulates the SCM token
    /// shape: Authenticated Users disabled (LocalService is not a member)
    /// plus a service SID as a restricted SID, impersonated on this thread.
    /// The second-instance creation is access-checked against the existing
    /// pipe object, which is why the pipe DACL must include the creator.
    #[test]
    fn restricted_service_token_can_create_status_pipe() {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW;
        use windows_sys::Win32::Security::{
            CreateRestrictedToken, DuplicateTokenEx, LookupAccountNameW, RevertToSelf,
            SecurityImpersonation, TokenImpersonation, SID_AND_ATTRIBUTES, SID_NAME_USE,
            TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_QUERY, WRITE_RESTRICTED,
        };
        use windows_sys::Win32::System::Threading::SetThreadToken;

        // "NT SERVICE\Schedule" (Task Scheduler) exists on every Windows
        // machine, so its per-service SID always resolves.
        let account: Vec<u16> = OsStr::new("NT SERVICE\\Schedule")
            .encode_wide()
            .chain(Some(0))
            .collect();
        let mut sid_buf = [0u8; 256];
        let mut sid_len = sid_buf.len() as u32;
        let mut domain_len = 0u32;
        let mut name_use: SID_NAME_USE = 0;
        let ok = unsafe {
            LookupAccountNameW(
                std::ptr::null(),
                account.as_ptr(),
                sid_buf.as_mut_ptr() as *mut _,
                &mut sid_len,
                std::ptr::null_mut(),
                &mut domain_len,
                &mut name_use,
            )
        };
        if ok == 0 {
            eprintln!("NT SERVICE\\Schedule not resolvable; skipping probe");
            return;
        }
        // S-1-5-11 = Authenticated Users; disabled to simulate LocalService.
        let au_str: Vec<u16> = OsStr::new("S-1-5-11")
            .encode_wide()
            .chain(Some(0))
            .collect();
        let mut au_sid: *mut core::ffi::c_void = std::ptr::null_mut();
        let ok = unsafe { ConvertStringSidToSidW(au_str.as_ptr(), &mut au_sid) };
        if ok == 0 {
            eprintln!("S-1-5-11 not convertible; skipping probe");
            return;
        }

        unsafe {
            let process = GetCurrentProcess();
            let mut token: HANDLE = std::ptr::null_mut();
            assert_ne!(
                OpenProcessToken(process, TOKEN_DUPLICATE | TOKEN_QUERY, &mut token),
                0,
                "OpenProcessToken"
            );
            let mut impersonation: HANDLE = std::ptr::null_mut();
            assert_ne!(
                DuplicateTokenEx(
                    token,
                    TOKEN_IMPERSONATE | TOKEN_QUERY,
                    std::ptr::null(),
                    SecurityImpersonation,
                    TokenImpersonation,
                    &mut impersonation,
                ),
                0,
                "DuplicateTokenEx"
            );
            let disable = SID_AND_ATTRIBUTES {
                Sid: au_sid as *mut _,
                Attributes: 0,
            };
            let restrict = SID_AND_ATTRIBUTES {
                Sid: sid_buf.as_ptr() as *mut _,
                Attributes: 0,
            };
            let mut restricted: HANDLE = std::ptr::null_mut();
            assert_ne!(
                CreateRestrictedToken(
                    impersonation,
                    WRITE_RESTRICTED,
                    1,
                    &disable,
                    0,
                    std::ptr::null(),
                    1,
                    &restrict,
                    &mut restricted,
                ),
                0,
                "CreateRestrictedToken"
            );
            assert_ne!(
                SetThreadToken(std::ptr::null(), restricted),
                0,
                "SetThreadToken"
            );

            // The exact pipe creation the service performs at startup, then
            // the follow-up instance created after the first client connects
            // (access-checked against the existing pipe object — the
            // regression this probe defends).
            let endpoint = crate::runtime_status::endpoint_for_config(&std::env::temp_dir().join(
                format!("rathole-x-restricted-probe-{}.toml", std::process::id()),
            ));
            let first = create_status_pipe(&endpoint, true)
                .expect("a write-restricted service token must be able to create the status pipe");
            let second = create_status_pipe(&endpoint, false);

            RevertToSelf();
            CloseHandle(restricted);
            CloseHandle(impersonation);
            CloseHandle(token);
            LocalFree(au_sid as *mut _);

            drop(first);
            drop(second.expect(
                "a hardened service token must be able to create follow-up pipe instances",
            ));
        }
    }

    /// The upgrade-time repair grants: exactly directory traverse, config
    /// read and log write for the service's virtual account, additively.
    #[test]
    fn service_access_grants_cover_dir_config_and_logs() {
        let config = Path::new(r"C:\ProgramData\rathole-x\demo.toml");
        let cmds = service_access_grant_args("rathole-x-client-demo", config);
        let render = |cmd: &[OsString]| {
            cmd.iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(cmds.len(), 3);
        assert_eq!(
            render(&cmds[0]),
            r"C:\ProgramData\rathole-x /grant NT SERVICE\rathole-x-client-demo:(OI)(CI)RX"
        );
        assert_eq!(
            render(&cmds[1]),
            r"C:\ProgramData\rathole-x\demo.toml /grant NT SERVICE\rathole-x-client-demo:(R)"
        );
        assert_eq!(
            render(&cmds[2]),
            r"C:\ProgramData\rathole-x\logs /grant NT SERVICE\rathole-x-client-demo:(OI)(CI)M"
        );
    }

    #[test]
    fn binary_copy_skips_same_path_and_copies_elsewhere() {
        let dir = std::env::temp_dir().join("rathole-x-bin-copy");
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.exe");
        let dst = dir.join("dst.exe");
        let _ = std::fs::remove_file(&dst);
        std::fs::write(&src, b"binary-content").unwrap();

        // Same path: no-op, must not error even when the file exists
        ensure_binary_copy(&src, &src).unwrap();

        ensure_binary_copy(&src, &dst).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"binary-content");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn launch_arguments_carry_config_flag() {
        // The --config flag is load-bearing: missing it makes the service
        // exit at startup and the SCM reports error 1053.
        let args = launch_arguments(Path::new(r"C:\dir\svc.toml"));
        assert_eq!(args.len(), 4);
        assert_eq!(args[0].to_str(), Some("service"));
        assert_eq!(args[1].to_str(), Some("run"));
        assert_eq!(args[2].to_str(), Some("--config"));
        assert_eq!(args[3].to_str(), Some(r"C:\dir\svc.toml"));
    }

    #[test]
    fn binary_copy_helper_same_file_noop() {
        let dir = std::env::temp_dir().join("rathole-x-bin-same");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("x.exe");
        std::fs::write(&f, b"x").unwrap();
        ensure_binary_copy(&f, &f).unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn uninstall_bat_written_next_to_binary() {
        let dir = std::env::temp_dir().join("rathole-x-bat");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("rathole-x.exe");
        let config = dir.join("cfg.toml");
        std::fs::write(&exe, b"x").unwrap();
        std::fs::write(&config, b"y").unwrap();

        write_uninstall_bat(
            &exe,
            &config,
            "relay",
            crate::config_edit::ServiceRole::Server,
        );

        let bat = std::fs::read_to_string(dir.join("uninstall-relay.bat")).unwrap();
        assert!(bat.contains("service uninstall --name \"relay\""));
        assert!(bat.contains("--config \"%~dp0cfg.toml\""));
        assert!(bat.contains("rathole-x.exe"));
        assert!(
            bat.contains("rathole-x-server-relay"),
            "SCM name in the bat"
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    fn setup(dir: &Path) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let config = dir.join("config.toml");
        let auth = dir.join("version.toml");
        // write_atomic names its temp file `<stem>.tmp<pid>` (with_extension
        // replaces the `.toml` extension); anything else is a fake name the
        // cleanup must not rely on.
        let tmp = dir.join("config.tmp4242");
        // A name write_atomic never produces: must NOT be matched.
        let decoy = dir.join("config.toml.tmp4242");
        std::fs::write(&config, "x").unwrap();
        std::fs::write(&auth, "y").unwrap();
        std::fs::write(&tmp, "z").unwrap();
        std::fs::write(&decoy, "z").unwrap();
        config
    }

    #[test]
    fn uninstall_cleans_only_its_helper_and_atomic_temps() {
        let dir = std::env::temp_dir().join(format!("rx-uninstall-{:016x}", rand::random::<u64>()));
        let config = setup(&dir);
        let bat = dir.join("uninstall-config.bat");
        std::fs::write(&bat, "@echo off").unwrap();
        std::fs::write(dir.join("config.tmp.notes"), "keep").unwrap();
        remove_service_files(&config, "config", false).unwrap();
        assert!(!bat.exists());
        assert!(!dir.join("config.tmp4242").exists());
        assert!(dir.join("config.tmp.notes").exists());
        assert!(dir.join("config.toml.tmp4242").exists());
        assert!(dir.join("version.toml").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn uninstall_missing_config_still_cleans_auth() {
        let dir = std::env::temp_dir().join("rathole-x-uninstall-missing");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let auth = dir.join("version.toml");
        std::fs::write(&auth, "y").unwrap();
        // Config file gone; only version.toml remains.
        remove_service_files(&dir.join("config.toml"), "config", true).unwrap();
        assert!(!auth.exists(), "version.toml removed with the last service");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn binary_copy_same_file_via_alias_is_noop() {
        let dir = std::env::temp_dir().join("rathole-x-bin-alias");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("x.exe");
        std::fs::write(&f, b"x").unwrap();

        // Same file spelled with a `.` component: must be recognized as
        // identical (canonicalized comparison) and left untouched.
        let alias = dir.join(".").join("x.exe");
        ensure_binary_copy(&alias, &f).unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"x");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn native_tool_text_decodes_gbk_without_corrupting_utf8() {
        let gbk = b"\xd2\xd1\xb4\xa6\xc0\xed\xb5\xc4\xce\xc4\xbc\xfe: C:\\test.toml";
        assert_eq!(console_text(gbk, 936), r"已处理的文件: C:\test.toml");
        let utf8 = "已处理的文件: C:\\目录\\test.toml";
        assert_eq!(console_text(utf8.as_bytes(), 936), utf8);
    }

    #[tokio::test]
    async fn guided_remove_relay_pins_the_selected_forward_and_rejects_a_changed_endpoint() {
        use crate::cli::{AddArgs, Cli, Commands, ConfigCmd};
        use crate::config_edit::{list_services, run_add, run_remove};
        use clap::Parser;

        let dir = std::env::temp_dir().join(format!("rx remove {:032x}", rand::random::<u128>()));
        let path = dir.join("relay.toml");
        let name = "--color=never";
        let args = AddArgs {
            config: Some(path.clone()),
            server_specs: vec![
                format!("name:{name};bind:127.0.0.1:2222;token:private"),
                "name:keep;bind:127.0.0.1:8080;token:other".into(),
            ],
            json: true,
            ..Default::default()
        };
        run_add(&args).await.unwrap();
        let before = std::fs::read(&path).unwrap();
        let forward = |endpoint| {
            let command = remove_command(&path, name, endpoint);
            let cli = Cli::try_parse_from(
                std::iter::once(OsString::from("rathole-x")).chain(strip_relay_flags(&command)),
            )
            .unwrap();
            let Some(Commands::Config {
                cmd: ConfigCmd::Remove(r),
            }) = cli.command
            else {
                panic!("expected a noninteractive removal");
            };
            assert!(r.yes && !r.json);
            run_remove(&r, r.config.as_deref().unwrap())
        };
        assert!(forward("[server] udp · bind_addr 127.0.0.1:2222").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let removed = forward("[server] tcp · bind_addr 127.0.0.1:2222").unwrap();
        assert_eq!(removed["removed"], name);
        let remaining = list_services(&path).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].name, "keep");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn relay_replaces_color_but_keeps_positional_data() {
        for args in [
            vec!["--color", "auto", "config", "remove", "--", "--color=never"],
            vec!["config", "remove", "--color=always", "--", "--color=never"],
        ] {
            let args: Vec<_> = args.into_iter().map(OsString::from).collect();
            assert_eq!(
                strip_relay_flags(&args),
                ["config", "remove", "--", "--color=never"]
            );
        }
    }

    #[test]
    fn strip_relay_flags_removes_stale_values() {
        let args: Vec<OsString> = [
            "service",
            "uninstall",
            "--elevated-log",
            r"C:\t\old.log",
            "--confirmed",
            "--yes",
        ]
        .iter()
        .map(OsString::from)
        .collect();
        let stripped = strip_relay_flags(&args);
        let plain: Vec<String> = stripped
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(plain, ["service", "uninstall", "--yes"]);

        // A trailing flag without a value is dropped too.
        let args: Vec<OsString> = ["status", "--elevated-log"]
            .iter()
            .map(OsString::from)
            .collect();
        assert_eq!(strip_relay_flags(&args).len(), 1);

        // No relay flag: unchanged.
        let args: Vec<OsString> = ["status", "--json"].iter().map(OsString::from).collect();
        assert_eq!(strip_relay_flags(&args).len(), 2);
    }

    /// Concatenate one icacls invocation's arguments (after the target
    /// path) into a single string for exact-match assertions.
    fn cmd_string(cmd: &[OsString]) -> String {
        cmd.iter()
            .skip(1)
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn replace_file_first_write_falls_back_to_rename() {
        let dir = std::env::temp_dir().join("rathole-x-replace-first");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("cfg.toml");
        let tmp = dir.join("cfg.toml.tmp1");
        std::fs::write(&tmp, "v1").unwrap();

        replace_file_preserving_security(&tmp, &target).unwrap();

        assert_eq!(std::fs::read_to_string(&target).unwrap(), "v1");
        assert!(!tmp.exists(), "first-write fallback consumes the temp file");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn replace_file_preserves_security_descriptor() {
        // Audit lesson: string-level unit tests cannot validate external
        // semantics. This test performs a REAL icacls lockdown, a REAL
        // replacement and compares the ACL text before and after — exactly
        // the semantics `write_atomic` depends on.
        let dir = std::env::temp_dir().join("rathole-x-replace-acl");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("cfg.toml");
        std::fs::write(&target, "v1").unwrap();

        // Install-time lockdown shape for the config DACL under
        // --allow-user-config: inheritance off, Administrators full,
        // SYSTEM read, Users read+modify — the exact scenario the preserved
        // descriptor must survive (an un-elevated user CLI writes the
        // config; the watcher service keeps reading it as SYSTEM).
        // (The /setowner step of the real lockdown is skipped: setting the
        // owner to Administrators needs an elevated token; the preserved
        // DACL is what makes this test's comparison meaningful.)
        for args in [vec![
            "/inheritance:r",
            "/grant",
            "*S-1-5-32-544:F",
            "/grant",
            "*S-1-5-18:R",
            "/grant",
            "*S-1-5-32-545:R",
            "/grant",
            "*S-1-5-32-545:M",
        ]] {
            let mut cmd = std::process::Command::new("icacls");
            cmd.arg(&target);
            for a in args {
                cmd.arg(a);
            }
            let st = cmd.status().unwrap();
            assert!(
                st.success(),
                "icacls {:?} failed with {} — this test requires a writable DACL on its own file",
                target,
                st
            );
        }

        let acl_text = |p: &Path| -> String {
            let out = std::process::Command::new("icacls")
                .arg(p)
                .output()
                .expect("failed to run icacls");
            assert!(out.status.success(), "icacls {:?} listing failed", p);
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let before = acl_text(&target);
        assert!(
            !before.contains("(I)"),
            "lockdown must drop inherited ACEs so the comparison is meaningful"
        );

        // The swap a config write performs.
        let tmp = dir.join("cfg.toml.tmp1");
        std::fs::write(&tmp, "v2").unwrap();
        replace_file_preserving_security(&tmp, &target).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "v2");
        assert!(!tmp.exists());

        // The security descriptor (DACL and owner) must be byte-identical
        // to what the lockdown installed.
        let after = acl_text(&target);
        assert_eq!(
            before, after,
            "replacement must keep the target's security descriptor"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn retained_configs_do_not_contribute_sids_or_own_shared_files() {
        use crate::config_edit::{ensure_role_config, uninstalled_configs, ServiceRole};
        let dir = std::env::temp_dir().join(format!("rx-acl-{:016x}", rand::random::<u64>()));
        let old = dir.join("default.toml");
        let config = dir.join("my_thinkpad.toml");
        let exe = dir.join("rathole-x.exe");
        ensure_role_config(&old, ServiceRole::Client).unwrap();
        ensure_role_config(&config, ServiceRole::Client).unwrap();
        let old_bytes = std::fs::read(&old).unwrap();
        let owner = "rathole-x-client-my_thinkpad";
        // A valid retained TOML is not a permission principal. A registered
        // neighbor still needs the binary even if its config went missing.
        let peers = [InstalledService {
            name: "relay".into(),
            role: ServiceRole::Server,
            config: dir.join("relay.toml"),
            executable: exe.clone(),
        }];
        let names = managed_service_names(&peers, &dir, owner);
        let cmds =
            lockdown_icacls_args(&dir, &exe, &config, &dir.join("logs"), &names, owner, false);
        for cmd in &cmds {
            assert!(!cmd_string(cmd).contains("rathole-x-client-default"));
        }
        assert!(cmd_string(&cmds[3]).contains("rathole-x-server-relay"));
        assert!(cmd_string(&cmds[3]).contains(owner));
        assert!(cmd_string(&cmds[5]).contains(owner));
        assert!(!cmd_string(&cmds[5]).contains("rathole-x-server-relay"));
        let marker = dir.join("version.toml");
        crate::config_edit::write_atomic(
            &marker,
            "version = 0\n",
            crate::config_edit::WriteMode::Replace,
        )
        .unwrap();
        std::fs::remove_file(&config).unwrap();
        remove_service_files(&config, "my_thinkpad", false).unwrap();
        assert!(!config.exists());
        assert!(marker.exists());
        remove_service_files(&peers[0].config, "relay", true).unwrap();
        assert!(!marker.exists());
        assert_eq!(std::fs::read(&old).unwrap(), old_bytes);
        assert_eq!(
            uninstalled_configs(&dir, &[]).unwrap(),
            [("default".into(), ServiceRole::Client)]
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn lockdown_args_restrict_dir_exe_and_config() {
        let dir = Path::new(r"C:\cfg");
        let exe = Path::new(r"C:\cfg\rathole-x.exe");
        let config = Path::new(r"C:\cfg\config.toml");
        let logs = Path::new(r"C:\cfg\logs");
        let services = vec!["rathole-x-server-default".to_owned()];
        let cmds = lockdown_icacls_args(dir, exe, config, logs, &services, &services[0], false);

        // Two invocations per path: /setowner, then one ATOMIC
        // /inheritance:r + grants (no /reset — see path_lockdown_args).
        assert_eq!(cmds.len(), 8);
        // Ownership is taken first so the pre-creation owner cannot
        // rewrite the new DACL.
        assert_eq!(cmds[0][0].as_os_str(), dir.as_os_str());
        assert_eq!(cmd_string(&cmds[0]), "/setowner *S-1-5-32-544");
        assert_eq!(cmds[1][0].as_os_str(), dir.as_os_str());
        assert_eq!(
            cmd_string(&cmds[1]),
            "/inheritance:r /grant *S-1-5-32-544:(OI)(CI)F /grant *S-1-5-18:(OI)(CI)F /grant *S-1-5-32-545:(OI)(CI)R /grant NT SERVICE\\rathole-x-server-default:(OI)(CI)RX"
        );
        assert_eq!(cmds[2][0].as_os_str(), exe.as_os_str());
        assert_eq!(cmd_string(&cmds[2]), "/setowner *S-1-5-32-544");
        assert_eq!(cmds[3][0].as_os_str(), exe.as_os_str());
        assert_eq!(
            cmd_string(&cmds[3]),
            "/inheritance:r /grant *S-1-5-32-544:F /grant *S-1-5-18:F /grant NT SERVICE\\rathole-x-server-default:(RX)"
        );
        assert_eq!(cmds[4][0].as_os_str(), config.as_os_str());
        assert_eq!(cmd_string(&cmds[4]), "/setowner *S-1-5-32-544");
        // Config: read-only `status` works without UAC; SYSTEM and the
        // service SID only need read, and only Administrators edit by default.
        assert_eq!(
            cmd_string(&cmds[5]),
            "/inheritance:r /grant:r *S-1-5-32-544:F /grant:r *S-1-5-18:R /grant:r *S-1-5-32-545:R /grant:r NT SERVICE\\rathole-x-server-default:(R)"
        );
        assert_eq!(cmds[6][0].as_os_str(), logs.as_os_str());
        assert_eq!(cmd_string(&cmds[6]), "/setowner *S-1-5-32-544");
        // Logs: the only writable location, scoped to the service SID.
        assert_eq!(
            cmd_string(&cmds[7]),
            "/inheritance:r /grant *S-1-5-32-544:(OI)(CI)F /grant *S-1-5-18:(OI)(CI)F /grant NT SERVICE\\rathole-x-server-default:(OI)(CI)M"
        );
        for cmd in [&cmds[2], &cmds[3], &cmds[4], &cmds[5]] {
            let s = cmd_string(cmd);
            assert!(
                !s.contains("S-1-5-32-545:W") && !s.contains("S-1-5-32-545:M"),
                "no Users write grants without --allow-user-config: {}",
                s
            );
        }
        assert!(
            !cmd_string(&cmds[3]).contains("S-1-5-32-545"),
            "the installed binary is never user-readable/writable"
        );
    }

    #[test]
    fn lockdown_args_allow_user_config_grants_write_only() {
        let dir = Path::new(r"C:\cfg");
        let exe = Path::new(r"C:\cfg\rathole-x.exe");
        let config = Path::new(r"C:\cfg\config.toml");
        let logs = Path::new(r"C:\cfg\logs");
        let services = vec!["rathole-x-server-default".to_owned()];
        let cmds = lockdown_icacls_args(dir, exe, config, logs, &services, &services[0], true);

        assert_eq!(cmds.len(), 8);
        // Directory: grants are inheritable so the DACL rewrite propagates
        // as valid child ACEs instead of stripping the children to an
        // empty DACL; Users may read and create files (atomic write + rename)...
        assert_eq!(
            cmd_string(&cmds[1]),
            "/inheritance:r /grant *S-1-5-32-544:(OI)(CI)F /grant *S-1-5-18:(OI)(CI)F /grant *S-1-5-32-545:(OI)(CI)R /grant NT SERVICE\\rathole-x-server-default:(OI)(CI)RX /grant *S-1-5-32-545:WD"
        );
        // ...the binary is never user-writable (privilege escalation)...
        assert_eq!(
            cmd_string(&cmds[3]),
            "/inheritance:r /grant *S-1-5-32-544:F /grant *S-1-5-18:F /grant NT SERVICE\\rathole-x-server-default:(RX)"
        );
        // ...and the config gets Users read+modify.
        assert_eq!(
            cmd_string(&cmds[5]),
            "/inheritance:r /grant:r *S-1-5-32-544:F /grant:r *S-1-5-18:R /grant:r *S-1-5-32-545:M /grant:r NT SERVICE\\rathole-x-server-default:(R)"
        );
    }
    #[tokio::test]
    async fn runtime_status_pipe_round_trip_and_missing_endpoint() {
        let dir = std::env::temp_dir().join(format!(
            "rathole-x-status-pipe-{}-{}",
            std::process::id(),
            rand::random::<u64>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("service.toml");
        std::fs::write(&config, "[client]\nremote_addr = \"127.0.0.1:1\"\n").unwrap();
        assert!(query_runtime_status(&config).is_err());

        let registry =
            crate::runtime_status::client_registry("127.0.0.1:2333", ["demo".to_owned()]);
        let (shutdown_tx, shutdown_rx) = broadcast::channel(1);
        spawn_runtime_status_server(config.clone(), registry, shutdown_rx).unwrap();
        let queried_config = config.clone();
        let snapshot = tokio::task::spawn_blocking(move || query_runtime_status(&queried_config))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(snapshot.services.len(), 1);
        let _ = shutdown_tx.send(true);
        std::fs::remove_dir_all(&dir).ok();
    }
}
