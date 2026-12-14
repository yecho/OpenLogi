//! Agent-owned state for the circular screen highlight (spotlight).
//!
//! The spotlight dims the rest of the display around a clear circle that
//! follows the cursor. A gesture button toggles it on/off; while held, raw
//! motion adjusts the circle radius (vertical) and dim strength (horizontal).
//! The overlay renders the observation; the agent owns the session state.
//!
//! ## Interaction lifecycle
//!
//! The trigger is the gesture button whose **Click** slot is bound to
//! [`Action::ToggleSpotlight`](openlogi_core::binding::Action::ToggleSpotlight).
//! The visible spotlight *is* the edit-mode indicator, so edit mode never
//! hides it:
//!
//! - **Press** (from off *or* on): the spotlight turns on and enters *edit*
//!   mode immediately — visible, with the edit indicator — seeded from the
//!   persisted config when it was off. While held, motion adjusts radius
//!   (vertical) and dim strength (horizontal).
//! - **Release**:
//!   - the session *adjusted* → commit the values, stay on;
//!   - the press started **off** (the turn-on click) → stay on;
//!   - the press started **on** (the clean click) → **turn off**.
//!
//! A click while on that does not move is the turn-off click; a click while
//! on that moves is an edit. The spotlight therefore never goes invisible
//! mid-hold — the window is only removed on a clean release — so the
//! off→on blink of the old machine is structurally impossible.
//!
//! *Edit mode* is published in the observation (`adjusting`): while held, the
//! overlay shows an edit indicator near the circle, so the user is never
//! configuring an invisible spotlight. The dim strength has a non-zero floor
//! ([`DimStrength::MIN`]), so edit mode is never mistaken for "spotlight off".
//!
//! While *editing*, raw motion scales radius (vertical, `dy > 0` shrinks)
//! and dim strength (horizontal, `dx > 0` darkens). On release an adjusted
//! session queues its values for persistence; the agent's lifecycle loop
//! writes `[spotlight]` to `config.toml` and adopts it, so the values survive
//! an agent restart and the GUI reconciles them on its next save.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use openlogi_core::binding::Action;
use openlogi_core::config::{DimStrength, RadiusPx, SpotlightConfig};
use openlogi_ipc::{Generation, OBSERVE_HOLD, SpotlightObservation};
use tokio::sync::{mpsc, watch};
use tracing::warn;

/// How much radius changes per unit of vertical motion (pixels per raw-XY unit).
const RADIUS_SCALE: f32 = 0.5;
/// How much dim strength changes per unit of horizontal motion.
const DIM_SCALE: f32 = 0.002;

/// Where the spotlight session is in its press/hold/release lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Idle — no trigger held.
    Idle,
    /// The trigger is held: the spotlight is visible and motion edits the
    /// parameters; release settles the session (commit, stay on, or turn off
    /// on a clean click that started while on).
    AdjustingOn,
}

#[derive(Clone)]
pub struct SpotlightController {
    state: Arc<Mutex<State>>,
    published: watch::Sender<SpotlightObservation>,
    /// Committed `[spotlight]` values awaiting persistence. The watcher thread
    /// that produced them sends here instead of blocking on the config file;
    /// the agent's lifecycle loop drains the receiver, writes, and adopts.
    commits: mpsc::UnboundedSender<SpotlightConfig>,
}

struct State {
    generation: Generation,
    visible: bool,
    radius_px: RadiusPx,
    dim_strength: DimStrength,
    /// The trigger session in flight, if any.
    phase: Phase,
    /// Whether `adjust` changed the parameters during this session. Read on
    /// release to decide whether to persist and re-open.
    adjusted: bool,
    /// Whether the in-flight press started while the spotlight was off (the
    /// turn-on click). Read on release: a clean turn-on click stays on, a
    /// clean on-click turns off.
    press_started_off: bool,
    /// Whether the trigger is held — the observation's `adjusting` flag, the
    /// overlay's edit-mode indicator.
    adjusting: bool,
    /// The persisted `[spotlight]` values, the seed for the next session and
    /// the commit target on release.
    config: SpotlightConfig,
}

impl Default for SpotlightController {
    fn default() -> Self {
        Self::new(SpotlightConfig::default())
    }
}

impl SpotlightController {
    /// Build a controller from the persisted spotlight config.
    #[must_use]
    pub fn new(config: SpotlightConfig) -> Self {
        let initial = SpotlightObservation {
            generation: 0,
            visible: false,
            radius_px: config.radius_px.into_inner(),
            dim_strength: config.dim_strength.into_inner(),
            adjusting: false,
        };
        let (published, _) = watch::channel(initial);
        let (commits, _) = mpsc::unbounded_channel();
        Self {
            state: Arc::new(Mutex::new(State {
                generation: 0,
                visible: false,
                radius_px: config.radius_px,
                dim_strength: config.dim_strength,
                phase: Phase::Idle,
                adjusted: false,
                press_started_off: false,
                adjusting: false,
                config,
            })),
            published,
            commits,
        }
    }

    /// Build a controller and hand back the receive end of its commit
    /// channel, for the lifecycle loop to drain. Commits queued before the
    /// loop starts are buffered by the channel.
    #[must_use]
    pub fn new_with_commits(
        config: SpotlightConfig,
    ) -> (Self, mpsc::UnboundedReceiver<SpotlightConfig>) {
        let controller = Self::new(config);
        let (sender, receiver) = mpsc::unbounded_channel();
        // Replace the placeholder sender so commits flow to the caller's
        // receiver. `UnboundedSender` is a cheap handle to the same channel.
        let controller = SpotlightController {
            commits: sender,
            ..controller
        };
        (controller, receiver)
    }

    /// Whether a gesture source's Click slot is bound to the spotlight
    /// toggle. The dispatcher passes the source's own direction map; the
    /// controller itself stays binding-shape-agnostic.
    #[must_use]
    pub fn is_trigger(click_slot: Option<&Action>) -> bool {
        click_slot.is_some_and(|action| *action == Action::ToggleSpotlight)
    }

    /// The trigger press edge. Whether the spotlight was off (turn it on)
    /// or on (enter edit mode), the press starts an *editing* session: the
    /// spotlight stays visible — it is the edit-mode indicator — and motion
    /// adjusts the parameters. Whether the session turns off or stays on is
    /// decided on [`release`](Self::release).
    pub fn press(&self) {
        let mut state = self.state();
        // The press started off → this click is the turn-on click; its clean
        // release keeps the spotlight on. The press started on → this click
        // is the turn-off click; its clean release turns the spotlight off.
        state.press_started_off = !state.visible;
        state.visible = true;
        state.phase = Phase::AdjustingOn;
        state.adjusted = false;
        state.adjusting = true;
        if state.press_started_off {
            // Seed the session from the persisted config.
            state.radius_px = state.config.radius_px;
            state.dim_strength = state.config.dim_strength;
        }
        state.generation = state.generation.wrapping_add(1);
        self.publish(&state);
    }

    /// One raw-motion sample while the trigger is held. Scales radius from
    /// vertical motion and dim strength from horizontal motion, clamped to the
    /// valid ranges. A no-op outside an edit session.
    pub fn adjust(&self, dx: i16, dy: i16) {
        let mut state = self.state();
        if state.phase != Phase::AdjustingOn {
            return;
        }

        // Vertical motion adjusts radius: dy > 0 = down = smaller radius.
        #[expect(
            clippy::cast_precision_loss,
            reason = "radius is a screen pixel count; f32's 23-bit mantissa is exact for all values in 40..=2000"
        )]
        let current_radius = state.radius_px.into_inner() as f32;
        let new_radius = current_radius - (f32::from(dy) * RADIUS_SCALE);
        // Clamp to valid range, handling negative values by saturating to MIN.
        #[expect(
            clippy::cast_precision_loss,
            reason = "radius bounds are screen pixel counts; f32's 23-bit mantissa is exact for all values in 40..=2000"
        )]
        let min_f = RadiusPx::MIN.into_inner() as f32;
        #[expect(
            clippy::cast_precision_loss,
            reason = "radius bounds are screen pixel counts; f32's 23-bit mantissa is exact for all values in 40..=2000"
        )]
        let max_f = RadiusPx::MAX.into_inner() as f32;
        let clamped_radius = if new_radius <= min_f {
            RadiusPx::MIN
        } else if new_radius >= max_f {
            RadiusPx::MAX
        } else {
            #[expect(
                clippy::cast_sign_loss,
                clippy::cast_possible_truncation,
                reason = "new_radius is clamped to [MIN, MAX] above, so it is non-negative and in u32 range"
            )]
            RadiusPx::from_clamped(new_radius as u32)
        };

        // Horizontal motion adjusts dim: dx > 0 = right = more dim.
        let current_dim = state.dim_strength.into_inner();
        let new_dim = current_dim + (f32::from(dx) * DIM_SCALE);
        let clamped_dim = DimStrength::from_clamped(new_dim);

        // Only bump generation if something actually changed.
        if clamped_radius == state.radius_px && clamped_dim == state.dim_strength {
            return;
        }

        state.radius_px = clamped_radius;
        state.dim_strength = clamped_dim;
        state.adjusted = true;
        state.generation = state.generation.wrapping_add(1);
        self.publish(&state);
    }

    /// The trigger release edge. Settles the editing session: an adjusted
    /// session commits and stays on; a clean click that started while on
    /// turns the spotlight off; a clean turn-on click stays on. Returns
    /// nothing: persistence is fire-and-forget through the commit channel.
    pub fn release(&self) {
        let mut state = self.state();
        state.adjusting = false;
        match state.phase {
            Phase::AdjustingOn => {
                let commit = state.adjusted;
                let turn_off = !state.adjusted && !state.press_started_off;
                if turn_off {
                    state.visible = false;
                }
                state.phase = Phase::Idle;
                state.generation = state.generation.wrapping_add(1);
                if commit {
                    let config = SpotlightConfig {
                        radius_px: state.radius_px,
                        dim_strength: state.dim_strength,
                    };
                    state.config = config.clone();
                    self.publish(&state);
                    drop(state);
                    self.queue_commit(config);
                } else {
                    self.publish(&state);
                }
            }
            Phase::Idle => {}
        }
    }

    /// Observe the current spotlight state.
    pub async fn observe(&self, since: Generation) -> SpotlightObservation {
        let mut receiver = self.published.subscribe();
        let changed = receiver.wait_for(|state| state.generation != since);
        match tokio::time::timeout(OBSERVE_HOLD, changed).await {
            Ok(Ok(state)) => state.clone(),
            Ok(Err(_)) | Err(_) => self.published.borrow().clone(),
        }
    }

    /// The persisted `[spotlight]` config (for the next session's seed and
    /// for debugging).
    #[must_use]
    pub fn config(&self) -> SpotlightConfig {
        self.state().config.clone()
    }

    /// Adopt a freshly loaded config (after a GUI save or the agent's own
    /// write). Replaces the persisted seed; the live session, if any, keeps
    /// its in-flight values until its release.
    pub fn adopt_config(&self, config: SpotlightConfig) {
        self.state().config = config;
    }

    fn queue_commit(&self, config: SpotlightConfig) {
        if self.commits.send(config).is_err() {
            warn!("spotlight: commit channel closed — adjustment not persisted");
        }
    }

    fn publish(&self, state: &State) {
        self.published.send_replace(SpotlightObservation {
            generation: state.generation,
            visible: state.visible,
            radius_px: state.radius_px.into_inner(),
            dim_strength: state.dim_strength.into_inner(),
            adjusting: state.adjusting,
        });
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Write `spotlight` to `[spotlight]` in `config.toml`, so the
/// runtime-adjusted values survive an agent restart and the GUI reconciles
/// them on its next save. Returns the reloaded [`Config`](openlogi_core::config::Config)
/// when the write landed (the caller adopts it), or `None` when persistence
/// was refused or failed — best-effort, and must never break the gesture.
///
/// The write is conflict-checked by [`ConfigFile::save`](openlogi_core::config::ConfigFile::save):
/// it refuses if the file changed since it was loaded, so a concurrent GUI
/// edit is never clobbered.
pub fn persist_spotlight(spotlight: SpotlightConfig) -> Option<openlogi_core::config::Config> {
    use openlogi_core::config::ConfigFile;
    let path = openlogi_core::paths::config_path().ok()?;
    let (mut config, mut file) = match ConfigFile::load_from_path(&path) {
        Ok(loaded) => loaded,
        Err(error) => {
            warn!(%error, "spotlight: config unreadable — adjustment not persisted");
            return None;
        }
    };
    config.spotlight = spotlight;
    if let Err(error) = file.save(&config) {
        warn!(%error, "spotlight: could not write config.toml — adjustment kept in session only");
        return None;
    }
    Some(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn press_turns_on_and_enters_edit_mode_visibly() {
        let controller = SpotlightController::default();
        assert!(!controller.observe(0).await.visible);

        controller.press();
        let on = controller.observe(0).await;
        assert!(on.visible, "the spotlight is the edit-mode indicator");
        assert!(on.adjusting, "toggle-on enters edit mode at once");

        // A clean release (no adjust) keeps it on and persists nothing.
        controller.release();
        let still_on = controller.observe(on.generation).await;
        assert!(still_on.visible);
        assert!(!still_on.adjusting);
    }

    #[tokio::test(start_paused = true)]
    async fn press_while_on_enters_edit_mode_visibly() {
        let controller = SpotlightController::default();
        controller.press(); // on + edit
        controller.release(); // clean turn-on click: stays on
        assert!(controller.observe(0).await.visible);

        // A press while on (idle) enters edit mode: visible, help text live.
        controller.press();
        let editing = controller.observe(0).await;
        assert!(editing.visible, "edit mode never hides the spotlight");
        assert!(editing.adjusting);

        // A clean release of that click turns it off.
        controller.release();
        let settled = controller.observe(0).await;
        assert!(!settled.visible, "the clean click turned it off");
        assert!(!settled.adjusting);
    }

    #[tokio::test(start_paused = true)]
    async fn press_while_editing_keeps_editing_until_release() {
        let controller = SpotlightController::default();
        controller.press(); // on + edit
        controller.release();

        // A press while on (idle) enters edit mode again; another press
        // mid-edit is a no-op — the session keeps editing until release.
        controller.press();
        let editing = controller.observe(0).await;
        assert!(editing.visible);
        assert!(editing.adjusting);

        controller.release();
        let settled = controller.observe(0).await;
        assert!(!settled.visible, "the clean click turned it off");
        assert!(!settled.adjusting);
    }

    #[tokio::test(start_paused = true)]
    async fn adjust_while_editing_changes_radius_and_dim() {
        let controller = SpotlightController::default();
        controller.press(); // on + edit
        let initial = controller.observe(0).await;
        assert_eq!(initial.radius_px, 200);
        assert!((initial.dim_strength - 0.75).abs() < 0.01);

        // Move down (dy > 0) → smaller radius.
        controller.adjust(0, 100);
        let smaller = controller.observe(initial.generation).await;
        assert!(smaller.radius_px < initial.radius_px);

        // Move right (dx > 0) → more dim.
        controller.adjust(100, 0);
        let darker = controller.observe(smaller.generation).await;
        assert!(darker.dim_strength > smaller.dim_strength);
    }

    #[tokio::test(start_paused = true)]
    async fn adjust_is_noop_when_idle() {
        let controller = SpotlightController::default();
        let initial = controller.observe(0).await;
        controller.adjust(100, 100);
        let unchanged = controller.observe(0).await;
        assert_eq!(unchanged.generation, initial.generation);
    }

    #[tokio::test(start_paused = true)]
    async fn adjust_clamps_to_valid_ranges() {
        let controller = SpotlightController::default();
        controller.press(); // on + edit
        let initial = controller.observe(0).await;

        // Huge vertical motion → clamped to minimum radius.
        controller.adjust(0, 10000);
        let min_radius = controller.observe(initial.generation).await;
        assert_eq!(min_radius.radius_px, u32::from(RadiusPx::MIN));

        // Huge horizontal motion → clamped to maximum dim.
        let mut current = min_radius;
        for _ in 0..10 {
            controller.adjust(10000, 0);
            current = controller.observe(current.generation).await;
        }
        assert!((current.dim_strength - 1.0).abs() < 0.01);
    }

    #[tokio::test(start_paused = true)]
    async fn adjusted_release_queues_a_commit() {
        let (controller, mut commits) =
            SpotlightController::new_with_commits(SpotlightConfig::default());
        controller.press(); // on + edit
        controller.adjust(0, 100);
        controller.release();
        let committed = commits.try_recv().expect("adjusted release commits");
        assert!(committed.radius_px < RadiusPx::DEFAULT);
    }

    #[tokio::test(start_paused = true)]
    async fn clean_release_queues_no_commit() {
        let (controller, mut commits) =
            SpotlightController::new_with_commits(SpotlightConfig::default());
        controller.press();
        controller.release();
        assert!(
            commits.try_recv().is_err(),
            "a clean release persists nothing"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn press_sets_edit_mode_and_release_clears_it() {
        let controller = SpotlightController::default();
        assert!(!controller.observe(0).await.adjusting);

        controller.press();
        assert!(
            controller.observe(0).await.adjusting,
            "a held trigger is the edit-mode indicator the overlay shows"
        );

        controller.release();
        let settled = controller.observe(0).await;
        assert!(settled.visible);
        assert!(
            !settled.adjusting,
            "releasing leaves the spotlight on but out of edit mode"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_turn_off_happens_on_a_clean_release() {
        let controller = SpotlightController::default();
        controller.press(); // on + edit

        // A clean release of the turn-on click keeps it on — the off-click
        // only happens for a click that started while on.
        controller.release();
        let settled = controller.observe(0).await;
        assert!(settled.visible);

        // The turn-off click: press while on enters edit mode (visible!),
        // and a clean release turns it off.
        controller.press();
        let editing = controller.observe(0).await;
        assert!(editing.visible, "edit mode never hides the spotlight");
        assert!(editing.adjusting);
        controller.release();
        let off = controller.observe(0).await;
        assert!(!off.visible);
        assert!(!off.adjusting);
    }

    #[tokio::test(start_paused = true)]
    async fn an_adjusted_edit_click_stays_on_and_commits() {
        let (controller, mut commits) =
            SpotlightController::new_with_commits(SpotlightConfig::default());
        controller.press(); // turn on
        controller.release(); // clean turn-on click: stays on

        // The edit click: press while on, adjust, release → commit + stay on.
        controller.press();
        let initial = controller.observe(0).await;
        controller.adjust(0, 100);
        controller.release();
        let settled = controller.observe(0).await;
        assert!(settled.visible, "an adjusted edit click stays on");
        assert!(settled.radius_px < initial.radius_px);

        let committed = commits.try_recv().expect("the edit committed");
        assert!(committed.radius_px < RadiusPx::DEFAULT);
        assert!(commits.try_recv().is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn a_full_cycle_toggles_on_edit_and_off_without_blinking() {
        // Regression: the old machine let the turn-off press hide the
        // spotlight and then re-open it on release, blinking off→on. The new
        // cycle: press (on + edit) → adjust → release (commit, stays on) →
        // press (edit) → clean release (off). The spotlight never goes
        // invisible mid-hold.
        let (controller, mut commits) =
            SpotlightController::new_with_commits(SpotlightConfig::default());

        controller.press(); // on + edit
        controller.adjust(0, 100); // shrink radius
        controller.release(); // commit, stays on
        let editing_done = controller.observe(0).await;
        assert!(editing_done.visible);
        assert!(editing_done.radius_px < u32::from(RadiusPx::DEFAULT));

        controller.press(); // edit mode, still visible
        let editing = controller.observe(0).await;
        assert!(editing.visible);
        controller.release(); // clean click: off
        let settled = controller.observe(0).await;
        assert!(!settled.visible, "the turn-off must stick");

        // Exactly one commit for the whole cycle: the adjusted edit session.
        let committed = commits.try_recv().expect("the edit committed");
        assert!(committed.radius_px < RadiusPx::DEFAULT);
        assert!(
            commits.try_recv().is_err(),
            "no other phase of the cycle commits"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn dim_never_reaches_zero() {
        let controller = SpotlightController::default();
        controller.press(); // on + edit

        // Dragging fully left bottoms out at the non-zero floor, so a visible
        // spotlight is never mistaken for a disabled one.
        for _ in 0..10 {
            controller.adjust(-10000, 0);
        }
        let dimmest = controller.observe(0).await;
        assert!(dimmest.visible);
        assert!(
            (dimmest.dim_strength - f32::from(DimStrength::MIN)).abs() < 0.01,
            "dim must floor at DimStrength::MIN, got {}",
            dimmest.dim_strength
        );
    }
}
