use std::time::Duration;
use tokio::time::Instant;

use dome_core::{FractionalLength, Logical, MonitorHandle, Physical, PixelRect};

use crate::platform::animation::{VisibilityTransition, WindowAnimationState};
use crate::platform::placement::{
    PendingPlacement, PlacementObservation, PlacementTarget, placement_correction,
};
use crate::platform::windows::overlays::scene::NativeRepresentation;

const SUPPRESSION_DURATION: Duration = Duration::from_millis(200);

pub(super) struct NativeWindowRecord {
    pub(super) movement: WindowMovement,
    pub(super) placement_target: Option<PlacementTarget<Physical>>,
    pub(super) accepted_placement: Option<PlacementObservation<Physical>>,
    pub(super) animation: WindowAnimationState<Physical>,
    /// Latest visible geometry reported by Windows, updated even while geometry reports are
    /// suppressed.
    pub(super) reported_frame: PixelRect<Physical>,
    pub(super) pending_placement: Option<PendingPlacement>,
    pub(super) placement_attempts: u8,
    pub(super) hide_attempts: u8,
    pub(super) hide_by_minimizing: bool,
    geometry_reports_suppressed_until: Option<Instant>,
    suppression_expiry_read_pending: bool,
    pub(super) corner_radius: FractionalLength<Logical>,
    pub(super) presentation: NativeRepresentation,
    pub(super) current_monitor: Option<MonitorHandle>,
    /// The window's DPI awareness mode from the latest successful window read.
    pub(super) dpi_awareness: isize,
    /// The invisible resize border Windows counts in the window rectangle, from the latest
    /// successful window read.
    pub(super) invisible_border: (i32, i32, i32, i32),
}

impl NativeWindowRecord {
    pub(super) fn new(
        rectangle: PixelRect<Physical>,
        corner_radius: FractionalLength<Logical>,
        dpi_awareness: isize,
        invisible_border: (i32, i32, i32, i32),
    ) -> Self {
        Self {
            movement: WindowMovement::default(),
            placement_target: Some(PlacementTarget::Uncontrolled { rectangle }),
            accepted_placement: Some(PlacementObservation::Visible(rectangle)),
            animation: WindowAnimationState::default(),
            reported_frame: rectangle,
            pending_placement: None,
            placement_attempts: 0,
            hide_attempts: 0,
            hide_by_minimizing: false,
            geometry_reports_suppressed_until: None,
            suppression_expiry_read_pending: false,
            corner_radius,
            presentation: NativeRepresentation::RealWindow,
            current_monitor: None,
            dpi_awareness,
            invisible_border,
        }
    }

    pub(super) fn set_placement_target(&mut self, target: Option<PlacementTarget<Physical>>) {
        let previous = self.placement_target;
        if target.is_none() {
            self.animation.animation = None;
            self.animation.pending_visibility = None;
            self.animation.requested = false;
        }
        if previous == target {
            return;
        }
        self.animation.requested = !matches!(
            self.animation.pending_visibility,
            Some(VisibilityTransition::InPlace)
        ) && matches!(
            (previous, target),
            (
                Some(PlacementTarget::Visible { .. }) | Some(PlacementTarget::Uncontrolled { .. }),
                Some(PlacementTarget::Visible { .. })
            )
        );
        if !self.animation.requested
            && !matches!(
                self.animation.pending_visibility,
                Some(VisibilityTransition::Workspace | VisibilityTransition::Scrolling { .. })
            )
        {
            self.animation.animation = None;
        }
        if matches!(target, Some(PlacementTarget::Hidden { .. }))
            && matches!(self.placement_target, Some(PlacementTarget::Visible { .. }))
        {
            self.reset_hide_budget();
        }
        self.placement_target = target;
        self.pending_placement = Some(PendingPlacement::Destination);
        if matches!(target, Some(PlacementTarget::Visible { .. })) {
            self.placement_attempts = 0;
        }
    }

    pub(super) fn suppress_geometry_reports(&mut self, now: Instant) {
        self.geometry_reports_suppressed_until = Some(now + SUPPRESSION_DURATION);
        self.suppression_expiry_read_pending = true;
    }

    pub(super) fn geometry_suppressed(&self, now: Instant) -> bool {
        self.geometry_reports_suppressed_until
            .is_some_and(|deadline| now < deadline)
    }

    pub(super) fn observation_eligible(&self, started: Instant, now: Instant) -> bool {
        self.geometry_reports_suppressed_until
            .is_none_or(|deadline| started >= deadline && now >= deadline)
    }

    pub(super) fn consume_suppression_expiry(&mut self, now: Instant) -> bool {
        match self.geometry_reports_suppressed_until {
            Some(deadline) if now >= deadline && self.suppression_expiry_read_pending => {
                self.suppression_expiry_read_pending = false;
                true
            }
            _ => false,
        }
    }

    pub(super) fn evaluate_correction(
        &mut self,
        observation: PlacementObservation<Physical>,
        logically_selected: bool,
    ) -> Option<PendingPlacement> {
        if self.pending_placement == Some(PendingPlacement::Destination) {
            return self.pending_placement;
        }
        self.pending_placement = match &self.placement_target {
            Some(target) => placement_correction(
                target,
                &observation,
                self.placement_attempts,
                self.hide_attempts,
                logically_selected,
            ),
            None => None,
        };
        self.pending_placement
    }

    pub(super) fn map_float_to_monitor(
        &mut self,
        source_work_area: PixelRect<Physical>,
        destination_work_area: PixelRect<Physical>,
    ) -> Option<PixelRect<Physical>> {
        let rect = self.placement_target.map_or_else(
            || {
                self.accepted_placement
                    .map_or(PixelRect::new(0, 0, 0, 0), |p| p.rectangle())
            },
            |t| t.rectangle(),
        );
        let center_x = rect.x().offset().value() as f64 + rect.width().value() as f64 / 2.0;
        let center_y = rect.y().offset().value() as f64 + rect.height().value() as f64 / 2.0;

        let src_x = source_work_area.x().offset().value() as f64;
        let src_y = source_work_area.y().offset().value() as f64;
        let src_w = source_work_area.width().value() as f64;
        let src_h = source_work_area.height().value() as f64;

        let relative_x = if src_w > 0.0 {
            (center_x - src_x) / src_w
        } else {
            0.5
        };
        let relative_y = if src_h > 0.0 {
            (center_y - src_y) / src_h
        } else {
            0.5
        };

        let dst_x = destination_work_area.x().offset().value() as f64;
        let dst_y = destination_work_area.y().offset().value() as f64;
        let dst_w = destination_work_area.width().value() as f64;
        let dst_h = destination_work_area.height().value() as f64;

        let mapped_cx = dst_x + relative_x * dst_w;
        let mapped_cy = dst_y + relative_y * dst_h;

        let w = rect.width().value() as f64;
        let h = rect.height().value() as f64;
        let mut new_x = (mapped_cx - w / 2.0).round() as i32;
        let mut new_y = (mapped_cy - h / 2.0).round() as i32;

        let fits_x = w <= dst_w;
        let fits_y = h <= dst_h;

        if fits_x && fits_y {
            let dst_right = (dst_x + dst_w).round() as i32;
            let dst_bottom = (dst_y + dst_h).round() as i32;
            let dst_left = dst_x.round() as i32;
            let dst_top = dst_y.round() as i32;
            if new_x + rect.width().value() as i32 > dst_right {
                new_x = dst_right - rect.width().value() as i32;
            }
            if new_y + rect.height().value() as i32 > dst_bottom {
                new_y = dst_bottom - rect.height().value() as i32;
            }
            if new_x < dst_left {
                new_x = dst_left;
            }
            if new_y < dst_top {
                new_y = dst_top;
            }
        } else {
            new_x = dst_x.round() as i32;
            new_y = dst_y.round() as i32;
        }

        self.placement_target.as_mut().map(|target| {
            let new_rect =
                PixelRect::new(new_x, new_y, rect.width().value(), rect.height().value());
            *target = match *target {
                PlacementTarget::Visible { mode, .. } => PlacementTarget::Visible {
                    rectangle: new_rect,
                    mode,
                },
                PlacementTarget::Hidden { .. } => PlacementTarget::Hidden {
                    rectangle: new_rect,
                },
                PlacementTarget::Uncontrolled { .. } => PlacementTarget::Uncontrolled {
                    rectangle: new_rect,
                },
            };
            new_rect
        })
    }

    fn reset_hide_budget(&mut self) {
        self.hide_attempts = 0;
    }
}

#[derive(Default)]
pub(super) struct WindowMovement {
    pub(super) quiet_blocks_placement: bool,
    pub(super) drag_blocks_placement: bool,
}

impl WindowMovement {
    pub(super) fn blocks_placement(&self) -> bool {
        self.quiet_blocks_placement || self.drag_blocks_placement
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dome_core::{DisplayMode, FractionalLength, Logical, Physical, PixelRect};

    use crate::platform::placement::{PendingPlacement, PlacementObservation, PlacementTarget};

    const MAX_PLACEMENT_ATTEMPTS: u8 = 6;
    const MAX_HIDE_ATTEMPTS: u8 = 6;

    fn rect(x: i32, y: i32, w: u32, h: u32) -> PixelRect<Physical> {
        PixelRect::new(x, y, w, h)
    }

    fn make_record() -> NativeWindowRecord {
        NativeWindowRecord::new(
            rect(0, 0, 800, 600),
            FractionalLength::<Logical>::new(0.0),
            0,
            (0, 0, 0, 0),
        )
    }

    fn now() -> Instant {
        Instant::now()
    }

    #[test]
    fn clearing_target_discards_pending_visibility_transition() {
        let mut record = make_record();
        record.animation.pending_visibility = Some(VisibilityTransition::Workspace);
        record.animation.requested = true;

        record.set_placement_target(None);

        assert_eq!(record.animation.pending_visibility, None);
        assert!(!record.animation.requested);
        assert!(record.animation.animation.is_none());
    }

    #[test]
    fn movement_blocks_when_quiet_only() {
        let movement = WindowMovement {
            quiet_blocks_placement: true,
            drag_blocks_placement: false,
        };
        assert!(movement.blocks_placement());
    }

    #[test]
    fn movement_blocks_when_drag_only() {
        let movement = WindowMovement {
            quiet_blocks_placement: false,
            drag_blocks_placement: true,
        };
        assert!(movement.blocks_placement());
    }

    #[test]
    fn movement_blocks_when_both() {
        let movement = WindowMovement {
            quiet_blocks_placement: true,
            drag_blocks_placement: true,
        };
        assert!(movement.blocks_placement());
    }

    #[test]
    fn movement_does_not_block_when_neither() {
        let movement = WindowMovement::default();
        assert!(!movement.blocks_placement());
    }

    #[test]
    fn movement_does_not_block_evaluate_correction() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Hidden {
            rectangle: rect(0, 0, 800, 600),
        });
        record.pending_placement = None;
        record.movement.quiet_blocks_placement = true;
        assert_eq!(
            record.evaluate_correction(
                PlacementObservation::Visible(rect(100, 100, 800, 600)),
                false,
            ),
            Some(PendingPlacement::Correction),
            "evaluate_correction does not gate on movement (caller gates)"
        );
    }

    #[test]
    fn destination_blocks_correction() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Hidden {
            rectangle: rect(0, 0, 800, 600),
        });
        record.pending_placement = Some(PendingPlacement::Destination);
        assert_eq!(
            record.evaluate_correction(
                PlacementObservation::Visible(rect(100, 100, 800, 600)),
                false,
            ),
            Some(PendingPlacement::Destination)
        );
    }

    #[test]
    fn hidden_target_visible_observation_creates_correction() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Hidden {
            rectangle: rect(0, 0, 800, 600),
        });
        record.pending_placement = None;
        assert_eq!(
            record.evaluate_correction(
                PlacementObservation::Visible(rect(100, 100, 800, 600)),
                false,
            ),
            Some(PendingPlacement::Correction)
        );
    }

    #[test]
    fn suppression_lifecycle() {
        let mut record = make_record();
        let base = now();
        record.suppress_geometry_reports(base);

        assert!(record.geometry_suppressed(base + Duration::from_millis(100)));
        assert!(!record.consume_suppression_expiry(base + Duration::from_millis(100)));

        let after = base + Duration::from_millis(201);
        assert!(!record.geometry_suppressed(after));
        assert!(record.consume_suppression_expiry(after));
        assert!(!record.consume_suppression_expiry(after));
    }

    #[test]
    fn observation_eligible_admits_when_no_deadline() {
        let record = make_record();
        let t = now();
        assert!(record.observation_eligible(t, t));
    }

    #[test]
    fn observation_eligible_rejects_pre_deadline_read() {
        let mut record = make_record();
        let submission = now();
        record.suppress_geometry_reports(submission);
        let deadline = record.geometry_reports_suppressed_until.unwrap();
        let pre_deadline_read = submission;
        let after_expiry = deadline + Duration::from_millis(1);
        assert!(!record.observation_eligible(pre_deadline_read, after_expiry));
    }

    #[test]
    fn observation_eligible_admits_post_deadline_read() {
        let mut record = make_record();
        let submission = now();
        record.suppress_geometry_reports(submission);
        let deadline = record.geometry_reports_suppressed_until.unwrap();
        let post_deadline_read = deadline + Duration::from_millis(1);
        let now_after = deadline + Duration::from_millis(2);
        assert!(record.observation_eligible(post_deadline_read, now_after));
    }

    #[test]
    fn restarted_suppression_replaces_deadline_and_resets_pending_flag() {
        let mut record = make_record();
        let first = now();
        record.suppress_geometry_reports(first);
        let after_first = first + SUPPRESSION_DURATION + Duration::from_millis(1);
        assert!(record.consume_suppression_expiry(after_first));

        record.suppress_geometry_reports(after_first);
        assert!(!record.consume_suppression_expiry(
            after_first + SUPPRESSION_DURATION - Duration::from_millis(1)
        ));
        assert!(record.consume_suppression_expiry(
            after_first + SUPPRESSION_DURATION + Duration::from_millis(1)
        ));
    }

    #[test]
    fn visible_mismatch_respects_budget() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Visible {
            rectangle: rect(0, 0, 800, 600),
            mode: DisplayMode::Tiling,
        });
        record.pending_placement = None;
        record.placement_attempts = MAX_PLACEMENT_ATTEMPTS;
        assert_eq!(
            record
                .evaluate_correction(PlacementObservation::Visible(rect(10, 10, 800, 600)), false,),
            None,
            "exhausted budget should not create correction"
        );
    }

    #[test]
    fn visible_mismatch_allows_correction_within_budget() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Visible {
            rectangle: rect(0, 0, 800, 600),
            mode: DisplayMode::Tiling,
        });
        record.pending_placement = None;
        record.placement_attempts = MAX_PLACEMENT_ATTEMPTS - 1;
        assert_eq!(
            record
                .evaluate_correction(PlacementObservation::Visible(rect(10, 10, 800, 600)), false,),
            Some(PendingPlacement::Correction)
        );
    }

    #[test]
    fn visible_match_cancels_correction_regardless_of_budget() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Visible {
            rectangle: rect(0, 0, 800, 600),
            mode: DisplayMode::Tiling,
        });
        record.pending_placement = Some(PendingPlacement::Correction);
        record.placement_attempts = 3;
        assert_eq!(
            record.evaluate_correction(PlacementObservation::Visible(rect(0, 0, 800, 600)), false,),
            None,
            "matching evidence cancels correction"
        );
    }

    #[test]
    fn unexpected_hidden_respects_budget() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Visible {
            rectangle: rect(0, 0, 800, 600),
            mode: DisplayMode::Tiling,
        });
        record.pending_placement = None;
        record.placement_attempts = MAX_PLACEMENT_ATTEMPTS;
        assert_eq!(
            record.evaluate_correction(
                PlacementObservation::Hidden {
                    rectangle: rect(0, 0, 800, 600),
                },
                false,
            ),
            None,
            "exhausted budget blocks unexpected-hidden correction"
        );
    }

    #[test]
    fn new_visible_destination_resets_placement_budget() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Visible {
            rectangle: rect(0, 0, 800, 600),
            mode: DisplayMode::Tiling,
        });
        record.placement_attempts = MAX_PLACEMENT_ATTEMPTS;
        record.set_placement_target(Some(PlacementTarget::Visible {
            rectangle: rect(0, 0, 900, 700),
            mode: DisplayMode::Tiling,
        }));
        record.pending_placement = None;

        assert_eq!(
            record
                .evaluate_correction(PlacementObservation::Visible(rect(10, 10, 900, 700)), false,),
            Some(PendingPlacement::Correction)
        );
    }

    #[test]
    fn fullscreen_visible_mismatch_respects_budget() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Visible {
            rectangle: rect(0, 0, 800, 600),
            mode: DisplayMode::Fullscreen,
        });
        record.pending_placement = None;
        record.placement_attempts = MAX_PLACEMENT_ATTEMPTS;

        assert_eq!(
            record
                .evaluate_correction(PlacementObservation::Visible(rect(10, 10, 800, 600)), false,),
            None
        );
    }

    #[test]
    fn fullscreen_visible_mismatch_allows_last_budgeted_correction() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Visible {
            rectangle: rect(0, 0, 800, 600),
            mode: DisplayMode::Fullscreen,
        });
        record.pending_placement = None;
        record.placement_attempts = MAX_PLACEMENT_ATTEMPTS - 1;

        assert_eq!(
            record
                .evaluate_correction(PlacementObservation::Visible(rect(10, 10, 800, 600)), false,),
            Some(PendingPlacement::Correction)
        );
    }

    #[test]
    fn float_does_not_correct_visible_mismatch() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Visible {
            rectangle: rect(0, 0, 800, 600),
            mode: DisplayMode::Float,
        });
        record.pending_placement = None;
        record.placement_attempts = 0;
        assert_eq!(
            record.evaluate_correction(
                PlacementObservation::Visible(rect(100, 200, 400, 300)),
                false,
            ),
            None,
            "float does not trigger visible correction"
        );
    }

    #[test]
    fn float_transfer_maps_center_proportionally() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Visible {
            rectangle: rect(50, 20, 200, 100),
            mode: dome_core::DisplayMode::Float,
        });
        let source = rect(0, 0, 400, 300);
        let destination = rect(1000, 0, 800, 600);
        assert_eq!(
            record.map_float_to_monitor(source, destination),
            Some(rect(1200, 90, 200, 100))
        );
    }

    #[test]
    fn float_transfer_shifts_inside_when_overflowing_right_edge() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Visible {
            rectangle: rect(350, 0, 200, 100),
            mode: dome_core::DisplayMode::Float,
        });
        let source = rect(0, 0, 400, 300);
        let destination = rect(0, 0, 400, 300);
        let result = record.map_float_to_monitor(source, destination).unwrap();
        assert_eq!(
            result.x().offset().value() as i32 + result.width().value() as i32,
            400
        );
    }

    #[test]
    fn float_transfer_uses_top_left_when_too_large() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Visible {
            rectangle: rect(0, 0, 500, 400),
            mode: dome_core::DisplayMode::Float,
        });
        let source = rect(0, 0, 1000, 800);
        let destination = rect(100, 50, 300, 200);
        assert_eq!(
            record.map_float_to_monitor(source, destination),
            Some(rect(100, 50, 500, 400))
        );
    }

    #[test]
    fn float_transfer_preserves_size() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Visible {
            rectangle: rect(10, 10, 300, 200),
            mode: dome_core::DisplayMode::Float,
        });
        let source = rect(0, 0, 1920, 1080);
        let destination = rect(1920, 0, 1920, 1080);
        let result = record.map_float_to_monitor(source, destination).unwrap();
        assert_eq!(result.width().value(), 300);
        assert_eq!(result.height().value(), 200);
    }

    #[test]
    fn show_then_hide_resets_exhausted_hide_budget() {
        let mut record = make_record();
        record.set_placement_target(Some(PlacementTarget::Hidden {
            rectangle: rect(0, 0, 800, 600),
        }));
        record.hide_attempts = MAX_HIDE_ATTEMPTS;
        record.set_placement_target(Some(PlacementTarget::Visible {
            rectangle: rect(0, 0, 800, 600),
            mode: DisplayMode::Tiling,
        }));
        record.set_placement_target(Some(PlacementTarget::Hidden {
            rectangle: rect(0, 0, 800, 600),
        }));
        record.pending_placement = None;

        assert_eq!(
            record.evaluate_correction(
                PlacementObservation::Visible(rect(100, 100, 800, 600)),
                false,
            ),
            Some(PendingPlacement::Correction)
        );
    }

    #[test]
    fn hidden_to_hidden_keeps_exhausted_hide_budget() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Hidden {
            rectangle: rect(0, 0, 800, 600),
        });
        record.hide_attempts = MAX_HIDE_ATTEMPTS;
        record.set_placement_target(Some(PlacementTarget::Hidden {
            rectangle: rect(10, 10, 800, 600),
        }));
        record.pending_placement = None;

        assert_eq!(
            record.evaluate_correction(
                PlacementObservation::Visible(rect(100, 100, 800, 600)),
                false,
            ),
            None
        );
    }

    #[test]
    fn uncontrolled_to_hidden_keeps_exhausted_hide_budget() {
        let mut record = make_record();
        record.hide_attempts = MAX_HIDE_ATTEMPTS;
        record.set_placement_target(Some(PlacementTarget::Hidden {
            rectangle: rect(0, 0, 800, 600),
        }));
        record.pending_placement = None;

        assert_eq!(
            record.evaluate_correction(
                PlacementObservation::Visible(rect(100, 100, 800, 600)),
                false,
            ),
            None
        );
    }

    #[test]
    fn hide_budget_exhaustion_blocks_further_correction() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Hidden {
            rectangle: rect(0, 0, 800, 600),
        });
        record.hide_attempts = MAX_HIDE_ATTEMPTS;
        record.pending_placement = None;
        assert_eq!(
            record.evaluate_correction(
                PlacementObservation::Visible(rect(100, 100, 800, 600)),
                false,
            ),
            None,
            "exhausted hiding budget should not create correction"
        );
    }

    #[test]
    fn selected_window_cannot_trigger_hide_correction() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Hidden {
            rectangle: rect(0, 0, 800, 600),
        });
        record.pending_placement = None;
        record.hide_attempts = 0;
        assert_eq!(
            record.evaluate_correction(
                PlacementObservation::Visible(rect(100, 100, 800, 600)),
                true,
            ),
            None,
            "selected window should not trigger hide correction"
        );
    }

    #[test]
    fn evaluate_correction_clears_correction_on_match_during_movement() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Visible {
            rectangle: rect(0, 0, 800, 600),
            mode: DisplayMode::Tiling,
        });
        record.pending_placement = Some(PendingPlacement::Correction);
        record.movement.quiet_blocks_placement = true;
        assert_eq!(
            record.evaluate_correction(PlacementObservation::Visible(rect(0, 0, 800, 600)), false,),
            None,
            "matching evidence clears correction even during movement"
        );
    }

    #[test]
    fn evaluate_correction_preserves_destination_during_movement() {
        let mut record = make_record();
        record.placement_target = Some(PlacementTarget::Hidden {
            rectangle: rect(0, 0, 800, 600),
        });
        record.pending_placement = Some(PendingPlacement::Destination);
        record.movement.quiet_blocks_placement = true;
        assert_eq!(
            record.evaluate_correction(
                PlacementObservation::Visible(rect(100, 100, 800, 600)),
                false,
            ),
            Some(PendingPlacement::Destination),
            "Destination guard still applies"
        );
    }
}
