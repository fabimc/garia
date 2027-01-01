# Check for updates

Garia → Check for Updates asks GitHub for a newer release, but only in the AppImage. A copy installed as a package says that it updates with the rest of the system, and never offers an update at launch. This is native-only: browser-dev has no menu bar.

## Sub-features

- `update-package` outside an AppImage, the Updates dialog says the copy updates with the rest of the system.
- `update-appimage` in an AppImage, the Updates dialog shows the answer from GitHub.

## How to get to it (user POV)

- Menu bar: **Garia → Check for Updates…**.

## Driving it with control-garia

Preconditions:

- The host tools and debug build that [native-quit](./native-quit.md) needs, plus ImageMagick `convert`. `update-appimage` also needs network access to github.com.

- **Package.** From `.agent/skills/verify-garia/`, run `./helpers/native-omarchy update-package`. `update-package-01-dialog.png` in `evidence/native-omarchy/` shows "This copy was installed as a package, so it updates with the rest of your system."
- **AppImage.** Run `./helpers/native-omarchy update-appimage`. The debug build runs with the environment of an AppImage. `update-appimage-01-dialog.png` shows anything but the package message: up to date, a newer version, or the reason the check failed.

## Gotchas

- Exit 0 proves nothing for these two modes. Read the screenshot.
- "Could not fetch a valid release JSON from the remote" means that the latest release has no `latest.json`. It is uploaded only when the release is signed (see `docs/Building.md`).
- Downloading and installing an update is not covered. That needs a real AppImage and a newer signed release.
