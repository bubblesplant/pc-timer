#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod compact;
mod taskbar_clock;
mod time_zone;

fn main() {
    tauri::Builder::default()
        .manage(compact::CompactMode::default())
        .invoke_handler(tauri::generate_handler![
            compact::set_compact_mode,
            time_zone::get_system_time_zone,
            time_zone::list_system_time_zones,
            time_zone::set_system_time_zone,
            time_zone::open_time_zone_settings,
        ])
        .run(tauri::generate_context!())
        .expect("无法启动时区浮标");
}
