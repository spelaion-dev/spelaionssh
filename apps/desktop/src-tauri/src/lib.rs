//! The desktop app: the window and the commands the page calls. A view over the core that
//! translates calls and events and decides nothing (ADR-002, `docs/agent-map/desktop-and-terminal.md`).
//! No rule about host keys, trust, secrets or agents lives here.
//!
//! Every command is declared with `#[command]` (`spelaionssh-desktop-macros`), never with
//! `#[tauri::command]`: it is typed for TypeScript and answers even when it panics (`panics`).
//! `npm run check` fails on a command declared otherwise.

mod connections;
mod error;
mod files;
mod forwards;
mod keys;
mod known_hosts;
mod links;
#[cfg(feature = "measure")]
mod measure;
mod onboarding;
mod panics;
mod profiles;
mod prompts;
mod schemes;
mod sessions;
mod settings;
mod transfer;
mod transfers;

pub use error::{CmdResult, CommandError};

/// The commands and events the page may use, typed for TypeScript by tauri-specta into
/// `src/bindings.ts`. Types no command names yet but the page reads go in with `typ`.
fn specta_builder() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new()
        .commands(tauri_specta::collect_commands![
            connections::list_connections,
            connections::connection_fields,
            connections::connection_inherited,
            connections::add_connection,
            connections::edit_connection,
            connections::duplicate_connection,
            connections::delete_connection,
            connections::move_connection,
            profiles::list_profiles,
            profiles::profile_fields,
            profiles::save_profile,
            profiles::delete_profile,
            profiles::test_connection,
            profiles::test_profile,
            profiles::cancel_test,
            connections::open_team_folder,
            connections::close_team_folder,
            connections::trust_team_folder,
            connections::team_folder_review,
            connections::accept_team_changes,
            connections::set_team_folder_read_only,
            known_hosts::known_hosts,
            known_hosts::forget_known_host,
            known_hosts::trust_host_authority,
            sessions::list_sessions,
            sessions::open_session,
            files::files_open,
            files::files_close,
            files::files_list,
            files::files_is_folder,
            files::files_make_folder,
            files::files_rename,
            files::files_delete,
            files::files_set_permissions,
            forwards::forwards_list,
            forwards::connection_forwards,
            forwards::forwards_start,
            forwards::forward_stop,
            forwards::forwards_clear_finished,
            transfers::transfers_list,
            transfers::transfer_cancel,
            transfers::transfer_pause,
            transfers::transfer_resume,
            transfers::transfers_clear_finished,
            transfers::download_place,
            transfers::transfer_download,
            sessions::open_quick_session,
            sessions::session_log,
            sessions::save_session_log,
            schemes::color_schemes,
            links::open_link,
            schemes::save_color_scheme,
            schemes::delete_color_scheme,
            schemes::connection_scheme,
            sessions::close_session,
            sessions::reconnect_session,
            sessions::detach_view,
            sessions::acknowledge_view,
            sessions::focus_view,
            sessions::resize_view,
            prompts::answer_prompt,
            prompts::pending_prompts,
            prompts::lock_keys,
            prompts::unlocked_keys,
            keys::keys_page,
            keys::lock_key,
            keys::load_key_into_agent,
            keys::add_key,
            keys::remove_key,
            keys::forget_key_passphrase,
            sessions::set_window_title,
            onboarding::missing_values,
            onboarding::give_values,
            onboarding::user_values,
            onboarding::set_variable,
            onboarding::forget_variable,
            onboarding::set_named_secret,
            onboarding::forget_named_secret,
            transfer::export_connections,
            transfer::preview_import,
            transfer::import_connections,
            settings::get_settings,
            settings::settings_limits,
            settings::save_settings,
            settings::system_fonts,
        ])
        .events(tauri_specta::collect_events![
            settings::SettingsChanged,
            connections::ConnectionsChanged,
            sessions::SessionEvent,
            prompts::PromptEvent,
            transfers::TransferChanged,
            transfers::TransfersCleared,
            forwards::ForwardChanged,
            forwards::ForwardsCleared
        ])
        .typ::<CommandError>()
}

/// Writes the TypeScript types of the commands and events to `path` (`src/bindings.ts`).
pub fn export_bindings(path: &std::path::Path) -> Result<(), String> {
    specta_builder()
        .export(
            specta_typescript::Typescript::default()
                .header("// @ts-nocheck\n// Generated by tauri-specta: do not edit by hand."),
            path,
        )
        .map_err(|e| e.to_string())
}

/// The main window, as `tauri.conf.json` describes it (`"create": false` there, so it is built
/// here): with access to the clipboard, so a paste from the terminal's menu or a mouse button
/// reads it without the webview asking the person for permission each time (SSH-24), as
/// SpelaionDB's windows do on Linux. The page that reads it is the app's own, under its Content
/// Security Policy.
fn open_main_window(app: &tauri::App) -> Result<tauri::WebviewWindow, Box<dyn std::error::Error>> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == "main")
        .ok_or("tauri.conf.json has no \"main\" window")?
        .clone();
    Ok(
        tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?
            .enable_clipboard_access()
            .build()?,
    )
}

/// Starts the app and opens its main window, as `tauri.conf.json` describes it.
pub fn run() {
    let builder = specta_builder();

    // A development build writes the bindings again on every start, so the page never compiles
    // against types older than the commands it calls.
    #[cfg(debug_assertions)]
    if let Err(e) = export_bindings(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/bindings.ts"),
    ) {
        eprintln!("could not write the TypeScript bindings: {e}");
    }

    let typed = builder.invoke_handler();
    let result = tauri::Builder::default()
        // A sync command that panics is answered with an error instead of ending the app.
        .invoke_handler(move |invoke| {
            panics::catch_sync(invoke, |invoke| match invoke.message.command() {
                "attach_view" | "terminal_input" => sessions::raw_handler(invoke),
                #[cfg(feature = "measure")]
                "measure_keys" | "measure_focus" => measure::handler(invoke),
                _ => typed(invoke),
            })
        })
        // A window that closes cancels the questions it was asked.
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                prompts::window_gone(window);
            }
        })
        .setup(move |app| {
            builder.mount_events(app);
            sessions::setup(app);
            connections::watch(app.handle().clone());
            let window = open_main_window(app)?;
            // The window opens at the interface size of the settings.
            let size = settings::current().appearance.interface_size;
            let _ = window.set_zoom(settings::interface_scale(size));
            Ok(())
        })
        .run(tauri::generate_context!());
    if let Err(e) = result {
        eprintln!("could not start SpelaionSSH: {e}");
        std::process::exit(1);
    }
}
