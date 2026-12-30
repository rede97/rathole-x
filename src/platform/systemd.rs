//! systemd backend for the Linux service integration.
//!
//! Compiled only on Linux and reachable through the `linux` facade, which
//! detects the init system. Mirrors the Windows SCM flows: units live in
//! /etc/systemd/system, enable/start go through systemctl. systemctl is
//! driven via `std::process::Command`; no D-Bus dependency.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{anyhow, bail, Context, Result};
use tracing::warn;

use crate::config_edit::ServiceRole;
use crate::platform::InstalledService;

/// Directory holding the generated unit files.
const UNIT_DIR: &str = "/etc/systemd/system";

// ---------------------------------------------------------------------------
// Unit helpers
// ---------------------------------------------------------------------------

/// The systemd unit name of an installed rathole-x service.
pub(crate) fn unit_name(role: ServiceRole, name: &str) -> String {
    format!("rathole-x-{}-{}.service", role.key(), name)
}

fn unit_path(unit: &str) -> PathBuf {
    Path::new(UNIT_DIR).join(unit)
}

/// Run `systemctl <args>`, passing stderr through verbatim on failure.
fn run_systemctl(args: &[&str]) -> Result<()> {
    let output = Command::new("systemctl")
        .args(args)
        .output()
        .with_context(|| format!("failed to run `systemctl {}`", args.join(" ")))?;
    if !output.status.success() {
        bail!(
            "`systemctl {}` failed:\n{}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

/// Best-effort systemctl: reports success instead of failing.
fn try_systemctl(args: &[&str]) -> bool {
    Command::new("systemctl")
        .args(args)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Embed a path in an ExecStart line, quoting it when needed. Paths that
/// cannot be quoted safely are rejected instead of writing a broken unit.
fn exec_path_arg(path: &Path) -> Result<String> {
    let s = path
        .to_str()
        .ok_or_else(|| anyhow!("path {} is not valid UTF-8", path.display()))?;
    if s.contains('"') || s.contains('\\') {
        bail!("cannot embed path `{s}` in a systemd unit; move the file to a path without quotes or backslashes");
    }
    if s.chars().any(char::is_whitespace) {
        Ok(format!("\"{}\"", s))
    } else {
        Ok(s.to_owned())
    }
}

/// Render the unit file contents. The daemon gets only the identity and
/// capability it needs: configuration reads and optional binding below 1024.
fn render_unit(exe: &Path, config: &Path) -> Result<String> {
    Ok(format!(
        "[Unit]\n\
         Description=rathole-x reverse proxy service (single role)\n\
         After=network-online.target\n\
         Wants=network-online.target\n\
         \n\
         [Service]\n\
         Type=simple\n\
         User={user}\n\
         Group={group}\n\
         ExecStart={exe} run --config {config}\n\
         Restart=on-failure\n\
         RestartSec=3\n\
         LimitNOFILE=1048576\n\
         NoNewPrivileges=true\n\
         CapabilityBoundingSet=CAP_NET_BIND_SERVICE\n\
         AmbientCapabilities=CAP_NET_BIND_SERVICE\n\
         PrivateTmp=true\n\
         ProtectHome=true\n\
         ProtectSystem=strict\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        user = super::SERVICE_ACCOUNT,
        group = super::SERVICE_GROUP,
        exe = exec_path_arg(exe)?,
        config = exec_path_arg(config)?,
    ))
}

fn registered_config(unit: &str) -> Option<&Path> {
    let arg = unit
        .lines()
        .find_map(|line| line.strip_prefix("ExecStart="))?
        .strip_prefix(super::INSTALLED_BINARY)?
        .strip_prefix(" run --config ")?;
    super::registered_config_path(arg, '"')
}

pub(super) fn installed_services() -> Result<Vec<InstalledService>> {
    super::read_registrations(UNIT_DIR, ".service", registered_config)
}

// ---------------------------------------------------------------------------
// CLI flows
// ---------------------------------------------------------------------------

/// CLI flow for `service install`: write a restricted unit and start it.
pub(crate) fn install_service(role: ServiceRole, name: &str, config_path: &Path) -> Result<()> {
    let unit = unit_name(role, name);
    super::print_install_plan(role, name, &unit, config_path, "enabled (boot)");

    if unit_path(&unit).exists() {
        bail!("service '{unit}' already exists; run `rathole-x service uninstall --yes --name {name}` first");
    }

    let exe = super::prepare_install(config_path)?;
    let content = render_unit(&exe, config_path)?;
    let upath = unit_path(&unit);
    std::fs::write(&upath, content)
        .with_context(|| format!("failed to write unit file {}", upath.display()))?;

    run_systemctl(&["daemon-reload"])?;
    run_systemctl(&["enable", "--now", unit.as_str()])?;

    super::print_installed(&unit, name);
    Ok(())
}

pub(crate) fn uninstall_service(service: &InstalledService) -> Result<()> {
    let unit = unit_name(service.role, &service.name);
    // Best-effort: a failed/inactive unit must not block removal.
    let _ = try_systemctl(&["disable", "--now", unit.as_str()]);
    let upath = unit_path(&unit);
    std::fs::remove_file(&upath)
        .with_context(|| format!("failed to remove unit file {}", upath.display()))?;
    run_systemctl(&["daemon-reload"])
}

pub(crate) fn control_one(action: &str, service: &InstalledService) -> Result<()> {
    let unit = unit_name(service.role, &service.name);
    run_systemctl(&[action, unit.as_str()])
        .with_context(|| format!("failed to {action} service '{unit}'"))
}

/// `rathole-x upgrade`: stop every unit, replace the protected deployed
/// binary, rewrite each unit to that path, then start everything again.
pub(crate) fn upgrade_binary() -> Result<()> {
    let services = crate::config_edit::list_installed_services()?;
    if services.is_empty() {
        if !crate::is_json_mode() {
            ui_println!(Warning, "No installed services; nothing to upgrade.");
        }
        return Ok(());
    }
    super::ensure_root()?;

    for service in &services {
        let unit = unit_name(service.role, &service.name);
        if !try_systemctl(&["stop", unit.as_str()]) {
            warn!("failed to stop '{}'", unit);
        }
    }

    let installed = super::deploy_binary()?;
    for service in &services {
        let unit = unit_name(service.role, &service.name);
        let upath = unit_path(&unit);
        if !upath.exists() {
            warn!("skipping missing unit '{}'", upath.display());
            continue;
        }
        let content = render_unit(&installed, &service.config)?;
        std::fs::write(&upath, content)
            .with_context(|| format!("failed to rewrite unit file {}", upath.display()))?;
    }
    run_systemctl(&["daemon-reload"])?;

    let started = start_units_best_effort(&services);
    if !crate::is_json_mode() {
        ui_println!(
            Success,
            "Updated {} and restarted {} service(s).",
            installed.display(),
            started
        );
    }
    Ok(())
}

/// Start every listed unit, logging failures without stopping. Returns the
/// number of units successfully started.
fn start_units_best_effort(services: &[InstalledService]) -> usize {
    let mut started = 0usize;
    for service in services {
        let unit = unit_name(service.role, &service.name);
        if try_systemctl(&["start", unit.as_str()]) {
            started += 1;
        } else {
            warn!("failed to start '{}'", unit);
        }
    }
    started
}

// ---------------------------------------------------------------------------
// Status queries
// ---------------------------------------------------------------------------

/// Query one installed service's systemd state. Only units installed by
/// `service install` (unit file under /etc/systemd/system) are reported;
/// anything else renders as "not installed".
pub(crate) fn query_named_service(role: &str, name: &str) -> Option<(String, Option<u32>)> {
    let unit = format!("rathole-x-{}-{}.service", role, name);
    if !unit_path(&unit).exists() {
        return None;
    }
    query_systemd_unit(&unit)
}

/// Query the systemd state of an installed unit via systemctl. `is-active`
/// needs no root, so plain `status` works for normal users.
fn query_systemd_unit(unit: &str) -> Option<(String, Option<u32>)> {
    let out = Command::new("systemctl")
        .arg("is-active")
        .arg(unit)
        .output()
        .ok()?;
    let state = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if state.is_empty() {
        return None;
    }
    let mapped = match state.as_str() {
        "active" => "Running",
        "inactive" => "Stopped",
        "failed" => "Failed",
        other => other,
    };
    let pid = Command::new("systemctl")
        .args(["show", "-p", "MainPID", "--value", unit])
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<u32>()
                .ok()
        })
        .filter(|p| *p != 0);
    Some((mapped.to_owned(), pid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_name_matches_plan() {
        assert_eq!(
            unit_name(ServiceRole::Server, "default"),
            "rathole-x-server-default.service"
        );
        assert_eq!(
            unit_name(ServiceRole::Client, "vm_ros_test"),
            "rathole-x-client-vm_ros_test.service"
        );
        assert_eq!(
            unit_path("rathole-x-server-default.service"),
            Path::new("/etc/systemd/system/rathole-x-server-default.service")
        );
    }

    #[test]
    fn generated_unit_executes_only_the_deployed_binary() {
        let deployed = super::super::installed_binary_path();
        let content = render_unit(&deployed, Path::new("/etc/rathole-x/default.toml")).unwrap();

        assert!(content.contains(&format!(
            "ExecStart={} run --config /etc/rathole-x/default.toml\n",
            deployed.display()
        )));
        assert!(content.contains("Type=simple\n"));
        assert!(content.contains("User=rathole-x\n"));
        assert!(content.contains("Group=rathole-x\n"));
        assert!(content.contains("NoNewPrivileges=true\n"));
        assert!(content.contains("CapabilityBoundingSet=CAP_NET_BIND_SERVICE\n"));
        assert!(content.contains("AmbientCapabilities=CAP_NET_BIND_SERVICE\n"));
        assert!(content.contains("Restart=on-failure\n"));
        assert!(content.contains("RestartSec=3\n"));
        assert!(content.contains("LimitNOFILE=1048576\n"));
        assert!(content.contains("After=network-online.target\n"));
        assert!(content.contains("Wants=network-online.target\n"));
        assert!(content.contains("WantedBy=multi-user.target\n"));
    }

    #[test]
    fn reads_only_the_absolute_config_in_the_generated_exec_start() {
        let exe = super::super::installed_binary_path();
        for path in [
            "/etc/rathole-x/srv.toml",
            "/opt/custom dir/legacy config.toml",
        ] {
            let config = Path::new(path);
            let unit = render_unit(&exe, config).unwrap();
            assert_eq!(registered_config(&unit), Some(config));
        }
        let relative = render_unit(&exe, Path::new("local.toml")).unwrap();
        assert_eq!(registered_config(&relative), None);
        let unrelated = render_unit(Path::new("/bin/other"), Path::new("/tmp/a.toml")).unwrap();
        assert_eq!(registered_config(&unrelated), None);
    }

    #[test]
    fn render_unit_rejects_unquotable_paths() {
        assert!(render_unit(
            Path::new("/opt/rathole\"x"),
            Path::new("/etc/rathole-x/default.toml"),
        )
        .is_err());
    }
}
