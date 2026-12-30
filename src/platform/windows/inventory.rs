//! Discover installed services from SCM registrations, not from config files.

use std::ffi::OsString;
use std::io;
use std::mem::{size_of, size_of_val, MaybeUninit};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::{ptr, slice};

use anyhow::{Context, Result};
use windows_service::service::ServiceAccess;
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::Error as ServiceError;
use windows_sys::Win32::Foundation::{
    LocalFree, ERROR_MORE_DATA, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_MARKED_FOR_DELETE,
};
use windows_sys::Win32::Globalization::lstrlenW;
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, EnumServicesStatusW, OpenSCManagerW, ENUM_SERVICE_STATUSW, SC_HANDLE,
    SC_MANAGER_ENUMERATE_SERVICE, SERVICE_STATE_ALL, SERVICE_WIN32_OWN_PROCESS,
};
use windows_sys::Win32::UI::Shell::CommandLineToArgvW;

use crate::platform::{parse_service_name, InstalledService};

// windows-service doesn't expose the manager handle for native enumeration.
struct EnumerationHandle(SC_HANDLE);

impl Drop for EnumerationHandle {
    fn drop(&mut self) {
        // SAFETY: this owns the successful OpenSCManagerW result.
        unsafe { CloseServiceHandle(self.0) };
    }
}

pub(crate) fn installed_services() -> Result<Vec<InstalledService>> {
    // SAFETY: null machine/database select the local active SCM database.
    let handle = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_ENUMERATE_SERVICE) };
    if handle.is_null() {
        return Err(io::Error::last_os_error()).context("failed to open SCM for enumeration");
    }
    let enumeration = EnumerationHandle(handle);
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .context("failed to connect to SCM for service queries")?;

    // SCM packs records followed by their strings into the same page. Use
    // record alignment, and only read the initialized records on each call.
    const PAGE_RECORDS: usize = 64 * 1024 / size_of::<ENUM_SERVICE_STATUSW>();
    let mut page = vec![MaybeUninit::<ENUM_SERVICE_STATUSW>::uninit(); PAGE_RECORDS];
    let mut services = Vec::new();
    let mut resume = 0;
    loop {
        let previous = resume;
        let mut needed = 0;
        let mut count = 0;
        // SAFETY: the handle lives through the call and the size describes
        // the entire writable, aligned page in bytes.
        let complete = unsafe {
            EnumServicesStatusW(
                enumeration.0,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_STATE_ALL,
                page.as_mut_ptr().cast(),
                size_of_val(page.as_slice()) as u32,
                &mut needed,
                &mut count,
                &mut resume,
            )
        } != 0;
        if !complete {
            let error = io::Error::last_os_error();
            // ERROR_MORE_DATA still delivers a page; resume at the next entry.
            if error.raw_os_error() != Some(ERROR_MORE_DATA as i32)
                || resume == 0
                || resume == previous
            {
                return Err(error).context("failed to enumerate SCM services");
            }
        }

        for entry in &page[..count as usize] {
            // SAFETY: SCM initialized these entries and their nul-terminated
            // names remain in the page until the next enumeration call.
            let key = unsafe { wide(entry.assume_init_ref().lpServiceName) };
            // Avoid allocating a String for every unrelated Windows service.
            const PREFIX: &str = "rathole-x-";
            if !key
                .iter()
                .copied()
                .take(PREFIX.len())
                .eq(PREFIX.encode_utf16())
            {
                continue;
            }
            let Ok(key) = String::from_utf16(key) else {
                continue;
            };
            if let Some(service) = registration(&manager, &key)? {
                services.push(service);
            }
        }
        if complete {
            return Ok(services);
        }
    }
}

fn registration(manager: &ServiceManager, key: &str) -> Result<Option<InstalledService>> {
    let Some((name, role)) = parse_service_name(key) else {
        return Ok(None);
    };
    let registered = match manager
        .open_service(key, ServiceAccess::QUERY_CONFIG)
        .and_then(|service| service.query_config())
    {
        Ok(config) => config,
        // A concurrent uninstall can remove the service after enumeration.
        Err(ServiceError::Winapi(error))
            if matches!(
                error.raw_os_error().map(|code| code as u32),
                Some(ERROR_SERVICE_DOES_NOT_EXIST | ERROR_SERVICE_MARKED_FOR_DELETE)
            ) =>
        {
            return Ok(None)
        }
        Err(error) => {
            return Err(error).with_context(|| format!("failed to query SCM service '{key}'"))
        }
    };
    let Some((executable, config)) = launch_paths(&registered.executable_path)
        .with_context(|| format!("failed to parse launch command for SCM service '{key}'"))?
    else {
        return Ok(None);
    };
    Ok(Some(InstalledService {
        name: name.to_owned(),
        role,
        config,
        executable,
    }))
}

/// SAFETY: `text` must point to a nul-terminated UTF-16 string valid for `'a`.
unsafe fn wide<'a>(text: *const u16) -> &'a [u16] {
    unsafe { slice::from_raw_parts(text, lstrlenW(text) as usize) }
}

/// `query_config` returns the entire command line in `executable_path`.
/// Match only the service entry point generated by `install`, never a
/// `--config` embedded in another program's arguments or a relative path.
fn launch_paths(command: &Path) -> Result<Option<(PathBuf, PathBuf)>> {
    let command = super::to_wide(command.as_os_str());
    let mut argc = 0;
    // SAFETY: command is nul-terminated and argc is writable.
    let argv = unsafe { CommandLineToArgvW(command.as_ptr(), &mut argc) };
    if argv.is_null() {
        return Err(io::Error::last_os_error()).context("CommandLineToArgvW failed");
    }
    // SAFETY: argv owns argc nul-terminated strings in one allocation. Copy
    // the paths losslessly before releasing the allocation on either match.
    let paths = unsafe {
        let args = slice::from_raw_parts(argv, argc as usize);
        let paths = match args {
            [exe, service, run, flag, config]
                if wide(*service).iter().copied().eq("service".encode_utf16())
                    && wide(*run).iter().copied().eq("run".encode_utf16())
                    && wide(*flag).iter().copied().eq("--config".encode_utf16()) =>
            {
                Some((
                    PathBuf::from(OsString::from_wide(wide(*exe))),
                    PathBuf::from(OsString::from_wide(wide(*config))),
                ))
            }
            _ => None,
        };
        LocalFree(argv.cast());
        paths
    };
    // Install copies the binary alongside its config. Never let an unrelated
    // binary elsewhere become a target for upgrade or uninstall.
    Ok(paths.filter(|(exe, config)| {
        exe.is_absolute()
            && config.is_absolute()
            && exe
                .parent()
                .zip(config.parent())
                .is_some_and(|(a, b)| crate::platform::same_path(a, b))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_registered_paths_without_opening_files() {
        let command = Path::new(
            r#""C:\Program Files\隧道\rathole-x.exe" service run --config "C:\Program Files\隧道\家里.toml""#,
        );
        assert_eq!(
            launch_paths(command).unwrap(),
            Some((
                PathBuf::from(r"C:\Program Files\隧道\rathole-x.exe"),
                PathBuf::from(r"C:\Program Files\隧道\家里.toml"),
            ))
        );
        let command =
            Path::new(r"C:\tools\rathole-x.exe service run --config C:\TOOLS\default.toml");
        assert_eq!(
            launch_paths(command).unwrap(),
            Some((
                PathBuf::from(r"C:\tools\rathole-x.exe"),
                PathBuf::from(r"C:\TOOLS\default.toml"),
            ))
        );
    }

    #[test]
    fn ignores_other_launches_and_ambiguous_paths() {
        for command in [
            r"C:\tools\other.exe run --config C:\tools\home.toml",
            r"C:\tools\other.exe service start --config C:\tools\home.toml",
            r"C:\tools\rathole-x.exe service run --config",
            r"C:\tools\rathole-x.exe service run --config C:\tools\home.toml --extra",
            r"C:\tools\rathole-x.exe service run --config C:\data\home.toml",
            r"C:\tools\rathole-x.exe service run --config D:\tools\home.toml",
            r"C:\tools\rathole-x.exe service run --config home.toml",
            r"C:\tools\rathole-x.exe service run --config C:home.toml",
            r"rathole-x.exe service run --config C:\data\home.toml",
        ] {
            assert_eq!(launch_paths(Path::new(command)).unwrap(), None, "{command}");
        }
    }
}
