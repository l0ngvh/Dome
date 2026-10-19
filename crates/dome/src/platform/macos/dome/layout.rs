use crate::platform::macos::overlays::TabBarPlacement;
use crate::platform::tab_bar::TabBarContent;
use dome_core::{
    ContainerId, Dimension, FractionalCoordinate, FractionalLength, Logical, PublishedState,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::collections::HashMap;

pub(in crate::platform::macos) fn tab_placements_from_logical(
    state: &PublishedState<Logical>,
) -> HashMap<ContainerId, TabBarPlacement> {
    let primary_full_height = state
        .monitors
        .iter()
        .find(|m| {
            m.bounds.x == FractionalCoordinate::ZERO && m.bounds.y == FractionalCoordinate::ZERO
        })
        .or_else(|| state.monitors.first())
        .map(|m| m.bounds.height)
        .unwrap_or(FractionalLength::ZERO);
    let cocoa_frame = |dim| dimension_to_ns_rect_cocoa(primary_full_height, dim);
    let mut result = HashMap::new();
    for workspace in &state.workspaces {
        let monitor = state
            .monitors
            .iter()
            .find(|m| m.active_workspace == workspace.id);
        let Some(monitor) = monitor else { continue };
        let scale = match monitor.scale {
            Some(s) if s.is_finite() && s > 0.0 => s,
            _ => continue,
        };
        let border_thickness = FractionalLength::from_pixels(monitor.border_thickness);
        for container in &workspace.containers {
            if container.is_tabbed && !container.tabs.is_empty() {
                result.insert(
                    container.id,
                    TabBarPlacement {
                        native_frame: cocoa_frame(container.visible_tab_bar_band.to_dimension()),
                        content: TabBarContent {
                            scale,
                            surface_size: container.visible_tab_bar_band.to_dimension().size(),
                            canvas_size: container.tab_bar_band.to_dimension().size(),
                            border: border_thickness,
                            tabs: container.tabs.clone(),
                            active_index: container.active_tab_index,
                            is_highlighted: container.is_highlighted,
                        },
                    },
                );
            }
        }
    }
    result
}

/// Converts Quartz top-left coordinates to Cocoa bottom-left coordinates.
pub(in crate::platform::macos) fn dimension_to_ns_rect_cocoa(
    primary_full_height: FractionalLength<Logical>,
    dim: Dimension<Logical>,
) -> NSRect {
    NSRect::new(
        NSPoint::new(
            dim.x.value(),
            (primary_full_height.offset() - dim.y.offset() - dim.height).value(),
        ),
        NSSize::new(dim.width.value(), dim.height.value()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convert_fractional_quartz_frame_inverts_y_against_full_primary_height() {
        let rectangle = dimension_to_ns_rect_cocoa(
            FractionalLength::new(900.5),
            Dimension::new(
                FractionalCoordinate::new(-100.25),
                FractionalCoordinate::new(31.75),
                FractionalLength::new(240.5),
                FractionalLength::new(150.25),
            ),
        );
        assert_eq!(
            rectangle,
            NSRect::new(NSPoint::new(-100.25, 718.5), NSSize::new(240.5, 150.25))
        );
    }
}
