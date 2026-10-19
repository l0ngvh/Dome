use std::collections::{HashMap, HashSet};

use dome_core::{FractionalLength, Logical, Physical, PixelRect, WindowHandle};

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
}

pub(in crate::platform::windows) struct TabBarPlacement {
    pub native_frame: PixelRect<Physical>,
    pub content: TabBarContent,
}

pub(in crate::platform::windows) struct ThumbnailPlacement {
    pub frame: PixelRect<Physical>,
    pub source_rect: PixelRect<Physical>,
    pub scale: f64,
}
