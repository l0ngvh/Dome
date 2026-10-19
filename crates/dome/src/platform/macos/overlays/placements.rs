use std::collections::HashMap;

use dome_core::{
    Dimension, FractionalCoordinate, FractionalLength, Logical, MonitorHandle, Physical,
    WindowHandle,
};
use objc2_foundation::NSRect;

use super::WindowLevel;
use super::ui_window::{Point, Size};
use crate::platform::tab_bar::TabBarContent;

pub(in crate::platform::macos) struct TabBarPlacement {
    pub(in crate::platform::macos) native_frame: NSRect,
    pub(in crate::platform::macos) content: TabBarContent,
}

pub(in crate::platform::macos) struct OverlayPlacements {
    pub(super) tiling: HashMap<MonitorHandle, TilingOverlayPlacement>,
    pub(super) borders: Vec<BorderWindow>,
    pub(super) border_displays: HashMap<MonitorHandle, BorderDisplayPlacement>,
    pub(super) mirrors: HashMap<WindowHandle, MirrorPlacement>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::platform::macos) struct BorderWindow {
    pub(super) id: WindowHandle,
    pub(super) is_highlighted: bool,
    pub(super) urgent: bool,
    pub(super) thickness: FractionalLength<Logical>,
    pub(super) corner_radius: FractionalLength<Logical>,
}

impl BorderWindow {
    pub(super) fn shape(&self, frame: Dimension<Logical>) -> Option<(Dimension<Logical>, f64)> {
        let thickness = self.thickness.value();
        if frame.width.value() <= 0.0 || frame.height.value() <= 0.0 || thickness <= 0.0 {
            return None;
        }
        let left = frame.x.value() - thickness;
        let top = frame.y.value() - thickness;
        let right = frame.x.value() + frame.width.value() + thickness;
        let bottom = frame.y.value() + frame.height.value() + thickness;
        if ![left, top, right, bottom]
            .iter()
            .all(|value| value.is_finite())
        {
            return None;
        }
        let width = right - left;
        let height = bottom - top;
        let radius = if self.corner_radius.value() > 0.0 {
            (self.corner_radius.value() + thickness)
                .min(width / 2.0)
                .min(height / 2.0)
        } else {
            0.0
        };
        Some((
            Dimension::new(
                FractionalCoordinate::new(left),
                FractionalCoordinate::new(top),
                FractionalLength::new(width),
                FractionalLength::new(height),
            ),
            radius,
        ))
    }
}

pub(in crate::platform::macos) struct BorderDisplayPlacement {
    pub(super) bounds: Dimension<Logical>,
    pub(super) cocoa_frame: NSRect,
    pub(super) scale: f64,
}

pub(in crate::platform::macos) struct TilingOverlayPlacement {
    pub(super) cocoa_frame: NSRect,
}

pub(in crate::platform::macos) struct MirrorPlacement {
    pub(super) cocoa_frame: NSRect,
    pub(super) source: Dimension<Logical>,
    pub(super) source_size: Size<Logical>,
    pub(super) scale: f64,
    pub(super) level: WindowLevel,
    pub(super) border: Option<BorderWindow>,
}

pub(super) fn frame_attrs(frame: NSRect) -> (Point<Logical>, Size<Logical>) {
    (
        Point::new(frame.origin.x.round() as i32, frame.origin.y.round() as i32),
        Size::new(
            frame.size.width.round() as u32,
            frame.size.height.round() as u32,
        ),
    )
}

pub(super) fn physical_size(logical_w: f64, logical_h: f64, scale: f64) -> Size<Physical> {
    let w = (logical_w * scale).round() as u32;
    let h = (logical_h * scale).round() as u32;
    Size::new(w.max(1), h.max(1))
}

#[cfg(test)]
mod test_reads {
    use super::*;

    impl OverlayPlacements {
        pub(in crate::platform::macos) fn tiling(
            &self,
        ) -> &HashMap<MonitorHandle, TilingOverlayPlacement> {
            &self.tiling
        }

        pub(in crate::platform::macos) fn borders(&self) -> &[BorderWindow] {
            &self.borders
        }

        pub(in crate::platform::macos) fn border_displays(
            &self,
        ) -> &HashMap<MonitorHandle, BorderDisplayPlacement> {
            &self.border_displays
        }

        pub(in crate::platform::macos) fn mirrors(
            &self,
        ) -> &HashMap<WindowHandle, MirrorPlacement> {
            &self.mirrors
        }
    }

    impl BorderWindow {
        pub(in crate::platform::macos) fn id(&self) -> WindowHandle {
            self.id
        }

        pub(in crate::platform::macos) fn is_highlighted(&self) -> bool {
            self.is_highlighted
        }

        pub(in crate::platform::macos) fn corner_radius(&self) -> FractionalLength<Logical> {
            self.corner_radius
        }
    }

    impl BorderDisplayPlacement {
        pub(in crate::platform::macos) fn bounds(&self) -> Dimension<Logical> {
            self.bounds
        }

        pub(in crate::platform::macos) fn scale(&self) -> f64 {
            self.scale
        }
    }

    impl TilingOverlayPlacement {
        pub(in crate::platform::macos) fn cocoa_frame(&self) -> NSRect {
            self.cocoa_frame
        }
    }

    impl MirrorPlacement {
        pub(in crate::platform::macos) fn cocoa_frame(&self) -> NSRect {
            self.cocoa_frame
        }

        pub(in crate::platform::macos) fn source(&self) -> Dimension<Logical> {
            self.source
        }

        pub(in crate::platform::macos) fn source_size(&self) -> Size<Logical> {
            self.source_size
        }

        pub(in crate::platform::macos) fn scale(&self) -> f64 {
            self.scale
        }

        pub(in crate::platform::macos) fn is_floating(&self) -> bool {
            matches!(self.level, WindowLevel::Floating)
        }

        pub(in crate::platform::macos) fn border(&self) -> Option<&BorderWindow> {
            self.border.as_ref()
        }

        pub(in crate::platform::macos) fn border_frame(&self) -> Option<Dimension<Logical>> {
            self.border.and_then(|border| {
                border
                    .shape(Dimension::new(
                        FractionalCoordinate::new(self.cocoa_frame.origin.x),
                        FractionalCoordinate::new(self.cocoa_frame.origin.y),
                        FractionalLength::new(self.cocoa_frame.size.width),
                        FractionalLength::new(self.cocoa_frame.size.height),
                    ))
                    .map(|(frame, _)| frame)
            })
        }
    }
}
