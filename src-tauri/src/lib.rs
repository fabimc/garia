use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;
use tauri::{Emitter, Manager};

use crate::engine::{Engine, EngineHost, StartOptions};

mod autostart_linux;
mod catch;
mod engine;
mod file_priorities;
mod ftp;
mod history;
mod logins;
mod omarchy_theme;
mod private_file;
mod schedule;

/// Tauri's window handle, as the engine's host. Events and the queue-finished
/// notice stay the shell's job.
#[derive(Clone)]
struct TauriHost(tauri::AppHandle);

impl EngineHost for TauriHost {
    fn emit<T: Serialize + Clone>(&self, event: &str, payload: &T) {
        let _ = self.0.emit(event, payload);
    }

    fn notify(&self, title: &str, body: &str) {
        use tauri_plugin_notification::NotificationExt;
        let _ = self
            .0
            .notification()
            .builder()
            .title(title)
            .body(body)
            .show();
    }
}

fn tauri_host(app: &tauri::AppHandle) -> TauriHost {
    TauriHost(app.clone())
}

#[tauri::command]
fn remote_info(engine: tauri::State<Engine>) -> engine::RemoteInfo {
    engine::remote_info(&engine.aria2, &engine.settings)
}

#[tauri::command]
fn schedule_state(engine: tauri::State<Engine>) -> schedule::ScheduleState {
    engine::schedule_state(&engine.settings, &engine.schedule)
}

#[tauri::command]
fn aria2_endpoint(engine: tauri::State<Engine>) -> String {
    engine::aria2_endpoint(&engine.aria2)
}

#[tauri::command]
fn download_history(engine: tauri::State<Engine>, rev: u64) -> history::Snapshot {
    engine::download_history(&engine.history, rev)
}

#[tauri::command]
fn get_settings(engine: tauri::State<Engine>) -> engine::Settings {
    engine::get_settings(&engine.settings)
}

#[tauri::command]
fn get_logins(engine: tauri::State<Engine>) -> Vec<logins::LoginView> {
    engine::get_logins(&engine.logins)
}

#[tauri::command]
fn get_file_priorities(engine: tauri::State<Engine>) -> file_priorities::PriorityMap {
    engine::get_file_priorities(&engine.file_priorities)
}

/// Everything the frontend asks of aria2 comes through here, which is what
/// makes this the right place for the scheduler to stand: a download queued
/// while the window is shut is added *already paused* rather than started and
/// stopped a moment later. `pause=true` at `addUri` is honoured — measured, not
/// assumed, and unlike `pause` sent to `changeGlobalOption`, which answers OK
/// and does nothing. It is an action rather than a stored option, so `getOption`
/// never reports it and nothing about it reaches the session file.
///
/// The gid is recorded as held on the way back out, because a download nobody
/// remembers pausing is a download nobody will start again.
#[tauri::command]
async fn aria2_rpc(
    engine: tauri::State<'_, Engine>,
    method: String,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let _permit = engine
        .aria2
        .calls
        .acquire()
        .await
        .map_err(|_| "aria2 is shutting down".to_string())?;
    let engine = engine.inner().clone();
    off_main(move || engine::aria2_call(&engine, &method, params)).await
}

async fn off_main<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| format!("the task did not finish: {e}"))?
}

#[tauri::command]
async fn set_download_start(
    app: tauri::AppHandle,
    gid: String,
    at: Option<i64>,
) -> Result<schedule::ScheduleState, String> {
    let engine = app.state::<Engine>().inner().clone();
    off_main(move || {
        engine::set_download_start_blocking(
            &engine.aria2,
            &engine.settings,
            &engine.schedule,
            gid,
            at,
        )
    })
    .await
}

#[tauri::command]
async fn set_queue_stopped(
    app: tauri::AppHandle,
    stopped: bool,
) -> Result<schedule::ScheduleState, String> {
    let engine = app.state::<Engine>().inner().clone();
    let sink = tauri_host(&app);
    off_main(move || engine::set_queue_stopped_blocking(&engine, &sink, stopped)).await
}

#[tauri::command]
async fn save_settings(
    app: tauri::AppHandle,
    settings: engine::Settings,
) -> Result<engine::Settings, String> {
    let engine = app.state::<Engine>().inner().clone();
    let sink = tauri_host(&app);
    off_main(move || engine::save_settings_blocking(&engine, &sink, settings)).await
}

#[tauri::command]
async fn save_login(
    app: tauri::AppHandle,
    host: String,
    username: String,
    password: Option<String>,
    headers: Vec<String>,
) -> Result<Vec<logins::LoginView>, String> {
    off_main(move || {
        let engine = app.state::<Engine>().inner().clone();
        let sink = tauri_host(&app);
        engine::save_login_blocking(&engine, &sink, host, username, password, headers)
    })
    .await
}

#[tauri::command]
async fn delete_login(
    app: tauri::AppHandle,
    host: String,
) -> Result<Vec<logins::LoginView>, String> {
    off_main(move || {
        let engine = app.state::<Engine>().inner().clone();
        let sink = tauri_host(&app);
        engine::delete_login_blocking(&engine, &sink, host)
    })
    .await
}

#[tauri::command]
async fn ftp_list(app: tauri::AppHandle, url: String) -> Result<ftp::FtpListing, String> {
    let engine = app.state::<Engine>().inner().clone();
    off_main(move || engine::ftp_list_blocking(&engine.logins, url)).await
}

#[tauri::command]
async fn trash_files(paths: Vec<String>) -> Result<(), String> {
    off_main(move || engine::trash_files_blocking(paths)).await
}

#[tauri::command]
async fn video_tools(app: tauri::AppHandle) -> Result<engine::VideoTools, String> {
    let engine = app.state::<Engine>().inner().clone();
    off_main(move || Ok(engine::video_tools_blocking(&engine.video))).await
}

#[tauri::command]
async fn sidecar_tools(app: tauri::AppHandle) -> Result<Vec<engine::SidecarTool>, String> {
    let engine = app.state::<Engine>().inner().clone();
    off_main(move || Ok(engine::sidecar_tools_blocking(&engine.video, &engine.aria2))).await
}

#[tauri::command]
async fn video_probe(app: tauri::AppHandle, url: String) -> Result<engine::Probe, String> {
    let engine = app.state::<Engine>().inner().clone();
    off_main(move || engine::video_probe_blocking(&engine.video, &engine.settings, url)).await
}

/// The Add dialog closed: whatever yt-dlp is reading for it can stop.
#[tauri::command]
fn cancel_video_probes() {
    engine::cancel_video_probes();
}

#[tauri::command]
async fn mux_video(
    app: tauri::AppHandle,
    video_path: String,
    audio_path: String,
    out_path: String,
) -> Result<String, String> {
    let sink = tauri_host(&app);
    off_main(move || engine::mux_video_blocking(&sink, video_path, audio_path, out_path)).await
}

#[tauri::command]
async fn preview_state(path: String, ready_bytes: u64) -> Result<engine::PreviewState, String> {
    off_main(move || Ok(engine::preview_state_blocking(path, ready_bytes))).await
}

#[tauri::command]
fn cancel_queue_drain(engine: tauri::State<Engine>) {
    engine.cancel_drain();
}

#[tauri::command]
async fn save_file_priorities(
    app: tauri::AppHandle,
    priorities: file_priorities::PriorityMap,
) -> Result<(), String> {
    off_main(move || {
        let engine = app.state::<Engine>();
        engine::save_file_priorities(&engine.file_priorities, priorities)
    })
    .await
}

/// The number of active downloads appears in the tray tooltip.
#[tauri::command]
fn set_status_item(app: tauri::AppHandle, active: u32) -> Result<(), String> {
    let Some(tray) = app.tray_by_id("status") else {
        return Ok(());
    };
    let tip = if active == 0 {
        "Garia".to_string()
    } else if active == 1 {
        "Garia — 1 downloading".to_string()
    } else {
        format!("Garia — {active} downloading")
    };
    tray.set_tooltip(Some(&tip))
        .map_err(|e| format!("could not set the tray tooltip: {e}"))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateInfo {
    version: String,
    notes: String,
    current_version: String,
}

#[tauri::command]
fn updates_itself() -> bool {
    std::env::current_exe().is_ok_and(|exe| {
        engine::runs_from_appimage(
            std::env::var_os("APPIMAGE").as_deref(),
            std::env::var_os("APPDIR").as_deref(),
            &exe,
        )
    })
}

/// What GitHub last published, if it is newer than this build. None is
/// "you already have it" — a missing latest.json is an error, not that.
#[tauri::command]
async fn check_for_update(app: tauri::AppHandle) -> Result<Option<UpdateInfo>, String> {
    if !updates_itself() {
        return Err("this copy was installed as a package".into());
    }
    use tauri_plugin_updater::UpdaterExt;
    let updater = app.updater().map_err(|e| e.to_string())?;
    match updater.check().await {
        Ok(Some(update)) => Ok(Some(UpdateInfo {
            version: update.version,
            notes: update.body.unwrap_or_default(),
            current_version: app.package_info().version.to_string(),
        })),
        Ok(None) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Download the update that check_for_update found and relaunch into it.
#[tauri::command]
async fn install_update(app: tauri::AppHandle) -> Result<(), String> {
    if !updates_itself() {
        return Err("this copy was installed as a package".into());
    }
    use tauri_plugin_updater::UpdaterExt;
    let updater = app.updater().map_err(|e| e.to_string())?;
    let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
        return Err("no update available".into());
    };
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| e.to_string())?;
    app.restart();
    #[allow(unreachable_code)]
    Ok(())
}

/// Checkmarks on View → Columns and Show Sidebar. The frontend owns the
/// preference (localStorage, like the sidebar collapse); this is only so the
/// menu can be told when that changes.
struct ViewMenu {
    items: Mutex<Vec<tauri::menu::CheckMenuItem<tauri::Wry>>>,
}

#[tauri::command]
fn sync_view_menu(state: tauri::State<ViewMenu>, sidebar: bool, columns: Vec<String>) {
    let Ok(items) = state.items.lock() else {
        return;
    };
    for item in items.iter() {
        let id = item.id().as_ref();
        let checked = if id == "show-sidebar" {
            sidebar
        } else if let Some(col) = id.strip_prefix("col-") {
            columns.iter().any(|c| c == col)
        } else {
            continue;
        };
        let _ = item.set_checked(checked);
    }
}

/// URLs that arrived before the frontend was listening. The live `catch-url`
/// event covers everything after that; this is the ones that beat it.
struct CatchQueue {
    pending: Mutex<Vec<catch::CatchEvent>>,
}

/// The queue is drained once, at startup, so everything caught afterwards
/// would pile up forever if it weren't capped. Keeping the newest few is the
/// right end to keep: a reload should show what just arrived, not an hour of
/// stale clipboard offers.
const MAX_PENDING_CATCHES: usize = 8;

#[tauri::command]
fn take_pending_catch(state: tauri::State<CatchQueue>) -> Vec<catch::CatchEvent> {
    state
        .pending
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default()
}

/// `.torrent` files the system opened before the list was listening — double-click
/// or Open With. Same shape as the URL catch queue.
struct TorrentQueue {
    pending: Mutex<Vec<String>>,
}

#[tauri::command]
fn take_pending_torrents(state: tauri::State<TorrentQueue>) -> Vec<String> {
    state
        .pending
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default()
}

/// The torrent bytes as aria2 wants them. The frontend already knows how to
/// add one (folder, seed rules, in-order); this is just the file, checked so
/// a path that is not a torrent never becomes an RPC payload.
#[tauri::command]
async fn read_torrent(path: String) -> Result<String, String> {
    off_main(move || engine::read_torrent_blocking(Path::new(&path))).await
}

/// Settings reflects changes made to the XDG autostart entry outside Garia too.
#[tauri::command]
fn autostart_enabled() -> Result<bool, String> {
    autostart_linux::is_enabled(dirs::home_dir().as_deref()).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_autostart(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    let executable = match app.env().appimage {
        Some(appimage) => std::path::PathBuf::from(appimage),
        None => std::env::current_exe().map_err(|e| e.to_string())?,
    };
    autostart_linux::set_enabled(enabled, &executable, dirs::home_dir().as_deref())
        .map_err(|e| e.to_string())
}

/// The notification plugin always reports permission as granted on Linux, so
/// Settings asks the session bus whether a notification daemon is running.
#[tauri::command]
async fn check_notification_service() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(notify_rust::get_server_information)
        .await
        .map_err(|e| e.to_string())?
        .map(|_| ())
        .map_err(|e| {
            format!("The desktop notification service is unavailable. Check your notification daemon and session bus: {e}")
        })
}

pub(crate) fn bring_to_front(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Settings is its own window so a pairing QR can stay up while the list is
/// visible, and so the form can stop being a modal that grew a field at a time.
/// Hide-on-close matches the main window: the webview stays warm for the next
/// Ctrl+,. Creating it here rather than in tauri.conf.json keeps launch as one
/// window.
fn show_settings(app: &tauri::AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        return Ok(());
    }

    let builder = tauri::WebviewWindowBuilder::new(
        app,
        "settings",
        tauri::WebviewUrl::App("settings.html".into()),
    )
    .title("Settings")
    .inner_size(780.0, 600.0)
    .min_inner_size(680.0, 480.0)
    .resizable(true)
    .accept_first_mouse(true);

    builder
        .build()
        .map_err(|e| format!("Could not open Settings: {e}"))?;
    Ok(())
}

#[tauri::command]
fn open_settings_window(app: tauri::AppHandle) -> Result<(), String> {
    show_settings(&app)
}

/// Folder Chromium / Firefox load as an unpacked extension. A release build
/// ships it inside the bundle; `tauri dev` falls back to the copy next to the crate.
#[tauri::command]
async fn browser_extension_dir(app: tauri::AppHandle) -> Result<String, String> {
    off_main(move || browser_extension_dir_blocking(&app)).await
}

fn browser_extension_dir_blocking(app: &tauri::AppHandle) -> Result<String, String> {
    let mut candidates = Vec::new();
    if let Ok(resources) = app.path().resource_dir() {
        candidates.push(resources.join("garia"));
        candidates.push(resources.join("extensions/garia"));
        // Tauri bundles the `../extensions/garia` resource under `_up_`.
        candidates.push(resources.join("_up_/extensions/garia"));
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../extensions/garia"));

    for path in candidates {
        if path.join("manifest.json").is_file() {
            let shown = path.canonicalize().unwrap_or(path).display().to_string();
            // Open the folder itself — Load unpacked wants this directory,
            // not its parent with the folder selected. If it does not open,
            // Settings still shows where it is.
            if let Err(e) = open_with_system(app, shown.clone()) {
                eprintln!("[garia] {e}");
            }
            return Ok(shown);
        }
    }
    Err("The browser extension is not in this build.".into())
}

fn dispatch_torrent(app: &tauri::AppHandle, path: PathBuf) {
    let event = path.display().to_string();
    if let Some(queue) = app.try_state::<TorrentQueue>() {
        if let Ok(mut pending) = queue.pending.lock() {
            pending.push(event.clone());
            let overflow = pending.len().saturating_sub(MAX_PENDING_CATCHES);
            pending.drain(..overflow);
        }
    }
    let _ = app.emit("open-torrent", &event);
    bring_to_front(app);
}

pub(crate) fn dispatch_catch(app: &tauri::AppHandle, url: String, source: &str) {
    dispatch_catch_event(
        app,
        catch::CatchEvent {
            url,
            source: source.to_string(),
            name: None,
            referrer: None,
            confirm: false,
            urls: Vec::new(),
        },
    );
}

fn dispatch_catch_event(app: &tauri::AppHandle, event: catch::CatchEvent) {
    if let Some(queue) = app.try_state::<CatchQueue>() {
        if let Ok(mut pending) = queue.pending.lock() {
            pending.push(event.clone());
            let overflow = pending.len().saturating_sub(MAX_PENDING_CATCHES);
            pending.drain(..overflow);
        }
    }
    let _ = app.emit("catch-url", &event);
    // A multi-URL clipboard dump opens the batch review; bring the window
    // forward the same way an extension batch does.
    if event.source == "scheme" || event.source == "extension" || event.urls.len() > 1 {
        bring_to_front(app);
    }
}

/// The last thing garia itself put on the clipboard. The watcher is looking
/// for a file URL the user copied somewhere else — a URL copied out of garia's
/// own detail panel is not news, and offering it straight back would be a loop.
#[derive(Default)]
struct OwnCopy(Mutex<Option<String>>);

/// The detail panel's Copy buttons. This goes through Rust rather than
/// `navigator.clipboard` because the webview's clipboard needs a permission
/// the app has no reason to depend on, and arboard is already here for the
/// watcher on the other side of the same clipboard.
#[tauri::command]
fn copy_text(state: tauri::State<OwnCopy>, text: String) -> Result<(), String> {
    // Written down before the write, so the watcher can never see it first.
    if let Ok(mut own) = state.0.lock() {
        *own = Some(text.clone());
    }
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_text(text))
        .map_err(|e| format!("could not write to the clipboard: {e}"))
}

/// The first clipboard read is whatever was already copied, not news: without
/// this, launching garia would offer a file URL the user copied hours ago.
fn spawn_clipboard_watch(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let mut clipboard = match arboard::Clipboard::new() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[garia] No clipboard access: {e}");
                return;
            }
        };
        let mut last: Option<String> = None;
        let mut primed = false;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(800));
            let (watch_files, watch_pages, clipboard_exts) = app
                .try_state::<Engine>()
                .map(|engine| engine.clipboard_watch())
                .unwrap_or((true, false, String::new()));
            if !watch_files && !watch_pages {
                primed = false;
                last = None;
                continue;
            }
            let Ok(text) = clipboard.get_text() else {
                continue;
            };
            if !primed {
                last = Some(text);
                primed = true;
                continue;
            }
            if last.as_deref() == Some(text.as_str()) {
                continue;
            }
            last = Some(text.clone());
            // Copying a download's own source URL out of garia must not come
            // back as an offer to download it again.
            let ours = app
                .try_state::<OwnCopy>()
                .and_then(|own| {
                    own.0
                        .lock()
                        .ok()
                        .map(|g| g.as_deref() == Some(text.as_str()))
                })
                .unwrap_or(false);
            if ours {
                continue;
            }
            if watch_files {
                let files =
                    catch::filter_clipboard_urls(catch::file_urls_in(&text), &clipboard_exts);
                if files.len() > 1 {
                    // A dump of several file links is a LinkGrabber-style
                    // review, not a one-URL banner offer.
                    dispatch_catch_event(
                        &app,
                        catch::CatchEvent {
                            url: files[0].clone(),
                            source: "clipboard".into(),
                            name: None,
                            referrer: None,
                            confirm: false,
                            urls: files,
                        },
                    );
                    continue;
                }
                if let Some(url) = files.into_iter().next() {
                    dispatch_catch(&app, url, "clipboard");
                    continue;
                }
            }
            if watch_pages {
                if let Some(url) = catch::page_url_in(&text) {
                    dispatch_catch(&app, url, "clipboard");
                }
            }
        }
    });
}

/// Hands the partial file to whatever the machine opens that kind with. The
/// panel has already asked whether it is worth opening; this only refuses the
/// case that would open a file manager on nothing.
#[tauri::command]
fn preview_file(app: tauri::AppHandle, path: String) -> Result<(), String> {
    if !Path::new(&path).is_file() {
        return Err(format!("{path} is not there any more"));
    }
    open_with_system(&app, path)
}

/// Hands a path the caller has already checked to the desktop's default
/// handler. Rust-side, so it is not bound by the webview's opener scope.
fn open_with_system(app: &tauri::AppHandle, path: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_path(path.clone(), None::<&str>)
        .map_err(|e| format!("could not open {path}: {e}"))
}

/// Only an absolute path to a directory that exists: a relative one would
/// resolve against Garia's working directory, not anything the user chose.
fn ensure_folder(path: &Path) -> Result<(), String> {
    if path.is_absolute() && path.is_dir() {
        Ok(())
    } else {
        Err(format!("{} is not an existing folder", path.display()))
    }
}

/// Open Download Folder and Show Folder. The webview's `opener:default`
/// grants reveal, not `openPath`, so folders go through here instead.
#[tauri::command]
fn open_folder(app: tauri::AppHandle, path: String) -> Result<(), String> {
    ensure_folder(Path::new(&path))?;
    open_with_system(&app, path)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();

    // The desktop starts a new process for every link or file the
    // desktop opens. This hands it to the running instance instead — links
    // through the deep-link plugin, `.torrent` paths here — and has to be
    // the first plugin, before the second process starts anything of its own.
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
        for arg in argv.iter().skip(1) {
            if let Some(path) = catch::torrent_path(arg) {
                dispatch_torrent(app, path);
            }
        }
        bring_to_front(app);
    }));

    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_deep_link::init())
        // Size and place, not visibility: hide-on-close would otherwise come
        // back as a launch with no window.
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::SIZE
                        | tauri_plugin_window_state::StateFlags::POSITION
                        | tauri_plugin_window_state::StateFlags::MAXIMIZED
                        | tauri_plugin_window_state::StateFlags::FULLSCREEN,
                )
                .build(),
        )
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            aria2_rpc,
            aria2_endpoint,
            trash_files,
            get_settings,
            save_settings,
            download_history,
            get_logins,
            save_login,
            delete_login,
            get_file_priorities,
            save_file_priorities,
            take_pending_catch,
            take_pending_torrents,
            read_torrent,
            copy_text,
            video_tools,
            sidecar_tools,
            video_probe,
            cancel_video_probes,
            ftp_list,
            mux_video,
            preview_state,
            preview_file,
            open_folder,
            remote_info,
            schedule_state,
            set_download_start,
            set_queue_stopped,
            cancel_queue_drain,
            autostart_enabled,
            set_autostart,
            check_notification_service,
            open_settings_window,
            sync_view_menu,
            browser_extension_dir,
            omarchy_theme::omarchy_theme,
            omarchy_theme::color_menus,
            updates_itself,
            check_for_update,
            install_update,
            set_status_item
        ])
        .setup(|app| {
            // Before aria2 exists, so there is never one to leave behind.
            let quit = app.handle().clone();
            engine::listen_quit_signals(move || quit.exit(0));
            omarchy_theme::watch(app.handle().clone());
            // Linux windows start hidden so --garia-background can stay
            // tray-only; show interactive launches immediately so cold start
            // does not look like a failed launch while aria2 boots.
            let linux_background = std::env::args().any(|arg| arg == "--garia-background");
            if !linux_background {
                match app.get_webview_window("main") {
                    Some(window) => {
                        if let Err(e) = window.show() {
                            eprintln!("[garia] Could not show the main window: {e}");
                        }
                    }
                    None => eprintln!("[garia] Main window was unavailable during startup"),
                }
            }
            // Entries written before --garia-background existed gain the
            // flag. Only the flag: the Exec path stays whatever the user
            // enabled, so a test or dev run never takes over their login.
            if let Err(e) = autostart_linux::add_background_flag(dirs::home_dir().as_deref()) {
                eprintln!("[garia] Could not update autostart entry: {e}");
            }

            let dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("garia"));
            // The bundled zipapp. Missing it is not fatal — it is the second
            // choice anyway, and a machine with its own yt-dlp never looks.
            let zipapp = app
                .path()
                .resolve("resources/yt-dlp", tauri::path::BaseDirectory::Resource)
                .ok()
                .filter(|p| p.is_file());
            let engine = Engine::start(StartOptions {
                data_dir: dir,
                ytdlp_zipapp: zipapp,
            });
            app.manage(engine);
            app.manage(CatchQueue {
                pending: Mutex::new(Vec::new()),
            });
            app.manage(TorrentQueue {
                pending: Mutex::new(Vec::new()),
            });
            app.manage(OwnCopy::default());

            // `garia://add?url=…` from a bookmarklet, and `magnet:` from the
            // browser. A cold launch is `get_current` below; `.torrent` files
            // arrive as arguments from the single-instance plugin.
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                let handle = app.handle().clone();
                app.deep_link().on_open_url(move |event| {
                    for link in event.urls() {
                        ingest_deep_link(&handle, link.as_str());
                    }
                });
                if let Ok(Some(urls)) = app.deep_link().get_current() {
                    let handle = app.handle().clone();
                    for link in urls {
                        ingest_deep_link(&handle, link.as_str());
                    }
                }
            }
            for arg in std::env::args().skip(1) {
                if let Some(path) = catch::torrent_path(&arg) {
                    dispatch_torrent(app.handle(), path);
                }
            }

            match install_menu(app) {
                Ok(items) => {
                    app.manage(ViewMenu {
                        items: Mutex::new(items),
                    });
                }
                Err(e) => eprintln!("[garia] Could not install the menu: {e}"),
            }
            if let Err(e) = install_status_item(app) {
                eprintln!("[garia] Could not install the tray icon: {e}");
            }
            app.on_menu_event(|app, event| match event.id().as_ref() {
                "show-window" => bring_to_front(app),
                "quit" => app.exit(0),
                "settings" => {
                    if let Err(e) = show_settings(app) {
                        eprintln!("[garia] Could not open Settings: {e}");
                    }
                }
                "new-download" | "open-torrent" | "import-links" | "find" | "pause-all"
                | "resume-all" | "stop-queue" | "start-queue" | "retry-failed"
                | "clear-completed" | "open-folder" | "check-updates" | "licenses" | "help"
                | "show-sidebar" => {
                    bring_to_front(app);
                    let _ = app.emit("menu", event.id().as_ref());
                }
                "col-size" | "col-speed" | "col-eta" | "col-connections" | "col-source"
                | "col-category" => {
                    let _ = app.emit("menu", event.id().as_ref());
                }
                _ => {}
            });

            spawn_clipboard_watch(app.handle().clone());
            // Started last and running from this moment: aria2 was spawned a
            // few lines up and is already working through the session file.
            // Closing the window no longer stops it — only Quit does — so a
            // schedule that opens at 2am has a process to talk to.
            if let Some(engine) = app.try_state::<Engine>() {
                engine.spawn_watches(tauri_host(app.handle()));
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Close hides the window. Downloads keep going; the tray is how
            // you come back. Quit is the exit.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| match event {
            tauri::RunEvent::Exit => {
                if let Some(engine) = app.try_state::<Engine>() {
                    engine.shutdown();
                }
            }
            _ => {}
        });
}

fn ingest_deep_link(app: &tauri::AppHandle, link: &str) {
    if let Some(mut event) = catch::catch_from_garia_link(link) {
        // A long "download all links" list will not fit in the scheme, so
        // the extension writes it to the clipboard and sends batch=1.
        if event.url.is_empty() {
            let text = clipboard_text().unwrap_or_default();
            let urls = catch::urls_in(&text);
            if urls.is_empty() {
                return;
            }
            if let Some(own) = app.try_state::<OwnCopy>() {
                if let Ok(mut guard) = own.0.lock() {
                    *guard = Some(text);
                }
            }
            event.url = urls[0].clone();
            event.urls = if urls.len() > 1 { urls } else { Vec::new() };
            event.source = "extension".into();
            event.confirm = true;
        }
        dispatch_catch_event(app, event);
    } else if let Some(url) = catch::magnet_url(link) {
        dispatch_catch(app, url, "scheme");
    }
}

fn clipboard_text() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

/// The application, File, Edit, Window, and Help menus and their shortcuts.
fn install_menu(app: &tauri::App) -> tauri::Result<Vec<tauri::menu::CheckMenuItem<tauri::Wry>>> {
    use tauri::menu::{AboutMetadata, CheckMenuItem, MenuBuilder, MenuItemBuilder, SubmenuBuilder};

    let settings = MenuItemBuilder::with_id("settings", "Settings…")
        .accelerator("CmdOrCtrl+,")
        .build(app)?;
    let new_download = MenuItemBuilder::with_id("new-download", "New Download")
        .accelerator("CmdOrCtrl+N")
        .build(app)?;
    let open_torrent = MenuItemBuilder::with_id("open-torrent", "Open Torrent…")
        .accelerator("CmdOrCtrl+O")
        .build(app)?;
    let import_links = MenuItemBuilder::with_id("import-links", "Import Link List…").build(app)?;
    let open_folder = MenuItemBuilder::with_id("open-folder", "Open Download Folder").build(app)?;
    let find = MenuItemBuilder::with_id("find", "Find")
        .accelerator("CmdOrCtrl+F")
        .build(app)?;
    let pause_all = MenuItemBuilder::with_id("pause-all", "Pause All").build(app)?;
    let resume_all = MenuItemBuilder::with_id("resume-all", "Resume All").build(app)?;
    let stop_queue = MenuItemBuilder::with_id("stop-queue", "Stop Queue").build(app)?;
    let start_queue = MenuItemBuilder::with_id("start-queue", "Start Queue").build(app)?;
    let retry_failed = MenuItemBuilder::with_id("retry-failed", "Retry Failed").build(app)?;
    let clear_completed =
        MenuItemBuilder::with_id("clear-completed", "Clear Completed").build(app)?;

    let check_updates =
        MenuItemBuilder::with_id("check-updates", "Check for Updates…").build(app)?;
    let garia_help = MenuItemBuilder::with_id("help", "Garia Help")
        .accelerator("CmdOrCtrl+?")
        .build(app)?;
    let licenses = MenuItemBuilder::with_id("licenses", "Licenses…").build(app)?;

    let about = AboutMetadata {
        name: Some("Garia".into()),
        version: Some(app.package_info().version.to_string()),
        copyright: Some("A download manager.".into()),
        website: Some("https://github.com/fabimc/garia".into()),
        website_label: Some("Source and issue tracker".into()),
        credits: Some(
            "Downloads run on a bundled aria2 (GPL-2.0-or-later).\n\
             Video pages are read by yt-dlp (Unlicense).\n\
             Video merges use ffmpeg, licensed under LGPL-2.1 — \
             muxers only, no GPL parts.\n\
             The window is Tauri (MIT or Apache-2.0).\n\
             Help → Licenses lists where the source is."
                .into(),
        ),
        icon: app.default_window_icon().cloned(),
        ..Default::default()
    };

    // A custom item, not the predefined `.quit()`: muda leaves the predefined
    // Quit unsupported on GTK, so on Linux it rendered greyed out with no
    // Ctrl+Q. This one goes through the same "quit" arm as the tray, and
    // RunEvent::Exit stops aria2c on the way out.
    let quit = MenuItemBuilder::with_id("quit", "Quit")
        .accelerator("CmdOrCtrl+Q")
        .build(app)?;

    let app_menu = SubmenuBuilder::new(app, "Garia")
        .about(Some(about))
        .item(&check_updates)
        .separator()
        .item(&settings)
        .separator()
        .item(&quit)
        .build()?;

    let file_menu = SubmenuBuilder::new(app, "File")
        .item(&new_download)
        .item(&open_torrent)
        .item(&import_links)
        .separator()
        .item(&open_folder)
        .separator()
        .close_window()
        .build()?;

    let edit_menu = SubmenuBuilder::new(app, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .separator()
        .item(&find)
        .build()?;

    let show_sidebar = CheckMenuItem::with_id(
        app,
        "show-sidebar",
        "Show Sidebar",
        true,
        true,
        None::<&str>,
    )?;
    let col_size = CheckMenuItem::with_id(app, "col-size", "Size", true, true, None::<&str>)?;
    let col_speed = CheckMenuItem::with_id(app, "col-speed", "Speed", true, true, None::<&str>)?;
    let col_eta = CheckMenuItem::with_id(app, "col-eta", "Time left", true, true, None::<&str>)?;
    let col_connections =
        CheckMenuItem::with_id(app, "col-connections", "Sockets", true, false, None::<&str>)?;
    let col_source =
        CheckMenuItem::with_id(app, "col-source", "Source", true, false, None::<&str>)?;
    let col_category =
        CheckMenuItem::with_id(app, "col-category", "Category", true, false, None::<&str>)?;
    let columns_menu = SubmenuBuilder::new(app, "Columns")
        .item(&col_size)
        .item(&col_speed)
        .item(&col_eta)
        .separator()
        .item(&col_connections)
        .item(&col_source)
        .item(&col_category)
        .build()?;
    let view_menu = SubmenuBuilder::new(app, "View")
        .item(&show_sidebar)
        .separator()
        .item(&columns_menu)
        .build()?;

    let download_menu = SubmenuBuilder::new(app, "Download")
        .item(&pause_all)
        .item(&resume_all)
        .separator()
        .item(&stop_queue)
        .item(&start_queue)
        .separator()
        .item(&retry_failed)
        .item(&clear_completed)
        .build()?;

    let window_menu = SubmenuBuilder::new(app, "Window")
        .minimize()
        .maximize()
        .separator()
        .fullscreen()
        .close_window()
        .build()?;

    let help_menu = SubmenuBuilder::with_id(app, tauri::menu::HELP_SUBMENU_ID, "Help")
        .item(&garia_help)
        .separator()
        .item(&licenses)
        .build()?;

    let menu = MenuBuilder::new(app)
        .item(&app_menu)
        .item(&file_menu)
        .item(&edit_menu)
        .item(&view_menu)
        .item(&download_menu)
        .item(&window_menu)
        .item(&help_menu)
        .build()?;

    app.set_menu(menu)?;
    Ok(vec![
        show_sidebar,
        col_size,
        col_speed,
        col_eta,
        col_connections,
        col_source,
        col_category,
    ])
}

/// A face while the window is hidden: click the tray for New Download,
/// Pause All, and Show Garia.
fn install_status_item(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{MenuBuilder, MenuItemBuilder};
    use tauri::tray::TrayIconBuilder;

    let new_download = MenuItemBuilder::with_id("new-download", "New Download").build(app)?;
    let pause_all = MenuItemBuilder::with_id("pause-all", "Pause All").build(app)?;
    let resume_all = MenuItemBuilder::with_id("resume-all", "Resume All").build(app)?;
    let stop_queue = MenuItemBuilder::with_id("stop-queue", "Stop Queue").build(app)?;
    let start_queue = MenuItemBuilder::with_id("start-queue", "Start Queue").build(app)?;
    let retry_failed = MenuItemBuilder::with_id("retry-failed", "Retry Failed").build(app)?;
    let clear_completed =
        MenuItemBuilder::with_id("clear-completed", "Clear Completed").build(app)?;
    let open_folder = MenuItemBuilder::with_id("open-folder", "Open Download Folder").build(app)?;
    let show = MenuItemBuilder::with_id("show-window", "Show Garia").build(app)?;
    let quit = MenuItemBuilder::with_id("quit", "Quit").build(app)?;

    let menu = MenuBuilder::new(app)
        .item(&new_download)
        .separator()
        .item(&pause_all)
        .item(&resume_all)
        .separator()
        .item(&stop_queue)
        .item(&start_queue)
        .separator()
        .item(&retry_failed)
        .item(&clear_completed)
        .separator()
        .item(&open_folder)
        .separator()
        .item(&show)
        .separator()
        .item(&quit)
        .build()?;

    let icon = tauri::include_image!("icons/32x32.png");
    let tray = TrayIconBuilder::with_id("status")
        .menu(&menu)
        .tooltip("Garia")
        .icon(icon);
    tray.build(app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_opening_requires_an_existing_directory() {
        let file = std::env::current_exe().unwrap();
        assert!(ensure_folder(&std::env::temp_dir()).is_ok());
        assert!(ensure_folder(&file).is_err());
        assert!(ensure_folder(&file.join("missing")).is_err());
        assert!(ensure_folder(Path::new(".")).is_err());
        assert!(ensure_folder(Path::new("")).is_err());
    }
}
