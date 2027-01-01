# Building Garia

Garia is a Linux desktop app. The [root README](../README.md) has the short path; this page covers requirements, development, release builds, and the GitHub Release workflow. The bundled aria2, ffmpeg, and yt-dlp are documented in [Sidecars](Sidecars.md).

## Requirements

| Tool | Version | Install (Debian/Ubuntu) |
|------|---------|-------------------------|
| [Rust](https://www.rust-lang.org/) | 1.90+ | [rustup](https://rustup.rs/) |
| [Node.js](https://nodejs.org/) | 18+ | distro package or nvm |
| WebKitGTK + build deps | — | see below |

```sh
sudo apt-get install -y \
  build-essential curl wget file \
  libxdo-dev libssl-dev zlib1g-dev pkg-config \
  libwebkit2gtk-4.1-dev libayatana-appindicator3-dev \
  librsvg2-dev patchelf
```

Garia builds and bundles aria2 and ffmpeg. Video downloads use the bundled yt-dlp zipapp or one on `PATH`; the zipapp needs Python 3.10 or newer.

## Development

Install JavaScript dependencies:

```sh
npm install
```

Start the app in development mode:

```sh
npm run tauri dev
```

The first run takes a few minutes while Cargo compiles Tauri and the sidecar scripts build aria2 and ffmpeg. Subsequent runs reuse those binaries.

`npm run sidecar` builds sidecars for the current Linux host and fetches yt-dlp. Cross-compiling sidecars is not supported.

## Building a release

```sh
npm run tauri build
```

The build produces an AppImage and a `.deb` under `src-tauri/target/release/bundle/appimage/` and `src-tauri/target/release/bundle/deb/`. Prefer the `.deb` when you want the package manager to register `garia://`, magnet, and `.torrent` associations; the AppImage is the portable single-file option. Releases also include `garia-<version>-linux-x86_64.tar.gz` for Arch-based distributions.

The transparent master artwork is `app-icon.svg`. After changing it, regenerate the tracked PNG icons for the app, desktop, extension, and website:

```sh
icons="$(mktemp -d)"
npx tauri icon app-icon.svg --output "$icons/sizes" --png 16 --png 32 --png 48 --png 64 --png 96 --png 128 --png 512 --png 1024
npx tauri icon app-icon.svg --output "$icons/tauri"
cp "$icons/sizes/1024x1024.png" app-icon.png
cp "$icons/sizes/96x96.png" src/assets/logo.png
for file in src-tauri/icons/*.png; do cp "$icons/tauri/${file##*/}" "$file"; done
for size in 16 32 48 128; do cp "$icons/sizes/${size}x${size}.png" "extensions/garia/icons/$size.png"; done
for size in 16 32 64; do cp "$icons/sizes/${size}x${size}.png" "site/assets/favicon-$size.png"; done
cp "$icons/sizes/512x512.png" site/assets/icon-512.png
rm -rf "$icons"
```

Only the tracked PNG files under `src-tauri/icons/` are needed; the CLI also emits platform assets that are not used by Garia.

A release build can create updater artifacts when `TAURI_SIGNING_PRIVATE_KEY` is configured:

```sh
export TAURI_SIGNING_PRIVATE_KEY_PATH="$PWD/.tauri/garia.key"
```

Keep that file out of Git and back it up. Set the key contents in the GitHub Actions secret `GARIA_SIGNING_PRIVATE_KEY` to sign CI releases; set `GARIA_SIGNING_PRIVATE_KEY_PASSWORD` only when the key is encrypted. Without the key, the release workflow builds packages without updater signatures.

## Releasing

1. Bump `version` in `src-tauri/tauri.conf.json`, `package.json`, and `src-tauri/Cargo.toml` (and the `garia` entry in `src-tauri/Cargo.lock`), and merge to `master`.
2. Tag the release as `v<version>` and push the tag.
3. The Release workflow builds the Linux AppImage, `.deb`, and Arch-compatible tarball, and drafts a GitHub release. When the updater key is present it also signs the update payload and uploads `latest.json`.
4. Publish the draft from the Releases page (drafts are only visible when signed in with write access). When generating release notes, set the previous tag to the last *published* release, so the notes cover everything users are upgrading from.
5. In the AppImage, Garia → Check for Updates reads `latest.json` from the latest published release. A release without `latest.json` is invisible to it.

The first published release is what makes Check for Updates have something to find. Until then the menu says it could not check, and a quiet launch check stays quiet.

For an alpha, mark the GitHub release as a pre-release after the draft is up; the workflow opens a regular draft by default.

## Project structure

```
garia/
├── src/                  # Frontend (HTML, CSS, JS)
├── docs/                 # This documentation
├── extensions/garia/     # Chromium and Firefox browser capture
├── scripts/              # Linux sidecar builders and packagers
└── src-tauri/            # Tauri / Rust backend and configuration
```
