//! Platform-specific service integration.

use std::path::{Path, PathBuf};

use crate::config_edit::ServiceRole;

/// A registration from the system service manager, not a TOML discovered
/// on disk. A stopped service, or one with a missing config, is still installed.
#[derive(Debug, Clone)]
pub(crate) struct InstalledService {
    pub name: String,
    pub role: ServiceRole,
    pub config: PathBuf,
    #[cfg(windows)]
    pub executable: PathBuf,
}

pub(crate) fn same_name(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    a == b || (cfg!(windows) && a.as_os_str().eq_ignore_ascii_case(b.as_os_str()))
}

#[cfg(any(windows, target_os = "linux", test))]
pub(crate) fn parse_service_name(raw: &str) -> Option<(&str, ServiceRole)> {
    let (role, name) = raw.strip_prefix("rathole-x-")?.split_once('-')?;
    let role = match role {
        "client" => ServiceRole::Client,
        "server" => ServiceRole::Server,
        _ => return None,
    };
    crate::config_edit::validate_service_name(name).ok()?;
    Some((name, role))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_keys_preserve_hyphenated_names_but_exclude_unrelated_registrations() {
        assert_eq!(
            parse_service_name("rathole-x-server-home-1"),
            Some(("home-1", ServiceRole::Server))
        );
        assert_eq!(
            parse_service_name("rathole-x-client-my_thinkpad"),
            Some(("my_thinkpad", ServiceRole::Client))
        );
        for key in [
            "rathole-x-client-",
            "rathole-x-server-version",
            "rathole-x-other-foo",
            "rathole-client-home",
            "rathole-x-client-../foo",
        ] {
            assert_eq!(parse_service_name(key), None);
        }
    }
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod openrc;
#[cfg(target_os = "linux")]
mod systemd;
#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(not(any(windows, target_os = "linux")))]
mod other;
#[cfg(not(any(windows, target_os = "linux")))]
pub use other::*;

// Backup copies contain credentials. Do not copy the source permissions:
// installed configs are readable by local users, unlike private backups.
#[cfg(not(windows))]
pub(crate) fn create_backup_dir(path: &Path) -> anyhow::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    Ok(())
}

pub(crate) fn create_backup_file(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.write(true).create_new(true).open(path)
}

#[cfg(not(windows))]
pub(crate) fn open_uninstall_file(
    path: &Path,
    _for_deletion: bool,
) -> std::io::Result<std::fs::File> {
    std::fs::File::open(path)
}

#[cfg(not(windows))]
pub(crate) fn delete_config(path: &Path, verified: &std::fs::File) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let current = std::fs::symlink_metadata(path)?;
        let checked = verified.metadata()?;
        if current.dev() != checked.dev() || current.ino() != checked.ino() {
            return Err(std::io::Error::other("config replaced during uninstall"));
        }
    }
    std::fs::remove_file(path)
}

#[cfg(not(windows))]
pub(crate) fn enable_console_colors(_stdout: bool, _stderr: bool) {}

/// Windows reads key events without echo. On Unix, console restores the
/// prior terminal mode between keys: keep echo off across the entire paste.
pub(crate) fn with_hidden_input<T>(read: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    #[cfg(unix)]
    let _restore = {
        use rustix::termios::{tcgetattr, tcsetattr, OptionalActions, Termios};

        struct Restore(Termios);
        impl Drop for Restore {
            fn drop(&mut self) {
                let _ = tcsetattr(std::io::stdin(), OptionalActions::Now, &self.0);
            }
        }

        let saved = tcgetattr(std::io::stdin())?;
        let mut hidden = saved.clone();
        hidden.make_raw();
        hidden.output_modes = saved.output_modes;
        tcsetattr(std::io::stdin(), OptionalActions::Now, &hidden)?;
        Restore(saved)
    };
    read()
}

#[cfg(not(windows))]
pub(crate) fn elevate_remove_if_needed(
    path: &Path,
    _args: &crate::cli::RemoveArgs,
) -> anyhow::Result<bool> {
    elevate_for_config_if_needed(path)
}

pub(crate) fn require_setup_privileges() -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        anyhow::ensure!(is_elevated(), "run setup as administrator");
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        ensure_root()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    anyhow::bail!("service installation is not supported on this platform")
}

// Only Windows relaunches a hidden writer. Other platforms commit a
// confirmed add in the process that collected it, with its own privileges.
#[cfg(not(windows))]
pub(crate) async fn elevate_add_if_needed(
    _path: &std::path::Path,
    _plan: &impl serde::Serialize,
    _install: Option<(&str, ServiceRole)>,
) -> anyhow::Result<bool> {
    Ok(false)
}

#[cfg(not(windows))]
pub(crate) async fn receive_add_plan<T: serde::de::DeserializeOwned>(
    _id: u128,
) -> anyhow::Result<T> {
    anyhow::bail!("the interactive elevation relay is only available on Windows")
}
