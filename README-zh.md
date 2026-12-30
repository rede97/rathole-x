# rathole

![rathole-logo](./docs/img/rathole-logo.png)

[![GitHub stars](https://img.shields.io/github/stars/rapiz1/rathole)](https://github.com/rapiz1/rathole/stargazers)
[![GitHub release (latest SemVer)](https://img.shields.io/github/v/release/rapiz1/rathole)](https://github.com/rapiz1/rathole/releases)
![GitHub Workflow Status (branch)](https://img.shields.io/github/actions/workflow/status/rapiz1/rathole/rust.yml?branch=main)
[![GitHub all releases](https://img.shields.io/github/downloads/rapiz1/rathole/total)](https://github.com/rapiz1/rathole/releases)
[![Docker Pulls](https://img.shields.io/docker/pulls/rapiz1/rathole)](https://hub.docker.com/r/rapiz1/rathole)

[English](README.md) | [简体中文](README-zh.md)

安全、稳定、高性能的内网穿透工具，用 Rust 语言编写

rathole，类似于 [frp](https://github.com/fatedier/frp) 和 [ngrok](https://github.com/inconshreveable/ngrok)，可以让 NAT 后的设备上的服务通过具有公网 IP 的服务器暴露在公网上。

# rathole-x (fork)

[下载 Windows / Linux 版 rathole-x](https://github.com/rede97/rathole-x/releases/latest) · [从源码构建](docs/build-guide.md) · [English](README.md#rathole-x-fork)

`rathole-x` 与[上游 rathole](https://github.com/rapiz1/rathole) 的线协议兼容，增加了系统服务、交互式配置和实时状态查询。下面的命令使用 **`rathole-x`**，不是上游的 `rathole`，无需手写 TOML。

## 架构：从外网访问家里的 SSH

假设家里的电脑位于 NAT 后面，本机已能通过 `127.0.0.1:22` 访问 SSH。现在希望通过公网 VPS 的 `relay.example.com:2222` 连回家里。请把 `relay.example.com` 换成 VPS 的实际域名或 IP。

```mermaid
flowchart LR
    User["SSH 访问者"] -->|"TCP 2222"| Relay
    subgraph Public["公网 VPS"]
        Relay["relay · 服务端 server"]
        RelayConfig["relay.toml"] -.->|"热重载"| Relay
    end
    subgraph Private["NAT 后的家庭电脑"]
        Home["home · 客户端 client"]
        HomeConfig["home.toml"] -.->|"热重载"| Home
        Home -->|"127.0.0.1:22"| SSH["本机 SSH 服务"]
    end
    Home -.->|"主动连接控制端口 TCP 2333"| Relay
    Relay <-->|"ssh 转发 · 隧道数据"| Home
```

家庭电脑主动连接 VPS，家里的路由器无需设置入站端口映射。VPS 防火墙的 **2333/TCP** 应允许客户端连接，**2222/TCP** 只向获准的 SSH 访问者开放。隧道 token **不能替代** SSH 登录认证。

|要选择的内容|公网 VPS|家庭电脑|
|---|---|---|
|本机系统服务名（`--name`）|`relay`|`home`|
|进程角色，每个进程只能选一个|`server`，等待客户端连接|`client`，主动连接公网机|
|控制地址（`config set`）|`--bind-addr 0.0.0.0:2333`|`--remote-addr relay.example.com:2333`|
|转发条目（`config add`）|`ssh` → `--bind-addr 0.0.0.0:2222`|`ssh` → `--local-addr 127.0.0.1:22`|

一个系统服务对应一份配置，可以包含多条转发。**两端的转发名、`--type`（`tcp` 或 `udp`）和 token 必须一致**，系统服务名可以不同。`--transport` 控制整条隧道的传输方式，不是单条转发的协议。

## 快速上手（Windows）

### 1. 选择图形安装包或终端向导

**Windows 安装包：** 大部分电脑从 [Releases](https://github.com/rede97/rathole-x/releases/latest) 下载 `rathole-x-x86_64-pc-windows-msvc-setup.exe`。Windows on ARM 选 `aarch64`，32 位系统选 `i686`。双击并同意 UAC。安装和卸载窗口跟随 Windows 显示语言，中文系统显示中文，其余显示英文。每次安装一个自动启动的服务和第一条转发，不覆盖同名服务或配置。

**便携 ZIP：** 完整解压后双击 `guide.cmd`，即可打开英文向导。操作结束后窗口会保留，方便复制生成的令牌或备份路径。也可在 `rathole-x.exe` 所在目录打开 PowerShell，运行 `.\rathole-x.exe guide` 选择操作，或用 `.\rathole-x.exe guide install` 直接安装。核对摘要并确认后才按需请求 UAC。Linux 使用 `sudo ./rathole-x guide install`。

### 2. 两端各填写一个服务

|填写项|公网机（VPS）|内网机（家庭电脑）|
|---|---|---|
|服务名 / 本机角色|`relay` / 服务端 Server|`home` / 客户端 Client|
|隧道监听地址 / 服务端地址|`0.0.0.0:2333`|换成真实公网地址，如 `relay.example.com:2333`|
|转发名 / 协议|`ssh` / TCP|`ssh` / TCP|
|公网监听入口 / 本地目标|`0.0.0.0:2222`|`127.0.0.1:22`|
|令牌 token|使用自动生成的令牌（终端留空即生成）。|安全地粘贴服务端的**同一个**令牌。|

先配置公网机，关闭窗口前复制令牌。两端分别点一次「安装并启动」。防火墙允许客户端连接 TCP 2333，TCP 2222 只向获准访问的人开放。后续添加端口不需要重复安装服务。

已有服务时，在 ZIP 解压目录或安装后的程序目录（通常为 `%ProgramData%\rathole-x`）执行：

```powershell
.\rathole-x.exe status
.\rathole-x.exe guide add --name home
.\rathole-x.exe guide status
```

`guide add` 自动识别角色，按需补问控制地址。添加多条时，下一条转发名留空即可核对；只加一条可直接用 `guide add ssh --name home`。确认保存后热重载，取消则不改文件。`guide add -c home.toml` 只编辑独立文件，不安装服务。自动化脚本请用 `config add` 明确传参。

粘贴令牌时会立即显示掩码点，按退格键可逐字删除。要删除转发，运行 `guide remove --name home` 或 `guide remove -c home.toml`，选择转发名，核对协议和地址后确认。只删除选中的转发，保留配置文件和系统服务。按 Esc 或选择 **No** 取消。

默认仅在终端中着色。`--color always` 强制开启，`--color never` 关闭，`--json` 始终无颜色。运行 `.\rathole-x.exe --help` 查看示例，或用 `.\rathole-x.exe help guide` 查看交互入口。

### 3. 分别验证两端

```powershell
# 公网机：先看服务和连接状态，再只看配置中的转发
.\rathole-x.exe status relay
.\rathole-x.exe config list --name relay

# 家庭电脑
.\rathole-x.exe status home

# 在获准访问的机器上，用家庭电脑的 SSH 账号测试
ssh -p 2222 username@relay.example.com
```

`status home` 和 `status --name home` 等价。`status` 分开列出已注册的系统服务和未安装服务的配置文件。服务停止后仍属于已安装。`status -c home.toml` 按文件查看。这些查询都不需要管理员权限。

### 一个服务，一份同名配置

`service install client --name my_thinkpad` 在 Windows 上使用 `%ProgramData%\rathole-x\my_thinkpad.toml`，在 Linux 上使用 `/etc/rathole-x/my_thinkpad.toml`。不再自动创建 `default.toml`。同一台机器上不同角色也不能共用服务名。`version.toml` 只是目录的版本标记，不是服务配置。

- 安装必须指定 `--name`，也可以用 `-c C:\relays\my_thinkpad.toml` 从文件名推导服务名。两个参数同时给出时名称必须一致。请使用独立的服务目录。
- 安装失败后重试，会复用已有的同名、同角色有效配置。成功卸载后，原文件会在备份后删除，重新安装将从新配置开始。
- 旧的 `default.toml` 仍可以用 `status default` 查看。未安装的配置不会被自动选中、参与服务授权或成为 `--all` 的操作目标。需要单独修改时用 `-c` 指定文件。

|看到什么|下一步检查什么|
|---|---|
|`Running` 但暂无转发条目|进程已启动；用 `guide add --name 服务名` 往对应服务里添加转发。|
|服务端 `waiting`|检查客户端是否配置了同名转发、是否使用同一个 token。|
|客户端 `retrying`|核对控制地址、2333 端口的防火墙规则、传输方式和凭据。|
|已连接但 SSH 不通|检查家庭电脑本机的 SSH 服务，以及 VPS 对 2222 端口的访问限制。|
|运行快照不可用|运行 `status home --json`，检查 `result.runtime_availability.reason` 和 `result.config.access`。|

## 日常管理与卸载

**用图形安装包安装的服务：** 打开「设置 → 应用 → 已安装的应用 → rathole-x (home) → 卸载」，也可在开始菜单启动「卸载 rathole-x (home)」。核对服务名并确认，保存窗口中显示的备份路径。其他服务不受影响。命令行安装的服务可用 `guide uninstall` 或下面的命令。

以下命令**按需选择，不是安装步骤**。`config remove` 只删除一条转发；`service uninstall` 卸载整个系统服务。

```powershell
.\rathole-x.exe service restart --name home
.\rathole-x.exe config remove ssh --name home
.\rathole-x.exe service uninstall --name home
```

**卸载时固定先把配置备份到系统临时目录下的私有目录，显示备份路径，再卸载服务并删除原配置。** 备份失败则中止，不移除任何服务。`--all` 先备份所有已注册服务的配置，卸载后也会移除共享程序。清理旧版本留下的未注册配置时，可明确指定 `service uninstall --name 服务名` 或 `-c 文件路径`。

- 临时目录可能被系统自动清理。备份包含真实 token 和密钥，请及时转存到安全位置。要恢复时，先安装同角色的服务，再用 `config import "备份文件路径" --name home` 导入支持的设置和转发条目。
- 使用 `--json --yes` 时，单个服务读取 `result.backup_path`，批量卸载读取 `result.backups[].backup_path`。原配置已不存在时路径为 `null`，不阻止卸载。`--yes` 只跳过确认，不会跳过备份。
- 升级时，先下载并核验新版本，再用**新版本的程序**执行 `.\rathole-x.exe upgrade`。它会停止已安装的服务、替换共享程序、重新启动服务，不会自动下载。
- Windows 使用 SCM，以 `LocalService` 和受限服务 SID 运行。`%ProgramData%\rathole-x` 中的配置对本机用户可读，默认只有管理员能修改。`--allow-user-config` 允许普通用户修改配置，仅在可信主机上启用。
- **Linux**：管理服务和修改受保护配置时改用 `sudo ./rathole-x`，查询可直接用 `./rathole-x status relay`。程序自动识别 systemd 或 OpenRC，将共享程序安装到 `/usr/local/lib/rathole-x`，以不可登录的 `rathole-x` 账号运行。托管配置在 `/etc/rathole-x`。详见 [Linux 服务设计](docs/linux-service.md)。

## 配置版本兼容性

`version.toml` 文件（由 `service install` 写入）记录了安装该服务的 rathole-x 构建的**大版本号**。`config add`/`config set`/`config remove` 会拒绝操作其大版本戳与当前 CLI 不一致的配置：

```text
This config is managed by rathole-x v0 but this CLI is v1.
Reinstall the service to upgrade: `rathole-x service uninstall --name <NAME> --yes` then `rathole-x service install <server|client> --name <NAME> --yes`.
```

只读命令（`status`、`config list`、`run`）以及 `install`/`uninstall` 不被版本戳拦截。没有版本戳的配置（用户自行管理的文件）无限制。

**开发者规则：任何破坏性的配置 schema 变更（重命名/删除/重新打标签的字段、语义或默认值变更）都必须升级大版本号。** 纯增量变更（带 serde 默认值的新可选字段）则无需升级。版本戳存放在 `version.toml` 中，因此 rathole 配置文件本身仍可被上游 rathole 解析。

## Docker

在 Docker 宿主机上完全不需要 init 系统：Docker 本身就是生命周期管理器（`restart` = 崩溃重启，Docker 守护进程 = 开机自启，`docker stop` 发送 SIGTERM）。镜像**不会启动或调用 systemd/OpenRC**。入口点只做挂载配置目录所需的最小所有权初始化，随后以非 root 的 `rathole-x` 身份 `exec` 前台 `rathole-x run`；Docker 管理该进程，守护进程热加载挂载配置。

```bash
docker build -t rathole-x .
docker run -d --name rathole-x -v rathole-x-conf:/etc/rathole-x --restart unless-stopped rathole-x
# 容器先空配置启动并休眠等待。以下命令原子创建挂载配置，不需要
# 手写 TOML 或 init 系统：
docker exec rathole-x rathole-x config set -c /etc/rathole-x/rathole-x.toml --client --remote-addr myserver.com:2333
docker exec rathole-x rathole-x config add -c /etc/rathole-x/rathole-x.toml myssh --local-addr 172.17.0.1:22 --token "$RATHOLE_TOKEN"
```

现成的 [docker-compose.yml](examples/docker/docker-compose.yml) 在 `examples/docker/`。client 模式通常需要 `network_mode: host`（或把 `local` 指向容器可达地址，如 docker 网关 `172.17.0.1`）；server 模式直接发布端口即可。

## 运行时连接状态

Windows 上，`status` 还会查询由规范化配置路径派生、受 ACL 保护的**仅本机、只读**命名管道；Linux 上则连接同一派生名称的 abstract namespace Unix socket。两个平台上任何本地用户都可请求一个有界快照，均不新增网络监听，Windows 侧远程客户端由管道直接拒绝。`runtime` 是本机快照而非网络探测：包含 schema 版本、角色、进程 ID 与采集时间；client 服务包含 `connecting`、`connected`、`retrying` 或 `stopped`，以及已配置/已解析的**控制通道目标**和连接/错误时间；server 服务包含 `waiting`、`connected` 或 `stopped`，以及已认证控制通道的来源地址和连接/断开元数据。不会暴露 token、密钥、载荷或流量。

进程已停止、仍是旧二进制、使用另一份配置或端点尚未就绪时，`runtime: null` 属于正常结果；`runtime_availability.reason` 给出原因而不会使静态状态查询失败。

## 命令速查

两端已有服务、尚未添加 SSH 转发时，也可以直接指定参数。客户端示例从受保护的环境变量读取服务端令牌。其他进程可能看到命令行参数，手动操作优先用 `guide add ssh --name home` 隐藏输入。

```powershell
# 公网机：--yes 在未传 token 时自动生成
.\rathole-x.exe config add ssh --name relay --bind-addr 0.0.0.0:2222 --type tcp --yes

# 家庭电脑：控制地址只需为这份配置设置一次
.\rathole-x.exe config set --name home --remote-addr relay.example.com:2333
.\rathole-x.exe config add ssh --name home --local-addr 127.0.0.1:22 --type tcp --token "$env:RATHOLE_TOKEN"
```

|想做什么|接在 `rathole-x` 后面的命令|
|---|---|
|列出服务 / 看一个服务|`status` / `status home`|
|查看、添加、删除转发|`config list --name home` · `guide add --name home` · `guide remove --name home`|
|调整连接参数|`config set --name home --retry-interval 5` · `config set --help`|
|导入旧客户端配置|`config import old-client.toml --name home`（更新受支持的全局设置，跳过已有同名转发）|
|不安装服务，前台运行|先 `guide add -c home.toml`，再 `run -c home.toml`；双角色文件必须选 `--server` 或 `--client`|
|批量添加或使用 UDP|`help config add`（同一角色可重复传 `--server SPEC` 或 `--client SPEC`）|
|使用 Noise 加密|`config set --name relay --noise` 生成新密钥；客户端用 `config set --name home --noise-key 公钥`。`genkey` 只打印密钥，不写配置。|
|控制系统服务|`service start --name home` · `service stop --name home` · `service restart --name home`|

### 脚本与 Agent

`--help` 里有可复制的部署提示词，`status --help` 里有只读排障提示词。自动化流程见 [Agent 技能](skills/rathole-x-config/SKILL.md)。

- `status`、`config` 各操作、公开的 `service` 操作和 `upgrade` 支持 `--json`。标准输出只有一个对象：`{"ok":true,"result":...}` 或 `{"ok":false,"error":{"message":...}}`。总览中 `result.services` 是已注册服务，`result.uninstalled_configs` 是未安装服务的配置；`status home --json` 的详情读 `result.service.installed`、`result.config` 和 `result.runtime`。
- 无人值守或使用 JSON 时，`service install`、`service uninstall`、`config remove` 和 `upgrade` 必须明确传入 `--yes`。`config add` 不进入向导。单条转发省略令牌时，`--yes` 或 `--json` 会生成一个，请将同一令牌安全地交给对端。`config set` 不接受 `--yes`。
- 配置命令的 JSON 可能包含**明文 token 和私钥**。排障优先用 `status`，分享输出前先脱敏。

---

> 以下是以前的 README(原版 rathole 文档)

---

<!-- TOC -->

- [rathole](#rathole)
  - [Features](#features)
  - [Quickstart](#quickstart)
  - [Configuration](#configuration)
    - [Logging](#logging)
    - [Tuning](#tuning)
  - [Benchmark](#benchmark)
  - [Development Status](#development-status)
- [rathole-x (fork)](#rathole-x-fork)

<!-- /TOC -->

## Features

- **高性能** 具有更高的吞吐量，高并发下更稳定。见[Benchmark](#benchmark)
- **低资源消耗** 内存占用远低于同类工具。见[Benchmark](#benchmark)。[二进制文件最小](docs/build-guide.md)可以到 **~500KiB**，可以部署在嵌入式设备如路由器上。
- **安全性** 每个服务单独强制鉴权。Server 和 Client 负责各自的配置。使用 Noise Protocol 可以简单地配置传输加密，而不需要自签证书。同时也支持 TLS。
- **热重载** 支持配置文件热重载，动态修改端口转发服务。HTTP API 正在开发中。

## Quickstart

一个全功能的 `rathole` 可以从 [release](https://github.com/rapiz1/rathole/releases) 页面下载。或者 [从源码编译](docs/build-guide.md) **获取其他平台和最小化的二进制文件**。

`rathole` 的使用和 frp 非常类似，如果你有后者的使用经验，那配置对你来说非常简单，区别只是转发服务的配置分离到了服务端和客户端，并且必须要设置 token。

使用 rathole 需要一个有公网 IP 的服务器，和一个在 NAT 或防火墙后的设备，其中有些服务需要暴露在互联网上。

假设你在家里的 NAT 后面有一个 NAS，并且想把它的 ssh 服务暴露在公网上：

1. 在有一个公网 IP 的服务器上

创建 `server.toml`，内容如下，并根据你的需要调整。

```toml
# server.toml
[server]
bind_addr = "0.0.0.0:2333" # `2333` 配置了服务端监听客户端连接的端口

[server.services.my_nas_ssh]
token = "use_a_secret_that_only_you_know" # 用于验证的 token
bind_addr = "0.0.0.0:5202" # `5202` 配置了将 `my_nas_ssh` 暴露给互联网的端口
```

然后运行:

```bash
./rathole server.toml
```

2. 在 NAT 后面的主机（你的 NAS）上

创建 `client.toml`，内容如下，并根据你的需要进行调整。

```toml
# client.toml
[client]
remote_addr = "myserver.com:2333" # 服务器的地址。端口必须与 `server.bind_addr` 中的端口相同。
[client.services.my_nas_ssh]
token = "use_a_secret_that_only_you_know" # 必须与服务器相同以通过验证
local_addr = "127.0.0.1:22" # 需要被转发的服务的地址
```

然后运行：

```bash
./rathole client.toml
```

3. 现在 `rathole` 客户端会连接运行在 `myserver.com:2333`的 `rathole` 服务器，任何到 `myserver.com:5202` 的流量将被转发到客户端所在主机的 `22` 端口。

所以你可以 `ssh myserver.com:5202` 来 ssh 到你的 NAS。

[Systemd examples](./examples/systemd) 中提供了一些让 `rathole` 在 Linux 上作为后台服务运行的配置示例。

## Configuration

如果只有一个 `[server]` 和 `[client]` 块存在的话，`rathole` 可以根据配置文件的内容自动决定在服务器模式或客户端模式下运行，就像 [Quickstart](#quickstart) 中的例子。

但 `[client]` 和 `[server]` 块也可以放在一个文件中。然后在服务器端，运行 `rathole --server config.toml`。在客户端，运行 `rathole --client config.toml` 来明确告诉 `rathole` 运行模式。

**推荐首先查看 [examples](./examples) 中的配置示例来快速理解配置格式**，如果有不清楚的地方再查阅完整配置格式。

关于如何配置 Noise Protocol 和 TLS 来进行加密传输，参见 [Transport](./docs/transport.md)。

下面是完整的配置格式。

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
nodelay = true # Optional. Override the `client.transport.nodelay` per service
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
nodelay = true # Optional. Determine whether to enable TCP_NODELAY for data transmission, if applicable, to improve the latency but decrease the bandwidth. Default: true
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

`rathole`，像许多其他 Rust 程序一样，使用环境变量来控制日志级别。

支持的 Logging Level 有 `info`, `warn`, `error`, `debug`, `trace`

比如将日志级别设置为 `error`:

```shell
RUST_LOG=error ./rathole config.toml
```

如果 `RUST_LOG` 不存在，默认的日志级别是 `info`。

### Tuning

从 v0.4.7 开始, rathole 默认启用 TCP_NODELAY。这能够减少延迟并使交互式应用受益，比如 RDP，Minecraft 服务器。但它会减少一些带宽。

如果带宽更重要，比如网盘类应用，TCP_NODELAY 仍然可以通过配置 `nodelay = false` 关闭。

## Benchmark

rathole 的延迟与 [frp](https://github.com/fatedier/frp) 相近，在高并发情况下表现更好，能提供更大的带宽，内存占用更少。

关于测试进行的更多细节，参见单独页面 [Benchmark](./docs/benchmark.md)。

**但是，不要从这里得出结论，`rathole` 能让内网转发出来的服务快上数倍。** Benchmark 是在本地回环上进行的，其结果说明了任务受 CPU 限制时的结果。当用户的网络不是瓶颈时，用户能得到很大的提升。但是，对很多用户来说并不是这样。在这种情况下，`rathole` 能带来的主要好处是更少的资源占用，而带宽和延迟不一定有显著的改善。

![http_throughput](./docs/img/http_throughput.svg)
![tcp_bitrate](./docs/img/tcp_bitrate.svg)
![udp_bitrate](./docs/img/udp_bitrate.svg)
![mem](./docs/img/mem-graph.png)

## Development Status

`rathole` 正在积极开发中

- [x] 支持 TLS
- [x] 支持 UDP
- [x] 热重载
- [ ] 用于配置的 HTTP APIs

[Out of Scope](./docs/out-of-scope.md) 列举了没有计划开发的特性并说明了原因。
