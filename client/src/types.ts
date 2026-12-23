export interface InstalledSteamGame {
  appid: number;
  name: string;
  install_dir: string;
  library_path: string;
  full_install_path: string;
  size_on_disk: number;
  last_played: number;
}

export interface SteamScanResult {
  steam_root: string | null;
  libraries: string[];
  installed_games: InstalledSteamGame[];
  warnings: string[];
}

export interface RulePort {
  name: string;
  protocol: string;
  default_port: number;
  required: boolean;
  must_preserve_port_number: boolean;
}

export interface RequiredToken {
  id: string;
  name_zh: string;
  help_url: string;
  required_when: string;
}

export interface GameRule {
  meta: {
    schema_version: number;
    appid: number;
    slug: string;
    name_zh: string;
    name_en: string;
    updated_at: string;
    maintainers: string[];
  };
  classification: {
    support_tier: "full" | "partial" | "official_only" | string;
    multiplayer_mode: string;
    anti_cheat: string;
    anti_cheat_policy: string;
  };
  network: {
    protocols: string[];
    ipv6_native: boolean;
    lan_broadcast_port: number | null;
    bypass_sdr_args: string | null;
    ports: RulePort[];
  };
  channels: {
    supported: string[];
    recommended_order: string[];
    frp_modes: string[];
    vlan_requires_broadcast: boolean;
    notes: string | null;
  };
  deployment: {
    has_official_ds: boolean;
    ds_appid: number | null;
    steamcmd_anonymous: boolean | null;
    host_targets: string[];
    min_ram_mb: number | null;
    min_disk_gb: number | null;
    reuse_scripts_from: string | null;
    config_files: string[] | null;
    start_template: string | null;
    save_dir_template: string | null;
    required_tokens: RequiredToken[] | null;
  };
  join_experience: {
    method: string;
    uri_template: string | null;
    launch_args_template: string | null;
    console_command_template: string | null;
    pre_join_checks: string[] | null;
    friend_steps_zh: string[];
  };
}

export interface CatalogGameEntry {
  appid: number;
  name: string;
  installed: boolean;
  install_info: InstalledSteamGame | null;
  support_tier: "full" | "partial" | "official_only" | string;
  multiplayer_mode: string;
  anti_cheat: string;
  rule: GameRule | null;
}

export interface CatalogResponse {
  steam_scan: SteamScanResult;
  games: CatalogGameEntry[];
  rules_count: number;
}

export interface RelayNodeConfig {
  id: string;
  name: string;
  server_addr: string;
  server_port: number;
  auth_token: string;
  probe_proxy_name: string;
  probe_secret_key: string;
  transport: "tcp" | "quic" | "kcp";
}

export interface ManualChannelConfig {
  id: string;
  name: string;
  provider_tag: "sakura_frp" | "sunlogin" | "port_forward" | "custom" | string;
  protocol: "udp" | "tcp" | "both" | string;
  remote_host: string;
  remote_port: number;
  local_port: number;
  token: string;
  note: string;
}

export interface CustomFrpcProfile {
  id: string;
  name: string;
  preset: "self_hosted" | "sakura_frp" | "generic_frpc" | string;
  mode: "form" | "raw_toml" | string;
  server_addr: string;
  server_port: number;
  auth_token: string;
  transport: "tcp" | "quic" | "kcp" | string;
  proxy_type: "udp" | "tcp" | "sudp" | "stcp" | "visitor_sudp" | "visitor_stcp" | string;
  proxy_name: string;
  local_ip: string;
  local_port: number;
  remote_port: number | null;
  secret_key: string;
  server_name: string;
  bind_port: number | null;
  raw_toml: string;
  note: string;
}

export interface ParsedFrpcTomlPreview {
  valid: boolean;
  server_addr: string | null;
  server_port: number | null;
  proxies_count: number;
  visitors_count: number;
  primary_type: string | null;
  suggested_host: string | null;
  suggested_port: number | null;
  summary: string;
}

export interface AppSettings {
  relay_node: RelayNodeConfig;
  frpc_path: string;
  frp_mirror_url: string;
  easytier_path: string;
  easytier_mirror_url: string;
  steamcmd_path: string;
  steamcmd_download_url: string;
  ror2_ds_dir: string;
  dst_ds_dir: string;
  cs2_ds_dir: string;
  cs2_scripts_dir: string;
  extra_steam_libraries: string[];
  easytier_relay_peer: string;
  manual_channels: ManualChannelConfig[];
  custom_frpc_profiles: CustomFrpcProfile[];
}

export interface ChannelMetrics {
  channel_id: string;
  label: string;
  kind: Record<string, unknown>;
  rtt_p50_ms: number;
  rtt_p95_ms: number;
  jitter_ms: number;
  packet_loss_pct: number;
  score: number;
  reachable: boolean;
  path_type:
    | "direct_ipv6"
    | "direct_p2p"
    | "self_hosted_relay"
    | "manual_forward"
    | "official"
    | "unavailable";
  detail: string;
}

export interface ResolvedEndpoint {
  channel_id: string;
  local_or_remote_host: string;
  port: number;
  extra_ports: [string, number][];
  detail: string;
}

export interface SessionStateView {
  active: boolean;
  in_match_locked: boolean;
  role: string | null;
  appid: number | null;
  active_channel_id: string;
  endpoint: ResolvedEndpoint | null;
  room_ticket: string | null;
  join_uri: string | null;
  console_command: string | null;
  ds_running: boolean;
  ds_logs: string[];
  status_message: string;
}

export interface FrpcStatus {
  installed: boolean;
  binary_path: string | null;
  version: string | null;
  expected_version: string;
  expected_sha256: string;
  version_matches: boolean;
  source_label: string;
  managed_target_path: string;
  warning: string | null;
}

export interface Ipv6DetectionResult {
  has_public_ipv6: boolean;
  public_addresses: string[];
  preferred_address: string | null;
  outbound_ipv6_ok: boolean;
  note: string;
}

export interface EasyTierStatus {
  installed: boolean;
  binary_path: string | null;
  version: string | null;
  expected_version: string;
  wintun_present: boolean;
  is_admin: boolean;
  source_label: string;
  managed_target_dir: string;
  download_url: string;
  install_hint_zh: string;
}

export interface EasyTierGeneratedConfig {
  config_toml: string;
  cli_command: string;
  virtual_ip: string;
  subnet: string;
  broadcast_relay_enabled: boolean;
}

export interface Ror2DsEnvironment {
  ds_dir: string;
  ds_exe_exists: boolean;
  ds_exe_path: string;
  steamcmd_found: boolean;
  steamcmd_path: string | null;
  install_command: string;
  config_path: string;
}

export interface DstDsEnvironment {
  ds_dir: string;
  ds_exe_exists: boolean;
  ds_exe_path: string;
  steamcmd_found: boolean;
  steamcmd_path: string | null;
  default_cluster_root: string;
  token_help_url: string;
}

export interface Cs2Environment {
  scripts_dir: string;
  scripts_found: boolean;
  install_script: string;
  start_script: string;
  sync_maps_script: string;
  ds_dir: string;
  cs2_exe_exists: boolean;
  cs2_exe_path: string;
  runtime_config_path: string;
}

export interface EnvironmentCheck {
  frpc_found: boolean;
  frpc_path: string | null;
  frpc: FrpcStatus;
  ipv6: Ipv6DetectionResult;
  easytier: EasyTierStatus;
  ror2_ds: Ror2DsEnvironment;
  dst_ds: DstDsEnvironment;
  cs2: Cs2Environment;
}

export interface TaskProgress {
  task_id: string;
  kind: string;
  stage: string;
  percent: number;
  downloaded_bytes: number;
  total_bytes: number;
  message: string;
  logs: string[];
  error: string | null;
  fallback_hint: string | null;
  result_path: string | null;
  done: boolean;
}

export interface RoomTicket {
  version: number;
  appid: number;
  room_name: string;
  password: string;
  game_port: number;
  extra_ports: [string, number][];
  enable_broadcast: boolean;
  frp_server_addr: string;
  frp_server_port: number;
  frp_auth_token: string;
  frp_proxy_name: string;
  frp_secret_key: string;
  host_ipv6: string | null;
  host_ipv6_probe_port: number | null;
  easytier_network_name: string | null;
  easytier_network_secret: string | null;
  preferred_channel: string;
  manual_host?: string | null;
  manual_port?: number | null;
  manual_protocol?: string | null;
  manual_note?: string | null;
}

export interface CreateRor2RoomInput {
  room_name: string;
  password: string;
  max_players: number;
  game_port: number;
  query_port: number;
  ds_dir: string;
  channel_id: string;
  start_ds_process: boolean;
}

export interface CreateDstRoomInput {
  ds_dir: string;
  cluster_name: string;
  room_name: string;
  description: string;
  password: string;
  max_players: number;
  game_mode: string;
  pvp: boolean;
  cluster_token: string;
  enable_caves: boolean;
  lan_only_cluster: boolean;
  master_port: number;
  caves_port: number;
  channel_id: string;
  start_ds_process: boolean;
}

export interface CreateGenericRoomInput {
  appid: number;
  room_name: string;
  password: string;
  game_port: number;
  extra_ports: [string, number][];
  channel_id: string;
}

export interface Cs2RoomConfig {
  scripts_dir: string;
  ds_dir: string;
  room_name: string;
  password: string;
  gslt: string;
  map_name: string;
  workshop_map_id: string;
  max_players: number;
  port: number;
  sv_lan: boolean;
  vac_secure: boolean;
  channel_id: string;
  start_ds_process: boolean;
}

export interface DeploySteamDsInput {
  ds_appid: number;
  install_dir: string;
  validate: boolean;
}

export interface Cs2ScriptActionInput {
  action: "install_dry_run" | "install" | "sync_maps_generate" | "sync_maps_client";
  scripts_dir?: string | null;
  ds_dir?: string | null;
  maps?: string | null;
  base_url?: string | null;
  manifest_path?: string | null;
  manifest_url?: string | null;
  client_maps_dir?: string | null;
  dry_run?: boolean;
}

export interface JoinRoomInput {
  ticket_raw: string;
  channel_override: string | null;
  local_bind_port: number | null;
}

export interface SdrRelaySnapshot {
  appid: number;
  revision: number;
  fetched_at_unix: number;
  pop_count: number;
  relay_ipv4s: string[];
  port_ranges: string[];
  cm_ipv4_count: number;
  cm_overlap_excluded: number;
  source: "live_api" | "local_cache" | string;
  cache_path: string;
}

export interface FirewallShieldJournal {
  active: boolean;
  appid: number;
  game_exe: string | null;
  block_legacy_ports: boolean;
  blocked_ip_count: number;
  sdr_revision: number;
  rule_names: string[];
  applied_at_unix: number;
}

export interface VlanAdapterTelemetry {
  adapter_found: boolean;
  adapter_name: string | null;
  virtual_ipv4: string | null;
  link_status: string;
  rx_bytes: number;
  tx_bytes: number;
  rx_packets: number;
  tx_packets: number;
}

export interface HijackStatus {
  is_admin: boolean;
  firewall_active: boolean;
  active_firewall_rule_count: number;
  active_firewall_rules: string[];
  journal: FirewallShieldJournal | null;
  cached_sdr: SdrRelaySnapshot | null;
  vlan: VlanAdapterTelemetry;
  verdict:
    | "inactive"
    | "active_verified"
    | "armed_waiting_traffic"
    | "degraded_rollback_suggested"
    | string;
  verdict_zh: string;
  fallback_hint_zh: string;
}

export interface EnableP2pHijackInput {
  appid: number;
  room_name: string;
  role: "host" | "client";
  enable_firewall_block: boolean;
  block_legacy_ports: boolean;
  game_exe_path: string | null;
  easytier_network_name: string | null;
  easytier_network_secret: string | null;
}

export interface HijackSessionResponse {
  session: SessionStateView;
  hijack: HijackStatus;
}
