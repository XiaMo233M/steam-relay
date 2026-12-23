import { invoke } from "@tauri-apps/api/core";
import type {
  AppSettings,
  CatalogResponse,
  ChannelMetrics,
  CreateDstRoomInput,
  CreateGenericRoomInput,
  CreateRor2RoomInput,
  Cs2RoomConfig,
  Cs2ScriptActionInput,
  DeploySteamDsInput,
  EasyTierGeneratedConfig,
  EnableP2pHijackInput,
  EnvironmentCheck,
  HijackSessionResponse,
  HijackStatus,
  JoinRoomInput,
  ParsedFrpcTomlPreview,
  RoomTicket,
  SdrRelaySnapshot,
  SessionStateView,
  TaskProgress,
} from "./types";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function assertTauri(): void {
  if (!isTauriRuntime()) {
    throw new Error(
      "当前运行在普通浏览器预览环境，请通过 Tauri 桌面端 (pnpm tauri dev / build) 运行以调用本地 Rust 引擎。"
    );
  }
}

export const api = {
  async getSettings(): Promise<AppSettings> {
    assertTauri();
    return invoke<AppSettings>("get_settings");
  },

  async updateSettings(newSettings: AppSettings): Promise<string> {
    assertTauri();
    return invoke<string>("update_settings", { newSettings });
  },

  async scanCatalog(): Promise<CatalogResponse> {
    assertTauri();
    return invoke<CatalogResponse>("scan_catalog");
  },

  async checkEnvironment(): Promise<EnvironmentCheck> {
    assertTauri();
    return invoke<EnvironmentCheck>("check_environment");
  },

  async startPrepareFrpc(mirrorOverride?: string | null): Promise<string> {
    assertTauri();
    return invoke<string>("start_prepare_frpc", {
      mirrorOverride: mirrorOverride ?? null,
    });
  },

  async startPrepareEasyTier(mirrorOverride?: string | null): Promise<string> {
    assertTauri();
    return invoke<string>("start_prepare_easytier", {
      mirrorOverride: mirrorOverride ?? null,
    });
  },

  async startDeploySteamDs(input: DeploySteamDsInput): Promise<string> {
    assertTauri();
    return invoke<string>("start_deploy_steam_ds", { input });
  },

  async startCs2Script(input: Cs2ScriptActionInput): Promise<string> {
    assertTauri();
    return invoke<string>("start_cs2_script", { input });
  },

  async getTaskProgress(taskId: string): Promise<TaskProgress | null> {
    assertTauri();
    return invoke<TaskProgress | null>("get_task_progress", { taskId });
  },

  async listTasks(): Promise<TaskProgress[]> {
    assertTauri();
    return invoke<TaskProgress[]>("list_tasks");
  },

  async cancelTask(taskId: string): Promise<boolean> {
    assertTauri();
    return invoke<boolean>("cancel_task", { taskId });
  },

  async probeChannels(params?: {
    remoteIpv6?: string | null;
    remoteIpv6ProbePort?: number | null;
    easytierPeerIp?: string | null;
  }): Promise<ChannelMetrics[]> {
    assertTauri();
    return invoke<ChannelMetrics[]>("probe_channels", {
      remoteIpv6: params?.remoteIpv6 ?? null,
      remoteIpv6ProbePort: params?.remoteIpv6ProbePort ?? null,
      easytierPeerIp: params?.easytierPeerIp ?? null,
    });
  },

  async probeSingleChannel(channelId: string): Promise<ChannelMetrics> {
    assertTauri();
    return invoke<ChannelMetrics>("probe_single_channel", { channelId });
  },

  async parseFrpcToml(rawToml: string): Promise<ParsedFrpcTomlPreview> {
    assertTauri();
    return invoke<ParsedFrpcTomlPreview>("parse_frpc_toml", { rawToml });
  },

  async selectChannel(channelId: string, forceDuringMatch = false): Promise<SessionStateView> {
    assertTauri();
    return invoke<SessionStateView>("select_channel", {
      channelId,
      forceDuringMatch,
    });
  },

  async generateEasyTierProfile(params: {
    networkName: string;
    networkSecret: string;
    isHost: boolean;
    enableBroadcast: boolean;
  }): Promise<EasyTierGeneratedConfig> {
    assertTauri();
    return invoke<EasyTierGeneratedConfig>("generate_easytier_profile", params);
  },

  async previewRor2Config(input: {
    ds_dir: string;
    room_name: string;
    password: string;
    max_players: number;
    game_port: number;
    query_port: number;
  }): Promise<string> {
    assertTauri();
    return invoke<string>("preview_ror2_config", { input });
  },

  async createRor2Room(input: CreateRor2RoomInput): Promise<SessionStateView> {
    assertTauri();
    return invoke<SessionStateView>("create_ror2_room", { input });
  },

  async previewDstConfig(input: {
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
  }): Promise<string> {
    assertTauri();
    return invoke<string>("preview_dst_config", { input });
  },

  async createDstRoom(input: CreateDstRoomInput): Promise<SessionStateView> {
    assertTauri();
    return invoke<SessionStateView>("create_dst_room", { input });
  },

  async createCs2Room(input: Cs2RoomConfig): Promise<SessionStateView> {
    assertTauri();
    return invoke<SessionStateView>("create_cs2_room", { input });
  },

  async createGenericRoom(input: CreateGenericRoomInput): Promise<SessionStateView> {
    assertTauri();
    return invoke<SessionStateView>("create_generic_room", { input });
  },

  async decodeRoomTicket(ticketRaw: string): Promise<RoomTicket> {
    assertTauri();
    return invoke<RoomTicket>("decode_room_ticket", { ticketRaw });
  },

  async joinRoomTicket(input: JoinRoomInput): Promise<SessionStateView> {
    assertTauri();
    return invoke<SessionStateView>("join_room_ticket", { input });
  },

  async launchSteamGame(uri: string): Promise<string> {
    assertTauri();
    return invoke<string>("launch_steam_game", { uri });
  },

  async stopSession(): Promise<SessionStateView> {
    assertTauri();
    return invoke<SessionStateView>("stop_session");
  },

  async getSessionState(): Promise<SessionStateView> {
    assertTauri();
    return invoke<SessionStateView>("get_session_state");
  },

  async fetchSdrRelays(appid?: number | null): Promise<SdrRelaySnapshot> {
    assertTauri();
    return invoke<SdrRelaySnapshot>("fetch_sdr_relays", {
      appid: appid ?? null,
    });
  },

  async getHijackStatus(): Promise<HijackStatus> {
    assertTauri();
    return invoke<HijackStatus>("get_hijack_status");
  },

  async enableP2pHijack(input: EnableP2pHijackInput): Promise<HijackSessionResponse> {
    assertTauri();
    return invoke<HijackSessionResponse>("enable_p2p_hijack", { input });
  },

  async rollbackP2pHijack(): Promise<HijackSessionResponse> {
    assertTauri();
    return invoke<HijackSessionResponse>("rollback_p2p_hijack");
  },
};
