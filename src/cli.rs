use std::ffi::OsString;
use std::path::PathBuf;

use clap::{
    error::ErrorKind, AppSettings, ArgEnum, Args, CommandFactory, FromArgMatches, Parser,
    Subcommand,
};
use lazy_static::lazy_static;

use crate::output::Color;

mod help;

#[derive(ArgEnum, Clone, Debug, Copy)]
pub enum KeypairType {
    X25519,
    X448,
}

lazy_static! {
    static ref VERSION: &'static str = env!("VERGEN_BUILD_SEMVER");
    static ref LONG_VERSION: String = format!(
        "
Build Timestamp:     {}
Build Version:       {}
cargo Target Triple: {}
cargo Profile:       {}
cargo Features:      {}
",
        env!("VERGEN_BUILD_TIMESTAMP"),
        env!("VERGEN_BUILD_SEMVER"),
        env!("VERGEN_CARGO_TARGET_TRIPLE"),
        env!("VERGEN_CARGO_PROFILE"),
        env!("VERGEN_CARGO_FEATURES")
    );
}

/// The major version of this build, parsed from the semver banner.
/// Used as the config-compatibility stamp written into version.toml.
pub fn major_version() -> u32 {
    VERSION
        .split('.')
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

#[derive(Parser, Debug, Default, Clone)]
#[clap(
    name = "rathole-x",
    about = "Forward private TCP / UDP services through a public host",
    version(*VERSION),
    long_version(LONG_VERSION.as_str()),
    arg_required_else_help = true,
    subcommand_required = true,
    help_template = help::ROOT,
    before_help = help::START,
    after_help = help::SHORT,
    after_long_help = help::GUIDE,
    subcommand_help_heading = "COMMANDS",
    mut_arg("help", |a| a.help("Show help and examples").display_order(990)),
    mut_arg("version", |a| a.global(false).help("Show version and build information").display_order(991)),
    global_setting(AppSettings::DeriveDisplayOrder),
)]
pub struct Cli {
    #[clap(subcommand)]
    pub command: Option<Commands>,

    #[clap(
        long,
        global = true,
        arg_enum,
        value_name = "WHEN",
        help = "Color terminal output (default: auto; JSON is always plain)"
    )]
    pub color: Option<Color>,

    /// Redirect all output to this file (used by the UAC elevation relay)
    #[clap(long, hide = true, global = true)]
    pub elevated_log: Option<PathBuf>,

    /// Mark this process as already confirmed (used by the UAC elevation
    /// relay: the parent confirms interactively, the hidden TTY-less child
    /// re-runs the same command line and must not ask again)
    #[clap(long, hide = true, global = true)]
    pub confirmed: bool,
}

/// Move --color before `help`, which treats every following argument as a
/// subcommand. Validate it now: Clap short-circuits validation on -h.
fn color_args(
    argv: &mut [OsString],
    cmd: &mut clap::Command,
) -> Result<(Color, usize), clap::Error> {
    let mut mode = None;
    let mut first = 1;
    let mut index = first;
    while index < argv.len() && argv[index] != "--" {
        let (value, width) = if argv[index] == "--color" {
            (argv.get(index + 1).and_then(|v| v.to_str()), 2)
        } else if let Some(value) = argv[index]
            .to_str()
            .and_then(|s| s.strip_prefix("--color="))
        {
            (Some(value), 1)
        } else {
            index += 1;
            continue;
        };
        if mode.is_some() {
            return Err(cmd.error(
                ErrorKind::UnexpectedMultipleUsage,
                "specify --color only once",
            ));
        }
        mode = Some(
            Color::from_str(value.unwrap_or_default(), false).map_err(|_| {
                cmd.error(
                    ErrorKind::InvalidValue,
                    "--color requires auto, always or never",
                )
            })?,
        );
        argv[1..index + width].rotate_right(width);
        first += width;
        index += width;
    }
    Ok((mode.unwrap_or_default(), first))
}

impl Cli {
    pub fn parse_argv(mut argv: Vec<OsString>) -> Result<Self, clap::Error> {
        let mut cmd = Self::command();
        let (mode, first) = color_args(&mut argv, &mut cmd)?;
        let json = crate::output::requests_json(argv.get(1..).unwrap_or_default());
        cmd = cmd.color(crate::output::configure(mode, json));

        // A bare command group is a request for short help on stdout, not a
        // missing-argument error on stderr. Keep `guide` itself interactive.
        let group = argv.iter().skip(first).try_fold(&cmd, |parent, name| {
            parent.find_subcommand(name.as_os_str())
        });
        if group.is_some_and(|group| group.is_arg_required_else_help_set()) {
            argv.push("-h".into());
        }
        let mut matches = cmd.try_get_matches_from_mut(argv)?;
        Self::from_arg_matches_mut(&mut matches).map_err(|err| err.format(&mut cmd))
    }

    /// Whether this invocation is the hidden SCM service entry point
    /// (`service run`). That path installs its own file subscriber in
    /// `service_main_inner`, so main must not pre-install the stdout
    /// subscriber (a global default makes the later try_init a silent no-op
    /// and every service log line would be lost).
    pub fn is_service_run(&self) -> bool {
        matches!(
            self.command,
            Some(Commands::Service {
                cmd: ServiceCmd::Run { .. }
            })
        )
    }
}

#[derive(Subcommand, Debug, Clone)]
pub enum Commands {
    #[clap(about = "Interactive setup, add or remove forwards, inspect or uninstall",
        help_template = help::PAGE, after_help = help::INTERACTIVE)]
    Guide {
        #[clap(subcommand)]
        action: Option<GuideCmd>,
    },

    #[clap(about = "List local services or inspect one service and its connections",
        help_template = help::PAGE, after_help = help::STATUS)]
    Status(StatusArgs),

    #[clap(
        about = "Install, control or remove system services. Inspect with status",
        arg_required_else_help = true,
        help_template = help::PAGE, subcommand_help_heading = "SERVICE ACTIONS",
        before_help = help::SERVICE, after_help = help::MANAGE
    )]
    Service {
        #[clap(subcommand)]
        cmd: ServiceCmd,
    },

    #[clap(
        about = "Set up a control connection and manage individual forwards",
        arg_required_else_help = true,
        help_template = help::PAGE, subcommand_help_heading = "CONFIG ACTIONS",
        before_help = help::CONFIG, after_help = help::FILES
    )]
    Config {
        #[clap(subcommand)]
        cmd: ConfigCmd,
    },

    #[clap(about = "Run an existing config in the foreground without installing a service",
        help_template = help::PAGE, after_help = help::RUN)]
    Run(RunArgs),

    #[clap(about = "Generate a Noise keypair",
        help_template = help::PAGE, after_help = help::GENKEY)]
    Genkey {
        #[clap(help = "Key exchange curve (default: x25519)")]
        #[clap(long, arg_enum, value_name = "CURVE")]
        curve: Option<KeypairType>,
    },

    #[clap(about = "Replace the installed binary with this one and restart all services",
        help_template = help::PAGE, after_help = help::UPGRADE)]
    Upgrade(UpgradeArgs),
}

/// Subcommands of `rathole-x config`: service and global field management.
#[derive(Subcommand, Debug, Clone)]
pub enum ConfigCmd {
    #[clap(about = "List configured forwards without querying runtime state",
        help_template = help::PAGE, after_help = help::LIST)]
    List(ListArgs),

    #[clap(about = "Add forwards with flags or batch specs. For prompts use guide add",
        help_template = help::PAGE, before_help = help::ADD, after_help = help::BATCH)]
    Add(Box<AddArgs>),

    #[clap(about = "Set the control address, heartbeats and transport for a config",
        help_template = help::PAGE, before_help = help::SET, after_help = help::TRANSPORT)]
    Set(Box<SetArgs>),

    #[clap(about = "Remove one forward. To pick it from a list use guide remove",
        help_template = help::PAGE, after_help = help::REMOVE)]
    Remove(RemoveArgs),

    #[clap(about = "Import supported settings and forwards from an older config",
        help_template = help::PAGE, after_help = help::IMPORT)]
    Import(ImportArgs),
}

#[derive(Subcommand, Debug, Clone)]
pub enum GuideCmd {
    /// Set up one new system service with its first forward
    Install,
    /// Add forwards to a service or a standalone config
    Add(GuideAddArgs),
    /// Choose one forward to remove; keep the service and config file
    #[clap(help_template = help::PAGE, after_help = help::GUIDE_REMOVE)]
    Remove(GuideForwardArgs),
    /// Pick a service and inspect its connections (read-only)
    Status,
    /// Choose one service, review the backup and deletion, then confirm
    Uninstall,
}

#[derive(Args, Debug, Clone, Default)]
pub struct GuideForwardArgs {
    /// Forward name, e.g. ssh; omit to choose interactively
    pub entry: Option<String>,
    /// Target system service, not the forward name
    #[clap(long, value_name = "SERVICE")]
    pub name: Option<String>,
    /// Use a standalone config file instead of a system service
    #[clap(
        short,
        long,
        parse(from_os_str),
        value_name = "FILE",
        conflicts_with = "name"
    )]
    pub config: Option<PathBuf>,
}

#[derive(Args, Debug, Clone, Default)]
pub struct GuideAddArgs {
    #[clap(flatten)]
    pub forward: GuideForwardArgs,

    /// Enable Noise for the entire config; prompts for a server key on clients
    #[clap(long)]
    pub noise: bool,
}

#[derive(Args, Debug, Clone, Default)]
pub struct ListArgs {
    #[clap(help = "Inspect a file (takes precedence over --name)")]
    #[clap(parse(from_os_str), short, long, value_name = "FILE")]
    pub config: Option<PathBuf>,

    #[clap(help = "Service name; optional with one installed service")]
    #[clap(long, value_name = "SERVICE")]
    pub name: Option<String>,

    #[clap(help = "Output JSON; may include unmasked tokens")]
    #[clap(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone, Default)]
pub struct RunArgs {
    #[clap(help = "Config file; the role is inferred for single-role configs")]
    #[clap(parse(from_os_str), short, long, value_name = "FILE")]
    pub config: Option<PathBuf>,

    #[clap(help = "Run [server] and listen for control connections")]
    #[clap(long, short, group = "mode")]
    pub server: bool,

    #[clap(help = "Run [client] and connect to the public host")]
    #[clap(long, group = "mode")]
    pub client: bool,
}

#[derive(ArgEnum, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ServiceTypeArg {
    #[default]
    Tcp,
    Udp,
}

/// The role a system service runs as: exactly one of server or client.
#[derive(ArgEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoleArg {
    Server,
    Client,
}

impl RoleArg {
    pub fn key(&self) -> &'static str {
        match self {
            RoleArg::Server => "server",
            RoleArg::Client => "client",
        }
    }
}

#[derive(Args, Debug, Clone, Default)]
pub struct AddArgs {
    #[clap(help = "Forward name shared by both hosts; omit only for batch specs")]
    #[clap(conflicts_with_all = &["client-specs", "server-specs"])]
    pub entry: Option<String>,

    #[clap(help = "Local system service, e.g. relay or home, not a forward name")]
    #[clap(long, value_name = "SERVICE")]
    pub name: Option<String>,

    #[clap(help = "Select a file instead of --name")]
    #[clap(
        parse(from_os_str),
        short,
        long,
        value_name = "FILE",
        conflicts_with = "name"
    )]
    pub config: Option<PathBuf>,

    #[clap(help = "Generate a token if omitted in a single forward")]
    #[clap(long)]
    pub yes: bool,

    #[clap(help = "Output JSON, which may include secrets")]
    #[clap(long)]
    pub json: bool,

    #[clap(help = "Required on server: public listening address")]
    #[clap(
        long,
        value_name = "HOST:PORT",
        conflicts_with = "local-addr",
        help_heading = "Single forward"
    )]
    pub bind_addr: Option<String>,

    #[clap(help = "Required on client: local application address")]
    #[clap(long, value_name = "HOST:PORT", help_heading = "Single forward")]
    pub local_addr: Option<String>,

    #[clap(help = "Forward protocol (default: tcp)")]
    #[clap(
        long = "type",
        arg_enum,
        value_name = "PROTO",
        help_heading = "Single forward"
    )]
    pub service_type: Option<ServiceTypeArg>,

    #[clap(help = "Shared token; use guide add for a hidden prompt or --yes to generate")]
    #[clap(long, help_heading = "Single forward")]
    pub token: Option<String>,

    #[clap(help = "Client: name:NAME;local:HOST:PORT[;token:VALUE;type:udp]")]
    #[clap(
        long = "client",
        value_name = "SPEC",
        multiple_occurrences(true),
        help_heading = "Batch forwards (repeat one side)"
    )]
    pub client_specs: Vec<String>,

    #[clap(help = "Server: name:NAME;bind:HOST:PORT[;token:VALUE;type:udp]")]
    #[clap(
        long = "server",
        value_name = "SPEC",
        multiple_occurrences(true),
        help_heading = "Batch forwards (repeat one side)"
    )]
    pub server_specs: Vec<String>,

    #[clap(help = "Enable Noise; server generates keys, client needs a public key")]
    #[clap(long, help_heading = "Encryption (entire config)")]
    pub noise: bool,

    #[clap(help = "Server public key for clients; requires --noise")]
    #[clap(
        long,
        requires = "noise",
        value_name = "PUBLIC_KEY",
        help_heading = "Encryption (entire config)"
    )]
    pub noise_key: Option<String>,

    /// One-shot Windows relay for a confirmed interactive add, never a token.
    #[clap(long, hide = true, requires_all = &["config", "yes"], conflicts_with = "json")]
    pub add_pipe: Option<u128>,
}

#[derive(Args, Debug, Clone, Default)]
pub struct ImportArgs {
    #[clap(help = "Source file containing either [server] or [client]")]
    #[clap(value_name = "OLD_CONFIG", parse(from_os_str))]
    pub source: PathBuf,

    #[clap(help = "Destination file instead of --name")]
    #[clap(
        parse(from_os_str),
        short,
        long,
        value_name = "FILE",
        conflicts_with = "name"
    )]
    pub config: Option<PathBuf>,

    #[clap(help = "Target service; optional with one installed service")]
    #[clap(long, value_name = "SERVICE")]
    pub name: Option<String>,

    #[clap(help = "Output the import report as JSON")]
    #[clap(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone, Default)]
pub struct RemoveArgs {
    #[clap(help = "Forward to remove, e.g. ssh; find names with config list")]
    pub entry: String,

    #[clap(help = "Select a file instead of --name")]
    #[clap(
        parse(from_os_str),
        short,
        long,
        value_name = "FILE",
        conflicts_with = "name"
    )]
    pub config: Option<PathBuf>,

    #[clap(help = "Service name; optional with one installed service")]
    #[clap(long, value_name = "SERVICE")]
    pub name: Option<String>,

    #[clap(help = "Output JSON; requires --yes")]
    #[clap(long)]
    pub json: bool,

    #[clap(help = "Confirm removal; required for unattended use")]
    #[clap(long)]
    pub yes: bool,

    /// Reviewed role, protocol and endpoint for a guided removal across UAC.
    #[clap(long, hide = true, requires_all = &["config", "yes"], conflicts_with = "json")]
    pub expect_forward: Option<String>,
}

#[derive(Args, Debug, Clone, Default)]
pub struct InstallArgs {
    #[clap(help = "Public host: server; private host: client")]
    #[clap(
        arg_enum,
        value_name = "server|client",
        hide_possible_values = true,
        required = true
    )]
    pub role: Option<RoleArg>,

    #[clap(help = "Service name (letters, digits, - or _); required unless -c supplies the name")]
    #[clap(long, value_name = "SERVICE", required_unless_present = "config")]
    pub name: Option<String>,

    #[clap(help = "Use SERVICE.toml; the filename supplies --name when omitted")]
    #[clap(parse(from_os_str), short, long, value_name = "FILE")]
    pub config: Option<PathBuf>,

    #[clap(help = "Windows only: allow non-admin users to edit the config")]
    #[clap(long)]
    pub allow_user_config: bool,

    /// The Windows installer passes one forward through an anonymous pipe.
    #[clap(long, hide = true, requires_all = &["yes", "name"],
        conflicts_with_all = &["config", "allow-user-config", "setup-pipe", "json"])]
    pub setup_stdin: bool,

    #[clap(long, hide = true, requires_all = &["yes", "name"],
        conflicts_with_all = &["config", "allow-user-config", "json"])]
    pub setup_pipe: Option<u128>,

    #[clap(help = "Output JSON; requires --yes")]
    #[clap(long)]
    pub json: bool,

    #[clap(help = "Confirm installation; required unattended, does not bypass OS permissions")]
    #[clap(long)]
    pub yes: bool,
}

#[derive(Args, Debug, Clone, Default)]
pub struct StatusArgs {
    #[clap(
        value_name = "SERVICE",
        conflicts_with = "name",
        help = "Local service name, e.g. relay; omit the target to list all services"
    )]
    pub service: Option<String>,

    #[clap(
        long,
        value_name = "SERVICE",
        help = "Alternative to the positional service name; use only one"
    )]
    pub name: Option<String>,

    #[clap(help = "Inspect a specific file, with or without a service name")]
    #[clap(parse(from_os_str), short, long, value_name = "FILE")]
    pub config: Option<PathBuf>,

    #[clap(help = "Output one JSON object with result or error.message")]
    #[clap(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone, Default)]
pub struct UninstallArgs {
    #[clap(help = "Service to uninstall; optional with one installed service")]
    #[clap(long, value_name = "SERVICE", conflicts_with = "all")]
    pub name: Option<String>,

    #[clap(help = "Locate the service by config path for cleanup")]
    #[clap(
        parse(from_os_str),
        short,
        long,
        value_name = "FILE",
        conflicts_with = "all"
    )]
    pub config: Option<PathBuf>,

    #[clap(
        help = "Back up all registered configs, then uninstall services and remove the shared binary"
    )]
    #[clap(long, conflicts_with_all = &["name", "config"])]
    pub all: bool,

    #[clap(help = "Output JSON; requires --yes")]
    #[clap(long)]
    pub json: bool,

    #[clap(help = "Confirm uninstall and original config deletion; never skips backup")]
    #[clap(long)]
    pub yes: bool,

    /// Only remove the registration owned by the graphical installer.
    #[clap(long, hide = true, arg_enum, requires_all = &["yes", "name"],
        conflicts_with_all = &["config", "all", "json"])]
    pub setup_role: Option<RoleArg>,
}

#[derive(ArgEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportTypeArg {
    Tcp,
    Tls,
    Noise,
    Websocket,
}

impl TransportTypeArg {
    pub fn key(&self) -> &'static str {
        match self {
            TransportTypeArg::Tcp => "tcp",
            TransportTypeArg::Tls => "tls",
            TransportTypeArg::Noise => "noise",
            TransportTypeArg::Websocket => "websocket",
        }
    }
}

#[derive(Args, Debug, Clone, Default)]
pub struct SetArgs {
    #[clap(help = "Target service; optional with one installed service")]
    #[clap(long, value_name = "SERVICE")]
    pub name: Option<String>,

    #[clap(help = "Select a file instead of --name")]
    #[clap(
        parse(from_os_str),
        short,
        long,
        value_name = "FILE",
        conflicts_with = "name"
    )]
    pub config: Option<PathBuf>,

    #[clap(help = "Default token for forwards without their own")]
    #[clap(long, value_name = "TOKEN")]
    pub default_token: Option<String>,

    #[clap(help = "Output JSON; may include tokens and private keys")]
    #[clap(long)]
    pub json: bool,

    #[clap(help = "Create or update [client]")]
    #[clap(long, group = "side", help_heading = "Private host (client)")]
    pub client: bool,

    #[clap(help = "Public control address; one server per config")]
    #[clap(long, value_name = "HOST:PORT", help_heading = "Private host (client)")]
    pub remote_addr: Option<String>,

    #[clap(help = "Prefer IPv6 for DNS resolution; bare flag means true")]
    #[clap(
        long,
        min_values(0),
        max_values(1),
        default_missing_value("true"),
        value_name = "BOOL",
        help_heading = "Private host (client)"
    )]
    pub prefer_ipv6: Option<bool>,

    #[clap(help = "Heartbeat timeout in seconds")]
    #[clap(long, value_name = "SEC", help_heading = "Private host (client)")]
    pub heartbeat_timeout: Option<u64>,

    #[clap(help = "Reconnect interval in seconds; must be positive")]
    #[clap(long, value_name = "SEC", help_heading = "Private host (client)")]
    pub retry_interval: Option<u64>,

    #[clap(help = "Create or update [server]")]
    #[clap(long, group = "side", help_heading = "Public host (server)")]
    pub server: bool,

    #[clap(help = "Control listener, not the published forward")]
    #[clap(long, value_name = "HOST:PORT", help_heading = "Public host (server)")]
    pub bind_addr: Option<String>,

    #[clap(help = "Seconds between heartbeats")]
    #[clap(long, value_name = "SEC", help_heading = "Public host (server)")]
    pub heartbeat_interval: Option<u64>,

    #[clap(help = "Match both peers")]
    #[clap(
        long,
        arg_enum,
        value_name = "MODE",
        help_heading = "Transport and encryption"
    )]
    pub transport: Option<TransportTypeArg>,

    #[clap(help = "Server: generate new Noise keys and print the public key")]
    #[clap(long, help_heading = "Transport and encryption")]
    pub noise: bool,

    #[clap(help = "Client: use the server's Noise public key")]
    #[clap(
        long,
        value_name = "PUBLIC_KEY",
        help_heading = "Transport and encryption"
    )]
    pub noise_key: Option<String>,

    #[clap(help = "Client: trusted TLS root certificate")]
    #[clap(long, value_name = "FILE", help_heading = "Transport and encryption")]
    pub trusted_root: Option<String>,

    #[clap(help = "Client: hostname in the server certificate")]
    #[clap(long, value_name = "HOST", help_heading = "Transport and encryption")]
    pub hostname: Option<String>,

    #[clap(help = "Server: TLS identity bundle (PKCS#12)")]
    #[clap(long, value_name = "FILE", help_heading = "Transport and encryption")]
    pub pkcs12: Option<String>,

    #[clap(help = "Server: password for the PKCS#12 file")]
    #[clap(
        long,
        value_name = "PASSWORD",
        help_heading = "Transport and encryption"
    )]
    pub pkcs12_password: Option<String>,

    #[clap(help = "Use TLS for WebSocket; bare flag means true")]
    #[clap(
        long,
        min_values(0),
        max_values(1),
        default_missing_value("true"),
        value_name = "BOOL",
        help_heading = "Transport and encryption"
    )]
    pub ws_tls: Option<bool>,

    #[clap(help = "Enable TCP_NODELAY; bare flag means true")]
    #[clap(
        long,
        min_values(0),
        max_values(1),
        default_missing_value("true"),
        value_name = "BOOL",
        help_heading = "TCP options"
    )]
    pub nodelay: Option<bool>,

    #[clap(help = "Idle seconds before keepalive probes")]
    #[clap(long, value_name = "SEC", help_heading = "TCP options")]
    pub keepalive_secs: Option<u64>,

    #[clap(help = "Seconds between keepalive probes")]
    #[clap(long, value_name = "SEC", help_heading = "TCP options")]
    pub keepalive_interval: Option<u64>,

    #[clap(help = "Proxy URL for the control connection")]
    #[clap(long, value_name = "URL", help_heading = "TCP options")]
    pub proxy: Option<String>,
}

/// Actions of `rathole-x service`.
#[derive(Subcommand, Debug, Clone)]
pub enum ServiceCmd {
    #[clap(about = "Install and start a server or client system service",
        help_template = help::PAGE, after_help = help::INSTALL)]
    Install(InstallArgs),
    #[clap(about = "Start an installed service", help_template = help::PAGE,
        after_help = "  rathole-x service start --name relay\n  rathole-x status relay")]
    Start(ServiceArgs),
    #[clap(about = "Stop forwarding but keep the config", help_template = help::PAGE,
        after_help = "  rathole-x service stop --name home\n  rathole-x status home")]
    Stop(ServiceArgs),
    #[clap(about = "Restart a service, briefly interrupting forwards", help_template = help::PAGE,
        after_help = "  rathole-x service restart --name relay\n  rathole-x status relay")]
    Restart(ServiceArgs),
    #[clap(about = "Back up the config to a temporary directory, uninstall and delete the original",
        help_template = help::PAGE, after_help = help::UNINSTALL)]
    Uninstall(UninstallArgs),

    /// Entry point used by the Windows service manager. Not for interactive use
    #[clap(hide = true)]
    Run {
        /// The configuration file the service runs with
        #[clap(long, parse(from_os_str))]
        config: PathBuf,
    },
}

#[derive(Args, Debug, Clone, Default)]
pub struct ServiceArgs {
    #[clap(help = "Service name from rathole-x status")]
    #[clap(long, value_name = "SERVICE", conflicts_with = "all")]
    pub name: Option<String>,

    #[clap(help = "Target all local services instead of --name")]
    #[clap(long, conflicts_with = "name")]
    pub all: bool,

    #[clap(long, help = "Output JSON")]
    pub json: bool,
}

#[derive(Args, Debug, Clone, Default)]
pub struct UpgradeArgs {
    #[clap(help = "Output JSON; requires --yes")]
    #[clap(long)]
    pub json: bool,

    #[clap(help = "Confirm the upgrade; required for unattended use")]
    #[clap(long)]
    pub yes: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(argv: &[&str]) -> std::result::Result<Cli, clap::Error> {
        Cli::try_parse_from(argv)
    }

    fn set_args(cli: Cli) -> SetArgs {
        match cli.command {
            Some(Commands::Config {
                cmd: ConfigCmd::Set(s),
            }) => *s,
            other => panic!("expected `config set`, got {:?}", other),
        }
    }

    #[test]
    fn add_entry_conflicts_with_spec_flags() {
        assert!(parse(&[
            "rathole-x",
            "config",
            "add",
            "mysvc",
            "--client",
            "name:a;local:127.0.0.1:8080",
        ])
        .is_err());
        assert!(parse(&[
            "rathole-x",
            "config",
            "add",
            "mysvc",
            "--server",
            "name:a;bind:0.0.0.0:8080",
        ])
        .is_err());
        // Each form alone still parses.
        assert!(parse(&["rathole-x", "config", "add", "mysvc", "--yes"]).is_ok());
        assert!(parse(&[
            "rathole-x",
            "config",
            "add",
            "--client",
            "name:a;local:127.0.0.1:8080",
        ])
        .is_ok());
    }

    #[test]
    fn add_bind_addr_conflicts_with_local_addr() {
        assert!(parse(&[
            "rathole-x",
            "config",
            "add",
            "mysvc",
            "--yes",
            "--bind-addr",
            "0.0.0.0:8080",
            "--local-addr",
            "127.0.0.1:8080",
        ])
        .is_err());
        assert!(parse(&[
            "rathole-x",
            "config",
            "add",
            "mysvc",
            "--yes",
            "--bind-addr",
            "0.0.0.0:8080",
        ])
        .is_ok());
    }

    #[test]
    fn add_noise_key_requires_noise() {
        assert!(parse(&[
            "rathole-x",
            "config",
            "add",
            "mysvc",
            "--yes",
            "--noise-key",
            "abc"
        ])
        .is_err());
        assert!(parse(&[
            "rathole-x",
            "config",
            "add",
            "mysvc",
            "--yes",
            "--noise",
            "--noise-key",
            "abc",
        ])
        .is_ok());
    }

    #[test]
    fn run_mode_flags_conflict() {
        // The shared `group = "mode"` makes --client/--server mutually
        // exclusive in clap 3.2 (ArgGroup defaults to multiple(false)).
        assert!(parse(&["rathole-x", "run", "--client", "--server"]).is_err());
        assert!(parse(&["rathole-x", "run", "--client"]).is_ok());
    }

    #[test]
    fn set_bool_flags_accept_optional_value() {
        // Bare flag: the missing value defaults to "true".
        let s = set_args(parse(&["rathole-x", "config", "set", "--client", "--nodelay"]).unwrap());
        assert_eq!(s.nodelay, Some(true));
        let s =
            set_args(parse(&["rathole-x", "config", "set", "--client", "--prefer-ipv6"]).unwrap());
        assert_eq!(s.prefer_ipv6, Some(true));
        let s = set_args(parse(&["rathole-x", "config", "set", "--client", "--ws-tls"]).unwrap());
        assert_eq!(s.ws_tls, Some(true));

        // Explicit values keep working in both spellings.
        let s = set_args(
            parse(&[
                "rathole-x",
                "config",
                "set",
                "--client",
                "--nodelay",
                "false",
            ])
            .unwrap(),
        );
        assert_eq!(s.nodelay, Some(false));
        let s =
            set_args(parse(&["rathole-x", "config", "set", "--client", "--ws-tls=false"]).unwrap());
        assert_eq!(s.ws_tls, Some(false));

        // Unset stays None.
        let s = set_args(parse(&["rathole-x", "config", "set", "--client"]).unwrap());
        assert_eq!(s.nodelay, None);
    }

    #[test]
    fn privileged_commands_accept_json_flag() {
        assert!(parse(&["rathole-x", "service", "start", "--json"]).is_ok());
        assert!(parse(&["rathole-x", "service", "stop", "--all", "--json"]).is_ok());
        assert!(parse(&["rathole-x", "service", "restart", "--json"]).is_ok());
        assert!(parse(&[
            "rathole-x",
            "service",
            "install",
            "server",
            "--name",
            "relay",
            "--yes",
            "--json"
        ])
        .is_ok());
        assert!(parse(&["rathole-x", "service", "uninstall", "--yes", "--json"]).is_ok());
        assert!(parse(&["rathole-x", "upgrade", "--yes", "--json"]).is_ok());
    }
    #[test]
    fn service_target_conflicts_and_install_role_are_parse_errors() {
        assert!(parse(&["rathole-x", "service", "install", "--name", "home", "--yes"]).is_err());
        assert!(parse(&["rathole-x", "service", "install", "client", "--yes"]).is_err());
        assert!(parse(&[
            "rathole-x",
            "service",
            "install",
            "client",
            "-c",
            "home.toml"
        ])
        .is_ok());
        assert!(parse(&["rathole-x", "service", "start", "--all", "--name", "svc"]).is_err());
        assert!(parse(&[
            "rathole-x",
            "service",
            "uninstall",
            "--all",
            "--name",
            "svc",
            "--yes",
        ])
        .is_err());
        assert!(parse(&[
            "rathole-x",
            "service",
            "uninstall",
            "--all",
            "--config",
            "svc.toml",
            "--yes",
        ])
        .is_err());
        assert!(parse(&[
            "rathole-x",
            "service",
            "uninstall",
            "--all",
            "--purge",
            "--yes",
        ])
        .is_err());
        assert!(parse(&["rathole-x", "service", "uninstall", "--all", "--yes"]).is_ok());
    }

    #[test]
    fn config_edit_config_and_name_conflict() {
        assert!(parse(&[
            "rathole-x",
            "config",
            "set",
            "--client",
            "--remote-addr",
            "host:2333",
            "--config",
            "client.toml",
            "--name",
            "client",
        ])
        .is_err());
        assert!(parse(&[
            "rathole-x",
            "config",
            "remove",
            "svc",
            "--config",
            "client.toml",
            "--name",
            "client",
        ])
        .is_err());
    }

    #[test]
    fn help_flag_follows_user_options() {
        let help = parse(&["rathole-x", "service", "install", "--help"])
            .unwrap_err()
            .to_string();
        assert!(help.find("--yes").unwrap() < help.find("-h, --help").unwrap());
    }
}
