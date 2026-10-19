//! No public macOS API reports a window's corner radius, so every radius from this module is an
//! estimate that can be wrong for some apps. On macOS 26.6, the estimate was correct for 49 of 52
//! measured apps.

use dome_core::{Dimension, FractionalLength, Logical};

/// The corner radius, in points, for a window whose close button position does not reveal the
/// radius. An Electron app that draws its own close, minimize, and zoom buttons is one example.
pub(in crate::platform::macos) const FALLBACK_CORNER_RADIUS: FractionalLength<Logical> =
    FractionalLength::new(16.0);

/// A close button shorter than this sits in a square-cornered mini titlebar. Stickies, with a
/// 10pt close button, is the only measured app that has a mini titlebar.
const MINI_TITLEBAR_BUTTON_HEIGHT: f64 = 12.0;

/// A close button shorter than this belongs to an app built against an SDK older than macOS 26.
/// Those apps keep a 14pt button and a 12pt corner.
const LEGACY_SDK_BUTTON_HEIGHT: f64 = 16.0;
const LEGACY_SDK_CORNER_RADIUS: FractionalLength<Logical> = FractionalLength::new(12.0);

/// AppKit's close button inset from the top-left corner in a bare titlebar, a compact toolbar,
/// and a full toolbar.
const SYSTEM_CLOSE_BUTTON_INSETS: [f64; 3] = [8.0, 12.0, 18.0];

/// How far, in points, a close button may sit from a system inset and still count as placed by
/// AppKit. Chrome puts its close button 12 points across and 12.5 points down from the corner.
const SYSTEM_INSET_TOLERANCE: f64 = 0.5;

/// The value is in points and holds only for apps built against the macOS 26 SDK.
const CLOSE_BUTTON_HALF_HEIGHT: f64 = 8.0;

/// `window_origin` and `close_button` must be in the same screen coordinates. Native fullscreen
/// windows have square corners. This function does not check for them.
pub(super) fn corner_radius(
    window_origin: (
        dome_core::FractionalCoordinate<Logical>,
        dome_core::FractionalCoordinate<Logical>,
    ),
    close_button: Option<Dimension<Logical>>,
) -> FractionalLength<Logical> {
    let Some(button) = close_button else {
        return FALLBACK_CORNER_RADIUS;
    };
    let height = button.height.logical();
    // A mini titlebar button means square corners.
    if height < MINI_TITLEBAR_BUTTON_HEIGHT {
        return FractionalLength::ZERO;
    }
    // A button this small comes from an app built against an SDK older than macOS 26.
    if height < LEGACY_SDK_BUTTON_HEIGHT {
        return LEGACY_SDK_CORNER_RADIUS;
    }
    let x = button.x.logical() - window_origin.0.logical();
    let y = button.y.logical() - window_origin.1.logical();
    // macOS 26 centers the close button on the corner curve's center. That puts the button on
    // the diagonal, with x equal to y. Zoom's button is at 12, 18, off the diagonal. Checking y
    // alone would predict 26 for Zoom instead of its real 12.
    if (x - y).abs() > 1.0 {
        return FALLBACK_CORNER_RADIUS;
    }
    // AppKit always puts the close button at one of the system insets. Any other position means
    // the app drew its own button.
    SYSTEM_CLOSE_BUTTON_INSETS
        .into_iter()
        .find(|inset| (y - inset).abs() <= SYSTEM_INSET_TOLERANCE)
        .map_or(FALLBACK_CORNER_RADIUS, |inset| {
            FractionalLength::new(inset + CLOSE_BUTTON_HALF_HEIGHT)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dome_core::FractionalCoordinate;

    #[test]
    fn translate_window_and_button_together_preserves_predicted_radius() {
        for (origin_x, origin_y) in [(0.0, 0.0), (120.5, -47.25)] {
            let origin = (
                FractionalCoordinate::new(origin_x),
                FractionalCoordinate::new(origin_y),
            );
            for (inset_x, inset_y, height, expected) in [
                (8.0, 8.0, 16.0, 16.0),
                (12.0, 12.0, 16.0, 20.0),
                (18.0, 18.0, 16.0, 26.0),
                (12.0, 12.5, 16.0, 20.0),
                (12.0, 12.0, 14.0, 12.0),
                (4.0, 4.0, 10.0, 0.0),
            ] {
                let button = Dimension::new(
                    FractionalCoordinate::new(origin_x + inset_x),
                    FractionalCoordinate::new(origin_y + inset_y),
                    FractionalLength::new(height),
                    FractionalLength::new(height),
                );
                assert_eq!(
                    corner_radius(origin, Some(button)),
                    FractionalLength::new(expected),
                    "origin ({origin_x}, {origin_y}), button ({inset_x}, {inset_y}, {height})"
                );
            }
        }
    }

    #[test]
    fn predict_radius_without_standard_button_geometry_uses_fallback() {
        let origin = (
            FractionalCoordinate::new(30.0),
            FractionalCoordinate::new(-20.0),
        );
        assert_eq!(corner_radius(origin, None), FALLBACK_CORNER_RADIUS);
        for (inset_x, inset_y) in [(12.0, 18.0), (22.0, 22.0)] {
            let button = Dimension::new(
                FractionalCoordinate::new(30.0 + inset_x),
                FractionalCoordinate::new(-20.0 + inset_y),
                FractionalLength::new(16.0),
                FractionalLength::new(16.0),
            );
            assert_eq!(corner_radius(origin, Some(button)), FALLBACK_CORNER_RADIUS);
        }
    }
}
