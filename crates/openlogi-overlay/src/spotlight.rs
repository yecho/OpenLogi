//! Circular screen highlight ("spotlight"): a transparent, click-through
//! window covering the cursor's display, with a dim band around a clear circle
//! that follows the pointer.
//!
//! The agent owns *whether* it shows and *what* it looks like
//! ([`openlogi_ipc::SpotlightObservation`]); this module draws it. While the
//! trigger is held (`adjusting`), an edit-mode indicator near the circle shows
//! which motion changes what, so the user is never configuring an invisible
//! spotlight. The window never takes focus; its bands are non-interactive, so
//! a click falls through to the app underneath and the spotlight stays fully
//! usable while it is up.
//!
//! Performance: the window covers one display and follows the pointer from real
//! `MouseMoveEvent`s (the GPUI PopUp window installs an always-active move
//! tracking area, so it hears moves even while inactive). It redraws only when
//! the cursor has actually moved (≥1px) or the observation changed — never on a
//! fixed timer, and without polling CoreGraphics.

use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Div, InteractiveElement, IntoElement,
    MouseMoveEvent, ParentElement, Pixels, Point, Render, Size, Styled, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, div, point,
    px,
};
use openlogi_ipc::SpotlightObservation;
use tracing::warn;

/// Identifies the spotlight window to the platform.
pub(crate) const SPOTLIGHT_APP_ID: &str = "openlogi-spotlight";

/// The window's view: the latest observation plus the live cursor position it
/// draws around.
pub(crate) struct SpotlightView {
    observation: SpotlightObservation,
    /// The cursor in this window's own (display-local) pixel space. Seeded at
    /// open time from a synchronous read, so the first frame is already at
    /// the pointer; only a failed read leaves it `None` (centre fallback).
    cursor: Option<Point<Pixels>>,
    /// The display-local size of the window, set once when it is sized to the
    /// cursor's display. The bands and circle are laid out against it.
    screen: Size<Pixels>,
}

impl SpotlightView {
    pub(crate) fn new(
        observation: SpotlightObservation,
        screen: Size<Pixels>,
        cursor: Option<Point<Pixels>>,
    ) -> Self {
        Self {
            observation,
            cursor,
            screen,
        }
    }

    /// Adopt a new observation, updating the params in place.
    fn observe(&mut self, observation: SpotlightObservation) {
        self.observation = observation;
    }

    /// Record a cursor move in display-local pixels. Returns whether the draw
    /// changed enough to warrant a repaint (≥1px on either axis).
    fn move_cursor(&mut self, cursor: Point<Pixels>) -> bool {
        let one = px(1.0);
        match self.cursor {
            Some(previous)
                if (previous.x - cursor.x).abs() < one && (previous.y - cursor.y).abs() < one =>
            {
                false
            }
            _ => {
                self.cursor = Some(cursor);
                true
            }
        }
    }
}

impl Render for SpotlightView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Four dim bands around the clear circle. The circle itself is left
        // transparent (the window background), so nothing is painted over it.
        #[expect(
            clippy::cast_precision_loss,
            reason = "radius is a screen pixel count; f32's 23-bit mantissa is exact for all values in 40..=2000"
        )]
        let radius = px(self.observation.radius_px.max(1) as f32);
        // Fall back to the display centre only when the open-time cursor read
        // failed, so a freshly opened window is never blank.
        let centre = self
            .cursor
            .unwrap_or_else(|| point(self.screen.width / 2.0, self.screen.height / 2.0));
        let dim = gpui::hsla(0.0, 0.0, 0.0, self.observation.dim_strength.clamp(0.0, 1.0));

        let left = (centre.x - radius).max(px(0.0));
        let right = (centre.x + radius).min(self.screen.width);
        let top = (centre.y - radius).max(px(0.0));
        let bottom = (centre.y + radius).min(self.screen.height);

        let mut root = div()
            .size_full()
            .relative()
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                // `MouseMoveEvent::position` is already window-local, and the
                // root spans the whole display, so every pointer position
                // bubbles here. Repaint only on real (≥1px) movement.
                if this.move_cursor(event.position) {
                    cx.notify();
                }
            }))
            .child(
                // Top band: full width above the circle.
                band(px(0.0), px(0.0), self.screen.width, top, dim)
                    .child(
                        // Left of the circle, vertically aligned with it.
                        band(px(0.0), top, left, bottom - top, dim),
                    )
                    .child(
                        // Right of the circle, vertically aligned with it.
                        band(right, top, self.screen.width - right, bottom - top, dim),
                    )
                    .child(
                        // Bottom band: full width below the circle.
                        band(
                            px(0.0),
                            bottom,
                            self.screen.width,
                            self.screen.height - bottom,
                            dim,
                        ),
                    ),
            );
        if self.observation.adjusting {
            root = root.child(edit_indicator(centre, radius, self.screen));
        }
        root
    }
}

/// The edit-mode hint, drawn just below the circle while the trigger is held:
/// which axis changes which parameter. Positioned to stay on-screen near the
/// edges; plain text, no background, so it never blocks the dim read.
fn edit_indicator(centre: Point<Pixels>, radius: Pixels, screen: Size<Pixels>) -> Div {
    const LINE_HEIGHT: Pixels = px(16.0);
    // Centre the hint horizontally on the circle, clamped so it stays fully
    // on-screen; sit it just below the circle, flipped above near the bottom.
    let width = px(220.0);
    let x = (centre.x - width / 2.0).clamp(px(0.0), screen.width - width);
    let below = centre.y + radius + px(8.0);
    let y = if below + LINE_HEIGHT > screen.height {
        (centre.y - radius - LINE_HEIGHT - px(8.0)).max(px(0.0))
    } else {
        below
    };
    div()
        .absolute()
        .left(px(x.as_f32()))
        .top(px(y.as_f32()))
        .w(px(width.as_f32()))
        .flex()
        .flex_col()
        .items_center()
        .text_sm()
        .text_color(gpui::hsla(0.0, 0.0, 1.0, 0.9))
        .child(div().whitespace_nowrap().child("Adjusting spotlight"))
        .child(
            div()
                .whitespace_nowrap()
                .child("\u{2195} up/down size  \u{2194} left/right dim"),
        )
}

/// One solid dim band at `origin` with the given `size`.
fn band(x: Pixels, y: Pixels, width: Pixels, height: Pixels, dim: gpui::Hsla) -> Div {
    div()
        .absolute()
        .left(px(x.as_f32()))
        .top(px(y.as_f32()))
        .w(px(width.as_f32().max(0.0)))
        .h(px(height.as_f32().max(0.0)))
        .bg(dim)
}

/// The window covering `display` at its origin, sized to the display.
fn window_options(display_origin: Point<Pixels>, size: Size<Pixels>) -> WindowOptions {
    WindowOptions {
        titlebar: None,
        focus: false,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some(SPOTLIGHT_APP_ID.to_string()),
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(display_origin, size))),
        ..WindowOptions::default()
    }
}

/// Adopt `observation`: open the window on the cursor's display when the
/// spotlight becomes visible, repaint it in place while it stays visible, and
/// close it when it goes away.
///
/// v1 dims only the cursor's display; multi-monitor is deferred.
pub(crate) fn present(cx: &mut App, observation: SpotlightObservation) {
    let open: Vec<WindowHandle<SpotlightView>> = cx
        .windows()
        .iter()
        .filter_map(AnyWindowHandle::downcast::<SpotlightView>)
        .collect();

    if !observation.visible {
        for view in open {
            let _ = view.update(cx, |_, window, _| window.remove_window());
        }
        return;
    }

    // Already up: update the params in place.
    if !open.is_empty() {
        let observation = &observation;
        for view in open {
            let _ = view.update(cx, |view, _, cx| {
                view.observe(observation.clone());
                cx.notify();
            });
        }
        return;
    }

    // Resolve the cursor's display once at open time; the window covers that
    // display for the rest of its life. The same read seeds the view's cursor,
    // so the very first frame draws the circle at the pointer instead of the
    // screen centre.
    let Some((origin, size)) = cursor_display(cx) else {
        warn!("spotlight became visible but the cursor's display could not be resolved");
        return;
    };

    // The open-time seed is converted to window-local coordinates by
    // subtracting the display origin.
    let origin_x = f64::from(origin.x.as_f32());
    let origin_y = f64::from(origin.y.as_f32());
    #[expect(
        clippy::cast_possible_truncation,
        reason = "native cursor coordinates are screen-sized and exactly usable as GPUI f32 pixels"
    )]
    let seed = openlogi_hook::cursor_position().map(|cursor| {
        point(
            px((cursor.x - origin_x) as f32),
            px((cursor.y - origin_y) as f32),
        )
    });
    let options = window_options(origin, size);
    match cx.open_window(options, |_window, cx| {
        cx.new(|_| SpotlightView::new(observation, size, seed))
    }) {
        Ok(_) => {}
        Err(error) => {
            warn!(%error, "could not open the spotlight window");
        }
    }
}
fn cursor_display(cx: &mut App) -> Option<(Point<Pixels>, Size<Pixels>)> {
    let cursor = openlogi_hook::cursor_position()?;
    // macOS GPUI window bounds are global; the native display's global bounds
    // give both the origin and the size to cover.
    #[cfg(target_os = "macos")]
    {
        let _ = cx;
        let display = crate::platform::display_containing(cursor.x, cursor.y)?;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "native display geometry is screen-sized and exactly usable as GPUI f32 pixels"
        )]
        Some((
            point(px(display.origin.0 as f32), px(display.origin.1 as f32)),
            Size::new(px(display.size.0 as f32), px(display.size.1 as f32)),
        ))
    }
    // Other platforms: fall back to the GPUI display under the cursor, or the
    // primary.
    #[cfg(not(target_os = "macos"))]
    {
        let cursor_point = point(px(cursor.x as f32), px(cursor.y as f32));
        let display = cx
            .displays()
            .into_iter()
            .find(|display| display.bounds().contains(&cursor_point))
            .or_else(|| cx.primary_display())?;
        let bounds = display.bounds();
        return Some((bounds.origin, bounds.size));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_of_less_than_a_pixel_does_not_repaint() {
        let mut view = SpotlightView::new(
            SpotlightObservation {
                generation: 1,
                visible: true,
                radius_px: 200,
                dim_strength: 0.75,
                adjusting: false,
            },
            Size::new(px(100.0), px(100.0)),
            None,
        );
        view.cursor = Some(point(px(10.0), px(10.0)));
        assert!(!view.move_cursor(point(px(10.5), px(10.5))));
        assert!(view.move_cursor(point(px(20.0), px(10.0))));
    }
}
