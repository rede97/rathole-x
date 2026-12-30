//! Uninstall is a destructive operation. Confirm once, acquire privileges,
//! then finish every backup before stopping even the first service.
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

use crate::cli::UninstallArgs;
use crate::platform::{self, InstalledService};
use crate::{config_edit, confirm_action};

#[derive(serde::Serialize)]
struct Target<'a> {
    name: &'a str,
    config: &'a Path,
    #[serde(skip)]
    service: Option<&'a InstalledService>,
    backup_path: Option<PathBuf>,
}

impl<'a> Target<'a> {
    fn new(name: &'a str, config: &'a Path, service: Option<&'a InstalledService>) -> Self {
        Self {
            name,
            config,
            service,
            backup_path: None,
        }
    }

    fn backup(&mut self, dir: &Path, created: &mut bool) -> Result<()> {
        let Some(mut source) = open_config(self.config, false)? else {
            return Ok(());
        };
        if !*created {
            platform::create_backup_dir(dir)?;
            *created = true;
        }
        let path = dir.join(format!("{}.toml", self.name));
        let mut file = platform::create_backup_file(&path)?;
        self.backup_path = Some(path);
        let len = source.metadata()?.len();
        if io::copy(&mut source, &mut file)? != len {
            bail!("Config changed during backup");
        }
        file.sync_all()?;
        Ok(())
    }

    fn remove_original(&self) -> Result<()> {
        // Stopping the service can take seconds. Don't delete a new config
        // that appeared or was atomically replaced while we were waiting.
        let Some(mut current) = open_config(self.config, true)? else {
            return Ok(());
        };
        let changed = "Config changed; original not deleted";
        let backup = self.backup_path.as_deref().context(changed)?;
        let mut copy =
            open_config(backup, false)?.context("Backup missing; original not deleted")?;
        if !same_contents(&mut current, &mut copy)? {
            bail!("{changed}");
        }
        platform::delete_config(self.config, &current)?;
        Ok(())
    }
}

fn open_config(path: &Path, for_deletion: bool) -> Result<Option<File>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if !metadata.is_file() {
        bail!("Not a regular config file: {}", path.display());
    }
    Ok(Some(platform::open_uninstall_file(path, for_deletion)?))
}

fn same_contents(a: &mut File, b: &mut File) -> io::Result<bool> {
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let mut original = [0; 8192];
    let mut backup = [0; 8192];
    loop {
        let len = a.read(&mut original)?;
        if len == 0 {
            return Ok(b.read(&mut backup[..1])? == 0);
        }
        b.read_exact(&mut backup[..len])?;
        if original[..len] != backup[..len] {
            return Ok(false);
        }
    }
}

fn backup_all(targets: &mut [Target<'_>], root: &Path) -> Result<()> {
    let dir = root.join(format!(
        "rathole-x-uninstall-{:032x}",
        rand::random::<u128>()
    ));
    let mut created = false;
    let result = targets.iter_mut().try_for_each(|target| {
        target.backup(&dir, &mut created).with_context(|| {
            format!(
                "Cannot back up {} to {}; uninstall aborted, originals untouched",
                target.config.display(),
                dir.display()
            )
        })
    });
    if result.is_err() && created {
        // No original has been touched. Clean up only files we created.
        for path in targets.iter_mut().filter_map(|t| t.backup_path.take()) {
            let _ = fs::remove_file(path);
        }
        let _ = fs::remove_dir(dir);
    }
    result
}

pub(crate) fn run(mut args: UninstallArgs) -> Result<Value> {
    let installed = config_edit::list_installed_services()?;
    if let Some(role) = args.setup_role {
        platform::require_setup_privileges()?;
        let (name, path) = config_edit::service_config_path(args.name.as_deref(), None)?;
        // An old uninstaller must never turn into the CLI's explicit cleanup
        // of an unrelated config left behind under the same name.
        if !installed
            .iter()
            .any(|s| platform::same_name(&s.name, &name))
        {
            return Ok(json!({"backup_path": null}));
        }
        let service = config_edit::select_service(&installed, Some(&name))?;
        if service.role.key() != role.key() || !platform::same_path(&service.config, &path) {
            bail!("the current service does not match this installation; nothing was removed");
        }
        args.json = true; // Suppress console progress on the installer's path stream.
    }
    let single;
    let mut targets: Vec<_> = if args.all {
        installed
            .iter()
            .map(|s| Target::new(&s.name, &s.config, Some(s)))
            .collect()
    } else {
        single = config_edit::uninstall_target(
            &installed,
            args.name.as_deref(),
            args.config.as_deref(),
        )?;
        vec![Target::new(&single.0, &single.1, single.2)]
    };
    let names: Vec<_> = targets.iter().map(|t| t.name).collect();
    let summary = if args.all {
        format!("Uninstall ALL registered services ({}) and the shared binary? Configs will be backed up to the temp directory and the originals deleted.", if names.is_empty() { "none".to_owned() } else { names.join(", ") })
    } else if targets[0].service.is_none() {
        format!("Service not installed. Back up {} to the temp directory and delete the original. Proceed?", targets[0].config.display())
    } else {
        format!(
            "Uninstall '{}', back up {} to the temp directory and delete the original. Proceed?",
            targets[0].name,
            targets[0].config.display()
        )
    };
    confirm_action(args.yes, args.json, "uninstall", &summary)?;
    if targets.is_empty() {
        if !args.json {
            ui_println!(Warning, "No installed services to remove.");
        }
    } else {
        let registered = targets[0].service.is_some();
        if platform::prepare_uninstall(registered, targets[0].config, &args)? {
            // The UAC child has already emitted the result, including its actual temp path.
            return Ok(Value::Null);
        }
        backup_all(&mut targets, &std::path::absolute(std::env::temp_dir())?)?;
        if !args.json {
            for target in &targets {
                match &target.backup_path {
                    Some(path) => {
                        ui_println!(Muted, "Config backup ({}): {}", target.name, path.display())
                    }
                    None => ui_println!(
                        Warning,
                        "Config missing; no backup needed: {}",
                        target.config.display()
                    ),
                }
            }
            if targets.iter().any(|t| t.backup_path.is_some()) {
                ui_println!(
                    Warning,
                    "Temporary files may be cleared. Move the backup to secure storage."
                );
            }
        }
        remove_targets(&targets, &installed, args.all, args.json).with_context(|| {
            let backups = targets
                .iter()
                .filter_map(|t| t.backup_path.as_deref())
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>();
            if backups.is_empty() {
                "Uninstall failed".to_owned()
            } else {
                format!(
                    "Uninstall incomplete. Config backups: {}",
                    backups.join(", ")
                )
            }
        })?;
    }
    if args.all {
        Ok(
            json!({"action":"uninstall", "names":names, "all":true, "backups":targets, "message":"all services uninstalled"}),
        )
    } else {
        Ok(
            json!({"action":"uninstall", "names":names, "backup_path":targets[0].backup_path, "message":"service uninstalled"}),
        )
    }
}

fn remove_targets(
    targets: &[Target<'_>],
    installed: &[InstalledService],
    all: bool,
    json: bool,
) -> Result<()> {
    for (index, target) in targets.iter().enumerate() {
        if let Some(service) = target.service {
            platform::uninstall(service)?;
        }
        target.remove_original().with_context(|| {
            format!(
                "Failed to remove original config {}",
                target.config.display()
            )
        })?;
        // Explicit -c cleanup outside the managed directory must not remove
        // an unrelated version.toml, helper or temp file next to the config.
        if target.service.is_some()
            || target
                .config
                .parent()
                .is_some_and(|dir| platform::same_path(dir, &config_edit::config_dir()))
        {
            let remaining = if all {
                &installed[index + 1..]
            } else {
                installed
            };
            let last = !remaining.iter().any(|s| {
                !platform::same_path(&s.config, target.config)
                    && s.config
                        .parent()
                        .zip(target.config.parent())
                        .is_some_and(|(a, b)| platform::same_path(a, b))
            });
            platform::remove_service_files(target.config, target.name, last)?;
        }
        if !json {
            if target.service.is_some() {
                ui_println!(Success, "Service '{}' uninstalled.", target.name);
            }
            if target.backup_path.is_some() {
                ui_println!(
                    Success,
                    "Original config removed: {}",
                    target.config.display()
                );
            }
        }
    }
    if all {
        platform::remove_shared_binaries(installed)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("rx-uninstall-test-{:032x}", rand::random::<u128>()));
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn batch_backups_are_distinct_and_preserve_exact_bytes_including_invalid_toml() {
        let dir = fixture();
        let a = dir.join("alpha.toml");
        let b = dir.join("beta.toml");
        let missing = dir.join("missing.toml");
        let original = vec![0xff; 20000];
        fs::write(&a, &original).unwrap();
        fs::write(&b, b"# note\r\n[client]\r\n").unwrap();
        let mut targets = [
            Target::new("alpha", &a, None),
            Target::new("beta", &b, None),
            Target::new("missing", &missing, None),
        ];
        backup_all(&mut targets, &dir).unwrap();
        assert!(a.exists() && b.exists());
        let report = serde_json::to_value(&targets).unwrap();
        assert!(report[2]["backup_path"].is_null());
        for t in &targets {
            t.remove_original().unwrap();
        }
        assert!(!a.exists() && !b.exists());
        let first = Path::new(report[0]["backup_path"].as_str().unwrap());
        let second = Path::new(report[1]["backup_path"].as_str().unwrap());
        assert_eq!(fs::read(first).unwrap(), original);
        assert_eq!(fs::read(second).unwrap(), b"# note\r\n[client]\r\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(first).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                fs::metadata(first.parent().unwrap())
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failing_one_backup_aborts_the_batch_without_leaving_partial_copies() {
        let dir = fixture();
        let a = dir.join("alpha.toml");
        let b = dir.join("bad.toml");
        fs::write(&a, b"important").unwrap();
        fs::create_dir(&b).unwrap();
        let mut targets = [Target::new("alpha", &a, None), Target::new("bad", &b, None)];
        let error = backup_all(&mut targets, &dir).unwrap_err();
        assert!(error.to_string().contains("bad.toml"));
        assert_eq!(fs::read(&a).unwrap(), b"important");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn changed_original_or_lost_backup_blocks_deletion() {
        let dir = fixture();
        let path = dir.join("home.toml");
        let mut target = Target::new("home", &path, None);
        let targets = std::slice::from_mut(&mut target);
        backup_all(targets, &dir).unwrap();
        fs::write(&path, b"before").unwrap();
        assert!(targets[0].remove_original().is_err());
        backup_all(targets, &dir).unwrap();
        let copy = targets[0].backup_path.as_ref().unwrap();
        fs::write(&path, b"change").unwrap();
        assert!(targets[0].remove_original().is_err());
        assert_eq!(fs::read(&path).unwrap(), b"change");
        assert_eq!(fs::read(copy).unwrap(), b"before");
        fs::remove_file(copy).unwrap();
        assert!(targets[0].remove_original().is_err());
        assert_eq!(fs::read(&path).unwrap(), b"change");
        fs::remove_dir_all(dir).unwrap();
    }
}
