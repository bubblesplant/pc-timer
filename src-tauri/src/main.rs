#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::{Manager, RunEvent, WindowEvent};

mod app_update;
mod auto_clicker;
mod capture;
mod compact;
mod image_tools;
mod mouse_macro;
mod shortcuts;
mod startup;
mod taskbar_clock;
mod time_zone;
mod toolbox_error;
mod translation;
mod tray;
mod window_drag;

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(app_update::AppUpdate::default())
        .manage(capture::CaptureManager::default())
        .manage(capture::recording::Recorder::default())
        .register_asynchronous_uri_scheme_protocol(
            capture::recording::preview::SCHEME,
            capture::recording::preview::respond,
        )
        .manage(compact::CompactMode::default())
        .manage(image_tools::ImageTools::default())
        .manage(image_tools::collage::CollageState::default())
        .manage(mouse_macro::MouseMacro::default())
        .manage(shortcuts::Shortcuts::default())
        .setup(|app| {
            shortcuts::install(app);
            auto_clicker::setup(app);
            shortcuts::load_image_bindings(app.handle());
            if let Err(error) = tray::setup(app) {
                eprintln!("无法创建通知区入口：{error}");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            auto_clicker::get_auto_clicker_state,
            auto_clicker::configure_auto_clicker,
            auto_clicker::set_auto_clicker_running,
            mouse_macro::mouse_macro_get,
            mouse_macro::mouse_macro_record,
            mouse_macro::mouse_macro_play,
            mouse_macro::mouse_macro_stop,
            capture::capabilities,
            capture::capture_begin,
            capture::capture_get,
            capture::capture_overlay_get,
            capture::capture_selection_ready,
            capture::selection::capture_track_selection,
            capture::capture_read,
            capture::capture_update,
            capture::capture_commit,
            capture::capture_finish,
            capture::capture_cancel,
            capture::longshot::longshot_begin,
            capture::longshot::longshot_step,
            capture::longshot::longshot_preview,
            capture::longshot::longshot_finish,
            capture::longshot::longshot_cancel,
            capture::recording::record_prepare,
            capture::recording::record_start,
            capture::recording::record_get,
            capture::recording::record_preview,
            capture::recording::record_control,
            capture::recording::record_export,
            compact::set_compact_mode,
            compact::start_clock_drag,
            image_tools::image_read,
            image_tools::image_release,
            image_tools::image_edit,
            image_tools::image_annotations,
            image_tools::image_output,
            image_tools::pins::pin_create,
            image_tools::pins::pin_get,
            image_tools::pins::pin_close,
            image_tools::pins::pin_menu,
            image_tools::pins::pin_list,
            image_tools::pins::pin_import,
            image_tools::pins::pin_update,
            image_tools::pins::pin_manage,
            image_tools::pins::pin_drag,
            image_tools::collage::collage_open,
            image_tools::collage::collage_close,
            image_tools::collage::collage_add_image,
            image_tools::collage::collage_get,
            image_tools::collage::collage_import,
            image_tools::collage::collage_save_draft,
            image_tools::collage::collage_discard_draft,
            image_tools::collage::collage_output,
            image_tools::collage::collage_edit_ack,
            image_tools::ocr_start,
            image_tools::text_copy,
            image_tools::job_get,
            image_tools::job_cancel,
            shortcuts::shortcuts_get,
            shortcuts::shortcut_capture_begin,
            shortcuts::shortcut_capture_end,
            shortcuts::shortcut_set,
            startup::startup_get,
            startup::startup_set,
            time_zone::get_system_time_zone,
            time_zone::list_system_time_zones,
            time_zone::set_system_time_zone,
            time_zone::open_time_zone_settings,
            translation::profiles::service_profiles_get,
            translation::profiles::service_profiles_set,
            translation::profiles::service_secret_set,
            translation::profiles::service_secret_remove,
            translation::translate_text,
            app_update::update_info,
            app_update::update_check,
            app_update::update_schedule,
            app_update::update_download,
            app_update::update_install,
            app_update::update_download_page,
        ])
        .build(tauri::generate_context!())
        .expect("无法启动泡泡桌面工具");
    app.run(|app, event| match event {
        RunEvent::WindowEvent { label, event, .. } => match event {
            WindowEvent::Focused(false) if label == "main" => {
                shortcuts::cancel_inactive_observer();
            }
            WindowEvent::Focused(true) if label.starts_with("capture-") => {
                capture::overlay_focused(app, &label);
            }
            WindowEvent::CloseRequested { api, .. } if label == "main" => {
                api.prevent_close();
                mouse_macro::stop(app);
                if tray::is_registered(app)
                    && app
                        .get_webview_window("main")
                        .is_some_and(|window| compact::hide_to_tray(&window).is_ok())
                {
                    shortcuts::stop_recording();
                    let _ = auto_clicker::stop(app);
                } else {
                    app.exit(0);
                }
            }
            WindowEvent::CloseRequested { .. } if label.starts_with("capture-") => {
                capture::window_closed(app, &label);
            }
            WindowEvent::Destroyed => {
                if label == "main" {
                    app_update::stop_scheduled_checks(app);
                    shortcuts::stop_recording();
                    mouse_macro::shutdown(app);
                    capture::recording::window_closed(app, &label);
                    auto_clicker::shutdown(app);
                }
                if label == "main" || label.starts_with("capture-") {
                    capture::window_closed(app, &label);
                    image_tools::release_image_owner(app, &label);
                }
            }
            _ => {}
        },
        RunEvent::ExitRequested { .. } | RunEvent::Exit => {
            shortcuts::stop_recording();
            mouse_macro::shutdown(app);
            capture::recording::window_closed(app, "main");
            capture::shutdown(app);
            auto_clicker::shutdown(app);
        }
        _ => {}
    });
}
