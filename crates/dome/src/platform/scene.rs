use dome_core::{ContainerId, PixelRect, WindowHandle};
use dome_core::{PublishedState, UnitKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::platform) struct ProxyGeometry<U: UnitKind> {
    pub(in crate::platform) window: WindowHandle,
    pub(in crate::platform) full: PixelRect<U>,
    pub(in crate::platform) visible: PixelRect<U>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::platform) struct TabBandGeometry<U: UnitKind> {
    pub(in crate::platform) container: ContainerId,
    pub(in crate::platform) full: PixelRect<U>,
    pub(in crate::platform) visible: PixelRect<U>,
}

pub(in crate::platform) enum DesktopShellSceneUpdate<U: UnitKind> {
    LogicalPublication(PublishedState<U>),
    CalculatedGeometry {
        proxies: Vec<ProxyGeometry<U>>,
        tab_bands: Vec<TabBandGeometry<U>>,
    },
}
