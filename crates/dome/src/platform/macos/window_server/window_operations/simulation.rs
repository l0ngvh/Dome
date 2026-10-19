use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use anyhow::{Result, ensure};
use dome_core::{FractionalCoordinate, Length, Logical, PixelRect, WindowHandle};
use futures::future::LocalBoxFuture;
use objc2_core_graphics::CGWindowID;

use super::WindowOperations;

#[derive(Clone)]
pub(in crate::platform::macos) struct SimulatedWindowServer {
    desktop: Arc<Mutex<Desktop>>,
    pub(in crate::platform::macos) suspended: Arc<AtomicBool>,
}

struct Desktop {
    windows: HashMap<WindowHandle, ModelWindow>,
    submissions: Vec<(WindowHandle, &'static str)>,
    last_placement_targets: HashMap<WindowHandle, PixelRect<Logical>>,
}

struct ModelWindow {
    frame: PixelRect<Logical>,
    title: Option<String>,
    exists: bool,
    minimized: bool,
    accepts_placement: bool,
    accepts_minimization: bool,
    accepts_commands: bool,
    maximum_width: Option<u32>,
}

impl SimulatedWindowServer {
    pub(in crate::platform::macos) fn new(windows: &[(WindowHandle, PixelRect<Logical>)]) -> Self {
        Self {
            desktop: Arc::new(Mutex::new(Desktop {
                windows: windows
                    .iter()
                    .map(|&(id, frame)| {
                        (
                            id,
                            ModelWindow {
                                frame,
                                title: None,
                                exists: true,
                                minimized: false,
                                accepts_placement: true,
                                accepts_minimization: true,
                                accepts_commands: true,
                                maximum_width: None,
                            },
                        )
                    })
                    .collect(),
                last_placement_targets: HashMap::new(),
                submissions: Vec::new(),
            })),
            suspended: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(in crate::platform::macos) fn take_submissions(&self) -> Vec<(WindowHandle, &'static str)> {
        std::mem::take(&mut self.desktop.lock().unwrap().submissions)
    }

    fn submitted(&self, id: WindowHandle, operation: &'static str) {
        self.desktop
            .lock()
            .unwrap()
            .submissions
            .push((id, operation));
    }

    // Focus is a command-acceptance stub, not simulated external focus state.
    fn focus(&self, id: WindowHandle) -> Result<()> {
        self.submitted(id, "focus");
        self.change_window(id, |_| {})
    }

    pub(in crate::platform::macos) fn exists(&self, id: WindowHandle) -> bool {
        self.desktop.lock().unwrap().windows[&id].exists
    }

    pub(in crate::platform::macos) fn minimize_externally(&self, id: WindowHandle) {
        self.desktop
            .lock()
            .unwrap()
            .windows
            .get_mut(&id)
            .unwrap()
            .minimized = true;
    }

    pub(in crate::platform::macos) fn maximum_width(&self, id: WindowHandle, width: Option<u32>) {
        self.desktop
            .lock()
            .unwrap()
            .windows
            .get_mut(&id)
            .unwrap()
            .maximum_width = width;
    }

    pub(in crate::platform::macos) fn frame(&self, id: WindowHandle) -> PixelRect<Logical> {
        self.desktop.lock().unwrap().windows[&id].frame
    }

    pub(in crate::platform::macos) fn set_title(&self, id: WindowHandle, title: Option<String>) {
        self.desktop
            .lock()
            .unwrap()
            .windows
            .get_mut(&id)
            .unwrap()
            .title = title;
    }

    pub(in crate::platform::macos) fn minimized(&self, id: WindowHandle) -> bool {
        self.desktop.lock().unwrap().windows[&id].minimized
    }

    pub(in crate::platform::macos) fn move_externally(
        &self,
        id: WindowHandle,
        frame: PixelRect<Logical>,
    ) {
        self.desktop
            .lock()
            .unwrap()
            .windows
            .get_mut(&id)
            .unwrap()
            .frame = frame;
    }

    pub(in crate::platform::macos) fn last_placement(
        &self,
        id: WindowHandle,
    ) -> Option<PixelRect<Logical>> {
        self.desktop
            .lock()
            .unwrap()
            .last_placement_targets
            .get(&id)
            .copied()
    }

    pub(in crate::platform::macos) fn accept_placement(&self, id: WindowHandle, accept: bool) {
        self.desktop
            .lock()
            .unwrap()
            .windows
            .get_mut(&id)
            .unwrap()
            .accepts_placement = accept;
    }

    pub(in crate::platform::macos) fn accept_minimization(&self, id: WindowHandle, accept: bool) {
        self.desktop
            .lock()
            .unwrap()
            .windows
            .get_mut(&id)
            .unwrap()
            .accepts_minimization = accept;
    }

    pub(in crate::platform::macos) fn accept_commands(&self, id: WindowHandle, accept: bool) {
        self.desktop
            .lock()
            .unwrap()
            .windows
            .get_mut(&id)
            .unwrap()
            .accepts_commands = accept;
    }

    pub(in crate::platform::macos) fn set_frame(
        &self,
        id: WindowHandle,
        rect: PixelRect<Logical>,
    ) -> Result<()> {
        self.submitted(id, "set_frame");
        self.desktop
            .lock()
            .unwrap()
            .last_placement_targets
            .insert(id, rect);
        self.change_window(id, |window| {
            if window.accepts_placement {
                window.frame = PixelRect::from_pixels(
                    rect.x(),
                    rect.y(),
                    Length::new(
                        window
                            .maximum_width
                            .map_or(rect.width().value(), |maximum| {
                                maximum.min(rect.width().value())
                            }),
                    ),
                    rect.height(),
                );
            }
        })
    }

    pub(in crate::platform::macos) fn hide_at(
        &self,
        id: WindowHandle,
        x: FractionalCoordinate<Logical>,
        y: FractionalCoordinate<Logical>,
    ) -> Result<()> {
        self.submitted(id, "hide_at");
        self.change_window(id, |window| {
            if window.accepts_placement {
                window.frame = PixelRect::new(
                    x.value() as i32,
                    y.value() as i32,
                    window.frame.width().value(),
                    window.frame.height().value(),
                );
            }
        })
    }

    pub(in crate::platform::macos) fn minimize(&self, id: WindowHandle) -> Result<()> {
        self.submitted(id, "minimize");
        self.change_window(id, |window| {
            if window.accepts_minimization {
                window.minimized = true;
            }
        })
    }

    pub(in crate::platform::macos) fn unminimize(&self, id: WindowHandle) -> Result<()> {
        self.submitted(id, "unminimize");
        self.change_window(id, |window| window.minimized = false)
    }

    pub(in crate::platform::macos) fn close(&self, id: WindowHandle) -> Result<()> {
        self.submitted(id, "close");
        self.change_window(id, |window| window.exists = false)
    }

    fn change_window(&self, id: WindowHandle, change: impl FnOnce(&mut ModelWindow)) -> Result<()> {
        let mut desktop = self.desktop.lock().unwrap();
        let window = desktop.windows.get_mut(&id).expect("known model window");
        ensure!(window.exists, "window no longer exists");
        ensure!(window.accepts_commands, "external command refused");
        change(window);
        Ok(())
    }
}

impl WindowOperations for SimulatedWindowServer {
    fn close(&self, id: CGWindowID) -> Result<()> {
        self.close(WindowHandle::new(id as isize))
    }

    fn focus_window(
        &self,
        id: CGWindowID,
        _trace: dome_core::core_handle::FocusTrace,
    ) -> Result<()> {
        self.focus(WindowHandle::new(id as isize))
    }

    fn minimize(&self, id: CGWindowID) -> Result<()> {
        self.minimize(WindowHandle::new(id as isize))
    }

    fn unminimize(&self, id: CGWindowID) -> Result<()> {
        self.unminimize(WindowHandle::new(id as isize))
    }

    fn forget_window(&self, id: CGWindowID) -> Result<()> {
        self.desktop
            .lock()
            .unwrap()
            .last_placement_targets
            .remove(&WindowHandle::new(id as isize));
        Ok(())
    }

    fn set_frame(&self, id: CGWindowID, rect: PixelRect<Logical>) -> Result<()> {
        self.set_frame(WindowHandle::new(id as isize), rect)
    }

    fn hide_at(
        &self,
        id: CGWindowID,
        x: FractionalCoordinate<Logical>,
        y: FractionalCoordinate<Logical>,
    ) -> Result<()> {
        self.hide_at(WindowHandle::new(id as isize), x, y)
    }

    fn restore_frame(&self, id: CGWindowID, rect: PixelRect<Logical>) -> Result<()> {
        self.set_frame(WindowHandle::new(id as isize), rect)
    }

    fn read_title(&self, id: CGWindowID) -> LocalBoxFuture<'static, Result<Option<String>>> {
        let result = (|| {
            let desktop = self.desktop.lock().unwrap();
            let window = desktop
                .windows
                .get(&WindowHandle::new(id as isize))
                .ok_or_else(|| anyhow::anyhow!("unknown model window"))?;
            ensure!(window.exists, "window no longer exists");
            ensure!(window.accepts_commands, "external command refused");
            Ok(window.title.clone())
        })();
        Box::pin(std::future::ready(result))
    }
}
