# Plan: Gesture mode on G-series buttons (G502 X) — cursor-motion spotlight with frozen pointer

Status: **proposed** — awaiting sign-off before implementation.
Scope: macOS first (user's machine); Linux/Windows must not regress.

## 1. Problem

Gesture mode (spotlight adjust while held) exists only for controls with an HID++
raw-XY divert (`0x1b04`): the dedicated gesture button, the MX Master 4 haptic
panel, DpiToggle, and Back/Forward/Middle. The G502 X's G6–G9 buttons have **no
CID** — they are captured through the `0x8110` button spy, whose reports carry
press/release edges only, no motion. The firmware offers no channel to request
motion on them, and the OS hook never sees their native HID reports while host
mode mutes them.

Today a `ToggleSpotlight` binding on a G button would toggle the spotlight
(spy edges reach `InputDispatcher::dispatch` → `start_spotlight`, which has no
button whitelist) but the runtime radius/dim adjust would be inert: no
`CapturedInput::RawMotion` is ever produced for a spy-captured button.

## 2. Chosen design

**Cursor-motion spotlight adjust with a frozen pointer**, driven from the OS
event tap instead of device raw-XY:

- Press edge on a G button whose binding is `ToggleSpotlight` → spy report →
  `start_spotlight` claims the trigger (already works) **and** the dispatcher
  arms the freeze in the hook maps.
- While armed, the tap suppresses pointer motion from remappable Logitech
  sources and feeds the swallowed deltas into `SpotlightController::adjust`
  (dy → radius, dx → dim — same axes and scales as the raw-XY path).
- Release edge → spy `ButtonUp` → `end_spotlight` commits (existing flow) and
  disarms the freeze.

The user's stated flow ("press to start, movement manipulates params, release
commits, second press toggles off") is preserved; only the motion source
differs from the MX path, and the pointer stands still during manipulation —
the MX-like feel.

### Why suppression, not cursor polling

- The tap already receives `MouseEvent::Moved` with per-event deltas on all
  three platforms (`macos/translate.rs`, `linux.rs` REL_X/REL_Y,
  `windows/hook.rs` `motion_delta`). No new FFI, no polling loop.
- Suppression in an active HID tap is the same primitive the remapper already
  uses; the freeze adds no new hazard class, only a new decision in the
  callback.
- Polling `CGEventGetLocation` from the tap thread is a WindowServer round trip
  — forbidden by the freeze-hazard contract in `openlogi-hook/AGENTS.md`.

### Key architectural decision: freeze state lives in `HookMaps`, claims in the dispatcher

`HookMaps` is the one structure both threads read (`try_read` only, never
blocking): the tap callback thread and the gesture watcher thread. The claim
must be made by the watcher (it owns `spotlight_triggers` and the spy edges),
but the tap must see it — so:

- **New field** `HookMaps::spotlight_freeze: bool` (plus a `pub(crate)` setter
  used by the orchestrator/dispatcher path). Published by the watcher on claim
  and release.
- **Tap thread** reads it in `handle_moved` and, when set, suppresses motion
  from remappable sources and forwards the deltas off-thread.
- No new shared structure, no lock the callback did not already hold.

Deltas are forwarded through the **existing off-thread action worker pattern**
(`spawn_action_worker`): the tap callback must never block, and
`SpotlightController::adjust` takes a mutex — so the tap queues `(dx, dy)` into
a bounded `SyncSender` and the worker calls `adjust`. Queue full → drop the
sample and pass motion through (fail open, same policy as `try_queue_action`).

## 3. Work breakdown

### Phase A — core: G-button eligibility for the spotlight role (no UI toggle yet)

Goal: a plain `Single(ToggleSpotlight)` binding on G6–G9 is representable in
config and reaches dispatch. This is the minimum that makes the feature
configurable by hand (TOML) and testable end to end.

1. `crates/openlogi-core/src/binding/button.rs`
   - Add `pub fn supports_spotlight(self) -> bool` — the buttons that may carry
     `ToggleSpotlight` as a *plain single binding*: `ButtonId::ALL` gesture
     sources **plus** `G_BUTTONS`. Deliberately **not** folded into
     `supports_gesture_mode` (see §4 rejected alternatives).
2. `crates/openlogi-core/src/binding/gaming.rs`
   - Update `g_buttons_offer_neither_gesture_mode_nor_wheel_hold`: keep the
     `!supports_gesture_mode` and `!supports_wheel_hold` assertions, and note
     that spotlight eligibility is asserted separately (the doc comment already
     anticipates this revision).
3. Config: **no change**. `button_bindings_for` already seeds `G_BUTTONS` from
   `default_binding_on(layout, …)` and stores explicit bindings for them, so a
   hand-written `[devices.serial:…bindings] G7 = "ToggleSpotlight"` round-trips
   today. Verify with a core test rather than adding API.

Verification: `cargo test -p openlogi-core`.

### Phase B — hook: the freeze decision in `handle_moved`

1. `crates/openlogi-agent-core/src/runtime/hook.rs`
   - `HookMaps::spotlight_freeze: bool` + setter.
   - `handle_moved`: when `spotlight_freeze` is set **and**
     `source_is_remappable(device)` — note `Moved` currently carries no
     `device` field; add one (best-effort, like `Button`'s) so the freeze only
     swallows the configured mouse's motion, never a trackpad's — queue
     `(delta_x, delta_y)` to the adjust worker and return `Suppress`.
     Otherwise behave exactly as today (pass through).
   - Add `MouseEvent::Moved { device }` in `openlogi-hook` on all three
     backends (macOS: sender attribution already exists for scroll; Linux/Windows:
     `None`, which the remap policy already treats as "may remap" off macOS).
   - Extend the existing action worker (or add a sibling) to accept
     `QueuedAction::SpotlightAdjust(i16, i16)` and call
     `SpotlightController::adjust`. The controller is `Clone` (Arc inside), so
     the worker can hold it without a new lifetime.
   - `CaptureInterrupted` must clear the freeze decision path the same way it
     cancels `HOLD` — a lost button-up must not leave the pointer frozen.
2. `openlogi-hook` tests for the new `Moved` field and the attribution
   fallbacks; `openlogi-agent-core` tests for the freeze decision (frozen when
   set + remappable source, pass-through otherwise, pass-through on
   `CaptureInterrupted`).

Verification: `cargo test -p openlogi-hook`, `cargo test -p openlogi-agent-core hook`.

### Phase C — dispatcher: claim arms and disarms the freeze

1. `crates/openlogi-agent-core/src/watchers/gesture/dispatch.rs`
   - `start_spotlight`: when the claimed button is **not** an HID++ gesture
     source (i.e. a spy-captured G button — raw-XY sources already deliver
     `RawMotion` and must not double-adjust), set
     `hook_maps.spotlight_freeze = true` via the existing `hook_maps` field on
     `InputDispatcher`.
   - `end_spotlight`: clear it. `cancel_session` must clear it too (device
     disconnect mid-hold).
   - The G-button press edge is already claimed today; this phase only adds the
     freeze side effect.
2. Tests mirroring `a_plain_single_spotlight_binding_claims_the_press_edge`:
   claim sets the freeze, release clears it, session cancel clears it, and an
   HID++ gesture source claim does **not** set it.

Verification: `cargo test -p openlogi-agent-core gesture`.

### Phase D — GUI: expose it on G buttons

1. `crates/openlogi-desktop/src/features/mouse/inspector.rs`
   - `can_enable_gestures` stays as-is (G buttons get no direction maps).
   - The action picker already offers `ToggleSpotlight` for any button
     (`action_catalog_includes_spotlight`); confirm the G-button inspector row
     shows it and that `button_status` reads a `ToggleSpotlight` G binding as
     "Customized" against `default_binding_on(layout, …)` — it should, since
     the layout default is DpiShift/DPI presets/None.
   - Add a caption under a G button bound to `ToggleSpotlight` explaining the
     degraded behaviour: pointer frozen while held, motion adjusts, **no swipe
     directions** (spy has no motion). New locale key, e.g.
     `actions.gesture_spotlight_cursor_note`, in `en.toml` first; other locales
     fall back per the i18n rule (do **not** hand-translate 18 files — check
     `.agents/rules/i18n.md` for the catalog workflow).
2. `crates/openlogi-desktop/src/state/bindings.rs`
   - `commit_binding` needs no gate change (plain bindings are unrestricted).
   - Guard: refuse `ToggleSpotlight` on a **per-app** profile? Verify what the
     existing spotlight binding does for per-app today and stay consistent —
     do not invent a new policy here.
3. Tests: `default_profile_offers_gestures_for_every_supported_button` stays
   green (G buttons are not gesture-mode buttons); add an inspector test that a
   G button bound to `ToggleSpotlight` renders the note and the customized
   status.

Verification: `cargo test -p openlogi-desktop --bins`.

### Phase E — docs + device check

1. `docs/config.example.toml` spotlight section: document the G-button variant
   (pointer frozen, motion adjusts, no swipes).
2. Real-device check on the user's G502 X (`serial:2542zaua8jc8`): bind G7 to
   `ToggleSpotlight` in TOML, run the release build, verify press toggles at
   the cursor (cursor-seed fix), hold freezes the pointer, motion adjusts
   radius/dim, release commits, second press toggles off, and that a *second*
   pointer device (trackpad) keeps moving during the hold.

## 4. Rejected alternatives

- **Fold G buttons into `supports_gesture_mode`.** Wrong: gesture mode means
  direction maps, and spy reports can never produce a swipe. A G button in
  "gesture mode" would offer Up/Down/Left/Right rows that silently never fire —
  exactly the "configures invisibly" confusion the user already hit with the
  overlay. The spotlight role is a *plain binding* concern, not a gesture-mode
  concern.
- **Poll cursor position during the hold.** WindowServer round trips on the
  tap thread are forbidden (freeze hazard); off-thread polling adds latency and
  a polling loop for something the tap already streams.
- **Freeze by warping the cursor back each event.** Races the WindowServer,
  visible jitter, and fights other pointer sources.
- **Extend the spy protocol with motion.** The `0x8110` report format is fixed
  by firmware; there is no motion variant to request.

## 5. Risks

- **Moved-event attribution on macOS.** If the G502 X's motion events carry no
  sender identity, `source_is_remappable(None)` is `false` on macOS (fail
  closed) and the freeze would never engage. *Mitigation:* verify on real
  hardware in Phase E before shipping; if attribution fails, the fallback is
  to freeze **all** motion during a claimed G-button hold (the hold is already
  an explicit user act, and the window is bounded by the press) — decide with
  evidence, not before.
- **Lost button-up.** A spy report can miss the release (session teardown).
  The existing `CaptureInterrupted` path plus `cancel_session` must both clear
  the freeze, or the pointer stays frozen machine-wide until the next claim.
  This is the highest-consequence bug in the plan; it gets a dedicated test.
- **Double adjust.** An HID++ raw-XY source that also set the freeze would
  adjust from two motion sources. Phase C's "not an HID++ gesture source"
  guard prevents it; the test asserts it.
- **Pre-existing failures.** 6 `map_unwrap_or` clippy errors in
  `openlogi-core/src/diagnostics.rs` and 14 `flow::` agent-core test failures
  are not ours; gate on the targeted filters above, not whole-crate clippy.

## 6. Commit sequence

One focused commit per phase (conventional, scopes `core` / `agent` / `gui` /
`docs`), each independently green on its own verification command:

1. `feat(core): allow ToggleSpotlight on G-series buttons`
2. `feat(agent): freeze the pointer while a spotlight hold adjusts` (hook + dispatcher together — the freeze is only safe with both halves; splitting would land a field nothing reads)
3. `feat(gui): surface the spotlight binding on G buttons`
4. `docs: document the G-button spotlight variant`

No push without the local gate (`.agents/rules/ci.md`), per the standing rule.