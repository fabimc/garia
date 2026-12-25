# Download details

Download details lets a user open a docked inspector for one download to inspect name, status, and source information beyond the row summary.

## Sub-features

- `detail-open` opens the detail inspector from a row name.
- `detail-title` shows the download name in `#detail-title`.
- `detail-close` dismisses the inspector with Close.

## How to get to it (user POV)

- Choose the download name on a row in the list.
- Right-click a row, then choose Details.
- Select a row and press Ctrl+I, or choose the Inspector button. Ctrl+I closes the inspector when it is already open.
- Press Escape, or choose the inspector Close button, to dismiss it.

## Driving it with control-garia

Preconditions:

- `./helpers/control-garia doctor` reports `ok: true`.
- Seeded row `Ubuntu 24.04 Desktop.iso` exists under All Downloads or Active.

- **Open details.** Choose the Ubuntu row name. Run `./helpers/control-garia browser open-detail --name 'Ubuntu 24.04 Desktop.iso'`. `#detail-pane` is visible and `#detail-title` contains `Ubuntu 24.04 Desktop.iso`.
- **Close.** Choose Close. Run `./helpers/control-garia browser click --css '#detail-close'`. The inspector is hidden.
- **Proof.** Re-open details and capture. Run `./helpers/control-garia browser open-detail --name 'Ubuntu 24.04 Desktop.iso'`, then `./helpers/control-garia browser screenshot --path download-detail/ubuntu.png` and `./helpers/control-garia browser snapshot --path download-detail/ubuntu.aria.txt`. Artifacts show the detail inspector and the Ubuntu title.

## Gotchas

- Click `.dl-name` to open the inspector. Enter and double-click also open it. Ctrl+I toggles it only when a row is selected. Row chrome alone only selects.
- Torrent parts use Files, Peers, and Trackers buttons with `aria-pressed`, not ARIA tabs. Assert the title first, then `[data-detail-tab][aria-pressed="true"]` if the journey needs the active panel.
- The inspector button label is `Show in folder`. Browser-dev shows that button when the row has bytes on disk. Opening the folder still needs Tauri and stays unverified here.
- The Close control is `#detail-close`, with accessible name `Close inspector`.
