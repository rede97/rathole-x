//! The terminal owns the conversation. Never prompt in a hidden UAC child.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use dialoguer::console::{measure_text_width, Key, Term};
use dialoguer::{Confirm, Input, Select};
use serde_json::Value;
use toml_edit::{DocumentMut, Item};

use super::{
    ensure_role_allows, list_installed_services, load_document, service_exists, AddEntry, AddPlan,
    NoisePlan, ServiceRole, ServiceSide, DEFAULT_SERVER_BIND_ADDR,
};
use crate::cli::{
    ConfigCmd, GuideAddArgs, GuideCmd, GuideForwardArgs, InstallArgs, RemoveArgs, StatusArgs,
    UninstallArgs,
};
use crate::output::{prompt_theme, Style};
use crate::platform::InstalledService;

pub(crate) async fn guide(action: Option<GuideCmd>) -> Result<Value> {
    if ![
        atty::Stream::Stdin,
        atty::Stream::Stdout,
        atty::Stream::Stderr,
    ]
    .into_iter()
    .all(atty::is)
    {
        bail!("guide needs an interactive terminal. For scripts use service, config or status; see rathole-x --help");
    }
    let action = match action {
        Some(action) => action,
        None => match Select::with_theme(prompt_theme())
            .with_prompt("What do you want to do? (↑↓ to select, Enter to confirm, Esc to exit)")
            .items(&[
                "Install a new service and first forward  ·  guide install",
                "Add forwards to a service or file        ·  guide add",
                "Remove one forward, keep the service    ·  guide remove",
                "Check a service and its connections      ·  guide status",
                "Back up and uninstall one service        ·  guide uninstall",
            ])
            .default(0)
            .interact_opt()?
        {
            Some(0) => GuideCmd::Install,
            Some(1) => GuideCmd::Add(GuideAddArgs::default()),
            Some(2) => GuideCmd::Remove(GuideForwardArgs::default()),
            Some(3) => GuideCmd::Status,
            Some(_) => GuideCmd::Uninstall,
            None => return Ok(Value::Null),
        },
    };
    match action {
        GuideCmd::Install => install().await,
        GuideCmd::Add(mut args) => {
            let Some((path, role)) = forward_target(&mut args.forward)? else {
                return Ok(Value::Null);
            };
            review(&args, &path, role, false).await
        }
        GuideCmd::Remove(mut args) => {
            let Some((path, role)) = forward_target(&mut args)? else {
                return Ok(Value::Null);
            };
            remove(args, path, role).await
        }
        GuideCmd::Status | GuideCmd::Uninstall => {
            let services = list_installed_services()?;
            if services.is_empty() {
                ui_println!(
                    Warning,
                    "No installed services. Run rathole-x guide install to create one."
                );
                return Ok(Value::Null);
            }
            let Some(index) = choose_service(&services, false)? else {
                return Ok(Value::Null);
            };
            let service = &services[index];
            if matches!(action, GuideCmd::Status) {
                crate::status::run_status(&StatusArgs {
                    service: Some(service.name.clone()),
                    ..Default::default()
                })
            } else {
                crate::uninstall::run(UninstallArgs {
                    name: Some(service.name.clone()),
                    ..Default::default()
                })
            }
        }
    }
}

fn choose_service(services: &[InstalledService], allow_file: bool) -> Result<Option<usize>> {
    let mut choices: Vec<_> = services
        .iter()
        .map(|s| format!("{}  [{}]  {}", s.name, s.role.key(), s.config.display()))
        .collect();
    if allow_file {
        choices.push("-c  Choose a standalone configuration file".into());
    }
    Ok(Select::with_theme(prompt_theme())
        .with_prompt("--name  Select a local system service (Esc to cancel)")
        .items(&choices)
        .default(0)
        .interact_opt()?)
}

async fn install() -> Result<Value> {
    ui_println!(
        Command,
        "Install one automatic system service and its first forward"
    );
    let services = list_installed_services()?;
    let (name, path) = loop {
        let input = Input::<String>::with_theme(prompt_theme())
            .with_prompt("--name  Unique service on this host, e.g. relay or home (blank cancels)")
            .allow_empty(true)
            .interact_text()?;
        if input.trim().is_empty() {
            return Ok(Value::Null);
        }
        let target =
            super::service_config_path(Some(input.trim()), None).and_then(|(name, path)| {
                super::check_install_target(&name, &path, &services)?;
                if path.try_exists()? {
                    bail!(
                        "{} already exists; choose a new name or use service install to reuse it",
                        path.display()
                    );
                }
                Ok((name, path))
            });
        match target {
            Ok(target) => break target,
            Err(err) => eprintln!("{}", Style::Error.stderr(err)),
        }
    };
    let args = GuideAddArgs {
        forward: GuideForwardArgs {
            name: Some(name),
            ..Default::default()
        },
        noise: false,
    };
    review(&args, &path, None, true).await
}

fn forward_target(args: &mut GuideForwardArgs) -> Result<Option<(PathBuf, Option<ServiceRole>)>> {
    if let Some(path) = args.config.take() {
        return Ok(Some((path, None)));
    }
    let services = list_installed_services()?;
    let service = if let Some(name) = &args.name {
        Some(super::select_service(&services, Some(name))?)
    } else if services.is_empty() {
        ui_println!(Warning, "No installed services. Use guide install for startup at boot, or enter a standalone file.");
        None
    } else {
        let Some(index) = choose_service(&services, true)? else {
            return Ok(None);
        };
        // The last choice, after the registered services, is a standalone file.
        services.get(index)
    };
    if let Some(service) = service {
        args.name = Some(service.name.clone());
        return Ok(Some((service.config.clone(), Some(service.role))));
    }
    let input = Input::<String>::with_theme(prompt_theme())
        .with_prompt("-c / --config  Config path (e.g. home.toml; leave blank to cancel)")
        .allow_empty(true)
        .interact_text()?;
    let path = input.trim().trim_matches('"');
    Ok((!path.is_empty()).then(|| (PathBuf::from(path), None)))
}

async fn remove(args: GuideForwardArgs, path: PathBuf, role: Option<ServiceRole>) -> Result<Value> {
    super::check_version_compat(&path)?;
    if !path.try_exists()? {
        bail!("configuration file {} does not exist", path.display());
    }
    let doc = load_document(&path)?;
    let actual = super::detect_role(&doc)?;
    if role.is_some_and(|role| role != actual) {
        bail!("service role does not match {}", path.display());
    }
    let side = match actual {
        ServiceRole::Client => ServiceSide::Client,
        ServiceRole::Server => ServiceSide::Server,
    };
    if let Some(name) = args.name {
        ui_println!(Command, "System service: --name {name}");
    }
    ui_println!(Muted, "Target config: {}", path.display());
    let mut entries: Vec<_> = doc[side.key()]
        .get("services")
        .and_then(Item::as_table_like)
        .into_iter()
        .flat_map(|services| services.iter())
        .collect();
    let (entry, item) = if let Some(name) = args.entry {
        entries
            .into_iter()
            .find(|(key, _)| *key == name)
            .with_context(|| format!("No forward named '{name}' in {}", path.display()))?
    } else {
        if entries.is_empty() {
            ui_println!(Warning, "No forwards to remove. The config is unchanged.");
            return Ok(Value::Null);
        }
        entries.sort_unstable_by_key(|(name, _)| *name);
        let labels = entries
            .iter()
            .map(|(name, item)| Ok(format!("{name}  {}", super::forward_endpoint(side, item)?)))
            .collect::<Result<Vec<_>>>()?;
        let Some(index) = Select::with_theme(prompt_theme())
            .with_prompt("ENTRY  Select a forward to remove (Esc to cancel)")
            .items(&labels)
            .default(0)
            .interact_opt()?
        else {
            return Ok(Value::Null);
        };
        entries[index]
    };
    let endpoint = super::forward_endpoint(side, item)?;
    ui_println!(Warning, "Remove '{entry}'  {endpoint}");
    if Confirm::with_theme(prompt_theme())
        .with_prompt("Remove this forward only? The config file and system service will be kept.")
        .default(false)
        .interact_opt()?
        != Some(true)
    {
        ui_println!(Warning, "Cancelled. No changes were written.");
        return Ok(Value::Null);
    }
    // Pin the reviewed file and endpoint. The standard remove path re-reads
    // the document after confirmation, including in a privileged writer.
    let request = RemoveArgs {
        entry: entry.to_owned(),
        config: Some(std::path::absolute(path)?),
        yes: true,
        expect_forward: Some(endpoint),
        ..Default::default()
    };
    drop(doc);
    crate::dispatch_config_command(ConfigCmd::Remove(request)).await
}

fn control_address(doc: &DocumentMut, side: ServiceSide) -> Option<&str> {
    doc.get(side.key())?.get(side.control_key())?.as_str()
}

/// A freshly installed client has a syntactically valid placeholder, not
/// a real destination. Never change an address already used by a forward.
pub(super) fn needs_control(doc: &DocumentMut, side: ServiceSide) -> bool {
    match control_address(doc, side) {
        None | Some("") => true,
        Some("example.com:2333") if side == ServiceSide::Client => doc["client"]
            .get("services")
            .and_then(Item::as_table_like)
            .is_none_or(|services| services.is_empty()),
        _ => false,
    }
}

pub(super) fn valid_address(input: &str) -> bool {
    input.rsplit_once(':').is_some_and(|(host, port)| {
        !host.is_empty()
            && !host.contains(char::is_whitespace)
            && !host.contains('/')
            && (!host.contains(':') || input.parse::<std::net::SocketAddr>().is_ok())
            && port.parse::<u16>().is_ok_and(|port| port != 0)
    })
}

fn address(label: &str, default: Option<&str>, taken: impl Fn(&str) -> bool) -> Result<String> {
    loop {
        let mut prompt = Input::<String>::with_theme(prompt_theme()).with_prompt(label);
        if let Some(addr) = default {
            prompt = prompt.default(addr.to_owned());
        }
        let input = prompt.interact_text()?.trim().to_owned();
        if !valid_address(&input) {
            eprintln!(
                "{}",
                Style::Error.stderr(format_args!(
                    "Enter host:port with a port from 1 to 65535, e.g. 127.0.0.1:8080."
                ))
            );
        } else if taken(&input) {
            eprintln!("{}", Style::Error.stderr(format_args!("This address is already in use for that protocol. Choose another listen address.")));
        } else {
            return Ok(input);
        }
    }
}

/// Password::interact hides all input until Enter. Keep dialoguer's prompt
/// but give immediate feedback for each pasted character without echoing it.
fn read_token(side: ServiceSide) -> Result<Option<String>> {
    let term = Term::stderr();
    let label = match side {
        ServiceSide::Server => "--token  Paste a shared token or press Enter to generate one",
        ServiceSide::Client => "--token  Paste the server token for this forward",
    };
    let mut prompt = String::new();
    prompt_theme().format_password_prompt(&mut prompt, label)?;
    let mut token = String::new();
    crate::platform::with_hidden_input(|| {
        // Wrap explicitly before the last column so Backspace works across
        // lines on both classic Windows consoles and VT terminals.
        let width = usize::from(term.size().1).saturating_sub(1).max(1);
        let mut column = measure_text_width(&prompt);
        term.write_str(&prompt)?;
        loop {
            match term.read_key_raw()? {
                Key::Escape | Key::CtrlC => {
                    term.write_line("")?;
                    return Ok(None);
                }
                Key::Enter => {
                    term.write_line("")?;
                    if !token.is_empty() || side == ServiceSide::Server {
                        return Ok(Some(token));
                    }
                    eprintln!(
                        "{}",
                        Style::Error.stderr(
                            "The server token is required. Paste it or press Esc to cancel."
                        )
                    );
                    term.write_str(&prompt)?;
                    column = measure_text_width(&prompt);
                }
                Key::Backspace if token.pop().is_some() => {
                    term.clear_chars(1)?;
                    column -= 1;
                    if column == 0 && !token.is_empty() {
                        term.move_cursor_up(1)?;
                        term.move_cursor_right(width)?;
                        column = width;
                    }
                }
                Key::Char(ch) if !ch.is_control() => {
                    if column >= width {
                        term.write_line("")?;
                        column = 0;
                    }
                    token.push(ch);
                    term.write_str("•")?;
                    column += 1;
                }
                _ => {}
            }
        }
    })
}

fn bind_in_use(doc: &DocumentMut, entries: &[AddEntry], addr: &str, udp: bool) -> bool {
    entries.iter().any(|e| e.udp == udp && e.address == addr)
        || doc
            .get("server")
            .and_then(|s| s.get("services"))
            .and_then(Item::as_table_like)
            .is_some_and(|services| {
                services.iter().any(|(_, s)| {
                    s.get("bind_addr").and_then(Item::as_str) == Some(addr)
                        && (s.get("type").and_then(Item::as_str) == Some("udp")) == udp
                })
            })
}

fn collect(
    args: &GuideAddArgs,
    path: &Path,
    doc: &DocumentMut,
    role: Option<ServiceRole>,
    installing: bool,
) -> Result<Option<AddPlan>> {
    if let Some(name) = &args.forward.name {
        ui_println!(Command, "System service: --name {name}");
    }
    ui_println!(Muted, "Target config (-c): {}", path.display());
    if role.is_some() && !path.exists() {
        ui_println!(
            Warning,
            "The service config is missing. Continuing will recreate it."
        );
    }
    let side = match role {
        Some(ServiceRole::Client) => ServiceSide::Client,
        Some(ServiceRole::Server) => ServiceSide::Server,
        None if doc.contains_key("client") || doc.contains_key("server") => {
            match super::detect_role(doc)? {
                ServiceRole::Client => ServiceSide::Client,
                ServiceRole::Server => ServiceSide::Server,
            }
        }
        None => match Select::with_theme(prompt_theme())
            .with_prompt("Role on this host (server or client; Esc to cancel)")
            .items(&[
                "server  Public host listening for incoming connections",
                "client  Private host forwarding to a local app",
            ])
            .default(0)
            .interact_opt()?
        {
            Some(0) => ServiceSide::Server,
            Some(_) => ServiceSide::Client,
            None => return Ok(None),
        },
    };
    ensure_role_allows(doc, side)?;
    let (control_flag, control_hint, default) = match side {
        ServiceSide::Client => (
            "--remote-addr",
            "Server control address, e.g. relay.example.com:2333",
            None,
        ),
        ServiceSide::Server => (
            "--bind-addr",
            "Control address for clients to connect to, not the forwarded port",
            Some(DEFAULT_SERVER_BIND_ADDR),
        ),
    };
    let control_addr = if needs_control(doc, side) {
        let label = format!("config set --{} {control_flag}  {control_hint}", side.key());
        Some(address(&label, default, |_| false)?)
    } else {
        None
    };
    let control = control_addr
        .as_deref()
        .or_else(|| control_address(doc, side))
        .expect("control address selected above");
    ui_println!(
        Command,
        "Role: {} · Control connection: config set {control_flag} {control}",
        side.key()
    );

    let mut entries: Vec<AddEntry> = Vec::new();
    let mut initial_name = args.forward.entry.as_deref();
    loop {
        let name = match initial_name.take() {
            Some(name) => name.to_owned(),
            None => Input::<String>::with_theme(prompt_theme())
                .with_prompt(if entries.is_empty() {
                    "ENTRY  Forward name (e.g. ssh; use the same name on both ends, or leave blank to cancel)"
                } else {
                    "ENTRY  Enter another forward name, or leave blank to review and save"
                })
                .allow_empty(true)
                .interact_text()?,
        };
        let name = name.trim();
        if name.is_empty() {
            break;
        }
        if service_exists(doc, side, name) || entries.iter().any(|e| e.name == name) {
            eprintln!(
                "{}",
                Style::Error.stderr(format_args!(
                    "A forward named {name} already exists. Choose another name."
                ))
            );
            continue;
        }
        let udp = match Select::with_theme(prompt_theme())
            .with_prompt("--type  Forwarding protocol (match the other end)")
            .items(&[
                "tcp  SSH, HTTP, remote desktop",
                "udp  Voice chat, game traffic",
            ])
            .default(0)
            .interact_opt()?
        {
            Some(index) => index == 1,
            None => return Ok(None),
        };
        let addr = match side {
            ServiceSide::Server => address(
                "--bind-addr  Listen address, e.g. 0.0.0.0:2222 (all interfaces)",
                None,
                |a| (!udp && a.eq_ignore_ascii_case(control)) || bind_in_use(doc, &entries, a, udp),
            )?,
            ServiceSide::Client => address(
                "--local-addr  Local app address, e.g. 127.0.0.1:22",
                None,
                |_| false,
            )?,
        };
        let Some(token) = read_token(side)? else {
            return Ok(None);
        };
        entries.push(AddEntry::new(
            name,
            &addr,
            udp,
            (!token.is_empty()).then(|| token.into()),
        ));
        if installing || args.forward.entry.is_some() {
            break;
        }
    }
    if entries.is_empty() {
        return Ok(None);
    }
    let public_key = if args.noise && side == ServiceSide::Client {
        Some(
            Input::<String>::with_theme(prompt_theme())
                .with_prompt("--noise-key  Server's Noise public key (not the private key)")
                .interact_text()?,
        )
    } else {
        None
    };
    let noise = NoisePlan::new(side, args.noise, public_key.as_deref())?;
    Ok(Some(AddPlan {
        side,
        control_addr,
        entries,
        noise,
    }))
}

fn confirm(plan: &AddPlan, path: &Path, installing: bool) -> Result<bool> {
    ui_println!(
        Command,
        "\nReview changes to [{}] in {}",
        plan.side.key(),
        path.display()
    );
    if let Some(addr) = &plan.control_addr {
        ui_println!(Flag, "  Set control address: {addr}");
    }
    for entry in &plan.entries {
        let token = if entry.generated {
            "generated"
        } else {
            "provided"
        };
        ui_println!(
            Example,
            "  {} · {} · {} {} · token: {token}",
            entry.name,
            entry.protocol(),
            plan.side.entry_key(),
            entry.address
        );
    }
    match plan.noise {
        NoisePlan::Server { .. } => ui_println!(Warning, "  --noise generates new keys for the entire config. All clients must update the public key."),
        NoisePlan::Client { .. } => ui_println!(Warning, "  --noise enables Noise for the entire config and sets the server's public key."),
        NoisePlan::None => {}
    }
    Ok(Confirm::with_theme(prompt_theme())
        .with_prompt(if installing {
            "Install and start this system service?"
        } else {
            "Save these changes?"
        })
        .default(false)
        .interact_opt()?
        == Some(true))
}

async fn review(
    args: &GuideAddArgs,
    path: &Path,
    role: Option<ServiceRole>,
    installing: bool,
) -> Result<Value> {
    super::check_version_compat(path)?;
    let mut doc = if installing {
        DocumentMut::new()
    } else {
        load_document(path)?
    };
    let Some(plan) = collect(args, path, &doc, role, installing)? else {
        ui_println!(Warning, "Cancelled. No changes were written.");
        return Ok(Value::Null);
    };
    let install = if installing {
        let role = match plan.side {
            ServiceSide::Client => ServiceRole::Client,
            ServiceSide::Server => ServiceRole::Server,
        };
        super::setup::validated_config(role, path, &plan)?;
        Some((
            args.forward
                .name
                .as_deref()
                .expect("service name chosen before review"),
            role,
        ))
    } else {
        plan.stage(&mut doc, path)?;
        crate::config::Config::validate(&doc.to_string())?;
        None
    };
    if !confirm(&plan, path, installing)? {
        ui_println!(Warning, "Cancelled. No changes were written.");
        return Ok(Value::Null);
    }
    // Recheck the target after input, including in a hidden elevated writer.
    if !crate::platform::elevate_add_if_needed(path, &plan, install).await? {
        if let Some((name, role)) = install {
            crate::platform::require_setup_privileges()?;
            super::check_install_target(name, path, &list_installed_services()?)?;
            super::install_configured(&InstallArgs::default(), role, name, path, &plan)?;
        } else {
            super::check_version_compat(path)?;
            plan.save(path)?;
        }
    } else if let Some((name, _)) = install {
        ui_println!(Success, "Service '{name}' installed and started.");
    }
    plan.print_saved(path);
    Ok(Value::Null)
}
