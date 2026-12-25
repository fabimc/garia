# Pause and resume

Pause and resume lets a user stop an active or queued download from its row action buttons and later start it again, with the row status updating to match.

## Sub-features

- `pause-row` pauses one active or queued download via the row Pause control.
- `pause-status` shows `data-status=paused` after pause.
- `pause-no-speed` — a paused row's Speed cell and the inspector's Speed fact read `—`, never the last aria2 speed (#158).
- `resume-row` resumes a paused download via the row Resume control in the action group.

## How to get to it (user POV)

- On an active row, choose the Pause control in the row action group (aria-label `Pause`).
- On a paused row, choose Resume (aria-label `Resume`).
- Choose `Pause all` in the header — bulk path; map it only when proving that control.
- Press Space with a row selected — keyboard path.

## Driving it with control-garia

Preconditions:

- `./helpers/control-garia doctor` reports `ok: true`.
- An active seeded row named `Ubuntu 24.04 Desktop.iso` is present (mock default).

- **Locate active row.** Choose Active. Run `./helpers/control-garia browser filter --name Active`. A row for `Ubuntu 24.04 Desktop.iso` is listed with active status.
- **Pause.** Choose Pause on that row. Run `./helpers/control-garia browser pause-named --name 'Ubuntu 24.04 Desktop.iso'`. Command exits 0 and reports `status: "paused"`.
- **Confirm in Paused filter.** Choose Paused. Run `./helpers/control-garia browser filter --name Paused`. The Ubuntu row is visible.
- **No stale speed.** Choose All Downloads. Run `./helpers/control-garia browser filter --name "All Downloads"`, then `./helpers/control-garia browser eval --expr "document.querySelector('#download-list .dl-item[data-gid=aaaa1111] [data-col=speed]').textContent"`. The speed cell reads `—`.
- **Proof.** Run `./helpers/control-garia browser snapshot --path pause-resume/paused.aria.txt` and `./helpers/control-garia browser screenshot --path pause-resume/paused.png` while the Ubuntu row is paused. Artifacts show the paused Ubuntu row. Optionally `./helpers/control-garia rpc aria2.tellWaiting '[0,100,["gid","status","files"]]'` includes a paused Ubuntu path.
- **Resume.** Choose Resume on the Ubuntu row. Run `./helpers/control-garia browser click-named --name 'Ubuntu 24.04 Desktop.iso' --action resume`. The row `data-status` is `active`.

## Gotchas

- Check speed in All Downloads. The Paused view shows only the Size column, so the speed cell is absent there. With the row selected, `#detail-pane [data-fact="speed"] dd` also reads `—`.
- The stock mock zeros a paused row's speed in `tellWaiting`. To reproduce aria2 leaving the last speed on a paused row, serve a copy of `mock-rpc.js` that keeps `downloadSpeed` on paused rows.
- Pause the seeded Ubuntu ISO, not a seeding torrent. Garia treats stop-seeding as remove, not pause.
- After pause, the row leaves the Active filter. Assert in All Downloads or Paused. A row click refreshes the list immediately. `pause-named` and `click-named` follow the row by `data-gid`, so their reported `status` stays correct after the row leaves the current filter.
- `Pause all` pauses every row with `data-status` `active`. It does not pause queued rows, and it ignores selection. It appears in All Downloads and Active, and it is disabled when no row is active. Do not treat a disabled `#pause-all` as a pass.
