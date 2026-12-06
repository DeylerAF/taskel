//! The tray icon of the desktop app (SPEC section 5; docs/milestones/M7-closing.md, Desktop). A menu with the running task and its
//! elapsed time, "Stop timer", "Open Taskel" and "Quit". The web layer tells this module the timer state through the
//! `tray_set_timer` command, and receives the menu clicks as `tray-command` events. Nothing here calls the API. The words of the
//! menu come from the web layer (its messages in the active language); until it sends them, the menu uses the Spanish defaults,
//! the default language of the app. A desktop without a tray host keeps working: a failed tray is logged and the window stays.

use std::sync::Mutex;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{App, AppHandle, Emitter, Manager, Wry};

/// The event that carries the menu clicks to the web layer: `"stop"`, `"open"` or `"quit"`.
pub const EVENT: &str = "tray-command";
const TRAY_ID: &str = "taskel";
const MENU_STATUS: &str = "tray-status";
const MENU_STOP: &str = "tray-stop";
const MENU_OPEN: &str = "tray-open";
const MENU_QUIT: &str = "tray-quit";

/// The elapsed time of the running task is redrawn this often (the task says "updated every minute").
pub const REFRESH_SECONDS: u64 = 60;

/// The longest text the web layer may send for one menu item, in characters.
const MAX_LABEL_CHARS: usize = 160;

/// A start instant may lie this far in the future (clock differences between the machines), and no further.
const MAX_FUTURE_START_SECONDS: i64 = 86_400;

/// The menu words, in the language of the web layer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Labels {
    pub idle: String,
    pub stop: String,
    pub open: String,
    pub quit: String,
}

impl Labels {
    /// The words before the web layer sends its own: the Spanish texts of the app's default language.
    pub fn fallback() -> Self {
        Self {
            idle: "Ningún temporizador en marcha".to_owned(),
            stop: "Detener temporizador".to_owned(),
            open: "Abrir Taskel".to_owned(),
            quit: "Salir".to_owned(),
        }
    }
}

/// The running timer as the web layer sends it: the text of the task (`running_label`, such as "En curso: TK-1001 Title") and the
/// instant it started, in Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimerInput {
    pub running_label: String,
    pub started_at: i64,
}

/// One update from the web layer. `timer` is null when no timer runs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrayUpdate {
    pub timer: Option<TimerInput>,
    pub labels: Labels,
}

/// A running timer, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimerState {
    pub running_label: String,
    pub started_at: i64,
}

/// The state of the tray, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayState {
    pub timer: Option<TimerState>,
    pub labels: Labels,
}

impl Default for TrayState {
    fn default() -> Self {
        Self {
            timer: None,
            labels: Labels::fallback(),
        }
    }
}

/// What the menu shows for a state at one instant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayModel {
    /// The first line of the menu: the idle words, or the running task and its elapsed time.
    pub status: String,
    /// True only while a timer runs: "Stop timer" has nothing to stop otherwise.
    pub stop_enabled: bool,
}

/// Whole seconds from `started_at` to `now`, never negative.
pub fn elapsed_seconds(started_at: i64, now: i64) -> i64 {
    (now - started_at).max(0)
}

/// The elapsed time as `H:MM` (`0:00`, `0:59`, `1:00`, `10:05`): a clock reading that reads the same in every language.
pub fn format_elapsed(seconds: i64) -> String {
    let total = seconds.max(0);
    format!("{}:{:02}", total / 3600, (total % 3600) / 60)
}

/// The menu for a state at `now` (Unix seconds).
pub fn model(state: &TrayState, now: i64) -> TrayModel {
    match &state.timer {
        None => TrayModel {
            status: state.labels.idle.clone(),
            stop_enabled: false,
        },
        Some(timer) => TrayModel {
            status: format!(
                "{} · {}",
                timer.running_label,
                format_elapsed(elapsed_seconds(timer.started_at, now))
            ),
            stop_enabled: true,
        },
    }
}

/// Checks one text of the web layer: no control characters, trimmed, at most 160 characters, and not empty.
fn clean_label(text: &str) -> Result<String, &'static str> {
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_LABEL_CHARS)
        .collect();
    if cleaned.is_empty() {
        return Err("invalid_label");
    }
    Ok(cleaned)
}

/// Checks an update from the web layer against the clock (`now`, Unix seconds).
pub fn validate(update: TrayUpdate, now: i64) -> Result<TrayState, &'static str> {
    let labels = Labels {
        idle: clean_label(&update.labels.idle)?,
        stop: clean_label(&update.labels.stop)?,
        open: clean_label(&update.labels.open)?,
        quit: clean_label(&update.labels.quit)?,
    };
    let timer = match update.timer {
        None => None,
        Some(input) => {
            if input.started_at < 0 || input.started_at > now + MAX_FUTURE_START_SECONDS {
                return Err("invalid_timer");
            }
            Some(TimerState {
                running_label: clean_label(&input.running_label)?,
                started_at: input.started_at,
            })
        }
    };
    Ok(TrayState { timer, labels })
}

fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// The menu items of the tray, which exist once the tray is built.
pub struct TrayMenu {
    status: MenuItem<Wry>,
    stop: MenuItem<Wry>,
    open: MenuItem<Wry>,
    quit: MenuItem<Wry>,
    _tray: TrayIcon<Wry>,
}

/// The tray's state and its menu, managed by the app. The menu is None when no tray could be built (no tray host, for one).
#[derive(Default)]
pub struct TrayController {
    state: Mutex<TrayState>,
    menu: Mutex<Option<TrayMenu>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Shows the menu of the current state. Runs on the main thread, where the menu items belong.
fn apply(app: &AppHandle) {
    let controller = app.state::<TrayController>();
    let state = lock(&controller.state).clone();
    let model = model(&state, now_seconds());
    if let Some(menu) = lock(&controller.menu).as_ref() {
        let _ = menu.status.set_text(&model.status);
        let _ = menu.stop.set_enabled(model.stop_enabled);
        let _ = menu.stop.set_text(&state.labels.stop);
        let _ = menu.open.set_text(&state.labels.open);
        let _ = menu.quit.set_text(&state.labels.quit);
    }
}

/// Stores an update from the web layer, redraws the menu and returns its first line. The redraw happens on the main thread.
pub fn update(app: &AppHandle, update: TrayUpdate) -> Result<String, &'static str> {
    let now = now_seconds();
    let state = validate(update, now)?;
    let line = model(&state, now).status;
    *lock(&app.state::<TrayController>().state) = state;
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || apply(&handle));
    Ok(line)
}

/// Redraws the elapsed time once a minute, so the menu of a running task stays current without the web layer.
pub fn start_refresh(app: AppHandle) {
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_secs(REFRESH_SECONDS));
            let handle = app.clone();
            if app.run_on_main_thread(move || apply(&handle)).is_err() {
                // The app is closing: nothing is left to refresh.
                break;
            }
        }
    });
}

/// Shows and focuses the main window.
pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn on_menu_event(app: &AppHandle, id: &str) {
    let command = match id {
        MENU_STOP => "stop",
        MENU_OPEN => "open",
        MENU_QUIT => "quit",
        _ => return,
    };
    // The web layer hears every click. Open and Quit are also done here, so they work when the page is not running.
    let _ = app.emit(EVENT, command);
    match command {
        "open" => show_main_window(app),
        "quit" => app.exit(0),
        _ => {}
    }
}

/// Builds the tray with its menu. A failure is returned to the caller, which logs it: the window keeps working without a tray.
pub fn install(app: &App) -> tauri::Result<()> {
    let handle = app.handle();
    let words = Labels::fallback();
    let status = MenuItem::with_id(handle, MENU_STATUS, &words.idle, false, None::<&str>)?;
    let stop = MenuItem::with_id(handle, MENU_STOP, &words.stop, false, None::<&str>)?;
    let open = MenuItem::with_id(handle, MENU_OPEN, &words.open, true, None::<&str>)?;
    let quit = MenuItem::with_id(handle, MENU_QUIT, &words.quit, true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(handle)?;
    let menu = Menu::with_items(handle, &[&status, &stop, &separator, &open, &quit])?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Taskel")
        .menu(&menu)
        .on_menu_event(|app, event| on_menu_event(app, event.id().as_ref()));
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    let tray = builder.build(handle)?;

    let controller = app.state::<TrayController>();
    *lock(&controller.menu) = Some(TrayMenu {
        status,
        stop,
        open,
        quit,
        _tray: tray,
    });
    apply(handle);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels() -> Labels {
        Labels::fallback()
    }

    fn running(started_at: i64) -> TrayState {
        TrayState {
            timer: Some(TimerState {
                running_label: "En curso: TK-1001 Diseño de la API".to_owned(),
                started_at,
            }),
            labels: labels(),
        }
    }

    #[test]
    fn without_a_timer_the_menu_says_so_and_has_nothing_to_stop() {
        let menu = model(&TrayState::default(), 1_000_000);
        assert_eq!(menu.status, "Ningún temporizador en marcha");
        assert!(!menu.stop_enabled);
    }

    #[test]
    fn a_running_timer_shows_its_task_and_the_elapsed_time_and_can_be_stopped() {
        let menu = model(&running(1_000_000), 1_000_000 + 65 * 60);
        assert_eq!(menu.status, "En curso: TK-1001 Diseño de la API · 1:05");
        assert!(menu.stop_enabled);
    }

    #[test]
    fn the_elapsed_time_is_a_clock_reading_and_never_negative() {
        assert_eq!(format_elapsed(0), "0:00");
        assert_eq!(format_elapsed(59), "0:00");
        assert_eq!(format_elapsed(60), "0:01");
        assert_eq!(format_elapsed(3599), "0:59");
        assert_eq!(format_elapsed(3600), "1:00");
        assert_eq!(format_elapsed(3661), "1:01");
        assert_eq!(format_elapsed(36_000 + 300), "10:05");
        assert_eq!(format_elapsed(-42), "0:00");
        assert_eq!(
            elapsed_seconds(100, 40),
            0,
            "a start in the future counts as nothing elapsed"
        );
        assert_eq!(elapsed_seconds(100, 160), 60);
    }

    #[test]
    fn the_refresh_moves_the_elapsed_time_forward_with_the_clock() {
        let state = running(0);
        assert_eq!(
            model(&state, 59).status,
            "En curso: TK-1001 Diseño de la API · 0:00"
        );
        assert_eq!(
            model(&state, 120).status,
            "En curso: TK-1001 Diseño de la API · 0:02"
        );
    }

    fn update(timer: Option<TimerInput>, idle: &str) -> TrayUpdate {
        TrayUpdate {
            timer,
            labels: Labels {
                idle: idle.to_owned(),
                stop: "Detener temporizador".to_owned(),
                open: "Abrir Taskel".to_owned(),
                quit: "Salir".to_owned(),
            },
        }
    }

    #[test]
    fn a_label_is_cleaned_of_control_characters_and_cut_to_its_length() {
        let checked = validate(update(None, "  Ningún\u{7} temporizador  "), 0).unwrap();
        assert_eq!(checked.labels.idle, "Ningún temporizador");

        let long = "x".repeat(400);
        let checked = validate(update(None, &long), 0).unwrap();
        assert_eq!(checked.labels.idle.chars().count(), MAX_LABEL_CHARS);
    }

    #[test]
    fn an_empty_label_or_an_implausible_start_is_refused() {
        assert_eq!(validate(update(None, "   "), 0), Err("invalid_label"));
        let timer = |started_at| {
            Some(TimerInput {
                running_label: "En curso: TK-1".to_owned(),
                started_at,
            })
        };
        assert_eq!(
            validate(update(timer(-1), "Ninguno"), 1_000),
            Err("invalid_timer")
        );
        assert_eq!(
            validate(
                update(timer(1_000 + MAX_FUTURE_START_SECONDS + 1), "Ninguno"),
                1_000
            ),
            Err("invalid_timer")
        );
        assert!(
            validate(
                update(timer(1_000 + MAX_FUTURE_START_SECONDS), "Ninguno"),
                1_000
            )
            .is_ok()
        );
    }
}
