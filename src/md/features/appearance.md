# Feature: Appearance

- Garia has its own light and dark palettes (`src/styles.css`) and follows the system preference.
- On Omarchy, Garia follows the current theme instead, live, in both windows. No setting: a theme there is a choice for the whole desktop.

## Omarchy theme

- The palette is `~/.local/state/omarchy/current/theme/colors.toml`. Garia only reads it. It never writes to Omarchy's files.
- A theme can come from any git repository. So Rust passes on only `#rrggbb` values; nothing else from the file reaches the page.
- Omarchy replaces the `theme` folder on a switch. So watch its parent, `current`, not the file. Do not poll.
- During a switch the folder is missing for a moment. Read after a short pause, or the window flashes Garia's own colors.
- The menu bar and its menus are GTK's, not the page's. `src/theme.js` sends them the page's own colors, so the contrast rule below covers them too. With no Omarchy theme, GTK keeps its own.
- No file, or a file without a background, foreground, and accent: Garia's own palette.

## Contrast

- Theme colors are made for terminals. Many are too weak for small text (Catppuccin Latte's yellow is 2.4:1 on its background).
- `src/theme.js` keeps the hue and moves a text color toward black or white until it has 4.5:1 on every surface it sits on. That includes a badge on a selected row under the pointer, and plain or gray text on a chosen option.
- On a mid-tone page, a badge's wash fades until its text can read.
- Light or dark comes from the colors, not from the theme's `mode`. Omiga Workbench says light and writes white on blue.
- `--on-accent` is on the accent and on the danger fill, so both fills must work with it.
- A test runs every stock Omarchy theme through this rule.

## Related

- Code: `src/theme.js`, `src-tauri/src/omarchy_theme.rs`
