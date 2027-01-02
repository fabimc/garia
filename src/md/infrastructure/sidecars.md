# Infrastructure: Sidecars

Garia ships three tools so downloads do not depend on system package managers. `npm run sidecar` builds or fetches all three before `tauri dev` / `tauri build`.

## aria2 (bundled wins)

- Build from upstream 1.37.0 into `src-tauri/binaries/`.
- Must link only the OS (system OpenSSL / system zlib). Refuse to install a binary with external library dependencies.
- One source change: refuse an FTP command with a line break in it. The build stops if the change no longer fits.
- Trimmed: no Metalink, SFTP, Firefox cookie import, async DNS (unused).

## ffmpeg (bundled wins)

- Trimmed build: muxers/demuxers/parsers only for `-c copy` merges (~4 MB).
- No encoders, filters, network, or GPL parts → LGPL-2.1. Script checks size, linkage, and license surface.
- System `ffmpeg` is fallback only.

## yt-dlp (PATH wins)

- Opposite preference: user's PATH copy preferred; bundled zipapp is fallback.
- Sites break often; the updated user copy is the better bet.
- Zipapp needs Python 3.11+. Look past `/usr/bin/python3` to a newer system installation when needed.

## Packages without all three

- A distribution package can leave out ffmpeg and yt-dlp and depend on the system's. Garia then uses those.
- The license texts name only the copies that Garia ships. For a tool it does not ship, they say that the copy is the system's.

## Related

- Scripts: `scripts/sidecar.sh`, `scripts/build-*-sidecar.sh`, `scripts/fetch-ytdlp-sidecar.sh`
- [docs/Sidecars.md](../../../docs/Sidecars.md)
