# Keep a large library responsive

Large download libraries remain scrollable, filterable, and selectable without doing unnecessary list work while the window is hidden.

## Sub-features

- `large-list-render` renders hundreds of download rows and keeps offscreen content inexpensive.
- `large-list-filter` filters a large library without blocking the interface for one long task.
- `large-list-select` lets the user select a row near the end of a large library.
- `large-list-restore` refreshes the list after the window becomes visible again.

## How to get to it (user POV)

- Open Garia and choose `All Downloads` in the Library sidebar.
- Search or choose a sidebar filter to narrow the library.
- Select any row, including one near the end of the list.
- Hide and restore the app window, then continue browsing the library.

## Driving it with control-garia

Preconditions:

- `./helpers/control-garia doctor` reports `ok: true`.
- Browser-dev mock RPC is serving its seeded catalog.

- **Seed a large library.** From `.agent/skills/verify-garia/`, add 500 unique rows to the mock:

  ```bash
  for i in $(seq 1 500); do
    ./helpers/control-garia rpc aria2.addUri "[[\"https://example.test/large-list/$i.dat\"]]" >/dev/null || exit 1
  done
  ```

- **Render and scroll.** Choose All Downloads with `./helpers/control-garia browser filter --name "All Downloads"`. Read `#view-count` with `./helpers/control-garia browser eval --expr "document.getElementById('view-count').textContent"`. It should report at least 500 items; scroll to the bottom and confirm the last row is visible.
- **Filter and select.** Choose Queued with `./helpers/control-garia browser filter --name Queued`. Mark the last visible row with `./helpers/control-garia browser eval --expr "[...document.querySelectorAll('#download-list .dl-item:not(.hidden)')].at(-1).dataset.probe='last'"`, then run `./helpers/control-garia browser click --css "[data-probe=last]"`. `./helpers/control-garia browser eval --expr "document.querySelector('#download-list .dl-item[aria-selected=true]')?.dataset.name"` returns `500.dat`. A click on `#download-list .dl-item:not(.hidden)` selects the first visible row, `Xcode_16.2.xip`, not a row near the end.
- **Restore after a hidden render.** Start filtering and hide the page in the same browser turn with `./helpers/control-garia browser eval --expr "document.querySelector('#filter-bar .nav-item[data-filter=all]').click(); Object.defineProperty(document,'hidden',{configurable:true,value:true}); document.dispatchEvent(new Event('visibilitychange'))"`. Then restore with `./helpers/control-garia browser eval --expr "Object.defineProperty(document,'hidden',{configurable:true,value:false}); document.dispatchEvent(new Event('visibilitychange'))"`. The visible All Downloads view and its row count recover after the next poll. This simulates the page lifecycle only; it is not proof of native Tauri window hiding.
- **Proof.** After the seed, All Downloads reports `524 items` and the last visible row can be hit-tested. Queued reports `505 items`. Capture `evidence/large-list-scale/` from this run. Older files in that folder may name a different seed.

## Gotchas

- Browser-dev evidence uses Chromium and mock aria2; it does not prove WebKitGTK paint or layout performance. The two differ: writing an unchanged value to the DOM costs nothing in Chromium, and most of a core with 3000 rows in WebKitGTK. Measure the CPU of `WebKitWebProcess` in the real app.
- Do not use the wall-clock total for adding the 500 mock rows as a render-time measurement.
- The hidden lifecycle simulation is not a substitute for testing hide/restore on a native Wayland session.
- The one-turn hide can finish the filter before `document.hidden` flips. A recovered count proves the view returns. It does not prove the hidden pass stopped mid-filter.
- The fake `document.hidden` value stays until `browser reload`. Reload before another journey on the same instance.
- Becoming visible starts a poll immediately.
