# Feature: Browser capture

Catch downloads that start outside the app: clipboard, `garia://` links, and the browser extension.

## Three sources, three promises

| Source | Meaning | Default UI |
|--------|---------|------------|
| `clipboard` | Offer — copy is not a request | Banner / confirm |
| `scheme` | Instruction (bookmarklet, Open With) | Queue or quality picker |
| `extension` | Browser intercepted a click/download | Confirm sheet (unless quiet) |

Quiet mode skips the banner and confirm sheet. Magnets always pass the clipboard extension filter.

## Rules

- Ignore the first clipboard contents at launch (leftover copy must not greet the user).
- Extension sends the **page** for video, not the stream URL — playlists still work; no need to play first.
- Hold Alt (or Ctrl) on a file link to leave that download with the browser. Download takeover skips the browser download that click starts, once, matched on the link URL or its redirect target.
- The extension acts only on a person's click (`isTrusted`). A page must not be able to open Garia by clicking its own links or the Download chip. Downloads a page starts by script go through download takeover.
- `confirm` from the extension: ask name/folder/start-vs-queue. Video pages still use the quality picker as confirm.
- Referrer from the page goes to aria2 as `Referer` (hotlink protection).
- Suggested filename becomes aria2 `out` when the URL has no useful path.
- The extension keeps handoff tabs open until the user closes them. A browser
  protocol prompt may need an answer, and the extension cannot confirm delivery.

## Schemes and document types

`garia://`, `magnet:`, and `.torrent` are registered in the Linux bundle (`tauri.conf.json`). They work from a built app, not from `tauri dev` (no registered bundle).

## Extension package

Lives in `extensions/garia`. The package supports Chromium and Firefox.

## Related

- Code: `src-tauri/src/catch.rs`, `extensions/garia`
- [docs/Browser-Capture.md](../../../docs/Browser-Capture.md)
