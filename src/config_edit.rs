//! Comment/format-preserving editing of the rathole-x configuration file,
//! plus the `add`/`remove`/`list` subcommand implementations.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{bail, Context, Result};
use rand::RngCore;
use serde_json::{json, Map, Value};
use toml_edit::{value, DocumentMut, Item, Table, TableLike};

use crate::cli::{
    AddArgs, ImportArgs, KeypairType, ListArgs, RemoveArgs, ServiceTypeArg, SetArgs,
    TransportTypeArg,
};

use crate::platform::InstalledService;

mod setup;
pub(crate) mod wizard;
pub(crate) use setup::{install_configured, read_setup, write_setup_result};

const DEFAULT_SERVER_BIND_ADDR: &str = "0.0.0.0:2333";

pub(crate) enum WriteMode {
    Create,
    Replace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ServiceSide {
    Client,
    Server,
}

impl ServiceSide {
    pub fn key(&self) -> &'static str {
        match self {
            ServiceSide::Client => "client",
            ServiceSide::Server => "server",
        }
    }

    fn control_key(self) -> &'static str {
        match self {
            Self::Client => "remote_addr",
            Self::Server => "bind_addr",
        }
    }

    fn entry_key(self) -> &'static str {
        match self {
            Self::Client => "local_addr",
            Self::Server => "bind_addr",
        }
    }
}

pub struct ServiceInfo {
    pub name: String,
    pub side: ServiceSide,
    pub json: Value,
}

/// Ensure the parent directory of `path` exists and report whether the
/// config file itself is missing. Nothing is written here: callers start
/// from an empty document for a new file and write `CONFIG_SKELETON` +
/// document in a single `write_atomic` call (see `save_with_skeleton`), so
/// the watcher never observes a partially written intermediate file.
pub fn ensure_config_skeleton(path: &Path) -> Result<bool> {
    if path.exists() {
        return Ok(false);
    }

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create {}", parent.display()))?;
        }
    }

    Ok(true)
}

/// Only include public endpoint fields in the menu and the UAC command.
fn forward_endpoint(side: ServiceSide, item: &Item) -> Result<String> {
    let protocol = item.get("type").and_then(Item::as_str).unwrap_or("tcp");
    let key = side.entry_key();
    let addr = item
        .get(key)
        .and_then(Item::as_str)
        .with_context(|| format!("forward is missing {key}"))?;
    Ok(format!("[{}] {protocol} · {key} {addr}", side.key()))
}

fn remove_service(path: &Path, name: &str, expected: Option<&str>) -> Result<ServiceSide> {
    if !path.try_exists()? {
        bail!("Configuration file {} does not exist", path.display());
    }
    let mut doc = load_document(path)?;
    if expected.is_some() {
        detect_role(&doc)?;
    }
    for side in [ServiceSide::Client, ServiceSide::Server] {
        let Some(services) = doc
            .get_mut(side.key())
            .and_then(|s| s.get_mut("services"))
            .and_then(Item::as_table_like_mut)
        else {
            continue;
        };
        let Some(item) = services.get(name) else {
            continue;
        };
        if let Some(expected) = expected {
            if forward_endpoint(side, item)? != expected {
                bail!("forward '{name}' changed during review; select it again with `rathole-x guide remove`");
            }
        }
        services.remove(name);
        save_document(path, &doc)?;
        return Ok(side);
    }
    bail!("No forward named '{}' in {}", name, path.display());
}

/// List every service defined in the configuration file.
/// A missing file yields an empty list.
pub fn list_services(path: &Path) -> Result<Vec<ServiceInfo>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let doc = load_document(path)?;

    let mut out = Vec::new();
    for side in [ServiceSide::Client, ServiceSide::Server] {
        if let Some(services) = doc
            .get(side.key())
            .and_then(|s| s.get("services"))
            .and_then(Item::as_table_like)
        {
            for (name, item) in services.iter() {
                out.push(ServiceInfo {
                    name: name.to_string(),
                    side,
                    json: item_to_json(item),
                });
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Subcommand entry points
// ---------------------------------------------------------------------------

pub fn run_list(args: &ListArgs, path: &Path) -> Result<Value> {
    let services = list_services(path)?;
    let arr: Vec<Value> = services
        .iter()
        .map(|s| json!({"name": s.name, "side": s.side.key(), "service": s.json}))
        .collect();

    if !args.json {
        if services.is_empty() {
            ui_println!(
                Warning,
                "No forwards in {}. Run `rathole-x guide add` to add one interactively.",
                path.display()
            );
        } else {
            ui_println!(
                Muted,
                "Config: {} (forwards only; use `status` to check connections)",
                path.display()
            );
            for s in &services {
                let protocol = s.json["type"].as_str().unwrap_or("tcp");
                ui_println!(Command, "[{}] {} · {}:", s.side.key(), s.name, protocol);
                if let Value::Object(map) = &s.json {
                    for (k, v) in map {
                        if k == "type" {
                            continue;
                        }
                        if is_sensitive_key(k) && v.is_string() {
                            println!("  {} = \"••••\"", k);
                        } else {
                            println!("  {} = {}", k, Value::to_string(v));
                        }
                    }
                }
                println!();
            }
        }
    }
    Ok(json!({"services": arr}))
}

pub fn run_remove(args: &RemoveArgs, path: &Path) -> Result<Value> {
    let side = remove_service(path, &args.entry, args.expect_forward.as_deref())?;
    let result = json!({"removed": args.entry, "side": side.key()});
    if !args.json {
        ui_println!(
            Success,
            "Removed [{}] forward '{}' from {}",
            side.key(),
            args.entry,
            path.display()
        );
    }
    Ok(result)
}

/// The role a config file (and its installed service) runs as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ServiceRole {
    Client,
    Server,
}

impl ServiceRole {
    pub fn key(&self) -> &'static str {
        match self {
            ServiceRole::Client => "client",
            ServiceRole::Server => "server",
        }
    }

    pub fn from_cli(role: crate::cli::RoleArg) -> ServiceRole {
        match role {
            crate::cli::RoleArg::Client => ServiceRole::Client,
            crate::cli::RoleArg::Server => ServiceRole::Server,
        }
    }
}

/// Which role a document declares, from its [client]/[server] section.
/// A config with both sections is rejected because each process and config
/// is single-role; split it before running or installing it.
pub fn detect_role(doc: &DocumentMut) -> Result<ServiceRole> {
    match (doc.get("client").is_some(), doc.get("server").is_some()) {
        (true, false) => Ok(ServiceRole::Client),
        (false, true) => Ok(ServiceRole::Server),
        (true, true) => bail!(
            "The config defines both [client] and [server]; this command edits \
             single-role configs. Split it into two files and install two services."
        ),
        (false, false) => bail!("The config defines neither [client] nor [server]"),
    }
}

/// Directory that holds every installed service config (+ version.toml).
pub fn config_dir() -> PathBuf {
    crate::os_default_config_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Validate a service short name: alphanumerics, dash, underscore only.
pub fn validate_service_name(name: &str) -> Result<()> {
    if name.eq_ignore_ascii_case("version") {
        bail!("version.toml is reserved for the version stamp; choose another service name");
    }
    check_service_name(name)
}

// The import report also uses this diagnostic as a stable JSON reason.
fn check_service_name(name: &str) -> Result<()> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!(
            "Invalid service name '{}': use letters, digits, '-' or '_' only",
            name
        );
    }
    Ok(())
}

/// New services always own NAME.toml. An explicit file supplies its stem
/// when --name is omitted, never a shared or implicit default.
pub(crate) fn service_config_path(
    name: Option<&str>,
    config: Option<&Path>,
) -> Result<(String, PathBuf)> {
    if let Some(file) = config {
        let path = std::path::absolute(file)
            .with_context(|| format!("failed to resolve {}", file.display()))?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|_| path.extension().is_some_and(|ext| ext == "toml"))
            .context("Service config must be named <service>.toml")?;
        validate_service_name(stem)?;
        if name.is_some_and(|n| !crate::platform::same_name(n, stem)) {
            bail!("--name does not match the config filename. Use --name {stem} or a matching .toml file");
        }
        return Ok((stem.to_owned(), path));
    }
    let name = name.context("Specify --name or a named .toml file with -c")?;
    validate_service_name(name)?;
    Ok((name.to_owned(), config_dir().join(format!("{name}.toml"))))
}

pub(crate) fn list_installed_services() -> Result<Vec<InstalledService>> {
    let mut services = crate::platform::installed_services()?;
    services.sort_by(|a, b| a.name.cmp(&b.name).then(a.role.cmp(&b.role)));
    Ok(services)
}

pub(crate) fn check_install_target(
    name: &str,
    config: &Path,
    services: &[InstalledService],
) -> Result<()> {
    if let Some(other) = services.iter().find(|s| {
        crate::platform::same_name(&s.name, name) || crate::platform::same_path(&s.config, config)
    }) {
        bail!("Service '{}' ({}) already owns this name or config {}. Inspect it with rathole-x status {}", other.name, other.role.key(), other.config.display(), other.name);
    }
    Ok(())
}

/// File discovery is for status only; retained files do not authorize
/// service operations, automatic target selection or ACL grants.
pub(crate) fn uninstalled_configs(
    dir: &Path,
    installed: &[InstalledService],
) -> Result<Vec<(String, ServiceRole)>> {
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return Ok(out),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("toml") {
            continue;
        }
        let stem = match path.file_stem().and_then(|s| s.to_str()) {
            Some(stem) => stem,
            None => continue,
        };
        if stem.eq_ignore_ascii_case("version")
            || installed
                .iter()
                .any(|s| crate::platform::same_path(&s.config, &path))
        {
            continue;
        }
        let doc = match load_document(&path) {
            Ok(d) => d,
            Err(_) => continue,
        };
        if let Ok(role) = detect_role(&doc) {
            out.push((stem.to_string(), role));
        }
    }
    out.sort();
    Ok(out)
}

/// Implicit selection is safe only for one registered service. Never infer a
/// target from the number of files left in the managed directory.
pub(crate) fn select_service<'a>(
    services: &'a [InstalledService],
    name: Option<&str>,
) -> Result<&'a InstalledService> {
    if let Some(name) = name {
        validate_service_name(name)?;
        let mut matches = services
            .iter()
            .filter(|s| crate::platform::same_name(&s.name, name));
        let service = matches.next().with_context(|| format!("Service '{name}' is not installed. See rathole-x status or use -c for a standalone config"))?;
        if matches.next().is_some() {
            bail!("Multiple registrations use the service name '{name}'");
        }
        return Ok(service);
    }
    match services {
        [only] => Ok(only),
        [] => bail!(
            "No installed services. Specify a file with -c or see rathole-x service install --help"
        ),
        many => bail!(
            "Multiple services are installed ({}); select one with --name",
            many.iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

pub fn resolve_service_config(config: Option<&PathBuf>, name: Option<&str>) -> Result<PathBuf> {
    if let Some(path) = config {
        return Ok(path.clone());
    }
    Ok(select_service(&list_installed_services()?, name)?
        .config
        .clone())
}

/// Explicit cleanup of a retained file remains supported. A path must
/// never cause a different service with the same file stem to be removed.
pub(crate) fn uninstall_target<'a>(
    services: &'a [InstalledService],
    name: Option<&str>,
    config: Option<&Path>,
) -> Result<(String, PathBuf, Option<&'a InstalledService>)> {
    if let Some(path) = config {
        let path = std::path::absolute(path)?;
        if let Some(service) = services
            .iter()
            .find(|s| crate::platform::same_path(&s.config, &path))
        {
            if name.is_some_and(|n| !crate::platform::same_name(n, &service.name)) {
                bail!("--name and -c select different services");
            }
            return Ok((service.name.clone(), service.config.clone(), Some(service)));
        }
        let (stem, path) = service_config_path(name, Some(&path))?;
        check_install_target(&stem, &path, services)?;
        return Ok((stem, path, None));
    }
    if let Some(name) = name {
        if !services
            .iter()
            .any(|s| crate::platform::same_name(&s.name, name))
        {
            let (name, path) = service_config_path(Some(name), None)?;
            check_install_target(&name, &path, services)?;
            if !path.try_exists()? {
                bail!("No service or retained config named '{name}'");
            }
            return Ok((name, path, None));
        }
    }
    let service = select_service(services, name)?;
    Ok((service.name.clone(), service.config.clone(), Some(service)))
}

/// Server config written by `service install server`.
pub const DEFAULT_SERVER_CONFIG: &str = r#"# rathole-x server configuration
# Generated by `rathole-x service install server`. Edit freely; the service
# hot-reloads changes.
#
# Add services with:
#   rathole-x config add --name <name> --server "name:...;bind:0.0.0.0:PORT"
# Tune the control channel with:
#   rathole-x config set --name <name> --server --transport noise

[server]
bind_addr = "0.0.0.0:2333"

[server.services]
"#;

/// Client config written by `service install client`.
pub const DEFAULT_CLIENT_CONFIG: &str = r#"# rathole-x client configuration
# Generated by `rathole-x service install client`. Edit freely; the service
# hot-reloads changes.
#
# Point this client at your server first:
#   rathole-x config set --name <name> --client --remote-addr <SERVER>:2333
# Then add services:
#   rathole-x config add --name <name> --client "name:...;local:127.0.0.1:PORT"

[client]
remote_addr = "example.com:2333"  # placeholder; unused until services exist

[client.services]
"#;

/// Make the config path usable for `install`: write the role skeleton when
/// the file is missing, otherwise verify it parses. Returns `true` when the
/// config was created.
pub fn ensure_role_config(path: &Path, role: ServiceRole) -> Result<bool> {
    if path.exists() {
        let content = match std::fs::read_to_string(path) {
            Ok(c) => c,
            Err(e) => {
                let hint = permission_hint(&e);
                return Err(e).with_context(|| {
                    format!("Failed to read config file {}{}", path.display(), hint)
                });
            }
        };
        // Full runtime validation, not just serde parsing: a config missing
        // tokens/pkcs12 must fail here, not at service start
        crate::config::Config::validate(&content).with_context(|| {
            format!(
                "Config file {} is not a valid rathole-x configuration",
                path.display()
            )
        })?;
        // A kept config from a previous install must match the requested
        // role; otherwise the service would run a config whose [server] /
        // [client] section does not match its name and status output.
        let existing = detect_role(&DocumentMut::from_str(&content)?)?;
        if existing != role {
            bail!("Config {} is a {} config from a previous install; it cannot back a {} service. Choose a different service name.", path.display(), existing.key(), role.key());
        }
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                let hint = permission_hint(&e);
                return Err(e).with_context(|| {
                    format!(
                        "Failed to create config directory {}{}",
                        parent.display(),
                        hint
                    )
                });
            }
        }
    }
    let skeleton = match role {
        ServiceRole::Client => DEFAULT_CLIENT_CONFIG,
        ServiceRole::Server => DEFAULT_SERVER_CONFIG,
    };
    if let Err(e) = write_atomic(path, skeleton, WriteMode::Replace) {
        let hint = e
            .downcast_ref::<std::io::Error>()
            .map(permission_hint)
            .unwrap_or("");
        return Err(e)
            .with_context(|| format!("Failed to write default config {}{}", path.display(), hint));
    }
    Ok(true)
}

/// A permission failure almost always means the command needs elevation
/// (sudo on Linux, administrator on Windows).
fn permission_hint(e: &std::io::Error) -> &'static str {
    if e.kind() == std::io::ErrorKind::PermissionDenied {
        " (insufficient permissions; run as administrator or use sudo)"
    } else {
        ""
    }
}

/// Atomically replace `path`: write a unique temp file in the same
/// directory, then rename it over the target. Prevents the config watcher
/// from observing a partially written file.
///
/// On Windows the swap goes through `ReplaceFileW` so the target's
/// security descriptor and owner survive the write — a plain rename would
/// let the temp file's descriptor win, silently dropping the install-time
/// ACL lockdown and handing ownership to the writing user.
pub(crate) fn write_atomic(path: &Path, content: &str, mode: WriteMode) -> Result<()> {
    use std::io::Write;
    let tmp = path.with_extension(format!("tmp{:032x}", rand::random::<u128>()));
    let mut file = std::fs::File::create_new(&tmp)
        .with_context(|| format!("failed to create {}", tmp.display()))?;
    let result = (|| -> Result<()> {
        file.write_all(content.as_bytes())?;
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o644))?;
        }
        drop(file);
        if matches!(mode, WriteMode::Create) {
            // Publish only if nobody created the target after the review.
            // Unlike rename, hard_link refuses to replace an existing path.
            std::fs::hard_link(&tmp, path)?;
        } else {
            #[cfg(windows)]
            crate::platform::replace_file_preserving_security(&tmp, path)?;
            #[cfg(not(windows))]
            std::fs::rename(&tmp, path)?;
        }
        Ok(())
    })();
    if result.is_err() || matches!(mode, WriteMode::Create) {
        let _ = std::fs::remove_file(&tmp);
    }
    result.with_context(|| format!("failed to publish {}", path.display()))
}

/// Version stamp for the service config, stored in `version.toml` next to
/// the config file. Written by `install`; changing it requires reinstalling
/// the service. There is deliberately no permission policy file: whether the
/// CLI elevates is decided by probing the config's actual writability.
#[derive(serde::Deserialize)]
struct VersionConfig {
    #[serde(default)]
    version: Option<u32>,
}

/// Path of the version stamp file next to a config file.
pub fn version_path(config_path: &Path) -> PathBuf {
    match config_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join("version.toml"),
        _ => PathBuf::from("version.toml"),
    }
}

/// Whether the current process can write `path` directly (no elevation).
///
/// Existing files are probed by opening for write; a missing file is probed
/// via its directory (create + delete a probe file). Pure permission
/// judgment — no policy file involved.
pub fn writable_by_current_user(path: &Path) -> bool {
    if path.exists() {
        return std::fs::OpenOptions::new().write(true).open(path).is_ok();
    }
    // A new standalone config can have several missing parent directories.
    // Test the directory we'd create them in, without creating them early.
    for parent in path.ancestors().skip(1) {
        let parent = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        match parent.try_exists() {
            Ok(false) => continue,
            Err(_) => return false,
            Ok(true) => {
                let probe = parent.join(format!(".rathole-x-probe-{:016x}", rand::random::<u64>()));
                if std::fs::File::create_new(&probe).is_err() {
                    return false;
                }
                return std::fs::remove_file(probe).is_ok();
            }
        }
    }
    false
}

/// Refuse config modifications when the version stamp was written by a
/// different major version. No stamp file (user-managed config) or a missing
/// version field (legacy) means no restriction.
pub fn check_version_compat(path: &Path) -> Result<()> {
    let vp = version_path(path);
    let content = match std::fs::read_to_string(&vp) {
        Ok(c) => c,
        Err(_) => return Ok(()),
    };
    let vcfg: VersionConfig = match toml::from_str(&content) {
        Ok(v) => v,
        Err(_) => return Ok(()),
    };
    if let Some(stamped) = vcfg.version {
        if stamped != crate::cli::major_version() {
            bail!("This config is managed by rathole-x v{} but this CLI is v{}. \
                 Reinstall the service to upgrade: `rathole-x service uninstall --name <NAME> --yes` then \
                 `rathole-x service install <server|client> --name <NAME> --yes`.", stamped, crate::cli::major_version());
        }
    }
    Ok(())
}

/// Both `config set` and the first interactive add can initialize a role.
/// This only stages the change; entries and control address commit together.
fn set_control_addr(
    doc: &mut DocumentMut,
    side: ServiceSide,
    addr: &str,
    path: &Path,
) -> Result<()> {
    validate_host_port(addr, side.control_key())?;
    let section = role_section(doc, side, path)?;
    section.insert(side.control_key(), value(addr));
    Ok(())
}

fn role_section<'a>(
    doc: &'a mut DocumentMut,
    side: ServiceSide,
    path: &Path,
) -> Result<&'a mut dyn TableLike> {
    let key = side.key();
    if doc.get(key).is_none() {
        doc[key] = Item::Table(Table::new());
    }
    let section = doc[key]
        .as_table_like_mut()
        .with_context(|| not_a_table(key, path))?;
    if section.get("services").is_none() {
        section.insert("services", Item::Table(Table::new()));
    }
    Ok(section)
}

pub fn run_set(args: &SetArgs, path: &Path) -> Result<Value> {
    // Side: explicit flag > the role the existing config already declares.
    // A config that declares exactly one section (every installed service
    // does) makes --client/--server redundant.
    let side = match (args.client, args.server) {
        (true, false) => ServiceSide::Client,
        (false, true) => ServiceSide::Server,
        (true, true) => bail!("--client and --server are mutually exclusive"),
        (false, false) => {
            let doc = load_document(path).ok();
            match doc
                .as_ref()
                .map(|d| (d.get("client").is_some(), d.get("server").is_some()))
            {
                Some((true, false)) => ServiceSide::Client,
                Some((false, true)) => ServiceSide::Server,
                Some((true, true)) => {
                    // detect_role's dual-section guidance is the right error
                    detect_role(doc.as_ref().unwrap())?;
                    unreachable!()
                }
                _ => bail!("Exactly one of --client or --server is required"),
            }
        }
    };

    // At least one actionable flag
    let any_field = args.remote_addr.is_some()
        || args.bind_addr.is_some()
        || args.default_token.is_some()
        || args.prefer_ipv6.is_some()
        || args.heartbeat_timeout.is_some()
        || args.retry_interval.is_some()
        || args.heartbeat_interval.is_some()
        || args.transport.is_some()
        || args.noise
        || args.noise_key.is_some()
        || args.trusted_root.is_some()
        || args.hostname.is_some()
        || args.pkcs12.is_some()
        || args.pkcs12_password.is_some()
        || args.ws_tls.is_some()
        || args.nodelay.is_some()
        || args.keepalive_secs.is_some()
        || args.keepalive_interval.is_some()
        || args.proxy.is_some();
    if !any_field {
        bail!("No fields given; see `rathole-x config set --help`");
    }

    // Side-specific validation
    match side {
        ServiceSide::Client => {
            if args.bind_addr.is_some() {
                bail!("--bind-addr is a [server] field");
            }
            if args.heartbeat_interval.is_some() {
                bail!("--heartbeat-interval is a [server] field");
            }
            if args.pkcs12.is_some() || args.pkcs12_password.is_some() {
                bail!("--pkcs12/--pkcs12-password are [server] fields");
            }
            if args.noise {
                bail!(
                    "--noise (keypair generation) is server-side; \
                     clients set --noise-key <SERVER_PUBLIC_KEY>"
                );
            }
        }
        ServiceSide::Server => {
            if args.remote_addr.is_some() {
                bail!("--remote-addr is a [client] field");
            }
            if args.prefer_ipv6.is_some() {
                bail!("--prefer-ipv6 is a [client] field");
            }
            if args.heartbeat_timeout.is_some() {
                bail!("--heartbeat-timeout is a [client] field");
            }
            if args.retry_interval.is_some() {
                bail!("--retry-interval is a [client] field");
            }
            if args.trusted_root.is_some() || args.hostname.is_some() {
                bail!("--trusted-root/--hostname are [client] fields");
            }
            if args.noise_key.is_some() {
                bail!("--noise-key is a [client] field; servers use --noise");
            }
        }
    }

    if let Some(p) = &args.proxy {
        p.parse::<url::Url>()
            .with_context(|| format!("Invalid --proxy URL '{p}'"))?;
    }

    let created = ensure_config_skeleton(path)?;
    let mut doc = if created {
        DocumentMut::new()
    } else {
        load_document(path)?
    };

    ensure_role_allows(&doc, side)?;

    let section_key = side.key();
    if let Some(addr) = args.remote_addr.as_deref().or(args.bind_addr.as_deref()) {
        set_control_addr(&mut doc, side, addr, path)?;
    } else if doc.get(section_key).is_none() {
        let flag = match side {
            ServiceSide::Client => "--remote-addr",
            ServiceSide::Server => "--bind-addr",
        };
        bail!("creating a new [{section_key}] section requires {flag}");
    }
    let section = doc[section_key]
        .as_table_like_mut()
        .with_context(|| not_a_table(section_key, path))?;

    if let Some(t) = &args.default_token {
        section.insert("default_token", value(t.as_str()));
    }
    if let Some(v) = args.prefer_ipv6 {
        section.insert("prefer_ipv6", value(v));
    }
    if let Some(v) = args.heartbeat_timeout {
        section.insert("heartbeat_timeout", value(i64::try_from(v)?));
    }
    if let Some(v) = args.retry_interval {
        section.insert("retry_interval", value(i64::try_from(v)?));
    }
    if let Some(v) = args.heartbeat_interval {
        section.insert("heartbeat_interval", value(i64::try_from(v)?));
    }

    // Transport subtable
    let transport_requested = args.transport.is_some()
        || args.noise
        || args.noise_key.is_some()
        || args.trusted_root.is_some()
        || args.hostname.is_some()
        || args.pkcs12.is_some()
        || args.pkcs12_password.is_some()
        || args.ws_tls.is_some()
        || args.nodelay.is_some()
        || args.keepalive_secs.is_some()
        || args.keepalive_interval.is_some()
        || args.proxy.is_some();

    let mut generated_noise: Option<(String, String)> = None;

    if transport_requested {
        let transport = ensure_table(section, "transport", path)?;

        // Explicit --transport wins; noise/tls/websocket flags imply their type
        let implied_type = if args.noise || args.noise_key.is_some() {
            Some(TransportTypeArg::Noise)
        } else if args.trusted_root.is_some()
            || args.hostname.is_some()
            || args.pkcs12.is_some()
            || args.pkcs12_password.is_some()
        {
            Some(TransportTypeArg::Tls)
        } else if args.ws_tls.is_some() {
            Some(TransportTypeArg::Websocket)
        } else {
            None
        };
        if let Some(t) = args.transport.or(implied_type) {
            transport.insert("type", value(t.key()));
        }
        // The schema has no serde default for `type`: a transport table
        // created only for tcp sub-keys (--nodelay/--keepalive/--proxy)
        // would otherwise fail validation. Preserve an existing type.
        if transport.get("type").is_none() {
            transport.insert("type", value("tcp"));
        }

        if args.noise {
            let (private_key, public_key) = crate::generate_keypair(KeypairType::X25519)?;
            let noise = ensure_table(transport, "noise", path)?;
            noise.insert("local_private_key", value(private_key.as_str()));
            generated_noise = Some((private_key, public_key));
        }
        if let Some(pub_key) = &args.noise_key {
            let noise = ensure_table(transport, "noise", path)?;
            noise.insert("remote_public_key", value(pub_key.as_str()));
        }
        if args.trusted_root.is_some()
            || args.hostname.is_some()
            || args.pkcs12.is_some()
            || args.pkcs12_password.is_some()
        {
            let tls = ensure_table(transport, "tls", path)?;
            if let Some(v) = &args.trusted_root {
                tls.insert("trusted_root", value(v.as_str()));
            }
            if let Some(v) = &args.hostname {
                tls.insert("hostname", value(v.as_str()));
            }
            if let Some(v) = &args.pkcs12 {
                tls.insert("pkcs12", value(v.as_str()));
            }
            if let Some(v) = &args.pkcs12_password {
                tls.insert("pkcs12_password", value(v.as_str()));
            }
        }
        if let Some(b) = args.ws_tls {
            let ws = ensure_table(transport, "websocket", path)?;
            ws.insert("tls", value(b));
        }
        if args.nodelay.is_some()
            || args.keepalive_secs.is_some()
            || args.keepalive_interval.is_some()
            || args.proxy.is_some()
        {
            let tcp = ensure_table(transport, "tcp", path)?;
            if let Some(v) = args.nodelay {
                tcp.insert("nodelay", value(v));
            }
            if let Some(v) = args.keepalive_secs {
                tcp.insert("keepalive_secs", value(i64::try_from(v)?));
            }
            if let Some(v) = args.keepalive_interval {
                tcp.insert("keepalive_interval", value(i64::try_from(v)?));
            }
            if let Some(v) = &args.proxy {
                tcp.insert("proxy", value(v.as_str()));
            }
        }
    }

    // Refuse to save a configuration the runtime loader would reject
    // (missing token, tls without pkcs12, ...)
    crate::config::Config::validate(&doc.to_string()).with_context(|| {
        format!(
            "Refusing to save an invalid configuration to {}",
            path.display()
        )
    })?;

    // Save, prepending the skeleton when the file was just created
    if created {
        write_atomic(
            path,
            &format!("{}\n{}", CONFIG_SKELETON, doc),
            WriteMode::Replace,
        )
        .with_context(|| format!("Failed to write {}", path.display()))?;
    } else {
        save_document(path, &doc)?;
    }

    let section_json = item_to_json(&doc[section_key]);
    let generated = match &generated_noise {
        Some((private, public)) => json!({
            "noise_private_key": private,
            "noise_public_key": public,
        }),
        None => json!({}),
    };
    let result = json!({
        "side": side.key(),
        "section": section_json,
        "generated": generated,
        "created": created,
    });
    if !args.json {
        ui_println!(Success, "Updated [{}] in {}", section_key, path.display());
        if let Some((_, public)) = &generated_noise {
            ui_println!(Example, "Noise public key (share with clients): {public}");
        }
    }
    Ok(result)
}

/// Scalar kinds a whitelisted key may carry; a source value of a different
/// kind is reported as ignored instead of failing the whole import.
#[derive(Clone, Copy)]
enum ScalarKind {
    Str,
    Int,
    Bool,
}

impl ScalarKind {
    fn matches(self, item: &Item) -> bool {
        matches!(
            (self, item),
            (ScalarKind::Str, Item::Value(toml_edit::Value::String(_)))
                | (ScalarKind::Int, Item::Value(toml_edit::Value::Integer(_)))
                | (ScalarKind::Bool, Item::Value(toml_edit::Value::Boolean(_)))
        )
    }
}

/// Whitelisted `[client]` / `[server]` global fields accepted from an old
/// config, in copy order. Everything else at that level is reported ignored.
const CLIENT_IMPORT_GLOBALS: &[(&str, ScalarKind)] = &[
    ("remote_addr", ScalarKind::Str),
    ("default_token", ScalarKind::Str),
    ("prefer_ipv6", ScalarKind::Bool),
    ("heartbeat_timeout", ScalarKind::Int),
    ("retry_interval", ScalarKind::Int),
];
const SERVER_IMPORT_GLOBALS: &[(&str, ScalarKind)] = &[
    ("bind_addr", ScalarKind::Str),
    ("default_token", ScalarKind::Str),
    ("heartbeat_interval", ScalarKind::Int),
];
const TRANSPORT_IMPORT_KEYS: &[&str] = &["type", "tcp", "tls", "noise", "websocket"];
const TCP_IMPORT_KEYS: &[(&str, ScalarKind)] = &[
    ("nodelay", ScalarKind::Bool),
    ("keepalive_secs", ScalarKind::Int),
    ("keepalive_interval", ScalarKind::Int),
    ("proxy", ScalarKind::Str),
];
const TLS_IMPORT_KEYS: &[(&str, ScalarKind)] = &[
    ("hostname", ScalarKind::Str),
    ("trusted_root", ScalarKind::Str),
    ("pkcs12", ScalarKind::Str),
    ("pkcs12_password", ScalarKind::Str),
];
const NOISE_IMPORT_KEYS: &[(&str, ScalarKind)] = &[
    ("pattern", ScalarKind::Str),
    ("local_private_key", ScalarKind::Str),
    ("remote_public_key", ScalarKind::Str),
];
const WEBSOCKET_IMPORT_KEYS: &[(&str, ScalarKind)] = &[("tls", ScalarKind::Bool)];
/// `[client.services.<name>]` / `[server.services.<name>]` fields. The map
/// key supplies the name; the schema's `name` field is serde-skipped.
const CLIENT_SERVICE_IMPORT_KEYS: &[(&str, ScalarKind)] = &[
    ("type", ScalarKind::Str),
    ("local_addr", ScalarKind::Str),
    ("token", ScalarKind::Str),
    ("nodelay", ScalarKind::Bool),
    ("retry_interval", ScalarKind::Int),
    ("prefer_ipv6", ScalarKind::Bool),
];
const SERVER_SERVICE_IMPORT_KEYS: &[(&str, ScalarKind)] = &[
    ("type", ScalarKind::Str),
    ("bind_addr", ScalarKind::Str),
    ("token", ScalarKind::Str),
    ("nodelay", ScalarKind::Bool),
];

fn transport_import_subkeys(key: &str) -> Option<&'static [(&'static str, ScalarKind)]> {
    match key {
        "tcp" => Some(TCP_IMPORT_KEYS),
        "tls" => Some(TLS_IMPORT_KEYS),
        "noise" => Some(NOISE_IMPORT_KEYS),
        "websocket" => Some(WEBSOCKET_IMPORT_KEYS),
        _ => None,
    }
}

/// `config import <old-config>`: copy the supported subset of an old
/// (upstream rathole or older rathole-x) config into the target config.
///
/// Semantics, all or nothing with one atomic write at the end:
/// - the old file must declare exactly one role and the target config's role
///   must match (a fresh target adopts the source role);
/// - whitelisted global fields and the transport table are applied
///   (overwrite) per-key; values of the wrong shape are reported ignored;
/// - service entries are inserted in source order; an entry whose name
///   already exists in the target is skipped, and an entry with a missing/
///   invalid address, unknown `type`, or no usable token is skipped with a
///   per-entry reason;
/// - unknown keys at every level are collected into the `ignored` report.
pub fn run_import(args: &ImportArgs, path: &Path) -> Result<Value> {
    let source = &args.source;
    let src_content = std::fs::read_to_string(source)
        .with_context(|| format!("Failed to read old config {}", source.display()))?;
    let src = src_content
        .parse::<DocumentMut>()
        .with_context(|| format!("Failed to parse old config {}", source.display()))?;

    // A dual-section old file is ambiguous: detect_role renders the
    // standard split guidance.
    let role =
        detect_role(&src).with_context(|| format!("invalid old config {}", source.display()))?;
    let side = match role {
        ServiceRole::Client => ServiceSide::Client,
        ServiceRole::Server => ServiceSide::Server,
    };
    let section_key = side.key();
    let src_section = src
        .get(section_key)
        .and_then(Item::as_table_like)
        .with_context(|| not_a_table(section_key, source))?;

    let created = ensure_config_skeleton(path)?;
    let mut doc = if created {
        DocumentMut::new()
    } else {
        load_document(path)?
    };
    ensure_role_allows(&doc, side).with_context(|| {
        format!(
            "cannot import a {} config into {}",
            role.key(),
            path.display()
        )
    })?;

    let addr_key = match side {
        ServiceSide::Client => "remote_addr",
        ServiceSide::Server => "bind_addr",
    };
    // A fresh target section can only be created when the old config
    // supplies the control-channel address.
    if doc.get(section_key).is_none() {
        if src_section.get(addr_key).and_then(Item::as_str).is_none() {
            bail!("old config has no [{section_key}].{addr_key}; cannot create the [{section_key}] section in {}", path.display());
        }
        let mut section = Table::new();
        section.insert("services", Item::Table(Table::new()));
        doc[section_key] = Item::Table(section);
    }

    let mut applied_fields: Vec<String> = Vec::new();
    let mut applied_transport = false;
    let mut applied_services: Vec<String> = Vec::new();
    let mut skipped_existing: Vec<String> = Vec::new();
    let mut skipped_invalid: Vec<(String, String)> = Vec::new();
    let mut ignored = Vec::new();
    let mut ignore = |mut key: String, reason: Option<&str>| {
        if let Some(reason) = reason {
            key.push_str(" (");
            key.push_str(reason);
            key.push(')');
        }
        ignored.push(key);
    };
    let wrong_type = Some("unexpected value type");
    let not_table = Some("not a table");

    let globals = match side {
        ServiceSide::Client => CLIENT_IMPORT_GLOBALS,
        ServiceSide::Server => SERVER_IMPORT_GLOBALS,
    };

    // Global scalar fields.
    {
        let section = doc[section_key]
            .as_table_like_mut()
            .with_context(|| not_a_table(section_key, path))?;
        for (key, kind) in globals {
            let Some(item) = src_section.get(key) else {
                continue;
            };
            if !kind.matches(item) {
                ignore(format!("{section_key}.{key}"), wrong_type);
                continue;
            }
            let reject = match (section_key, *key) {
                (_, "remote_addr" | "bind_addr") => {
                    let addr = item.as_str().expect("kind checked above");
                    if !valid_host_port(addr) {
                        ignore(
                            format!("{section_key}.{key}"),
                            Some(&format!("Invalid {key} '{addr}': expected host:port")),
                        );
                        continue;
                    }
                    None
                }
                (_, "default_token") if item.as_str().map(str::is_empty).unwrap_or(true) => {
                    Some("empty token")
                }
                ("client", "retry_interval") if item.as_integer().is_none_or(|v| v <= 0) => {
                    Some("must be greater than 0")
                }
                (_, _) if matches!(kind, ScalarKind::Int) => item
                    .as_integer()
                    .filter(|v| *v < 0)
                    .map(|_| "negative value"),
                _ => None,
            };
            if reject.is_some() {
                ignore(format!("{section_key}.{key}"), reject);
                continue;
            }
            section.insert(key, item.clone());
            applied_fields.push((*key).to_string());
        }
    }
    // Unknown keys at the section level: not imported, reported.
    for (k, _) in src_section.iter() {
        if !globals.iter().any(|(kk, _)| kk == &k) && k != "transport" && k != "services" {
            ignore(format!("{section_key}.{k}"), None);
        }
    }

    // Transport table.
    if let Some(t_item) = src_section.get("transport") {
        match t_item.as_table_like() {
            None => ignore(format!("{section_key}.transport"), not_table),
            Some(t_src) => {
                applied_transport = true;
                let section = doc[section_key]
                    .as_table_like_mut()
                    .with_context(|| not_a_table(section_key, path))?;
                let transport = ensure_table(section, "transport", path)?;
                for (k, _) in t_src.iter() {
                    if !TRANSPORT_IMPORT_KEYS.contains(&k) {
                        ignore(format!("{section_key}.transport.{k}"), None);
                    }
                }
                if let Some(ty) = t_src.get("type") {
                    match ty.as_str() {
                        Some(s @ ("tcp" | "tls" | "noise" | "websocket")) => {
                            transport.insert("type", value(s));
                        }
                        Some(other) => ignore(
                            format!("{section_key}.transport.type"),
                            Some(&format!("unknown type `{other}`")),
                        ),
                        None => ignore(
                            format!("{section_key}.transport.type"),
                            Some("not a string"),
                        ),
                    }
                }
                for sub in ["tcp", "tls", "noise", "websocket"] {
                    let Some(sub_src) = t_src.get(sub) else {
                        continue;
                    };
                    let Some(sub_src) = sub_src.as_table_like() else {
                        ignore(format!("{section_key}.transport.{sub}"), not_table);
                        continue;
                    };
                    let keys = transport_import_subkeys(sub).expect("sub key list");
                    let sub_dst = ensure_table(transport, sub, path)?;
                    for (k, _) in sub_src.iter() {
                        if !keys.iter().any(|(kk, _)| kk == &k) {
                            ignore(format!("{section_key}.transport.{sub}.{k}"), None);
                        }
                    }
                    for (k, kind) in keys {
                        let Some(item) = sub_src.get(k) else { continue };
                        if !kind.matches(item) {
                            ignore(format!("{section_key}.transport.{sub}.{k}"), wrong_type);
                            continue;
                        }
                        sub_dst.insert(k, item.clone());
                    }
                }
            }
        }
    }

    // Service entries.
    let existing: Vec<String> = doc
        .get(section_key)
        .and_then(|s| s.get("services"))
        .and_then(Item::as_table_like)
        .map(|t| t.iter().map(|(k, _)| k.to_string()).collect())
        .unwrap_or_default();
    let default_token_present = doc
        .get(section_key)
        .and_then(|s| s.get("default_token"))
        .and_then(Item::as_str)
        .is_some_and(|t| !t.is_empty());

    if let Some(svcs_item) = src_section.get("services") {
        match svcs_item.as_table_like() {
            None => ignore(format!("{section_key}.services"), not_table),
            Some(svcs_src) => {
                let svc_keys = match side {
                    ServiceSide::Client => CLIENT_SERVICE_IMPORT_KEYS,
                    ServiceSide::Server => SERVER_SERVICE_IMPORT_KEYS,
                };
                let svc_addr_key = if side == ServiceSide::Client {
                    "local_addr"
                } else {
                    "bind_addr"
                };
                let section = doc[section_key]
                    .as_table_like_mut()
                    .with_context(|| not_a_table(section_key, path))?;
                let services = ensure_table(section, "services", path)?;
                for (name, entry_item) in svcs_src.iter() {
                    if existing.iter().any(|n| n == name) {
                        skipped_existing.push(name.to_string());
                        continue;
                    }
                    if let Err(e) = check_service_name(name) {
                        skipped_invalid.push((name.to_string(), e.to_string()));
                        continue;
                    }
                    let Some(entry_src) = entry_item.as_table_like() else {
                        skipped_invalid
                            .push((name.to_string(), "entry is not a table".to_string()));
                        continue;
                    };
                    for (k, _) in entry_src.iter() {
                        if !svc_keys.iter().any(|(kk, _)| kk == &k) {
                            ignore(format!("{section_key}.services.{name}.{k}"), None);
                        }
                    }
                    let mut entry = Table::new();
                    if let Some(ty) = entry_src.get("type") {
                        match ty.as_str() {
                            Some(s @ ("tcp" | "udp")) => {
                                entry.insert("type", value(s));
                            }
                            Some(other) => {
                                skipped_invalid.push((
                                    name.to_string(),
                                    format!("unknown service type `{other}`"),
                                ));
                                continue;
                            }
                            None => {
                                skipped_invalid.push((
                                    name.to_string(),
                                    "service type is not a string".to_string(),
                                ));
                                continue;
                            }
                        }
                    }
                    let addr = entry_src.get(svc_addr_key).and_then(Item::as_str);
                    match addr {
                        Some(a) if valid_host_port(a) => {
                            entry.insert(svc_addr_key, value(a));
                        }
                        _ => {
                            skipped_invalid.push((
                                name.to_string(),
                                format!("missing or invalid {svc_addr_key}"),
                            ));
                            continue;
                        }
                    }
                    match entry_src.get("token") {
                        Some(t) => match t.as_str() {
                            Some(t) if !t.is_empty() => {
                                entry.insert("token", value(t));
                            }
                            _ => {
                                skipped_invalid.push((
                                    name.to_string(),
                                    "token is not a non-empty string".to_string(),
                                ));
                                continue;
                            }
                        },
                        None => {
                            if !default_token_present {
                                skipped_invalid.push((
                                    name.to_string(),
                                    "no token and no default_token available".to_string(),
                                ));
                                continue;
                            }
                        }
                    }
                    for (k, kind) in svc_keys {
                        if matches!(*k, "type" | "local_addr" | "bind_addr" | "token") {
                            continue;
                        }
                        let Some(item) = entry_src.get(k) else {
                            continue;
                        };
                        if !kind.matches(item) {
                            ignore(format!("{section_key}.services.{name}.{k}"), wrong_type);
                            continue;
                        }
                        entry.insert(k, item.clone());
                    }
                    services.insert(name, Item::Table(entry));
                    applied_services.push(name.to_string());
                }
            }
        }
    }

    save_with_skeleton(path, &doc, created)?;

    let invalid_json: Vec<Value> = skipped_invalid
        .iter()
        .map(|(n, r)| json!({"name": n, "reason": r}))
        .collect();
    let result = json!({
        "action": "import",
        "source": source,
        "side": side.key(),
        "applied": {
            "fields": applied_fields,
            "transport": applied_transport,
            "services": applied_services,
        },
        "skipped": {
            "existing_services": skipped_existing,
            "invalid_services": invalid_json,
        },
        "ignored": ignored,
        "created": created,
    });
    if !args.json {
        ui_println!(
            Success,
            "Imported from {} into [{}] of {}",
            source.display(),
            section_key,
            path.display()
        );
        if !applied_fields.is_empty() {
            ui_println!(Muted, "  fields: {}", applied_fields.join(", "));
        }
        if applied_transport {
            ui_println!(Success, "  transport: applied");
        }
        if !applied_services.is_empty() {
            ui_println!(Success, "  services added: {}", applied_services.join(", "));
        }
        if !skipped_existing.is_empty() {
            ui_println!(
                Warning,
                "  skipped existing: {}",
                skipped_existing.join(", ")
            );
        }
        if !skipped_invalid.is_empty() {
            let names: Vec<_> = skipped_invalid.iter().map(|(n, _)| n.as_str()).collect();
            ui_println!(Warning, "  skipped invalid: {}", names.join(", "));
        }
        if !ignored.is_empty() {
            ui_println!(Warning, "  ignored keys: {}", ignored.join(", "));
        }
    }
    Ok(result)
}

fn not_a_table(key: &str, path: &Path) -> String {
    format!("[{key}] is not a table in {}", path.display())
}

/// Get or create a nested table under `parent`, erroring when a non-table
/// value occupies the key.
fn ensure_table<'a>(
    parent: &'a mut dyn TableLike,
    key: &str,
    path: &Path,
) -> Result<&'a mut Table> {
    if parent.get(key).is_none() {
        parent.insert(key, Item::Table(Table::new()));
    }
    parent
        .get_mut(key)
        .and_then(Item::as_table_mut)
        .with_context(|| not_a_table(key, path))
}

#[derive(serde::Serialize, serde::Deserialize)]
enum NoisePlan {
    None,
    Server {
        private_key: crate::config::MaskedString,
        public_key: String,
    },
    Client {
        remote_public_key: String,
    },
}

impl NoisePlan {
    fn new(side: ServiceSide, noise: bool, key: Option<&str>) -> Result<Self> {
        if !noise {
            return Ok(Self::None);
        }
        Ok(match side {
            ServiceSide::Server => {
                let (private, public_key) = crate::generate_keypair(KeypairType::X25519)?;
                Self::Server {
                    private_key: private.into(),
                    public_key,
                }
            }
            ServiceSide::Client => Self::Client {
                remote_public_key: key
                    .filter(|k| !k.is_empty())
                    .context("client --noise requires --noise-key <PUBLIC_KEY>")?
                    .to_owned(),
            },
        })
    }
}

pub async fn run_add(args: &AddArgs) -> Result<Value> {
    if args.add_pipe.is_none() && args.client_specs.is_empty() && args.server_specs.is_empty() {
        if args.entry.is_none() {
            bail!("missing forward name ENTRY; use `rathole-x guide add` for prompts or `rathole-x help config add` for examples");
        }
        if args.bind_addr.is_none() && args.local_addr.is_none() {
            bail!("provide --bind-addr for a server or --local-addr for a client, or run `rathole-x guide add`");
        }
        if args.token.is_none() && !args.yes && !args.json {
            bail!("use `rathole-x guide add` to enter the shared token privately, --token to supply it, or --yes to generate one");
        }
    }
    let path = resolve_service_config(args.config.as_ref(), args.name.as_deref())?;
    check_version_compat(&path)?;

    if let Some(id) = args.add_pipe {
        // The hidden child has no terminal. Only accept a structured add,
        // never a replacement file, and re-check the current target on disk.
        let plan: AddPlan = crate::platform::receive_add_plan(id).await?;
        plan.save(&path)?;
        return Ok(Value::Null);
    }
    if crate::platform::elevate_for_config_if_needed(&path)? {
        return Ok(json!({"relayed": true}));
    }
    add_from_flags(args, &path)
}

/// Side resolution order: address flags > the role the existing config
/// already declares > (caller falls back to an interactive prompt) > error.
/// A config that pins a role — every installed service does — makes the
/// side question redundant; a wrong answer would only be rejected by the
/// role gate later. Returns `None` when nothing decides the side yet.
fn infer_side(args: &AddArgs, existing: Option<&DocumentMut>) -> Result<Option<ServiceSide>> {
    let client_hint = args.local_addr.is_some() || args.noise_key.is_some();
    let server_hint = args.bind_addr.is_some();
    match (client_hint, server_hint) {
        (true, true) => {
            bail!("--bind-addr (server) cannot be combined with --local-addr (client) or --noise-key (client)")
        }
        (true, false) => Ok(Some(ServiceSide::Client)),
        (false, true) => Ok(Some(ServiceSide::Server)),
        (false, false) => {
            let Some(doc) = existing else { return Ok(None) };
            match (doc.get("client").is_some(), doc.get("server").is_some()) {
                (true, false) => Ok(Some(ServiceSide::Client)),
                (false, true) => Ok(Some(ServiceSide::Server)),
                (true, true) => {
                    // detect_role's dual-section guidance is the right error
                    detect_role(doc)?;
                    unreachable!()
                }
                (false, false) => Ok(None),
            }
        }
    }
}

fn add_from_flags(args: &AddArgs, path: &Path) -> Result<Value> {
    let batch = !args.client_specs.is_empty() || !args.server_specs.is_empty();
    let (side, entries) = if batch {
        if !args.client_specs.is_empty() && !args.server_specs.is_empty() {
            bail!("Each config can have only one role. Add server and client entries separately, selecting each config with --name or -c.");
        }
        if args.bind_addr.is_some()
            || args.local_addr.is_some()
            || args.service_type.is_some()
            || args.token.is_some()
            || args.noise
        {
            bail!("For batch adds, specify the address, type and token in each SPEC. Use `config set` to configure encryption.");
        }
        let (side, specs) = if args.client_specs.is_empty() {
            (ServiceSide::Server, &args.server_specs)
        } else {
            (ServiceSide::Client, &args.client_specs)
        };
        let entries = specs
            .iter()
            .map(|spec| parse_spec(spec, side))
            .collect::<Result<_>>()?;
        (side, entries)
    } else {
        let name = args.entry.as_deref().context("Missing forward name ENTRY. Specify a name and address or use --client/--server SPEC. See `rathole-x help config add` for examples.")?;
        let side = infer_side(args, None)?.context("Missing address: use --bind-addr <HOST:PORT> for a server or --local-addr <HOST:PORT> for a client.")?;
        let address = match side {
            ServiceSide::Client => args
                .local_addr
                .as_deref()
                .context("A client requires --local-addr <HOST:PORT>")?,
            ServiceSide::Server => args
                .bind_addr
                .as_deref()
                .context("A server requires --bind-addr <HOST:PORT>")?,
        };
        let entry = AddEntry::new(
            name,
            address,
            args.service_type == Some(ServiceTypeArg::Udp),
            args.token.as_deref().map(Into::into),
        );
        (side, vec![entry])
    };
    let plan = AddPlan {
        side,
        control_addr: None,
        entries,
        noise: NoisePlan::new(side, args.noise, args.noise_key.as_deref())?,
    };
    let doc = plan.save(path)?;
    if !args.json {
        plan.print_saved(path);
        return Ok(Value::Null);
    }
    let result = |entry: &AddEntry| {
        let mut generated = Map::new();
        if entry.generated {
            generated.insert("token".into(), json!(entry.token));
        }
        if let NoisePlan::Server {
            private_key,
            public_key,
        } = &plan.noise
        {
            generated.insert("noise_private_key".into(), json!(private_key));
            generated.insert("noise_public_key".into(), json!(public_key));
        }
        json!({
            "side": side.key(),
            "name": entry.name,
            "service": item_to_json(&doc[side.key()]["services"][entry.name.as_str()]),
            "generated": generated,
        })
    };
    if batch {
        Ok(json!({"services": plan.entries.iter().map(result).collect::<Vec<_>>()}))
    } else {
        Ok(result(&plan.entries[0]))
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AddEntry {
    name: String,
    address: String,
    udp: bool,
    token: crate::config::MaskedString,
    // Only the foreground process may show a newly generated token.
    #[serde(skip)]
    generated: bool,
}

impl AddEntry {
    fn new(
        name: &str,
        address: &str,
        udp: bool,
        token: Option<crate::config::MaskedString>,
    ) -> Self {
        Self {
            name: name.to_owned(),
            address: address.to_owned(),
            udp,
            generated: token.is_none(),
            token: token.unwrap_or_else(|| generate_token().into()),
        }
    }

    fn protocol(&self) -> &'static str {
        if self.udp {
            "udp"
        } else {
            "tcp"
        }
    }
}
/// Refuse edits that contradict the config's declared role. New/empty
/// documents (no section yet) are unrestricted: the first edit fixes the
/// role.
fn ensure_role_allows(doc: &DocumentMut, requested: ServiceSide) -> Result<()> {
    if doc.get("client").is_none() && doc.get("server").is_none() {
        return Ok(());
    }
    let role = detect_role(doc)?;
    let ok = matches!(
        (role, requested),
        (ServiceRole::Client, ServiceSide::Client) | (ServiceRole::Server, ServiceSide::Server)
    );
    if !ok {
        bail!("This is a {} config; cannot add {} entries. Check the target with `rathole-x status NAME`. For forwards, use --bind-addr on the server and --local-addr on the client.", role.key(), requested.key());
    }
    Ok(())
}

/// Parse one compact spec: "key:value;key:value;...".
/// Client keys: name, local, token, type.
/// Server keys: name, bind, token, type.
fn parse_spec(spec: &str, side: ServiceSide) -> Result<AddEntry> {
    let (mut name, mut address, mut token, mut udp) = ("", None, None, false);
    for pair in spec.split(';') {
        let pair = pair.trim();
        if pair.is_empty() {
            continue;
        }
        let (key, val) = pair
            .split_once(':')
            .with_context(|| format!("Invalid SPEC entry '{pair}': expected key:value"))?;
        let (key, val) = (key.trim(), val.trim());
        match key {
            "name" => name = val,
            "token" => token = Some(val),
            "type" => match val {
                "tcp" => udp = false,
                "udp" => udp = true,
                other => bail!("Invalid type '{other}' in SPEC (tcp|udp)"),
            },
            // The control channel server is not part of a service spec: one
            // client config connects to exactly one server, and that global
            // field has a single write path (`config set --remote-addr`)
            // for the sake of a unique, unambiguous semantics.
            "server" | "remote" => bail!(
                "the `server:` spec key is gone; set the control channel once per config \
                 with `config set --client --remote-addr <host:port>`"
            ),
            "local" if side == ServiceSide::Client => {
                validate_host_port(val, "local")?;
                address = Some(val);
            }
            "bind" if side == ServiceSide::Server => {
                validate_host_port(val, "bind")?;
                address = Some(val);
            }
            other => bail!("Unknown key '{other}' in {} SPEC", side.key()),
        }
    }
    if name.is_empty() {
        bail!("Missing 'name' in {} SPEC", side.key());
    }
    let key = if side == ServiceSide::Client {
        "local"
    } else {
        "bind"
    };
    let address = address.with_context(|| format!("Missing '{key}' in {} SPEC", side.key()))?;
    Ok(AddEntry::new(name, address, udp, token.map(Into::into)))
}

fn ensure_client_remote_set(doc: &DocumentMut, path: &Path) -> Result<()> {
    let set = doc
        .get("client")
        .and_then(|c| c.get("remote_addr"))
        .is_some();
    if !set {
        bail!(
            "[client] remote_addr is not set in {}; one client config connects to exactly \
             one server — run `rathole-x config set --client --remote-addr <host:port>` first",
            path.display()
        );
    }
    Ok(())
}

/// A single-role edit, not a serialized TOML document. The same rules apply
/// to flags, the foreground preview and the eventual privileged writer.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AddPlan {
    side: ServiceSide,
    control_addr: Option<String>,
    entries: Vec<AddEntry>,
    noise: NoisePlan,
}

impl AddPlan {
    fn stage(&self, doc: &mut DocumentMut, path: &Path) -> Result<()> {
        ensure_role_allows(doc, self.side)?;
        if self.entries.is_empty() {
            bail!("No forwards to add");
        }
        let side = self.side;
        if let Some(addr) = &self.control_addr {
            if !wizard::needs_control(doc, side) {
                bail!("The control address has changed. Review the target config again.");
            }
            set_control_addr(doc, side, addr, path)?;
        } else if side == ServiceSide::Client {
            ensure_client_remote_set(doc, path)?;
        } else if doc.get("server").is_none() {
            set_control_addr(doc, side, DEFAULT_SERVER_BIND_ADDR, path)?;
        }

        let services = role_section(doc, side, path)?
            .get_mut("services")
            .and_then(Item::as_table_like_mut)
            .with_context(|| {
                format!(
                    "[{}.services] is not a table in {}",
                    side.key(),
                    path.display()
                )
            })?;
        for entry in &self.entries {
            if entry.name.trim().is_empty() {
                bail!("Forward name ENTRY cannot be empty");
            }
            if services.contains_key(&entry.name) {
                bail!(
                    "duplicate {} entry `{}`: choose another forward name",
                    side.key(),
                    entry.name
                );
            }
            validate_host_port(&entry.address, side.entry_key())?;
            let mut table = Table::new();
            if entry.udp {
                table.insert("type", value("udp"));
            }
            table.insert(side.entry_key(), value(entry.address.as_str()));
            table.insert("token", value(&*entry.token));
            services.insert(&entry.name, Item::Table(table));
        }
        match (&self.noise, side) {
            (NoisePlan::Client { .. }, ServiceSide::Server)
            | (NoisePlan::Server { .. }, ServiceSide::Client) => {
                bail!("The Noise key does not match the config role")
            }
            _ => apply_noise_transport(doc, path, &self.noise),
        }
    }

    fn save(&self, path: &Path) -> Result<DocumentMut> {
        let mut doc = load_document(path)?;
        self.stage(&mut doc, path)?;
        let created = ensure_config_skeleton(path)?;
        save_with_skeleton(path, &doc, created)?;
        Ok(doc)
    }

    fn print_saved(&self, path: &Path) {
        ui_println!(
            Success,
            "Saved [{}] forwards to {}",
            self.side.key(),
            path.display()
        );
        for entry in &self.entries {
            println!(
                "  {} · {} · {}",
                entry.name,
                entry.protocol(),
                entry.address
            );
            if entry.generated {
                println!("  Generated token: {}", &*entry.token);
                ui_println!(
                    Warning,
                    "  Share it securely with the other end for the forward of the same name."
                );
            }
        }
        if let NoisePlan::Server { public_key, .. } = &self.noise {
            ui_println!(
                Example,
                "Noise public key (share with clients): {public_key}"
            );
        }
        ui_println!(
            Example,
            "View config and connections: rathole-x status -c \"{}\"",
            path.display()
        );
    }
}

/// Validate before the single atomic write that triggers hot reload.
fn save_with_skeleton(path: &Path, doc: &DocumentMut, created: bool) -> Result<()> {
    crate::config::Config::validate(&doc.to_string())?;
    if created {
        write_atomic(
            path,
            &format!("{}\n{}", CONFIG_SKELETON, doc),
            WriteMode::Replace,
        )
        .with_context(|| format!("Failed to write {}", path.display()))?;
    } else {
        save_document(path, doc)?;
    }
    Ok(())
}

fn apply_noise_transport(doc: &mut DocumentMut, path: &Path, plan: &NoisePlan) -> Result<()> {
    let (section_key, key) = match plan {
        NoisePlan::None => return Ok(()),
        NoisePlan::Server { private_key, .. } => ("server", ("local_private_key", &**private_key)),
        NoisePlan::Client { remote_public_key } => {
            ("client", ("remote_public_key", remote_public_key.as_str()))
        }
    };

    let section = doc[section_key]
        .as_table_like_mut()
        .with_context(|| not_a_table(section_key, path))?;

    if let Some(t) = section.get("transport").and_then(Item::as_table_like) {
        let existing = t.get("type").and_then(Item::as_str).unwrap_or("tcp");
        if existing != "tcp" && existing != "noise" {
            bail!("[{section_key}.transport] is already configured as '{existing}'; use config set -c \"{}\" to switch transports", path.display());
        }
    }

    if section.get("transport").is_none() {
        section.insert("transport", Item::Table(Table::new()));
    }
    let transport = section
        .get_mut("transport")
        .and_then(Item::as_table_like_mut)
        .unwrap();
    transport.insert("type", value("noise"));

    if transport.get("noise").is_none() {
        transport.insert("noise", Item::Table(Table::new()));
    }
    let noise = transport
        .get_mut("noise")
        .and_then(Item::as_table_like_mut)
        .unwrap();
    noise.insert(key.0, value(key.1));

    Ok(())
}

fn generate_token() -> String {
    let mut bytes = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

fn valid_host_port(addr: &str) -> bool {
    // Non-IP hostnames only need a numeric port after the last colon.
    addr.parse::<SocketAddr>().is_ok()
        || addr
            .rsplit_once(':')
            .is_some_and(|(host, port)| !host.is_empty() && port.parse::<u16>().is_ok())
}

fn validate_host_port(addr: &str, flag: &str) -> Result<()> {
    if !valid_host_port(addr) {
        bail!("Invalid {flag} '{addr}': expected host:port");
    }
    Ok(())
}

fn service_exists(doc: &DocumentMut, side: ServiceSide, name: &str) -> bool {
    doc.get(side.key())
        .and_then(|s| s.get("services"))
        .and_then(Item::as_table_like)
        .map(|services| services.get(name).is_some())
        .unwrap_or(false)
}

/// Whether a config key holds a secret; masked in human `config list` output.
fn is_sensitive_key(key: &str) -> bool {
    key.contains("token") || key.contains("private_key") || key.contains("password")
}

fn load_document(path: &Path) -> Result<DocumentMut> {
    match std::fs::read_to_string(path) {
        Ok(s) => s
            .parse::<DocumentMut>()
            .with_context(|| format!("Failed to parse {}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(DocumentMut::new()),
        Err(e) => Err(e).with_context(|| format!("Failed to read {}", path.display())),
    }
}

fn save_document(path: &Path, doc: &DocumentMut) -> Result<()> {
    write_atomic(path, &doc.to_string(), WriteMode::Replace)
        .with_context(|| format!("Failed to write {}", path.display()))
}

fn item_to_json(item: &Item) -> Value {
    match item {
        Item::None => Value::Null,
        Item::Value(v) => value_to_json(v),
        Item::Table(t) => {
            let mut map = Map::new();
            for (k, v) in t.iter() {
                map.insert(k.to_string(), item_to_json(v));
            }
            Value::Object(map)
        }
        Item::ArrayOfTables(a) => Value::Array(
            a.iter()
                .map(|t| {
                    let mut map = Map::new();
                    for (k, v) in t.iter() {
                        map.insert(k.to_string(), item_to_json(v));
                    }
                    Value::Object(map)
                })
                .collect(),
        ),
    }
}

fn value_to_json(v: &toml_edit::Value) -> Value {
    match v {
        toml_edit::Value::String(s) => Value::String(s.value().clone()),
        toml_edit::Value::Integer(i) => json!(i.value()),
        toml_edit::Value::Float(f) => serde_json::Number::from_f64(*f.value())
            .map(Value::Number)
            .unwrap_or(Value::Null),
        toml_edit::Value::Boolean(b) => json!(b.value()),
        toml_edit::Value::Datetime(d) => Value::String(d.value().to_string()),
        toml_edit::Value::Array(a) => Value::Array(a.iter().map(value_to_json).collect()),
        toml_edit::Value::InlineTable(t) => {
            let mut map = Map::new();
            for (k, v) in t.iter() {
                map.insert(k.to_string(), value_to_json(v));
            }
            Value::Object(map)
        }
    }
}

const CONFIG_SKELETON: &str = r#"# rathole-x configuration file
#
# Each rathole-x process runs exactly one role: client or server. Use separate
# configs and processes for both roles; a legacy dual-section config requires
# an explicit `rathole-x run --client` or `rathole-x run --server`.
#
# Point a client at its server once, then add services:
#   rathole-x config set --client --remote-addr <SERVER:PORT>
#   rathole-x config add --client "name:my-service;local:<HOST:PORT>"
#   rathole-x config add --server "name:my-service;bind:<HOST:PORT>"
#
# ---------------------------------------------------------------------------
# Client side: connect to a rathole server and expose local services through it
# ---------------------------------------------------------------------------
#
# [client]
# remote_addr = "example.com:2333"   # control channel address of the server
# # default_token = "secret"         # default token for every client service
# # heartbeat_timeout = 40           # seconds before the control channel is declared dead
# # retry_interval = 1               # seconds between reconnection attempts
#
# # Optional transport configuration (default is plain TCP):
# # [client.transport]
# # type = "noise"                   # tcp | tls | noise | websocket
# # [client.transport.noise]
# # remote_public_key = "..."        # the server's noise public key
#
# [client.services.my-service]
# local_addr = "127.0.0.1:80"        # local address the traffic is forwarded to
# # token = "secret"                 # overrides default_token
# # type = "tcp"                     # tcp (default) or udp
#
# ---------------------------------------------------------------------------
# Server side: accept clients and publish their services
# ---------------------------------------------------------------------------
#
# [server]
# bind_addr = "0.0.0.0:2333"         # control channel bind address
# # default_token = "secret"         # default token for every server service
# # heartbeat_interval = 30          # seconds between heartbeats
#
# # Optional transport configuration (default is plain TCP):
# # [server.transport]
# # type = "noise"                   # tcp | tls | noise | websocket
# # [server.transport.noise]
# # local_private_key = "..."        # generate with: rathole-x genkey
#
# [server.services.my-service]
# bind_addr = "0.0.0.0:80"           # address the service is published on
# # token = "secret"                 # overrides default_token
# # type = "tcp"                     # tcp (default) or udp
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_installations_never_invent_a_default_or_share_a_config() {
        let dir = std::env::temp_dir().join(format!("rx-names-{:016x}", rand::random::<u64>()));
        let laptop = dir.join("my_thinkpad.toml");
        let relay = dir.join("relay.toml");
        assert!(service_config_path(None, None).is_err());
        assert!(service_config_path(Some("version"), None).is_err());
        assert!(service_config_path(Some("my_thinkpad"), Some(&relay)).is_err());
        assert!(service_config_path(None, Some(&dir.join("home.conf"))).is_err());
        assert!(!dir.exists());
        assert_eq!(
            service_config_path(Some("my_thinkpad"), None).unwrap().1,
            config_dir().join("my_thinkpad.toml")
        );
        assert_eq!(
            service_config_path(None, Some(&laptop)).unwrap(),
            ("my_thinkpad".into(), laptop.clone())
        );

        ensure_role_config(&laptop, ServiceRole::Client).unwrap();
        ensure_role_config(&relay, ServiceRole::Server).unwrap();
        assert!(!dir.join("default.toml").exists());
        let before = std::fs::read(&laptop).unwrap();
        assert!(ensure_role_config(&laptop, ServiceRole::Server).is_err());
        assert!(!ensure_role_config(&laptop, ServiceRole::Client).unwrap());
        assert_eq!(std::fs::read(&laptop).unwrap(), before);

        let registered = [InstalledService {
            name: "my_thinkpad".into(),
            role: ServiceRole::Client,
            config: laptop.clone(),
            #[cfg(windows)]
            executable: dir.join("rathole-x.exe"),
        }];
        assert_eq!(select_service(&registered, None).unwrap().config, laptop);
        assert!(check_install_target("my_thinkpad", &relay, &registered).is_err());
        assert!(check_install_target("relay", &laptop, &registered).is_err());
        assert!(select_service(&registered, Some("relay")).is_err());
        assert_eq!(
            uninstalled_configs(&dir, &registered).unwrap(),
            [("relay".into(), ServiceRole::Server)]
        );
        let (name, path, target) = uninstall_target(&registered, None, None).unwrap();
        assert_eq!(name, "my_thinkpad");
        assert_eq!(path, laptop);
        assert_eq!(target.unwrap().role, ServiceRole::Client);
        assert!(uninstall_target(&registered, Some("my_thinkpad"), Some(&relay)).is_err());
        assert!(
            uninstall_target(&registered, None, Some(&dir.join("other/my_thinkpad.toml"))).is_err()
        );
        assert!(uninstall_target(&[], None, None).is_err());
        assert!(uninstall_target(&[], None, Some(&relay))
            .unwrap()
            .2
            .is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn role_configs_parse() {
        let server: crate::config::Config =
            toml::from_str(DEFAULT_SERVER_CONFIG).expect("server config must parse");
        assert!(server.server.is_some(), "server config defines [server]");
        assert!(server.client.is_none(), "server config has no [client]");
        assert!(server.server.unwrap().services.is_empty());

        let client: crate::config::Config =
            toml::from_str(DEFAULT_CLIENT_CONFIG).expect("client config must parse");
        assert!(client.client.is_some(), "client config defines [client]");
        assert!(client.server.is_none(), "client config has no [server]");
        assert!(client.client.unwrap().services.is_empty());
    }

    #[test]
    fn ensure_role_config_creates_then_validates() {
        let dir = std::env::temp_dir().join("rathole-x-install-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let _ = std::fs::remove_file(&path);

        assert!(ensure_role_config(&path, ServiceRole::Server).expect("creates config"));
        assert!(
            !ensure_role_config(&path, ServiceRole::Server).expect("idempotent on valid config")
        );

        // Corrupt the config: must now fail validation instead of overwriting
        std::fs::write(&path, "not [valid toml").unwrap();
        assert!(ensure_role_config(&path, ServiceRole::Server).is_err());

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn import_client_config_applies_supported_fields() {
        let dir =
            std::env::temp_dir().join(format!("rathole-x-import-client-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("new.toml");
        let source = dir.join("old.toml");
        std::fs::write(
            &source,
            r#"
[client]
remote_addr = "203.0.113.9:2333"
retry_interval = 7
default_token = "fallback-token"
mystery_field = 1

[client.transport]
type = "tcp"
[client.transport.tcp]
nodelay = false
mystery_tcp = true

[client.services.web]
local_addr = "127.0.0.1:8080"
token = "web-token"
nodelay = true
weird = 42

[client.services.udp_svc]
type = "udp"
local_addr = "127.0.0.1:5353"
"#,
        )
        .unwrap();

        let args = ImportArgs {
            source: source.clone(),
            config: Some(target.clone()),
            name: None,
            json: true,
        };
        let result = run_import(&args, &target).expect("import succeeds");

        assert_eq!(result["side"], "client");
        let fields: Vec<&str> = result["applied"]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(fields.contains(&"remote_addr"));
        assert!(fields.contains(&"retry_interval"));
        assert!(fields.contains(&"default_token"));
        assert!(result["applied"]["transport"].as_bool().unwrap());
        assert_eq!(result["applied"]["services"], json!(["web", "udp_svc"]));
        let ignored: Vec<&str> = result["ignored"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(ignored.contains(&"client.mystery_field"), "{ignored:?}");
        assert!(
            ignored.contains(&"client.transport.tcp.mystery_tcp"),
            "{ignored:?}"
        );
        assert!(
            ignored.contains(&"client.services.web.weird"),
            "{ignored:?}"
        );

        // The written file parses and carries the imported values.
        let written = std::fs::read_to_string(&target).unwrap();
        let cfg: crate::config::Config = toml::from_str(&written).unwrap();
        let client = cfg.client.unwrap();
        assert_eq!(client.remote_addr, "203.0.113.9:2333");
        assert_eq!(client.retry_interval, 7);
        assert!(!client.transport.tcp.nodelay);
        let web = client.services.get("web").unwrap();
        assert_eq!(web.local_addr, "127.0.0.1:8080");
        assert_eq!(web.nodelay, Some(true));
        let udp = client.services.get("udp_svc").unwrap();
        assert_eq!(udp.service_type, crate::config::ServiceType::Udp);
        // udp_svc carries no token; the imported default_token covers it.
        assert_eq!(udp.token, None);

        // A second import is a no-op for entries: all reported existing.
        let result2 = run_import(&args, &target).expect("second import succeeds");
        assert_eq!(
            result2["skipped"]["existing_services"],
            json!(["web", "udp_svc"])
        );
        assert!(result2["applied"]["services"]
            .as_array()
            .unwrap()
            .is_empty());

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn import_reports_skipped_existing_and_invalid_entries() {
        let dir =
            std::env::temp_dir().join(format!("rathole-x-import-skip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("target.toml");
        std::fs::write(
            &target,
            "[client]\nremote_addr = \"127.0.0.1:2333\"\n\n[client.services.keep]\nlocal_addr = \"127.0.0.1:9000\"\ntoken = \"t\"\n",
        )
        .unwrap();
        let source = dir.join("old.toml");
        std::fs::write(
            &source,
            r#"
[client]
remote_addr = "203.0.113.9:2333"
retry_interval = 0
prefer_ipv6 = "yes"

[client.services.keep]
local_addr = "127.0.0.1:1"
token = "t"

[client.services.noaddr]
token = "t"

[client.services.notoken]
local_addr = "127.0.0.1:2"

[client.services.badtype]
type = "quic"
local_addr = "127.0.0.1:3"
token = "t"

[client.services."bad name"]
local_addr = "127.0.0.1:4"
token = "t"
"#,
        )
        .unwrap();

        let args = ImportArgs {
            source,
            config: Some(target.clone()),
            name: None,
            json: true,
        };
        let result = run_import(&args, &target).expect("import succeeds");

        assert_eq!(result["skipped"]["existing_services"], json!(["keep"]));
        let invalid: Vec<&str> = result["skipped"]["invalid_services"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["name"].as_str().unwrap())
            .collect();
        assert_eq!(invalid, ["noaddr", "notoken", "badtype", "bad name"]);
        // Preserve the structured reason used by import clients.
        assert_eq!(
            result["skipped"]["invalid_services"][3]["reason"],
            "Invalid service name 'bad name': use letters, digits, '-' or '_' only"
        );
        assert_eq!(
            result["ignored"],
            json!([
                "client.prefer_ipv6 (unexpected value type)",
                "client.retry_interval (must be greater than 0)"
            ])
        );
        assert!(result["applied"]["services"].as_array().unwrap().is_empty());

        // The pre-existing entry is untouched.
        let written = std::fs::read_to_string(&target).unwrap();
        let cfg: crate::config::Config = toml::from_str(&written).unwrap();
        let keep = cfg.client.unwrap().services.get("keep").unwrap().clone();
        assert_eq!(keep.local_addr, "127.0.0.1:9000");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn import_rejects_role_mismatch_and_dual_section_source() {
        let dir =
            std::env::temp_dir().join(format!("rathole-x-import-role-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let client_target = dir.join("client.toml");
        std::fs::write(
            &client_target,
            "[client]\nremote_addr = \"127.0.0.1:2333\"\n\n[client.services]\n",
        )
        .unwrap();
        let server_source = dir.join("server-old.toml");
        std::fs::write(
            &server_source,
            "[server]\nbind_addr = \"0.0.0.0:2333\"\n\n[server.services.web]\nbind_addr = \"0.0.0.0:8080\"\ntoken = \"t\"\n",
        )
        .unwrap();

        let args = ImportArgs {
            source: server_source.clone(),
            config: Some(client_target.clone()),
            name: None,
            json: true,
        };
        let err = run_import(&args, &client_target).expect_err("role mismatch");
        assert!(
            format!("{err:#}").contains("cannot import a server config"),
            "{err:#}"
        );

        let dual = dir.join("dual.toml");
        std::fs::write(
            &dual,
            "[client]\nremote_addr = \"127.0.0.1:1\"\n[client.services]\n[server]\nbind_addr = \"0.0.0.0:1\"\n[server.services]\n",
        )
        .unwrap();
        let args2 = ImportArgs {
            source: dual,
            config: Some(client_target.clone()),
            name: None,
            json: true,
        };
        assert!(run_import(&args2, &client_target).is_err());

        // Happy path: server import into a fresh target.
        let server_target = dir.join("server.toml");
        let args3 = ImportArgs {
            source: server_source,
            config: Some(server_target.clone()),
            name: None,
            json: true,
        };
        let result = run_import(&args3, &server_target).expect("server import");
        assert_eq!(result["side"], "server");
        assert_eq!(result["applied"]["services"], json!(["web"]));
        let cfg: crate::config::Config =
            toml::from_str(&std::fs::read_to_string(&server_target).unwrap()).unwrap();
        let server = cfg.server.unwrap();
        assert_eq!(server.bind_addr, "0.0.0.0:2333");
        assert_eq!(
            server.services.get("web").unwrap().bind_addr,
            "0.0.0.0:8080"
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    // Windows-oriented permission probe: set_readonly(false) is the point
    // of the test; the Unix world-writable side effect is irrelevant here.
    #[allow(clippy::permissions_set_readonly_false)]
    fn writability_probe_reflects_permissions() {
        let dir = std::env::temp_dir().join("rathole-x-writable-test");
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("config.toml");
        // Clear a read-only leftover from a previous failed run
        #[cfg(windows)]
        {
            if let Ok(md) = std::fs::metadata(&config) {
                let mut perms = md.permissions();
                perms.set_readonly(false);
                let _ = std::fs::set_permissions(&config, perms);
            }
        }
        std::fs::write(
            &config,
            "[server]\nbind_addr = \"0.0.0.0:1\"\n[server.services]\n",
        )
        .unwrap();

        // Existing writable file: probe succeeds
        assert!(writable_by_current_user(&config));

        // Read-only attribute blocks writes on Windows (best-effort check)
        #[cfg(windows)]
        {
            let md = std::fs::metadata(&config).unwrap();
            let mut perms = md.permissions();
            perms.set_readonly(true);
            std::fs::set_permissions(&config, perms).unwrap();
            assert!(
                !writable_by_current_user(&config),
                "read-only file not writable"
            );
            // Restore writability so the cleanup below (and the next test
            // run) can delete the file
            let mut perms = std::fs::metadata(&config).unwrap().permissions();
            perms.set_readonly(false);
            std::fs::set_permissions(&config, perms).unwrap();
        }

        // Missing file: directory probe
        let missing = dir.join("missing.toml");
        assert!(writable_by_current_user(&missing));
        let nested = dir.join("new").join("config.toml");
        assert!(writable_by_current_user(&nested));
        assert!(!nested.parent().unwrap().exists());

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn version_compat_gate() {
        let dir = std::env::temp_dir().join("rathole-x-ver-test");
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("config.toml");
        let auth = dir.join("version.toml");
        let _ = std::fs::remove_file(&auth);

        // No policy file: no restriction
        check_version_compat(&config).unwrap();

        // No version stamp (legacy policy): no restriction
        std::fs::write(&auth, "# legacy stamp file\n").unwrap();
        check_version_compat(&config).unwrap();

        // Matching major version: allowed
        let major = crate::cli::major_version();
        std::fs::write(&auth, format!("version = {}\n", major)).unwrap();
        check_version_compat(&config).unwrap();

        // Mismatched major version: refused
        std::fs::write(&auth, format!("version = {}\n", major + 1)).unwrap();
        assert!(check_version_compat(&config).is_err());

        // Corrupt policy: no restriction (install owns the file)
        std::fs::write(&auth, "not [valid").unwrap();
        check_version_compat(&config).unwrap();

        std::fs::remove_file(&auth).ok();
    }

    #[test]
    fn parse_spec_accepts_and_rejects() {
        // Valid client spec
        let s = parse_spec("name:nas;local:127.0.0.1:22;type:tcp", ServiceSide::Client).unwrap();
        assert_eq!(s.name, "nas");
        assert_eq!(s.address, "127.0.0.1:22");
        assert!(!s.udp);

        // The control channel server is not a spec key: one client config
        // connects to one server, set once via `config set --remote-addr`
        assert!(parse_spec(
            "name:x;server:srv.com:2333;local:1.2.3.4:80",
            ServiceSide::Client
        )
        .is_err());
        assert!(parse_spec(
            "name:x;remote:srv.com:2333;local:1.2.3.4:80",
            ServiceSide::Client
        )
        .is_err());

        // Valid server spec, udp, auto token
        let s = parse_spec("name:dns;bind:0.0.0.0:53;type:udp", ServiceSide::Server).unwrap();
        assert!(s.udp);
        assert_eq!(s.address, "0.0.0.0:53");
        assert!(s.generated);

        // Missing name
        assert!(parse_spec("local:1.2.3.4:80", ServiceSide::Client).is_err());
        // Unknown key
        assert!(parse_spec("name:x;nope:y", ServiceSide::Client).is_err());
        // Client key on server side
        assert!(parse_spec("name:x;local:1.2.3.4:80", ServiceSide::Server).is_err());
        // Bad addr
        assert!(parse_spec("name:x;local:not-a-port", ServiceSide::Client).is_err());
        // Server spec without bind
        assert!(parse_spec("name:x", ServiceSide::Server).is_err());
    }

    #[test]
    fn per_service_remote_addr_is_rejected() {
        // Upstream alignment: one client config connects to one server, so
        // a per-service remote_addr is an unknown field, not an override
        let toml = r#"
[client]
remote_addr = "srv-a.com:2333"

[client.services]

[client.services.multi]
local_addr = "127.0.0.1:22"
remote_addr = "srv-b.com:2333"
token = "t"
"#;
        assert!(toml::from_str::<crate::config::Config>(toml).is_err());
    }

    #[test]
    fn first_client_add_previews_without_writing_and_rechecks_before_commit() {
        let dir = std::env::temp_dir().join(format!("rathole-wizard-{}", rand::random::<u64>()));
        let path = dir.join("home.toml");
        ensure_role_config(&path, ServiceRole::Client).unwrap();
        let plan = AddPlan {
            side: ServiceSide::Client,
            control_addr: Some("relay.example.com:2333".into()),
            noise: NoisePlan::None,
            entries: vec![
                AddEntry::new("ssh", "127.0.0.1:22", false, Some("shared".into())),
                AddEntry::new("game", "127.0.0.1:7777", true, None),
            ],
        };
        let mut preview = load_document(&path).unwrap();
        plan.stage(&mut preview, &path).unwrap();
        crate::Config::validate(&preview.to_string()).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            DEFAULT_CLIENT_CONFIG
        );

        // A different terminal set the destination while the user was
        // reviewing the preview. Don't silently send traffic to either host.
        run_set(
            &SetArgs {
                remote_addr: Some("other.example.com:2333".into()),
                json: true,
                ..Default::default()
            },
            &path,
        )
        .unwrap();
        assert!(plan.save(&path).is_err());
        let current = load_document(&path).unwrap();
        assert_eq!(
            current["client"]["remote_addr"].as_str(),
            Some("other.example.com:2333")
        );
        assert!(list_services(&path).unwrap().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn json_add_reports_generated_credentials_only_for_the_entries_that_need_them() {
        let dir = std::env::temp_dir().join(format!("rathole-add-json-{}", rand::random::<u64>()));
        let path = dir.join("relay.toml");
        let mut args = AddArgs {
            json: true,
            entry: Some("ssh".into()),
            bind_addr: Some("127.0.0.1:2222".into()),
            ..Default::default()
        };
        let first = add_from_flags(&args, &path).unwrap();
        assert_eq!(first["name"], "ssh");
        assert_eq!(first["generated"]["token"], first["service"]["token"]);
        assert!(first["generated"]["token"]
            .as_str()
            .is_some_and(|t| !t.is_empty()));
        args.bind_addr = None;
        args.entry = None;
        args.server_specs = vec![
            "name:game;bind:127.0.0.1:2222;type:udp;token:shared".into(),
            "name:other;bind:127.0.0.1:8080".into(),
        ];
        let batch = add_from_flags(&args, &path).unwrap();
        let rows = &batch["services"];
        assert_eq!(rows[0]["service"]["type"], "udp");
        assert_eq!(rows[0]["generated"], json!({}));
        let saved = load_document(&path).unwrap();
        let services = &saved["server"]["services"];
        assert_eq!(services["game"]["token"].as_str(), Some("shared"));
        assert_eq!(
            services["other"]["token"].as_str(),
            rows[1]["generated"]["token"].as_str()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn add_single_requires_preset_remote() {
        let dir = std::env::temp_dir().join("rathole-x-add-remote-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        // A [client] section without remote_addr: the control channel server
        // has a single write path (`config set --client --remote-addr`)
        std::fs::write(&path, "[client]\n[client.services]\n").unwrap();
        let before = std::fs::read_to_string(&path).unwrap();

        let args = AddArgs {
            entry: Some("bar".to_string()),
            local_addr: Some("127.0.0.1:80".to_string()),
            yes: true,
            ..Default::default()
        };
        let err = add_from_flags(&args, &path).unwrap_err();
        assert!(
            format!("{:#}", err).contains("config set --client --remote-addr"),
            "the failure must name the fix: {:#}",
            err
        );
        assert_eq!(
            before,
            std::fs::read_to_string(&path).unwrap(),
            "a rejected add must leave the file untouched"
        );

        // With the server set (config set owns the field), the add succeeds
        // and never rewrites remote_addr
        std::fs::write(
            &path,
            "[client]\nremote_addr = \"srv-a.com:2333\"\n[client.services]\n",
        )
        .unwrap();
        assert!(add_from_flags(&args, &path).is_ok());
        let after = std::fs::read_to_string(&path).unwrap();
        assert!(after.contains("remote_addr = \"srv-a.com:2333\""));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn add_batch_rejects_server_spec_key() {
        // The `server:` spec key is gone: one client config connects to one
        // server, set once per config via `config set --client --remote-addr`
        let dir = std::env::temp_dir().join("rathole-x-batch-remote-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let _ = std::fs::remove_file(&path);

        let args = AddArgs {
            client_specs: vec!["name:a;server:srv-a.com:2333;local:127.0.0.1:22".to_string()],
            yes: true,
            ..Default::default()
        };
        let err = add_from_flags(&args, &path).unwrap_err();
        let message = format!("{err:#}");
        assert!(
            message.contains("spec key is gone")
                && message.contains("config set --client --remote-addr"),
            "the failure must point at config set: {message}"
        );
        assert!(!path.exists(), "a failed batch must not create the file");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn add_single_duplicate_is_side_effect_free() {
        let dir = std::env::temp_dir().join("rathole-x-add-dup-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(
            &path,
            "[server]\nbind_addr = \"0.0.0.0:2333\"\n\
             [server.transport]\ntype = \"noise\"\n\
             [server.transport.noise]\nlocal_private_key = \"ORIGINAL\"\n\
             [server.services.mysvc]\nbind_addr = \"0.0.0.0:8080\"\ntoken = \"t\"\n",
        )
        .unwrap();
        let before = std::fs::read_to_string(&path).unwrap();

        // Re-adding the same service with --noise would rotate the private
        // key if the duplicate check ran after the write
        let args = AddArgs {
            entry: Some("mysvc".to_string()),
            bind_addr: Some("0.0.0.0:9090".to_string()),
            noise: true,
            yes: true,
            ..Default::default()
        };
        assert!(
            add_from_flags(&args, &path).is_err(),
            "duplicate name must fail"
        );
        let after = std::fs::read_to_string(&path).unwrap();
        assert_eq!(before, after, "a failed add must leave the file untouched");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn add_batch_rejects_internal_duplicates() {
        let dir = std::env::temp_dir().join("rathole-x-batch-dup-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        // Client adds require a preset remote_addr (config set owns it)
        std::fs::write(
            &path,
            "[client]\nremote_addr = \"srv.com:2333\"\n[client.services]\n",
        )
        .unwrap();
        let before = std::fs::read_to_string(&path).unwrap();

        let args = AddArgs {
            client_specs: vec![
                "name:dup;local:127.0.0.1:8001".to_string(),
                "name:dup;local:127.0.0.1:8002".to_string(),
            ],
            yes: true,
            ..Default::default()
        };
        let err = add_from_flags(&args, &path).unwrap_err();
        assert!(
            format!("{err:#}").contains("duplicate client entry `dup`"),
            "duplicate names in one batch must fail: {:#}",
            err
        );
        assert_eq!(
            before,
            std::fs::read_to_string(&path).unwrap(),
            "a failed batch must not write"
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn infer_side_prefers_flags_then_config_role() {
        // Flags win
        let args = AddArgs {
            local_addr: Some("127.0.0.1:22".to_string()),
            ..Default::default()
        };
        assert_eq!(infer_side(&args, None).unwrap(), Some(ServiceSide::Client));
        let args = AddArgs {
            bind_addr: Some("0.0.0.0:80".to_string()),
            ..Default::default()
        };
        assert_eq!(infer_side(&args, None).unwrap(), Some(ServiceSide::Server));

        // Conflicting flags are an error
        let args = AddArgs {
            local_addr: Some("127.0.0.1:22".to_string()),
            bind_addr: Some("0.0.0.0:80".to_string()),
            ..Default::default()
        };
        assert!(infer_side(&args, None).is_err());

        // No flags: the config's declared role decides
        let args = AddArgs::default();
        let client_doc: DocumentMut = "[client]\nremote_addr = \"srv:2333\"\n[client.services]\n"
            .parse()
            .unwrap();
        assert_eq!(
            infer_side(&args, Some(&client_doc)).unwrap(),
            Some(ServiceSide::Client)
        );
        let server_doc: DocumentMut = "[server]\nbind_addr = \"0.0.0.0:2333\"\n[server.services]\n"
            .parse()
            .unwrap();
        assert_eq!(
            infer_side(&args, Some(&server_doc)).unwrap(),
            Some(ServiceSide::Server)
        );

        // Role-less or missing config: undecided (caller prompts or errors)
        let empty_doc = DocumentMut::new();
        assert_eq!(infer_side(&args, Some(&empty_doc)).unwrap(), None);
        assert_eq!(infer_side(&args, None).unwrap(), None);

        // Dual-section config: the split-files guidance error
        let dual_doc: DocumentMut = "[client]\nremote_addr = \"srv:2333\"\n[client.services]\n\
                                     [server]\nbind_addr = \"0.0.0.0:2333\"\n[server.services]\n"
            .parse()
            .unwrap();
        let err = infer_side(&args, Some(&dual_doc)).unwrap_err();
        assert!(format!("{err:#}").contains("both [client] and [server]"));
    }

    #[test]
    fn set_infers_side_from_config_role() {
        let dir = std::env::temp_dir().join("rathole-x-set-infer-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");

        // Role pinned by the config: no --client/--server needed
        std::fs::write(
            &path,
            "[client]\nremote_addr = \"srv:2333\"\n[client.services]\n",
        )
        .unwrap();
        let args = SetArgs {
            heartbeat_timeout: Some(50),
            ..Default::default()
        };
        run_set(&args, &path).unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("heartbeat_timeout = 50"));

        // Wrong-side fields are still validated against the inferred role
        let args = SetArgs {
            bind_addr: Some("0.0.0.0:2333".to_string()),
            ..Default::default()
        };
        let err = run_set(&args, &path).unwrap_err();
        assert!(format!("{err:#}").contains("--bind-addr is a [server] field"));

        // Dual-section config: guidance error, not a guess
        std::fs::write(
            &path,
            "[client]\nremote_addr = \"srv:2333\"\n[client.services]\n\
             [server]\nbind_addr = \"0.0.0.0:2333\"\n[server.services]\n",
        )
        .unwrap();
        let args = SetArgs {
            heartbeat_timeout: Some(50),
            ..Default::default()
        };
        assert!(run_set(&args, &path).is_err());

        // No config, no flag: side undecidable
        std::fs::remove_file(&path).ok();
        let err = run_set(&args, &path).unwrap_err();
        assert!(format!("{err:#}").contains("--client or --server"));

        std::fs::remove_dir_all(&dir).ok();
    }
}
