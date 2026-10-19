use dome_core::{DisplayMode, PixelRect, UnitKind};

pub(in crate::platform) enum PlacementTarget<U: UnitKind> {
    Uncontrolled {
        rectangle: PixelRect<U>,
    },
    Hidden {
        rectangle: PixelRect<U>,
    },
    Visible {
        rectangle: PixelRect<U>,
        mode: DisplayMode,
    },
}

impl<U: UnitKind> PlacementTarget<U> {
    pub(in crate::platform) fn rectangle(&self) -> PixelRect<U> {
        match self {
            Self::Uncontrolled { rectangle }
            | Self::Hidden { rectangle }
            | Self::Visible { rectangle, .. } => *rectangle,
        }
    }
}

impl<U: UnitKind> Copy for PlacementTarget<U> {}
impl<U: UnitKind> Clone for PlacementTarget<U> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<U: UnitKind> PartialEq for PlacementTarget<U> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Uncontrolled { rectangle: r1 }, Self::Uncontrolled { rectangle: r2 }) => {
                r1 == r2
            }
            (Self::Hidden { rectangle: r1 }, Self::Hidden { rectangle: r2 }) => r1 == r2,
            (
                Self::Visible {
                    rectangle: r1,
                    mode: m1,
                },
                Self::Visible {
                    rectangle: r2,
                    mode: m2,
                },
            ) => r1 == r2 && m1 == m2,
            _ => false,
        }
    }
}
impl<U: UnitKind> std::fmt::Debug for PlacementTarget<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Uncontrolled { rectangle } => f
                .debug_struct("Uncontrolled")
                .field("rectangle", rectangle)
                .finish(),
            Self::Hidden { rectangle } => f
                .debug_struct("Hidden")
                .field("rectangle", rectangle)
                .finish(),
            Self::Visible { rectangle, mode } => f
                .debug_struct("Visible")
                .field("rectangle", rectangle)
                .field("mode", mode)
                .finish(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform) enum PendingPlacement {
    Destination,
    Correction,
}

pub(in crate::platform) enum PlacementObservation<U: UnitKind> {
    Hidden { rectangle: PixelRect<U> },
    Visible(PixelRect<U>),
}

impl<U: UnitKind> PlacementObservation<U> {
    pub(in crate::platform) fn rectangle(&self) -> PixelRect<U> {
        match self {
            Self::Hidden { rectangle } => *rectangle,
            Self::Visible(rect) => *rect,
        }
    }
}

impl<U: UnitKind> Copy for PlacementObservation<U> {}
impl<U: UnitKind> Clone for PlacementObservation<U> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<U: UnitKind> PartialEq for PlacementObservation<U> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Hidden { rectangle: r1 }, Self::Hidden { rectangle: r2 }) => r1 == r2,
            (Self::Visible(r1), Self::Visible(r2)) => r1 == r2,
            _ => false,
        }
    }
}
impl<U: UnitKind> std::fmt::Debug for PlacementObservation<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Hidden { rectangle } => f
                .debug_struct("Hidden")
                .field("rectangle", rectangle)
                .finish(),
            Self::Visible(rect) => f.debug_tuple("Visible").field(rect).finish(),
        }
    }
}

pub(in crate::platform) const MAX_PLACEMENT_ATTEMPTS: u8 = 6;
pub(in crate::platform) const MAX_HIDE_ATTEMPTS: u8 = 6;

pub(in crate::platform) fn reconcile_visible_mode<U: UnitKind>(
    mode: DisplayMode,
    target_rectangle: PixelRect<U>,
    observed_frame: PixelRect<U>,
) -> Option<PendingPlacement> {
    match mode {
        DisplayMode::Tiling | DisplayMode::Fullscreen => {
            if observed_frame == target_rectangle {
                None
            } else {
                Some(PendingPlacement::Correction)
            }
        }
        DisplayMode::Float => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform) enum NativeMinimization {
    Minimized,
    NonMinimized,
    Unknown,
}

pub(in crate::platform) enum ObservationResult<U: UnitKind> {
    SendRestoration(PixelRect<U>),
    SendMinimization,
    AcceptHidden,
    IgnoreReappearance(PixelRect<U>),
    AcceptVisible(PixelRect<U>),
    Discard,
}

impl<U: UnitKind> Copy for ObservationResult<U> {}
impl<U: UnitKind> Clone for ObservationResult<U> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<U: UnitKind> PartialEq for ObservationResult<U> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::SendRestoration(a), Self::SendRestoration(b)) => a == b,
            (Self::SendMinimization, Self::SendMinimization) => true,
            (Self::AcceptHidden, Self::AcceptHidden) => true,
            (Self::IgnoreReappearance(a), Self::IgnoreReappearance(b)) => a == b,
            (Self::AcceptVisible(a), Self::AcceptVisible(b)) => a == b,
            (Self::Discard, Self::Discard) => true,
            _ => false,
        }
    }
}
impl<U: UnitKind> Eq for ObservationResult<U> {}
impl<U: UnitKind> std::fmt::Debug for ObservationResult<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SendRestoration(r) => f.debug_tuple("SendRestoration").field(r).finish(),
            Self::SendMinimization => write!(f, "SendMinimization"),
            Self::AcceptHidden => write!(f, "AcceptHidden"),
            Self::IgnoreReappearance(r) => write!(f, "IgnoreReappearance({r:?})"),
            Self::AcceptVisible(r) => f.debug_tuple("AcceptVisible").field(r).finish(),
            Self::Discard => write!(f, "Discard"),
        }
    }
}

/// Known native minimization is hidden. Otherwise, missing or empty geometry and
/// a topology without usable display rectangles leave placement unknown.
pub(in crate::platform) fn classify_native_placement<U: UnitKind>(
    native_minimized: NativeMinimization,
    rectangle: Option<PixelRect<U>>,
    display_rectangles: impl Iterator<Item = PixelRect<U>>,
    retained_rectangle: PixelRect<U>,
) -> Option<PlacementObservation<U>> {
    if native_minimized == NativeMinimization::Minimized {
        return Some(PlacementObservation::Hidden {
            rectangle: retained_rectangle,
        });
    }

    let rect = match rectangle {
        Some(r) if !r.is_empty() => r,
        _ => return None,
    };

    let mut display_rectangles = display_rectangles
        .filter(|rectangle| !rectangle.is_empty())
        .peekable();
    display_rectangles.peek()?;

    for display_rectangle in display_rectangles {
        if let Some(intersection) = rect.clip(display_rectangle) {
            if intersection.width().value() > 1 && intersection.height().value() > 1 {
                return Some(PlacementObservation::Visible(rect));
            }
        }
    }

    Some(PlacementObservation::Hidden {
        rectangle: retained_rectangle,
    })
}

pub(in crate::platform) fn translate_observation<U: UnitKind>(
    logically_minimized: bool,
    hide_by_minimizing: bool,
    placement_target: Option<&PlacementTarget<U>>,
    accepted_placement: Option<&PlacementObservation<U>>,
    native_minimized: NativeMinimization,
    visible_geometry: Option<PixelRect<U>>,
) -> ObservationResult<U> {
    if logically_minimized {
        match (native_minimized, visible_geometry) {
            (NativeMinimization::NonMinimized, Some(rect)) => {
                return ObservationResult::SendRestoration(rect);
            }
            _ => return ObservationResult::Discard,
        }
    }

    // Hide-by-minimizing with hidden target: native minimization is expected success,
    // not user-driven. Check before the blanket minimization gate.
    if hide_by_minimizing && matches!(placement_target, Some(PlacementTarget::Hidden { .. })) {
        match (native_minimized, visible_geometry) {
            (NativeMinimization::Minimized, _) | (_, None) => {
                return ObservationResult::AcceptHidden;
            }
            (_, Some(rect)) => {
                if matches!(
                    accepted_placement,
                    Some(PlacementObservation::Hidden { .. })
                ) {
                    return ObservationResult::IgnoreReappearance(rect);
                }
                return ObservationResult::AcceptVisible(rect);
            }
        }
    }

    if native_minimized == NativeMinimization::Minimized {
        return ObservationResult::SendMinimization;
    }

    match visible_geometry {
        None => ObservationResult::AcceptHidden,
        Some(rect) => ObservationResult::AcceptVisible(rect),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dome_core::Logical;

    fn rect(x: i32, y: i32, w: u32, h: u32) -> PixelRect<Logical> {
        PixelRect::new(x, y, w, h)
    }

    #[test]
    fn tiling_mismatch_returns_correction() {
        let result = reconcile_visible_mode(
            DisplayMode::Tiling,
            rect(0, 0, 800, 600),
            rect(10, 10, 800, 600),
        );
        assert_eq!(result, Some(PendingPlacement::Correction));
    }

    #[test]
    fn tiling_match_returns_none() {
        let result = reconcile_visible_mode(
            DisplayMode::Tiling,
            rect(0, 0, 800, 600),
            rect(0, 0, 800, 600),
        );
        assert_eq!(result, None);
    }

    #[test]
    fn fullscreen_mismatch_returns_correction() {
        let result = reconcile_visible_mode(
            DisplayMode::Fullscreen,
            rect(0, 0, 1920, 1080),
            rect(0, 0, 1920, 1000),
        );
        assert_eq!(result, Some(PendingPlacement::Correction));
    }

    #[test]
    fn fullscreen_match_returns_none() {
        let result = reconcile_visible_mode(
            DisplayMode::Fullscreen,
            rect(0, 0, 1920, 1080),
            rect(0, 0, 1920, 1080),
        );
        assert_eq!(result, None);
    }

    #[test]
    fn float_never_corrects() {
        let result = reconcile_visible_mode(
            DisplayMode::Float,
            rect(0, 0, 800, 600),
            rect(100, 200, 400, 300),
        );
        assert_eq!(result, None);
    }

    // -- translate_observation --

    #[test]
    fn translate_restores_logically_minimized_window_with_visible_non_minimized_evidence() {
        let r = rect(100, 100, 800, 600);
        let result = translate_observation::<Logical>(
            true,
            false,
            None,
            None,
            NativeMinimization::NonMinimized,
            Some(r),
        );
        assert_eq!(result, ObservationResult::SendRestoration(r));
    }

    #[test]
    fn translate_discards_logically_minimized_window_with_native_minimized_evidence() {
        let result = translate_observation::<Logical>(
            true,
            false,
            None,
            None,
            NativeMinimization::Minimized,
            None,
        );
        assert_eq!(result, ObservationResult::Discard);
    }

    #[test]
    fn translate_discards_logically_minimized_window_with_unknown_evidence() {
        let result = translate_observation::<Logical>(
            true,
            false,
            None,
            None,
            NativeMinimization::Unknown,
            None,
        );
        assert_eq!(result, ObservationResult::Discard);
    }

    #[test]
    fn translate_sends_minimization_for_natively_minimized_non_logical_window() {
        let result = translate_observation::<Logical>(
            false,
            false,
            Some(&PlacementTarget::Visible {
                rectangle: rect(0, 0, 800, 600),
                mode: DisplayMode::Tiling,
            }),
            None,
            NativeMinimization::Minimized,
            None,
        );
        assert_eq!(result, ObservationResult::SendMinimization);
    }

    #[test]
    fn translate_accepts_hidden_for_minimizing_flag_hidden_target_no_geometry() {
        let result = translate_observation::<Logical>(
            false,
            true,
            Some(&PlacementTarget::Hidden {
                rectangle: rect(0, 0, 800, 600),
            }),
            None,
            NativeMinimization::NonMinimized,
            None,
        );
        assert_eq!(result, ObservationResult::AcceptHidden);
    }

    #[test]
    fn translate_ignores_reappearance_when_accepted_hidden_and_visible_evidence() {
        let visible = rect(100, 100, 800, 600);
        let result = translate_observation::<Logical>(
            false,
            true,
            Some(&PlacementTarget::Hidden {
                rectangle: rect(0, 0, 800, 600),
            }),
            Some(&PlacementObservation::Hidden {
                rectangle: rect(0, 0, 800, 600),
            }),
            NativeMinimization::NonMinimized,
            Some(visible),
        );
        assert_eq!(result, ObservationResult::IgnoreReappearance(visible));
    }

    #[test]
    fn translate_accepts_visible_when_accepted_visible_and_new_visible_evidence() {
        let r = rect(100, 100, 800, 600);
        let result = translate_observation::<Logical>(
            false,
            true,
            Some(&PlacementTarget::Hidden {
                rectangle: rect(0, 0, 800, 600),
            }),
            Some(&PlacementObservation::Visible(rect(50, 50, 800, 600))),
            NativeMinimization::NonMinimized,
            Some(r),
        );
        assert_eq!(result, ObservationResult::AcceptVisible(r));
    }

    #[test]
    fn translate_accepts_visible_for_ordinary_geometry() {
        let r = rect(0, 0, 800, 600);
        let result = translate_observation::<Logical>(
            false,
            false,
            Some(&PlacementTarget::Visible {
                rectangle: r,
                mode: DisplayMode::Tiling,
            }),
            None,
            NativeMinimization::NonMinimized,
            Some(r),
        );
        assert_eq!(result, ObservationResult::AcceptVisible(r));
    }

    #[test]
    fn translate_accepts_hidden_for_no_geometry() {
        let result = translate_observation::<Logical>(
            false,
            false,
            Some(&PlacementTarget::Hidden {
                rectangle: rect(0, 0, 800, 600),
            }),
            None,
            NativeMinimization::NonMinimized,
            None,
        );
        assert_eq!(result, ObservationResult::AcceptHidden);
    }

    #[test]
    fn translate_accepts_hidden_for_minimizing_flag_hidden_target_natively_minimized() {
        let result = translate_observation::<Logical>(
            false,
            true,
            Some(&PlacementTarget::Hidden {
                rectangle: rect(0, 0, 800, 600),
            }),
            None,
            NativeMinimization::Minimized,
            None,
        );
        assert_eq!(result, ObservationResult::AcceptHidden);
    }

    #[test]
    fn translate_sends_minimization_for_minimizing_flag_visible_target_natively_minimized() {
        let result = translate_observation::<Logical>(
            false,
            true,
            Some(&PlacementTarget::Visible {
                rectangle: rect(0, 0, 800, 600),
                mode: DisplayMode::Tiling,
            }),
            None,
            NativeMinimization::Minimized,
            None,
        );
        assert_eq!(result, ObservationResult::SendMinimization);
    }

    // -- classify_native_placement --

    #[test]
    fn classify_minimized_returns_hidden() {
        let display_rectangles = [rect(0, 0, 1512, 982)];
        let result = classify_native_placement(
            NativeMinimization::Minimized,
            Some(rect(100, 100, 400, 300)),
            display_rectangles.into_iter(),
            rect(100, 100, 400, 300),
        );
        assert_eq!(
            result,
            Some(PlacementObservation::Hidden {
                rectangle: rect(100, 100, 400, 300)
            })
        );
    }

    #[test]
    fn classify_no_geometry_returns_unknown() {
        let display_rectangles = [rect(0, 0, 1512, 982)];
        let result = classify_native_placement::<Logical>(
            NativeMinimization::NonMinimized,
            None,
            display_rectangles.into_iter(),
            rect(0, 0, 400, 300),
        );
        assert_eq!(result, None);
    }

    #[test]
    fn classify_no_monitors_returns_unknown() {
        let result = classify_native_placement(
            NativeMinimization::NonMinimized,
            Some(rect(100, 100, 400, 300)),
            std::iter::empty(),
            rect(100, 100, 400, 300),
        );
        assert_eq!(result, None);
    }

    #[test]
    fn classify_empty_display_rectangles_returns_unknown() {
        let result = classify_native_placement(
            NativeMinimization::NonMinimized,
            Some(rect(100, 100, 400, 300)),
            [rect(0, 0, 0, 982), rect(0, 0, 1512, 0)].into_iter(),
            rect(100, 100, 400, 300),
        );
        assert_eq!(result, None);
    }

    #[test]
    fn classify_minimized_without_geometry_or_topology_returns_hidden() {
        let retained_rectangle = rect(100, 100, 400, 300);
        let result = classify_native_placement(
            NativeMinimization::Minimized,
            None,
            std::iter::empty(),
            retained_rectangle,
        );
        assert_eq!(
            result,
            Some(PlacementObservation::Hidden {
                rectangle: retained_rectangle,
            })
        );
    }

    #[test]
    fn classify_visible_window_returns_visible() {
        let display_rectangles = [rect(0, 0, 1512, 982)];
        let result = classify_native_placement(
            NativeMinimization::NonMinimized,
            Some(rect(100, 100, 400, 300)),
            display_rectangles.into_iter(),
            rect(100, 100, 400, 300),
        );
        assert_eq!(
            result,
            Some(PlacementObservation::Visible(rect(100, 100, 400, 300)))
        );
    }

    #[test]
    fn classify_one_pixel_wide_strip_returns_hidden() {
        let display_rectangles = [rect(0, 0, 1512, 982)];
        for y in [981, 950, 941] {
            let result = classify_native_placement(
                NativeMinimization::NonMinimized,
                Some(rect(1511, y, 800, 632)),
                display_rectangles.into_iter(),
                rect(100, 100, 400, 300),
            );
            assert_eq!(
                result,
                Some(PlacementObservation::Hidden {
                    rectangle: rect(100, 100, 400, 300),
                })
            );
        }
    }

    #[test]
    fn classify_one_pixel_tall_strip_returns_hidden() {
        let display_rectangles = [rect(0, 0, 1512, 982)];
        let result = classify_native_placement(
            NativeMinimization::NonMinimized,
            Some(rect(0, 981, 800, 632)),
            display_rectangles.into_iter(),
            rect(100, 100, 400, 300),
        );
        assert_eq!(
            result,
            Some(PlacementObservation::Hidden {
                rectangle: rect(100, 100, 400, 300)
            })
        );
    }

    #[test]
    fn classify_visible_on_second_display_returns_visible() {
        let display_rectangles = [rect(0, 0, 1512, 982), rect(1512, 0, 1512, 982)];
        let result = classify_native_placement(
            NativeMinimization::NonMinimized,
            Some(rect(1511, 950, 800, 632)),
            display_rectangles.into_iter(),
            rect(100, 100, 400, 300),
        );
        assert_eq!(
            result,
            Some(PlacementObservation::Visible(rect(1511, 950, 800, 632)))
        );
    }

    #[test]
    fn classify_no_display_intersection_returns_hidden() {
        let display_rectangles = [rect(0, 0, 1512, 982)];
        let result = classify_native_placement(
            NativeMinimization::NonMinimized,
            Some(rect(2000, 2000, 400, 300)),
            display_rectangles.into_iter(),
            rect(100, 100, 400, 300),
        );
        assert_eq!(
            result,
            Some(PlacementObservation::Hidden {
                rectangle: rect(100, 100, 400, 300)
            })
        );
    }

    #[test]
    fn classify_empty_geometry_returns_unknown() {
        let display_rectangles = [rect(0, 0, 1512, 982)];
        let result = classify_native_placement(
            NativeMinimization::NonMinimized,
            Some(rect(100, 100, 0, 0)),
            display_rectangles.into_iter(),
            rect(100, 100, 400, 300),
        );
        assert_eq!(result, None);
    }
}
