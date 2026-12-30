//! Setup hands over one forward, not a file or a command line containing secrets.
use std::io::Read;
use std::path::Path;

use anyhow::{anyhow, bail, ensure, Context, Result};
use toml_edit::DocumentMut;

use super::{AddEntry, AddPlan, NoisePlan, ServiceRole, ServiceSide, WriteMode};
use crate::cli::InstallArgs;
use crate::config::{Config, MaskedString, ServiceType};
use crate::platform;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SetupInput {
    control_addr: String,
    name: String,
    address: String,
    protocol: ServiceType,
    token: MaskedString,
}

fn from_stdin(role: ServiceRole, input: impl Read) -> Result<AddPlan> {
    const LIMIT: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    input.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= LIMIT, "setup input exceeds 64 KiB");
    let input: SetupInput = serde_json::from_slice(&bytes)
        .map_err(|_| anyhow!("invalid setup input; expected one forward"))?;
    Ok(AddPlan {
        side: match role {
            ServiceRole::Client => ServiceSide::Client,
            ServiceRole::Server => ServiceSide::Server,
        },
        control_addr: Some(input.control_addr),
        entries: vec![AddEntry {
            name: input.name,
            address: input.address,
            udp: input.protocol == ServiceType::Udp,
            token: input.token,
            generated: false,
        }],
        noise: NoisePlan::None,
    })
}

pub(crate) async fn read_setup(role: ServiceRole, pipe: Option<u128>) -> Result<AddPlan> {
    match pipe {
        Some(id) => platform::receive_add_plan(id).await,
        None => from_stdin(role, std::io::stdin().lock()),
    }
}

pub(super) fn validated_config(role: ServiceRole, path: &Path, plan: &AddPlan) -> Result<String> {
    let [entry] = plan.entries.as_slice() else {
        bail!("setup requires exactly one forward");
    };
    ensure!(
        role.key() == plan.side.key() && matches!(plan.noise, NoisePlan::None),
        "unexpected setup role or transport"
    );
    let control = plan
        .control_addr
        .as_deref()
        .context("missing control address")?;
    ensure!(!entry.token.trim().is_empty(), "a shared token is required");
    for addr in [control, &entry.address] {
        ensure!(
            super::wizard::valid_address(addr),
            "expected host:port with a port from 1 to 65535"
        );
    }
    if role == ServiceRole::Server && !entry.udp && control.eq_ignore_ascii_case(&entry.address) {
        bail!("the TCP forward cannot share the control listener");
    }
    let mut doc = DocumentMut::new();
    plan.stage(&mut doc, path)?;
    let text = doc.to_string();
    // Never include TOML source (and therefore the token) in an installer diagnostic.
    Config::validate(&text).map_err(|_| anyhow!("invalid setup configuration"))?;
    Ok(text)
}

/// Do not remove anything after a failed install if the service is registered
/// or its config has changed. The verified handle protects against replacement.
fn rollback(name: &str, path: &Path, expected: &str) -> Result<()> {
    super::check_install_target(name, path, &super::list_installed_services()?)?;
    let mut file = platform::open_uninstall_file(path, true)?;
    let mut current = String::new();
    file.read_to_string(&mut current)?;
    ensure!(
        current == expected,
        "configuration changed during installation"
    );
    platform::delete_config(path, &file)?;
    Ok(())
}

pub(crate) fn install_configured(
    args: &InstallArgs,
    role: ServiceRole,
    name: &str,
    path: &Path,
    plan: &AddPlan,
) -> Result<()> {
    super::check_version_compat(path)?;
    let text = validated_config(role, path, plan)?;
    ensure!(
        super::ensure_config_skeleton(path)?,
        "config already exists: {}. Choose another service name",
        path.display()
    );
    super::write_atomic(path, &text, WriteMode::Create)?;
    if let Err(error) = platform::install_service(args, role, name, path) {
        if let Err(cleanup) = rollback(name, path, &text) {
            return Err(error)
                .with_context(|| format!("check {} before retrying: {cleanup:#}", path.display()));
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn setup_accepts_one_forward_without_overwriting_an_existing_config() {
        let dir = std::env::temp_dir().join(format!("rx-setup-{:032x}", rand::random::<u128>()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("sample.toml");
        for (role, proto, control, target) in [
            (ServiceRole::Client, "udp", "remote_addr", "local_addr"),
            (ServiceRole::Server, "tcp", "bind_addr", "bind_addr"),
        ] {
            let input = json!({"control_addr":"127.0.0.1:2333", "name":"demo", "address":"127.0.0.1:2222",
                "protocol":proto, "token":"a;\"b:c"});
            let plan = from_stdin(role, input.to_string().as_bytes()).unwrap();
            let text = validated_config(role, &path, &plan).unwrap();
            let doc: DocumentMut = text.parse().unwrap();
            assert_eq!(doc[role.key()][control].as_str(), Some("127.0.0.1:2333"));
            let forward = &doc[role.key()]["services"]["demo"];
            assert_eq!(forward[target].as_str(), Some("127.0.0.1:2222"));
            assert_eq!(forward["token"].as_str(), Some("a;\"b:c"));
            assert_eq!(
                forward
                    .get("type")
                    .and_then(toml_edit::Item::as_str)
                    .unwrap_or("tcp"),
                proto
            );
            crate::config_edit::write_atomic(&path, &text, WriteMode::Create).unwrap();
            assert!(crate::config_edit::write_atomic(&path, "other", WriteMode::Create).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
            std::fs::remove_file(&path).unwrap();
        }
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn invalid_setup_cannot_publish_or_echo_secrets() {
        let role = ServiceRole::Server;
        for (key, value) in [
            ("address", "127.0.0.1:0"),
            ("control_addr", "127.0.0.1:22"),
            ("token", " "),
            ("protocol", "http"),
            ("path", "other.toml"),
        ] {
            let mut input = json!({"control_addr":"127.0.0.1:2333", "address":"127.0.0.1:22", "name":"ssh", "protocol":"tcp", "token":"not-for-logs"});
            input[key] = value.into();
            let error = from_stdin(role, input.to_string().as_bytes())
                .and_then(|plan| validated_config(role, Path::new("sample.toml"), &plan))
                .unwrap_err();
            assert!(!format!("{error:#}").contains("not-for-logs"));
        }
    }
}
