use std::collections::{HashMap, HashSet};

use dome_core::{FractionalLength, Logical, Physical, PixelRect, Size, WindowHandle};

use crate::platform::tab_bar::TabBarContent;

pub(in crate::platform::windows) struct OverlayPlacements {
    pub retained_borders: HashSet<WindowHandle>,
    pub borders: Vec<BorderWindow>,
    pub thumbnails: HashMap<WindowHandle, ThumbnailPlacement>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::platform::windows) struct BorderWindow {
    pub id: WindowHandle,
    pub is_highlighted: bool,
    pub urgent: bool,
    pub thickness: FractionalLength<Logical>,
    pub corner_radius: FractionalLength<Logical>,
    /// The area the ring stays inside. A float has none, because it may extend onto a
    /// neighbouring monitor.
    pub clip: Option<PixelRect<Physical>>,
}

pub(in crate::platform::windows) struct TabBarPlacement {
    pub native_frame: PixelRect<Physical>,
    pub content: TabBarContent,
}

pub(in crate::platform::windows) struct ThumbnailPlacement {
    pub frame: PixelRect<Physical>,
    pub source_rect: PixelRect<Physical>,
    pub source_size: Size<Physical>,
    pub scale: f64,
}

impl ThumbnailPlacement {
    /// The whole window, of which `frame` shows the `source_rect` part.
    pub fn window_frame(&self) -> PixelRect<Physical> {
        PixelRect::from_pixels(
            self.frame.x() - self.source_rect.x().offset(),
            self.frame.y() - self.source_rect.y().offset(),
            self.source_size.width(),
            self.source_size.height(),
        )
    }
}
