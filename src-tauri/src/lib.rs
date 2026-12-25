mod app;
mod commands;
mod db;
mod fetch_queue;
mod infrastructure;
mod models;
mod operation;
mod sync;
mod training;
mod xcpc;

use tauri::Manager;
use sync::qoj_browser::{check_qoj_login, open_qoj_login};

use app::state::AppState;
use commands::accounts::{
    get_accounts, get_sync_statuses, save_account, save_accounts, save_all_accounts,
};
use commands::assistant::{close_study_assistant, drag_study_assistant, open_study_assistant, resize_study_assistant};
use commands::companion::{get_companion_status, set_companion_port, CompanionBridge};
use commands::solve_journal::{delete_solve_record, list_solve_records, save_solve_record};
use commands::community::{get_community_catalog, get_community_problem_set, save_community_problem_set};
use commands::analytics::{get_day_detail, get_difficulty_detail, get_snapshot};
use commands::contest_review::{generate_contest_review, inspect_contest_review};
use commands::export::{create_database_backup, write_export_file};
use commands::favorites::{delete_favorite_category, delete_favorite_item, list_favorite_categories, list_favorite_items, open_favorite_link, save_favorite_category, save_favorite_item};
use commands::external::open_external;
use commands::relationships::{
    delete_watched_person, dismiss_watched_event, get_pending_watched_notifications,
    get_watched_events, get_watched_people,
    save_watched_people, save_watched_person, sync_watched_people, sync_watched_person,
    edit_watched_person,
    get_watched_avatar,
};
use commands::storage::get_storage_info;
use commands::sync::{clear_all_records, clear_platform_records, sync_all, sync_platform};
use commands::tracker::TRACKER_INIT_SCRIPT;
use commands::training::{
    delete_problem_set, delete_training_match, export_ai_training_pack, export_problem_set,
    export_training_pack, filter_training_candidates, finish_training_match,
    generate_training_candidates, import_match_manifest, import_problem_set, preview_luogu_problem_set, list_problem_sets,
      list_training_matches, refresh_training_match, save_problem_set, start_training_match,
      list_contests, save_contest, delete_contest, contest_from_set, import_generated_contest,
      queue_contest, start_vp, schedule_vp, pause_vp, resume_vp, save_vp_note,
      list_vp_submissions, refresh_vp_submissions,
      bind_vp_code, delete_vp_code, export_vp_review_pack,
      list_vp_code_files,
      lookup_problem_metadata,
};
use commands::update::{can_install_updates, check_for_updates, install_app_update, cancel_app_update};
use commands::xcpc::get_xcpc_contests;
use infrastructure::paths::portable_root_dir;

fn app_context() -> tauri::Context<tauri::Wry> {
    #[allow(unused_mut)]
    let mut context = tauri::generate_context!();
    // Tauri decodes only the first ICO frame (16x16). Use the full-resolution
    // PNG for every Windows window, including the study assistant.
    #[cfg(target_os = "windows")]
    context.set_default_window_icon(Some(tauri::include_image!("icons/icon.png")));
    context
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            // Portable-data layout: every piece of persistent application data lives
            // in one root directory. On Windows that root sits next to the
            // executable; macOS and Linux use their per-user application data
            // directories because installed application locations may be read-only.
            let root_dir = portable_root_dir(app.handle())?;
            let mut state = AppState::initialize(root_dir)?;
            state.qoj_app = Some(app.handle().clone());
            let webview_dir = state.webview_dir.clone();
            let companion_data_dir = state.data_dir.clone();
            app.manage(state);
            app.manage(CompanionBridge::new(app.handle().clone(), companion_data_dir));

            // The main WebView is created manually so WebView localStorage/cache also
            // stays inside the application root instead of the system app-data folders.
            tauri::WebviewWindowBuilder::from_config(app.handle(), &app.config().app.windows[0])?
                .data_directory(webview_dir)
                .initialization_script_for_all_frames(TRACKER_INIT_SCRIPT)
                .build()?;
            Ok(())
        })
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            open_study_assistant,
            resize_study_assistant,
            drag_study_assistant,
            close_study_assistant,
            get_companion_status,
            set_companion_port,
            list_solve_records,
            save_solve_record,
            delete_solve_record,
            get_storage_info,
            get_accounts,
            open_qoj_login,
            check_qoj_login,
            get_xcpc_contests,
            save_account,
            save_accounts,
            save_all_accounts,
            get_sync_statuses,
            sync_platform,
            sync_all,
            clear_platform_records,
            clear_all_records,
            get_snapshot,
            get_day_detail,
            get_difficulty_detail,
            inspect_contest_review,
            generate_contest_review,
            get_watched_people,
            get_watched_avatar,
            get_watched_events,
            get_pending_watched_notifications,
            save_watched_person,
            save_watched_people,
            edit_watched_person,
            delete_watched_person,
            sync_watched_people,
            sync_watched_person,
            dismiss_watched_event,
            write_export_file,
            create_database_backup,
            list_favorite_categories,
            save_favorite_category,
            delete_favorite_category,
            list_favorite_items,
            save_favorite_item,
            delete_favorite_item,
            open_favorite_link,
            check_for_updates,
            can_install_updates,
            install_app_update,
            cancel_app_update,
            open_external,
            list_problem_sets,
            get_community_catalog,
            get_community_problem_set,
            save_community_problem_set,
            save_problem_set,
            delete_problem_set,
            export_problem_set,
            import_problem_set,
            preview_luogu_problem_set,
            filter_training_candidates,
            start_training_match,
            list_training_matches,
            refresh_training_match,
            finish_training_match,
            delete_training_match,
            generate_training_candidates,
            export_ai_training_pack,
            export_training_pack,
             import_match_manifest
             ,list_contests,save_contest,delete_contest,contest_from_set,import_generated_contest,
             queue_contest,start_vp,schedule_vp,pause_vp,resume_vp,save_vp_note,
             list_vp_submissions,refresh_vp_submissions
             ,bind_vp_code,delete_vp_code,export_vp_review_pack
             ,list_vp_code_files
             ,lookup_problem_metadata
        ])
        .run(app_context())
        .expect("error while running OJ Insight");
}

#[cfg(all(test, target_os = "windows"))]
mod icon_tests {
    #[test]
    fn default_window_icon_supports_high_dpi_taskbars() {
        let context = super::app_context();
        let icon = context.default_window_icon().expect("window icon");
        assert!(icon.width() >= 256 && icon.height() >= 256,
            "window icon is only {}x{}; taskbars would upscale it",
            icon.width(), icon.height());
    }
}
