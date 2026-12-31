# Infrastructure: App lifecycle

## Close vs quit

- Closing the window hides it; aria2 keeps running. The tray or application launcher can bring it back.
- Quit (Ctrl+Q): record finished downloads, save session, stop aria2, exit.
- SIGTERM, SIGINT, and SIGHUP do the same as Quit. Without this, aria2 outlives Garia and keeps downloading with no window.
- Finished downloads are written to `history.json` as they finish, so a SIGTERM keeps them too. See [features/download-list.md](../features/download-list.md#finished-history).
- Window size and position survive quit.

## Tray

- The tray provides New Download, Pause/Resume All, Stop/Start Queue, Retry Failed, Clear Completed, Open Download Folder, Show Garia, and Quit.
- Tauri sends tray and application menu events to the same global handler. Dispatch each action once.
- Relaunching Garia from the application launcher restores the existing instance if the Wayland tray host is unavailable.
- The tray tooltip shows the running count while the window is hidden.

## Launch at login

- Garia uses an XDG autostart entry in `$XDG_CONFIG_HOME/autostart` (or `~/.config/autostart` by default).
- The entry changes only when the setting is toggled. On startup Garia only adds a missing `--garia-background` flag; it never rewrites the executable path.
- An entry the desktop marks `Hidden=true` or `X-GNOME-Autostart-enabled=false` counts as off.
- Autostart starts the engine without showing a tiled window. Opening Garia from the launcher restores the existing instance.
- Settings reports errors when the autostart state cannot be read or changed.

## Notifications

- Completion notifications use the desktop notification service.
- Enabling notifications checks or requests permission; denied or unavailable notification services are reported in Settings. Settings also asks the session bus for a notification daemon, because the plugin reports permission as granted even when none is running.

## Crash recovery

Pid of the aria2 child is recorded. Next launch kills a leftover process before starting fresh.

## Updates

- Only the AppImage updates itself. A copy from a package belongs to the package manager: Garia does not check at launch, and Check for Updates says so.
- `APPIMAGE` alone does not prove it. A program that an AppImage starts inherits it, so the executable must also be inside `APPDIR`.

## Schemes

Built bundles register `garia://`, `magnet:`, and `.torrent`. Dev builds do not register — Open With / scheme tests need a built app.

## Related

- Code: `src-tauri/src/lib.rs`
- [features/browser-capture.md](../features/browser-capture.md)
