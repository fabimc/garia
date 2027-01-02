//! The current Omarchy theme, for the pages to take their colors from.
//!
//! Omarchy writes the palette to `current/theme/colors.toml` and replaces the
//! whole `theme` folder on a switch, so the folder above it is what is watched.
//! Themes come from any git repository: only `#rrggbb` values leave this file.

use gio::glib;
use gio::prelude::*;
use gtk::prelude::CssProviderExt;
use serde::Deserialize;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use tauri::Emitter;

/// The folder is gone for a moment in the middle of a switch.
const SETTLE: Duration = Duration::from_millis(80);

/// Names older themes use, best first, as Omarchy's own apps read them.
const ALIASES: [(&str, &[&str]); 9] = [
    ("background", &["bg", "color0"]),
    ("foreground", &["fg", "color7"]),
    ("red", &["color1"]),
    ("green", &["color2"]),
    ("yellow", &["color3"]),
    ("blue", &["color4"]),
    ("cyan", &["color6"]),
    ("orange", &["yellow"]),
    ("accent", &["blue"]),
];

/// Color name to `#rrggbb`.
type Palette = BTreeMap<String, String>;

fn current_dir() -> Option<PathBuf> {
    Some(dirs::home_dir()?.join(".local/state/omarchy/current"))
}

fn is_color(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// `key = "#rrggbb"`, quoted or bare, with or without a trailing comment.
fn entry(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once('=')?;
    let value = value.trim();
    let value = match value.chars().next()? {
        quote @ ('"' | '\'') => value[1..].split(quote).next()?,
        _ => value.split_whitespace().next()?,
    };
    Some((key.trim(), value))
}

/// None for a file with too little in it to color a window.
fn parse(text: &str) -> Option<Palette> {
    let mut colors = Palette::new();
    for (key, value) in text.lines().filter_map(entry) {
        if is_color(value) {
            colors.insert(key.to_string(), value.to_ascii_lowercase());
        }
    }
    for (name, others) in ALIASES {
        if !colors.contains_key(name) {
            if let Some(color) = others.iter().find_map(|o| colors.get(*o)).cloned() {
                colors.insert(name.to_string(), color);
            }
        }
    }
    ["background", "foreground", "accent"]
        .iter()
        .all(|name| colors.contains_key(*name))
        .then_some(colors)
}

fn read(dir: &Path) -> Option<Palette> {
    parse(&fs::read_to_string(dir.join("theme/colors.toml")).ok()?)
}

/// None anywhere but Omarchy: the pages keep Garia's own colors.
#[tauri::command]
pub fn omarchy_theme() -> Option<Palette> {
    read(&current_dir()?)
}

/// Sends `omarchy-theme` to every window when the theme changes. Runs on the
/// GTK main loop, so call it from the main thread.
pub fn watch(app: tauri::AppHandle) {
    let Some(dir) = current_dir().filter(|dir| dir.is_dir()) else {
        return;
    };
    let monitor = match gio::File::for_path(&dir)
        .monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
    {
        Ok(monitor) => monitor,
        Err(e) => {
            eprintln!("[garia] Could not watch the Omarchy theme: {e}");
            return;
        }
    };
    let last = Rc::new(RefCell::new(read(&dir)));
    let waiting: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
    monitor.connect_changed(move |_, _, _, _| {
        if let Some(earlier) = waiting.borrow_mut().take() {
            earlier.remove();
        }
        let (app, dir, last, done) = (app.clone(), dir.clone(), last.clone(), waiting.clone());
        let id = glib::timeout_add_local_once(SETTLE, move || {
            // This source ends by running, so it must not be removed later.
            done.borrow_mut().take();
            let theme = read(&dir);
            if *last.borrow() != theme {
                let _ = app.emit("omarchy-theme", &theme);
                *last.borrow_mut() = theme;
            }
        });
        *waiting.borrow_mut() = Some(id);
    });
    // Watching ends when the monitor is dropped, and this one is for good.
    std::mem::forget(monitor);
}

/// What the page hands over for the menu bar, which GTK draws.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuColors {
    bar: String,
    menu: String,
    text: String,
    disabled: String,
    border: String,
    selected: String,
    selected_text: String,
}

/// None unless every value is a color, so nothing else can get into the CSS.
fn menu_css(c: &MenuColors) -> Option<String> {
    let MenuColors { bar, menu, text, disabled, border, selected, selected_text } = c;
    [bar, menu, text, disabled, border, selected, selected_text]
        .iter()
        .all(|color| is_color(color))
        .then(|| {
            format!(
                "menubar {{ background: {bar}; color: {text}; box-shadow: inset 0 -1px {border}; }}
                 menubar > menuitem {{ color: {text}; }}
                 menubar > menuitem:hover {{ background: {selected}; color: {selected_text}; box-shadow: none; }}
                 menubar menu {{ background: {menu}; color: {text}; border-color: {border}; }}
                 menubar menu menuitem {{ color: {text}; }}
                 menubar menu menuitem:hover {{ background: {selected}; color: {selected_text}; }}
                 menubar menu menuitem accelerator {{ color: {disabled}; }}
                 menubar menu menuitem:hover accelerator {{ color: {selected_text}; }}
                 menubar menu menuitem:disabled, menubar menu menuitem:disabled accelerator {{ color: {disabled}; }}
                 menubar menu separator {{ background: {border}; }}"
            )
        })
}

thread_local! {
    static MENU_STYLE: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
}

/// Gives the menus the page's colors, or GTK's own back. Both windows call it.
/// Not async, so Tauri runs it on the main thread, the only one GTK allows.
#[tauri::command]
pub fn color_menus(colors: Option<MenuColors>) -> Result<(), String> {
    let css = match &colors {
        Some(colors) => menu_css(colors).ok_or("Not a color")?,
        None => String::new(),
    };
    MENU_STYLE.with_borrow_mut(|style| {
        if style.is_none() {
            let screen = gtk::gdk::Screen::default().ok_or("No screen")?;
            let provider = gtk::CssProvider::new();
            gtk::StyleContext::add_provider_for_screen(
                &screen,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
            *style = Some(provider);
        }
        let provider = style.as_ref().ok_or("No style")?;
        provider.load_from_data(css.as_bytes()).map_err(|e| e.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_quoted_bare_and_commented_colors() {
        let theme = parse(
            "mode = \"light\"\n# a comment = \"#000000\"\naccent = '#1E66F5' # blue\n\
             background = #eff1f5 # paper\nforeground=\"#4c4f69\"\n",
        )
        .unwrap();
        assert_eq!(theme["accent"], "#1e66f5");
        assert_eq!(theme["background"], "#eff1f5");
        assert_eq!(theme["foreground"], "#4c4f69");
    }

    #[test]
    fn only_colors_leave_the_file() {
        let theme = parse(
            "background = \"#000000\"\nforeground = \"#ffffff\"\naccent = \"#ff0000\"\n\
             red = \"url(https://example.com)\"\ngreen = \"#12345\"\nblue = \"#zzzzzz\"\n\
             cyan = \"#ééé\"\nyellow = \"\ncorner = 4\n",
        )
        .unwrap();
        assert_eq!(theme.len(), 3, "{:?}", theme);
    }

    #[test]
    fn older_names_still_work() {
        let theme = parse("color0 = \"#fafafa\"\ncolor7 = \"#111111\"\ncolor4 = \"#0000ff\"").unwrap();
        assert_eq!(theme["background"], "#fafafa");
        assert_eq!(theme["accent"], "#0000ff");
    }

    #[test]
    fn only_colors_reach_the_menu_style() {
        let colors = |bar: &str| MenuColors {
            bar: bar.into(),
            menu: "#111111".into(),
            text: "#222222".into(),
            disabled: "#333333".into(),
            border: "#444444".into(),
            selected: "#555555".into(),
            selected_text: "#666666".into(),
        };
        assert!(menu_css(&colors("#1a1b26")).unwrap().contains("background: #1a1b26"));
        assert_eq!(menu_css(&colors("red; } * { color: red")), None);
    }

    #[test]
    fn too_little_to_go_on_is_no_theme() {
        assert_eq!(parse(""), None);
        assert_eq!(parse("background = \"#000000\"\naccent = \"#ff0000\""), None);
    }
}
