//! Setup hands over one forward, not a file or a command line containing secrets.
use std::io::{Read, Write};
use std::path::Path;

use anyhow::{anyhow, bail, ensure, Context, Result};
use toml_edit::DocumentMut;

use super::{AddEntry, AddPlan, NoisePlan, ServiceRole, ServiceSide, WriteMode};
use crate::cli::InstallArgs;
use crate::config::Config;
use crate::platform;

// Native NSIS strings are UTF-16. Five NUL-terminated fields fit in the
// anonymous input pipe even at the UI limits. No shell or JSON escaping.
fn from_stdin(role: ServiceRole, input: impl Read) -> Result<AddPlan> {
    const LIMIT: u64 = 4096;
    let mut bytes = Vec::new();
    input.take(LIMIT + 1).read_to_end(&mut bytes)?;
    let (pairs, remainder) = bytes.as_chunks::<2>();
    ensure!(
        bytes.len() as u64 <= LIMIT && remainder.is_empty(),
        "invalid setup input size"
    );
    let mut words = pairs.iter().copied().map(u16::from_le_bytes);
    let mut field = || -> Result<String> {
        let mut chars = String::new();
        for ch in char::decode_utf16(words.by_ref()) {
            match ch {
                Ok('\0') => return Ok(chars),
                Ok(c) if !c.is_control() => chars.push(c),
                _ => bail!("invalid character in setup input"),
            }
        }
        bail!("incomplete setup input")
    };
    let control = field()?;
    let name = field()?;
    let address = field()?;
    let udp = match field()?.as_str() {
        "tcp" => false,
        "udp" => true,
        _ => bail!("expected tcp or udp"),
    };
    let token = field()?;
    ensure!(words.next().is_none(), "unexpected setup data");
    Ok(AddPlan {
        side: match role {
            ServiceRole::Client => ServiceSide::Client,
            ServiceRole::Server => ServiceSide::Server,
        },
        control_addr: Some(control),
        entries: vec![AddEntry {
            name,
            address,
            udp,
            token: token.into(),
            generated: false,
        }],
        noise: NoisePlan::None,
    })
}

/// The installer consumes only the resulting path or an error. The leading
/// marker distinguishes a missing backup from an empty or broken pipe.
pub(crate) fn write_setup_result(result: &Result<serde_json::Value>) -> Result<()> {
    let message;
    let (marker, text) = match result {
        Ok(value) => (
            '+',
            value["config"]
                .as_str()
                .or_else(|| value["backup_path"].as_str())
                .unwrap_or_default(),
        ),
        Err(error) => {
            message = format!("{error:#}");
            ('-', message.as_str())
        }
    };
    // One NSIS string (including marker and terminator). Never silently
    // report a truncated backup path as the location of a recoverable file.
    let mut bytes = [0u8; 2048];
    bytes[0] = marker as u8;
    let mut end = 2;
    for unit in text.encode_utf16() {
        if end == bytes.len() - 2 {
            ensure!(
                marker == '-',
                "setup result path exceeds the NSIS string limit"
            );
            break;
        }
        bytes[end..end + 2].copy_from_slice(&unit.to_le_bytes());
        end += 2;
    }
    std::io::stdout().lock().write_all(&bytes[..end + 2])?;
    Ok(())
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
    fn request(fields: &[&str]) -> Vec<u8> {
        fields
            .iter()
            .flat_map(|s| s.encode_utf16().chain([0]))
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    #[test]
    fn setup_accepts_one_forward_without_overwriting_an_existing_config() {
        let dir = std::env::temp_dir().join(format!("rx-setup-{:032x}", rand::random::<u128>()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("sample.toml");
        for (role, proto, control, target) in [
            (ServiceRole::Client, "udp", "remote_addr", "local_addr"),
            (ServiceRole::Server, "tcp", "bind_addr", "bind_addr"),
        ] {
            let token = "a;\"b:c\\密钥";
            let input = request(&["127.0.0.1:2333", "demo", "127.0.0.1:2222", proto, token]);
            let plan = from_stdin(role, input.as_slice()).unwrap();
            let text = validated_config(role, &path, &plan).unwrap();
            let doc: DocumentMut = text.parse().unwrap();
            assert_eq!(doc[role.key()][control].as_str(), Some("127.0.0.1:2333"));
            let forward = &doc[role.key()]["services"]["demo"];
            assert_eq!(forward[target].as_str(), Some("127.0.0.1:2222"));
            assert_eq!(forward["token"].as_str(), Some(token));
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
        let fields = [
            "127.0.0.1:2333",
            "ssh",
            "127.0.0.1:22",
            "tcp",
            "not-for-logs",
        ];
        for (index, value) in [
            (2, "127.0.0.1:0"),
            (0, "127.0.0.1:22"),
            (4, " "),
            (3, "http"),
            (4, "not-for-logs\0extra"),
        ] {
            let mut invalid = fields;
            invalid[index] = value;
            let error = from_stdin(role, request(&invalid).as_slice())
                .and_then(|plan| validated_config(role, Path::new("sample.toml"), &plan))
                .unwrap_err();
            assert!(!format!("{error:#}").contains("not-for-logs"));
        }
        let data = request(&fields);
        assert!(from_stdin(role, &data[..data.len() - 2]).is_err());
        assert!(from_stdin(role, &data[..data.len() - 1]).is_err());
        assert!(from_stdin(role, &[0u8; 4097][..]).is_err());
    }
}
