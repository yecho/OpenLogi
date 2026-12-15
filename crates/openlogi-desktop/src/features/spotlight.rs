//! Spotlight configuration panel: radius and dim strength sliders.

use gpui::{Context, IntoElement, ParentElement, Render, Styled, Subscription, Window};
use gpui_component::{slider::Slider, v_flex};
use openlogi_core::config::{DimStrength, RadiusPx};

use crate::state::AppState;
use crate::ui::commit_slider::{CommitSlider, SliderRange};
use crate::ui::slider_row::SliderRow;

/// Panel for configuring spotlight appearance (global, not per-device).
pub struct SpotlightPanel {
    radius_slider: CommitSlider<RadiusPx>,
    dim_slider: CommitSlider<DimStrength>,
    _state_obs: Subscription,
}

impl SpotlightPanel {
    /// Create the spotlight panel with sliders for radius and dim strength.
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (radius, dim) = AppState::try_read(cx)
            .map(|state| {
                let config = state.config_current();
                (config.spotlight.radius_px, config.spotlight.dim_strength)
            })
            .unwrap_or((RadiusPx::DEFAULT, DimStrength::DEFAULT));

        // Radius slider: 40–2000 px, integer steps.
        let radius_slider = CommitSlider::new(
            SliderRange::new(RadiusPx::MIN, RadiusPx::MAX),
            radius,
            cx,
            |_, radius, cx| {
                AppState::apply(cx, |state| state.commit_spotlight_radius(radius));
            },
        );

        // Dim strength slider: 0.25–1.0.
        let dim_slider = CommitSlider::new(
            SliderRange::new(DimStrength::MIN, DimStrength::MAX),
            dim,
            cx,
            |_, dim, cx| {
                AppState::apply(cx, |state| state.commit_spotlight_dim(dim));
            },
        );

        // Repaint when the config changes (e.g. from gesture or external edit).
        let state_obs = AppState::repaint_on(cx, |event| {
            matches!(event, crate::state::StateEvent::SettingsChanged)
        });

        Self {
            radius_slider,
            dim_slider,
            _state_obs: state_obs,
        }
    }
}

impl Render for SpotlightPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let radius_value = self.radius_slider.value(cx);
        let dim_value = self.dim_slider.value(cx);

        let radius_label = format!("{} px", radius_value.into_inner());
        let dim_label = format!("{:.2}", dim_value.into_inner());

        v_flex()
            .gap_4()
            .child(
                SliderRow::new(
                    "Size",
                    Slider::new(self.radius_slider.slider()).horizontal(),
                )
                .value(radius_label, ["2000 px"])
                .hint("Range: 40–2000 px")
                .description("The half-width of the clear area around the mouse pointer."),
            )
            .child(
                SliderRow::new(
                    "Dim strength",
                    Slider::new(self.dim_slider.slider()).horizontal(),
                )
                .value(dim_label, ["1.00"])
                .hint("Range: 0.25–1.00")
                .description("How dark the area outside the spotlight becomes."),
            )
    }
}
