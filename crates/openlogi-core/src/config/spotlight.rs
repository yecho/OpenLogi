//! Spotlight configuration: static defaults and runtime-adjustable parameters
//! for the square screen highlight feature.

use nutype::nutype;
use serde::{Deserialize, Serialize};

/// Minimum half-width of the clear square in pixels.
const RADIUS_MIN: u32 = 40;
/// Maximum half-width of the clear square in pixels.
const RADIUS_MAX: u32 = 2000;
/// Default half-width of the clear square in pixels.
const RADIUS_DEFAULT: u32 = 200;

/// Dim-strength multiplier (0.0 = no dim, 1.0 = opaque black). The floor is
/// non-zero on purpose: at zero dim the spotlight is invisible and the user
/// cannot tell whether the feature (or edit mode) is still on.
const DIM_STRENGTH_MIN: f32 = 0.25;
const DIM_STRENGTH_MAX: f32 = 1.0;
const DIM_STRENGTH_DEFAULT: f32 = 0.75;

/// Half-width of the clear square in pixels, clamped to a safe range.
#[nutype(
    const_fn,
    validate(greater_or_equal = RADIUS_MIN, less_or_equal = RADIUS_MAX),
    derive(
        Debug,
        Clone,
        Copy,
        PartialEq,
        Eq,
        PartialOrd,
        Ord,
        TryFrom,
        Into,
        Display,
        Serialize,
        Deserialize
    )
)]
pub struct RadiusPx(u32);

impl RadiusPx {
    /// Lowest selectable half-width.
    pub const MIN: Self = match Self::try_new(RADIUS_MIN) {
        Ok(value) => value,
        Err(_) => panic!("valid minimum radius"),
    };
    /// Highest selectable half-width.
    pub const MAX: Self = match Self::try_new(RADIUS_MAX) {
        Ok(value) => value,
        Err(_) => panic!("valid maximum radius"),
    };
    /// Out-of-the-box half-width.
    pub const DEFAULT: Self = match Self::try_new(RADIUS_DEFAULT) {
        Ok(value) => value,
        Err(_) => panic!("valid default radius"),
    };

    /// Clamp an integer into the valid range for the half-width.
    #[must_use]
    pub fn from_clamped(value: u32) -> Self {
        let clamped = value.clamp(RADIUS_MIN, RADIUS_MAX);
        let Ok(radius) = Self::try_new(clamped) else {
            unreachable!("clamped radius is always valid");
        };
        radius
    }
}

impl Default for RadiusPx {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Dim-strength multiplier (0.0 = no dim, 1.0 = opaque black), clamped.
#[nutype(
    const_fn,
    validate(finite, greater_or_equal = DIM_STRENGTH_MIN, less_or_equal = DIM_STRENGTH_MAX),
    derive(
        Debug,
        Clone,
        Copy,
        PartialEq,
        PartialOrd,
        TryFrom,
        Into,
        Display,
        Serialize,
        Deserialize
    )
)]
pub struct DimStrength(f32);

impl DimStrength {
    /// Lowest selectable strength. Non-zero, so a visible spotlight is never
    /// mistaken for a disabled one (see `DIM_STRENGTH_MIN`).
    pub const MIN: Self = match Self::try_new(DIM_STRENGTH_MIN) {
        Ok(value) => value,
        Err(_) => panic!("valid minimum dim strength"),
    };
    /// Highest selectable strength (opaque black).
    pub const MAX: Self = match Self::try_new(DIM_STRENGTH_MAX) {
        Ok(value) => value,
        Err(_) => panic!("valid maximum dim strength"),
    };
    /// Out-of-the-box dim strength.
    pub const DEFAULT: Self = match Self::try_new(DIM_STRENGTH_DEFAULT) {
        Ok(value) => value,
        Err(_) => panic!("valid default dim strength"),
    };

    /// Clamp a floating-point value into the valid range.
    #[must_use]
    pub fn from_clamped(value: f32) -> Self {
        let clamped = if value.is_nan() {
            DIM_STRENGTH_DEFAULT
        } else {
            value.clamp(DIM_STRENGTH_MIN, DIM_STRENGTH_MAX)
        };
        let Ok(strength) = Self::try_new(clamped) else {
            unreachable!("clamped dim strength is always valid");
        };
        strength
    }
}

impl Default for DimStrength {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Spotlight appearance configuration, persisted as the `[spotlight]` TOML
/// section. Runtime adjustments (from gesture) write back to these same fields
/// on button release, so config is the single source of truth — no separate
/// "session override" state to reconcile on reconnect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpotlightConfig {
    /// How dark the non-spotlit area is. `DimStrength::MIN..=1.0`; the floor
    /// keeps the dimmed area (and so edit mode) visibly distinct from "off".
    pub dim_strength: DimStrength,
    /// Half-width of the clear square, in pixels.
    pub radius_px: RadiusPx,
}

impl Default for SpotlightConfig {
    fn default() -> Self {
        Self {
            dim_strength: DimStrength::DEFAULT,
            radius_px: RadiusPx::DEFAULT,
        }
    }
}

impl SpotlightConfig {
    /// Whether this config matches the out-of-the-box defaults.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}
