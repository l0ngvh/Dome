use anyhow::Result;
use dome_core::{FractionalCoordinate, Logical, PixelRect};
use futures::future::LocalBoxFuture;
use objc2_core_graphics::CGWindowID;

use crate::platform::macos::accessibility::AccessibilityApplication;

#[cfg(test)]
mod simulation;
#[cfg(test)]
pub(in crate::platform::macos) use simulation::SimulatedWindowServer;

pub(in crate::platform::macos) trait WindowOperations {
    fn close(&self, id: CGWindowID) -> Result<()>;
    fn focus_window(&self, id: CGWindowID, trace: dome_core::core_handle::FocusTrace)
    -> Result<()>;
    fn minimize(&self, id: CGWindowID) -> Result<()>;
    fn unminimize(&self, id: CGWindowID) -> Result<()>;
    fn forget_window(&self, id: CGWindowID) -> Result<()>;
    fn set_frame(&self, id: CGWindowID, rect: PixelRect<Logical>) -> Result<()>;
    fn hide_at(
        &self,
        id: CGWindowID,
        x: FractionalCoordinate<Logical>,
        y: FractionalCoordinate<Logical>,
    ) -> Result<()>;
    fn restore_frame(&self, id: CGWindowID, rect: PixelRect<Logical>) -> Result<()>;

    /// Submits the title-read request before returning an owned reply future.
    /// The future retains no application owner.
    fn read_title(&self, id: CGWindowID) -> LocalBoxFuture<'static, Result<Option<String>>>;
}

impl WindowOperations for AccessibilityApplication {
    fn close(&self, id: CGWindowID) -> Result<()> {
        self.close(id)
    }

    fn focus_window(
        &self,
        id: CGWindowID,
        trace: dome_core::core_handle::FocusTrace,
    ) -> Result<()> {
        self.focus_window(id, trace)
    }

    fn minimize(&self, id: CGWindowID) -> Result<()> {
        self.minimize(id)
    }

    fn unminimize(&self, id: CGWindowID) -> Result<()> {
        self.unminimize(id)
    }

    fn forget_window(&self, id: CGWindowID) -> Result<()> {
        self.forget_window(id)
    }

    fn set_frame(&self, id: CGWindowID, rect: PixelRect<Logical>) -> Result<()> {
        self.set_frame(id, rect)
    }

    fn hide_at(
        &self,
        id: CGWindowID,
        x: FractionalCoordinate<Logical>,
        y: FractionalCoordinate<Logical>,
    ) -> Result<()> {
        self.hide_at(id, x, y)
    }

    fn restore_frame(&self, id: CGWindowID, rect: PixelRect<Logical>) -> Result<()> {
        self.restore_frame(id, rect)
    }

    fn read_title(&self, id: CGWindowID) -> LocalBoxFuture<'static, Result<Option<String>>> {
        Box::pin(self.read_title(id))
    }
}
