# Follow the Omarchy theme

On Omarchy, the main window, Settings, and their menu bars take their colors from the current theme and change as soon as the theme does. Anywhere else Garia keeps its own light or dark colors. This is native-only: browser-dev has no theme to read.

## Sub-features

- `theme-launch` Garia opens in the colors of the current theme.
- `theme-switch` both open windows change color when the theme changes, without a restart.
- `theme-menus` the menu bar and an open menu have the theme's colors too.
- `theme-none` with no Omarchy theme, both windows use Garia's own colors.

## How to get to it (user POV)

- Omarchy: pick a theme from the Omarchy menu while Garia is open.
- There is no setting for it in Garia.

## Driving it with control-garia

Preconditions:

- The host tools and debug build that [native-quit](./native-quit.md) needs, plus ImageMagick `convert`. Build after every change in `src/`: the pages are inside the binary.
- No `control-garia launch` instance and no Omarchy are needed. `native-omarchy` owns its display (`:98`, override `GARIA_NATIVE_DISPLAY`) and a throwaway HOME, and takes its palettes from the test fixture of stock themes.

- **Launch, switch, and no theme.** From `.agent/skills/verify-garia/`, run `./helpers/native-omarchy theme`. It opens Garia and Settings in Tokyo Night, switches to Catppuccin Latte, Omiga Workbench, and Nord, opens the Garia menu, then removes the theme. Exit 0 means all nine `RESULT` lines in `theme.log` end in `ok`: the page color of both windows was the theme's background, or Garia's own at the end, and the menu bar had the color `src/theme.js` gives it. `theme-05-menu-open.png` shows the open menu.
- **Readable text.** Look at `theme-0*.png` in `evidence/native-omarchy/`. Contrast itself is covered by `npm test`, for every stock theme.

## Gotchas

- Do not run it at the same time as `native-quit`: both start an aria2c, and one window can then say "aria2 unreachable".
- The title bar belongs to the window manager. It does not follow the theme. With no Omarchy theme, the menu bar is GTK's own.
- The Settings notification warning is the sandbox's missing notification service.
- The helper replaces the theme folder the way Omarchy does. A real Omarchy session still needs a check on that machine.
