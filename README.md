# rathole-x

**English** · [简体中文](README-zh.md) · [All releases](https://github.com/rede97/rathole-x/releases/latest) · [Build from source](docs/build-guide.md)

**rathole-x is an easy-to-deploy fork of [rathole](https://github.com/rapiz1/rathole).** Use the three-step Windows installer or the interactive Linux guide to create a system service, enable startup at boot and add your first port forward. **No hand-written TOML required.**

Reach TCP or UDP services at home or in the office through a public server, without forwarding ports on your router. rathole-x keeps the upstream wire protocol. Once deployed, you can [check live connections](#check-services-and-troubleshoot-connections) and [add or remove forwards](#manage-forwards-and-uninstall) without reinstalling.

## Windows quick installer

**[Download the Windows x64 installer (recommended for most PCs)](https://github.com/rede97/rathole-x/releases/latest/download/rathole-x-x86_64-pc-windows-msvc-setup.exe)**

Other options: [Windows ARM64](https://github.com/rede97/rathole-x/releases/latest/download/rathole-x-aarch64-pc-windows-msvc-setup.exe) · [32-bit Windows](https://github.com/rede97/rathole-x/releases/latest/download/rathole-x-i686-pc-windows-msvc-setup.exe) · [Portable x64 ZIP](https://github.com/rede97/rathole-x/releases/latest/download/rathole-x-x86_64-pc-windows-msvc.zip) · [Linux instructions](#linux-and-portable-windows)

Starting with **v0.5.11**, download the file ending in `-setup.exe`, double-click it and approve the Windows administrator prompt (UAC). **No extraction or command line required.** Setup and uninstall use Chinese on a Chinese Windows display and English otherwise.

- **Already have a public server?** Install only on the private PC. Choose **Client** and ask the server administrator for the tunnel address, forward name, protocol and shared token.
- **Starting from scratch?** Set up the public server first, copy its token, then set up the private client. For a Linux VPS, start with the [Linux guide](#linux-and-portable-windows).
- **Already running a service on this PC?** [Add another forward](#manage-forwards-and-uninstall) instead of reinstalling. Setup won't overwrite an existing service or config.

### Three steps to reach a home SSH server

Suppose SSH is already listening on `127.0.0.1:22` on your home PC. You want to reach it through port `2222` on a public VPS. Replace `relay.example.com` with **the VPS's actual public IP or hostname**.

|Wizard page|Public VPS (first)|Home PC (second)|
|---|---|---|
|**1 / 3 This PC and the tunnel**|Choose **Server**, name the service `relay`|Choose **Client**, name the service `home`|
|Tunnel address|Tunnel listener: `0.0.0.0:2333`|Server address: `relay.example.com:2333`|
|**2 / 3 Forward a port**|Name: `ssh`, protocol: `TCP`|Name: `ssh`, protocol: `TCP`|
|Forward address|Public listener: `0.0.0.0:2222`|Local target: `127.0.0.1:22`|
|Shared token|Keep the generated token|Paste the **same token** from the server|
|**3 / 3 Review your settings**|Click **Install**, then **Copy token** before closing|Check both addresses and click **Install**|

The review page hides the token. **Back** preserves your edits. The service starts immediately and at every Windows startup. **Service names** are local and can differ. **Forward name, protocol and token** must match on both hosts. Transfer the token securely.

> The client connects to the tunnel on `2333`. SSH users connect to `2222`. `0.0.0.0` listens on every interface; never enter it as the client's server address. In the VPS security group and firewall, allow TCP 2333 from the client and TCP 2222 only from authorized SSH users. The tunnel token does not replace SSH authentication.

Test from an authorized machine using an SSH account on the **home PC**:

```sh
ssh -p 2222 username@relay.example.com
```

### How the connection works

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
    Home -.->|"Opens connection to TCP 2333"| Relay
    Relay <-->|"ssh forward · tunnel data"| Home
```

## Linux and portable Windows

**Linux VPS:** [Download the Linux x86_64 archive](https://github.com/rede97/rathole-x/releases/latest/download/rathole-x-x86_64-unknown-linux-musl.tar.gz). Run these commands from the download directory. Use the public VPS column above and leave the token blank to generate one. For other CPUs, choose the matching `.tar.gz` from [Releases](https://github.com/rede97/rathole-x/releases/latest) and substitute its filename.

```sh
tar -xzf rathole-x-x86_64-unknown-linux-musl.tar.gz
sudo ./rathole-x guide install
```

The guide detects systemd or OpenRC. Services run under the non-login `rathole-x` account with configs in `/etc/rathole-x`. Use `sudo` for service actions and protected changes, but not for `./rathole-x status relay`. See [Linux service management](docs/linux-service.md).

**Portable Windows ZIP:** extract the whole archive, then double-click `guide.cmd` or run `.\rathole-x.exe guide` in its directory. The terminal guide is in English and requests UAC only after review. To run without installing a service, create a standalone config with `guide add -c home.toml`, then run `run -c home.toml` in the foreground.

## Check services and troubleshoot connections

Open PowerShell on the installed PC. You don't need administrator rights or a separate ZIP download for these checks.

```powershell
cd "$env:ProgramData\rathole-x"
.\rathole-x.exe status
.\rathole-x.exe status home
.\rathole-x.exe config list --name home
```

`status` lists local services separately from unregistered config files. `status home` (or `status --name home`) shows one service's process, addresses and connections. `config list` shows configured forwards only. Replace `home` with `relay` on the public host.

|What you see|What to check|
|---|---|
|`Running`|The process is up. Look for `status: ok` on the `ssh` forward, then test an actual SSH connection.|
|Server `waiting`|No client has connected yet. Check that the client is running and that the forward name, protocol and token match.|
|Client `retrying`|Check the server address, tunnel port `2333`, firewall rules, transport and credentials.|
|Connected, but SSH fails|Test SSH locally on the home PC, then check the VPS firewall and security group for port `2222`.|
|No runtime snapshot|Run `status home --json` and inspect `result.runtime_availability.reason` and `result.config.access`.|

## Manage forwards and uninstall

**No reinstall is needed to change ports.** Each system service has one role, one matching config file and any number of forwards. From the PowerShell directory above, choose the action you need:

|Task|Command|
|---|---|
|Add forwards to `home`|`.\rathole-x.exe guide add --name home`|
|Remove one forward, keeping the service and config|`.\rathole-x.exe guide remove --name home`|
|Restart the service, briefly interrupting all its forwards|`.\rathole-x.exe service restart --name home`|

To add a batch, leave the next forward name blank to review and save. Dots appear as you paste a token. Changes to forwards hot-reload. Editing one host does not update its peer.

**Installed with the Windows EXE?** Open **Settings → Apps → Installed apps → rathole-x (home) → Uninstall**, or launch **Uninstall rathole-x (home)** from Start. Check the name, confirm and copy the displayed backup path. For a CLI installation, run `.\rathole-x.exe guide uninstall`.

> **Uninstall deletes the original config.** If the file exists, it is first backed up to a private folder under the system temporary directory. A failed backup stops the uninstall. Move backups to secure storage promptly: they contain tokens and keys. Removing `home` leaves other services alone.

<details>
<summary>Config locations, upgrades, recovery and bulk removal</summary>

- Windows uses `%ProgramData%\rathole-x\home.toml`; Linux uses `/etc/rathole-x/home.toml`. There is no implicit `default.toml`. `version.toml` is directory metadata. Inspect older files with `status -c FILE`. Unregistered configs are never selected automatically.
- The CLI command `service install client --name home` can reuse a valid config of the same role. Alternatively, `-c C:\relays\home.toml` supplies the service name from the filename. If both options are given, the names must match. Use a dedicated service directory.
- Windows services use `LocalService` and restricted service SIDs. Managed configs are readable by local users, but only administrators can edit them by default. Use `--allow-user-config` only on trusted hosts.
- To upgrade, run `.\rathole-x.exe upgrade` from the extracted, verified **new ZIP**. This stops all installed services, replaces the shared binary and restarts them. It does not download a release.
- To recover, use the CLI to reinstall the same role, then run `config import "PATH_TO_BACKUP" --name home` to restore supported settings and forwards. Import skips existing forward names.
- `service uninstall --all` backs up all registered configs before uninstalling services and removing the shared binary. Use `service uninstall -c FILE` explicitly for unregistered file cleanup. `--yes` bypasses confirmation, not backup. JSON reports `result.backup_path` or `result.backups[].backup_path`, with `null` for a missing file.

</details>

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

Run `.\rathole-x.exe --help` for examples or `.\rathole-x.exe help guide` for interactive tasks. Colors follow the terminal by default. Use `--color always` to force color or `--color never` to disable it. `--json` is always plain.

The following is an **alternative to the installer**, only for two existing services without an `ssh` forward. Transfer the generated server token securely and set `RATHOLE_TOKEN` on the client. Command arguments can be visible to other processes; prefer `guide add ssh --name home` for a hidden prompt.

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

<details>
<summary>Upstream rathole reference (legacy commands and hand-written TOML, not rathole-x setup instructions)</summary>

## rathole

![rathole-logo](./docs/img/rathole-logo.png)

The following material from [upstream rathole](https://github.com/rapiz1/rathole) is retained for configuration and benchmark reference. To install this fork, use the [Windows quick installer](#windows-quick-installer) or [Linux guide](#linux-and-portable-windows) above.

<!-- TOC -->

- [rathole](#rathole)
  - [Features](#features)
  - [Quickstart](#quickstart)
  - [Configuration](#configuration)
    - [Logging](#logging)
    - [Tuning](#tuning)
  - [Benchmark](#benchmark)
  - [Planning](#planning)
- [rathole-x](#rathole-x)

<!-- /TOC -->

## Features

- **High Performance** Much higher throughput can be achieved than frp, and more stable when handling a large volume of connections. See [Benchmark](#benchmark)
- **Low Resource Consumption** Consumes much fewer memory than similar tools. See [Benchmark](#benchmark). [The binary can be](docs/build-guide.md) **as small as ~500KiB** to fit the constraints of devices, like embedded devices as routers.
- **Security** Tokens of services are mandatory and service-wise. The server and clients are responsible for their own configs. With the optional Noise Protocol, encryption can be configured at ease. No need to create a self-signed certificate! TLS is also supported.
- **Hot Reload** Services can be added or removed dynamically by hot-reloading the configuration file. HTTP API is WIP.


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

</details>
