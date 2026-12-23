pub mod channels;
pub mod commands;
pub mod deploy;
pub mod downloader;
pub mod hijack;
pub mod probe;
pub mod process_guard;
pub mod rules;
pub mod settings;
pub mod steam;
pub mod ticket;

use commands::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState::new())
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::update_settings,
            commands::scan_catalog,
            commands::check_environment,
            commands::probe_channels,
            commands::probe_single_channel,
            commands::parse_frpc_toml,
            commands::select_channel,
            commands::generate_easytier_profile,
            commands::start_prepare_frpc,
            commands::start_prepare_easytier,
            commands::start_deploy_steam_ds,
            commands::start_cs2_script,
            commands::get_task_progress,
            commands::list_tasks,
            commands::cancel_task,
            commands::preview_ror2_config,
            commands::create_ror2_room,
            commands::preview_dst_config,
            commands::create_dst_room,
            commands::create_cs2_room,
            commands::create_generic_room,
            commands::decode_room_ticket,
            commands::join_room_ticket,
            commands::launch_steam_game,
            commands::stop_session,
            commands::get_session_state,
            commands::reload_external_rules,
            commands::fetch_sdr_relays,
            commands::get_hijack_status,
            commands::enable_p2p_hijack,
            commands::rollback_p2p_hijack,
        ])
        .run(tauri::generate_context!())
        .expect("error while running steam-relay Tauri application");
}
