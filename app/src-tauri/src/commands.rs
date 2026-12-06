//! The commands of the desktop shell (docs/milestones/M7-closing.md, Desktop). Each one checks its input, and none takes a path
//! from the web layer: the folders are chosen here. Every command is declared in build.rs and granted in
//! capabilities/default.json, one permission each.

use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use tauri::ipc::{InvokeBody, Request};
use tauri::{AppHandle, Manager};

use crate::token::TokenStore;
use crate::{config, files, tray};

/// The session token store, managed by the app.
pub type SharedTokens = Arc<TokenStore>;

fn tokens(app: &AppHandle) -> SharedTokens {
    app.state::<SharedTokens>().inner().clone()
}

fn config_folder(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_config_dir()
        .map_err(|_| "no_config_folder".to_owned())
}

/// The Downloads folder of the person. The platform reads it from the user's directory settings (`user-dirs.dirs` on Linux); when
/// those do not name it, the XDG default applies: the `Downloads` folder of the home folder.
fn downloads_folder(app: &AppHandle) -> Result<PathBuf, String> {
    if let Ok(folder) = app.path().download_dir() {
        return Ok(folder);
    }
    let home = app
        .path()
        .home_dir()
        .map_err(|error| refused("no_folder", &format!("home_dir: {error}")))?;
    Ok(home.join("Downloads"))
}

/// The code of a refused call, logged with its reason. The reason never holds file contents, only what was wrong with the call.
fn refused(code: &str, reason: &str) -> String {
    eprintln!("taskel: {code} ({reason})");
    code.to_owned()
}

/// Runs blocking work (keyring, files) off the main thread.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|_| "internal".to_owned())
}

/// What the web layer needs when it starts: the server address (None until the person gives one), the session token (None when
/// there is none), and whether the token survives a restart of the app.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopState {
    pub server_url: Option<String>,
    pub token: Option<String>,
    pub token_persistent: bool,
}

#[tauri::command]
pub async fn desktop_load(app: AppHandle) -> Result<DesktopState, String> {
    let folder = config_folder(&app)?;
    let store = tokens(&app);
    blocking(move || DesktopState {
        server_url: config::load(&folder),
        token: store.get(),
        token_persistent: store.persistent(),
    })
    .await
}

/// Keeps the server address after checking it. A different address signs out first: the token of the old server is forgotten
/// before the new address is kept. Returns the origin that was kept.
#[tauri::command]
pub async fn server_set(app: AppHandle, url: String) -> Result<String, String> {
    let origin = config::normalize_origin(&url).map_err(|error| error.code().to_owned())?;
    let folder = config_folder(&app)?;
    let store = tokens(&app);
    blocking(move || -> Result<String, String> {
        // A token belongs to the server that issued it: only a change from one address to another forgets it. The first
        // address (none before) leaves a token alone.
        if config::load(&folder).is_some_and(|previous| previous != origin) {
            store.clear();
        }
        config::save(&folder, &origin).map_err(|_| "write_failed".to_owned())?;
        Ok(origin)
    })
    .await?
}

/// Keeps the session token. Returns true when the keyring kept it (it survives a restart), false when it is kept in memory only.
#[tauri::command]
pub async fn token_set(app: AppHandle, token: String) -> Result<bool, String> {
    crate::token::validate(&token).map_err(|code| code.to_owned())?;
    let store = tokens(&app);
    blocking(move || store.set(&token)).await
}

#[tauri::command]
pub async fn token_clear(app: AppHandle) -> Result<(), String> {
    let store = tokens(&app);
    blocking(move || store.clear()).await
}

/// Shows the timer in the tray. Returns the first line of the menu, so the web layer and the smoke check can see what it shows.
#[tauri::command]
pub fn tray_set_timer(app: AppHandle, update: tray::TrayUpdate) -> Result<String, String> {
    tray::update(&app, update).map_err(|code| code.to_owned())
}

/// The file that `save_download` wrote.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedFile {
    pub path: String,
    pub name: String,
}

/// Saves the bytes of the request body into the person's Downloads folder, under the name of the `x-file-name` header (percent
/// encoded). The name is cleaned and a file is never overwritten (`files::create_unique_file`).
#[tauri::command]
pub async fn save_download(app: AppHandle, request: Request<'_>) -> Result<SavedFile, String> {
    let bytes = match request.body() {
        InvokeBody::Raw(bytes) => bytes.clone(),
        InvokeBody::Json(_) => {
            return Err(refused(
                "bad_request",
                "save_download takes the bytes as its body",
            ));
        }
    };
    if bytes.len() > files::MAX_SAVE_BYTES {
        return Err(refused("too_large", &format!("{} bytes", bytes.len())));
    }
    let encoded = request
        .headers()
        .get("x-file-name")
        .and_then(|value| value.to_str().ok())
        .filter(|value| value.len() <= 1024)
        .ok_or_else(|| refused("bad_request", "no usable x-file-name header"))?;
    let raw_name = files::percent_decode(encoded)
        .ok_or_else(|| refused("bad_request", "x-file-name is not percent-encoded UTF-8"))?;
    let name = files::sanitise_file_name(&raw_name);
    let folder = downloads_folder(&app)?;

    blocking(move || -> Result<SavedFile, String> {
        std::fs::create_dir_all(&folder)
            .map_err(|error| refused("no_folder", &format!("create_dir_all: {error}")))?;
        let path = files::create_unique_file(&folder, &name, &bytes)
            .map_err(|error| refused("write_failed", &format!("create_unique_file: {error}")))?;
        eprintln!(
            "taskel: save_download wrote {} bytes to {}",
            bytes.len(),
            path.display()
        );
        Ok(SavedFile {
            path: path.to_string_lossy().into_owned(),
            name: path
                .file_name()
                .map(|file| file.to_string_lossy().into_owned())
                .unwrap_or_default(),
        })
    })
    .await?
}
