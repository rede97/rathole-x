//! `rathole-x status`: show the system service state and the configuration
//! as a compact tree. `--json` emits the same information machine-readably.

use std::path::Path;

use anyhow::Result;
use serde_json::{json, Map, Value};

use crate::cli::StatusArgs;
use crate::config::{ClientConfig, Config, ServerConfig, TransportType};
use crate::runtime_status::{RuntimeServiceSnapshot, RuntimeSnapshot, ServerListenerState};

use crate::output::Style::{self, Command, Error, Muted, Success, Warning};

// Defaults from config.rs; non-default values are surfaced explicitly.
const DEFAULT_HEARTBEAT_TIMEOUT: u64 = 40;
const DEFAULT_RETRY_INTERVAL: u64 = 1;
const DEFAULT_HEARTBEAT_INTERVAL: u64 = 30;

struct Node {
    label: String,
    children: Vec<Node>,
}

impl Node {
    fn new(label: String) -> Node {
        Node {
            label,
            children: Vec::new(),
        }
    }

    fn leaf(&mut self, label: String) {
        self.children.push(Node::new(label));
    }
}

fn colorize(text: &str, style: Style) -> String {
    style.paint(text).to_string()
}

fn process_style(state: &str) -> Style {
    match state {
        "Running" => Success,
        "Stopped" | "Failed" => Error,
        _ => Warning,
    }
}

fn render_tree(node: &Node, prefix: &str, is_last: bool, out: &mut String) {
    let branch = if is_last { "└── " } else { "├── " };
    out.push_str(prefix);
    out.push_str(branch);
    out.push_str(&node.label);
    out.push('\n');
    let child_prefix = format!("{}{}", prefix, if is_last { "    " } else { "│   " });
    for (i, child) in node.children.iter().enumerate() {
        render_tree(child, &child_prefix, i + 1 == node.children.len(), out);
    }
}

fn mask() -> &'static str {
    "••••"
}

fn transport_label(t: &crate::config::TransportConfig) -> String {
    match t.transport_type {
        TransportType::Tcp => "tcp".to_owned(),
        TransportType::Tls => "tls".to_owned(),
        TransportType::Noise => "noise".to_owned(),
        TransportType::Websocket => "websocket".to_owned(),
    }
}

fn transport_detail(t: &crate::config::TransportConfig) -> Option<String> {
    match t.transport_type {
        TransportType::Noise => {
            if t.noise
                .as_ref()
                .map(|n| n.local_private_key.is_some())
                .unwrap_or(false)
            {
                Some(format!("local key {}", mask()))
            } else if t
                .noise
                .as_ref()
                .map(|n| n.remote_public_key.is_some())
                .unwrap_or(false)
            {
                Some(format!("remote key {}", mask()))
            } else {
                None
            }
        }
        TransportType::Tls => t.tls.as_ref().and_then(|tls| {
            tls.pkcs12
                .as_ref()
                .map(|p| format!("pkcs12 {}", p))
                .or_else(|| {
                    tls.trusted_root
                        .as_ref()
                        .map(|r| format!("trusted_root {}", r))
                })
        }),
        TransportType::Websocket => t.websocket.as_ref().map(|w| format!("tls = {}", w.tls)),
        TransportType::Tcp => None,
    }
}

fn forward_protocol(protocol: crate::config::ServiceType) -> &'static str {
    match protocol {
        crate::config::ServiceType::Tcp => "tcp",
        crate::config::ServiceType::Udp => "udp",
    }
}

fn status_badge(ok: bool) -> String {
    let text = if ok { "status: ok" } else { "status: error" };
    colorize(text, if ok { Success } else { Error })
}

/// A real runtime state that is neither healthy nor an error: transitional
/// states (connecting, retrying, pending) and idle ones (waiting, stopped)
/// are yellow/dim, never the red "error" reserved for actual failures.
fn state_badge(text: &str, code: Style) -> String {
    colorize(&format!("status: {text}"), code)
}

/// No runtime endpoint (Linux, old binary, stopped service): the state is
/// unknown, not an error.
fn status_unknown() -> String {
    colorize("status: unknown", Warning)
}

fn client_service_detail(runtime: Option<&RuntimeSnapshot>, name: &str) -> String {
    let Some(snapshot) = runtime else {
        return format!(" [{}]", status_unknown());
    };
    let badge = match snapshot.services.get(name) {
        Some(RuntimeServiceSnapshot::Client {
            state: crate::runtime_status::ClientControlState::Connected,
            ..
        }) => status_badge(true),
        Some(RuntimeServiceSnapshot::Client {
            state: crate::runtime_status::ClientControlState::Connecting,
            ..
        }) => state_badge("connecting", Warning),
        Some(RuntimeServiceSnapshot::Client {
            state: crate::runtime_status::ClientControlState::Retrying,
            ..
        }) => state_badge("retrying", Warning),
        Some(RuntimeServiceSnapshot::Client {
            state: crate::runtime_status::ClientControlState::Stopped,
            ..
        }) => state_badge("stopped", Muted),
        // Configured but absent from the runtime snapshot (hot-reload window),
        // or a runtime entry of the other role: transitional, not an error.
        None | Some(RuntimeServiceSnapshot::Server { .. }) => status_unknown(),
    };
    format!(" [{}]", badge)
}

fn server_service_detail(runtime: Option<&RuntimeSnapshot>, name: &str) -> String {
    let Some(snapshot) = runtime else {
        return format!(" [{}]", status_unknown());
    };
    let badge = match snapshot.services.get(name) {
        Some(RuntimeServiceSnapshot::Server {
            state: crate::runtime_status::ServerControlState::Connected,
            control_channel_source,
            ..
        }) => format!(
            "{}{}",
            status_badge(true),
            control_channel_source
                .map(|address| format!(" [client: {}]", address))
                .unwrap_or_default()
        ),
        // A server service with no client connected yet is idle, not broken.
        Some(RuntimeServiceSnapshot::Server {
            state: crate::runtime_status::ServerControlState::Waiting,
            ..
        }) => state_badge("waiting", Warning),
        Some(RuntimeServiceSnapshot::Server {
            state: crate::runtime_status::ServerControlState::Stopped,
            ..
        }) => state_badge("stopped", Muted),
        None | Some(RuntimeServiceSnapshot::Client { .. }) => status_unknown(),
    };
    format!(" [{}]", badge)
}

fn client_remote_detail(runtime: Option<&RuntimeSnapshot>) -> String {
    let Some(snapshot) = runtime else {
        return format!(" [{}]", status_unknown());
    };
    let mut connecting = false;
    let mut stopped = false;
    let connected = snapshot
        .services
        .values()
        .find_map(|service| match service {
            RuntimeServiceSnapshot::Client {
                state: crate::runtime_status::ClientControlState::Connected,
                resolved_control_target,
                ..
            } => *resolved_control_target,
            RuntimeServiceSnapshot::Client {
                state:
                    crate::runtime_status::ClientControlState::Connecting
                    | crate::runtime_status::ClientControlState::Retrying,
                ..
            } => {
                connecting = true;
                None
            }
            RuntimeServiceSnapshot::Client {
                state: crate::runtime_status::ClientControlState::Stopped,
                ..
            } => {
                stopped = true;
                None
            }
            _ => None,
        });
    match connected {
        Some(address) => format!(" [{}] [resolved: {}]", status_badge(true), address),
        None if connecting => format!(" [{}]", state_badge("connecting", Warning)),
        None if stopped => format!(" [{}]", state_badge("stopped", Muted)),
        // A client with no services configured is idle, not broken.
        None => format!(" [{}]", status_unknown()),
    }
}

fn server_bind_detail(runtime: Option<&RuntimeSnapshot>) -> String {
    let Some(snapshot) = runtime else {
        return format!(" [{}]", status_unknown());
    };
    let badge = match snapshot.server_listener.as_ref().map(|l| &l.state) {
        Some(ServerListenerState::Listening) => status_badge(true),
        Some(ServerListenerState::Pending) => state_badge("pending", Warning),
        Some(ServerListenerState::Error) => status_badge(false),
        Some(ServerListenerState::Stopped) => state_badge("stopped", Muted),
        None => status_unknown(),
    };
    format!(" [{}]", badge)
}

fn client_node(c: &ClientConfig, runtime: Option<&RuntimeSnapshot>) -> Node {
    let mut node = Node::new(colorize("[client]", Command));
    node.leaf(format!(
        "remote_addr = {}{}",
        c.remote_addr,
        client_remote_detail(runtime)
    ));
    let transport = format!("transport   = {}", transport_label(&c.transport));
    node.leaf(transport);
    if let Some(detail) = transport_detail(&c.transport) {
        node.leaf(format!("transport detail = {}", colorize(&detail, Muted)));
    }
    if c.prefer_ipv6 == Some(true) {
        node.leaf("prefer_ipv6 = true".to_owned());
    }
    if c.heartbeat_timeout != DEFAULT_HEARTBEAT_TIMEOUT {
        node.leaf(format!("heartbeat_timeout = {}", c.heartbeat_timeout));
    }
    if c.retry_interval != DEFAULT_RETRY_INTERVAL {
        node.leaf(format!("retry_interval = {}", c.retry_interval));
    }
    if c.default_token.is_some() {
        node.leaf(format!("default_token = {}", mask()));
    }

    let mut services = Node::new(format!("Forwards → local targets ({})", c.services.len()));
    // Config services live in a HashMap with random iteration order; sort by
    // name so the tree and the JSON are identical on every invocation.
    let mut entries: Vec<_> = c.services.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    for (name, s) in entries {
        let mut label = format!(
            "{} → {} [{}]",
            name,
            s.local_addr,
            forward_protocol(s.service_type)
        );
        if s.token.is_some() {
            label.push_str(&format!(" [token {}]", mask()));
        }
        label.push_str(&client_service_detail(runtime, name));
        services.leaf(label);
    }
    node.children.push(services);
    node
}

fn server_node(s: &ServerConfig, runtime: Option<&RuntimeSnapshot>) -> Node {
    let mut node = Node::new(colorize("[server]", Command));
    node.leaf(format!(
        "bind_addr   = {}{}",
        s.bind_addr,
        server_bind_detail(runtime)
    ));
    let transport = format!("transport   = {}", transport_label(&s.transport));
    node.leaf(transport);
    if let Some(detail) = transport_detail(&s.transport) {
        node.leaf(format!("transport detail = {}", colorize(&detail, Muted)));
    }
    if s.heartbeat_interval != DEFAULT_HEARTBEAT_INTERVAL {
        node.leaf(format!("heartbeat_interval = {}", s.heartbeat_interval));
    }
    if s.default_token.is_some() {
        node.leaf(format!("default_token = {}", mask()));
    }

    let mut services = Node::new(format!(
        "Forwards → listening addresses ({})",
        s.services.len()
    ));
    let mut entries: Vec<_> = s.services.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    for (name, svc) in entries {
        let mut label = format!(
            "{} → {} [{}]",
            name,
            svc.bind_addr,
            forward_protocol(svc.service_type)
        );
        if svc.token.is_some() {
            label.push_str(&format!(" [token {}]", mask()));
        }
        label.push_str(&server_service_detail(runtime, name));
        services.leaf(label);
    }
    node.children.push(services);
    node
}

fn auth_info(config_path: &Path) -> (bool, bool) {
    let exists = crate::config_edit::version_path(config_path).exists();
    (
        exists,
        crate::config_edit::writable_by_current_user(config_path),
    )
}

fn runtime_status_for(config_path: &Path) -> (Value, Option<RuntimeSnapshot>, Option<String>) {
    match crate::platform::query_runtime_status(config_path) {
        Ok(snapshot) => match serde_json::to_value(&snapshot) {
            Ok(value) => (value, Some(snapshot), None),
            Err(error) => (
                Value::Null,
                None,
                Some(format!("invalid local snapshot: {}", error)),
            ),
        },
        Err(error) => (
            Value::Null,
            None,
            Some(format!("local endpoint unavailable: {}", error)),
        ),
    }
}

fn print_runtime_human(runtime: Option<&RuntimeSnapshot>) {
    match runtime {
        Some(snapshot) => ui_println!(
            Muted,
            "Runtime: {} (pid {})",
            match snapshot.role {
                crate::runtime_status::RuntimeRole::Client => "client",
                crate::runtime_status::RuntimeRole::Server => "server",
            },
            snapshot.process_id
        ),
        None => println!(
            "{}",
            colorize(
                "Runtime: unavailable. Showing static config only; see --json for the reason.",
                Warning
            )
        ),
    }
}

/// Query the Windows service state. `None` when not installed or unreadable.
#[cfg(windows)]
fn query_windows_service(name: &str) -> Option<(String, Option<u32>)> {
    use windows_service::service::ServiceAccess;
    use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

    let manager =
        ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT).ok()?;
    let service = manager
        .open_service(name, ServiceAccess::QUERY_STATUS)
        .ok()?;
    let status = service.query_status().ok()?;
    Some((format!("{:?}", status.current_state), status.process_id))
}

fn client_json(c: &ClientConfig) -> Value {
    let mut entries: Vec<_> = c.services.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    let services: Map<String, Value> = entries
        .into_iter()
        .map(|(name, s)| {
            (
                name.clone(),
                json!({
                    "local_addr": s.local_addr,
                    "type": forward_protocol(s.service_type),
                    "token_set": s.token.is_some(),
                }),
            )
        })
        .collect();
    json!({
        "remote_addr": c.remote_addr,
        "transport": transport_label(&c.transport),
        "default_token_set": c.default_token.is_some(),
        "services": services,
    })
}

fn server_json(s: &ServerConfig) -> Value {
    let mut entries: Vec<_> = s.services.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    let services: Map<String, Value> = entries
        .into_iter()
        .map(|(name, svc)| {
            (
                name.clone(),
                json!({
                    "bind_addr": svc.bind_addr,
                    "type": forward_protocol(svc.service_type),
                    "token_set": svc.token.is_some(),
                }),
            )
        })
        .collect();
    json!({
        "bind_addr": s.bind_addr,
        "transport": transport_label(&s.transport),
        "default_token_set": s.default_token.is_some(),
        "services": services,
    })
}

/// Query state independently of configuration readability and runtime IPC.
fn service_state_for(service: &crate::platform::InstalledService) -> Option<(String, Option<u32>)> {
    #[cfg(windows)]
    {
        query_windows_service(&crate::platform::scm_name(service.role, &service.name))
    }
    #[cfg(target_os = "linux")]
    {
        crate::platform::query_service_state(service.role.key(), &service.name)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = service;
        None
    }
}

/// Render the full status for one service config.
///
/// `state_known` is false when the SCM state cannot be inferred (a `-c`
/// config outside the service directory): the human output then says
/// "unknown" instead of "not installed" (JSON keeps `state: null`).
fn render_one(
    args: &StatusArgs,
    name: &str,
    config_path: &std::path::Path,
    registered: Option<&crate::platform::InstalledService>,
    state_known: bool,
) -> Result<Value> {
    let service = registered.and_then(service_state_for);
    let read_result = std::fs::read_to_string(config_path);
    let content = read_result.as_ref().ok();
    let parsed: Option<Config> = content.and_then(|c| toml::from_str(c).ok());
    let config_access = match &read_result {
        Ok(_) => "readable",
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => "missing",
        Err(_) => "denied",
    };
    let (auth_file_exists, auth_allows_user) = auth_info(config_path);
    let (runtime, runtime_snapshot, runtime_unavailable) = runtime_status_for(config_path);
    let result = json!({
        "service": {
            "name": name,
            "installed": state_known.then_some(registered.is_some()),
            "role": registered.map(|s| s.role.key()),
            "state": service.as_ref().map(|s| s.0.as_str()),
            "pid": service.as_ref().and_then(|s| s.1),
        },
        "config": {
            "path": config_path,
            "exists": content.is_some(),
            "readable": read_result.is_ok(),
            "access": config_access,
            "valid": parsed.is_some(),
            "auth": {
                "version_file_exists": auth_file_exists,
                "writable_by_user": auth_allows_user,
            },
        },
        "client": parsed.as_ref().and_then(|c| c.client.as_ref()).map(client_json),
        "server": parsed.as_ref().and_then(|c| c.server.as_ref()).map(server_json),
        "runtime": runtime,
        "runtime_availability": {
            "available": runtime_snapshot.is_some(),
            "reason": runtime_unavailable,
        },
    });
    if args.json {
        return Ok(result);
    }

    println!(
        "{}",
        Command.paint(format_args!("rathole-x status · {}", name))
    );
    println!();
    match &service {
        Some((state, pid)) => {
            let colored = process_style(state).paint(state);
            match pid {
                Some(pid) => println!("Service: {} — {} (pid {})", name, colored, pid),
                None => println!("Service: {} — {}", name, colored),
            }
        }
        None if !state_known => ui_println!(
            Muted,
            "Using a standalone file (-c); system service state not queried."
        ),
        None => {
            let label = if registered.is_some() {
                "installed; process state unavailable"
            } else if read_result.is_ok() {
                "not installed; config only"
            } else {
                "not installed"
            };
            println!("Service: {} — {}", name, colorize(label, Warning));
        }
    }
    ui_println!(Muted, "Config: {}", config_path.display());
    ui_println!(
        Muted,
        "Config access: {} | Version stamp: {}",
        if auth_allows_user {
            "writable"
        } else {
            "additional permissions required to write"
        },
        if auth_file_exists { "present" } else { "none" }
    );
    print_runtime_human(runtime_snapshot.as_ref());
    println!();
    match &parsed {
        Some(config) => {
            let mut root = Node::new(colorize("config", Command));
            if let Some(c) = &config.client {
                root.children
                    .push(client_node(c, runtime_snapshot.as_ref()));
            }
            if let Some(s) = &config.server {
                root.children
                    .push(server_node(s, runtime_snapshot.as_ref()));
            }
            let mut out = String::new();
            render_tree(&root, "", true, &mut out);
            print!("{}", out);
            if args.config.is_some() || registered.is_none() {
                ui_println!(
                    Example,
                    "\nAdd a forward: rathole-x guide add -c \"{}\"",
                    config_path.display()
                );
            } else {
                ui_println!(
                    Example,
                    "\nAdd a forward: rathole-x guide add --name {name}"
                );
            }
        }
        None => {
            let hint = match config_access {
                "missing" => "Config file missing. Check the name with rathole-x status or specify a file with -c.",
                "denied" => "Config access denied. Service and runtime information is shown above.",
                _ => "Invalid config. See rathole-x config set --help for settings.",
            };
            println!("{}", colorize(hint, Warning));
        }
    }
    Ok(result)
}

pub fn run_status(args: &StatusArgs) -> Result<Value> {
    let services = crate::config_edit::list_installed_services()?;
    let dir = crate::config_edit::config_dir();
    if let Some(name) = args.service.as_deref().or(args.name.as_deref()) {
        crate::config_edit::validate_service_name(name)?;
        let registered = services
            .iter()
            .find(|s| crate::platform::same_name(&s.name, name));
        let default_path = dir.join(format!("{name}.toml"));
        let path = args
            .config
            .as_deref()
            .or_else(|| registered.map(|s| s.config.as_path()))
            .unwrap_or(&default_path);
        return render_one(args, name, path, registered, true);
    }
    if let Some(config_path) = &args.config {
        let path = std::path::absolute(config_path)?;
        let registered = services
            .iter()
            .find(|s| crate::platform::same_path(&s.config, &path));
        let name = registered
            .map(|s| s.name.as_str())
            .or_else(|| config_path.file_stem().and_then(|s| s.to_str()))
            .unwrap_or("config");
        let known = registered.is_some()
            || path
                .parent()
                .is_some_and(|p| crate::platform::same_path(p, &dir));
        return render_one(args, name, config_path, registered, known);
    }

    let retained = crate::config_edit::uninstalled_configs(&dir, &services)?;
    let arr: Vec<Value> = services
        .iter()
        .map(|service| {
            let svc = service_state_for(service);
            let (runtime, runtime_snapshot, runtime_unavailable) =
                runtime_status_for(&service.config);
            json!({
                "name": service.name,
                "role": service.role.key(),
                "installed": true,
                "config": { "path": service.config },
                "state": svc.as_ref().map(|s| s.0.as_str()),
                "pid": svc.as_ref().and_then(|s| s.1),
                "runtime": runtime,
                "runtime_availability": {
                    "available": runtime_snapshot.is_some(),
                    "reason": runtime_unavailable,
                },
            })
        })
        .collect();
    if !args.json {
        ui_println!(Command, "Local services · Name / role / process / runtime");
        if let Some(first) = services.first() {
            let first = &first.name;
            for (service, detail) in services.iter().zip(&arr) {
                let state = detail["state"]
                    .as_str()
                    .unwrap_or("process state unavailable");
                print!(
                    "  {:16} {:8} {}",
                    service.name,
                    service.role.key(),
                    process_style(state).paint(state)
                );
                if let Some(pid) = detail["pid"].as_u64() {
                    print!(" (pid {pid})");
                }
                let runtime = &detail["runtime"];
                match runtime["services"].as_object() {
                    Some(entries) if entries.is_empty() => {
                        ui_println!(Warning, " | no forwards")
                    }
                    Some(entries) => {
                        let connected = entries
                            .values()
                            .filter(|s| s["state"] == "connected")
                            .count();
                        let tone = if connected == entries.len() {
                            Success
                        } else {
                            Warning
                        };
                        println!(
                            " | forwards connected: {}",
                            tone.paint(format_args!("{connected}/{}", entries.len()))
                        );
                    }
                    None => ui_println!(Warning, " | runtime unavailable"),
                }
            }
            ui_println!(Example, "\nInspect service  rathole-x status {first}");
            ui_println!(
                Example,
                "List forwards    rathole-x config list --name {first}"
            );
            ui_println!(
                Example,
                "Add forwards     rathole-x guide add --name {first}"
            );
        } else {
            ui_println!(Warning, "No installed services. Inspect a standalone file with rathole-x status -c home.toml.");
            ui_println!(
                Example,
                "Run rathole-x guide install to set up the first forward."
            );
            ui_println!(
                Command,
                "To install a system service with flags, choose this host's role:"
            );
            ui_println!(
                Example,
                "  Public host   rathole-x service install server --name relay"
            );
            ui_println!(
                Example,
                "  Private host  rathole-x service install client --name home"
            );
        }
        if !retained.is_empty() {
            ui_println!(
                Muted,
                "\nConfig files without an installed service (not selected automatically):"
            );
            for (name, role) in &retained {
                println!(
                    "  {name}.toml  [{}]  rathole-x status -c \"{}\"",
                    role.key(),
                    dir.join(format!("{name}.toml")).display()
                );
            }
        }
    }
    let uninstalled: Vec<_> = retained
        .iter()
        .map(|(name, role)| {
            json!({
                "name": name, "role": role.key(), "path": dir.join(format!("{name}.toml"))
            })
        })
        .collect();
    Ok(json!({"services": arr, "uninstalled_configs": uninstalled}))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENT_TOML: &str = r#"
[client]
remote_addr = "127.0.0.1:2333"

[client.services.svc]
local_addr = "127.0.0.1:8080"
token = "abc"
"#;

    /// `status -c <file>` renders the given file's config tree even when it
    /// lives outside the service config directory (the SCM state is then
    /// reported as unknown instead of "not installed").
    #[test]
    fn status_config_without_name_renders_file() {
        let dir =
            std::env::temp_dir().join(format!("rathole-x-status-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("demo.toml");
        std::fs::write(&path, CLIENT_TOML).unwrap();

        for json in [false, true] {
            let args = StatusArgs {
                config: Some(path.clone()),
                json,
                ..Default::default()
            };
            let result = run_status(&args).unwrap();
            if json {
                assert_eq!(result["config"]["access"], "readable");
                assert!(result["runtime"].is_null());
                assert_eq!(result["runtime_availability"]["available"], false);
            }
        }

        // Both name spellings select the same service even when the file
        // name differs. An explicit -c continues to win over the default path.
        for positional in [true, false] {
            let args = StatusArgs {
                config: Some(path.clone()),
                service: positional.then(|| "home".to_owned()),
                name: (!positional).then(|| "home".to_owned()),
                json: true,
            };
            let result = run_status(&args).unwrap();
            assert_eq!(result["service"]["name"], "home");
            assert_eq!(result["config"]["path"], path.to_string_lossy().as_ref());
            assert_eq!(
                result["client"]["services"]["svc"]["local_addr"],
                "127.0.0.1:8080"
            );
        }

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn status_missing_file_reports_missing_not_denied() {
        let dir =
            std::env::temp_dir().join(format!("rathole-x-status-missing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("missing.toml");
        let args = StatusArgs {
            config: Some(path),
            json: true,
            ..Default::default()
        };
        let result = run_status(&args).unwrap();
        assert_eq!(result["config"]["access"], "missing");
        assert_eq!(result["config"]["exists"], false);
        std::fs::remove_dir_all(&dir).ok();
    }
    /// Config services live in a HashMap with random iteration order; the
    /// rendered tree and the JSON object must always list them sorted by
    /// name so repeated `status` invocations produce identical output.
    #[test]
    fn services_render_sorted_by_name() {
        const MULTI: &str = r#"
[client]
remote_addr = "127.0.0.1:2333"

[client.services.zeta]
local_addr = "127.0.0.1:8001"
token = "a"

[client.services.alpha]
local_addr = "127.0.0.1:8002"
token = "a"

[client.services.mid]
local_addr = "127.0.0.1:8003"
token = "a"
"#;
        let config: crate::config::Config = toml::from_str(MULTI).unwrap();
        let client = config.client.unwrap();

        let node = client_node(&client, None);
        let mut out = String::new();
        render_tree(&node, "", true, &mut out);
        let alpha = out.find("alpha").expect("alpha in tree");
        let mid = out.find("mid").expect("mid in tree");
        let zeta = out.find("zeta").expect("zeta in tree");
        assert!(alpha < mid && mid < zeta, "services not sorted:\n{out}");

        let value = client_json(&client);
        let keys: Vec<&str> = value["services"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["alpha", "mid", "zeta"]);
    }
    #[test]
    fn runtime_badges_reflect_client_and_server_state() {
        let client = RuntimeSnapshot {
            schema_version: crate::runtime_status::RUNTIME_SCHEMA_VERSION,
            role: crate::runtime_status::RuntimeRole::Client,
            process_id: 1,
            captured_at_unix_ms: 1,
            server_listener: None,
            services: [(
                "demo".to_owned(),
                RuntimeServiceSnapshot::Client {
                    state: crate::runtime_status::ClientControlState::Connected,
                    configured_control_target: "example.test:2333".to_owned(),
                    resolved_control_target: Some("127.0.0.1:2333".parse().unwrap()),
                    last_connected_at_unix_ms: Some(1),
                    last_error: None,
                },
            )]
            .into_iter()
            .collect(),
        };
        assert_eq!(
            client_remote_detail(Some(&client)),
            " [status: ok] [resolved: 127.0.0.1:2333]"
        );
        assert_eq!(
            client_service_detail(Some(&client), "demo"),
            " [status: ok]"
        );

        let mut server = RuntimeSnapshot {
            schema_version: crate::runtime_status::RUNTIME_SCHEMA_VERSION,
            role: crate::runtime_status::RuntimeRole::Server,
            process_id: 2,
            captured_at_unix_ms: 2,
            server_listener: Some(crate::runtime_status::ServerListenerSnapshot {
                state: ServerListenerState::Pending,
                last_error: None,
            }),
            services: std::collections::BTreeMap::new(),
        };
        assert_eq!(server_bind_detail(Some(&server)), " [status: pending]");
        server.server_listener = Some(crate::runtime_status::ServerListenerSnapshot {
            state: ServerListenerState::Listening,
            last_error: None,
        });
        assert_eq!(server_bind_detail(Some(&server)), " [status: ok]");
        server.server_listener = Some(crate::runtime_status::ServerListenerSnapshot {
            state: ServerListenerState::Error,
            last_error: None,
        });
        assert_eq!(server_bind_detail(Some(&server)), " [status: error]");
        assert_eq!(server_bind_detail(None), " [status: unknown]");
    }

    /// Non-connected states render as their named state, never as "error":
    /// a server service waiting for its client and a retrying client are
    /// normal operational states.
    #[test]
    fn non_connected_states_are_not_errors() {
        let mut server = RuntimeSnapshot {
            schema_version: crate::runtime_status::RUNTIME_SCHEMA_VERSION,
            role: crate::runtime_status::RuntimeRole::Server,
            process_id: 2,
            captured_at_unix_ms: 2,
            server_listener: None,
            services: std::collections::BTreeMap::new(),
        };
        server.services.insert(
            "demo".to_owned(),
            RuntimeServiceSnapshot::Server {
                state: crate::runtime_status::ServerControlState::Waiting,
                control_channel_source: None,
                connected_since_unix_ms: None,
                last_disconnected_or_error: None,
            },
        );
        assert_eq!(
            server_service_detail(Some(&server), "demo"),
            " [status: waiting]"
        );

        let mut client = RuntimeSnapshot {
            schema_version: crate::runtime_status::RUNTIME_SCHEMA_VERSION,
            role: crate::runtime_status::RuntimeRole::Client,
            process_id: 1,
            captured_at_unix_ms: 1,
            server_listener: None,
            services: std::collections::BTreeMap::new(),
        };
        client.services.insert(
            "demo".to_owned(),
            RuntimeServiceSnapshot::Client {
                state: crate::runtime_status::ClientControlState::Retrying,
                configured_control_target: "example.test:2333".to_owned(),
                resolved_control_target: None,
                last_connected_at_unix_ms: None,
                last_error: None,
            },
        );
        assert_eq!(
            client_service_detail(Some(&client), "demo"),
            " [status: retrying]"
        );
        assert_eq!(client_remote_detail(Some(&client)), " [status: connecting]");
        // A configured service absent from the snapshot (hot-reload window)
        // is transitional, not an error.
        assert_eq!(
            client_service_detail(Some(&client), "ghost"),
            " [status: unknown]"
        );
    }
}
