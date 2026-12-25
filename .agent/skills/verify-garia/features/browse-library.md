# Browse the download library

Browse the download library lets a user see seeded downloads, switch sidebar filters, and confirm Garia is connected to aria2 before acting on any row.

## Sub-features

- `library-connect` shows delayed engine startup, an unavailable state, and the live aria2 connection.
- `library-all` lists every seeded download under All Downloads.
- `library-filter-active` shows only active transfers.
- `library-filter-queued` shows queued waiting rows.
- `library-filter-torrents` shows magnet and torrent rows.
- `library-filter-rest` shows Seeding, Paused, Completed, and Failed.

## How to get to it (user POV)

- Open Garia and read the status bar connection label.
- If aria2 takes over one second to respond, read the engine status above the list.
- Choose `All Downloads` in the sidebar Library group.
- Choose `Active`, `Queued`, `Torrents`, `Seeding`, `Paused`, `Completed`, or `Failed` in the same sidebar.

## Driving it with control-garia

Preconditions:

- `./helpers/control-garia doctor` reports `ok: true`.
- Browser-dev mock is serving its seeded catalog (Ubuntu ISO, queue items, torrents, errors).

- **Confirm connection.** Read the status bar. Run `./helpers/control-garia browser eval --expr "document.getElementById('conn-text').textContent"`. The result contains `aria2 ·`.
- **Delayed startup and unavailable engine.** After a healthy doctor, run `./helpers/control-garia stop-mock`, then `./helpers/control-garia browser reload`. Reload returns once `#conn-text` has text. Doctor now fails. Read `#conn-text` and `#engine-status` immediately. The first read shows `connecting…`, and `#engine-status` stays hidden for the first second. Read again after one second and before five seconds. `#engine-status` reads `Starting downloads engine or loading downloads…`. Read again at or after five seconds. `#conn-text` is `aria2 unreachable` and `#engine-status` reads `Downloads engine unavailable. Garia will keep trying to connect.` Then run `./helpers/control-garia cleanup` and launch again before any other journey.
- **All Downloads.** Choose All Downloads. Run `./helpers/control-garia browser filter --name "All Downloads"`. `#view-title` is `All Downloads` and `#download-list .dl-item` count is greater than zero.
- **Active filter.** Choose Active. Run `./helpers/control-garia browser filter --name Active`. `#view-title` is `Active`. Every visible row has `data-status` `active` or `merging`. `nixos-25.05-x86_64.iso` is not in this view.
- **Queued filter.** Choose Queued. Run `./helpers/control-garia browser filter --name Queued`. `#view-title` is `Queued` and a seeded waiting file such as `Xcode_16.2.xip` appears.
- **Torrents filter.** Choose Torrents. Run `./helpers/control-garia browser filter --name Torrents`. Visible names include `archive-linux-isos` and `nixos-25.05-x86_64.iso`.
- **Other library filters.** Run `./helpers/control-garia browser filter --name Seeding`, then `Paused`, `Completed`, and `Failed`. Each sets `#view-title` to that label and shows at least one seeded row. Seeding shows `nixos-25.05-x86_64.iso`. Paused shows `Blender 4.3 macOS arm64.dmg`.
- **Proof.** Capture the Active view. Run `./helpers/control-garia browser snapshot --path browse-library/active.aria.txt` and `./helpers/control-garia browser screenshot --path browse-library/active.png`. Artifacts show the `garia` wordmark, `aria2 ·` connection text, view title `Active`, and active download names.

## Gotchas

- Doctor can pass HTTP while `#conn-text` still says `connecting…` if you skip the helper's ready wait. Require `aria2 ·` before filtering.
- Filter labels are the visible `nav-label` text (`Queued`, not `waiting`).
- Empty filters are a failure against the seeded mock, not a soft pass.
- A seeding torrent is not Active. The list renames an active seeder to `seeding`.
- `some-collection.torrent` is a seeded failed row. It is not a Torrents row.
- The default mock answers immediately, so the starting and unavailable screens need `stop-mock` and a reload. Those screens do not measure native cold-start or sidecar timings.
- `stop-mock` ends the healthy instance. Launch again before driving another feature.
- Native tray and dock counts of running downloads are not covered in browser-dev.
