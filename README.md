# rathole

![rathole-logo](./docs/img/rathole-logo.png)

[![GitHub stars](https://img.shields.io/github/stars/rapiz1/rathole)](https://github.com/rapiz1/rathole/stargazers)
[![GitHub release (latest SemVer)](https://img.shields.io/github/v/release/rapiz1/rathole)](https://github.com/rapiz1/rathole/releases)
![GitHub Workflow Status (branch)](https://img.shields.io/github/actions/workflow/status/rapiz1/rathole/rust.yml?branch=main)
[![GitHub all releases](https://img.shields.io/github/downloads/rapiz1/rathole/total)](https://github.com/rapiz1/rathole/releases)
[![Docker Pulls](https://img.shields.io/docker/pulls/rapiz1/rathole)](https://hub.docker.com/r/rapiz1/rathole)
[![Join the chat at https://gitter.im/rapiz1/rathole](https://badges.gitter.im/rapiz1/rathole.svg)](https://gitter.im/rapiz1/rathole?utm_source=badge&utm_medium=badge&utm_campaign=pr-badge&utm_content=badge)

[English](README.md) | [简体中文](README-zh.md)

A secure, stable and high-performance reverse proxy for NAT traversal, written in Rust

rathole, like [frp](https://github.com/fatedier/frp) and [ngrok](https://github.com/inconshreveable/ngrok), can help to expose the service on the device behind the NAT to the Internet, via a server with a public IP.

# rathole-x (fork)

[Download rathole-x for Windows or Linux](https://github.com/rede97/rathole-x/releases/latest) · [Build from source](docs/build-guide.md) · [简体中文](README-zh.md#rathole-x-fork)

`rathole-x` keeps [rathole](https://github.com/rapiz1/rathole)'s wire protocol and adds a CLI for installing services, managing forwards and checking live connections. Use **`rathole-x`**, not the upstream `rathole` binary, for the commands below. No hand-written TOML is needed.

## Architecture: reach a private SSH server

Suppose SSH already works at `127.0.0.1:22` on a home PC behind NAT. You want to reach it at `relay.example.com:2222` through a public VPS. Replace `relay.example.com` with the real address of your VPS.

```mermaid
flowchart LR
    User["SSH user"] -->|"TCP 2222"| Relay
    subgraph Public["Public VPS"]
        Relay["relay · server"]
        RelayConfig["relay.toml"] -.->|"hot reload"| Relay
    end
    subgraph Private["Home PC behind NAT"]
        Home["home · client"]
        HomeConfig["home.toml"] -.->|"hot reload"| Home
        Home -->|"127.0.0.1:22"| SSH["SSH server"]
    end
    Home -.->|"Opens control connection to TCP 2333"| Relay
    Relay <-->|"ssh forward · tunnel data"| Home
```

The home PC initiates the tunnel. No inbound port mapping is needed on its router. On the VPS, allow **2333/TCP** from the client and **2222/TCP** from authorized SSH users only. The tunnel token does **not** replace SSH authentication.

|What you choose|Public VPS|Home PC|
|---|---|---|
|Local system service (`--name`)|`relay`|`home`|
|Role, one per process|`server` listens for clients|`client` connects out|
|Control address (`config set`)|`--bind-addr 0.0.0.0:2333`|`--remote-addr relay.example.com:2333`|
|Forward (`config add`)|`ssh` → `--bind-addr 0.0.0.0:2222`|`ssh` → `--local-addr 127.0.0.1:22`|

One service owns one config and can carry multiple forwards. **Match the forward name, `--type` (`tcp` or `udp`) and token on both hosts.** The system service names can differ. `--transport` is a separate setting for the whole tunnel, not a forward's protocol.

## Quick start (Windows)

### 1. Choose the installer or terminal guide

**Windows installer:** download `rathole-x-x86_64-pc-windows-msvc-setup.exe` from [Releases](https://github.com/rede97/rathole-x/releases/latest) for most PCs. Choose `aarch64` for Windows on ARM or `i686` for 32-bit Windows. Open it and approve UAC. Setup uses Chinese on a Chinese Windows display and English otherwise. It installs one automatic service with its first forward. It won't replace an existing service or config.

**Portable ZIP:** extract the whole archive, then double-click `guide.cmd` to open the English menu. The window stays open so you can copy a generated token or backup path. Alternatively, open PowerShell beside `rathole-x.exe` and run `.\rathole-x.exe guide` or `.\rathole-x.exe guide install` for setup. Windows requests UAC only after you review and confirm the changes. On Linux use `sudo ./rathole-x guide install`.

### 2. Fill in one service on each host

|Field|Public server (VPS)|Private client (home PC)|
|---|---|---|
|Service name / role|`relay` / Server|`home` / Client|
|Tunnel listener / server address|`0.0.0.0:2333`|Your real VPS address, e.g. `relay.example.com:2333`|
|Forward name / protocol|`ssh` / TCP|`ssh` / TCP|
|Published address / local target|`0.0.0.0:2222`|`127.0.0.1:22`|
|Token|Keep the generated token (blank in the terminal generates one).|Paste the **same** token securely.|

Finish the public host first. Copy the generated token before closing the window. Use **Install and start** once on each machine. Allow the client to reach TCP 2333 and restrict TCP 2222 to authorized users in the firewall. Do not install a second service to add another port.

For an existing service, run these commands from the ZIP directory or the installed CLI directory (normally `%ProgramData%\rathole-x`):

```powershell
.\rathole-x.exe status
.\rathole-x.exe guide add --name home
.\rathole-x.exe guide status
```

`guide add` prompts for missing connection settings. Leave the next forward name empty to review a batch, or use `guide add ssh --name home` for one entry. Changes hot-reload. Cancel at review to discard everything. `guide add -c home.toml` edits a standalone file without installing a service. For scripts, use `config add` with explicit flags instead.

When you paste a token, dots appear immediately. Backspace removes the last character. To remove a forward, run `guide remove --name home` or `guide remove -c home.toml`. Pick a name, check the protocol and address, then confirm. This keeps the config file and service. Esc or **No** cancels.

Colors follow the output terminal by default. `--color always` forces color, `--color never` disables it, and `--json` is always plain. Run `.\rathole-x.exe --help` for examples or `.\rathole-x.exe help guide` for interactive tasks.

### 3. Verify from each side

```powershell
# On the VPS: inspect the service, then list just the configured forwards
.\rathole-x.exe status relay
.\rathole-x.exe config list --name relay

# On the home PC
.\rathole-x.exe status home

# From an allowed SSH client: use the home PC's account
ssh -p 2222 username@relay.example.com
```

`status home` and `status --name home` are equivalent. `status` lists registered services separately from configuration files without a service. A stopped service is still installed. `status -c home.toml` inspects a specific file. No administrator rights are required.

### One service, one named config

`service install client --name my_thinkpad` uses `%ProgramData%\rathole-x\my_thinkpad.toml` on Windows or `/etc/rathole-x/my_thinkpad.toml` on Linux. There is no implicit `default.toml`. Choose a unique name per host, including across roles. `version.toml` is directory metadata, not a service.

- `--name` is required unless `-c` supplies a path like `C:\relays\my_thinkpad.toml`. If both are given, the names must match. Use a dedicated service directory.
- Retrying a failed install reuses an existing valid config of the same role. A successful uninstall removes the original after backing it up, so a fresh install starts with a new config.
- A retained `default.toml` can still be inspected with `status default`. It is never automatically selected for edits, granted service permissions or targeted by `--all`. Use `-c` to edit a file that has no registered service.

|What you see|What to check|
|---|---|
|`Running` but no forwards|The process is up. Add a forward to the right service with `guide add --name NAME`.|
|Server `waiting`|Check that the client has a forward with the same name and token.|
|Client `retrying`|Check the control address, firewall on 2333, transport and credentials.|
|Connected, but SSH fails|Test local SSH on the home PC and check the VPS firewall on 2222.|
|No runtime snapshot|Run `status home --json` and inspect `result.runtime_availability.reason` and `result.config.access`.|

## Service lifecycle

**Installed with the Windows setup EXE?** Open **Settings → Apps → Installed apps → rathole-x (home) → Uninstall**, or launch **Uninstall rathole-x (home)** from Start. Verify the name and confirm. Save the displayed backup path. Other services are left alone. For a CLI installation, use `guide uninstall` or the commands below.

Run these **only when needed** on the host you intend to change. `config remove` affects one forward; `service uninstall` removes a system service.

```powershell
.\rathole-x.exe service restart --name home
.\rathole-x.exe config remove ssh --name home
.\rathole-x.exe service uninstall --name home
```

**Uninstall always backs up the config to a private directory under the system temp directory, prints its path, and deletes the original.** If backup fails, uninstall stops before removing any services. `--all` backs up all registered service configs first and also removes their shared binary. To clean up an old config without a registration, explicitly use `service uninstall --name NAME` or `-c FILE`.

- Temporary files can be cleared automatically. The backup contains real tokens and keys; move it to secure storage. To recover, reinstall the same role and use `config import "PATH_TO_BACKUP" --name home` to import supported settings and forwards.
- With `--json --yes`, read `result.backup_path` for one service, or `result.backups[].backup_path` with `--all`. A missing config produces `null` and does not block uninstall. `--yes` skips confirmation, not backup.
- To upgrade, run `.\rathole-x.exe upgrade` **from the verified new binary**. It stops the installed services, replaces the shared binary and restarts them. It does not download a release.
- Windows uses SCM with `LocalService` and a restricted service SID. Configs under `%ProgramData%\rathole-x` are readable by local users, but only administrators can edit them by default. `--allow-user-config` explicitly allows non-admin edits; use it only on a trusted host.
- **Linux:** use the same commands with `sudo ./rathole-x` for service actions and protected edits, and `./rathole-x status relay` for inspection. The CLI detects systemd or OpenRC, installs the protected binary under `/usr/local/lib/rathole-x`, and runs it as the non-login `rathole-x` account. Managed configs live in `/etc/rathole-x`. See [Linux service design](docs/linux-service.md).

## Config schema versioning

The `version.toml` file (written by `service install`) stamps the **major version** of the rathole-x build that installed the service. `config add`/`config set`/`config remove` refuse to touch a config whose stamped major version differs from the running CLI:

```text
This config is managed by rathole-x v0 but this CLI is v1.
Reinstall the service to upgrade: `rathole-x service uninstall --name <NAME> --yes` then `rathole-x service install <server|client> --name <NAME> --yes`.
```

Read-only commands (`status`, `config list`, `run`) and `install`/`uninstall` are never blocked by the stamp. Configs without a stamp (user-managed files) have no restriction.

**Rule for developers: any breaking config schema change (renamed/removed/retagged fields, changed semantics or defaults) MUST bump the major version.** Purely additive changes (new optional fields with serde defaults) do not require one. The stamp lives in `version.toml`, so the rathole config file itself stays parseable by upstream rathole.

## Docker

On Docker hosts, skip the init system entirely: Docker is the lifecycle manager (`restart` = crash respawn, the daemon = boot autostart, `docker stop` sends SIGTERM). The image **does not start or call systemd/OpenRC**. Its entrypoint does only the minimal mounted-config ownership initialization, then `exec`s foreground `rathole-x run` as non-root `rathole-x`; Docker manages the process and the daemon hot-reloads the mounted config.

```bash
docker build -t rathole-x .
docker run -d --name rathole-x -v rathole-x-conf:/etc/rathole-x --restart unless-stopped rathole-x
# The container starts empty and hibernates until a config exists. Bootstrap
# the mounted volume atomically; this needs neither TOML editing nor an init:
docker exec rathole-x rathole-x config set -c /etc/rathole-x/rathole-x.toml --client --remote-addr myserver.com:2333
docker exec rathole-x rathole-x config add -c /etc/rathole-x/rathole-x.toml myssh --local-addr 172.17.0.1:22 --token "$RATHOLE_TOKEN"
```

A ready-made [docker-compose.yml](examples/docker/docker-compose.yml) lives under `examples/docker/`. Client mode usually wants `network_mode: host` (or a `local` addr reachable from the container, like the docker bridge `172.17.0.1`); server mode can publish ports instead.

## Runtime connection status

On Windows, `status` also queries an ACL-protected **local-only, read-only** named pipe derived from the canonical config path; on Linux it connects to an abstract-namespace Unix socket under the same derived name. On both platforms any local user may request one bounded snapshot, no network listener is added, and Windows remote clients are rejected by the pipe. The `runtime` field is a local snapshot, not a network probe: it includes schema version, role, process ID and capture time; client services report `connecting`, `connected`, `retrying`, or `stopped` plus configured/resolved **control target** and connection/error times; server services report `waiting`, `connected`, or `stopped` plus the authenticated control-channel source and connection/disconnect metadata. It never exposes tokens, keys, payloads, or traffic.

`runtime: null` is normal when the process is stopped, uses an old binary or another config, or has not created its endpoint yet; `runtime_availability.reason` explains it without failing the static status result.

## CLI reference

Prefer explicit flags? This is an alternative for two existing services without an SSH forward. Supply the server token through a protected environment variable on the client. Command arguments can be visible to other processes; prefer `guide add ssh --name home` for a hidden prompt.

```powershell
# VPS: --yes generates a token when omitted
.\rathole-x.exe config add ssh --name relay --bind-addr 0.0.0.0:2222 --type tcp --yes

# Home PC: set the control address once per config
.\rathole-x.exe config set --name home --remote-addr relay.example.com:2333
.\rathole-x.exe config add ssh --name home --local-addr 127.0.0.1:22 --type tcp --token "$env:RATHOLE_TOKEN"
```

|Task|Command after `rathole-x`|
|---|---|
|List services / inspect one|`status` / `status home`|
|List, add or remove forwards|`config list --name home` · `guide add --name home` · `guide remove --name home`|
|Change connection settings|`config set --name home --retry-interval 5` · `config set --help`|
|Import an older client config|`config import old-client.toml --name home` (updates supported settings, skips existing forward names)|
|Run without installing|`guide add -c home.toml` then `run -c home.toml`; for a dual-role file choose `--server` or `--client`|
|Batch or UDP examples|`help config add` (repeat `--server SPEC` or `--client SPEC` for one role)|
|Noise encryption|`config set --name relay --noise` generates a new keypair; configure peers with `config set --name home --noise-key PUBLIC_KEY`. `genkey` prints keys without saving.|
|Control a service|`service start --name home` · `service stop --name home` · `service restart --name home`|

### Scripts and agents

`--help` includes a deployment prompt. `status --help` includes a read-only diagnosis prompt. See the [agent skill](skills/rathole-x-config/SKILL.md) for an automated workflow.

- `status`, `config` actions, public `service` actions and `upgrade` accept `--json`. Read one stdout object: `{"ok":true,"result":...}` or `{"ok":false,"error":{"message":...}}`. `status --json` separates `result.services` from `result.uninstalled_configs`; `status home --json` reports `result.service.installed`, `result.config` and `result.runtime` for one target.
- Unattended or JSON calls to `service install`, `service uninstall`, `config remove` and `upgrade` require explicit `--yes`. `config add` never opens the wizard. For a single forward without a token, `--yes` or `--json` generates one. Pass the same `--token` to the peer securely. `config set` does not take `--yes`.
- Config JSON may contain **unmasked tokens and private keys**. Prefer `status` for diagnostics and redact secrets before sharing any output.

---

> The following is the original README (upstream rathole documentation)

---

<!-- TOC -->

- [rathole](#rathole)
  - [Features](#features)
  - [Quickstart](#quickstart)
  - [Configuration](#configuration)
    - [Logging](#logging)
    - [Tuning](#tuning)
  - [Benchmark](#benchmark)
  - [Planning](#planning)
- [rathole-x (fork)](#rathole-x-fork)

<!-- /TOC -->

## Features

- **High Performance** Much higher throughput can be achieved than frp, and more stable when handling a large volume of connections. See [Benchmark](#benchmark)
- **Low Resource Consumption** Consumes much fewer memory than similar tools. See [Benchmark](#benchmark). [The binary can be](docs/build-guide.md) **as small as ~500KiB** to fit the constraints of devices, like embedded devices as routers.
- **Security** Tokens of services are mandatory and service-wise. The server and clients are responsible for their own configs. With the optional Noise Protocol, encryption can be configured at ease. No need to create a self-signed certificate! TLS is also supported.
- **Hot Reload** Services can be added or removed dynamically by hot-reloading the configuration file. HTTP API is WIP.


## CLI quick start (rathole-x)

The `rathole-x` binary is fully subcommand-based; running it bare prints the help. Start the daemon with `run -c` (the upstream positional `./rathole config.toml` form is not supported in this fork).

```bash
# Add forwarding services repeatedly; set the client control-channel server
# once per client config before its first add.
./rathole-x config set --client --remote-addr myserver.com:2333
./rathole-x config add --client "name:my_nas_ssh;local:127.0.0.1:22"
./rathole-x config add --client "name:database;local:127.0.0.1:5432"

# Tune [client]/[server] global fields and transports without editing the file
./rathole-x config set --server --bind-addr 0.0.0.0:2333 --noise            # generates a noise keypair
./rathole-x config set --client --remote-addr myserver.com:2333 --noise-key <SERVER_PUBLIC_KEY>
./rathole-x config set --server --transport tls --pkcs12 identity.pfx --pkcs12-password 1234
./rathole-x config set --client --default-token shared --heartbeat-timeout 60

# Show the service state and configuration as a tree (--json for scripts)
./rathole-x status
./rathole-x status --json

# Inspect and edit the config it maintains
./rathole-x config list -c config.toml
./rathole-x config remove my_nas_ssh -c config.toml

# Migrate an upstream rathole / old rathole-x config file: supported fields
# and services are copied in, existing entries are never overwritten, and
# unknown keys are reported as ignored.
./rathole-x config import old.toml --name home-nas

# --json writes exactly one envelope to stdout:
# {"ok":true,"result":...} or {"ok":false,"error":{"message":"..."}}.
# Confirmation-required actions need --yes in JSON/unattended use.
./rathole-x config add --client "name:my_nas_ssh;local:127.0.0.1:22" --json

# Batch-add several services in one write; add remains repeatable for later ports.
./rathole-x config add --client "name:nas;local:127.0.0.1:22" \
  --client "name:db;local:127.0.0.1:5432"

# Generate a noise keypair (replaces the removed --genkey flag)
./rathole-x genkey

# A run process selects exactly one role. A hand-written dual-section config
# requires --server or --client; production services remain separate.
./rathole-x run --server -c server.toml
# Install named services: exactly one role per service, one config file per
# service. A role-specific skeleton config is created automatically.
./rathole-x service install server --yes --name relay
./rathole-x service install client --yes --name home-nas

# Grant normal users write access to the config: the CLI detects the
# permission at runtime and skips UAC. No policy file is stored.
./rathole-x service install server --yes --name relay --allow-user-config

# Uninstall backs up each config in the system temp directory and removes the original.
# Save the reported backup paths. The last service also removes version.toml.
./rathole-x service uninstall --yes --name relay
./rathole-x service uninstall --yes --name home-nas
```

## Quickstart

A full-powered `rathole` can be obtained from the [release](https://github.com/rapiz1/rathole/releases) page. Or [build from source](docs/build-guide.md) **for other platforms and minimizing the binary**. A [Docker image](https://hub.docker.com/r/rapiz1/rathole) is also available.

The usage of `rathole` is very similar to frp. If you have experience with the latter, then the configuration is very easy for you. The only difference is that configuration of a service is split into the client side and the server side, and a token is mandatory.


1. On the server which has a public IP

Create `server.toml` with the following content and accommodate it to your needs.

```toml
# server.toml
[server]
bind_addr = "0.0.0.0:2333" # `2333` specifies the port that rathole listens for clients

[server.services.my_nas_ssh]
token = "use_a_secret_that_only_you_know" # Token that is used to authenticate the client for the service. Change to an arbitrary value.
bind_addr = "0.0.0.0:5202" # `5202` specifies the port that exposes `my_nas_ssh` to the Internet
```

Then run:

```bash
./rathole server.toml
```

2. On the host which is behind the NAT (your NAS)

Create `client.toml` with the following content and accommodate it to your needs.

```toml
# client.toml
[client]
remote_addr = "myserver.com:2333" # The address of the server. The port must be the same with the port in `server.bind_addr`

[client.services.my_nas_ssh]
token = "use_a_secret_that_only_you_know" # Must be the same with the server to pass the validation
local_addr = "127.0.0.1:22" # The address of the service that needs to be forwarded
```

Then run:

```bash
./rathole client.toml
```

3. Now the client will try to connect to the server `myserver.com` on port `2333`, and any traffic to `myserver.com:5202` will be forwarded to the client's port `22`.

So you can `ssh myserver.com:5202` to ssh to your NAS.

To run `rathole` run as a background service on Linux, checkout the [systemd examples](./examples/systemd).

## Configuration

`rathole` can automatically determine to run in the server mode or the client mode, according to the content of the configuration file, if only one of `[server]` and `[client]` block is present, like the example in [Quickstart](#quickstart).

But the `[client]` and `[server]` block can also be put in one file. Then on the server side, run `rathole --server config.toml` and on the client side, run `rathole --client config.toml` to explicitly tell `rathole` the running mode.

Before heading to the full configuration specification, it's recommend to skim [the configuration examples](./examples) to get a feeling of the configuration format.

See [Transport](./docs/transport.md) for more details about encryption and the `transport` block.

Here is the full configuration specification:

```toml
[client]
remote_addr = "example.com:2333" # Necessary. The address of the server
default_token = "default_token_if_not_specify" # Optional. The default token of services, if they don't define their own ones
heartbeat_timeout = 40 # Optional. Set to 0 to disable the application-layer heartbeat test. The value must be greater than `server.heartbeat_interval`. Default: 40 seconds
retry_interval = 1 # Optional. The interval between retry to connect to the server. Default: 1 second

[client.transport] # The whole block is optional. Specify which transport to use
type = "tcp" # Optional. Possible values: ["tcp", "tls", "noise"]. Default: "tcp"

[client.transport.tcp] # Optional. Also affects `noise` and `tls`
proxy = "socks5://user:passwd@127.0.0.1:1080" # Optional. The proxy used to connect to the server. `http` and `socks5` is supported.
nodelay = true # Optional. Determine whether to enable TCP_NODELAY, if applicable, to improve the latency but decrease the bandwidth. Default: true
keepalive_secs = 20 # Optional. Specify `tcp_keepalive_time` in `tcp(7)`, if applicable. Default: 20 seconds
keepalive_interval = 8 # Optional. Specify `tcp_keepalive_intvl` in `tcp(7)`, if applicable. Default: 8 seconds

[client.transport.tls] # Necessary if `type` is "tls"
trusted_root = "ca.pem" # Necessary. The certificate of CA that signed the server's certificate
hostname = "example.com" # Optional. The hostname that the client uses to validate the certificate. If not set, fallback to `client.remote_addr`

[client.transport.noise] # Noise protocol. See `docs/transport.md` for further explanation
pattern = "Noise_NK_25519_ChaChaPoly_BLAKE2s" # Optional. Default value as shown
local_private_key = "key_encoded_in_base64" # Optional
remote_public_key = "key_encoded_in_base64" # Optional

[client.transport.websocket] # Necessary if `type` is "websocket"
tls = true # If `true` then it will use settings in `client.transport.tls`

[client.services.service1] # A service that needs forwarding. The name `service1` can change arbitrarily, as long as identical to the name in the server's configuration
type = "tcp" # Optional. The protocol that needs forwarding. Possible values: ["tcp", "udp"]. Default: "tcp"
token = "whatever" # Necessary if `client.default_token` not set
local_addr = "127.0.0.1:1081" # Necessary. The address of the service that needs to be forwarded
nodelay = true # Optional. Override the `client.transport.nodelay` per service
retry_interval = 1 # Optional. The interval between retry to connect to the server. Default: inherits the global config

[client.services.service2] # Multiple services can be defined
local_addr = "127.0.0.1:1082"

[server]
bind_addr = "0.0.0.0:2333" # Necessary. The address that the server listens for clients. Generally only the port needs to be change.
default_token = "default_token_if_not_specify" # Optional
heartbeat_interval = 30 # Optional. The interval between two application-layer heartbeat. Set to 0 to disable sending heartbeat. Default: 30 seconds

[server.transport] # Same as `[client.transport]`
type = "tcp"

[server.transport.tcp] # Same as the client
nodelay = true
keepalive_secs = 20
keepalive_interval = 8

[server.transport.tls] # Necessary if `type` is "tls"
pkcs12 = "identify.pfx" # Necessary. pkcs12 file of server's certificate and private key
pkcs12_password = "password" # Necessary. Password of the pkcs12 file

[server.transport.noise] # Same as `[client.transport.noise]`
pattern = "Noise_NK_25519_ChaChaPoly_BLAKE2s"
local_private_key = "key_encoded_in_base64"
remote_public_key = "key_encoded_in_base64"

[server.transport.websocket] # Necessary if `type` is "websocket"
tls = true # If `true` then it will use settings in `server.transport.tls`

[server.services.service1] # The service name must be identical to the client side
type = "tcp" # Optional. Same as the client `[client.services.X.type]
token = "whatever" # Necessary if `server.default_token` not set
bind_addr = "0.0.0.0:8081" # Necessary. The address of the service is exposed at. Generally only the port needs to be change.
nodelay = true # Optional. Same as the client

[server.services.service2]
bind_addr = "0.0.0.1:8082"
```

### Logging

`rathole`, like many other Rust programs, use environment variables to control the logging level. `info`, `warn`, `error`, `debug`, `trace` are available.

```shell
RUST_LOG=error ./rathole config.toml
```

will run `rathole` with only error level logging.

If `RUST_LOG` is not present, the default logging level is `info`.

### Tuning

From v0.4.7, rathole enables TCP_NODELAY by default, which should benefit the latency and interactive applications like rdp, Minecraft servers. However, it slightly decreases the bandwidth.

If the bandwidth is more important, TCP_NODELAY can be opted out with `nodelay = false`.

## Benchmark

rathole has similar latency to [frp](https://github.com/fatedier/frp), but can handle a more connections, provide larger bandwidth, with less memory usage.

For more details, see the separate page [Benchmark](./docs/benchmark.md).

**However, don't take it from here that `rathole` can magically make your forwarded service faster several times than before.** The benchmark is done on local loopback, indicating the performance when the task is cpu-bounded. One can gain quite a improvement if the network is not the bottleneck. Unfortunately, that's not true for many users. In that case, the main benefit is lower resource consumption, while the bandwidth and the latency may not improved significantly.

![http_throughput](./docs/img/http_throughput.svg)
![tcp_bitrate](./docs/img/tcp_bitrate.svg)
![udp_bitrate](./docs/img/udp_bitrate.svg)
![mem](./docs/img/mem-graph.png)

## Planning

- [ ] HTTP APIs for configuration

[Out of Scope](./docs/out-of-scope.md) lists features that are not planned to be implemented and why.
