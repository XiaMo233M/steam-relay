# steam-relay

[中文](README.zh-CN.md) · **English**

A lightweight Windows desktop client (Tauri v2 + Rust + React) for routing Steam co-op multiplayer over your own network path—self-hosted `frps`, third-party port forwarding, IPv6, or an EasyTier virtual LAN—when default relays are slow or unstable.

> **Scope:** `steam-relay` only changes network paths. It does not modify game files, inject into game processes, or bundle/load WinDivert.

## Quick Start (Windows)

1. **Build or install** `steam-relay_<version>_x64-setup.exe` (see [Build from Source](#build-from-source)).
2. **Configure a channel** before hosting: the built-in example relay (`relay.example.com`, empty auth token) is a placeholder and will not work until you point it at your own `frps` server, add a third-party `frpc`/manual tunnel, or use IPv6 / EasyTier.
3. **Host or join**: launch the app, scan your Steam library, select a game and channel, then create a room (`SR1-...` room code) or paste a friend's room code to join.
4. **Experimental P2P hijack (no-anti-cheat titles only)**: follow the in-app checklist—disable Crossplay where applicable, set Steam *Share IP* to *Friends Only* or *Always*, join the same EasyTier network, run as Administrator to enable the temporary SDR firewall rules, and use **Rollback** when finished.

## Channels & Third-Party Mapping Requirements

| Channel | How it works | What you must configure |
|---|---|---|
| Self-hosted relay (`frps`) | Runs bundled `frpc` (SUDP) against your own `frps` server | Replace the placeholder `relay.example.com` and empty token in Settings with your reachable `frps` address, port, and auth token. |
| Managed `frpc` (SakuraFrp / generic) | Launches bundled `frpc` from a form or imported `frpc.toml` | Requires an existing frp service/account or self-hosted `frps` with valid server/port, token, and permitted proxy/visitor ports and protocols. |
| Manual port-forward | Resolves an external `host:port` you already expose (SakuraFrp, Sunlogin/Oray, router NAT, fixed overlay IP) | **You must create and keep the mapping active externally** in your third-party tool or router first, forwarding the external `host:port` to your local game port with the matching protocol (`UDP`/`TCP`/both). `steam-relay` does not create third-party tunnels. |
| IPv6 direct | Direct public IPv6 endpoint, with user-space 4-to-6 forwarding for IPv4-only games | Requires working ISP IPv6 connectivity and firewall allowance on the host port. |
| EasyTier virtual LAN | Peer-to-peer virtual network (`10.14.0.0/24` via Wintun) with optional UDP broadcast relay | All players must join the same network name and secret (add a relay peer if direct UDP hole-punching fails). |
| Official fallback | Uses standard Steam / official game networking | Always available; no extra setup. |

### Configuring a Self-Hosted Relay

Minimal `frps.toml` (SUDP visitors do not require exposing extra public game ports):

```toml
bindPort = 7000
auth.method = "token"
auth.token = "CHANGE_ME"
```

The optional relay probe has a configuration example in `server/config.env.example`. Use dedicated relay credentials and keep real configurations out of Git. CS2 deployment scripts are not included.

## Built-in Rule Profiles (13 Profiles)

The repository ships **13 declarative game rule profiles** in `rules/games/*.toml` describing AppIDs, ports, protocols, and channel policies. **These are configuration profiles, not 13 end-to-end validated games**—actual playability varies by game update, Steam client changes, and NAT/ISP conditions and must be verified in live multi-machine tests.

| Category | Profiles (`rules/games/*.toml`) | Notes |
|---|---|---|
| Dedicated server / direct connect (7) | Valheim (`892970`), Terraria (`105600`), Stardew Valley (`413150`), Factorio (`427520`), Barotrauma (`602960`), Don't Starve Together (`322330`), Counter-Strike 2 (`730`) | Standard port/LAN/relay routing. CS2 (`730`) uses VAC and is strictly limited to private dedicated servers with no injection or packet diversion—never official matchmaking. |
| Experimental Steam P2P hijack (3) | Deep Rock Galactic (`548430`), Lethal Company (`1966720`), Risk of Rain 2 (`632360`) | No anti-cheat; experimental virtual LAN + temporary SDR firewall blocking. RoR2 requires disabling Crossplay. |
| Official only (3) | Left 4 Dead 2 (`550`, VAC), Unturned (`304930`, BattlEye), R.E.P.O. (`3241660`, Photon Cloud) | Custom channels and P2P hijack are disabled. |

## Build from Source

Prerequisites (Windows): Node.js ≥ 20, `pnpm`, Rust ≥ 1.80, MSVC Build Tools, WebView2.

Run from the **repository root**:

```powershell
pnpm --dir client install
powershell -ExecutionPolicy Bypass -File .\scripts\build-nsis.ps1
```

`.\scripts\build-nsis.ps1` prepares the bundled sidecar binaries (`frpc.exe`, `easytier-core.exe`, `easytier-cli.exe`, `wintun.dll`), populates the NSIS cache, and runs `pnpm tauri build --bundles nsis` to output `client\src-tauri\target\release\bundle\nsis\*-setup.exe`. Optional flags: `-MirrorPrefix "<url>"` and `-SkipCachePrep`.

## Rule Validation

Run from the **repository root** after editing or adding `rules/games/<appid>-<slug>.toml`:

```powershell
node rules/validator/validate.mjs check
node rules/validator/validate.mjs bundle --out rules/rules-bundle.json
```

The validator checks every profile against `rules/schema/rule.v1.schema.json` and enforces semantic and anti-cheat constraints (filename format, protocol/channel consistency, template safety, and forbidding custom channels on `official_only` or P2P hijack on anti-cheat titles).

## Privacy, Safety & Limitations

- **Room code privacy:** `SR1-...` room tickets are **unencrypted Base64URL-encoded JSON**. Depending on the selected channel, a ticket can contain your `frp_auth_token`, `frp_secret_key`, `easytier_network_secret`, room password, host IPv6 address, or manual `host:port`. Treat room codes as secrets: share them only with trusted friends over private channels, never post them publicly, and rotate credentials if leaked.
- **No guarantees & adapter counters:** `steam-relay` makes **no guarantee** of lower latency, connection stability, NAT traversal success, or compatibility with future game/Steam updates. In P2P hijack mode, increasing RX/TX byte or packet counters on the EasyTier virtual adapter (`10.14.0.x`) only shows traffic on that interface (such as EasyTier keepalives, OS broadcasts, or unrelated packets)—**adapter counters alone are not proof** that game P2P payload traffic bypassed Steam SDR. Verify with actual in-game peer connectivity and diagnostics.
- **Experimental firewall risks:** P2P hijack requires **Windows Administrator privileges** and adds Windows Firewall rules prefixed `steam-relay-sdr-hijack-` to block outbound UDP (`27015-27200`) to Steam SDR relay IPv4 addresses (excluding fetched Steam CM IPs) and optionally blocks legacy relay UDP ports (`3478, 4379, 4380`) for the target game executable. While active, these rules can break or time out Steam P2P sessions, matchmaking, or other Steam titles. If the client crashes or exits unexpectedly before cleanup, stale rules may remain active; click **Rollback** (state journal: `%APPDATA%\steam-relay\hijack-firewall-state.json`) or manually delete all `steam-relay-sdr-hijack-*` rules in Windows Defender Firewall.
- **Anti-cheat boundaries:** Never use P2P hijack on anti-cheat titles. Games that mandate vendor cloud relays (e.g., Photon/EOS) or official matchmaking cannot be moved to private channels.

## Repository Layout

```text
client/    Tauri v2 desktop app (Rust backend + React/TypeScript frontend)
rules/     rule.v1 JSON Schema, 13 game rule profiles, validator CLI, templates
scripts/   Windows build and packaging helpers (sidecars, NSIS cache, NSIS/portable build)
server/    Relay probe and example configuration
```

License: [MIT + NO CLAUDE (MITNC-1.0)](LICENSE). Source available, not standard MIT. Third-party components retain their own licenses.
