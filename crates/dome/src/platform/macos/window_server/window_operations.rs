use anyhow::Result;
use dome_core::{FractionalCoordinate, Logical, PixelRect, Point};
use futures::future::LocalBoxFuture;
use objc2_core_graphics::CGWindowID;

use crate::platform::macos::accessibility::AccessibilityApplication;

#[cfg(test)]
mod simulation;
#[cfg(test)]
pub(in crate::platform::macos) use simulation::SimulatedWindowServer;

pub(super) trait WindowOperations {
    fn close(&self, id: CGWindowID) -> Result<()>;
    fn focus_window(&self, id: CGWindowID) -> Result<()>;
    fn minimize(&self, id: CGWindowID) -> Result<()>;
    fn unminimize(&self, id: CGWindowID) -> Result<()>;
    fn forget_window(&self, id: CGWindowID) -> Result<()>;
    fn set_frame(&self, id: CGWindowID, rect: PixelRect<Logical>) -> Result<()>;
    fn set_position(&self, id: CGWindowID, position: Point<Logical>) -> Result<()>;
    fn hide_at(
        &self,
        id: CGWindowID,
        x: FractionalCoordinate<Logical>,
        y: FractionalCoordinate<Logical>,
    ) -> Result<()>;
    fn restore_frame(&self, id: CGWindowID, rect: PixelRect<Logical>) -> Result<()>;

    /// The request is sent during this call, before the future is polled, and the future holds
    /// no reference to the application.
    fn read_title(&self, id: CGWindowID) -> LocalBoxFuture<'static, Result<Option<String>>>;
}

impl WindowOperations for AccessibilityApplication {
    fn close(&self, id: CGWindowID) -> Result<()> {
        self.close(id)
    }

    fn focus_window(&self, id: CGWindowID) -> Result<()> {
        self.focus_window(id)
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

    fn set_position(&self, id: CGWindowID, position: Point<Logical>) -> Result<()> {
        self.set_position(id, position)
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
