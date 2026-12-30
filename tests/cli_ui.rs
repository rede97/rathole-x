//! Each command gets its own process and output streams.
use std::process::{Command, Output};

fn cli() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rathole-x"));
    for key in ["RUST_LOG", "RATHOLE_X_CONFIRMED", "NO_COLOR", "TERM"] {
        cmd.env_remove(key);
    }
    cmd
}

fn stdout(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn help_and_status_respect_output_streams_and_explicit_color() {
    let help = stdout(
        cli()
            .env("LC_ALL", "zh_CN.UTF-8")
            .args(["help", "status"])
            .output()
            .unwrap(),
    );
    assert!(help.contains("read-only diagnosis"));
    assert!(!help.contains('\x1b'));
    assert_eq!(
        help,
        stdout(
            cli()
                .args(["--color", "never", "status", "--help"])
                .output()
                .unwrap()
        )
    );
    for args in [
        vec!["--color=always"],
        vec!["help", "status", "--color", "always"],
        vec!["config", "--color=always"],
        vec!["--color", "always", "service"],
        vec!["guide", "--help", "--color=always"],
    ] {
        let output = cli().args(args).output().unwrap();
        assert!(output.stderr.is_empty());
        let text = stdout(output);
        assert!(text.contains("\x1b[") && text.contains("--help"), "{text}");
    }
    let path = "missing-cli-color.toml";
    let status = stdout(
        cli()
            .args(["status", "-c", path, "--color=always"])
            .output()
            .unwrap(),
    );
    assert!(status.contains("\x1b[33m") && status.contains("\x1b[90m"));
    let output = cli()
        .args(["status", "--bad-option", "--color=always"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("\x1b[") && error.contains("--bad-option"));

    for args in [
        vec!["--color=invalid"],
        vec!["--color", "always", "--color", "never"],
    ] {
        let output = cli().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8(output.stderr)
            .unwrap()
            .contains("--color"));
    }
}

#[test]
fn json_never_contains_color_even_on_parse_and_command_errors() {
    for (args, success) in [
        (vec!["status", "-c", "missing-cli-color.toml"], true),
        (vec!["status", "--bad-option"], false),
        (vec!["config", "add"], false),
    ] {
        let output = cli()
            .args(args)
            .args(["--json", "--color=always"])
            .output()
            .unwrap();
        assert_eq!(output.status.success(), success);
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["ok"], success);
        assert!(!result.to_string().contains("\\u001b") && !output.stderr.contains(&0x1b));
    }
}

#[test]
fn guide_requires_a_terminal_and_plain_add_reports_missing_input() {
    for args in [
        vec!["guide"],
        vec!["guide", "install"],
        vec!["guide", "add"],
        vec!["guide", "remove"],
        vec!["guide", "status"],
        vec!["guide", "uninstall"],
    ] {
        let output = cli().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8(output.stderr)
            .unwrap()
            .contains("interactive terminal"));
    }
    let missing = cli().args(["config", "add"]).output().unwrap();
    let error = String::from_utf8(missing.stderr).unwrap();
    assert!(!missing.status.success() && error.contains("guide add") && error.contains("ENTRY"));
}

#[test]
fn status_name_forms_select_one_service_and_reject_ambiguous_targets() {
    for args in [
        vec!["status", "demo", "--json"],
        vec!["status", "--json", "--name", "demo"],
    ] {
        let output = cli()
            .args(args)
            .arg("-c")
            .arg("missing-status-fixture.toml")
            .output()
            .unwrap();
        let data: serde_json::Value = serde_json::from_str(&stdout(output)).unwrap();
        assert_eq!(data["result"]["service"]["name"], "demo");
        assert_eq!(
            data["result"]["config"]["path"],
            "missing-status-fixture.toml"
        );
    }
    for args in [
        vec!["status", "a", "--name", "b"],
        vec!["status", "--name", "a", "a"],
        vec!["status", "a", "b"],
        vec!["status", "--color", "xx"],
        vec!["--color=always", "status", "--color", "never"],
    ] {
        let output = cli().args(args).arg("--json").output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(data["ok"], false);
        assert!(data["error"]["message"]
            .as_str()
            .is_some_and(|msg| !msg.is_empty()));
    }
}

#[test]
fn install_requires_a_unique_name_before_confirmation_or_writes() {
    let missing = cli()
        .args(["service", "install", "client", "--json"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2));
    let message: serde_json::Value = serde_json::from_slice(&missing.stdout).unwrap();
    assert!(message["error"]["message"]
        .as_str()
        .unwrap()
        .contains("--name"));

    let dir = std::env::temp_dir().join(format!("rx-target-{:016x}", rand::random::<u64>()));
    let rejected = cli()
        .args([
            "service",
            "install",
            "client",
            "--name",
            "my_thinkpad",
            "-c",
        ])
        .arg(dir.join("other.toml"))
        .args(["--color", "always", "--json"])
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    let result: serde_json::Value = serde_json::from_slice(&rejected.stdout).unwrap();
    assert!(result["error"]["message"]
        .as_str()
        .unwrap()
        .contains("does not match"));
    assert!(!dir.exists());
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn uninstall_requires_consent_and_a_private_recoverable_backup() {
    // Only a unique, unregistered config; this never installs a real service.
    let id = format!("rx_ui_{:032x}", rand::random::<u128>());
    let dir = std::env::temp_dir().join(format!("配置 {id}"));
    std::fs::create_dir(&dir).unwrap();
    let config = dir.join(format!("{id}.toml"));
    stdout(
        cli()
            .args([
                "config",
                "set",
                "--server",
                "--bind-addr",
                "127.0.0.1:2333",
                "--default-token",
                "private-fixture",
                "-c",
            ])
            .arg(&config)
            .output()
            .unwrap(),
    );
    let original = std::fs::read(&config).unwrap();
    let marker = dir.join("version.toml");
    std::fs::write(&marker, "# unrelated file").unwrap();
    let remove = |temp: &std::path::Path| {
        let mut cmd = cli();
        cmd.env("TMP", temp)
            .env("TEMP", temp)
            .env("TMPDIR", temp)
            .args(["service", "uninstall", "-c"])
            .arg(&config);
        cmd
    };
    for flags in [vec!["--json"], vec!["--yes", "--json", "--purge"]] {
        let denied = remove(&dir).args(flags).output().unwrap();
        assert!(!denied.status.success());
        let json: serde_json::Value = serde_json::from_slice(&denied.stdout).unwrap();
        assert_eq!(json["ok"], false);
        assert_eq!(std::fs::read(&config).unwrap(), original);
    }
    let failed = remove(&marker)
        .args(["--json", "--yes", "--color", "always"])
        .output()
        .unwrap();
    assert!(!failed.status.success());
    let error: serde_json::Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert!(error["error"]["message"]
        .as_str()
        .unwrap()
        .contains("back up"));
    assert_eq!(std::fs::read(&config).unwrap(), original);

    #[cfg(windows)]
    {
        let mut perms = std::fs::metadata(&config).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&config, perms).unwrap();
    }
    let result = stdout(remove(&dir).args(["--yes", "--json"]).output().unwrap());
    assert!(!result.contains("private-fixture"));
    let data: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(data["result"]["names"][0], id);
    let backup = std::path::Path::new(data["result"]["backup_path"].as_str().unwrap());
    assert!(backup.starts_with(&dir));
    assert_eq!(std::fs::read(backup).unwrap(), original);
    assert!(!config.exists());
    assert!(marker.exists());

    // A second cleanup with no file must neither invent nor overwrite a backup.
    let result = stdout(remove(&dir).args(["--yes", "--json"]).output().unwrap());
    let data: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(
        data["result"].get("backup_path"),
        Some(&serde_json::Value::Null)
    );
    stdout(
        cli()
            .args(["config", "import"])
            .arg(backup)
            .arg("-c")
            .arg(&config)
            .output()
            .unwrap(),
    );
    let restored = stdout(
        cli()
            .args(["status", "-c"])
            .arg(&config)
            .arg("--json")
            .output()
            .unwrap(),
    );
    let restored: serde_json::Value = serde_json::from_str(&restored).unwrap();
    assert_eq!(restored["result"]["server"]["bind_addr"], "127.0.0.1:2333");
    assert_eq!(restored["result"]["server"]["default_token_set"], true);

    let mut human = remove(&dir);
    #[cfg(windows)]
    human.arg("--elevated-log").arg(dir.join("relay.log"));
    let text = stdout(human.args(["--yes", "--color", "never"]).output().unwrap());
    #[cfg(windows)]
    let text = {
        assert!(text.is_empty());
        std::fs::read_to_string(dir.join("relay.log")).unwrap()
    };
    let reported = text
        .lines()
        .find_map(|line| line.strip_prefix(&format!("Config backup ({id}): ")))
        .unwrap();
    assert_ne!(std::path::Path::new(reported), backup);
    assert!(std::path::Path::new(reported).is_file());
    assert!(!text.contains("private-fixture") && !text.contains('\u{fffd}'));
    assert_eq!(std::fs::read(backup).unwrap(), original);
    assert!(!config.exists());
    std::fs::remove_dir_all(dir).unwrap();
}
