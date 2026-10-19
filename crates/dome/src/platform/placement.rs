use dome_core::{DisplayMode, PixelRect, UnitKind};

pub(in crate::platform) const MAX_PLACEMENT_ATTEMPTS: u8 = 6;
pub(in crate::platform) const MAX_HIDE_ATTEMPTS: u8 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform) enum NativeMinimization {
    Minimized,
    NonMinimized,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform) enum PendingPlacement {
    Destination,
    Correction,
}

impl std::fmt::Display for PendingPlacement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Destination => write!(f, "destination"),
            Self::Correction => write!(f, "correction"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

/// Prints the variant and rectangle, for example `visible tiling 760,36 748x277`.
impl<U: UnitKind> std::fmt::Display for PlacementTarget<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Uncontrolled { rectangle } => write!(f, "uncontrolled {rectangle}"),
            Self::Hidden { rectangle } => write!(f, "hidden {rectangle}"),
            Self::Visible { rectangle, mode } => write!(f, "visible {mode} {rectangle}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform) enum PlacementObservation<U: UnitKind> {
    Hidden { rectangle: PixelRect<U> },
    Visible(PixelRect<U>),
}

impl<U: UnitKind> PlacementObservation<U> {
    pub(in crate::platform) fn rectangle(&self) -> PixelRect<U> {
        match self {
            Self::Hidden { rectangle } => *rectangle,
            Self::Visible(rectangle) => *rectangle,
        }
    }
}

/// Prints the variant and rectangle, for example `hidden -32000,36 748x277`.
impl<U: UnitKind> std::fmt::Display for PlacementObservation<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Hidden { rectangle } => write!(f, "hidden {rectangle}"),
            Self::Visible(rectangle) => write!(f, "visible {rectangle}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform) enum ObservationDecision<U: UnitKind> {
    ReportRestoration(PixelRect<U>),
    ReportMinimization,
    AcceptHidden { rectangle: PixelRect<U> },
    AcceptVisible(PixelRect<U>),
    CorrectReappearance(PixelRect<U>),
    Ignore,
}

/// Prints the decision and any rectangle, for example `accept visible 760,36 748x277`.
impl<U: UnitKind> std::fmt::Display for ObservationDecision<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ReportRestoration(rectangle) => write!(f, "report restoration {rectangle}"),
            Self::ReportMinimization => write!(f, "report minimization"),
            Self::AcceptHidden { rectangle } => write!(f, "accept hidden {rectangle}"),
            Self::AcceptVisible(rectangle) => write!(f, "accept visible {rectangle}"),
            Self::CorrectReappearance(rectangle) => {
                write!(f, "correct reappearance {rectangle}")
            }
            Self::Ignore => write!(f, "ignore"),
        }
    }
}

pub(in crate::platform) struct ObservationContext<'a, U: UnitKind> {
    pub(in crate::platform) logically_minimized: bool,
    pub(in crate::platform) hide_by_minimizing: bool,
    pub(in crate::platform) target: Option<&'a PlacementTarget<U>>,
    pub(in crate::platform) accepted: Option<&'a PlacementObservation<U>>,
    pub(in crate::platform) native_minimization: NativeMinimization,
    pub(in crate::platform) observation: PlacementObservation<U>,
}

/// Classifies native evidence without discarding the rectangle retained by a hidden placement.
pub(in crate::platform) fn classify_native_placement<U: UnitKind>(
    native_minimization: NativeMinimization,
    rectangle: Option<PixelRect<U>>,
    display_rectangles: impl Iterator<Item = PixelRect<U>>,
    retained_rectangle: PixelRect<U>,
) -> Option<PlacementObservation<U>> {
    if native_minimization == NativeMinimization::Minimized {
        return Some(PlacementObservation::Hidden {
            rectangle: retained_rectangle,
        });
    }

    let rectangle = match rectangle {
        Some(rectangle) if !rectangle.is_empty() => rectangle,
        _ => return None,
    };
    let mut display_rectangles = display_rectangles
        .filter(|display_rectangle| !display_rectangle.is_empty())
        .peekable();
    display_rectangles.peek()?;

    if display_rectangles.any(|display_rectangle| {
        rectangle
            .clip(display_rectangle)
            .is_some_and(|intersection| {
                intersection.width().value() > 1 && intersection.height().value() > 1
            })
    }) {
        Some(PlacementObservation::Visible(rectangle))
    } else {
        Some(PlacementObservation::Hidden {
            rectangle: retained_rectangle,
        })
    }
}

pub(in crate::platform) fn interpret_observation<U: UnitKind>(
    context: ObservationContext<'_, U>,
) -> ObservationDecision<U> {
    if context.logically_minimized {
        return match (context.native_minimization, context.observation) {
            (NativeMinimization::NonMinimized, PlacementObservation::Visible(rectangle)) => {
                ObservationDecision::ReportRestoration(rectangle)
            }
            _ => ObservationDecision::Ignore,
        };
    }

    if context.hide_by_minimizing && matches!(context.target, Some(PlacementTarget::Hidden { .. }))
    {
        return match (context.native_minimization, context.observation) {
            (NativeMinimization::Minimized, PlacementObservation::Visible(_))
            | (_, PlacementObservation::Hidden { .. }) => ObservationDecision::AcceptHidden {
                rectangle: context.observation.rectangle(),
            },
            (_, PlacementObservation::Visible(rectangle))
                if matches!(context.accepted, Some(PlacementObservation::Hidden { .. })) =>
            {
                ObservationDecision::CorrectReappearance(rectangle)
            }
            (_, PlacementObservation::Visible(rectangle)) => {
                ObservationDecision::AcceptVisible(rectangle)
            }
        };
    }

    if context.native_minimization == NativeMinimization::Minimized {
        return ObservationDecision::ReportMinimization;
    }

    match context.observation {
        PlacementObservation::Hidden { rectangle } => {
            ObservationDecision::AcceptHidden { rectangle }
        }
        PlacementObservation::Visible(rectangle) => ObservationDecision::AcceptVisible(rectangle),
    }
}

pub(in crate::platform) fn placement_correction<U: UnitKind>(
    target: &PlacementTarget<U>,
    observation: &PlacementObservation<U>,
    placement_attempts: u8,
    hide_attempts: u8,
    logically_selected: bool,
) -> Option<PendingPlacement> {
    match (target, observation) {
        (PlacementTarget::Hidden { .. }, PlacementObservation::Visible(_))
            if !logically_selected && hide_attempts < MAX_HIDE_ATTEMPTS =>
        {
            Some(PendingPlacement::Correction)
        }
        (PlacementTarget::Visible { .. }, PlacementObservation::Hidden { .. })
            if placement_attempts < MAX_PLACEMENT_ATTEMPTS =>
        {
            Some(PendingPlacement::Correction)
        }
        (
            PlacementTarget::Visible {
                rectangle: target_rectangle,
                mode: DisplayMode::Tiling | DisplayMode::Fullscreen,
            },
            PlacementObservation::Visible(observed_rectangle),
        ) if placement_attempts < MAX_PLACEMENT_ATTEMPTS
            && target_rectangle != observed_rectangle =>
        {
            Some(PendingPlacement::Correction)
        }
        _ => None,
    }
}

/// Returns whether the next submitted hide is the fourth or a later attempt.
pub(in crate::platform) fn next_hide_uses_minimization(hide_attempts: u8) -> bool {
    hide_attempts >= 3
}

#[cfg(test)]
mod tests {
    use super::*;
    use dome_core::{Logical, PixelRect};

    const TARGET: PixelRect<Logical> = PixelRect::new(0, 0, 800, 600);
    const OBSERVED: PixelRect<Logical> = PixelRect::new(20, 30, 700, 500);
    const DISPLAY: PixelRect<Logical> = PixelRect::new(0, 0, 1920, 1080);

    fn visible_target(mode: DisplayMode) -> PlacementTarget<Logical> {
        PlacementTarget::Visible {
            rectangle: TARGET,
            mode,
        }
    }

    fn context<'a>(
        target: Option<&'a PlacementTarget<Logical>>,
        accepted: Option<&'a PlacementObservation<Logical>>,
        observation: PlacementObservation<Logical>,
    ) -> ObservationContext<'a, Logical> {
        ObservationContext {
            logically_minimized: false,
            hide_by_minimizing: false,
            target,
            accepted,
            native_minimization: NativeMinimization::NonMinimized,
            observation,
        }
    }

    #[test]
    fn classification_requires_usable_geometry_and_topology() {
        assert_eq!(
            classify_native_placement(
                NativeMinimization::NonMinimized,
                None,
                [DISPLAY].into_iter(),
                TARGET,
            ),
            None
        );
        assert_eq!(
            classify_native_placement(
                NativeMinimization::NonMinimized,
                Some(OBSERVED),
                std::iter::empty(),
                TARGET,
            ),
            None
        );
    }

    #[test]
    fn hidden_classification_retains_the_applicable_rectangle() {
        let offscreen = PixelRect::new(3000, 2000, 700, 500);
        assert_eq!(
            classify_native_placement(
                NativeMinimization::NonMinimized,
                Some(offscreen),
                [DISPLAY].into_iter(),
                TARGET,
            ),
            Some(PlacementObservation::Hidden { rectangle: TARGET })
        );
        assert_eq!(
            classify_native_placement(
                NativeMinimization::Minimized,
                None,
                std::iter::empty(),
                TARGET,
            ),
            Some(PlacementObservation::Hidden { rectangle: TARGET })
        );
    }

    #[test]
    fn visible_classification_preserves_observed_geometry() {
        assert_eq!(
            classify_native_placement(
                NativeMinimization::NonMinimized,
                Some(OBSERVED),
                [DISPLAY].into_iter(),
                TARGET,
            ),
            Some(PlacementObservation::Visible(OBSERVED))
        );
    }

    #[test]
    fn logical_minimization_only_reports_positive_restoration_evidence() {
        let target = visible_target(DisplayMode::Tiling);
        let mut restoration = context(Some(&target), None, PlacementObservation::Visible(OBSERVED));
        restoration.logically_minimized = true;
        assert_eq!(
            interpret_observation(restoration),
            ObservationDecision::ReportRestoration(OBSERVED)
        );

        let mut minimized = context(
            Some(&target),
            None,
            PlacementObservation::Hidden { rectangle: TARGET },
        );
        minimized.logically_minimized = true;
        minimized.native_minimization = NativeMinimization::Minimized;
        assert_eq!(
            interpret_observation(minimized),
            ObservationDecision::Ignore
        );
    }

    #[test]
    fn ordinary_native_minimization_is_reported() {
        let target = visible_target(DisplayMode::Tiling);
        let mut minimized = context(
            Some(&target),
            None,
            PlacementObservation::Hidden { rectangle: TARGET },
        );
        minimized.native_minimization = NativeMinimization::Minimized;
        assert_eq!(
            interpret_observation(minimized),
            ObservationDecision::ReportMinimization
        );
    }

    #[test]
    fn hide_by_minimizing_accepts_hidden_and_corrects_reappearance() {
        let target = PlacementTarget::Hidden { rectangle: TARGET };
        let accepted = PlacementObservation::Hidden { rectangle: TARGET };
        let mut hidden = context(
            Some(&target),
            Some(&accepted),
            PlacementObservation::Hidden { rectangle: TARGET },
        );
        hidden.hide_by_minimizing = true;
        assert_eq!(
            interpret_observation(hidden),
            ObservationDecision::AcceptHidden { rectangle: TARGET }
        );

        let mut visible = context(
            Some(&target),
            Some(&accepted),
            PlacementObservation::Visible(OBSERVED),
        );
        visible.hide_by_minimizing = true;
        assert_eq!(
            interpret_observation(visible),
            ObservationDecision::CorrectReappearance(OBSERVED)
        );
    }

    #[test]
    fn ordinary_observations_are_accepted_without_losing_hidden_geometry() {
        assert_eq!(
            interpret_observation(context(
                None,
                None,
                PlacementObservation::Hidden { rectangle: TARGET },
            )),
            ObservationDecision::AcceptHidden { rectangle: TARGET }
        );
        assert_eq!(
            interpret_observation(context(None, None, PlacementObservation::Visible(OBSERVED),)),
            ObservationDecision::AcceptVisible(OBSERVED)
        );
    }

    #[test]
    fn correction_modes_and_six_attempt_budget_are_explicit() {
        for mode in [DisplayMode::Tiling, DisplayMode::Fullscreen] {
            let target = visible_target(mode);
            assert_eq!(
                placement_correction(
                    &target,
                    &PlacementObservation::Visible(OBSERVED),
                    MAX_PLACEMENT_ATTEMPTS - 1,
                    0,
                    false,
                ),
                Some(PendingPlacement::Correction)
            );
            assert_eq!(
                placement_correction(
                    &target,
                    &PlacementObservation::Visible(OBSERVED),
                    MAX_PLACEMENT_ATTEMPTS,
                    0,
                    false,
                ),
                None
            );
        }

        assert_eq!(
            placement_correction(
                &visible_target(DisplayMode::Float),
                &PlacementObservation::Visible(OBSERVED),
                0,
                0,
                false,
            ),
            None
        );
    }

    #[test]
    fn hide_correction_stops_after_six_attempts_and_skips_selected_windows() {
        let target = PlacementTarget::Hidden { rectangle: TARGET };
        let visible = PlacementObservation::Visible(OBSERVED);
        assert_eq!(
            placement_correction(&target, &visible, 0, MAX_HIDE_ATTEMPTS - 1, false,),
            Some(PendingPlacement::Correction)
        );
        assert_eq!(
            placement_correction(&target, &visible, 0, MAX_HIDE_ATTEMPTS, false),
            None
        );
        assert_eq!(placement_correction(&target, &visible, 0, 0, true), None);
    }

    #[test]
    fn fourth_submitted_hide_uses_minimization() {
        assert!(!next_hide_uses_minimization(0));
        assert!(!next_hide_uses_minimization(2));
        assert!(next_hide_uses_minimization(3));
        assert!(next_hide_uses_minimization(4));
    }
}
