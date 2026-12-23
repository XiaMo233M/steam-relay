# steam-relay

[English](README.md) · **中文**

一个轻量的 Windows 桌面客户端（Tauri v2 + Rust + React）：当 Steam 默认中继延迟高或不稳定时，通过你自己的网络路径——自建 `frps`、第三方端口转发、IPv6 或 EasyTier 虚拟局域网——建立 Steam 好友联机通道。

> **范围说明：** `steam-relay` 只调整网络路径，不修改游戏文件、不向游戏进程注入，也不内置或加载 WinDivert。

## 快速开始（Windows）

1. **构建或安装** `steam-relay_<版本>_x64-setup.exe`（见[从源码构建](#从源码构建)）。
2. **先配置可用通道**：内置示例节点（`relay.example.com`，空认证 Token）仅为占位配置，开箱不可用；建房前请先在设置中填写你自己的 `frps` 服务器，或配置第三方 `frpc`/手动端口映射，或改用 IPv6 / EasyTier。
3. **建房或加入**：打开客户端扫描 Steam 库，选择游戏与通道，创建房间生成 `SR1-...` 房间码，或粘贴朋友发来的房间码加入。
4. **实验性 P2P 劫持（仅限无反作弊游戏）**：按界面清单操作——按需关闭 Crossplay、将 Steam「共享 IP」设为「仅好友」或「始终」、加入同一 EasyTier 网络、以管理员身份运行启用临时 SDR 防火墙规则；结束后点击**一键回滚**。

## 通道与第三方映射前提

| 通道 | 工作方式 | 需要你准备的配置 |
|---|---|---|
| 自建中转（`frps`） | 调用内置 `frpc`（SUDP）连接你自己的 `frps` 服务器 | 在设置中将占位地址 `relay.example.com` 和空 Token 替换为你可达的 `frps` 地址、端口与认证 Token。 |
| 托管 `frpc`（樱花 Frp / 通用） | 通过表单或导入 `frpc.toml` 启动内置 `frpc` | 需要已有的 frp 服务/账号或自建 `frps`，并提供有效的服务器地址/端口、Token 以及允许使用的代理/visitor 端口与协议。 |
| 手动端口转发 | 解析你已对外暴露的外部 `host:port`（樱花 Frp、向日葵/蒲公英、路由器 NAT、固定组网 IP 等） | **必须先在第三方工具或路由器中自行创建并保持端口映射生效**，将外部 `host:port` 映射到本机游戏端口且协议一致（`UDP`/`TCP`/双向）。`steam-relay` 不会替你创建第三方隧道。 |
| IPv6 直连 | 使用公网 IPv6 端点；仅支持 IPv4 的游戏通过用户态 4-to-6 转发访问 | 需要宽带具备公网 IPv6 连通性，并放行房主端口防火墙。 |
| EasyTier 虚拟局域网 | 点对点虚拟局域网（基于 Wintun，网段 `10.14.0.0/24`），可选 UDP 广播中继 | 全员加入相同网络名与密钥（若直连 UDP 打洞失败，可配置中继节点）。 |
| 官方回退 | 使用 Steam / 游戏默认官方联机路径 | 始终可用，无需额外配置。 |

### 配置自建中转服务器

最小 `frps.toml` 示例（SUDP visitor 模式无需额外开放公网游戏端口）：

```toml
bindPort = 7000
auth.method = "token"
auth.token = "CHANGE_ME"
```

测速探针是可选组件，配置示例见 `server/config.env.example`。请使用独立的中转凭据，不要提交真实配置。CS2 的部署脚本需另行提供。

## 内置规则配置（13 份规则档案）

仓库在 `rules/games/*.toml` 中附带 **13 份声明式游戏规则档案**（描述 AppID、端口、协议与通道策略）。**它们是规则配置文件，不代表这 13 款游戏都已通过端到端实机验证**——实际联机效果取决于游戏版本更新、Steam 客户端变化与双方 NAT/运营商环境，需多机实测确认。

| 分类 | 规则档案（`rules/games/*.toml`） | 说明 |
|---|---|---|
| 专用服 / 直连类（7） | Valheim (`892970`)、Terraria (`105600`)、Stardew Valley (`413150`)、Factorio (`427520`)、Barotrauma (`602960`)、Don't Starve Together (`322330`)、Counter-Strike 2 (`730`) | 常规端口/局域网/中转路由。CS2 (`730`) 带 VAC，仅限私人专用服直连，严禁注入与抓包改写，绝不触碰官方匹配。 |
| 实验性 Steam P2P 劫持（3） | Deep Rock Galactic (`548430`)、Lethal Company (`1966720`)、Risk of Rain 2 (`632360`) | 无反作弊；通过虚拟局域网 + 临时 SDR 防火墙屏蔽尝试直连。雨中冒险 2 需全员关闭 Crossplay。 |
| 仅官方通道（3） | Left 4 Dead 2 (`550`, VAC)、Unturned (`304930`, BattlEye)、R.E.P.O. (`3241660`, Photon Cloud) | 禁用自定义通道与 P2P 劫持。 |

## 从源码构建

前置依赖（Windows）：Node.js ≥ 20、`pnpm`、Rust ≥ 1.80、MSVC Build Tools、WebView2。

在**仓库根目录**执行：

```powershell
pnpm --dir client install
powershell -ExecutionPolicy Bypass -File .\scripts\build-nsis.ps1
```

`.\scripts\build-nsis.ps1` 会自动准备内置侧车二进制（`frpc.exe`、`easytier-core.exe`、`easytier-cli.exe`、`wintun.dll`）、填充 NSIS 缓存并执行 `pnpm tauri build --bundles nsis`，输出安装包至 `client\src-tauri\target\release\bundle\nsis\*-setup.exe`。可选参数：`-MirrorPrefix "<镜像前缀>"` 与 `-SkipCachePrep`。

## 规则校验

新增或修改 `rules/games/<appid>-<slug>.toml` 后，在**仓库根目录**运行：

```powershell
node rules/validator/validate.mjs check
node rules/validator/validate.mjs bundle --out rules/rules-bundle.json
```

校验器会依据 `rules/schema/rule.v1.schema.json` 检查所有规则档案，并强制执行语义与反作弊约束（文件名规范、协议与通道一致性、模板安全检查，以及禁止对 `official_only` 声明自定义通道或对带反作弊游戏启用 P2P 劫持）。

## 隐私、安全与限制

- **房间码隐私：** `SR1-...` 房间码是**未加密的 Base64URL 编码 JSON**。根据所选通道，其中可能包含 `frp_auth_token`、`frp_secret_key`、`easytier_network_secret`、房间密码、房主 IPv6 地址或手动转发的 `host:port`。请将房间码视为敏感凭据：仅通过私密渠道发给可信好友，切勿公开发布；一旦泄露请立即轮换相关密钥与 Token。
- **无效果保证与网卡计数说明：** `steam-relay` **不保证**降低延迟、提升稳定性、穿透任意 NAT 或兼容后续游戏/Steam 更新。在 P2P 劫持模式下，EasyTier 虚拟网卡（`10.14.0.x`）上 RX/TX 字节或数据包计数增长仅表示该网卡存在流量（如 EasyTier 心跳保活、系统广播或其他背景流量），**不能单独作为游戏 P2P 流量已绕过 Steam SDR 的证明**；请结合实际游戏内联机表现与网络诊断确认。
- **实验性防火墙风险：** P2P 劫持需要 **Windows 管理员权限**，会添加以 `steam-relay-sdr-hijack-` 为前缀的 Windows 防火墙出站规则，屏蔽 Steam SDR 中继 IPv4 地址段的 UDP `27015-27200`（会排除拉取到的 Steam CM IP），并可按需针对目标游戏可执行文件屏蔽旧版中继 UDP 端口（`3478, 4379, 4380`）。启用期间可能导致 Steam P2P 联机超时、匹配异常或影响其他 Steam 游戏；若客户端在清理前崩溃或异常退出，残留规则可能继续生效，请点击**一键回滚**（状态记录于 `%APPDATA%\steam-relay\hijack-firewall-state.json`）或在 Windows Defender 防火墙中手动删除所有 `steam-relay-sdr-hijack-*` 规则。
- **反作弊边界：** 严禁对带反作弊的游戏使用 P2P 劫持；强制使用厂商云中继（如 Photon/EOS）或官方匹配的游戏无法切换到私有通道。

## 目录结构

```text
client/    Tauri v2 桌面应用（Rust 后端 + React/TypeScript 前端）
rules/     rule.v1 JSON Schema、13 份游戏规则档案、校验 CLI 与模板
scripts/   Windows 构建与打包辅助脚本（侧车准备、NSIS 缓存、NSIS/便携包构建）
server/    测速探针与示例配置
```

许可：[MIT + NO CLAUDE (MITNC-1.0)](LICENSE)。源码公开，非标准 MIT。第三方组件沿用各自许可证。
