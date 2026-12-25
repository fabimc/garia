# Feature: Schedule and queue hold

Two clocks and one verb. Enforced in Rust (`schedule.rs`), not only in the frontend.

## Why Rust owns it

aria2 resumes unfinished downloads from the session file before the webview paints. A shut window at 09:00 must already be shut by something that runs earlier than JavaScript. aria2 is often not listening at the first look, so Garia looks again within a moment, not a tick (15 s) later.
- Even that is too late at launch: offline, a whole stopped queue is tried and fails first. So `hold_before_start` pauses, in the session file, each download that may not run, before aria2 starts.

## A tick sees everything or does nothing

- All three aria2 lists come in one batch, with no limit. aria2 answers a batch from one moment. Read apart, a download that moves between lists is in none of them, and that reads as deleted.
- One tick at a time. The clock, Stop Queue and a settings save all start one.
- A tick forgets only gids that were on file when it began. A download added while it runs keeps its hold.

## Daily window

- Downloads run between two local times; held outside the window.
- Times are minutes since local midnight (survive DST). `end` before `start` wraps midnight (overnight).
- On first tick after launch, reconcile against the wall clock: open the window immediately if already inside it.

## Per-download start

- Add sheet or detail panel can name a start time for one download.
- Meaning: start at that time, **or** the next moment Garia is open after it. Not an alarm clock that wakes the computer.

## Stop Queue / Start Queue

- Stop Queue: pause running and queued work; nothing new starts. Seeding continues.
- Start Queue: release only what Garia stopped. A hand-paused row stays paused.
- Distinct UI status from a manual pause.

## Done action

- After the last unfinished download lands: none / sleep / shut down.
- Arm only after this run has had real work — launch onto an empty list must not sleep the machine.
- 30-second warning before sleep/shutdown.

## aria2 traps (measured on 1.37)

- Global `pause` via `changeGlobalOption` answers OK and does nothing → hold per download.
- `pause=true` on `addUri` starts paused; `getOption` does not report it (action, not stored setting).
- `forcePause` works on waiting and active downloads.

## Related

- Code: `src-tauri/src/schedule.rs`
- [docs/How-It-Works.md](../../../docs/How-It-Works.md)
