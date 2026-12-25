# Agent notes (Garia)

Verification skills live under `.agent/skills/` (`verify-garia`, `formal-verify-garia-schedule`).

## Maintain triggers

- After **UI journey** changes (frontend journeys, feature map, mock-RPC browser-dev harness): run pstack **`/maintain-verification-skill`** on `verify-garia`.
- After **schedule / decide** changes (`schedule.rs`, `schedule_tick`, Stop/Start Queue, per-download start, clock-driven pause/unpause): run pstack **`/maintain-formal-verification-skill`** on `formal-verify-garia-schedule`.

Do not edit product code inside a maintain run. All four schedule invariants (`UserPauseSafety`, `OverrideNoFight`, `NoStaleHold`, `OverrideStickyWhileGated`) are expected to pass under `.agent/skills/formal-verify-garia-schedule/scripts/run-tlc full`. Re-check them. Do not weaken the invariants.
