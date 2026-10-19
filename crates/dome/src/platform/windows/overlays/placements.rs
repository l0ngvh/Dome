use std::collections::{HashMap, HashSet};

use dome_core::{FractionalLength, Logical, Physical, PixelRect, Size, WindowHandle};

use crate::platform::tab_bar::TabBarContent;

pub(in crate::platform::windows) struct OverlayPlacements {
    pub(super) retained_borders: HashSet<WindowHandle>,
    pub(super) borders: Vec<BorderWindow>,
    pub(super) thumbnails: HashMap<WindowHandle, ThumbnailPlacement>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct BorderWindow {
    pub(super) id: WindowHandle,
    pub(super) is_highlighted: bool,
    pub(super) urgent: bool,
    pub(super) thickness: FractionalLength<Logical>,
    pub(super) corner_radius: FractionalLength<Logical>,
    /// The area the ring stays inside. A float has none, because it may extend onto a
    /// neighbouring monitor.
    pub(super) clip: Option<PixelRect<Physical>>,
}

pub(in crate::platform::windows) struct TabBarPlacement {
    pub(super) native_frame: PixelRect<Physical>,
    pub(super) content: TabBarContent,
}

pub(super) struct ThumbnailPlacement {
    pub(super) frame: PixelRect<Physical>,
    pub(super) source_rect: PixelRect<Physical>,
    pub(super) source_size: Size<Physical>,
    pub(super) scale: f64,
}

impl ThumbnailPlacement {
    /// The whole window, of which `frame` shows the `source_rect` part.
    pub(super) fn window_frame(&self) -> PixelRect<Physical> {
        PixelRect::from_pixels(
            self.frame.x() - self.source_rect.x().offset(),
            self.frame.y() - self.source_rect.y().offset(),
            self.source_size.width(),
            self.source_size.height(),
        )
    }
}

#[cfg(test)]
pub(in crate::platform::windows) struct ThumbnailGeometry {
    pub(in crate::platform::windows) frame: PixelRect<Physical>,
    pub(in crate::platform::windows) source_rect: PixelRect<Physical>,
    pub(in crate::platform::windows) source_size: Size<Physical>,
    pub(in crate::platform::windows) window_frame: PixelRect<Physical>,
}

#[cfg(test)]
mod test_reads {
    use super::*;

    impl TabBarPlacement {
        pub(in crate::platform::windows) fn native_frame(&self) -> PixelRect<Physical> {
            self.native_frame
        }

        pub(in crate::platform::windows) fn content(&self) -> &TabBarContent {
            &self.content
        }
    }

    impl OverlayPlacements {
        pub(in crate::platform::windows) fn retained_borders(&self) -> &HashSet<WindowHandle> {
            &self.retained_borders
        }

        pub(in crate::platform::windows) fn border_ids(&self) -> Vec<WindowHandle> {
            self.borders.iter().map(|border| border.id).collect()
        }

        pub(in crate::platform::windows) fn border_corner_radius(
            &self,
            id: WindowHandle,
        ) -> Option<FractionalLength<Logical>> {
            self.borders
                .iter()
                .find(|border| border.id == id)
                .map(|border| border.corner_radius)
        }

        pub(in crate::platform::windows) fn thumbnail_geometry(
            &self,
            id: WindowHandle,
        ) -> Option<ThumbnailGeometry> {
            self.thumbnails.get(&id).map(|placement| ThumbnailGeometry {
                frame: placement.frame,
                source_rect: placement.source_rect,
                source_size: placement.source_size,
                window_frame: placement.window_frame(),
            })
        }
    }
}
