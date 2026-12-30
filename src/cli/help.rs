//! Offline help for the CLI. Keep examples usable without a browser.

pub(super) const ROOT: &str =
    "{name} {version}  {about}\n\nUsage: {usage}\n\n{before-help}{all-args}{after-help}";
pub(super) const PAGE: &str = "{about}\n\nUsage: {usage}\n\n{before-help}{all-args}{after-help}";

pub(super) const START: &str = "Start here
  rathole-x guide                     Set up a service, manage forwards, inspect or uninstall
  rathole-x status                    List local system services and roles
  rathole-x status relay              Inspect relay's config, process and connections
  rathole-x config list --name relay  List configured forwards only
  rathole-x guide add --name home     Add forwards to home, then review and save
  rathole-x guide remove --name home  Pick a forward to remove without uninstalling home";

pub(super) const SHORT: &str = "First deployment: rathole-x --help. Command examples: rathole-x help config add.
Agent prompt: Run rathole-x status --json, summarize local roles without secrets, and change nothing.";

pub(super) const GUIDE: &str = r#"Example: reach a private SSH server through port 2222 on a public host
  --name selects a local system service. Each has one role, one config and any number of forwards.
  The service names (relay and home) are local; the forward name (ssh) must match across hosts.

1. Public host (server): install relay, publish TCP port 2222 and save the generated token securely
  rathole-x service install server --name relay
  rathole-x config add ssh --name relay --bind-addr 0.0.0.0:2222 --yes

2. Private host (client): replace the public hostname, select tcp, enter 127.0.0.1:22 and paste the token
  rathole-x service install client --name home
  rathole-x config set --name home --remote-addr relay.example.com:2333
  rathole-x guide add ssh --name home
  rathole-x status home

  Port 2333 carries the tunnel. SSH users connect to 2222. Limit public access in the firewall.
  In PowerShell, use .\rathole-x.exe for an executable in the current directory.
  Windows requests UAC as needed. On Linux use sudo for service actions and protected writes.
  Prefer standalone files? See rathole-x help config.

Agent prompt (copy and replace the bracketed values)
  Use rathole-x to forward [private host:port] over [TCP/UDP] to [public host:port].
  Run rathole-x status --json on each host, then status NAME --json to check the roles.
  Ask me for missing hosts, control addresses or authorization. Present the target services,
  forward names and commands for approval before making changes. Use service install and config
  commands only. Do not edit TOML by hand or touch unrelated services. Use --yes only when
  authorized and necessary. Match forward names, protocols and tokens. Never echo tokens or keys.
  Check ok, redact error.message on failure, then verify status and actual forwarding on both hosts.

GitHub: https://github.com/rede97/rathole-x"#;

pub(super) const INTERACTIVE: &str = "Open a terminal and choose a task, or skip the menu:
  rathole-x guide install           New service and first forward, in one review
  rathole-x guide add --name home   Add one or more forwards to an installed service
  rathole-x guide add ssh -c a.toml Add ssh to a standalone file without installing
  rathole-x guide remove            Select a config, then a forward to remove
  rathole-x guide status            Select a service to inspect
  rathole-x guide uninstall         Confirm backup and removal of one service

Choose server on a public host, client on a private host. A service name identifies this machine's
config. The forward name, TCP/UDP protocol and token must match the other host. Token input
shows dots as you paste. Windows requests UAC only after review. On Linux, use sudo for changes.
For scripts use service, config and status instead of guide.";

pub(super) const CONFIG: &str = "Choose the target first
  --name home   Select a service, not a forward. Find names with rathole-x status.
  -c home.toml  Select a file instead. This does not install a service.
  Omit the target only with a single installed service. Use set for the control connection and
  add/remove for individual forwards.";

pub(super) const FILES: &str = "Standalone files (no manual TOML editing)
  Public host: listen for clients on 2333 and publish SSH on 2222
  rathole-x config set -c relay.toml --server --bind-addr 0.0.0.0:2333
  rathole-x config add ssh -c relay.toml --bind-addr 0.0.0.0:2222 --yes
  rathole-x run -c relay.toml

  Private host: replace the hostname; select tcp, enter 127.0.0.1:22 and paste the public host's token
  rathole-x config set -c home.toml --client --remote-addr relay.example.com:2333
  rathole-x guide add ssh -c home.toml
  rathole-x run -c home.toml

  Inspect: rathole-x status -c home.toml. For batch examples: rathole-x help config add.";

pub(super) const ADD: &str =
    "Prefer step-by-step prompts? Run guide add. Plain config add never opens the wizard.
  rathole-x guide add --name home
  The wizard reads the target role, asks for missing values and requests UAC only after review.

One forward: --name selects the system service, ssh is the shared forward name.
  Public host (server): --bind-addr publishes the port. --yes generates a token when omitted.
  rathole-x config add ssh --name relay --bind-addr 0.0.0.0:2222 --yes

  Private host (client): set the control address once. --local-addr points to the application.
  rathole-x config set --name home --remote-addr relay.example.com:2333
  rathole-x config add ssh --name home --local-addr 127.0.0.1:22 --token <TOKEN>
  Replace <TOKEN> with the server's token. To keep secrets out of command history, use guide add.
  Match the forward name, --type and token on both hosts. Do not generate two tokens.";

pub(super) const BATCH: &str = r#"Batches: repeat SPEC for one role, saved together. Omit ENTRY.
  rathole-x config add -c r.toml --server "name:a;bind:[::]:8001" --server "name:b;bind:[::]:8002"
  rathole-x guide add --name home --client "name:a;local:127.0.0.1:80;token:<TOKEN>"
  Set token and type per entry; replace <TOKEN>. The control address does not belong in a SPEC.

UDP example (use --type udp on both hosts)
  rathole-x config add game --name relay --bind-addr 0.0.0.0:7777 --type udp --yes
  rathole-x config add game --name home --local-addr 127.0.0.1:7777 --type udp --token "<TOKEN>""#;

pub(super) const SET: &str =
    "New files need a role and control address. Existing single-role files need only the changes.
  rathole-x config set -c relay.toml --server --bind-addr 0.0.0.0:2333
  rathole-x config set -c home.toml --client --remote-addr relay.example.com:2333
  Port 2333 is for the control connection. Use config add --bind-addr to publish a forward.";

pub(super) const TRANSPORT: &str = r#"Adjust an existing service (no --yes)
  rathole-x config set --name home --heartbeat-timeout 60 --prefer-ipv6 false
  rathole-x config set --name home --nodelay --retry-interval 5

Switch both hosts to Noise: the server generates new keys. Replace <PUBLIC_KEY> with its public key.
  rathole-x config set --name relay --noise
  rathole-x config set --name home --noise-key "<PUBLIC_KEY>"
  --transport applies to the entire config. Choose TCP or UDP per forward with config add --type."#;

pub(super) const LIST: &str = "Examples
  rathole-x config list --name relay
  rathole-x config list -c home.toml --json
  Human output masks tokens. Config JSON may contain credentials; keep it out of logs and chat.
  To list system services use rathole-x status; for connections use rathole-x status relay.";

pub(super) const GUIDE_REMOVE: &str = "Remove one forward, not a service
  rathole-x guide remove                  Choose a service or a standalone file
  rathole-x guide remove --name home      List forwards in the home service
  rathole-x guide remove ssh -c home.toml Review ssh in a specific file

Check the protocol and address before confirming. Esc or No cancels. Other forwards and the
peer config are left alone. To back up the config and uninstall a service, use guide uninstall.";

pub(super) const REMOVE: &str =
    "Check relay first. Removing ssh neither uninstalls relay nor edits its peer.
  rathole-x guide remove --name relay
  rathole-x config list --name relay
  rathole-x config remove ssh --name relay
  rathole-x config remove ssh -c home.toml --yes --json";

pub(super) const IMPORT: &str =
    "Give the old file first and select the destination with --name or -c
  rathole-x config import old-client.toml --name home
  rathole-x config import old-server.toml -c relay.toml --json
  Roles must match. New files adopt the source role. Import updates supported global settings
  but skips existing forwards. Check applied, skipped and ignored in the import report.";

pub(super) const STATUS: &str = "What do you want to check? (read-only, no elevation)
  rathole-x status                    All local services: names, roles and process state
  rathole-x status relay              One service: config, control address and connections
  rathole-x status -c home.toml       Inspect a file, including one used by run
  rathole-x config list --name home   Configured forwards only, not live connections

Reading the result
  Running describes the process, not the tunnel. A waiting server has no connected client yet.
  If retrying, check the control address, forward name and token.
  An unavailable snapshot does not mean the tunnel is down.
  rathole-x status --json       Registered: result.services. Config only: result.uninstalled_configs.
  rathole-x status home --json  Details in result.config and result.runtime

Agent prompt (read-only diagnosis)
  Run rathole-x status --json, then status NAME --json. Distinguish process state, config access
  and forwarding connections. Report redacted evidence and next steps. Do not edit or restart.";

pub(super) const SERVICE: &str = "Read-only checks (no installation or elevation required)
  rathole-x status                    List local services and their server/client roles
  rathole-x status relay              Inspect a service's process, config and connections
  rathole-x config list --name relay  List only the forwards in its config";

pub(super) const MANAGE: &str =
    "Choose the host's role at install time. No reinstall is needed to add a port.
  rathole-x service install server --name relay
  rathole-x guide add --name relay
  rathole-x status relay
  To restart: rathole-x service restart --name relay. --all affects every local service.
  Windows uses UAC; Linux requires sudo.";

pub(super) const INSTALL: &str =
    "Each service has its own file: --name my_thinkpad selects my_thinkpad.toml.
  Supply --name or -c SERVICE.toml. A matching config is reused. No default.toml is implied.
  Choose one group per host. Install starts the service and creates a config if missing.
  Public host (server): listens for clients on 0.0.0.0:2333 by default
  rathole-x service install server --name relay
  rathole-x guide add --name relay

  Private host (client): the wizard prompts for the real control address and local target
  rathole-x service install client --name home
  rathole-x guide add --name home

  Windows requests UAC as needed. Linux requires sudo. Unattended example:
  rathole-x service install client --name home --yes --json";

pub(super) const UNINSTALL: &str =
    "Check the service first. Existing configs are backed up to a temporary directory.
  rathole-x status relay
  rathole-x service uninstall --name relay

  If backup fails, uninstall stops. The original is deleted after uninstall.
  --yes only skips confirmation. --all backs up all registered configs before removing any service.
  See result.backup_path or result.backups[].backup_path in JSON; null means no file existed.
  Backups contain credentials. Move them to secure storage before temporary files are cleared.
  To remove just a forward: rathole-x config remove ssh --name relay.";

pub(super) const RUN: &str = r#"Run an existing config. Press Ctrl+C to stop.
  rathole-x run -c home.toml
  rathole-x run --server -c relay.toml
  One process runs one role. If both [server] and [client] exist, choose --server or --client.
  Without -c, Windows reads %ProgramData%\rathole-x\rathole-x.toml; Linux reads
  /etc/rathole-x/rathole-x.toml. Check from another terminal with rathole-x status -c home.toml."#;

pub(super) const GENKEY: &str =
    "Print a keypair without editing a config. Keep the private key secret.
  rathole-x genkey --curve x25519
  To generate and save a new server keypair directly: rathole-x config set --name relay --noise.";

pub(super) const UPGRADE: &str = "Run from a verified new binary. This does not download anything. All services will be interrupted.
  rathole-x --version
  rathole-x upgrade
  rathole-x status";
