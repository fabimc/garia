use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager};

mod autostart_linux;
mod catch;
mod file_priorities;
mod ftp;
mod history;
mod logins;
mod omarchy_theme;
mod private_file;
mod schedule;

/// The aria2c child process plus the RPC secret it was started with. The
/// paths are here because they are launch-time inputs and nothing else: aria2
/// reads a netrc, a cookie jar, and a proxy once, when it starts, so changing
/// any of them is a restart — and a restart has to be able to rebuild the
/// same command line.
///
/// The secret is behind a lock because turning remote control on or off
/// replaces it: an unlisted, per-launch token is right for a socket only this
/// machine can reach, and wrong for one a phone has to be paired with.
struct Aria2 {
    child: Mutex<Option<Child>>,
    secret: Mutex<String>,
    port: u16,
    pid_file: PathBuf,
    session: PathBuf,
    netrc: PathBuf,
    /// Where the token lives while remote control is on. Deleted when it is
    /// turned off, which is what makes turning it off an un-pairing rather
    /// than a closed door.
    remote_secret: PathBuf,
    /// How many of the frontend's calls may be in flight at once. Launch asks
    /// `getOption` once per download, and a long list would otherwise be a
    /// thread and a socket for every row, all at the same moment.
    calls: tokio::sync::Semaphore,
    /// Held for reading by every frontend call and for writing by a restart,
    /// so a poll that lands while aria2 is down waits for it to come back
    /// instead of reporting it unreachable.
    restarting: RwLock<()>,
}

/// Frontend calls to aria2 allowed in flight at once.
const RPC_CONCURRENCY: usize = 6;

impl Aria2 {
    /// Every caller wants an owned copy for the length of one request, and
    /// none of them should be holding the lock across a network call.
    fn secret(&self) -> String {
        self.secret
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    }
}

/// A cap nobody can find is a cap nobody uses. FDM frames the one number as
/// three modes instead, switchable without opening a dialog — so garia keeps
/// the number in Settings and the choice between them in the status bar.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
enum TrafficMode {
    Full,
    Medium,
    Light,
}

/// What to do when the last download that still has work finishes: sleep,
/// shut down, or do nothing.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
enum DoneAction {
    #[default]
    None,
    Sleep,
    Shutdown,
}

/// What Medium and Light mean before the user says otherwise: enough for a
/// video to keep up, and slow enough to disappear behind a call.
const DEFAULT_MEDIUM_LIMIT: u64 = 2 * 1024 * 1024;
const DEFAULT_LIGHT_LIMIT: u64 = 512 * 1024;
/// Below a kilobyte a second a download is stopped, not limited.
const MIN_LIMIT: u64 = 1024;

/// aria2's conventional port, and what every aria2 client on a phone offers
/// first. Named because remote control cares which one was actually taken.
const DEFAULT_RPC_PORT: u16 = 6800;

/// A folder new downloads can land in. The four built-in kinds — Video,
/// Music, Documents, Archives — are the default list; the user can rename
/// them, add a site-specific one, or delete them all.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
struct Category {
    id: String,
    name: String,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    folder: String,
    /// Optional host. When set, only URLs from that site take this folder,
    /// and they take it before a type-only category would.
    #[serde(default)]
    host: String,
}

impl Default for Category {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            extensions: Vec::new(),
            folder: String::new(),
            host: String::new(),
        }
    }
}

/// What the user gets to decide. Kept here rather than read back out of aria2
/// because these have to survive a restart, and aria2 forgets everything that
/// isn't an unfinished download.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    download_dir: String,
    max_concurrent_downloads: u32,
    /// Which of the three modes is in force. `None` is a settings file written
    /// before the modes existed; the bare cap it holds becomes Medium. The
    /// field says so itself, because the struct's own default names a mode.
    #[serde(default = "no_mode")]
    traffic_mode: Option<TrafficMode>,
    /// Bytes per second the two capped modes stand for. The numbers are the
    /// user's; only the switching between them is fixed.
    medium_limit: u64,
    light_limit: u64,
    /// Bytes per second across every download — derived from the mode, not set
    /// on its own. 0 is aria2's own "no limit", which is what Full is.
    max_overall_download_limit: u64,
    /// Seed a finished torrent until this share ratio. aria2's own default is
    /// 1.0 — give back what you took; 0.0 means seed until told to stop.
    seed_ratio: f64,
    /// …or for this many minutes, whichever comes first. 0 is no time limit,
    /// and the option is left off entirely rather than sent as a zero, which
    /// aria2 reads as "do not seed at all".
    seed_time_minutes: u32,
    /// Route each download into a subfolder named after its kind. Off by
    /// default: where a file lands is the user's expectation to change, not
    /// ours. The routing itself lives in the frontend, which names the folder
    /// per download at add time — nothing here moves a file.
    smart_folders: bool,
    /// The folders that switch uses. Empty plus the switch on is the four
    /// built-in kinds; a list the user has edited is stored as they left it.
    #[serde(default)]
    categories: Vec<Category>,
    /// Say so when a download finishes. On by default: the whole point of a
    /// download manager is not having to watch it.
    notify_on_complete: bool,
    /// Watch the clipboard for a copied file URL and offer to take it. On by
    /// default: catching a download that started in the browser is why the
    /// app stays open. Off if the offer gets in the way.
    catch_clipboard: bool,
    /// Also offer copied http(s) pages (video sites) for the quality picker.
    /// Off by default — file links are enough for most people.
    #[serde(default)]
    catch_page_clipboard: bool,
    /// Ask for a name, a folder, and start-vs-queue when the browser
    /// extension sends a file. On by default — a click in the browser is
    /// not the same as choosing the bookmarklet, and the sheet is where those
    /// three get decided. The bookmarklet and a video page skip it.
    #[serde(default = "default_true")]
    confirm_capture: bool,
    /// Skip the confirm sheet and the clipboard offer banner — uGet's quiet
    /// mode. Off by default so a copied link is still an offer, not an order.
    #[serde(default)]
    quiet_mode: bool,
    /// Optional category id quiet captures land in, even when smart folders
    /// are off. Empty means the normal download folder / matching rules.
    #[serde(default)]
    quiet_category_id: String,
    /// Optional comma-separated file extensions the clipboard watcher cares
    /// about. Empty means every known file type. Magnets always pass.
    #[serde(default)]
    clipboard_extensions: String,
    /// Ask aria2 for the lowest-numbered piece it can take next, so the file
    /// fills from the front and can be played before it is finished. Off by
    /// default, because it is a real trade: the default selector picks pieces
    /// to keep connections alive, and in-order arrival gives some of that up.
    /// Nothing here reads it — it goes on each download as it is added, since
    /// aria2 will not change a piece selector on a download it is working.
    in_order: bool,
    /// A Netscape cookies.txt exported from the browser, read by aria2 at
    /// launch and matched to hosts by aria2 itself. A path, not a copy: the
    /// jar stays the browser's file, and garia holds nothing from it. Empty
    /// means no jar, which is the default.
    cookie_file: String,
    /// Let anything on the local network reach the RPC port. Off by default,
    /// and the only setting in here that opens a socket to the outside: aria2
    /// has no way to bind one chosen interface, so this is `--rpc-listen-all`
    /// and nothing narrower. Turning it on also swaps the per-launch token for
    /// one that persists, because a phone cannot be re-paired every morning.
    #[serde(default)]
    remote_control: bool,
    /// Run downloads only between two times of day. Off by default, and the
    /// only setting in here that stops something the user has already asked
    /// for — which is why the dialog says in words what it will and will not
    /// do, rather than implying an alarm clock. See `schedule.rs`.
    #[serde(default)]
    schedule_enabled: bool,
    /// The window's ends, as minutes since local midnight. A time of day and
    /// not a timestamp: 02:00 is 02:00 again after the clocks change, which a
    /// stored instant would not be. `end` before `start` wraps midnight, which
    /// is the shape "overnight" actually has.
    #[serde(default)]
    schedule_start: u32,
    #[serde(default)]
    schedule_end: u32,
    /// The queue is stopped: nothing new starts, and anything running is
    /// held the same way a shut window holds it. Off by default. Pause All
    /// is per row; this is the verb that means "not now".
    #[serde(default)]
    queue_stopped: bool,
    /// After the last unfinished download lands. `none` is the default, and
    /// the action waits until this run has actually had work — a launch
    /// onto an empty list must not put the computer to sleep.
    #[serde(default)]
    done_action: DoneAction,
    /// Send HTTP, HTTPS, and FTP through this host. Off by default. aria2
    /// has no SOCKS and no NTLM — this is `--all-proxy`, an HTTP proxy, and
    /// that is the whole setting. BitTorrent peers are not HTTP, so they
    /// still connect directly.
    #[serde(default)]
    proxy_enabled: bool,
    #[serde(default)]
    proxy_host: String,
    #[serde(default = "default_proxy_port")]
    proxy_port: u16,
    #[serde(default)]
    proxy_user: String,
    /// Hosts that skip the proxy. Comma-separated, handed to aria2 as
    /// `--no-proxy` and to yt-dlp as `NO_PROXY`.
    #[serde(default)]
    proxy_no_proxy: String,
    /// From the Settings form, or loaded from `proxy-passwd`. Never written
    /// to settings.json — that file is one the user is invited to read.
    #[serde(default, skip_serializing)]
    proxy_password: String,
    /// For the frontend only: a password is stored. Never read back out of
    /// a settings file, because one must not have been written there.
    #[serde(default, skip_deserializing, skip_serializing_if = "is_false")]
    has_proxy_password: bool,
    /// Whether the first-run sheet has been dismissed. A new install starts
    /// false. A settings file written before this field existed is treated
    /// as already seen, so an upgrade does not reopen the sheet.
    #[serde(default = "default_true")]
    setup_seen: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            download_dir: default_download_dir().display().to_string(),
            // aria2's own default, and a sane one: five files at a time.
            max_concurrent_downloads: 5,
            traffic_mode: Some(TrafficMode::Full),
            medium_limit: DEFAULT_MEDIUM_LIMIT,
            light_limit: DEFAULT_LIGHT_LIMIT,
            max_overall_download_limit: 0,
            seed_ratio: 1.0,
            seed_time_minutes: 0,
            smart_folders: false,
            categories: Vec::new(),
            notify_on_complete: true,
            catch_clipboard: true,
            catch_page_clipboard: false,
            confirm_capture: true,
            quiet_mode: false,
            quiet_category_id: String::new(),
            clipboard_extensions: String::new(),
            in_order: false,
            cookie_file: String::new(),
            remote_control: false,
            schedule_enabled: false,
            // What the card on the roadmap was drawn around, and what people
            // mean by off-peak: overnight, wrapping midnight.
            schedule_start: 2 * 60,
            schedule_end: 8 * 60,
            queue_stopped: false,
            done_action: DoneAction::None,
            proxy_enabled: false,
            proxy_host: String::new(),
            proxy_port: default_proxy_port(),
            proxy_user: String::new(),
            proxy_no_proxy: String::new(),
            proxy_password: String::new(),
            has_proxy_password: false,
            setup_seen: false,
        }
    }
}

impl Settings {
    /// Settings arrive from a JSON file the user can edit and from the
    /// frontend, so nothing is trusted: a zero concurrency stalls every
    /// download, and an empty folder makes aria2 refuse to start.
    fn normalised(mut self) -> Self {
        self.max_concurrent_downloads = self.max_concurrent_downloads.clamp(1, 16);
        if self.download_dir.trim().is_empty() {
            self.download_dir = default_download_dir().display().to_string();
        }

        // A settings file from before the modes carries a cap and no mode. The
        // cap is what the user chose, so it becomes what Medium means and the
        // app comes up capped exactly as it was left.
        let mode = match self.traffic_mode {
            Some(mode) => mode,
            None if self.max_overall_download_limit > 0 => {
                self.medium_limit = self.max_overall_download_limit;
                TrafficMode::Medium
            }
            None => TrafficMode::Full,
        };

        // A ratio arrives from a hand-editable file, so NaN is possible and
        // uploading a hundred times what you took is nobody's intent.
        if !self.seed_ratio.is_finite() || self.seed_ratio < 0.0 {
            self.seed_ratio = 1.0;
        }
        self.seed_ratio = (self.seed_ratio * 100.0).round() / 100.0;
        self.seed_ratio = self.seed_ratio.min(100.0);
        // A month of seeding is already "until I stop it".
        self.seed_time_minutes = self.seed_time_minutes.min(60 * 24 * 30);

        self.medium_limit = clamp_limit(self.medium_limit, DEFAULT_MEDIUM_LIMIT);
        self.light_limit = clamp_limit(self.light_limit, DEFAULT_LIGHT_LIMIT);

        // A jar that isn't there is no jar: aria2 takes --load-cookies on a
        // missing file without complaint and simply sends no cookies, which
        // looks exactly like the login not working.
        self.cookie_file = self.cookie_file.trim().to_string();
        if !self.cookie_file.is_empty() && !Path::new(&self.cookie_file).is_file() {
            self.cookie_file = String::new();
        }

        // A time of day that is not one — a hand-edited file, or a frontend
        // that sent minutes past the end of a day.
        self.schedule_start %= schedule::DAY;
        self.schedule_end %= schedule::DAY;
        // A window with no width is not a window. Read as "always" it is the
        // setting being off; read as "never" it is a download manager that
        // never downloads — so rather than pick, it is off.
        if self.schedule_start == self.schedule_end {
            self.schedule_enabled = false;
        }

        // The overall cap is the mode's number, always — the frontend sends it
        // back with the rest and never gets to disagree with the mode.
        self.traffic_mode = Some(mode);
        self.max_overall_download_limit = match mode {
            TrafficMode::Full => 0,
            TrafficMode::Medium => self.medium_limit,
            TrafficMode::Light => self.light_limit,
        };

        // A settings file from before categories existed has the switch and
        // an empty list. The four kinds are what that switch always meant.
        if self.smart_folders && self.categories.is_empty() {
            self.categories = default_categories();
        }
        let mut used = HashSet::new();
        self.categories = self
            .categories
            .into_iter()
            .filter_map(|cat| normalise_category(cat, &mut used))
            .collect();

        let (host, embedded_port) = parse_proxy_authority(&self.proxy_host);
        self.proxy_host = host;
        if let Some(port) = embedded_port {
            self.proxy_port = port;
        }
        if self.proxy_port == 0 {
            self.proxy_port = default_proxy_port();
        }
        self.proxy_user = self.proxy_user.trim().to_string();
        self.proxy_no_proxy = normalise_no_proxy(&self.proxy_no_proxy);
        // A switch with nowhere to send traffic is not a proxy.
        if self.proxy_host.is_empty() {
            self.proxy_enabled = false;
        }
        self
    }

    /// What the frontend is allowed to see. The password stays in memory for
    /// the next aria2 launch; the flag is all the form needs to say one is
    /// stored without ever being sent it.
    fn for_frontend(&self) -> Self {
        let mut s = self.clone();
        s.has_proxy_password = !s.proxy_password.is_empty();
        s.proxy_password.clear();
        s
    }

    fn for_disk(&self) -> Self {
        let mut s = self.clone();
        s.proxy_password.clear();
        s.has_proxy_password = false;
        s
    }
}

/// A settings file that has never heard of the modes, as distinct from one
/// that names Full — the first is migrated, the second is obeyed.
fn no_mode() -> Option<TrafficMode> {
    None
}

/// serde's `default` is `false` for a bool. Capture confirmation is the
/// other way around: a file that predates the field should still ask,
/// because a click in the browser is not the same as the bookmarklet.
fn default_true() -> bool {
    true
}

fn default_proxy_port() -> u16 {
    8080
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// Host and optional port from whatever was typed — a URL, `host:port`, or a
/// bare name. Userinfo is dropped: the password field is where a password
/// goes, not the host box.
fn parse_proxy_authority(input: &str) -> (String, Option<u16>) {
    let mut s = input.trim();
    if let Some((_, rest)) = s.split_once("://") {
        s = rest;
    }
    s = s.split(['/', '?', '#']).next().unwrap_or(s);
    if let Some((_, rest)) = s.rsplit_once('@') {
        s = rest;
    }
    if let Some(rest) = s.strip_prefix('[') {
        if let Some((host, rest)) = rest.split_once(']') {
            let port = rest
                .strip_prefix(':')
                .and_then(|p| p.parse::<u16>().ok())
                .filter(|p| *p > 0);
            let host = host.trim();
            if host.is_empty() {
                return (String::new(), port);
            }
            return (format!("[{host}]"), port);
        }
    }
    if let Some((host, port)) = s.rsplit_once(':') {
        if !host.is_empty() {
            if let Ok(p) = port.parse::<u16>() {
                if p > 0 {
                    return (
                        host.trim_end_matches('.').to_ascii_lowercase(),
                        Some(p),
                    );
                }
            }
        }
    }
    (
        s.trim().trim_end_matches('.').to_ascii_lowercase(),
        None,
    )
}

fn normalise_no_proxy(input: &str) -> String {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in input.split(|c: char| c == ',' || c.is_ascii_whitespace()) {
        let host = raw.trim().trim_end_matches('.').to_ascii_lowercase();
        if host.is_empty() || !seen.insert(host.clone()) {
            continue;
        }
        out.push(host);
    }
    out.join(",")
}

/// The proxy without its login.
fn proxy_address(settings: &Settings) -> Option<String> {
    if !settings.proxy_enabled || settings.proxy_host.is_empty() {
        return None;
    }
    Some(format!(
        "http://{}:{}",
        settings.proxy_host, settings.proxy_port
    ))
}

/// One URL with the login in it, for aria2 and yt-dlp. Percent-encoded,
/// because a password with `@` would steal the host, and because aria2 trims
/// the values in its configuration file.
fn proxy_url(settings: &Settings) -> Option<String> {
    let base = proxy_address(settings)?;
    if settings.proxy_user.is_empty() && settings.proxy_password.is_empty() {
        return Some(base);
    }
    let user = encode_userinfo(&settings.proxy_user);
    let pass = encode_userinfo(&settings.proxy_password);
    let rest = base.strip_prefix("http://")?;
    Some(format!("http://{user}:{pass}@{rest}"))
}

/// yt-dlp's proxy goes in its environment, not on its command line: any
/// account on the machine can read a command line, only the owner the
/// environment. The bypass list is set even when empty, so that one from
/// Garia's own environment does not apply to this proxy.
fn ytdlp_proxy_env(settings: &Settings) -> Vec<(&'static str, String)> {
    let Some(proxy) = proxy_url(settings) else {
        return Vec::new();
    };
    let mut env: Vec<_> = ["http_proxy", "https_proxy", "all_proxy"]
        .into_iter()
        .chain(["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"])
        .map(|name| (name, proxy.clone()))
        .collect();
    env.extend(["no_proxy", "NO_PROXY"].map(|name| (name, settings.proxy_no_proxy.clone())));
    env
}

fn encode_userinfo(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn proxy_passwd_path(settings_file: &Path) -> PathBuf {
    settings_file
        .parent()
        .unwrap_or(Path::new("."))
        .join("proxy-passwd")
}

fn read_proxy_passwd(path: &Path) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim_end_matches(['\n', '\r']).to_string())
        .unwrap_or_default()
}

fn write_proxy_passwd(path: &Path, password: &str) -> Result<(), String> {
    if password.is_empty() {
        let _ = fs::remove_file(path);
        return Ok(());
    }
    private_file::write(path, password)
        .map_err(|e| format!("could not write {}: {e}", path.display()))
}

/// A mode's number, kept usable: zero means the file never carried one, and
/// anything under a kilobyte a second is a stall rather than a limit.
fn clamp_limit(bytes: u64, fallback: u64) -> u64 {
    if bytes == 0 {
        fallback
    } else {
        bytes.max(MIN_LIMIT)
    }
}

/// The settings file, plus the values currently in force.
struct SettingsState {
    file: PathBuf,
    current: Mutex<Settings>,
}

impl SettingsState {
    /// Disk first, then memory, under one lock: two changes at once cannot
    /// leave the file with one and the app with the other.
    fn store(&self, change: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
        let mut guard = self
            .current
            .lock()
            .map_err(|_| "could not read settings".to_string())?;
        let mut next = guard.clone();
        change(&mut next);
        let json = serde_json::to_string_pretty(&next.for_disk())
            .map_err(|e| format!("could not encode the settings: {e}"))?;
        private_file::write(&self.file, json)
            .map_err(|e| format!("could not write {}: {e}", self.file.display()))?;
        *guard = next.clone();
        Ok(next)
    }
}

/// garia's own credential store, and the netrc derived from it. Two files
/// because they answer to two different readers: the first is garia's, holds
/// the passwords, and is never handed to anything; the second is aria2's, and
/// holds only what aria2 can act on.
struct LoginsState {
    file: PathBuf,
    netrc: PathBuf,
    current: Mutex<Vec<logins::Login>>,
}

struct FilePrioritiesState {
    file: PathBuf,
    current: Mutex<file_priorities::PriorityMap>,
}

fn default_download_dir() -> PathBuf {
    dirs::download_dir().unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join("Downloads"))
}

/// The four kinds people actually sort by. Keep in step with `FOLDERS` in
/// `src/main.js` — the frontend uses the same table when Settings has not
/// been saved since the switch was turned on.
fn default_categories() -> Vec<Category> {
    vec![
        Category {
            id: "video".into(),
            name: "Video".into(),
            extensions: ext_list(&[
                "mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "3gp",
                "ts",
            ]),
            folder: "Video".into(),
            host: String::new(),
        },
        Category {
            id: "music".into(),
            name: "Music".into(),
            extensions: ext_list(&[
                "mp3", "flac", "wav", "aac", "ogg", "oga", "m4a", "wma", "opus", "aiff", "alac",
            ]),
            folder: "Music".into(),
            host: String::new(),
        },
        Category {
            id: "documents".into(),
            name: "Documents".into(),
            extensions: ext_list(&[
                "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf",
                "txt", "csv", "epub", "mobi", "djvu",
            ]),
            folder: "Documents".into(),
            host: String::new(),
        },
        Category {
            id: "archives".into(),
            name: "Archives".into(),
            extensions: ext_list(&[
                "zip", "rar", "7z", "tar", "gz", "tgz", "bz2", "xz", "zst", "iso", "dmg", "pkg",
            ]),
            folder: "Archives".into(),
            host: String::new(),
        },
    ]
}

fn ext_list(exts: &[&str]) -> Vec<String> {
    exts.iter().map(|e| (*e).to_string()).collect()
}

fn normalise_category(mut cat: Category, used: &mut HashSet<String>) -> Option<Category> {
    cat.name = cat.name.trim().to_string();
    if cat.name.is_empty() {
        return None;
    }

    let mut id = slug(&cat.id);
    if id.is_empty() {
        id = slug(&cat.name);
    }
    if id.is_empty() {
        id = "category".into();
    }
    let mut n = 2;
    let mut candidate = id.clone();
    while !used.insert(candidate.clone()) {
        candidate = format!("{id}-{n}");
        n += 1;
    }
    cat.id = candidate;

    let mut seen = HashSet::new();
    cat.extensions = cat
        .extensions
        .into_iter()
        .map(|e| {
            e.trim()
                .trim_start_matches('.')
                .to_ascii_lowercase()
        })
        .filter(|e| {
            !e.is_empty()
                && e.chars().all(|c| c.is_ascii_alphanumeric())
                && seen.insert(e.clone())
        })
        .collect();

    cat.folder = cat.folder.trim().replace('\\', "/");
    if cat.folder.is_empty() || cat.folder.split('/').any(|p| p == "..") {
        cat.folder = cat.name.clone();
    }
    cat.host = category_host(&cat.host);
    Some(cat)
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !out.is_empty() && !dash {
            out.push('-');
            dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

/// The host, exactly as a URL would write it. A pasted `https://files.example.com/a`
/// still has to match `files.example.com`.
fn category_host(input: &str) -> String {
    let mut s = input.trim();
    if let Some(rest) = s.split_once("://") {
        s = rest.1;
    }
    s = s.split(['/', '?', '#']).next().unwrap_or(s);
    if let Some((_, host)) = s.rsplit_once('@') {
        s = host;
    }
    let host = if let Some(rest) = s.strip_prefix('[') {
        rest.split_once(']')
            .map(|(h, _)| format!("[{h}]"))
            .unwrap_or_else(|| s.to_string())
    } else {
        s.split(':').next().unwrap_or(s).to_string()
    };
    host.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// A missing file is not an error — it is a first launch.
fn read_settings(file: &Path) -> Settings {
    private_file::read_json::<Settings>(file)
        .unwrap_or_default()
        .normalised()
}

/// aria2 binds to 127.0.0.1, but any process on the machine — including a web
/// page in the user's browser — can reach that port. The secret token is what
/// keeps the RPC interface ours: it's generated fresh on every launch and
/// prepended to the params of every call, per aria2's RPC spec.
fn random_secret() -> String {
    let mut buf = [0u8; 16];
    getrandom::fill(&mut buf).expect("failed to generate an RPC secret");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// ── Remote control ───────────────────────────────────────────────────────
/// Everything in garia already talks to aria2 over JSON-RPC on a port, so
/// letting a phone do the same is one launch flag. What it is not is one
/// decision: the token has to stop being per-launch, the socket stops being
/// this machine's, and the secret has to reach the other device without being
/// typed. Those three are the feature.
///
/// The token lives in its own file rather than in settings.json, for the same
/// reason the logins do: it is a credential, and settings.json is a file the
/// user is invited to read. Deleting it is what turning remote control off
/// means — the next time it goes on, a new token, and every device paired
/// against the old one is un-paired rather than merely unable to connect.
fn remote_secret(path: &Path) -> String {
    if let Some(saved) = fs::read_to_string(path).ok().map(|t| t.trim().to_string()) {
        // A hand-mangled file is not a token. Anything that isn't the shape
        // random_secret() writes is replaced rather than handed to aria2,
        // which would take it and leave the pairing quietly broken.
        if saved.len() == 32 && saved.bytes().all(|b| b.is_ascii_hexdigit()) {
            return saved;
        }
    }

    let secret = random_secret();
    if let Err(e) = private_file::write(path, &secret) {
        eprintln!("[garia] Could not write {}: {e}", path.display());
    }
    secret
}

/// The address a phone on the same network would use. Asking the routing
/// table beats enumerating interfaces: a UDP socket that is *connected* has
/// picked a route and therefore a source address, and connecting a UDP socket
/// sends nothing. The address it is pointed at is from TEST-NET-1, which is
/// reserved precisely so that it can be named without meaning a real host —
/// nothing is contacted, and no packet leaves.
fn local_ip() -> Option<String> {
    let socket = std::net::UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.connect(("192.0.2.1", 80)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    if ip.is_loopback() || ip.is_unspecified() {
        return None;
    }
    Some(ip.to_string())
}

/// What the Settings panel needs to put a pairing in front of someone. The
/// secret is in here, which is the one place garia hands it to its own
/// frontend — and only while remote control is on, because a token nobody can
/// use is a token nobody needs to see.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RemoteInfo {
    enabled: bool,
    /// None when the machine is on no network at all, which makes the whole
    /// panel a promise it cannot keep.
    host: Option<String>,
    port: u16,
    secret: String,
    /// aria2's conventional port, and the one every client defaults to. When
    /// something else already held it at launch the pairing still works, but
    /// it is a different number next time — which is worth saying out loud.
    default_port: bool,
    /// The QR as a square of modules, drawn by the frontend rather than here:
    /// an SVG built in Rust would carry its own colours into a stylesheet that
    /// already has them.
    qr_width: usize,
    qr_modules: Vec<bool>,
}

/// The secret alone, not a URL with the secret in it. Clients ask for host,
/// port and token as three fields; the first two are short enough to read off
/// the screen and type, and the third is the only one that isn't.
fn qr_of(text: &str) -> (usize, Vec<bool>) {
    use qrcode::{EcLevel, QrCode};
    match QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M) {
        Ok(code) => {
            let width = code.width();
            let modules = code
                .to_colors()
                .into_iter()
                .map(|c| c == qrcode::Color::Dark)
                .collect();
            (width, modules)
        }
        Err(e) => {
            eprintln!("[garia] Could not encode the pairing QR: {e}");
            (0, Vec::new())
        }
    }
}

#[tauri::command]
fn remote_info(aria2: tauri::State<Aria2>, settings: tauri::State<SettingsState>) -> RemoteInfo {
    let enabled = settings
        .current
        .lock()
        .map(|s| s.remote_control)
        .unwrap_or(false);

    if !enabled {
        return RemoteInfo {
            enabled: false,
            host: None,
            port: aria2.port,
            secret: String::new(),
            default_port: aria2.port == DEFAULT_RPC_PORT,
            qr_width: 0,
            qr_modules: Vec::new(),
        };
    }

    let secret = aria2.secret();
    let (qr_width, qr_modules) = qr_of(&secret);
    RemoteInfo {
        enabled: true,
        host: local_ip(),
        port: aria2.port,
        secret,
        default_port: aria2.port == DEFAULT_RPC_PORT,
        qr_width,
        qr_modules,
    }
}

/// One agent for every call to aria2: it keeps the connection open between
/// polls rather than opening a fresh one each second, and it has timeouts. A
/// hung aria2 used to hang the call with it, with no end.
fn rpc_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(2)))
            .timeout_global(Some(Duration::from_secs(30)))
            // Otherwise ureq reads `http_proxy` and friends, and would send
            // the secret and the whole list through the user's proxy.
            .proxy(None)
            .build()
            .new_agent()
    })
}

/// The params aria2 is sent, with the secret where it looks for it: first in
/// the call, or first in each call of a batch.
fn rpc_args(method: &str, params: serde_json::Value, secret: &str) -> Vec<serde_json::Value> {
    let mut args = match params {
        serde_json::Value::Array(a) => a,
        serde_json::Value::Null => Vec::new(),
        other => vec![other],
    };
    let token = serde_json::json!(format!("token:{secret}"));
    if method == "system.multicall" {
        // aria2 wants the token inside each call of a batch, and refuses one
        // put on the batch itself.
        if let Some(serde_json::Value::Array(calls)) = args.first_mut() {
            for call in calls.iter_mut().filter_map(|c| c.as_object_mut()) {
                match call.get_mut("params") {
                    Some(serde_json::Value::Array(p)) => p.insert(0, token.clone()),
                    _ => {
                        call.insert("params".into(), serde_json::json!([token.clone()]));
                    }
                }
            }
        }
    } else {
        args.insert(0, token);
    }
    args
}

fn aria2_request(
    port: u16,
    secret: &str,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let args = rpc_args(method, params, secret);

    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": args,
    });

    rpc_agent()
        .post(format!("http://127.0.0.1:{port}/jsonrpc"))
        .send_json(body)
        .map_err(|e| format!("aria2 request failed: {e}"))?
        .into_body()
        .with_config()
        // ureq stops at 10 MB, and a long list with its files is more.
        .limit(u64::MAX)
        .read_json::<serde_json::Value>()
        .map_err(|e| format!("aria2 invalid response: {e}"))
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
    app: tauri::AppHandle,
    method: String,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let aria2 = app.state::<Aria2>();
    let _permit = aria2
        .calls
        .acquire()
        .await
        .map_err(|_| "aria2 is shutting down".to_string())?;
    let app = app.clone();
    off_main(move || aria2_call(&app, &method, params)).await
}

fn aria2_call(
    app: &tauri::AppHandle,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let aria2 = app.state::<Aria2>();
    let settings = app.state::<SettingsState>();
    let schedule = app.state::<schedule::Schedule>();

    if let Some(method) = refused_method(method, &params) {
        return Err(format!("the window may not call {method}"));
    }
    // The scheduler pauses a download on its way in, which it can only do to
    // one it can see. A batch is for reading the list; adds come one at a time.
    if method == "system.multicall" && batch_adds(&params) {
        return Err("add downloads one at a time, not in a batch".to_string());
    }
    if method == "aria2.addUri" && adds_a_smuggled_command(&params) {
        return Err("That FTP address has a line break in it.".to_string());
    }
    let holding = matches!(method, "aria2.addUri" | "aria2.addTorrent")
        && !run_allowed(&settings);
    let params = if holding {
        schedule::with_pause(params)
    } else {
        params
    };

    // A finished row from an earlier run is one aria2 has never heard of.
    let asked = matches!(
        method,
        "aria2.removeDownloadResult" | "aria2.tellStatus" | "system.multicall"
    )
    .then(|| params.clone());
    let _up = aria2.restarting.read().unwrap_or_else(|e| e.into_inner());
    let mut out = aria2_request(aria2.port, &aria2.secret(), method, params);
    if let (Some(asked), Some(history)) = (asked, app.try_state::<history::History>()) {
        out = history.answer(method, &asked, out);
    }
    let out = out?;

    if holding {
        if let Some(gid) = schedule::gid_of(&out) {
            schedule.hold(&gid);
        }
    }
    Ok(out)
}

/// What the window asks aria2 for, and so all it may ask. aria2 can also be
/// told to shut down, or to write files of its own. A page showing names and
/// titles from the internet has no reason to reach those.
const WINDOW_METHODS: &[&str] = &[
    "aria2.addTorrent",
    "aria2.addUri",
    "aria2.changeGlobalOption",
    "aria2.changeOption",
    "aria2.changePosition",
    "aria2.forcePause",
    "aria2.getGlobalStat",
    "aria2.getOption",
    "aria2.getPeers",
    "aria2.getServers",
    "aria2.pause",
    "aria2.remove",
    "aria2.removeDownloadResult",
    "aria2.tellActive",
    "aria2.tellStatus",
    "aria2.tellStopped",
    "aria2.tellWaiting",
    "aria2.unpause",
];

/// The first method in a call that is not on the list. A batch is judged by
/// what is in it, and one that cannot be read is refused whole.
fn refused_method(method: &str, params: &serde_json::Value) -> Option<String> {
    let allowed = |name: &str| WINDOW_METHODS.contains(&name);
    if method != "system.multicall" {
        return (!allowed(method)).then(|| method.to_string());
    }
    let Some(calls) = params.get(0).and_then(|c| c.as_array()) else {
        return Some(method.to_string());
    };
    calls
        .iter()
        .map(|c| c.get("methodName").and_then(|m| m.as_str()).unwrap_or(""))
        .find(|name| !allowed(name))
        .map(str::to_string)
}

fn adds_a_smuggled_command(params: &serde_json::Value) -> bool {
    params
        .get(0)
        .and_then(|uris| uris.as_array())
        .is_some_and(|uris| {
            uris.iter()
                .filter_map(|u| u.as_str())
                .any(ftp::smuggles_a_command)
        })
}

fn batch_adds(params: &serde_json::Value) -> bool {
    params
        .get(0)
        .and_then(|calls| calls.as_array())
        .is_some_and(|calls| {
            calls.iter().any(|c| {
                c.get("methodName")
                    .and_then(|m| m.as_str())
                    .is_some_and(|m| m.starts_with("aria2.add"))
            })
        })
}

// ── Off the main thread ──────────────────────────────────────────────────
// A plain `#[tauri::command] fn` runs on the main thread, the one that draws
// the window and answers every other invoke. A yt-dlp probe or an ffmpeg merge
// there is a beachball, and every poll queued behind it is a list that stops
// moving. So anything that waits on a process, the disk, the network, or an
// aria2 restart is an async command that hands its work to the blocking pool.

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
    off_main(move || set_download_start_blocking(app.state(), app.state(), app.state(), gid, at))
        .await
}

#[tauri::command]
async fn set_queue_stopped(
    app: tauri::AppHandle,
    stopped: bool,
) -> Result<schedule::ScheduleState, String> {
    off_main(move || set_queue_stopped_blocking(app.clone(), app.state(), app.state(), stopped))
        .await
}

#[tauri::command]
async fn save_settings(app: tauri::AppHandle, settings: Settings) -> Result<Settings, String> {
    off_main(move || save_settings_blocking(app.clone(), app.state(), app.state(), settings)).await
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
        save_login_blocking(
            app.clone(),
            app.state(),
            app.state(),
            app.state(),
            host,
            username,
            password,
            headers,
        )
    })
    .await
}

#[tauri::command]
async fn delete_login(
    app: tauri::AppHandle,
    host: String,
) -> Result<Vec<logins::LoginView>, String> {
    off_main(move || {
        delete_login_blocking(app.clone(), app.state(), app.state(), app.state(), host)
    })
    .await
}

#[tauri::command]
async fn ftp_list(app: tauri::AppHandle, url: String) -> Result<ftp::FtpListing, String> {
    off_main(move || ftp_list_blocking(app.state(), url)).await
}

#[tauri::command]
async fn trash_files(paths: Vec<String>) -> Result<(), String> {
    off_main(move || trash_files_blocking(paths)).await
}

#[tauri::command]
async fn video_tools(app: tauri::AppHandle) -> Result<VideoTools, String> {
    off_main(move || Ok(video_tools_blocking(app.state()))).await
}

#[tauri::command]
async fn sidecar_tools(app: tauri::AppHandle) -> Result<Vec<SidecarTool>, String> {
    off_main(move || Ok(sidecar_tools_blocking(app.state(), app.state()))).await
}

#[tauri::command]
async fn video_probe(app: tauri::AppHandle, url: String) -> Result<Probe, String> {
    off_main(move || video_probe_blocking(app.state(), app.state(), url)).await
}

/// The Add dialog closed: whatever yt-dlp is reading for it can stop.
#[tauri::command]
fn cancel_video_probes() {
    PROBES_CANCELLED.fetch_add(1, Ordering::SeqCst);
}

#[tauri::command]
async fn mux_video(
    app: tauri::AppHandle,
    video_path: String,
    audio_path: String,
    out_path: String,
) -> Result<String, String> {
    off_main(move || mux_video_blocking(app, video_path, audio_path, out_path)).await
}

#[tauri::command]
async fn preview_state(path: String, ready_bytes: u64) -> Result<PreviewState, String> {
    off_main(move || Ok(preview_state_blocking(path, ready_bytes))).await
}

/// The daily window alone. The status bar names this; `run_allowed` is the
/// gate that also honours a stopped queue.
fn window_open(settings: &tauri::State<SettingsState>) -> bool {
    settings.current.lock().map(|s| in_window(&s)).unwrap_or(true)
}

fn in_window(settings: &Settings) -> bool {
    !settings.schedule_enabled
        || schedule::open_at(settings.schedule_start, settings.schedule_end, schedule::minutes_now())
}

/// A tick can only pause what aria2 is already running. At launch that is too
/// late: offline, every download in a stopped queue is tried and fails before
/// the first tick. So they are paused in the file aria2 starts from.
fn hold_before_start(session: &Path, sched: &schedule::Schedule, settings: &Settings) {
    let Ok(text) = fs::read_to_string(session) else {
        return;
    };
    let open = in_window(settings) && !settings.queue_stopped;
    let starts = sched.snapshot().starts;
    let now = schedule::epoch_now();
    let (next, held) = schedule::pause_in_session(&text, |gid| {
        schedule::allowed(gid, open, &starts, now)
    });
    if held.is_empty() {
        return;
    }
    // Noted first: a download paused with no note would stay paused for good.
    // A note with no pause would read as the user having pressed Resume.
    sched.reconcile(&held, &[], &[], &Default::default());
    if let Err(e) = private_file::write(session, next) {
        eprintln!("[garia] Could not hold the queue in {}: {e}", session.display());
        sched.reconcile(&[], &held, &[], &Default::default());
    }
}

/// The one answer to "may downloads run right now". Everything that asks —
/// the tick, the `addUri` path, Stop Queue — asks this, so nothing can be
/// working from a different reading of the same two numbers.
fn run_allowed(settings: &tauri::State<SettingsState>) -> bool {
    settings
        .current
        .lock()
        .map(|s| {
            !s.queue_stopped
                && (!s.schedule_enabled
                    || schedule::open_at(s.schedule_start, s.schedule_end, schedule::minutes_now()))
        })
        .unwrap_or(true)
}

/// What the list and the detail panel need in order to say *why* a row is
/// stopped. The window's state is computed here rather than in the frontend so
/// there is only ever one clock deciding it.
#[tauri::command]
fn schedule_state(
    settings: tauri::State<SettingsState>,
    schedule: tauri::State<schedule::Schedule>,
) -> schedule::ScheduleState {
    let (enabled, start, end, queue_stopped) = settings
        .current
        .lock()
        .map(|s| {
            (
                s.schedule_enabled,
                s.schedule_start,
                s.schedule_end,
                s.queue_stopped,
            )
        })
        .unwrap_or((false, 0, 0, false));
    let saved = schedule.snapshot();

    schedule::ScheduleState {
        enabled,
        open: !enabled || schedule::open_at(start, end, schedule::minutes_now()),
        queue_stopped,
        start,
        end,
        next_change: if enabled {
            schedule::next_change(start, end)
        } else {
            0
        },
        held: saved.held.iter().cloned().collect(),
        starts: saved.starts,
        now: schedule::epoch_now(),
    }
}

fn hold_for_start(
    schedule: &schedule::Schedule,
    gid: &str,
    mut ask: impl FnMut(&str, serde_json::Value) -> Result<serde_json::Value, String>,
) {
    let paused = ask("aria2.forcePause", serde_json::json!([gid]))
        .ok()
        .is_some_and(|answer| answer["result"].as_str() == Some(gid))
        || ask("aria2.tellStatus", serde_json::json!([gid, ["status"]]))
            .ok()
            .is_some_and(|answer| answer["result"]["status"].as_str() == Some("paused"));
    if paused {
        schedule.hold(gid);
    }
}

/// Give one download an hour of its own, or take it away. Setting a time in
/// the future stops the download now rather than waiting for the next tick —
/// the click and the effect belong in the same moment — and clearing one lets
/// it go again, unless the window is what is holding it.
fn set_download_start_blocking(
    aria2: tauri::State<Aria2>,
    settings: tauri::State<SettingsState>,
    schedule: tauri::State<schedule::Schedule>,
    gid: String,
    at: Option<i64>,
) -> Result<schedule::ScheduleState, String> {
    let now = schedule::epoch_now();
    let pending = at.filter(|at| *at > now);
    schedule.set_start(&gid, pending);

    let secret = aria2.secret();
    match pending {
        Some(_) => {
            // forcePause takes a `waiting` download as readily as an `active`
            // one, and both land on `paused` — which is why a queued row and a
            // running one need no separate handling here. An add with a start
            // time is already paused, so confirm that status if pausing fails.
            hold_for_start(&schedule, &gid, |method, params| {
                aria2_request(aria2.port, &secret, method, params)
            });
        }
        None => {
            if run_allowed(&settings) {
                let _ = aria2_request(
                    aria2.port,
                    &secret,
                    "aria2.unpause",
                    serde_json::json!([gid]),
                );
                schedule.release(&gid);
            }
        }
    }

    Ok(schedule_state(settings, schedule))
}

/// Stop Queue or Start Queue. The same hold/release path the daily window
/// uses, so a download the user paused themselves is not started again, and
/// a download this verb paused is.
fn set_queue_stopped_blocking(
    app: tauri::AppHandle,
    settings: tauri::State<SettingsState>,
    schedule: tauri::State<schedule::Schedule>,
    stopped: bool,
) -> Result<schedule::ScheduleState, String> {
    let next = settings.store(|s| s.queue_stopped = stopped)?;
    let _ = app.emit("settings-changed", &next.for_frontend());
    schedule_tick(&app);
    Ok(schedule_state(settings, schedule))
}

#[tauri::command]
fn cancel_queue_drain(app: tauri::AppHandle) {
    if let Some(watch) = app.try_state::<DrainWatch>() {
        cancel_drain(&watch);
    }
}

/// The status bar names the endpoint it's talking to, and the port is no
/// longer a constant, so the frontend has to ask.
#[tauri::command]
fn aria2_endpoint(state: tauri::State<Aria2>) -> String {
    format!("127.0.0.1:{}", state.port)
}

/// Finished rows from earlier runs, or only the revision when the caller
/// already has it — the list asks every tick.
#[tauri::command]
fn download_history(history: tauri::State<history::History>, rev: u64) -> history::Snapshot {
    history.snapshot(rev)
}

#[tauri::command]
fn get_settings(state: tauri::State<SettingsState>) -> Settings {
    state
        .current
        .lock()
        .map(|s| s.for_frontend())
        .unwrap_or_default()
}

/// Saving is three steps: normalise, persist, and push into the running aria2
/// so nothing needs a restart. Those three aria2 options are all live-changeable
/// — measured against aria2 1.37, not assumed. The rest are the frontend's
/// to act on: it sends `dir` with each download it adds, which is how smart
/// folders route by file type without touching this global.
fn save_settings_blocking(
    app: tauri::AppHandle,
    aria2: tauri::State<Aria2>,
    state: tauri::State<SettingsState>,
    settings: Settings,
) -> Result<Settings, String> {
    // Checked before normalising, which drops a jar that isn't there: a path
    // that was typed rather than chosen can be wrong, and silently having no
    // cookies looks exactly like the login not working.
    let jar = settings.cookie_file.trim();
    if !jar.is_empty() && !Path::new(jar).is_file() {
        return Err(format!("No cookie file at {jar}"));
    }

    let mut settings = settings.normalised();
    let incoming_pass = settings.proxy_password.clone();
    let passwd_file = proxy_passwd_path(&state.file);

    // Read before anything is written: these are the settings aria2 will
    // not take while it is running, so a change to any of them is a restart.
    // `rpc-listen-all` sent to changeGlobalOption answers OK, leaves the
    // socket bound exactly as it was, and getGlobalOption still reports the
    // old value — measured against aria2 1.37, and the same trap the cookie
    // jar sprang. `--all-proxy` is the same family: a credential, and one
    // aria2 reads when it starts.
    let (jar_changed, remote_changed, proxy_changed, kept_pass) = state
        .current
        .lock()
        .map(|current| {
            let kept = if incoming_pass.is_empty() {
                current.proxy_password.clone()
            } else {
                incoming_pass.clone()
            };
            let proxy_changed = current.proxy_enabled != settings.proxy_enabled
                || current.proxy_host != settings.proxy_host
                || current.proxy_port != settings.proxy_port
                || current.proxy_user != settings.proxy_user
                || current.proxy_no_proxy != settings.proxy_no_proxy
                || current.proxy_password != kept;
            (
                current.cookie_file != settings.cookie_file,
                current.remote_control != settings.remote_control,
                proxy_changed,
                kept,
            )
        })
        .unwrap_or((
            false,
            false,
            !incoming_pass.is_empty(),
            incoming_pass.clone(),
        ));

    settings.proxy_password = kept_pass;
    if !incoming_pass.is_empty() {
        write_proxy_passwd(&passwd_file, &incoming_pass)?;
    }

    // The folder is the one setting that can be wrong in a way the user has to
    // fix: everything else is clamped into range above.
    let dir = Path::new(&settings.download_dir);
    fs::create_dir_all(dir).map_err(|e| format!("Cannot use {}: {e}", settings.download_dir))?;
    if !dir.is_dir() {
        return Err(format!("{} is not a folder", settings.download_dir));
    }

    state.store(|s| *s = settings.clone())?;

    // Best-effort: the file on disk is the source of truth, and an aria2 that
    // cannot be reached is already saying so in the status bar. The seeding
    // rules are deliberately absent: aria2 takes neither on a running download,
    // so they go on each torrent as it is added and into the next launch.
    if let Err(e) = aria2_request(
        aria2.port,
        &aria2.secret(),
        "aria2.changeGlobalOption",
        serde_json::json!([{
            "dir": settings.download_dir,
            "max-concurrent-downloads": settings.max_concurrent_downloads.to_string(),
            "max-overall-download-limit": settings.max_overall_download_limit.to_string(),
        }]),
    ) {
        eprintln!("[garia] Settings saved, but aria2 did not take them now: {e}");
    }

    // Turning remote control on or off replaces the token as well as the
    // socket: a per-launch secret is right for a port only this machine can
    // reach and useless for one a phone is paired with, and dropping the
    // saved one on the way out is what makes turning it off an un-pairing
    // rather than a door that could be opened again on the same key.
    let next_secret = remote_changed.then(|| {
        if settings.remote_control {
            remote_secret(&aria2.remote_secret)
        } else {
            let _ = fs::remove_file(&aria2.remote_secret);
            random_secret()
        }
    });

    let _ = app.emit("settings-changed", &settings.for_frontend());
    // The daily window, Stop Queue, and the done-action all live in this
    // file. A save has to reconcile them now rather than up to a tick later.
    schedule_tick(&app);

    if jar_changed || remote_changed || proxy_changed {
        restart_aria2(&aria2, &app.state::<history::History>(), &settings, next_secret).map_err(|e| {
            format!("The settings are saved, but {e}. Unfinished downloads are in the session file.")
        })?;
    }

    Ok(settings.for_frontend())
}

/// ── Downloads behind a login ─────────────────────────────────────────────
/// The store is garia's; the netrc is aria2's copy of the part it can use. The
/// frontend is told about neither file — it gets a list with no passwords in
/// it, and the headers to put on a download for a given host.
#[tauri::command]
fn get_logins(state: tauri::State<LoginsState>) -> Vec<logins::LoginView> {
    state
        .current
        .lock()
        .map(|current| logins::views(&current))
        .unwrap_or_default()
}

#[tauri::command]
fn get_file_priorities(state: tauri::State<FilePrioritiesState>) -> file_priorities::PriorityMap {
    state
        .current
        .lock()
        .map(|current| current.clone())
        .unwrap_or_default()
}

#[tauri::command]
async fn save_file_priorities(
    app: tauri::AppHandle,
    priorities: file_priorities::PriorityMap,
) -> Result<(), String> {
    off_main(move || {
        let state = app.state::<FilePrioritiesState>();
        let mut current = state
            .current
            .lock()
            .map_err(|_| "file priority store is in an unknown state".to_string())?;
        file_priorities::write(&state.file, &priorities)?;
        *current = priorities;
        Ok(())
    })
    .await
}

/// Add a site or change one. A `None` password is "leave the one that's
/// there" — the dialog can say a site has a password without ever being sent
/// it, so it has to be able to save the rest without asking for it again.
fn save_login_blocking(
    app: tauri::AppHandle,
    aria2: tauri::State<Aria2>,
    settings: tauri::State<SettingsState>,
    state: tauri::State<LoginsState>,
    host: String,
    username: String,
    password: Option<String>,
    headers: Vec<String>,
) -> Result<Vec<logins::LoginView>, String> {
    let host = logins::host_of(&host);
    if host.is_empty() {
        return Err("Which site is this for? Paste a URL or type a host name.".to_string());
    }
    let headers = logins::tidy_headers(&headers)?;
    let username = username.trim().to_string();

    let mut current = state
        .current
        .lock()
        .map_err(|_| "the login list is in an unknown state".to_string())?
        .clone();

    let kept = current
        .iter()
        .find(|l| l.host == host)
        .map(|l| l.password.clone())
        .unwrap_or_default();
    if username.is_empty() && password.as_deref().is_some_and(|p| !p.is_empty()) {
        return Err("A password needs a user name to go with it.".to_string());
    }
    if username.is_empty() && headers.is_empty() {
        return Err("Nothing to save — give the site a user name, a header, or both.".to_string());
    }

    // Clearing the user name is how a password is taken back off a site: a
    // netrc line is a pair, so half of one is not a credential to keep.
    let password = if username.is_empty() {
        String::new()
    } else {
        password.unwrap_or(kept)
    };

    let entry = logins::Login { host: host.clone(), username, password, headers };
    match current.iter_mut().find(|l| l.host == host) {
        Some(existing) => *existing = entry,
        None => current.push(entry),
    }
    current.sort_by(|a, b| a.host.cmp(&b.host));

    commit(&app, &aria2, &settings, &state, current)
}

fn delete_login_blocking(
    app: tauri::AppHandle,
    aria2: tauri::State<Aria2>,
    settings: tauri::State<SettingsState>,
    state: tauri::State<LoginsState>,
    host: String,
) -> Result<Vec<logins::LoginView>, String> {
    let host = logins::host_of(&host);
    let mut current = state
        .current
        .lock()
        .map_err(|_| "the login list is in an unknown state".to_string())?
        .clone();
    current.retain(|l| l.host != host);
    commit(&app, &aria2, &settings, &state, current)
}

/// Write both files, and restart aria2 only if the one *it* reads changed —
/// editing a header is a change to what garia sends, which needs no restart at
/// all, and paying for one anyway would make every edit cost a reconnect.
fn commit(
    app: &tauri::AppHandle,
    aria2: &Aria2,
    settings: &SettingsState,
    state: &LoginsState,
    next: Vec<logins::Login>,
) -> Result<Vec<logins::LoginView>, String> {
    logins::write(&state.file, &next)
        .map_err(|e| format!("could not write {}: {e}", state.file.display()))?;

    let before = fs::read(&state.netrc).ok();
    logins::write_netrc(&state.netrc, &next)
        .map_err(|e| format!("could not write {}: {e}", state.netrc.display()))?;
    let after = fs::read(&state.netrc).ok();

    let views = logins::views(&next);
    if let Ok(mut guard) = state.current.lock() {
        *guard = next;
    }

    let _ = app.emit("logins-changed", &views);

    if before != after {
        let current = settings.current.lock().map(|s| s.clone()).unwrap_or_default();
        restart_aria2(aria2, &app.state::<history::History>(), &current, None).map_err(|e| {
            format!("The login is saved, but {e}. It will be in force from the next launch.")
        })?;
    }

    Ok(views)
}

/// List an FTP directory. The password comes from the site login (or from
/// userinfo on this URL, for a one-off) and stays here — the frontend gets
/// names and file URLs, never the secret.
fn ftp_list_blocking(
    state: tauri::State<LoginsState>,
    url: String,
) -> Result<ftp::FtpListing, String> {
    let target = ftp::parse_ftp_url(&url)?;
    let host = logins::host_of(&target.host);
    let current = state.current.lock().map(|g| g.clone()).unwrap_or_default();
    let saved = current.iter().find(|l| l.host == host).and_then(|l| {
        if l.username.is_empty() {
            None
        } else {
            Some((l.username.as_str(), l.password.as_str()))
        }
    });
    // `saved` borrows `current`, so the listing has to happen before we
    // drop that vector. Cloning the pair keeps the lock-free path simple.
    let owned = saved.map(|(u, p)| (u.to_string(), p.to_string()));
    let pair = owned.as_ref().map(|(u, p)| (u.as_str(), p.as_str()));
    ftp::list_directory(&target, pair)
}

/// Deleting a row can take the downloaded file with it. Trash, not unlink: a
/// mis-click then costs a trip to the file manager rather than the download itself.
/// aria2's `.aria2` control file rides along — it is meaningless without the
/// partial file it describes.
fn trash_files_blocking(paths: Vec<String>) -> Result<(), String> {
    for p in paths {
        let path = Path::new(&p);
        // aria2 reports a path for downloads that never wrote a byte, and names
        // the directory among the entries of a multi-file torrent. Only ever
        // trash something that is on disk and is a file.
        if !path.is_file() {
            continue;
        }

        trash::delete(path).map_err(|e| format!("could not move {p} to the Trash: {e}"))?;

        let control = PathBuf::from(format!("{p}.aria2"));
        if control.is_file() {
            let _ = trash::delete(&control);
        }
    }
    Ok(())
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

/// Only an AppImage replaces itself. A copy from a package is the package
/// manager's to update, and is not writable from here anyway. Anything an
/// AppImage starts inherits APPIMAGE, so that alone would take a packaged
/// garia opened from one for an AppImage: the executable has to be inside it.
fn runs_from_appimage(appimage: Option<&OsStr>, appdir: Option<&OsStr>, exe: &Path) -> bool {
    appimage.is_some_and(|a| !a.is_empty())
        && appdir.is_some_and(|dir| !dir.is_empty() && exe.starts_with(dir))
}

#[tauri::command]
fn updates_itself() -> bool {
    std::env::current_exe().is_ok_and(|exe| {
        runs_from_appimage(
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
    let Ok(items) = state.items.lock() else { return };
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
    off_main(move || read_torrent_blocking(Path::new(&path))).await
}

/// Real ones are a few megabytes at most. Base64 makes this a third bigger,
/// and it still has to fit in `RPC_MAX_REQUEST`.
const MAX_TORRENT_BYTES: u64 = 20 * 1024 * 1024;

/// aria2 takes 2 MB unless told otherwise, and drops the connection on more:
/// a torrent of 1.5 MB is already too big for that.
const RPC_MAX_REQUEST: &str = "32M";

fn read_torrent_blocking(path: &Path) -> Result<String, String> {
    use std::io::Read;
    // A name is all `is_torrent` looks at, and opening a pipe with that name
    // would wait for a writer that never comes.
    if !catch::is_torrent(path) || path.exists() && !path.is_file() {
        return Err("that isn't a .torrent file".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_TORRENT_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    if bytes.len() as u64 > MAX_TORRENT_BYTES {
        return Err("that file is too big to be a torrent".into());
    }
    Ok(encode_base64(&bytes))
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

fn encode_base64(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let a = chunk[0] as u32;
        let b = chunk.get(1).copied().unwrap_or(0) as u32;
        let c = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (a << 16) | (b << 8) | c;
        out.push(T[(n >> 18) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            T[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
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
    if event.source == "scheme"
        || event.source == "extension"
        || event.urls.len() > 1
    {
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
                .try_state::<SettingsState>()
                .and_then(|s| {
                    s.current.lock().ok().map(|g| {
                        (
                            g.catch_clipboard,
                            g.catch_page_clipboard,
                            g.clipboard_extensions.clone(),
                        )
                    })
                })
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
                .and_then(|own| own.0.lock().ok().map(|g| g.as_deref() == Some(text.as_str())))
                .unwrap_or(false);
            if ours {
                continue;
            }
            if watch_files {
                let files = catch::filter_clipboard_urls(
                    catch::file_urls_in(&text),
                    &clipboard_exts,
                );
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


/// ── The scheduler's tick ─────────────────────────────────────────────────
/// Reconciles what aria2 is doing against what the clock allows. It runs from
/// the moment the app starts, before the webview has painted, because that is
/// the case the frontend cannot cover: aria2 reads its session file and starts
/// every unfinished download in it within milliseconds of launch, so a window
/// that is shut has to be shut by something that is already awake.
///
/// The first pass happens immediately rather than after a tick's wait, which is
/// also what makes a launch *into* an open window start downloading at once —
/// the window is reconciled against the wall clock, not waited for. aria2 is
/// often not listening yet by then, so a pass that could not look is tried
/// again soon: a tick's wait would let a stopped queue run for all of it.
fn spawn_schedule_watch(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let mut retry = Duration::from_millis(100);
        loop {
            if schedule_tick(&app) {
                retry = Duration::from_millis(100);
                std::thread::sleep(schedule::TICK);
            } else {
                std::thread::sleep(retry);
                retry = (retry * 2).min(schedule::TICK);
            }
        }
    });
}

/// Writes finished downloads down as they finish, whether or not the window
/// is open to poll. A SIGTERM never reaches Quit, so Quit cannot be the moment
/// the history is saved.
fn spawn_history_watch(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let mut mark = String::new();
        loop {
            if let (Some(aria2), Some(history)) =
                (app.try_state::<Aria2>(), app.try_state::<history::History>())
            {
                record_finished(&aria2, &history, Some(&mut mark));
            }
            std::thread::sleep(history::TICK);
        }
    });
}

/// Every finished download aria2 has that the history has not. Seeding rows
/// are read every time, since aria2 never saves them to the session. The
/// stopped list is read again only when aria2's stopped counts moved since
/// `mark` — a long one is most of what aria2 knows. No mark reads it now.
fn record_finished(aria2: &Aria2, history: &history::History, mark: Option<&mut String>) {
    let secret = aria2.secret();
    let ask = |method: &str, params: serde_json::Value| {
        aria2_request(aria2.port, &secret, method, params)
            .ok()?
            .get("result")
            .cloned()
    };
    let first = |answer: &serde_json::Value| answer.as_array()?.first().cloned();

    let Some(answers) = ask(
        "system.multicall",
        serde_json::json!([[
            { "methodName": "aria2.getGlobalStat", "params": [] },
            { "methodName": "aria2.tellActive", "params": [history::PEEK_KEYS] },
        ]]),
    ) else {
        return;
    };
    let (Some(stat), Some(active)) = (
        answers.get(0).and_then(first),
        answers.get(1).and_then(first),
    ) else {
        return;
    };
    let key = format!(
        "{}/{}",
        as_str(&stat, "numStopped"),
        as_str(&stat, "numStoppedTotal")
    );

    let mut rows: Vec<serde_json::Value> = active.as_array().cloned().unwrap_or_default();
    if mark.as_deref() != Some(&key) {
        let Some(stopped) = ask(
            "aria2.tellStopped",
            serde_json::json!([0, history::MAX_ENTRIES, history::PEEK_KEYS]),
        ) else {
            return;
        };
        rows.extend(stopped.as_array().cloned().unwrap_or_default());
    }
    let gids: Vec<String> = rows
        .iter()
        .filter(|row| history::finished(row))
        .map(|row| as_str(row, "gid"))
        .filter(|gid| history.wants(gid))
        .collect();

    if !gids.is_empty() {
        let calls: Vec<serde_json::Value> = gids
            .iter()
            .map(|gid| {
                serde_json::json!({ "methodName": "aria2.tellStatus", "params": [gid, history::KEYS] })
            })
            .collect();
        let Some(answers) = ask("system.multicall", serde_json::json!([calls])) else {
            return;
        };
        let full = answers
            .as_array()
            .map(|list| list.iter().filter_map(first).collect::<Vec<_>>())
            .unwrap_or_default();
        if let Err(e) = history.record(full, schedule::epoch_now()) {
            // The mark stays where it was, so the next tick tries again.
            eprintln!("[garia] Could not save the download history: {e}");
            return;
        }
    }
    if let Some(mark) = mark {
        *mark = key;
    }
}

/// False when aria2 could not be asked, so nothing was enforced.
fn schedule_tick(app: &tauri::AppHandle) -> bool {
    let (Some(aria2), Some(settings), Some(sched)) = (
        app.try_state::<Aria2>(),
        app.try_state::<SettingsState>(),
        app.try_state::<schedule::Schedule>(),
    ) else {
        return false;
    };
    // The clock, Stop Queue and a settings save all tick. Two at once would
    // each act on a list the other is changing.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());

    let saved = sched.snapshot();
    let (enabled, queue_stopped, done_action) = settings
        .current
        .lock()
        .map(|s| (s.schedule_enabled, s.queue_stopped, s.done_action))
        .unwrap_or((false, false, DoneAction::None));
    // Nothing to enforce and nothing outstanding: the common case, and it must
    // cost nothing. A schedule turned off while rows are still held is not that
    // case — those have to be let go rather than left stopped forever. A
    // done-action has to keep looking even when the clock is idle.
    if !enabled
        && !queue_stopped
        && saved.held.is_empty()
        && saved.starts.is_empty()
        && done_action == DoneAction::None
    {
        return true;
    }

    let daily_open = window_open(&settings);
    let open = daily_open && !queue_stopped;
    let now = schedule::epoch_now();
    let secret = aria2.secret();
    let ask = |method: &str, params: serde_json::Value| {
        aria2_request(aria2.port, &secret, method, params).ok()
    };

    // aria2 unreachable, or a half-read picture — say nothing and change
    // nothing. Acting on half a list is how a scheduler loses downloads.
    let Some((rows, known)) = ask("system.multicall", schedule::list_request())
        .as_ref()
        .and_then(schedule::read_lists)
    else {
        return false;
    };

    let mut overridden = sched.overridden();
    let mut hold: Vec<String> = Vec::new();
    let mut unhold: Vec<String> = Vec::new();
    // Start times that have come round. Dropped whether the row ran on them or
    // was already going, so a retry of the same gid is not held a second time
    // for an hour that has already passed.
    let mut spent: Vec<String> = Vec::new();

    for row in &rows {
        // `open` already folds in Stop Queue. Start times have to be read
        // even when the daily window is off — otherwise a row held until
        // 3am is released on the next tick.
        let allowed = schedule::allowed(&row.gid, open, &saved.starts, now);
        if allowed && saved.starts.get(&row.gid).is_some_and(|at| now >= *at) {
            spent.push(row.gid.clone());
        }

        match schedule::decide(
            row,
            allowed,
            saved.held.contains(&row.gid),
            overridden.contains(&row.gid),
        ) {
            schedule::Act::Hold => {
                if ask("aria2.forcePause", serde_json::json!([row.gid])).is_some() {
                    hold.push(row.gid.clone());
                }
            }
            schedule::Act::Release => {
                // Already running: only the hold bit is stale (Resume raced
                // allowed). Unpausing an active gid fails in aria2, so do not
                // gate the unhold on RPC success in that case.
                let needs_unpause = row.status == "paused";
                if !needs_unpause
                    || ask("aria2.unpause", serde_json::json!([row.gid])).is_some()
                {
                    unhold.push(row.gid.clone());
                }
            }
            // Somebody pressed Resume inside a shut window. That is an answer,
            // so the row stops being ours: we neither pause it again nor count
            // ourselves responsible for restarting it later.
            schedule::Act::Overridden => {
                overridden.insert(row.gid.clone());
                unhold.push(row.gid.clone());
            }
            schedule::Act::Leave => {}
        }
    }

    // An override answers one gated period (shut window / future start), not
    // every future one. Clear it once the row is actually allowed to run —
    // not merely when the daily window/`open` bit is true, or a resume of a
    // start-gated hold is forgotten and the next tick Holds again.
    overridden.retain(|gid| {
        known.contains(gid) && !schedule::allowed(gid, open, &saved.starts, now)
    });
    sched.set_overridden(overridden);
    sched.reconcile(&hold, &unhold, &spent, &saved.gone(&known));

    let working = !rows.is_empty();
    // Held rows are still work, so a stopped queue does not look empty.
    // Passing None also cancels a drain that was armed before Stop Queue.
    drain_tick(
        app,
        working,
        if queue_stopped {
            DoneAction::None
        } else {
            done_action
        },
    );
    true
}

/// Watches for the last unfinished download to land, then sleeps or shuts
/// the computer down. Armed only after this run has seen work, so a launch onto
/// an empty list does nothing.
struct DrainWatch {
    seen_work: Mutex<bool>,
    cancel: Mutex<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct DrainEvent {
    action: DoneAction,
    seconds: u32,
}

const DRAIN_GRACE_SECS: u32 = 30;

fn cancel_drain(watch: &DrainWatch) {
    if let Ok(mut slot) = watch.cancel.lock() {
        if let Some(flag) = slot.take() {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

fn drain_tick(app: &tauri::AppHandle, working: bool, action: DoneAction) {
    let Some(watch) = app.try_state::<DrainWatch>() else {
        return;
    };
    if action == DoneAction::None {
        cancel_drain(&watch);
        if let Ok(mut seen) = watch.seen_work.lock() {
            *seen = working;
        }
        return;
    }
    if working {
        cancel_drain(&watch);
        if let Ok(mut seen) = watch.seen_work.lock() {
            *seen = true;
        }
        return;
    }
    let armed = watch.seen_work.lock().map(|mut s| {
        let was = *s;
        *s = false;
        was
    }).unwrap_or(false);
    if !armed {
        return;
    }
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    if let Ok(mut slot) = watch.cancel.lock() {
        if let Some(old) = slot.replace(flag.clone()) {
            old.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let host = "This computer";
    let body = match action {
        DoneAction::Sleep => format!("{host} will sleep in 30 seconds."),
        DoneAction::Shutdown => format!("{host} will shut down in 30 seconds."),
        DoneAction::None => return,
    };
    let _ = app.emit("queue-drained", DrainEvent { action, seconds: DRAIN_GRACE_SECS });
    use tauri_plugin_notification::NotificationExt;
    let _ = app
        .notification()
        .builder()
        .title("Queue finished")
        .body(body)
        .show();
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(DRAIN_GRACE_SECS as u64));
        if flag.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        perform_done_action(action);
        if let Some(watch) = handle.try_state::<DrainWatch>() {
            if let Ok(mut slot) = watch.cancel.lock() {
                slot.take();
            }
        }
    });
}

fn perform_done_action(action: DoneAction) {
    match action {
        DoneAction::None => {}
        DoneAction::Sleep => {
            if Command::new("systemctl")
                .args(["suspend"])
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            {
                return;
            }
            let _ = Command::new("loginctl").args(["suspend"]).status();
        }
        DoneAction::Shutdown => {
            if Command::new("systemctl")
                .args(["poweroff"])
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            {
                return;
            }
            let _ = Command::new("loginctl").args(["poweroff"]).status();
        }
    }
}

// ── Video (yt-dlp) ───────────────────────────────────────────────────────
// aria2 downloads files; a video page is not a file. yt-dlp is what turns one
// into the other — it resolves a page into the actual media URLs, which aria2
// can then fetch in parallel like anything else.

/// How garia gets to yt-dlp, resolved once per launch.
struct Video {
    /// The 3 MB zipapp shipped in the bundle, if it made it there.
    zipapp: Option<PathBuf>,
    /// The command that actually runs — `None` until first asked. A failed
    /// resolution is never cached, so installing yt-dlp and asking again works
    /// without a relaunch.
    /// Kept with the version it answered, which is how resolution proved it
    /// runs — so launch asks yt-dlp once, not twice.
    resolved: Mutex<Option<(Vec<String>, String)>>,
    /// What the last successful look around found. Working it out costs three
    /// process launches, and Settings asks every time it opens.
    tools: Mutex<Option<VideoTools>>,
}

/// What the frontend needs to know before it offers a video download at all.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct VideoTools {
    /// yt-dlp's version string, or empty when there is no yt-dlp.
    version: String,
    /// "system" or "bundled" — worth saying, because a stale bundled copy is
    /// the likeliest reason a site stops working.
    source: String,
    /// Whether an ffmpeg was found. Without one, the qualities that arrive as
    /// separate video and audio streams cannot be offered.
    ffmpeg: bool,
    /// "bundled" or "system" — which of the two answered, or empty when
    /// neither did. The bundled one is a remux-only build, so a system ffmpeg
    /// showing up here means the sidecar went missing.
    ffmpeg_source: String,
}

/// One runtime tool row for the Settings → About sidecar list.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct SidecarTool {
    id: String,
    name: String,
    installed: bool,
    version: String,
    /// "bundled" or "system", or empty when no tool was found.
    source: String,
    path: String,
    /// Garia carries a copy, whether or not that is the one in use.
    shipped: bool,
}

/// One downloadable stream, trimmed to what the picker shows and what aria2
/// needs. yt-dlp's own JSON runs to 150 KB for a single YouTube video; almost
/// none of it survives this.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct VideoFormat {
    id: String,
    ext: String,
    /// "complete" — one file with both streams; "video" / "audio" — one half,
    /// which only means something paired with the other and an ffmpeg.
    kind: String,
    height: u64,
    fps: f64,
    /// Bitrate in kbit/s: total for video, audio-only for audio.
    bitrate: f64,
    /// Bytes, exact when the server said so and yt-dlp's estimate otherwise.
    filesize: u64,
    note: String,
    url: String,
    /// Ready for aria2's `header` option: "Name: Value" per entry. Some sites
    /// hand out URLs that only answer to the User-Agent they were minted for.
    headers: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct VideoInfo {
    title: String,
    uploader: String,
    /// Seconds. Zero for a live stream or when the site doesn't say.
    duration: f64,
    thumbnail: String,
    webpage_url: String,
    extractor: String,
    formats: Vec<VideoFormat>,
}

/// How many of a playlist's entries the picker will take. A channel can hold
/// thousands, and neither the JSON nor a list of thousands of checkboxes is
/// something to hand a dialog — the cap is said out loud rather than hidden.
const MAX_PLAYLIST_ENTRIES: usize = 300;

/// One video inside a playlist, as `--flat-playlist` reports it: enough to
/// list, and enough to probe when it is ticked. There are deliberately no
/// formats here — collecting them is what turns a playlist into minutes.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct PlaylistEntry {
    id: String,
    title: String,
    /// The page URL to probe if this entry is picked.
    url: String,
    /// Seconds, and often absent in a flat listing.
    duration: f64,
    uploader: String,
    thumbnail: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct PlaylistInfo {
    title: String,
    uploader: String,
    webpage_url: String,
    extractor: String,
    /// What the site says is in it, which can be more than `entries` holds:
    /// only the first `MAX_PLAYLIST_ENTRIES` are taken.
    total: u64,
    entries: Vec<PlaylistEntry>,
}

/// What a pasted page turned out to be. Both answers come from one yt-dlp
/// launch, which is why the probe asks rather than guessing from the URL:
/// `--no-playlist` still returns the single video for a watch link that
/// happens to carry a list, and `--flat-playlist` keeps a 200-video channel
/// from costing 200 extractions before the dialog says anything at all.
#[derive(Serialize, Clone, Debug)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Probe {
    Video(VideoInfo),
    Playlist(PlaylistInfo),
}

fn is_executable(path: &str) -> bool {
    Path::new(path).is_file()
}

/// Runs a command, killing it if it outstays `secs`. `Command` has no timeout
/// of its own, and a yt-dlp waiting on a site that never answers would
/// otherwise hang the probe until the app quits.
fn run_capped(
    program: &str,
    args: &[String],
    secs: u64,
) -> Result<std::process::Output, String> {
    run_capped_env(program, args, secs, &[])
}

fn run_capped_env(
    program: &str,
    args: &[String],
    secs: u64,
    env: &[(&str, &str)],
) -> Result<std::process::Output, String> {
    run_watched(program, args, secs, env, false)
}

/// Bumped when the Add dialog closes. A probe started before the bump is no
/// longer wanted, and yt-dlp reading a slow page can take a minute to say so.
static PROBES_CANCELLED: AtomicU64 = AtomicU64::new(0);

fn run_watched(
    program: &str,
    args: &[String],
    secs: u64,
    env: &[(&str, &str)],
    cancellable: bool,
) -> Result<std::process::Output, String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env {
        command.env(k, v);
    }
    let started = PROBES_CANCELLED.load(Ordering::SeqCst);
    let child = command
        .spawn()
        .map_err(|e| format!("could not run {program}: {e}"))?;

    let done = watchdog(child.id(), secs, cancellable.then_some(started));
    let output = child
        .wait_with_output()
        .map_err(|e| format!("{program} failed: {e}"));
    let _ = done.send(());
    output
}

/// Kills `pid` once `secs` have passed — or, given the cancel count a probe
/// started under, once that has moved — unless told first that it finished.
/// Being told is what stops it, so a run that ends on time can never have its
/// pid killed after the fact, when the number may belong to something else.
fn watchdog(pid: u32, secs: u64, cancel_from: Option<u64>) -> std::sync::mpsc::Sender<()> {
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(secs);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                break;
            }
            match done_rx.recv_timeout(left.min(Duration::from_millis(100))) {
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                _ => return,
            }
            if cancel_from.is_some_and(|n| PROBES_CANCELLED.load(Ordering::SeqCst) != n) {
                break;
            }
        }
        #[cfg(unix)]
        let _ = Command::new("kill").arg(pid.to_string()).status();
    });
    done_tx
}

/// ffmpeg with its own account of how far it has got: `-progress` writes
/// `out_time_us=` to stdout as it goes, and the inputs' durations are on
/// stderr before the first of those. The fraction goes to `on_progress`;
/// stderr comes back whole, for the error message.
fn run_ffmpeg_with_progress(
    ffmpeg: &str,
    args: &[String],
    secs: u64,
    mut on_progress: impl FnMut(f64),
) -> Result<std::process::Output, String> {
    use std::io::{BufRead, BufReader};

    let mut child = Command::new(ffmpeg)
        .args(["-progress", "pipe:1", "-nostats"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not run {ffmpeg}: {e}"))?;
    let done = watchdog(child.id(), secs, None);

    let total_us = std::sync::Arc::new(AtomicU64::new(0));
    let stderr = child.stderr.take();
    let seen = total_us.clone();
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        for line in stderr.map(BufReader::new).into_iter().flat_map(|r| r.lines()) {
            let Ok(line) = line else { break };
            if let Some(us) = ffmpeg_duration_us(&line) {
                seen.fetch_max(us, Ordering::SeqCst);
            }
            text.push_str(&line);
            text.push('\n');
        }
        text
    });

    for line in child.stdout.take().map(BufReader::new).into_iter().flat_map(|r| r.lines()) {
        let Ok(line) = line else { break };
        let Some(Ok(us)) = line.strip_prefix("out_time_us=").map(str::parse::<u64>) else {
            continue;
        };
        let total = total_us.load(Ordering::SeqCst);
        if total > 0 {
            on_progress((us as f64 / total as f64).clamp(0.0, 1.0));
        }
    }

    let status = child.wait().map_err(|e| format!("{ffmpeg} failed: {e}"));
    let _ = done.send(());
    let stderr = errors.join().unwrap_or_default().into_bytes();
    Ok(std::process::Output { status: status?, stdout: Vec::new(), stderr })
}

/// `  Duration: 00:03:21.45, start: 0.000000, bitrate: 128 kb/s` → µs.
/// A live input says `N/A`, which is no duration at all.
fn ffmpeg_duration_us(line: &str) -> Option<u64> {
    let rest = line.trim_start().strip_prefix("Duration: ")?;
    let clock = rest.split(',').next()?.trim();
    let mut parts = clock.split(':');
    let (h, m, s) = (parts.next()?, parts.next()?, parts.next()?);
    let secs = h.parse::<f64>().ok()? * 3600.0 + m.parse::<f64>().ok()? * 60.0 + s.parse::<f64>().ok()?;
    (secs > 0.0).then_some((secs * 1_000_000.0) as u64)
}

/// A yt-dlp the user installed themselves, newest-first in the sense that
/// matters: theirs is the one that gets updated when a site breaks.
fn system_ytdlp() -> Option<(Vec<String>, String)> {
    let mut candidates = vec!["yt-dlp".to_string()];
    candidates.extend([
        "/usr/bin/yt-dlp".to_string(),
        "/usr/local/bin/yt-dlp".to_string(),
    ]);

    for bin in candidates {
        if bin.contains('/') && !is_executable(&bin) {
            continue;
        }
        if let Some(version) = ytdlp_version(std::slice::from_ref(&bin)) {
            return Some((vec![bin], version));
        }
    }
    None
}

/// The bundled copy is a zipapp, so it needs an interpreter — and not just any
/// one: the version test is why this looks past the first python3 it finds.
fn python_for(zipapp: &Path) -> Option<(Vec<String>, String)> {
    let mut candidates = vec!["python3".to_string()];

    candidates.extend([
        "/usr/bin/python3".to_string(),
        "/usr/local/bin/python3".to_string(),
    ]);

    for python in candidates {
        if python.contains('/') && !is_executable(&python) {
            continue;
        }
        let ok = run_capped(
            &python,
            &["-c".to_string(), "import sys; sys.exit(0 if sys.version_info >= (3, 11) else 1)".to_string()],
            10,
        )
        .map(|o| o.status.success())
        .unwrap_or(false);
        if !ok {
            continue;
        }
        let cmd = vec![python, zipapp.display().to_string()];
        if let Some(version) = ytdlp_version(&cmd) {
            return Some((cmd, version));
        }
    }
    None
}

/// Doubles as the "does this actually work" test: a yt-dlp that cannot print
/// its own version is not one we should hand a URL to.
fn version_after(line: &str, needle: &str) -> Option<String> {
    let mut parts = line.split_whitespace();
    while let Some(part) = parts.next() {
        if part.eq_ignore_ascii_case(needle) {
            return parts.next().map(|s| s.to_string());
        }
    }
    None
}

fn ytdlp_version(cmd: &[String]) -> Option<String> {
    let mut args: Vec<String> = cmd[1..].to_vec();
    args.push("--version".to_string());
    let out = run_capped(&cmd[0], &args, 20).ok()?;
    if !out.status.success() {
        return None;
    }
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if v.is_empty() {
        None
    } else {
        Some(v)
    }
}

/// Resolution is cached, but only when it succeeded: a user who installs
/// yt-dlp and presses the button again should not have to relaunch.
fn resolve_ytdlp(video: &Video) -> Option<Vec<String>> {
    resolve_ytdlp_versioned(video).map(|(cmd, _)| cmd)
}

fn resolve_ytdlp_versioned(video: &Video) -> Option<(Vec<String>, String)> {
    if let Ok(guard) = video.resolved.lock() {
        if let Some(found) = guard.as_ref() {
            return Some(found.clone());
        }
    }

    let found = system_ytdlp().or_else(|| video.zipapp.as_deref().and_then(python_for));

    if let (Some(found), Ok(mut guard)) = (found.as_ref(), video.resolved.lock()) {
        *guard = Some(found.clone());
    }
    found
}

/// Where to look for ffmpeg, best first — the same order, and for the same
/// reasons, as `aria2c_candidates`. The sidecar sits next to the app binary
/// and is what a fresh install runs, so merging works with nothing installed.
/// The system copies stay as a fallback: they keep `tauri dev` working, and
/// they rescue a bundle whose sidecar went missing.
/// Each candidate carries where it came from, rather than that being read off
/// its position: `current_exe` can fail, and a list that then starts with the
/// machine's own ffmpeg would have Settings calling it the bundled one.
fn ffmpeg_candidates() -> Vec<(String, &'static str)> {
    let mut candidates = Vec::new();

    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        candidates.push((dir.join("ffmpeg").display().to_string(), "bundled"));
    }

    candidates.push(("ffmpeg".to_string(), "system"));

    candidates.extend([
        ("/usr/bin/ffmpeg".to_string(), "system"),
        ("/usr/local/bin/ffmpeg".to_string(), "system"),
    ]);

    candidates
}

fn ffmpeg_version(bin: &str) -> Option<String> {
    let out = run_capped(bin, &["-version".to_string()], 10).ok()?;
    if !out.status.success() {
        return None;
    }
    let first = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if first.is_empty() {
        return None;
    }
    version_after(&first, "version").or(Some(first))
}

fn ffmpeg_probe() -> Option<(String, &'static str, String)> {
    for (bin, origin) in ffmpeg_candidates() {
        if bin.contains('/') && !is_executable(&bin) {
            continue;
        }
        if let Some(version) = ffmpeg_version(&bin) {
            return Some((bin, origin, version));
        }
    }
    None
}

/// The first candidate that runs, paired with where it came from. Asking for
/// its version doubles as the "does this actually work" test, the same way it
/// does for yt-dlp: a sidecar that won't launch is not one to hand two files.
fn ffmpeg_found() -> Option<(String, &'static str)> {
    ffmpeg_probe().map(|(bin, origin, _)| (bin, origin))
}

fn ffmpeg_path() -> Option<String> {
    ffmpeg_found().map(|(bin, _)| bin)
}

fn video_tools_blocking(video: tauri::State<Video>) -> VideoTools {
    if let Ok(guard) = video.tools.lock() {
        if let Some(tools) = guard.as_ref() {
            return tools.clone();
        }
    }

    // Resolution already proved the command works by asking it its version;
    // this is the same answer, kept rather than asked for twice.
    let found = resolve_ytdlp_versioned(&video);
    let bundled = found.as_ref().map(|(c, _)| c.len() > 1).unwrap_or(false);
    let version = found.map(|(_, v)| v).unwrap_or_default();
    let ffmpeg = ffmpeg_found();
    let tools = VideoTools {
        version: version.clone(),
        source: if version.is_empty() {
            String::new()
        } else if bundled {
            "bundled".to_string()
        } else {
            "system".to_string()
        },
        ffmpeg: ffmpeg.is_some(),
        ffmpeg_source: ffmpeg.map(|(_, src)| src).unwrap_or_default().to_string(),
    };

    // A machine without yt-dlp can gain it through its package manager, and
    // Settings is where that message is read — so don't cache a "no". The same
    // goes for an ffmpeg the sidecar failed to be: the next look might find one.
    if !tools.version.is_empty() && tools.ffmpeg {
        if let Ok(mut guard) = video.tools.lock() {
            *guard = Some(tools.clone());
        }
    }
    tools
}

fn aria2c_candidates_with_origin() -> Vec<(String, &'static str)> {
    let mut c = Vec::new();

    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        c.push((dir.join("aria2c").display().to_string(), "bundled"));
    }

    c.push(("aria2c".to_string(), "system"));

    c.extend([
        ("/usr/bin/aria2c".to_string(), "system"),
        ("/bin/aria2c".to_string(), "system"),
        ("/snap/bin/aria2c".to_string(), "system"),
    ]);

    c
}

fn aria2c_version(bin: &str) -> Option<String> {
    let out = run_capped(bin, &["--version".to_string()], 10).ok()?;
    if !out.status.success() {
        return None;
    }
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(v) = version_after(line, "version") {
            return Some(v);
        }
        return Some(line.to_string());
    }
    None
}

fn aria2c_probe() -> Option<(String, &'static str, String)> {
    for (bin, origin) in aria2c_candidates_with_origin() {
        if bin.contains('/') && !Path::new(&bin).exists() {
            continue;
        }
        if let Some(version) = aria2c_version(&bin) {
            return Some((bin, origin, version));
        }
    }
    None
}

fn running_aria2_version(aria2: &Aria2) -> Option<String> {
    aria2_request(
        aria2.port,
        &aria2.secret(),
        "aria2.getVersion",
        serde_json::json!([]),
    )
    .ok()?
    .get("result")
    .and_then(|r| r.get("version"))
    .and_then(|v| v.as_str())
    .map(|v| v.to_string())
}

/// A sidecar in the folder of the app binary.
fn beside_garia(name: &str) -> bool {
    std::env::current_exe().is_ok_and(|exe| exe.with_file_name(name).is_file())
}

fn sidecar_tools_blocking(
    video: tauri::State<Video>,
    aria2: tauri::State<Aria2>,
) -> Vec<SidecarTool> {
    let aria2_probe = aria2c_probe();
    let aria2_version = running_aria2_version(&aria2)
        .or_else(|| aria2_probe.as_ref().map(|(_, _, v)| v.clone()))
        .unwrap_or_default();
    let aria2_path = aria2_probe
        .as_ref()
        .map(|(bin, _, _)| bin.clone())
        .unwrap_or_default();
    let aria2_source = aria2_probe
        .as_ref()
        .map(|(_, src, _)| src.to_string())
        .unwrap_or_default();

    let (ytdlp_cmd, ytdlp_version) = resolve_ytdlp_versioned(&video).unzip();
    let ytdlp_version = ytdlp_version.unwrap_or_default();
    let ytdlp_bundled = ytdlp_cmd.as_ref().map(|c| c.len() > 1).unwrap_or(false);
    let ytdlp_path = ytdlp_cmd
        .as_ref()
        .map(|cmd| {
            if ytdlp_bundled {
                cmd.get(1).cloned().unwrap_or_else(|| cmd.join(" "))
            } else {
                cmd.first().cloned().unwrap_or_default()
            }
        })
        .unwrap_or_default();

    let ffmpeg_info = ffmpeg_probe();
    let ffmpeg_version = ffmpeg_info
        .as_ref()
        .map(|(_, _, v)| v.clone())
        .unwrap_or_default();
    let ffmpeg_path = ffmpeg_info
        .as_ref()
        .map(|(bin, _, _)| bin.clone())
        .unwrap_or_default();
    let ffmpeg_source = ffmpeg_info
        .as_ref()
        .map(|(_, src, _)| src.to_string())
        .unwrap_or_default();

    vec![
        SidecarTool {
            id: "aria2".to_string(),
            name: "aria2".to_string(),
            installed: !aria2_version.is_empty(),
            version: aria2_version,
            source: aria2_source,
            path: aria2_path,
            shipped: beside_garia("aria2c"),
        },
        SidecarTool {
            id: "ffmpeg".to_string(),
            name: "ffmpeg".to_string(),
            installed: !ffmpeg_version.is_empty(),
            version: ffmpeg_version,
            source: ffmpeg_source,
            path: ffmpeg_path,
            shipped: beside_garia("ffmpeg"),
        },
        SidecarTool {
            id: "yt-dlp".to_string(),
            name: "yt-dlp".to_string(),
            installed: !ytdlp_version.is_empty(),
            version: ytdlp_version,
            source: if ytdlp_bundled {
                "bundled".to_string()
            } else if ytdlp_path.is_empty() {
                String::new()
            } else {
                "system".to_string()
            },
            path: ytdlp_path,
            shipped: video.zipapp.is_some(),
        },
    ]
}

fn as_str(v: &serde_json::Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn as_num(v: &serde_json::Value, key: &str) -> f64 {
    v.get(key).and_then(|x| x.as_f64()).unwrap_or(0.0)
}

/// The first of several keys that is actually filled in. Extractors disagree
/// about which one carries the name — `uploader` on one site, `channel` on the
/// next — and an empty string is the same as a missing key here.
fn as_str_any(v: &serde_json::Value, keys: &[&str]) -> String {
    for key in keys {
        let found = as_str(v, key);
        if !found.is_empty() {
            return found;
        }
    }
    String::new()
}

/// aria2 wants headers as "Name: Value" lines. yt-dlp hands them over as an
/// object, and for some sites they are not optional — a URL minted for one
/// User-Agent is a 403 for any other.
fn header_lines(f: &serde_json::Value) -> Vec<String> {
    let Some(map) = f.get("http_headers").and_then(|h| h.as_object()) else {
        return Vec::new();
    };
    map.iter()
        .filter_map(|(k, v)| v.as_str().map(|v| format!("{k}: {v}")))
        .collect()
}

/// Which of the three kinds a format is — and the reason a missing codec field
/// counts as "complete" rather than as a half: plenty of extractors simply
/// don't report codecs for a plain file, and dropping those would throw away
/// the one format the site offers.
fn format_kind(f: &serde_json::Value) -> &'static str {
    let vcodec = f.get("vcodec").and_then(|x| x.as_str());
    let acodec = f.get("acodec").and_then(|x| x.as_str());
    match (vcodec, acodec) {
        (Some("none"), Some("none")) => "none",
        (Some("none"), _) => "audio",
        (_, Some("none")) => "video",
        _ => "complete",
    }
}

fn video_probe_blocking(
    video: tauri::State<Video>,
    settings: tauri::State<SettingsState>,
    url: String,
) -> Result<Probe, String> {
    let Some(cmd) = resolve_ytdlp(&video) else {
        return Err("no-ytdlp".to_string());
    };

    let current = settings
        .current
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default();

    let mut args: Vec<String> = cmd[1..].to_vec();
    args.extend([
        "-J".to_string(),
        // Still a preference for the single video: a watch link that carries
        // a list is the video someone was watching, not the list.
        "--no-playlist".to_string(),
        // And when the URL really is a playlist, stop at the listing. The
        // formats come later, one probe per entry that gets ticked — a
        // playlist's entries do not all offer the same qualities, so there is
        // no one answer to collect here anyway.
        "--flat-playlist".to_string(),
        "--playlist-end".to_string(),
        MAX_PLAYLIST_ENTRIES.to_string(),
        "--no-warnings".to_string(),
        "--no-progress".to_string(),
    ]);
    // The same jar aria2 loads at launch. Probes read it immediately — no
    // restart — so a logged-in watch page can be listed without a relaunch.
    let cookie = current.cookie_file.trim();
    if !cookie.is_empty() && std::path::Path::new(cookie).is_file() {
        args.push("--cookies".to_string());
        args.push(cookie.to_string());
    }
    // After `--` nothing is an option, whatever it starts with.
    args.push("--".to_string());
    args.push(url);

    let env = ytdlp_proxy_env(&current);
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let out = run_watched(&cmd[0], &args, 120, &env, true)?;
    if !out.status.success() {
        // yt-dlp's own diagnosis is better than anything we could write: it
        // knows the difference between a private video, a login wall, and a
        // page with no media on it at all.
        let stderr = String::from_utf8_lossy(&out.stderr);
        let reason = stderr
            .lines()
            .rev()
            .find(|l| l.contains("ERROR:"))
            .map(|l| l.trim().trim_start_matches("ERROR:").trim())
            .map(|l| l.split(". See ").next().unwrap_or(l).trim().to_string())
            .unwrap_or_else(|| "yt-dlp could not read that page".to_string());
        return Err(reason);
    }

    let root: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("could not read what yt-dlp returned: {e}"))?;

    trim_probe(&root)
}

/// A thumbnail, wherever the extractor put it. A flat entry carries a
/// `thumbnails` list and no `thumbnail`, and the list runs worst-first — which
/// is the end to take for something rendered at 96 pixels wide.
fn thumbnail_of(v: &serde_json::Value) -> String {
    let direct = as_str(v, "thumbnail");
    if !direct.is_empty() {
        return direct;
    }
    v.get("thumbnails")
        .and_then(|t| t.as_array())
        .and_then(|t| t.first())
        .map(|t| as_str(t, "url"))
        .unwrap_or_default()
}

/// Which of the two a page is. Splitting here rather than inside `trim_info`
/// keeps the single-video parser honest: it is only ever handed a video.
fn trim_probe(root: &serde_json::Value) -> Result<Probe, String> {
    if root.get("_type").and_then(|t| t.as_str()) == Some("playlist") {
        trim_playlist(root).map(Probe::Playlist)
    } else {
        trim_info(root).map(Probe::Video)
    }
}

/// A playlist as the picker needs it: a line per entry, and the page URL to
/// come back to for each one.
fn trim_playlist(root: &serde_json::Value) -> Result<PlaylistInfo, String> {
    let empty = Vec::new();
    let raw = root
        .get("entries")
        .and_then(|e| e.as_array())
        .unwrap_or(&empty);

    let mut entries: Vec<PlaylistEntry> = Vec::new();
    let mut nested = 0usize;
    for e in raw {
        // A channel's front page is a playlist of playlists — its tabs. There
        // is nothing to download in one of those, and walking into them is a
        // different feature from listing videos.
        if e.get("_type").and_then(|t| t.as_str()) == Some("playlist") {
            nested += 1;
            continue;
        }
        let url = as_str_any(e, &["url", "webpage_url"]);
        if url.is_empty() {
            continue;
        }
        entries.push(PlaylistEntry {
            id: as_str(e, "id"),
            title: as_str(e, "title"),
            url,
            duration: as_num(e, "duration"),
            uploader: as_str_any(e, &["uploader", "channel", "creator"]),
            thumbnail: thumbnail_of(e),
        });
        if entries.len() == MAX_PLAYLIST_ENTRIES {
            break;
        }
    }

    if entries.is_empty() {
        return Err(if nested > 0 {
            "that page lists playlists rather than videos — open the one you want and paste that"
                .to_string()
        } else {
            "that playlist has nothing in it".to_string()
        });
    }

    // The site's own count when it gives one, so a capped listing can say what
    // it is missing. A count smaller than what arrived is not a count.
    let total = root
        .get("playlist_count")
        .and_then(|c| c.as_u64())
        .filter(|c| *c as usize >= entries.len())
        .unwrap_or(entries.len() as u64);

    Ok(PlaylistInfo {
        title: as_str(root, "title"),
        uploader: as_str_any(root, &["uploader", "channel", "creator"]),
        webpage_url: as_str(root, "webpage_url"),
        extractor: as_str(root, "extractor_key"),
        total,
        entries,
    })
}

/// Everything yt-dlp's 150 KB of JSON becomes: a handful of streams aria2 can
/// actually fetch, in the order the picker lists them.
fn trim_info(info: &serde_json::Value) -> Result<VideoInfo, String> {
    let empty = Vec::new();
    let raw = info
        .get("formats")
        .and_then(|f| f.as_array())
        .unwrap_or(&empty);

    let mut formats: Vec<VideoFormat> = Vec::new();
    for f in raw {
        // aria2 fetches files over HTTP. A segmented stream — HLS, DASH — is a
        // playlist of thousands of pieces, and handing one to aria2 downloads
        // the playlist rather than the video.
        let protocol = as_str(f, "protocol");
        if protocol != "https" && protocol != "http" {
            continue;
        }
        let url = as_str(f, "url");
        if url.is_empty() {
            continue;
        }
        let kind = format_kind(f);
        if kind == "none" {
            continue;
        }

        let filesize = f
            .get("filesize")
            .and_then(|x| x.as_f64())
            .or_else(|| f.get("filesize_approx").and_then(|x| x.as_f64()))
            .unwrap_or(0.0);

        let bitrate = if kind == "audio" {
            as_num(f, "abr")
        } else {
            let tbr = as_num(f, "tbr");
            if tbr > 0.0 { tbr } else { as_num(f, "vbr") }
        };

        formats.push(VideoFormat {
            id: as_str(f, "format_id"),
            ext: as_str(f, "ext"),
            kind: kind.to_string(),
            height: as_num(f, "height") as u64,
            fps: as_num(f, "fps"),
            bitrate,
            filesize: filesize.max(0.0) as u64,
            note: as_str(f, "format_note"),
            url,
            headers: header_lines(f),
        });
    }

    // Best first, and by the thing the row is labelled with: pixels for
    // anything with a picture, bitrate for sound.
    formats.sort_by(|a, b| {
        b.height
            .cmp(&a.height)
            .then(b.bitrate.partial_cmp(&a.bitrate).unwrap_or(std::cmp::Ordering::Equal))
            .then(b.filesize.cmp(&a.filesize))
    });

    // Nothing aria2 can fetch is a different answer from "no video here", and
    // the frontend says so differently.
    if formats.is_empty() && raw.is_empty() {
        return Err("that page has no video on it".to_string());
    }

    Ok(VideoInfo {
        title: as_str(info, "title"),
        uploader: as_str_any(info, &["uploader", "channel", "creator"]),
        duration: as_num(info, "duration"),
        thumbnail: thumbnail_of(info),
        webpage_url: as_str(info, "webpage_url"),
        extractor: as_str(info, "extractor_key"),
        formats,
    })
}

/// The last step of a merged download: two files aria2 fetched in parallel,
/// stitched into one. `-c copy` means no re-encoding — this is a container
/// rewrite, seconds for a feature-length video, and the picture and sound come
/// out bit-identical to what was downloaded.
fn mux_video_blocking(
    app: tauri::AppHandle,
    video_path: String,
    audio_path: String,
    out_path: String,
) -> Result<String, String> {
    let ffmpeg = ffmpeg_path().ok_or_else(|| "no-ffmpeg".to_string())?;

    for p in [&video_path, &audio_path] {
        if !Path::new(p).is_file() {
            return Err(format!("{p} is not there any more"));
        }
    }

    let mut args = vec![
        "-y".to_string(),
        "-i".to_string(),
        video_path.clone(),
        "-i".to_string(),
        audio_path.clone(),
        "-c".to_string(),
        "copy".to_string(),
    ];
    // Puts the index at the front so the file plays before it has been read to
    // the end. MP4 only — the other containers keep theirs there anyway.
    if out_path.ends_with(".mp4") || out_path.ends_with(".m4v") {
        args.extend(["-movflags".to_string(), "+faststart".to_string()]);
    }
    args.push(out_path.clone());

    // The row says how far along it is. A long film can take a minute to
    // rewrite, and a full bar that says "Merging" for a minute looks stuck.
    let out = run_ffmpeg_with_progress(&ffmpeg, &args, 900, |fraction| {
        let _ = app.emit(
            "mux-progress",
            serde_json::json!({ "outPath": out_path, "fraction": fraction }),
        );
    })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let reason = stderr
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("ffmpeg could not merge the two files")
            .trim()
            .to_string();
        let _ = fs::remove_file(&out_path);
        return Err(reason);
    }

    // The halves have served their purpose. Trash rather than unlink, for the
    // same reason deleting a download does.
    for p in [&video_path, &audio_path] {
        let _ = trash::delete(Path::new(p));
    }

    Ok(out_path)
}

// ── Preview ──────────────────────────────────────────────────────────────
// A download that arrives from the front is a playable file long before it is
// a finished one. What stops it being playable is never the missing tail — it
// is the container's index, which some formats keep at the end of the file.

/// Containers that carry an index the player has to find before it can start.
/// Everything else garia downloads — Matroska, WebM, Ogg, MPEG-TS, a raw MP3 —
/// is built to be read from the first byte, so having some of it is enough.
const INDEXED_EXTS: [&str; 5] = ["mp4", "m4v", "m4a", "mov", "3gp"];

/// Below this there is not enough of anything for a player to make sense of,
/// whatever the container. A quarter of a megabyte is a few seconds of audio
/// and rather less video, and it is smaller than one aria2 piece.
const PREVIEW_FLOOR: u64 = 256 * 1024;

/// What the panel says about opening a half-downloaded file, and whether it
/// offers to.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct PreviewState {
    ready: bool,
    /// Why not, in the panel's own words — empty once it is ready, because
    /// then the panel has the number to show instead.
    reason: String,
}

impl PreviewState {
    fn no(reason: &str) -> Self {
        Self { ready: false, reason: reason.to_string() }
    }
}

/// Walks the top-level boxes of an ISO base media file looking for `moov` —
/// the index, without which a player has no idea what is in the file or where.
/// `limit` is how far into the file the bytes have actually arrived: reading a
/// box header past it would be reading a hole aria2 has not filled in yet.
fn moov_within<R: Read + Seek>(src: &mut R, limit: u64) -> bool {
    let mut offset = 0u64;
    // A real file has a handful of top-level boxes. The cap is so a corrupt
    // one — or one whose header lands on a hole that reads as zeroes — cannot
    // walk forever.
    for _ in 0..64 {
        if offset.saturating_add(8) > limit || src.seek(SeekFrom::Start(offset)).is_err() {
            return false;
        }
        let mut head = [0u8; 8];
        if src.read_exact(&mut head).is_err() {
            return false;
        }
        let kind = &head[4..8];
        let mut size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as u64;
        let mut header = 8u64;

        if size == 1 {
            // The 32-bit field is an escape: the real size is the eight bytes
            // after the type. This is how an mdat larger than 4 GB is written.
            if offset.saturating_add(16) > limit {
                return false;
            }
            let mut ext = [0u8; 8];
            if src.read_exact(&mut ext).is_err() {
                return false;
            }
            size = u64::from_be_bytes(ext);
            header = 16;
        } else if size == 0 {
            // "To the end of the file" — so nothing follows it to go looking for.
            return kind == b"moov";
        }

        if size < header {
            return false;
        }
        if kind == b"moov" {
            // Finding where it starts is not enough; a player reads all of it.
            return offset.saturating_add(size) <= limit;
        }
        offset = offset.saturating_add(size);
    }
    false
}

/// Whether the bytes that have arrived are worth opening — asked of the file
/// on disk, not of aria2, because aria2 knows how much has arrived and nothing
/// at all about what a player needs.
///
/// `ready_bytes` is the contiguous run from the front of the file, which the
/// panel works out from aria2's piece bitfield. A download can be 90% complete
/// and have none of it.
fn preview_state_blocking(path: String, ready_bytes: u64) -> PreviewState {
    let file = Path::new(&path);
    let Ok(meta) = fs::metadata(file) else {
        return PreviewState::no("Nothing has been written to disk yet.");
    };
    // aria2 preallocates, so the file is full-size from the first second and
    // its length says nothing. It is still the ceiling on what can be read.
    let ready = ready_bytes.min(meta.len());
    if ready < PREVIEW_FLOOR {
        return PreviewState::no("Not enough of the front of the file has arrived to play.");
    }

    let ext = file
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !INDEXED_EXTS.contains(&ext.as_str()) {
        return PreviewState { ready: true, reason: String::new() };
    }

    let Ok(mut handle) = fs::File::open(file) else {
        return PreviewState::no("The file could not be opened.");
    };
    if moov_within(&mut handle, ready) {
        PreviewState { ready: true, reason: String::new() }
    } else {
        PreviewState::no(
            "Its index hasn't arrived. Some MP4s keep it at the end of the file, \
             and those only play once the download finishes.",
        )
    }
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

/// Where to look for aria2c, best first. The sidecar sits next to the app
/// binary and is what a fresh install runs.
/// The system copies stay as a fallback: they keep `tauri dev` working, and
/// they rescue a bundle whose sidecar went missing.
fn aria2c_candidates() -> Vec<String> {
    aria2c_candidates_with_origin()
        .into_iter()
        .map(|(bin, _)| bin)
        .collect()
}

/// Everything aria2 is started with. A Vec rather than an array because one
/// of them is conditional: `--seed-time=0` does not mean "no time limit", it
/// means "never seed", so the option has to be absent rather than zero.
///
/// Any account on the machine can read a command line, so no secret is here.
/// Those are in `aria2_conf`.
fn aria2_args(
    port: u16,
    conf_file: &Path,
    session_file: &Path,
    netrc_file: &Path,
    settings: &Settings,
) -> Vec<String> {
    let mut args = vec![
        format!("--conf-path={}", conf_file.display()),
        "--enable-rpc".to_string(),
        format!("--rpc-max-request-size={RPC_MAX_REQUEST}"),
        // The one line that decides whether this socket is the machine's or
        // the network's. aria2 offers no middle setting — there is no "listen
        // on this interface only" for the RPC port — so it is all or loopback.
        format!("--rpc-listen-all={}", settings.remote_control),
        format!("--rpc-listen-port={port}"),
        "--quiet=true".to_string(),
        format!("--dir={}", settings.download_dir),
        // The user's settings, applied from the first second. The first two are
        // also pushed into a running aria2 by save_settings.
        format!(
            "--max-concurrent-downloads={}",
            settings.max_concurrent_downloads
        ),
        format!(
            "--max-overall-download-limit={}",
            settings.max_overall_download_limit
        ),
        // Seeding is the half of a torrent that happens after the download, and
        // aria2 will not change either of these on a download that is already
        // running — so they are set here, and again on each torrent as it is
        // added, rather than pushed at a running process.
        format!("--seed-ratio={}", settings.seed_ratio),
        // Without these, aria2 opens a single connection per download —
        // the multi-segment speed-up people install a download manager
        // for never happens.
        "--continue=true".to_string(),
        "--max-connection-per-server=16".to_string(),
        "--split=16".to_string(),
        "--min-split-size=1M".to_string(),
        // Unfinished and queued downloads survive a quit: aria2 writes
        // them here and reads them back on the next launch.
        format!("--save-session={}", session_file.display()),
        "--save-session-interval=30".to_string(),
        format!("--input-file={}", session_file.display()),
    ];
    if settings.seed_time_minutes > 0 {
        args.push(format!("--seed-time={}", settings.seed_time_minutes));
    }

    // The two credentials aria2 will only take at launch. Both are named here
    // and nowhere else: measured against aria2 1.37, `load-cookies` sent to
    // `changeGlobalOption` or carried on `addUri` is accepted, answers OK, and
    // loads nothing — and netrc is read once, so a login saved after this
    // process started is not one it knows about. That is why saving a login
    // restarts aria2 rather than pushing anything at it.
    if netrc_file.is_file() {
        // Only when there is one. Without this, garia would be overriding the
        // user's own ~/.netrc with an empty file on every machine.
        args.push(format!("--netrc-path={}", netrc_file.display()));
    }
    if !settings.cookie_file.is_empty() {
        args.push(format!("--load-cookies={}", settings.cookie_file));
    }
    if proxy_address(settings).is_some() && !settings.proxy_no_proxy.is_empty() {
        args.push(format!("--no-proxy={}", settings.proxy_no_proxy));
    }
    args
}

/// The configuration file aria2 starts with: the user's own, which naming
/// another one would switch off, and then Garia's secrets.
fn aria2_conf(users: &[u8], secret: &str, settings: &Settings) -> Vec<u8> {
    let mut ours = format!("rpc-secret={secret}\n");
    let mut replaced = vec!["rpc-secret"];
    if let Some(proxy) = proxy_url(settings) {
        ours.push_str(&format!("all-proxy={proxy}\n"));
        // Either of these would override the login inside the address.
        replaced.extend(["all-proxy", "all-proxy-user", "all-proxy-passwd"]);
    }
    let mut conf = Vec::new();
    for line in users.split(|b| *b == b'\n') {
        let key = line.split(|b| *b == b'=').next().unwrap_or_default();
        if !replaced.iter().any(|r| key.trim_ascii() == r.as_bytes()) {
            conf.extend_from_slice(line);
            conf.push(b'\n');
        }
    }
    conf.extend_from_slice(ours.as_bytes());
    conf
}

/// The file aria2 would have read by itself, looked for where it looks.
fn users_aria2_conf() -> Vec<u8> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    let old = home.join(".aria2/aria2.conf");
    let file = if old.exists() {
        old
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .unwrap_or_else(|| home.join(".config"))
            .join("aria2/aria2.conf")
    };
    fs::read(file).unwrap_or_default()
}

/// A line that stays with the URI above it. aria2's reader (`UriListParser`)
/// does this for a leading space or tab, and also skips blanks and `#`
/// comments without starting a new download. A `key=value` option belongs to
/// that same download even when the leading space is missing: splitting on
/// every non-indented line would keep the stray record's `gid` and `dir`
/// after the `[METADATA]….torrent` URI was removed.
fn continues_session_record(body: &str) -> bool {
    if body.is_empty() || body.starts_with([' ', '\t']) {
        return true;
    }
    let rest = body.trim_start_matches([' ', '\t']);
    if rest.is_empty() || rest.starts_with('#') {
        return true;
    }
    if session_uri_line(rest) {
        return false;
    }
    session_option_line(rest)
}

/// The first line of a session record: one download, URIs separated by tabs.
fn session_uri_line(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("magnet:")
        || lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("ftp://")
        || lower.starts_with("ftps://")
        || lower.starts_with("sftp://")
        || lower.starts_with("file://")
    {
        return true;
    }
    let b = t.as_bytes();
    if b[0] == b'/' || b[0] == b'\\' || t.starts_with("./") || t.starts_with("../") {
        return true;
    }
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

/// `gid=…`, `dir=…`, and the other `key=value` lines a session hangs off a URI.
fn session_option_line(text: &str) -> bool {
    let Some((key, _)) = text.split_once('=') else {
        return false;
    };
    let mut bytes = key.bytes();
    match bytes.next() {
        Some(b) if b.is_ascii_alphabetic() => {}
        _ => return false,
    }
    bytes.all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn session_uris(uri_line: &str) -> Vec<&str> {
    uri_line
        .trim()
        .split('\t')
        .map(str::trim)
        .filter(|uri| !uri.is_empty())
        .collect()
}

/// The URI line of a record aria2 saved for the metadata download itself:
/// every source is a `[METADATA]….torrent` file. A magnet, an HTTP file, or a
/// line that only mentions that name in an option is a different download.
fn stray_metadata_uri_line(uri_line: &str) -> bool {
    let uris = session_uris(uri_line);
    !uris.is_empty() && uris.iter().copied().all(is_metadata_torrent_uri)
}

fn is_metadata_torrent_uri(uri: &str) -> bool {
    let bare = uri.trim();
    if bare.is_empty() {
        return false;
    }
    let lower = bare.to_ascii_lowercase();
    if lower.starts_with("magnet:") {
        return false;
    }
    let path = bare.split(['?', '#']).next().unwrap_or(bare);
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let name_lower = name.to_ascii_lowercase();
    let torrent = name_lower.ends_with(".torrent") || name_lower.ends_with("%2etorrent");
    torrent
        && (name.starts_with("[METADATA]") || name_lower.starts_with("%5bmetadata%5d"))
}

/// Drop a session record whose URI line is only aria2's `[METADATA]….torrent`
/// file. The magnet the metadata belongs to is a different record and stays.
/// aria2 already skips a download that has `followedBy` when it writes the
/// session; this drops a leftover an older run saved on its own.
fn strip_metadata_session(text: &str) -> String {
    if !text.contains("[METADATA]")
        && !text.contains("%5BMETADATA%5D")
        && !text.contains("%5bMETADATA%5d")
    {
        return text.to_string();
    }
    let mut out = String::new();
    let mut record: Vec<&str> = Vec::new();
    let mut uri_line: Option<&str> = None;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        if uri_line.is_some() && !continues_session_record(body) {
            write_session_record(&mut out, &record, uri_line);
            record.clear();
            uri_line = None;
        }
        if uri_line.is_none() && !continues_session_record(body) {
            uri_line = Some(body);
        }
        record.push(line);
    }
    write_session_record(&mut out, &record, uri_line);
    out
}

fn write_session_record(out: &mut String, record: &[&str], uri_line: Option<&str>) {
    if uri_line.is_some_and(stray_metadata_uri_line) {
        return;
    }
    for line in record {
        out.push_str(line);
    }
}

fn sanitize_session_file(path: &Path) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let next = strip_metadata_session(&text);
    if next == text {
        return;
    }
    if let Err(e) = private_file::write(path, next) {
        eprintln!("[garia] Could not update {}: {e}", path.display());
    }
}

fn spawn_aria2(
    port: u16,
    secret: &str,
    session_file: &Path,
    netrc_file: &Path,
    settings: &Settings,
) -> Option<Child> {
    sanitize_session_file(session_file);
    let conf_file = session_file.with_file_name("aria2.conf");
    let conf = aria2_conf(&users_aria2_conf(), secret, settings);
    if let Err(e) = private_file::write(&conf_file, conf) {
        eprintln!("[garia] Could not write {}: {e}", conf_file.display());
        return None;
    }
    for bin in aria2c_candidates() {
        if bin.contains('/') && !Path::new(&bin).exists() {
            continue;
        }

        let child = Command::new(&bin)
            .args(aria2_args(port, &conf_file, session_file, netrc_file, settings))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();

        match child {
            Ok(child) => {
                eprintln!("[garia] Started aria2c via {bin}");
                return Some(child);
            }
            Err(e) => {
                // If the binary isn't found in PATH, trying the next candidate may help.
                eprintln!("[garia] Failed to start aria2c via {bin}: {e}");
            }
        }
    }

    None
}

/// Credentials are launch-time state in aria2 — a netrc and a cookie jar are
/// both read once, when it starts — so changing one means starting it again.
/// That is the same move as quitting and relaunching garia, which already
/// resumes every unfinished download mid-file from the session file, so this
/// borrows it whole: ask aria2 to write the session, stop it, start it on the
/// same port with the same secret, and wait until it answers before saying so.
/// `next_secret` is the one case where the process that comes back is not the
/// one that went away: turning remote control on or off changes the token as
/// well as the socket. It is swapped in *after* the old aria2 has written its
/// session and been killed — asking the running one to save with a token it
/// has never seen is an Unauthorized and a lost queue.
fn restart_aria2(
    aria2: &Aria2,
    history: &history::History,
    settings: &Settings,
    next_secret: Option<String>,
) -> Result<(), String> {
    let _down = aria2.restarting.write().unwrap_or_else(|e| e.into_inner());

    // The next aria2 starts with an empty stopped list.
    record_finished(aria2, history, None);

    // kill() is a SIGKILL and aria2 would never get to write the session.
    if let Err(e) = aria2_request(
        aria2.port,
        &aria2.secret(),
        "aria2.saveSession",
        serde_json::json!([]),
    ) {
        eprintln!("[garia] Could not save the aria2 session before restarting: {e}");
    }

    let mut guard = aria2
        .child
        .lock()
        .map_err(|_| "the aria2 process is in an unknown state".to_string())?;
    if let Some(mut child) = guard.take() {
        let _ = child.kill();
        let _ = child.wait();
    }

    if let Some(next) = next_secret {
        *aria2
            .secret
            .lock()
            .map_err(|_| "the aria2 secret is in an unknown state".to_string())? = next;
    }
    let secret = aria2.secret();

    // The port it just let go of is the port it is about to take back, and a
    // just-killed process can hold it a moment longer than it takes to ask.
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        let Some(child) =
            spawn_aria2(aria2.port, &secret, &aria2.session, &aria2.netrc, settings)
        else {
            return Err("no aria2c to start".to_string());
        };
        let pid = child.id();
        *guard = Some(child);

        // Spawning is not binding: an aria2 that cannot have the port exits a
        // moment later, so the proof is that it answers.
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if aria2_request(
                aria2.port,
                &secret,
                "aria2.getVersion",
                serde_json::json!([]),
            )
            .is_ok()
            {
                if let Err(e) = fs::write(&aria2.pid_file, pid.to_string()) {
                    eprintln!("[garia] Could not record the aria2c pid: {e}");
                }
                return Ok(());
            }
        }

        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    Err("aria2 did not come back — quit and reopen garia".to_string())
}

/// `kill`, a logout, and Ctrl+C in a terminal all mean Quit. The default is to
/// die on the spot, which leaves aria2c downloading with nothing to show it.
fn quit_on_signals(app: &tauri::AppHandle) {
    use tokio::signal::unix::{signal, SignalKind};
    for kind in [
        SignalKind::terminate(),
        SignalKind::interrupt(),
        SignalKind::hangup(),
    ] {
        // Listening starts here rather than when the task first runs.
        match tauri::async_runtime::block_on(async { signal(kind) }) {
            Ok(mut arrived) => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    if arrived.recv().await.is_some() {
                        app.exit(0);
                    }
                });
            }
            Err(e) => eprintln!("[garia] Could not listen for signal {kind:?}: {e}"),
        }
    }
}

/// A force-quit or a crash leaves aria2c running: it outlives the app, keeps
/// the RPC port, and answers the next launch with the previous run's secret.
/// The pid we wrote at spawn is how we recognise our own leftovers — and only
/// our own, so an aria2 the user runs themselves is never touched.
/// Returns whether it stopped one, so the port pick knows to wait for it.
fn reap_orphan(pid_file: &Path) -> bool {
    let Ok(text) = fs::read_to_string(pid_file) else {
        return false;
    };
    let Ok(pid) = text.trim().parse::<u32>() else {
        let _ = fs::remove_file(pid_file);
        return false;
    };

    #[allow(unused_mut)]
    let mut stopped = false;
    #[cfg(unix)]
    {
        let still_aria2 = Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", "comm="])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains("aria2c"))
            .unwrap_or(false);

        if still_aria2 {
            // SIGTERM, not SIGKILL: aria2 writes its session on the way out.
            let _ = Command::new("kill").arg(pid.to_string()).status();
            stopped = true;
            eprintln!("[garia] Stopped an orphaned aria2c (pid {pid}) from a previous run");

            // It still holds the RPC port until it's actually gone, and the
            // new instance is about to ask for that port back.
            for _ in 0..40 {
                let gone = Command::new("ps")
                    .args(["-p", &pid.to_string()])
                    .output()
                    .map(|o| !o.status.success())
                    .unwrap_or(true);
                if gone {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
    }

    let _ = fs::remove_file(pid_file);
    stopped
}

/// aria2's conventional port, unless something else holds it — a second garia,
/// or an aria2 the user runs themselves. Losing that race used to mean aria2
/// exited on startup and the app sat there reporting "unreachable".
///
/// Only an orphan we just stopped is worth waiting for: it is about to let go
/// of 6800, and remote clients are configured for 6800. Anything else holding
/// the port will not let go, and a retry loop there only delays the window.
fn pick_port(reaped_orphan: bool) -> u16 {
    let tries = if reaped_orphan { 20 } else { 1 };
    pick_available_port(DEFAULT_RPC_PORT, tries)
}

fn pick_available_port(preferred: u16, tries: u32) -> u16 {
    for attempt in 0..tries {
        if TcpListener::bind(("127.0.0.1", preferred)).is_ok() {
            return preferred;
        }
        if attempt + 1 < tries {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or(preferred)
}

/// `--input-file` is an error when the path doesn't exist, so the first launch
/// has to leave an empty one behind for aria2 to read.
fn session_path(dir: &Path) -> PathBuf {
    let path = dir.join("session.txt");
    if !path.exists() {
        if let Err(e) = private_file::write(&path, "") {
            eprintln!("[garia] Could not create {}: {e}", path.display());
        }
    }
    path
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
            quit_on_signals(app.handle());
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
            if let Err(e) = private_file::close_dir(&dir) {
                eprintln!("[garia] Could not create {}: {e}", dir.display());
            }

            let pid_file = dir.join("aria2.pid");
            let reaped_orphan = reap_orphan(&pid_file);

            let settings_file = dir.join("settings.json");
            let mut settings = read_settings(&settings_file);
            settings.proxy_password = read_proxy_passwd(&proxy_passwd_path(&settings_file));

            let logins_file = dir.join("logins.json");
            let netrc_file = dir.join("netrc");
            let file_priorities_file = dir.join("file-priorities.json");
            let saved_logins = logins::read(&logins_file);
            let saved_file_priorities = file_priorities::read(&file_priorities_file);
            // The netrc is derived, so it is rebuilt at every launch rather
            // than trusted: a store edited by hand, or one written by a build
            // that stored passwords differently, still ends up with an aria2
            // that reads exactly what garia holds.
            if let Err(e) = logins::write_netrc(&netrc_file, &saved_logins) {
                eprintln!("[garia] Could not write {}: {e}", netrc_file.display());
            }

            // A launch with remote control already on picks up the token the
            // devices were paired against; every other launch gets one that
            // has never been written down.
            let remote_secret_file = dir.join("remote-secret");
            let secret = if settings.remote_control {
                remote_secret(&remote_secret_file)
            } else {
                let _ = fs::remove_file(&remote_secret_file);
                random_secret()
            };
            let session = session_path(&dir);
            let sched = schedule::Schedule::new(schedule::state_file(&dir));
            hold_before_start(&session, &sched, &settings);
            let port = pick_port(reaped_orphan);
            let child = spawn_aria2(port, &secret, &session, &netrc_file, &settings);

            match &child {
                Some(c) => {
                    if let Err(e) = fs::write(&pid_file, c.id().to_string()) {
                        eprintln!("[garia] Could not record the aria2c pid: {e}");
                    }
                }
                None => eprintln!(
                    "[garia] No aria2c found — the bundled one is missing and none is installed. \
                 Build it with: npm run sidecar"
                ),
            }

            app.manage(Aria2 {
                child: Mutex::new(child),
                secret: Mutex::new(secret),
                port,
                pid_file,
                session,
                netrc: netrc_file.clone(),
                remote_secret: remote_secret_file,
                calls: tokio::sync::Semaphore::new(RPC_CONCURRENCY),
                restarting: RwLock::new(()),
            });
            app.manage(SettingsState {
                file: settings_file,
                current: Mutex::new(settings),
            });
            app.manage(LoginsState {
                file: logins_file,
                netrc: netrc_file,
                current: Mutex::new(saved_logins),
            });
            app.manage(FilePrioritiesState {
                file: file_priorities_file,
                current: Mutex::new(saved_file_priorities),
            });

            // The bundled zipapp. Missing it is not fatal — it is the second
            // choice anyway, and a machine with its own yt-dlp never looks.
            let zipapp = app
                .path()
                .resolve("resources/yt-dlp", tauri::path::BaseDirectory::Resource)
                .ok()
                .filter(|p| p.is_file());
            if zipapp.is_none() {
                eprintln!(
                    "[garia] No bundled yt-dlp — video downloads need one on the machine. \
                 Fetch it with: npm run sidecar"
                );
            }
            app.manage(Video {
                zipapp,
                resolved: Mutex::new(None),
                tools: Mutex::new(None),
            });
            app.manage(CatchQueue {
                pending: Mutex::new(Vec::new()),
            });
            app.manage(TorrentQueue {
                pending: Mutex::new(Vec::new()),
            });
            app.manage(sched);
            app.manage(history::History::load(dir.join("history.json")));
            app.manage(DrainWatch {
                seen_work: Mutex::new(false),
                cancel: Mutex::new(None),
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
            app.on_menu_event(|app, event| {
                match event.id().as_ref() {
                    "show-window" => bring_to_front(app),
                    "quit" => app.exit(0),
                    "settings" => {
                        if let Err(e) = show_settings(app) {
                            eprintln!("[garia] Could not open Settings: {e}");
                        }
                    }
                    "new-download" | "open-torrent" | "import-links" | "find"
                    | "pause-all" | "resume-all" | "stop-queue" | "start-queue"
                    | "retry-failed" | "clear-completed"
                    | "open-folder"
                    | "check-updates" | "licenses" | "help"
                    | "show-sidebar" => {
                        bring_to_front(app);
                        let _ = app.emit("menu", event.id().as_ref());
                    }
                    "col-size" | "col-speed" | "col-eta" | "col-connections"
                    | "col-source" | "col-category" => {
                        let _ = app.emit("menu", event.id().as_ref());
                    }
                    _ => {}
                }
            });

            spawn_clipboard_watch(app.handle().clone());
            // Started last and running from this moment: aria2 was spawned a
            // few lines up and is already working through the session file.
            // Closing the window no longer stops it — only Quit does — so a
            // schedule that opens at 2am has a process to talk to.
            spawn_schedule_watch(app.handle().clone());
            spawn_history_watch(app.handle().clone());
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
        .run(|app, event| {
            match event {
                tauri::RunEvent::Exit => {
                    if let Some(state) = app.try_state::<Aria2>() {
                        if let Some(history) = app.try_state::<history::History>() {
                            record_finished(&state, &history, None);
                        }
                        // kill() is a SIGKILL, so aria2 never gets to write the
                        // session itself — ask it to before pulling the plug.
                        if let Err(e) = aria2_request(
                            state.port,
                            &state.secret(),
                            "aria2.saveSession",
                            serde_json::json!([]),
                        ) {
                            eprintln!("[garia] Could not save the aria2 session: {e}");
                        }
                        if let Ok(mut guard) = state.child.lock() {
                            if let Some(mut child) = guard.take() {
                                let _ = child.kill();
                                let _ = child.wait();
                            }
                        }
                        let _ = fs::remove_file(&state.pid_file);
                    }
                }
                _ => {}
            }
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
    let import_links = MenuItemBuilder::with_id("import-links", "Import Link List…")
        .build(app)?;
    let open_folder = MenuItemBuilder::with_id("open-folder", "Open Download Folder")
        .build(app)?;
    let find = MenuItemBuilder::with_id("find", "Find")
        .accelerator("CmdOrCtrl+F")
        .build(app)?;
    let pause_all = MenuItemBuilder::with_id("pause-all", "Pause All").build(app)?;
    let resume_all = MenuItemBuilder::with_id("resume-all", "Resume All").build(app)?;
    let stop_queue = MenuItemBuilder::with_id("stop-queue", "Stop Queue").build(app)?;
    let start_queue = MenuItemBuilder::with_id("start-queue", "Start Queue").build(app)?;
    let retry_failed = MenuItemBuilder::with_id("retry-failed", "Retry Failed").build(app)?;
    let clear_completed = MenuItemBuilder::with_id("clear-completed", "Clear Completed").build(app)?;

    let check_updates = MenuItemBuilder::with_id("check-updates", "Check for Updates…")
        .build(app)?;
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
    let col_source = CheckMenuItem::with_id(app, "col-source", "Source", true, false, None::<&str>)?;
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
    let clear_completed = MenuItemBuilder::with_id("clear-completed", "Clear Completed").build(app)?;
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
    fn busy_preferred_port_falls_back_without_waiting() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let preferred = listener.local_addr().unwrap().port();
        let started = std::time::Instant::now();
        let selected = pick_available_port(preferred, 1);
        assert!(started.elapsed() < std::time::Duration::from_millis(40));
        assert_ne!(selected, preferred);
        assert!(TcpListener::bind(("127.0.0.1", selected)).is_ok());
    }

    #[test]
    fn only_a_copy_inside_its_appimage_updates_itself() {
        let image = Some(OsStr::new("/home/me/Garia.AppImage"));
        let mount = Some(OsStr::new("/tmp/.mount_GariaX"));
        let inside = Path::new("/tmp/.mount_GariaX/usr/bin/garia");
        let packaged = Path::new("/opt/garia/bin/garia");
        assert!(runs_from_appimage(image, mount, inside));
        assert!(!runs_from_appimage(None, None, packaged));
        // Opened from some other program's AppImage.
        assert!(!runs_from_appimage(image, mount, packaged));
        assert!(!runs_from_appimage(image, Some(OsStr::new("")), packaged));
    }

    #[test]
    fn free_preferred_port_is_kept() {
        let preferred = TcpListener::bind(("127.0.0.1", 0))
            .and_then(|l| l.local_addr())
            .unwrap()
            .port();
        assert_eq!(pick_available_port(preferred, 1), preferred);
    }

    #[test]
    fn folder_opening_requires_an_existing_directory() {
        let file = std::env::current_exe().unwrap();
        assert!(ensure_folder(&std::env::temp_dir()).is_ok());
        assert!(ensure_folder(&file).is_err());
        assert!(ensure_folder(&file.join("missing")).is_err());
        assert!(ensure_folder(Path::new(".")).is_err());
        assert!(ensure_folder(Path::new("")).is_err());
    }

    #[test]
    fn scheduled_already_paused_download_is_held_and_released_after_relaunch() {
        let file = std::env::temp_dir().join(format!(
            "garia-scheduled-add-{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&file);
        let schedule = schedule::Schedule::new(file.clone());
        schedule.set_start("a", Some(2_000));
        let mut calls = Vec::new();
        hold_for_start(&schedule, "a", |method, params| {
            calls.push((method.to_owned(), params));
            match method {
                "aria2.forcePause" => Err("cannot be paused now".into()),
                "aria2.tellStatus" => Ok(serde_json::json!({"result": {"status": "paused"}})),
                _ => panic!("unexpected RPC"),
            }
        });
        assert_eq!(
            calls[0],
            ("aria2.forcePause".into(), serde_json::json!(["a"]))
        );
        assert_eq!(
            calls[1],
            ("aria2.tellStatus".into(), serde_json::json!(["a", ["status"]]))
        );

        let saved = schedule::Schedule::new(file.clone()).snapshot();
        assert!(saved.held.contains("a"));
        let row = schedule::Row {
            gid: "a".into(),
            status: "paused".into(),
        };
        assert_eq!(
            schedule::decide(&row, schedule::allowed("a", true, &saved.starts, 1_999), true, false),
            schedule::Act::Leave
        );
        assert_eq!(
            schedule::decide(&row, schedule::allowed("a", true, &saved.starts, 2_000), true, false),
            schedule::Act::Release
        );
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn scheduled_hold_requires_a_successful_pause_or_confirmed_paused_status() {
        let file = std::env::temp_dir().join(format!(
            "garia-scheduled-hold-{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&file);
        let schedule = schedule::Schedule::new(file.clone());

        hold_for_start(&schedule, "running", |method, _| {
            assert_eq!(method, "aria2.forcePause");
            Ok(serde_json::json!({"result": "running"}))
        });
        assert!(schedule.snapshot().held.contains("running"));

        for status in ["active", "waiting", "complete"] {
            hold_for_start(&schedule, status, |method, _| match method {
                "aria2.forcePause" => Err("request failed".into()),
                "aria2.tellStatus" => Ok(serde_json::json!({"result": {"status": status}})),
                _ => panic!("unexpected RPC"),
            });
            assert!(!schedule.snapshot().held.contains(status));
        }
        hold_for_start(&schedule, "unknown", |_, _| Err("request failed".into()));
        assert!(!schedule.snapshot().held.contains("unknown"));
        hold_for_start(&schedule, "invalid", |_, _| Ok(serde_json::json!({"error": {}})));
        assert!(!schedule.snapshot().held.contains("invalid"));
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn rpc_args_put_the_token_first() {
        let args = rpc_args("aria2.tellActive", serde_json::json!([["gid"]]), "s");
        assert_eq!(
            serde_json::json!(args),
            serde_json::json!(["token:s", ["gid"]])
        );
    }

    #[test]
    fn rpc_args_put_the_token_in_each_call_of_a_batch() {
        let batch = serde_json::json!([[
            { "methodName": "aria2.getGlobalStat" },
            { "methodName": "aria2.tellStatus", "params": ["2089b05ecca3d829", ["files"]] },
        ]]);
        let args = rpc_args("system.multicall", batch, "s");
        assert_eq!(
            serde_json::json!(args),
            serde_json::json!([[
                { "methodName": "aria2.getGlobalStat", "params": ["token:s"] },
                {
                    "methodName": "aria2.tellStatus",
                    "params": ["token:s", "2089b05ecca3d829", ["files"]],
                },
            ]])
        );
    }

    #[test]
    fn ffmpeg_duration_lines_become_microseconds() {
        let line = "  Duration: 00:03:21.45, start: 0.000000, bitrate: 128 kb/s";
        assert_eq!(ffmpeg_duration_us(line), Some(201_450_000));
        assert_eq!(ffmpeg_duration_us("  Duration: N/A, start: 0.0"), None);
        assert_eq!(ffmpeg_duration_us("Stream #0:0: Video: h264"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_cancelled_probe_stops_and_other_runs_do_not() {
        let sleep = || vec!["2".to_string()];
        let steady = std::thread::spawn(move || run_watched("sleep", &sleep(), 10, &[], false));
        let t = std::time::Instant::now();
        let probe = std::thread::spawn(move || run_watched("sleep", &sleep(), 30, &[], true));
        std::thread::sleep(Duration::from_millis(300));
        cancel_video_probes();

        let out = probe.join().unwrap().unwrap();
        assert!(!out.status.success(), "the probe was killed");
        assert!(t.elapsed() < Duration::from_millis(1500), "and promptly");
        let out = steady.join().unwrap().unwrap();
        assert!(out.status.success(), "a run that cannot be cancelled finishes");
    }

    #[test]
    fn a_metadata_torrent_file_does_not_come_back_from_the_session() {
        // Written the way aria2's SessionSerializer does: magnet URI, then
        // space-prefixed options; a normal file URI with a trailing tab; a
        // stray `[METADATA]….torrent` record both with and without that
        // leading space. Options without the space are still that record.
        let session = include_str!("../tests/fixtures/aria2-session-with-metadata.txt");
        let kept = include_str!("../tests/fixtures/aria2-session-with-metadata.kept.txt");
        assert_eq!(strip_metadata_session(session), kept);
        assert!(!kept.contains("gid=bbbbbbbbbbbbbbbb"));
        assert!(!kept.contains("gid=1111111111111111"));
        assert!(kept.contains("gid=aaaaaaaaaaaaaaaa"));
        assert!(kept.contains("gid=dddddddddddddddd"));

        // A blank line and a comment stay inside the magnet record. The stray
        // record after them is still removed, including options with no indent.
        let commented = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567\n gid=aaaaaaaaaaaaaaaa\n# saved options\n\n dir=/tmp/Downloads\n/tmp/[METADATA]Big.torrent\t\ngid=bbbbbbbbbbbbbbbb\ndir=/tmp\n";
        let commented_kept = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567\n gid=aaaaaaaaaaaaaaaa\n# saved options\n\n dir=/tmp/Downloads\n";
        assert_eq!(strip_metadata_session(commented), commented_kept);

        // No metadata marker: the bytes are left alone, including a magnet.
        let magnet = "magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c\n gid=aa\n";
        assert_eq!(strip_metadata_session(magnet), magnet);
        assert_eq!(strip_metadata_session(""), "");
    }

    #[test]
    fn an_ftp_address_with_a_line_break_never_reaches_aria2() {
        let add = |uri: &str| adds_a_smuggled_command(&serde_json::json!([[uri], {}]));
        assert!(add("ftp://h/pub%0d%0aDELE%20victim/x.bin"));
        assert!(!add("ftp://h/pub/x.bin"));
        assert!(!adds_a_smuggled_command(&serde_json::json!([])));
    }

    /// A method the pages call and this list lacks is a button that fails.
    #[test]
    fn the_window_may_call_what_its_pages_call_and_nothing_else() {
        let pages = [
            include_str!("../../src/main.js"),
            include_str!("../../src/add-dialog.js"),
            include_str!("../../src/settings.js"),
        ];
        let mut called = std::collections::BTreeSet::new();
        for page in pages {
            for part in page.split("\"aria2.").skip(1) {
                called.insert(format!("aria2.{}", part.split('"').next().unwrap()));
            }
        }
        assert_eq!(called.iter().collect::<Vec<_>>(), WINDOW_METHODS.iter().collect::<Vec<_>>());

        let none = serde_json::json!([]);
        assert_eq!(refused_method("aria2.pause", &none), None);
        assert_eq!(refused_method("aria2.shutdown", &none).as_deref(), Some("aria2.shutdown"));
        let batch = |name: &str| serde_json::json!([[{ "methodName": "aria2.tellActive" }, { "methodName": name }]]);
        assert_eq!(refused_method("system.multicall", &batch("aria2.tellWaiting")), None);
        assert!(refused_method("system.multicall", &batch("aria2.saveSession")).is_some());
        assert!(refused_method("system.multicall", &batch("system.multicall")).is_some());
        assert!(refused_method("system.multicall", &none).is_some());
    }

    #[test]
    fn batch_adds_spots_an_add_in_a_batch() {
        let reads = serde_json::json!([[{ "methodName": "aria2.tellActive", "params": [] }]]);
        let adds = serde_json::json!([[{ "methodName": "aria2.addUri", "params": [["u"]] }]]);
        assert!(!batch_adds(&reads));
        assert!(batch_adds(&adds));
    }

    /// Real yt-dlp output, trimmed to the fields the parser reads. YouTube
    /// because it is the hard case — 53 formats, not one of which is a
    /// complete file — and Wikimedia because it is the easy one.
    const YOUTUBE: &str = include_str!("../tests/fixtures/youtube.json");
    const COMMONS: &str = include_str!("../tests/fixtures/commons.json");

    fn parse(fixture: &str) -> VideoInfo {
        trim_info(&serde_json::from_str(fixture).unwrap()).unwrap()
    }

    fn settings_from(json: &str) -> Settings {
        serde_json::from_str::<Settings>(json).unwrap().normalised()
    }

    #[test]
    fn torrent_bytes_are_what_aria2_expects() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"Man"), "TWFu");
        assert_eq!(encode_base64(b"Ma"), "TWE=");
        assert_eq!(encode_base64(b"M"), "TQ==");
    }

    /// The upgrade case: a settings file written before the modes existed
    /// carries a cap and no mode. Losing it would silently un-throttle a
    /// connection someone deliberately throttled.
    #[test]
    fn an_old_cap_becomes_medium() {
        let s = settings_from(r#"{"downloadDir":"/tmp","maxOverallDownloadLimit":786432}"#);
        assert_eq!(s.traffic_mode, Some(TrafficMode::Medium));
        assert_eq!(s.medium_limit, 786_432);
        assert_eq!(s.max_overall_download_limit, 786_432);
    }

    #[test]
    fn an_old_file_with_no_cap_is_full_speed() {
        let s = settings_from(r#"{"downloadDir":"/tmp"}"#);
        assert_eq!(s.traffic_mode, Some(TrafficMode::Full));
        assert_eq!(s.max_overall_download_limit, 0);
        // The modes still mean something the moment one is picked.
        assert_eq!(s.medium_limit, DEFAULT_MEDIUM_LIMIT);
        assert_eq!(s.light_limit, DEFAULT_LIGHT_LIMIT);
    }

    /// An upgrade must not reopen the welcome sheet. Missing means seen.
    #[test]
    fn an_old_file_has_already_seen_setup() {
        let s = settings_from(r#"{"downloadDir":"/tmp"}"#);
        assert!(s.setup_seen);
    }

    #[test]
    fn a_fresh_install_has_not_seen_setup() {
        assert!(!Settings::default().setup_seen);
    }

    /// The overall cap is derived, never taken: the frontend sends the whole
    /// settings object back and must not be able to contradict the mode.
    #[test]
    fn the_mode_decides_the_cap() {
        let s = settings_from(
            r#"{"downloadDir":"/tmp","trafficMode":"light","lightLimit":262144,
                "maxOverallDownloadLimit":99999999}"#,
        );
        assert_eq!(s.max_overall_download_limit, 262_144);

        let s =
            settings_from(r#"{"downloadDir":"/tmp","trafficMode":"full","mediumLimit":262144}"#);
        assert_eq!(s.max_overall_download_limit, 0);
    }

    /// A window has to have a width. Read as "always" a zero-length one is the
    /// setting being off; read as "never" it is a download manager that never
    /// downloads — so it is stored as off rather than as either reading.
    #[test]
    fn a_window_with_no_width_is_not_stored_as_a_window() {
        let s = settings_from(
            r#"{"downloadDir":"/tmp","scheduleEnabled":true,
                "scheduleStart":480,"scheduleEnd":480}"#,
        );
        assert!(!s.schedule_enabled);

        let s = settings_from(
            r#"{"downloadDir":"/tmp","scheduleEnabled":true,
                "scheduleStart":1320,"scheduleEnd":360}"#,
        );
        assert!(s.schedule_enabled);
        // An overnight window is stored exactly as typed; wrapping midnight is
        // the reader's job, not the writer's.
        assert_eq!((s.schedule_start, s.schedule_end), (1320, 360));
    }

    /// Minutes past the end of a day come from a hand-edited file, and a
    /// window nobody can reach is worse than one that has moved.
    #[test]
    fn a_time_of_day_past_midnight_wraps_into_one() {
        let s = settings_from(
            r#"{"downloadDir":"/tmp","scheduleEnabled":true,
                "scheduleStart":1500,"scheduleEnd":480}"#,
        );
        assert_eq!(s.schedule_start, 60);
    }

    #[test]
    fn a_file_that_never_heard_of_the_queue_leaves_it_running() {
        let s = settings_from(r#"{"downloadDir":"/tmp"}"#);
        assert!(!s.queue_stopped);
        assert_eq!(s.done_action, DoneAction::None);
    }

    #[test]
    fn stop_queue_and_a_done_action_round_trip() {
        let s = settings_from(
            r#"{"downloadDir":"/tmp","queueStopped":true,"doneAction":"sleep"}"#,
        );
        assert!(s.queue_stopped);
        assert_eq!(s.done_action, DoneAction::Sleep);

        let s = settings_from(r#"{"downloadDir":"/tmp","doneAction":"shutdown"}"#);
        assert_eq!(s.done_action, DoneAction::Shutdown);
    }

    /// The switch without a list is the four kinds it has always meant.
    #[test]
    fn smart_folders_seed_the_four_kinds() {
        let s = settings_from(r#"{"downloadDir":"/tmp","smartFolders":true}"#);
        assert_eq!(s.categories.len(), 4);
        assert!(s.categories.iter().any(|c| c.id == "video"));
        assert!(s.categories.iter().any(|c| c.folder == "Archives"));
    }

    #[test]
    fn an_edited_category_list_is_kept() {
        let s = settings_from(
            r#"{"downloadDir":"/tmp","smartFolders":true,
                "categories":[{"id":"iso","name":"ISOs","extensions":[".ISO","iso"],"folder":"Images"}]}"#,
        );
        assert_eq!(s.categories.len(), 1);
        assert_eq!(s.categories[0].folder, "Images");
        assert_eq!(s.categories[0].extensions, vec!["iso"]);
    }

    #[test]
    fn a_dotdot_folder_falls_back_to_the_name() {
        let s = settings_from(
            r#"{"downloadDir":"/tmp","smartFolders":true,
                "categories":[{"name":"Safe","folder":"../elsewhere","host":"https://FILES.Example.com/a"}]}"#,
        );
        assert_eq!(s.categories[0].folder, "Safe");
        assert_eq!(s.categories[0].host, "files.example.com");
        assert_eq!(s.categories[0].id, "safe");
    }

    /// A blank field is "unset", and anything under a kilobyte a second is a
    /// stall rather than a limit.
    #[test]
    fn a_mode_never_means_stopped() {
        let s = settings_from(
            r#"{"downloadDir":"/tmp","trafficMode":"medium","mediumLimit":0,"lightLimit":12}"#,
        );
        assert_eq!(s.medium_limit, DEFAULT_MEDIUM_LIMIT);
        assert_eq!(s.light_limit, MIN_LIMIT);
        assert_eq!(s.max_overall_download_limit, DEFAULT_MEDIUM_LIMIT);
    }

    /// `--seed-time=0` means "never seed", so "no time limit" has to be the
    /// absence of the option rather than a zero.
    #[test]
    fn no_seed_time_means_no_seed_time_option() {
        let settings = settings_from(r#"{"downloadDir":"/tmp","seedTimeMinutes":0}"#);
        let args = aria2_args(6800, Path::new("/tmp/a.conf"), Path::new("/tmp/s.txt"), Path::new("/tmp/no-netrc"), &settings);
        assert!(!args.iter().any(|a| a.starts_with("--seed-time")));
        assert!(args.iter().any(|a| a == "--seed-ratio=1"));

        let settings = settings_from(r#"{"downloadDir":"/tmp","seedTimeMinutes":90}"#);
        let args = aria2_args(6800, Path::new("/tmp/a.conf"), Path::new("/tmp/s.txt"), Path::new("/tmp/no-netrc"), &settings);
        assert!(args.iter().any(|a| a == "--seed-time=90"));
    }

    /// The one flag that decides whether the RPC port is this machine's or the
    /// network's. It is always written out, off as well as on: aria2's own
    /// default is false, but a line that says so is a line nobody has to go
    /// and check.
    #[test]
    fn the_socket_is_loopback_unless_remote_control_says_otherwise() {
        let off = settings_from(r#"{"downloadDir":"/tmp"}"#);
        let args = aria2_args(6800, Path::new("/tmp/a.conf"), Path::new("/tmp/s.txt"), Path::new("/tmp/no-netrc"), &off);
        assert!(args.iter().any(|a| a == "--rpc-listen-all=false"));

        let on = settings_from(r#"{"downloadDir":"/tmp","remoteControl":true}"#);
        let args = aria2_args(6800, Path::new("/tmp/a.conf"), Path::new("/tmp/s.txt"), Path::new("/tmp/no-netrc"), &on);
        assert!(args.iter().any(|a| a == "--rpc-listen-all=true"));
    }

    /// A settings file from before remote control existed must not read as a
    /// machine that has opted into it.
    #[test]
    fn a_settings_file_without_the_field_keeps_the_port_closed() {
        let s = settings_from(r#"{"downloadDir":"/tmp","catchClipboard":true}"#);
        assert!(!s.remote_control);
    }

    /// A settings file from before the confirm sheet existed still asks —
    /// the extension is new, and a silent add would be the surprising one.
    #[test]
    fn a_settings_file_without_confirm_capture_still_asks() {
        let s = settings_from(r#"{"downloadDir":"/tmp"}"#);
        assert!(s.confirm_capture);
    }

    /// Quiet mode and clipboard filters are opt-in; older settings stay loud.
    #[test]
    fn a_settings_file_without_quiet_mode_stays_loud() {
        let s = settings_from(r#"{"downloadDir":"/tmp"}"#);
        assert!(!s.quiet_mode);
        assert!(s.quiet_category_id.is_empty());
        assert!(s.clipboard_extensions.is_empty());
    }

    /// A settings file from before the proxy field existed must not start
    /// sending traffic through a host nobody named.
    #[test]
    fn a_settings_file_without_proxy_leaves_it_off() {
        let s = settings_from(r#"{"downloadDir":"/tmp"}"#);
        assert!(!s.proxy_enabled);
        assert_eq!(s.proxy_port, 8080);
        let args = aria2_args(6800, Path::new("/tmp/a.conf"), Path::new("/tmp/s.txt"), Path::new("/tmp/no-netrc"), &s);
        assert!(!args.iter().any(|a| a.contains("proxy")));
        assert_eq!(aria2_conf(b"", "abc", &s), b"\nrpc-secret=abc\n");
        assert!(ytdlp_proxy_env(&s).is_empty());
    }

    #[test]
    fn an_enabled_proxy_keeps_its_login_off_the_command_line() {
        let mut s = settings_from(
            r#"{"downloadDir":"/tmp","proxyEnabled":true,"proxyHost":"proxy.example.com","proxyPort":3128,"proxyUser":"sam"}"#,
        );
        s.proxy_password = "s3cret".into();
        s.proxy_no_proxy = "localhost,127.0.0.1".into();
        let args = aria2_args(6800, Path::new("/tmp/a.conf"), Path::new("/tmp/s.txt"), Path::new("/tmp/no-netrc"), &s);
        assert!(args.iter().any(|a| a == "--no-proxy=localhost,127.0.0.1"));
        assert!(!args.iter().any(|a| a.contains("s3cret") || a.contains("secret")));

        let conf = String::from_utf8(aria2_conf(b"", "abc", &s)).unwrap();
        assert!(conf.contains("all-proxy=http://sam:s3cret@proxy.example.com:3128\n"));
        let env = ytdlp_proxy_env(&s);
        assert!(env.contains(&("https_proxy", "http://sam:s3cret@proxy.example.com:3128".into())));
        assert!(env.contains(&("no_proxy", "localhost,127.0.0.1".into())));
    }

    /// aria2 reads one configuration file. Garia's replaces the user's, so it
    /// has to carry it.
    #[test]
    fn a_torrent_is_read_only_if_it_could_be_one() {
        let dir = std::env::temp_dir().join(format!("garia-torrent-{}", std::process::id()));
        fs::create_dir_all(dir.join("folder.torrent")).unwrap();
        let file = |name: &str, len: u64| {
            let path = dir.join(name);
            fs::File::create(&path).unwrap().set_len(len).unwrap();
            path
        };
        assert!(read_torrent_blocking(&file("ok.torrent", MAX_TORRENT_BYTES)).is_ok());
        assert!(read_torrent_blocking(&file("big.torrent", MAX_TORRENT_BYTES + 1)).is_err());
        assert!(read_torrent_blocking(&file("other.txt", 1)).is_err());
        assert!(read_torrent_blocking(&dir.join("folder.torrent")).is_err());
        assert!(read_torrent_blocking(&dir.join("missing.torrent"))
            .unwrap_err()
            .contains("could not read"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_answer_longer_than_ten_megabytes_is_read_whole() {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let long = 11 * 1024 * 1024;
        let answering = std::thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            let mut asked = Vec::new();
            let mut chunk = [0; 4096];
            while !asked.ends_with(b"}") {
                let n = socket.read(&mut chunk).unwrap();
                asked.extend_from_slice(&chunk[..n]);
            }
            let body = format!(r#"{{"result":"{}"}}"#, "x".repeat(long));
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len())
                .unwrap();
            String::from_utf8(asked).unwrap().to_ascii_lowercase()
        });
        let answer = aria2_request(port, "abc", "aria2.getVersion", serde_json::Value::Null);
        assert_eq!(answer.unwrap()["result"].as_str().unwrap().len(), long);
        let asked = answering.join().unwrap();
        assert!(asked.contains("content-type: application/json"));
        assert!(asked.contains("token:abc"));
    }

    #[test]
    fn the_users_own_aria2_conf_still_counts() {
        let users = b"# mine\nuser-agent=x\nrpc-secret=old\nall-proxy-user=bob";
        let mut s = settings_from(r#"{"downloadDir":"/tmp"}"#);
        let conf = String::from_utf8(aria2_conf(users, "abc", &s)).unwrap();
        assert_eq!(conf, "# mine\nuser-agent=x\nall-proxy-user=bob\nrpc-secret=abc\n");

        s.proxy_enabled = true;
        s.proxy_host = "p".into();
        s.proxy_password = " a#b\n".into();
        let conf = String::from_utf8(aria2_conf(users, "abc", &s)).unwrap();
        assert!(!conf.contains("bob"));
        assert!(conf.ends_with("all-proxy=http://:%20a%23b%0A@p:8080\n"), "{conf}");
    }

    #[test]
    fn a_pasted_proxy_url_fills_host_and_port() {
        let s = settings_from(
            r#"{"downloadDir":"/tmp","proxyEnabled":true,"proxyHost":"http://user:secret@PROXY.Example.com:3128"}"#,
        );
        assert_eq!(s.proxy_host, "proxy.example.com");
        assert_eq!(s.proxy_port, 3128);
        assert!(s.proxy_user.is_empty());
    }

    #[test]
    fn an_empty_host_turns_the_proxy_off() {
        let s = settings_from(r#"{"downloadDir":"/tmp","proxyEnabled":true,"proxyHost":"  "}"#);
        assert!(!s.proxy_enabled);
    }

    #[test]
    fn the_proxy_password_is_not_in_settings_json() {
        let mut s = settings_from(
            r#"{"downloadDir":"/tmp","proxyEnabled":true,"proxyHost":"proxy.example.com"}"#,
        );
        s.proxy_password = "s3cret".into();
        s.has_proxy_password = true;
        let json = serde_json::to_string(&s.for_disk()).unwrap();
        assert!(!json.contains("s3cret"));
        assert!(!json.contains("proxyPassword"));
        let front = serde_json::to_value(s.for_frontend()).unwrap();
        assert_eq!(front["hasProxyPassword"], true);
        assert!(front.get("proxyPassword").is_none());
    }

    #[test]
    fn ytdlp_proxy_encodes_the_login() {
        let mut s = settings_from(
            r#"{"downloadDir":"/tmp","proxyEnabled":true,"proxyHost":"proxy.example.com","proxyPort":3128}"#,
        );
        s.proxy_user = "a@b".into();
        s.proxy_password = "p@ss:word".into();
        assert_eq!(
            proxy_url(&s).as_deref(),
            Some("http://a%40b:p%40ss%3Aword@proxy.example.com:3128")
        );
    }

    #[test]
    fn no_proxy_list_is_deduped() {
        let s = settings_from(
            r#"{"downloadDir":"/tmp","proxyNoProxy":"localhost, 127.0.0.1 localhost"}"#,
        );
        assert_eq!(s.proxy_no_proxy, "localhost,127.0.0.1");
    }

    /// The token survives a relaunch — a pairing that had to be redone every
    /// morning is not a pairing — and anything that isn't one is replaced
    /// rather than handed to aria2, which would take it and leave every
    /// paired device quietly locked out.
    #[test]
    fn the_remote_token_persists_but_only_while_it_is_a_token() {
        let dir = std::env::temp_dir().join("garia-remote-test");
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("remote-secret");
        let _ = fs::remove_file(&file);

        let first = remote_secret(&file);
        assert_eq!(first.len(), 32);
        assert!(first.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(remote_secret(&file), first, "a second launch re-pairs nothing");

        fs::write(&file, "not a token").unwrap();
        assert_ne!(remote_secret(&file), "not a token");
        assert_eq!(remote_secret(&file).len(), 32);

        // 0600, the way the logins file is: a token every account on the
        // machine can read is not one.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = fs::remove_file(&file);
    }

    /// Asking the routing table for the source address it would use, rather
    /// than walking the interface list. The assertion has to hold on a laptop
    /// with no network too, which is the case the panel has its own sentence
    /// for: no address is an answer, a loopback one would be a wrong answer.
    #[test]
    fn the_address_offered_is_one_another_device_could_reach() {
        match local_ip() {
            None => {}
            Some(ip) => {
                let parsed: std::net::IpAddr = ip.parse().expect("not an address");
                assert!(!parsed.is_loopback());
                assert!(!parsed.is_unspecified());
            }
        }
    }

    /// 32 characters fit version 3 at error-correction level M: 29 modules a
    /// side. A token that is mostly digits packs tighter and comes out one
    /// version smaller, so the size of a random one is not fixed.
    #[test]
    fn the_pairing_qr_is_a_square_of_modules() {
        assert_eq!(qr_of("abcdefabcdefabcdefabcdefabcdefab").0, 29);
        let (width, modules) = qr_of(&random_secret());
        assert!(matches!(width, 25 | 29), "{width}");
        assert_eq!(modules.len(), width * width);
        // A finder pattern sits in each of three corners, so the top-left
        // module is dark in every QR ever made.
        assert!(modules[0]);
    }

    #[test]
    fn stored_settings_match_the_ones_in_force_and_hold_no_password() {
        let dir = std::env::temp_dir().join(format!("garia-store-{}", std::process::id()));
        let mut current = settings_from(r#"{"downloadDir":"/tmp"}"#);
        current.proxy_password = "s3cret".into();
        let state = SettingsState {
            file: dir.join("settings.json"),
            current: Mutex::new(current),
        };
        let next = state.store(|s| s.queue_stopped = true).unwrap();
        assert_eq!(next.proxy_password, "s3cret");
        assert!(next.for_frontend().has_proxy_password);
        assert!(!fs::read_to_string(&state.file).unwrap().contains("s3cret"));
        assert!(read_settings(&state.file).queue_stopped);

        // A disk that refuses the change is not a change.
        fs::remove_file(&state.file).unwrap();
        fs::create_dir_all(state.file.join("in-the-way")).unwrap();
        assert!(state.store(|s| s.queue_stopped = false).is_err());
        assert!(state.current.lock().unwrap().queue_stopped);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Both credentials aria2 will only take at launch. The netrc is named
    /// only when there is one — otherwise garia would be quietly overriding
    /// the user's own ~/.netrc with a file that isn't there.
    #[test]
    fn credentials_are_named_only_when_they_exist() {
        let dir = std::env::temp_dir().join("garia-netrc-test");
        let _ = fs::create_dir_all(&dir);
        let netrc = dir.join("netrc");
        let _ = fs::remove_file(&netrc);

        let settings = settings_from(r#"{"downloadDir":"/tmp"}"#);
        let args = aria2_args(6800, Path::new("/tmp/a.conf"), Path::new("/tmp/s.txt"), &netrc, &settings);
        assert!(!args.iter().any(|a| a.starts_with("--netrc-path")));
        assert!(!args.iter().any(|a| a.starts_with("--load-cookies")));

        fs::write(&netrc, "machine example.com\n").unwrap();
        let jar = dir.join("cookies.txt");
        fs::write(&jar, "# Netscape HTTP Cookie File\n").unwrap();
        let settings = settings_from(&format!(
            r#"{{"downloadDir":"/tmp","cookieFile":"{}"}}"#,
            jar.display()
        ));
        let args = aria2_args(6800, Path::new("/tmp/a.conf"), Path::new("/tmp/s.txt"), &netrc, &settings);
        assert!(args
            .iter()
            .any(|a| a == &format!("--netrc-path={}", netrc.display())));
        assert!(args
            .iter()
            .any(|a| a == &format!("--load-cookies={}", jar.display())));

        // A jar that has been moved or deleted is no jar at all.
        let settings = settings_from(r#"{"downloadDir":"/tmp","cookieFile":"/nope/gone.txt"}"#);
        assert_eq!(settings.cookie_file, "");
    }

    #[test]
    fn a_hand_edited_ratio_stays_a_ratio() {
        assert_eq!(
            settings_from(r#"{"downloadDir":"/tmp","seedRatio":-4}"#).seed_ratio,
            1.0
        );
        assert_eq!(
            settings_from(r#"{"downloadDir":"/tmp","seedRatio":1e9}"#).seed_ratio,
            100.0
        );
        // 0.0 is meaningful: seed until told to stop.
        assert_eq!(
            settings_from(r#"{"downloadDir":"/tmp","seedRatio":0}"#).seed_ratio,
            0.0
        );
    }

    #[test]
    fn keeps_only_what_aria2_can_fetch() {
        let info = parse(YOUTUBE);
        // Not one HLS or DASH playlist survives: handing aria2 an m3u8 URL
        // downloads the playlist, not the video.
        assert!(!info.formats.is_empty());
        for f in &info.formats {
            assert!(!f.url.is_empty(), "a format with no URL got through");
        }
        // 32 of YouTube's 53 formats are plain HTTPS; the rest are segmented.
        assert_eq!(info.formats.len(), 32);
    }

    #[test]
    fn youtube_has_no_complete_formats() {
        let info = parse(YOUTUBE);
        // The whole reason merging exists. If this ever fails, YouTube started
        // serving single-file formats again and the picker gets simpler.
        assert!(info.formats.iter().all(|f| f.kind != "complete"));
        assert!(info.formats.iter().any(|f| f.kind == "video"));
        assert!(info.formats.iter().any(|f| f.kind == "audio"));
        assert_eq!(info.title, "Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film");
        assert_eq!(info.uploader, "Blender");
    }

    #[test]
    fn tallest_picture_first() {
        let info = parse(YOUTUBE);
        let heights: Vec<u64> = info.formats.iter().map(|f| f.height).collect();
        assert!(heights.windows(2).all(|w| w[0] >= w[1]), "{heights:?}");
        assert_eq!(heights[0], 2160);
    }

    #[test]
    fn a_missing_codec_field_is_not_a_missing_stream() {
        let info = parse(COMMONS);
        // Two of Wikimedia's four formats name no codecs at all. Reading that
        // as "no audio" would drop the only formats the page offers.
        assert_eq!(info.formats.len(), 4);
        assert!(info.formats.iter().all(|f| f.kind == "complete"));
    }

    #[test]
    fn headers_come_out_ready_for_aria2() {
        let info = parse(YOUTUBE);
        let headers = &info.formats[0].headers;
        assert!(!headers.is_empty());
        // aria2's `header` option takes "Name: Value" lines, not an object.
        assert!(headers.iter().all(|h| h.contains(": ")));
        assert!(headers.iter().any(|h| h.starts_with("User-Agent: ")));
    }

    #[test]
    fn sizes_fall_back_to_the_estimate() {
        let info = parse(YOUTUBE);
        assert!(
            info.formats.iter().all(|f| f.filesize > 0),
            "a format came through with no size at all"
        );
    }

    fn playlist_of(entries: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "_type": "playlist",
            "title": "Physics lectures",
            "channel": "Physicsworks",
            "webpage_url": "https://example.com/list",
            "extractor_key": "Example",
            "entries": entries,
        })
    }

    fn as_playlist(root: &serde_json::Value) -> PlaylistInfo {
        match trim_probe(root).unwrap() {
            Probe::Playlist(list) => list,
            Probe::Video(v) => panic!("a playlist came back as the video {:?}", v.title),
        }
    }

    /// The whole point of the change: a playlist URL used to answer with its
    /// first video, which is a wrong answer rather than a missing feature.
    #[test]
    fn a_playlist_page_is_a_list_not_its_first_video() {
        let root = playlist_of(serde_json::json!([
            { "id": "a", "title": "One",   "url": "https://example.com/a", "duration": 61 },
            { "id": "b", "title": "Two",   "url": "https://example.com/b" },
            { "id": "c", "title": "Three", "url": "https://example.com/c" },
        ]));
        let list = as_playlist(&root);
        assert_eq!(list.total, 3);
        // The order is the playlist's, because that is the order they queue in.
        assert_eq!(
            list.entries.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(),
            ["One", "Two", "Three"]
        );
        assert_eq!(list.entries[0].url, "https://example.com/a");
        assert_eq!(list.entries[0].duration, 61.0);
        // `channel` where another site would have said `uploader`.
        assert_eq!(list.uploader, "Physicsworks");
    }

    /// `--no-playlist` still wins for a watch link that carries a list, so the
    /// single-video path has to survive the flat listing being asked for.
    #[test]
    fn a_single_video_is_still_a_video() {
        let root: serde_json::Value = serde_json::from_str(COMMONS).unwrap();
        match trim_probe(&root).unwrap() {
            Probe::Video(v) => {
                assert_eq!(v.title, "Physicsworks");
                assert_eq!(v.formats.len(), 4);
            }
            Probe::Playlist(_) => panic!("a video came back as a playlist"),
        }
    }

    #[test]
    fn an_empty_playlist_is_an_error_not_an_empty_picker() {
        let root = playlist_of(serde_json::json!([]));
        assert!(trim_probe(&root).is_err());
    }

    /// A channel's front page lists its tabs, which are playlists. Ticking one
    /// would download nothing, so it says which page to paste instead.
    #[test]
    fn a_page_of_playlists_says_so() {
        let root = playlist_of(serde_json::json!([
            { "_type": "playlist", "id": "videos", "title": "Videos", "url": "https://example.com/v" },
            { "_type": "playlist", "id": "shorts", "title": "Shorts", "url": "https://example.com/s" },
        ]));
        let err = trim_probe(&root).unwrap_err();
        assert!(err.contains("lists playlists"), "unhelpful: {err}");
    }

    /// An entry with nowhere to go can't be probed and can't be queued.
    #[test]
    fn an_entry_with_no_url_is_dropped() {
        let root = playlist_of(serde_json::json!([
            { "id": "a", "title": "One" },
            { "id": "b", "title": "Two", "webpage_url": "https://example.com/b" },
        ]));
        let list = as_playlist(&root);
        assert_eq!(list.entries.len(), 1);
        assert_eq!(list.entries[0].url, "https://example.com/b");
    }

    /// A channel holds more than a dialog can show. The cap is a cap, and the
    /// count it came from is kept so the picker can say what it left behind.
    #[test]
    fn a_long_channel_is_capped_and_says_so() {
        let entries: Vec<serde_json::Value> = (0..MAX_PLAYLIST_ENTRIES + 120)
            .map(|i| serde_json::json!({ "id": i.to_string(), "url": format!("https://example.com/{i}") }))
            .collect();
        let mut root = playlist_of(serde_json::Value::Array(entries));
        root["playlist_count"] = serde_json::json!(1240);
        let list = as_playlist(&root);
        assert_eq!(list.entries.len(), MAX_PLAYLIST_ENTRIES);
        assert_eq!(list.total, 1240);
    }

    /// A count the site got wrong must not read as "there are more" — the
    /// picker would promise entries nothing can produce.
    #[test]
    fn a_count_smaller_than_the_listing_is_not_a_count() {
        let mut root = playlist_of(serde_json::json!([
            { "id": "a", "url": "https://example.com/a" },
            { "id": "b", "url": "https://example.com/b" },
        ]));
        root["playlist_count"] = serde_json::json!(1);
        assert_eq!(as_playlist(&root).total, 2);
    }

    /// Flat entries carry a `thumbnails` list and no `thumbnail`, worst first
    /// — which is the end worth taking for a 96-pixel row.
    #[test]
    fn a_flat_entry_takes_its_smallest_thumbnail() {
        let root = playlist_of(serde_json::json!([{
            "id": "a",
            "url": "https://example.com/a",
            "thumbnails": [
                { "url": "https://example.com/small.jpg", "height": 90 },
                { "url": "https://example.com/huge.jpg",  "height": 1080 },
            ],
        }]));
        assert_eq!(as_playlist(&root).entries[0].thumbnail, "https://example.com/small.jpg");
    }

    /// One top-level ISO box: a big-endian size covering the header, the
    /// four-character type, and however much filler the size claims.
    fn boxed(kind: &[u8; 4], payload: usize) -> Vec<u8> {
        let size = (8 + payload) as u32;
        let mut out = size.to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend(std::iter::repeat_n(0u8, payload));
        out
    }

    fn walk(file: &[u8], ready: u64) -> bool {
        moov_within(&mut std::io::Cursor::new(file.to_vec()), ready)
    }

    /// A faststart MP4 — the one `mux_video` writes — puts the index in front
    /// of the media, which is the whole reason preview works on one at all.
    #[test]
    fn a_faststart_mp4_is_playable_from_its_first_bytes() {
        let mut file = boxed(b"ftyp", 24);
        file.extend(boxed(b"moov", 900));
        file.extend(boxed(b"mdat", 40_000));
        assert!(walk(&file, 2_000));
    }

    /// The case the panel exists to explain: everything has arrived except the
    /// index, because the index is behind all of it.
    #[test]
    fn an_index_at_the_end_is_not_playable_until_it_arrives() {
        let mut file = boxed(b"ftyp", 24);
        file.extend(boxed(b"mdat", 40_000));
        file.extend(boxed(b"moov", 900));
        assert!(!walk(&file, 20_000), "half the media is not an index");
        assert!(walk(&file, file.len() as u64), "and the whole file is");
    }

    /// Starting inside the downloaded prefix is not enough — a player reads
    /// the whole index, and the rest of it is still a hole.
    #[test]
    fn an_index_that_runs_past_the_frontier_is_not_playable() {
        let mut file = boxed(b"ftyp", 24);
        file.extend(boxed(b"moov", 4_000));
        assert!(!walk(&file, 1_000));
        assert!(walk(&file, 4_100));
    }

    /// A box header read past the frontier is a header read off a hole, which
    /// aria2 preallocated as zeroes — and a zero size means "to end of file".
    /// Walking that would report an index the file may not have.
    #[test]
    fn a_header_on_an_unwritten_hole_is_not_walked() {
        let mut file = boxed(b"ftyp", 24);
        file.extend(vec![0u8; 4_000]);
        assert!(!walk(&file, file.len() as u64));
    }

    /// The 64-bit escape, which is how any mdat over 4 GB is written — and a
    /// preview is exactly the case where the file is that big.
    #[test]
    fn a_64_bit_mdat_is_stepped_over_to_reach_the_index() {
        let mut file = boxed(b"ftyp", 24);
        let payload = 5_000u64;
        file.extend(1u32.to_be_bytes());
        file.extend(b"mdat");
        file.extend((16 + payload).to_be_bytes());
        file.extend(vec![0u8; payload as usize]);
        file.extend(boxed(b"moov", 100));
        assert!(walk(&file, file.len() as u64));
    }

    /// The sidecar is looked at first — a bundled garia must merge without
    /// anything installed — and only it is labelled "bundled", because that
    /// label is what Settings prints and what a support answer starts from.
    #[test]
    fn the_bundled_ffmpeg_is_looked_at_first_and_is_the_only_bundled_one() {
        let candidates = ffmpeg_candidates();
        let exe_dir = std::env::current_exe().unwrap();
        let exe_dir = exe_dir.parent().unwrap();

        assert_eq!(candidates[0].1, "bundled");
        assert_eq!(candidates[0].0, exe_dir.join("ffmpeg").display().to_string());
        assert!(candidates[1..].iter().all(|(_, origin)| *origin == "system"));
    }
}
