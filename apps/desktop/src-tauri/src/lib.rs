//! The desktop app: the window and the commands the page calls. A view over the core that
//! translates calls and events and decides nothing (ADR-002, `docs/agent-map/desktop-and-terminal.md`).
//! No rule about host keys, trust, secrets or agents lives here.
//!
//! Every command is declared with `#[command]` (`spelaionssh-desktop-macros`), never with
//! `#[tauri::command]`: it is typed for TypeScript and answers even when it panics (`panics`).
//! `npm run check` fails on a command declared otherwise.

mod agents;
mod approvals;
mod at_hand;
mod clusters;
mod command_bar;
mod connections;
mod containers;
mod edits;
mod error;
mod failures;
mod files;
mod folders;
mod forwards;
mod import_from;
mod invalid;
mod keys;
mod known_hosts;
mod kube;
mod left;
mod links;
mod local_files;
mod mcp_clients;
#[cfg(feature = "measure")]
mod measure;
mod notifications;
mod onboarding;
mod panics;
mod problems;
mod profiles;
mod prompts;
mod proposals;
mod reasons;
mod refusals;
mod runner;
mod schemes;
mod server_figures;
mod sessions;
mod settings;
mod snippets;
mod startup;
mod sync;
mod tools;
mod transfer;
mod transfers;
mod update;
mod window_tabs;
mod windows;
mod workspace;
mod x_server;

pub use error::{CmdResult, CommandError};

use tauri::Manager;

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
            folders::folder_contents,
            folders::folder_fields,
            folders::folder_inherited,
            folders::create_folder,
            folders::edit_folder,
            folders::rename_folder,
            folders::move_folder,
            folders::duplicate_folder,
            folders::delete_folder,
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
            agents::agent_servers,
            agents::change_agent_access,
            agents::remove_left_access,
            agents::agent_audit,
            agents::agent_audit_sessions,
            agents::export_agent_audit,
            agents::agent_audit_clearable,
            agents::clear_agent_audit,
            mcp_clients::mcp_clients,
            mcp_clients::mcp_client_change,
            mcp_clients::set_up_mcp_client,
            approvals::approval_endpoint,
            approvals::waiting_approvals,
            approvals::answer_approval,
            approvals::refuse_and_make_agents_read_only,
            proposals::waiting_proposals,
            proposals::proposal_review,
            proposals::accept_proposal,
            proposals::refuse_proposal,
            proposals::proposal_marks,
            proposals::clear_proposal_mark,
            agents::set_propose_connections,
            agents::set_agent_rule,
            at_hand::at_hand,
            at_hand::pin_connection,
            at_hand::unpin_connection,
            server_figures::set_server_figures,
            server_figures::sessions_in_view,
            known_hosts::known_hosts,
            known_hosts::forget_known_host,
            known_hosts::trust_host_authority,
            known_hosts::add_host_key,
            sessions::list_sessions,
            sessions::open_session,
            files::files_open,
            files::files_open_container,
            files::files_open_pod,
            files::files_close,
            files::files_list,
            files::files_is_folder,
            files::files_locate,
            files::files_make_folder,
            files::files_rename,
            files::files_delete,
            files::files_set_permissions,
            files::follow_snippet,
            files::files_add_to_startup_file,
            edits::edit_open,
            edits::edit_resolve,
            edits::edit_close,
            forwards::forwards_list,
            forwards::connection_forwards,
            forwards::forwards_start,
            forwards::forward_stop,
            forwards::forwards_clear_finished,
            tools::tools_list,
            tools::tool_start,
            tools::tool_stop,
            tools::tools_clear_finished,
            tools::tools_page,
            tools::save_tools,
            transfers::transfers_list,
            transfers::transfer_cancel,
            transfers::transfer_pause,
            transfers::transfer_resume,
            transfers::transfers_clear_finished,
            transfers::download_place,
            transfers::transfer_download,
            transfers::upload_place,
            transfers::transfer_upload,
            transfers::transfer_sync_problems,
            sync::compare_open,
            sync::compare_run,
            sync::compare_read,
            sync::compare_choose,
            sync::compare_leave_out,
            sync::compare_rows,
            sync::compare_close,
            sync::sync_start,
            local_files::local_home,
            local_files::local_list,
            local_files::local_join,
            local_files::browse_to_upload,
            local_files::local_up,
            sessions::open_quick_session,
            sessions::open_local_shell,
            sessions::local_shells,
            command_bar::send_line,
            command_bar::command_history,
            snippets::list_snippets,
            snippets::save_snippet,
            snippets::delete_snippet,
            snippets::preview_snippet,
            snippets::send_snippet,
            snippets::export_snippets,
            snippets::import_snippets,
            snippets::input_group_of,
            runner::plan_run,
            runner::start_run,
            runner::run_again,
            runner::run_state,
            runner::run_output,
            runner::stop_run,
            runner::forget_run,
            runner::save_run,
            sessions::session_log,
            sessions::save_session_log,
            schemes::color_schemes,
            links::open_link,
            schemes::save_color_scheme,
            schemes::delete_color_scheme,
            schemes::connection_scheme,
            sessions::close_session,
            sessions::join_group,
            sessions::leave_group,
            sessions::reconnect_session,
            sessions::detach_view,
            sessions::acknowledge_view,
            sessions::focus_view,
            sessions::resize_view,
            prompts::answer_prompt,
            prompts::pending_prompts,
            prompts::lock_keys,
            prompts::unlocked_keys,
            prompts::typed_passwords,
            keys::keys_page,
            keys::lock_key,
            keys::load_key_into_agent,
            keys::suggested_key_path,
            keys::key_generator_defaults,
            keys::browse_key_file,
            keys::generate_key_file,
            keys::load_key_file,
            keys::change_key_comment,
            keys::save_key_as_ppk,
            keys::save_public_key_as,
            keys::key_public_line,
            keys::change_key_passphrase,
            keys::save_key_as_openssh,
            keys::install_key_on_server,
            import_from::import_preview,
            import_from::import_write,
            keys::add_key,
            keys::remove_key,
            keys::forget_key_passphrase,
            sessions::set_window_title,
            sessions::toggle_full_screen,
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
            containers::host_containers,
            containers::container_action,
            containers::open_container_session,
            containers::local_engine,
            containers::local_containers,
            containers::local_container_action,
            containers::open_local_container_session,
            kube::host_kube_contexts,
            kube::host_kube_namespaces,
            kube::host_kube_workloads,
            kube::host_kube_pods,
            kube::open_pod_session,
            kube::open_workload,
            kube::forward_pod_port,
            clusters::cluster_fields,
            clusters::add_cluster,
            clusters::edit_cluster,
            clusters::open_cluster,
            clusters::cluster_missing_values,
            clusters::give_cluster_values,
            kube::local_kubectl,
            kube::input_groups,
            settings::get_settings,
            settings::connection_highlight,
            settings::settings_limits,
            settings::save_settings,
            x_server::x_server_status,
            x_server::start_x_server,
            x_server::stop_x_server,
            settings::system_fonts,
            update::check_for_update,
            update::live_session_count,
            update::install_update,
            startup::page_ready,
            notifications::set_interface_language,
            notifications::notify_session,
            windows::open_window,
            windows::move_tabs,
            windows::take_arriving_tabs,
            windows::window_shows,
            windows::other_windows,
            windows::page_closes_window,
            windows::close_request_heard,
            windows::close_window,
            workspace::save_window_layout,
            workspace::window_closing,
            workspace::restore_workspace,
        ])
        .events(tauri_specta::collect_events![
            settings::SettingsChanged,
            at_hand::AtHandChanged,
            proposals::ProposalsChanged,
            approvals::ApprovalsChanged,
            agents::AgentRulesChanged,
            connections::ConnectionsChanged,
            folders::ConnectionsMoved,
            sessions::SessionEvent,
            prompts::PromptEvent,
            update::UpdateProgress,
            windows::TabsArriving,
            windows::WindowsChanged,
            windows::WindowCloseRequested,
            transfers::TransferChanged,
            transfers::TransfersCleared,
            edits::EditChanged,
            forwards::ForwardChanged,
            forwards::ForwardsCleared,
            tools::ToolChanged,
            tools::ToolsCleared,
            runner::RunChanged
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
    let context = tauri::generate_context!();
    // Only a release build can update itself (`update`).
    let updates = update::Updates::new(&context, spelaionssh_config::personal_folder().as_deref());
    let mut app = tauri::Builder::default();
    if updates.configured() {
        app = app.plugin(update::plugin());
    }
    let result = app
        .plugin(tauri_plugin_dialog::init())
        .manage(updates)
        // A sync command that panics is answered with an error instead of ending the app.
        .invoke_handler(move |invoke| {
            panics::catch_sync(invoke, |invoke| match invoke.message.command() {
                "attach_view" | "terminal_input" => sessions::raw_handler(invoke),
                #[cfg(feature = "measure")]
                "measure_keys" | "measure_focus" => measure::handler(invoke),
                _ => typed(invoke),
            })
        })
        .manage(windows::Windows::default())
        .manage(notifications::Notifications::default())
        .manage(server_figures::InView::default())
        // A window that closes cancels the questions it was asked; its page closes its tabs
        // before it goes (SSH-41).
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                prompts::window_gone(window);
                workspace::window_gone(window);
            }
            server_figures::on_window_event(window, event);
            windows::on_window_event(window, event);
        })
        .setup(move |app| {
            builder.mount_events(app);
            sessions::setup(app);
            x_server::at_start(app);
            // The workspace to restore (SSH-46), read before the first window asks for it.
            app.manage(workspace::WorkspaceState::start());
            // The pinned and recent servers (SSH-137).
            app.manage(at_hand::AtHandState::start());
            connections::watch(app.handle().clone());
            // The connections agents propose (SSH-276), noticed while the app runs.
            app.manage(proposals::ProposalsState::start());
            proposals::watch(app.handle().clone());
            // Agents' calls the person approves in the app (SSH-217), asked while it runs.
            app.manage(approvals::ApprovalsState::start(app.handle()));
            // The first window, at the interface size of the settings, as every other.
            windows::build_window(app.handle(), "main")?;
            Ok(())
        })
        .build(context);
    match result {
        // When it ends: the last layout saved reaches the file (SSH-46), and the X server the
        // app started stops with it (SSH-133).
        Ok(app) => app.run(|handle, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(workspace) = handle.try_state::<workspace::WorkspaceState>() {
                    workspace.flush();
                }
                x_server::at_exit(handle);
                // A call waiting for the person's answer gets none, and the key goes.
                if let Some(approvals) = handle.try_state::<approvals::ApprovalsState>() {
                    approvals.close();
                }
                // The edits' local copies go with the app (SSH-56).
                use tauri::Manager as _;
                if let Some(Some(core)) = handle
                    .try_state::<Option<sessions::Sessions>>()
                    .map(|state| state.inner().as_ref().map(sessions::Sessions::core))
                {
                    core.edits().close_all();
                    // The shells open in containers end with the app (SSH-349).
                    tauri::async_runtime::block_on(
                        core.end_container_shells(sessions::END_SHELLS_WITHIN),
                    );
                }
            }
        }),
        Err(e) => {
            eprintln!("could not start SpelaionSSH: {e}");
            std::process::exit(1);
        }
    }
}
