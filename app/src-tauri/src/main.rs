//! Taskel desktop shell (SPEC section 5; docs/milestones/M7-closing.md, Desktop): a Tauri v2 window that loads the exported
//! Next.js app, with a tray icon, the server address and the session token kept on this computer, and the saving of files into
//! Downloads. The page is a client of the server API. The smoke build (`--features smoke`) also registers `smoke_report`, the
//! command that the /smoke/ page calls (docs/milestones/M1-identity.md, M1-F).

// Release builds on Windows start without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod config;
mod files;
mod token;
mod tray;

use std::sync::Arc;

use tauri::{Manager, WindowEvent};

/// Smoke builds only: the /smoke/ page passes its verdict here, and the shell prints it on standard output, where
/// scripts/desktop-smoke.sh reads it. Only the two verdict forms are printed, one line each.
#[cfg(feature = "smoke")]
#[tauri::command]
fn smoke_report(line: String) {
    let verdict = line == "SMOKE PASS" || line.starts_with("SMOKE FAIL ");
    if verdict && !line.contains(['\n', '\r']) {
        println!("{line}");
    }
}

fn main() {
    let builder = tauri::Builder::default()
        .manage(Arc::new(token::TokenStore::system()))
        .manage(tray::TrayController::default())
        .setup(|app| {
            // A desktop without a tray host, or a tray that cannot be built, keeps the window: the failure is only logged.
            if let Err(error) = tray::install(app) {
                eprintln!("taskel: the tray icon is not available ({error})");
            }
            tray::start_refresh(app.handle().clone());
            Ok(())
        })
        // Closing the window quits the app (the tray does not keep it running).
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { .. } = event {
                window.app_handle().exit(0);
            }
        });

    #[cfg(feature = "smoke")]
    let builder = builder.invoke_handler(tauri::generate_handler![
        commands::desktop_load,
        commands::server_set,
        commands::token_set,
        commands::token_clear,
        commands::tray_set_timer,
        commands::save_download,
        smoke_report,
    ]);
    #[cfg(not(feature = "smoke"))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        commands::desktop_load,
        commands::server_set,
        commands::token_set,
        commands::token_clear,
        commands::tray_set_timer,
        commands::save_download,
    ]);

    builder
        .run(tauri::generate_context!())
        .expect("error while running the Taskel desktop shell");
}
