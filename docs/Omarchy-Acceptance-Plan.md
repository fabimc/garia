# Omarchy acceptance plan

The project to get Garia accepted into Omarchy. Written 2026-12-31 against Garia `75d2e83`, [omacom/omarchy-pkgs](https://github.com/omacom/omarchy-pkgs) `b864e36` and [PR #2449](https://github.com/omacom/omarchy-pkgs/pull/2449) at `22c98f8`.

## Goal

`omarchy pkg add garia-bin` works on a stock Omarchy machine, because #2449 is merged and the package has been promoted to `stable`.

Being preinstalled, or getting its own entry in Omarchy's Install menu, is not a goal yet. Omarchy's own apps are C++ and Qt Quick, and Garia has no user base to point to. Revisit after the package has been in `stable` for a while.

## Where things stand

The packaging groundwork is done. The recipe exists, version 0.5.0 was installed, used and removed cleanly on a real Hyprland session (#109), and the Omarchy UX issues (#120 to #131) are closed.

The PR has been open since 2026-11-10 with no human review. Omarchy does not build a new contributor's PR until a maintainer labels it `build-approved` or the author is listed in `.github/VOUCHED.td`. So there are two problems: the PR would not pass today if someone did approve it, and nothing in it gives a maintainer a reason to look.

| # | Gap | Evidence | Weight |
|---|---|---|---|
| 1 | `release/owners.json` has no `garia-bin` line | `self-tests` is a required check and runs `bin/release-owners --check`, which fails on a stale file | Blocks merge |
| 2 | No stated Omarchy use case | Their `AGENTS.md`: "Do not submit unrequested third-party apps without a clear Omarchy use case" | Blocks merge in practice |
| 3 | Garia has its own updater, active in the package | It checks GitHub 4 seconds after launch and offers "Check for Updates…". Omarchy: "A package turns off the tool's own updater, since pacman owns updates" | Likely review objection |
| 4 | The recipe pins 0.5.0 | `master` is at 0.5.1, untagged, and holds unreleased security fixes (RPC secret in command lines, content policy, FTP line breaks) | Fix before asking |
| 5 | CI on `master` is red | `cargo audit`: 5 findings in `zbus` and `zvariant`, all medium | Fix before asking |
| 6 | The recipe declares only MIT | It ships GPL-2.0-or-later aria2c, LGPL-2.1 ffmpeg and Unlicense yt-dlp, and installs only Garia's licence text | Likely review objection |
| 7 | It bundles ffmpeg and yt-dlp | Both are already in `install/omarchy-base.packages` | Easy win |
| 8 | Garia ignores the Omarchy theme | Omarchy's app guide: "Follow the theme live, all of it". Our README calls this a non-goal | Strongest argument we could add |
| 9 | x86_64 only | At least 31 of the 40 `-bin` recipes there also ship aarch64. x86_64 only is still accepted | Not a blocker |

## Milestone 1: a release worth packaging (0.5.1)

In this repository. **Status, 2026-12-31:** steps 1 to 4 are done on `claude/practical-turing-ne6zrw` and pass the unit tests and a native run under Xvfb. Still to do: merge, step 5, and a check on a real Omarchy session.

1. **Clear the advisories.** `cargo update -p zbus@5.19.0 -p zbus@6.8.0 -p zvariant@5.15.1` resolves to 5.19.2, 6.12.0 and 5.15.2, which are the patched versions (checked with `--dry-run`, not yet built).
2. **Turn the updater off when a package manager owns the install.** Offer in-app updates only when `$APPIMAGE` is set. Otherwise skip the launch check, and have the menu item say that updates come from the system. Nothing is lost for `.deb` users: no release has published a `latest.json`, so the check has never worked.
3. **Follow the Omarchy theme.** Read `~/.local/state/omarchy/current/theme/colors.toml`, map it onto the existing CSS variables in `src/styles.css`, and update live on a theme switch. Details:
   - Watch for file events, do not poll. A switch replaces files and symlinks, so re-arm the watch each time.
   - Take `mode` from the file, because themes can be light or dark.
   - Derive text-on-accent and muted text so they keep the contrast that `8ddfe65` established. Test every stock theme, not only the default.
   - Without the file, keep today's palette. Never write to Omarchy's config.
   - Update `src/md/` first, then drop the "non-goal" sentence from the README.
4. **Stop aria2c when Garia gets SIGTERM.** In #109 the engine outlived the app. The next launch cleans it up, but a reviewer who runs `pkill garia` will see it.
5. **Tag and publish v0.5.1**, following [Releasing](Building.md#releasing).

Done when: CI is green on `master`, v0.5.1 is published with the Arch tarball, and a theme switch recolours a running Garia on a real Omarchy session.

## Milestone 2: a recipe that passes

On the PR branch, `fabimc/omarchy-pkgs` `copilot/add-garia-bin`. Push everything at once: `build-approved` is cleared by every new commit.

1. **Add the ownership line** to `release/owners.json`, in alphabetical place. This is what their generator produces for the current recipe:

   ```json
   {"dir":"garia-bin","pkgbase":"garia-bin","arches":["x86_64"],"names":["garia-bin"],"provides":["garia"],"replaces":[]},
   ```

2. **Bump to 0.5.1** and refresh the three checksums.
3. **Use the system ffmpeg and yt-dlp.** Stop installing the bundled copies, and depend on `ffmpeg` and `yt-dlp` in place of `python`. No code change is needed: Garia already falls back to a system ffmpeg and already prefers a system yt-dlp. It removes about 8 MB, two licences and two things Omarchy would have to trust us to patch.
4. **Keep the bundled aria2c and say why.** It carries our fix for line breaks in FTP commands, which stock 1.37.0 lacks. It stays private in `/opt/garia/bin`.
5. **Declare the licences**: `license=('MIT' 'GPL-2.0-or-later')`, with aria2's `COPYING` installed beside ours and a pointer to the patch and build script.
6. **Delete `garia-bin.install`.** Arch's own pacman hook refreshes the desktop database, and `namcap` flags the duplicate. Drop `desktop-file-utils` with it.
7. **Correct `depends`.** The binaries link `libdbus-1`, `libgcc_s` and `libstdc++`, and the package installs hicolor icons; none of those is listed.
8. **Run `namcap`** on the recipe and the package. It has never been run.

Done when: their five fast checks, `bin/release-owners --check` and `bin/build --package garia-bin` pass on Arch, and the #109 checklist is repeated for 0.5.1.

## Milestone 3: make the case

Many PRs are waiting (a title search for "add" finds about 455 open), and a silent one stays silent. The outside apps that did merge had a maintainer's label or a vouched author, and something specific to Omarchy: `pods`, for example, ships a bar widget and both architectures.

1. **Rewrite the PR description.** Lead with the use case and a screenshot of Garia in two Omarchy themes. Then what it installs, how updates arrive, what was tested and at which commit. The current text describes testing at a commit that has since been replaced.
2. **State the use case plainly.** Suggested: *Omarchy has no download manager. Its Chromium extension hands a video page to yt-dlp, but nothing queues, resumes, schedules or limits downloads, and nothing opens a `.torrent` or magnet link. Garia does, is driven from the keyboard, and follows the theme.* (Nothing in the `omarchy` repository registers a torrent or magnet handler or installs a torrent client; confirm on a clean install.)
3. **Answer the open bot question.** Greptile asked what `provides` and `conflicts` do to someone with a `garia` package. Omarchy ships none, so they only affect a self-built one. Say so in the description, which their rules require anyway.
4. **Show demand.** Post in Omarchy's [Suggestions](https://github.com/omacom/omarchy/discussions/categories/suggestions), which is where their issue template sends ideas, and link the PR. Bring a few real users: the repository has 0 stars and v0.5.0's tarball has 7 downloads.
5. **Ask once, clearly,** for `build-approved`, on the PR and in their Discord.

Expect the comparison with bar plugins. At least four aria2 or yt-dlp download plugins have been submitted to Omarchy's plugin marketplace. Garia's answer is a full app: torrents with per-file priority, schedules, site logins and lists of thousands of rows.

Done when: a maintainer has approved the build or given a clear no.

## Milestone 4: widen it

None of this should hold up milestone 3.

- **aarch64.** Omarchy treats ARM as a first-class platform. Add an ARM job to `release.yml`, let `package-linux-arch.sh` take the architecture instead of requiring x86-64, then use `source_x86_64` and `source_aarch64` in the recipe and regenerate the ownership line. The sidecar scripts already accept any Linux triple when built natively. Needs a test on real ARM hardware.
- **AUR.** Publish the same recipe there. #112 set this aside to focus on Omarchy's repository, but seven weeks of silence changes that. It needs nobody's approval, Omarchy users can install from _Install > AUR_, and it produces the demand evidence milestone 3 lacks.
- **After merge.** The package lands in `edge` first and reaches `stable` by promotion. Update the README, the site and `docs/Browser-Capture.md`, then close #108 and #110.

## If the answer is no

Keep the AUR package as the Omarchy install path. Milestones 1 and 2 are worth doing regardless, since they fix the release and the package for every Arch user. A small bar plugin that talks to a running Garia would be the next route in.

## Decisions for the maintainer

1. **Theme following** reverses the README's stated non-goal. Agreed 2026-12-31.
2. **AUR** reverses the decision in #112. Agreed 2026-12-31: publish once milestone 2 is done.
3. **aarch64** before or after asking for review. Recommended: after.

## Not verified

- Arch's package mirrors are blocked where this review ran. The current recipe was built with `makepkg --nodeps` and passed their five fast checks, but `namcap`, a full dependency check and a graphical run were not possible.
- The milestone 2 recipe changes have not been built.
- Whether Arch Linux ARM carries a suitable `webkit2gtk-4.1`.
