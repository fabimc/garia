# Keyboard-first download journey

The keyboard path covers adding a URL, filtering the library, pausing and resuming a row, activating a focused row button, opening details, deleting a queued row, and closing the topmost surface. Browser-dev can verify shortcut copy and focus behavior; hide/restore and Quit require the native app.

## Sub-features

- `keyboard-add` opens Add download, submits a URL, and shows its row.
- `keyboard-filter` moves among sidebar filters with arrow keys and applies one with Enter.
- `keyboard-pause-resume` pauses and resumes the selected row with Space while preserving focus.
- `keyboard-row-controls` activates a focused row button (Retry, Pause/Resume, Show in folder, Delete, the name) with Enter or Space instead of running the list shortcut on the selection. Focus stays on the button when the list changes order, also while the key is down.
- `keyboard-delete` removes a queued row with the keyboard and leaves no false error when aria2 has no result to purge.
- `keyboard-inspector` opens details with Ctrl+I.
- `keyboard-row-menu` opens the focused row's context menu with Shift+F10 or the Menu key.
- `row-menu-short-window` keeps the row menu inside a short (tiled) window: it never opens above the top edge, scrolls when taller than the window, and stays open while it scrolls.
- `keyboard-escape` closes a dialog before the inspector.
- `keyboard-help` opens Help with Ctrl+Shift+/ and shows the keyboard and file-location guidance.
- `keyboard-help-scroll` reaches the keyboard-only path inside the height-limited Help sheet.

## How to get to it (user POV)

- Press Ctrl+N.
- Use Tab to reach the sidebar; use Up / Down to move between filters and Enter to apply one.
- Focus a download row to move through, pause, resume, inspect, or delete it.
- Focus a row button and press Enter or Space to activate it; use Ctrl+Delete or Ctrl+Backspace to remove a selected row.
- Press Ctrl+Shift+/.
- Native only: close the window to hide Garia, restore it from the tray or launcher, and use Ctrl+Q to exit (see [native-quit](./native-quit.md)).

## Driving it with control-garia

Preconditions:

- Launch the browser-dev instance with `./helpers/control-garia launch`; require `./helpers/control-garia doctor` to report `ok: true` and `ownedByUs: true`.

- **Add by keyboard.** Run `./helpers/control-garia browser press --key Control+n`. `#modal-overlay` is visible and `#modal-url-input` has focus. Fill `#modal-url-input` with a unique URL and press `Control+Enter`; the dialog closes and one matching row appears.
- **Filter by keyboard.** Focus `#filter-bar .nav-item[data-filter=all]`, press `ArrowDown`, then `Enter`. The Torrents filter is active and the focus ring remains visible.
- **Pause and resume.** Press `ArrowDown` until the active row is selected. Arrow keys move from the current selection, or select the first visible row when nothing is selected. They do not select whichever row merely has focus. Press `Space`. The selected row becomes paused and keeps focus. Press `Space` again; it becomes active and keeps focus.
- **Row menu.** In Completed, press Ctrl+F, then Tab once. Focus lands on the first Completed row. That is `annual-report.pdf` on a fresh launch, and `lands-in-15-seconds.mp4` once it finishes. Press `Shift+F10`: `#row-menu` opens next to the row, the row becomes selected, and the first menu item has focus. `ArrowDown`/`ArrowUp`/`Home`/`End` move among the items. Press `Escape` and check focus returns to the row; repeat with `ContextMenu`, then press `Tab`: the menu closes and focus returns to the row. On an active row, open the menu and press `Enter` on Pause: the row pauses and keeps focus. With multiple rows selected, focus one of them and open the menu again: the selection stays intact. Plain `F10` must not open it. Right-click an unselected row and check the menu still opens at the pointer and selects that row.
- **Row menu in a short window.** Run `./helpers/control-garia browser viewport --width 900 --height 300`. Press `Shift+F10` on an active row (`browser press --css '#download-list .dl-item[data-status=active]' --key Shift+F10`). `#row-menu` top is at least 8px, its bottom is inside the window, the first enabled item (Pause) has focus, and the menu scrolls (`scrollHeight > clientHeight`). Press `End`: Delete has focus and is scrolled into view, and the menu is still open. Press `Escape`: focus returns to the row. Restore with `browser viewport --width 1280 --height 800`; the menu then opens beside the row without scrolling.
- **Row controls.** Select the active Ubuntu row, press `Control+f`, then Tab to `[data-gid="cccc4444"] [data-action="retry"]` and press `Enter`. RPC sees `aria2.addUri`, `#detail-pane` stays hidden, and the Ubuntu row stays active. Space on another row's Retry behaves the same. `node --test helpers/keyboard-activation.test.mjs` covers every row control with both keys; it launches and cleans up its own instance, so run it with no instance live.
- **Delete a queued row.** Filter to Queued and press `ArrowDown` until a queued row is selected, then `Control+Delete`. The confirmation opens with Cancel focused; press `Tab`, then `Enter`. The row disappears and `#notice-banner` stays hidden.
- **Inspector and Escape.** With a row selected, press `Control+i` to open the inspector. Press `Control+n`, then `Escape`: the Add dialog closes and the inspector stays open. Press `Escape` again; the inspector closes.
- **Help.** Press `Control+Shift+/`. The Help sheet opens and contains the “Keyboard-only path” instructions with Ctrl shortcut labels and the “Show in folder” note. Focus lands on `.help-body` (the labelled “Help topics” region). The sheet is height-limited in browser-dev and in the app, so at a short viewport (for example 1100×520) press `PageDown` until the “Keyboard-only path” entry is in view and confirm Done stays visible. To check the in-app sheet in browser-dev, add the `in-app` class to `<html>` before opening Help; its max-height is the shared sheet value, `100vh - 32px`.
- **Proof.** `evidence/keyboard-journey/` contains the browser-dev add, filter, pause/resume, delete, and Help snapshots and screenshots, including `keyboard-delete.aria.txt`, `help-scroll.aria.txt`, and their `.rows.json` / `.png` files. `row-menu-short-window-open.png` / `-end.png` / `-open.aria.txt` prove the short-window menu; `before-master-menu-open.png` shows the pre-fix clipping (menu top at -58px).

## Gotchas

- Browser-dev does not provide native menu accelerators, tray restore, window hide, or Quit. Do not claim those native paths verified.
- The mock has seeded paused rows; use an active row for the pause/resume path.
- `browser viewport` resizes the real window and persists across calls and `browser reload`; restore it before driving other recipes. Per-connection emulation (`Emulation.setDeviceMetricsOverride`) is lost when each `browser` call disconnects.
- Under `browser reload --tauri-stub`, Ctrl+N does nothing. Use `#open-modal-btn` on a stubbed page.
- A sidebar filter does not clear the selection. After an earlier journey, Tab from the search field can skip the list. Start the row-menu step from a fresh launch, or select a visible Completed row directly.
