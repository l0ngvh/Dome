use crate::platform::windows::win32::NativeWindowOrder;
use crate::platform::windows::window_server::handle::OFFSCREEN_POS;
use crate::platform::windows::window_server::native_registry::NativeWindowRegistry;
use crate::platform::windows::window_server::{
    ShowCmd, WindowOrder, WindowServer, events::NativeEvent,
};
use dome_core::{Physical, PixelRect, WindowHandle};
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::HWND;

pub(in crate::platform::windows::window_server) struct SimulatedWindowServer {
    state: RefCell<State>,
    pub(in crate::platform::windows::window_server) constraint_requests:
        RefCell<Vec<Vec<WindowHandle>>>,
    pub(in crate::platform::windows::window_server) configured_monitors:
        RefCell<Vec<crate::platform::windows::win32::MonitorInfo>>,
}

struct State {
    identities: NativeWindowRegistry,
    windows: HashMap<WindowHandle, ExternalWindow>,
    topmost: Vec<WindowHandle>,
    normal: Vec<WindowHandle>,
    next_handle: usize,
    focused: Option<WindowHandle>,
    submissions: Vec<(Option<WindowHandle>, &'static str)>,
    placements: Vec<(WindowHandle, PixelRect<Physical>)>,
}

struct ExternalWindow {
    frame: PixelRect<Physical>,
    monitor: dome_core::MonitorHandle,
    readable: bool,
    minimized: bool,
    resists_geometry: bool,
    resists_show_cmd: bool,
    maximum_size: Option<(u32, u32)>,
    constraints: dome_core::LimitObservation<Physical>,
}

impl SimulatedWindowServer {
    pub(in crate::platform::windows::window_server) fn new() -> Self {
        Self {
            constraint_requests: RefCell::new(Vec::new()),
            configured_monitors: RefCell::new(Vec::new()),
            state: RefCell::new(State {
                identities: NativeWindowRegistry::new(),
                windows: HashMap::new(),
                topmost: Vec::new(),
                normal: Vec::new(),
                next_handle: 1,
                focused: None,
                submissions: Vec::new(),
                placements: Vec::new(),
            }),
        }
    }

    pub(in crate::platform::windows::window_server) fn take_submissions(
        &self,
    ) -> Vec<(Option<WindowHandle>, &'static str)> {
        std::mem::take(&mut self.state.borrow_mut().submissions)
    }

    pub(in crate::platform::windows::window_server) fn take_placements(
        &self,
    ) -> Vec<(WindowHandle, PixelRect<Physical>)> {
        std::mem::take(&mut self.state.borrow_mut().placements)
    }

    pub(in crate::platform::windows::window_server) fn set_maximum_size(
        &self,
        id: WindowHandle,
        size: (u32, u32),
    ) {
        self.state
            .borrow_mut()
            .windows
            .get_mut(&id)
            .unwrap()
            .maximum_size = Some(size);
    }

    pub(in crate::platform::windows::window_server) fn set_constraints(
        &self,
        id: WindowHandle,
        constraints: dome_core::LimitObservation<Physical>,
    ) {
        self.state
            .borrow_mut()
            .windows
            .get_mut(&id)
            .unwrap()
            .constraints = constraints;
    }

    fn submitted(&self, id: Option<WindowHandle>, operation: &'static str) {
        self.state.borrow_mut().submissions.push((id, operation));
    }

    pub(in crate::platform::windows::window_server) fn spawn(
        &self,
        frame: PixelRect<Physical>,
    ) -> WindowHandle {
        let mut state = self.state.borrow_mut();
        let handle = state.next_handle;
        state.next_handle += 1;
        drop(state);
        self.spawn_native(
            crate::platform::windows::win32::window_handle(HWND(handle as *mut _)),
            frame,
        )
    }

    pub(in crate::platform::windows::window_server) fn spawn_native(
        &self,
        native: WindowHandle,
        frame: PixelRect<Physical>,
    ) -> WindowHandle {
        let mut state = self.state.borrow_mut();
        let id = state.identities.register(native);
        state.windows.insert(
            id,
            ExternalWindow {
                frame,
                monitor: dome_core::MonitorHandle::new(1),
                readable: true,
                minimized: false,
                resists_geometry: false,
                resists_show_cmd: false,
                maximum_size: None,
                constraints: dome_core::LimitObservation::default(),
            },
        );
        state.normal.insert(0, id);
        id
    }

    pub(in crate::platform::windows::window_server) fn exists(&self, id: WindowHandle) -> bool {
        self.state.borrow().windows.contains_key(&id)
    }

    pub(in crate::platform::windows::window_server) fn frame(
        &self,
        id: WindowHandle,
    ) -> PixelRect<Physical> {
        self.state.borrow().windows[&id].frame
    }

    pub(in crate::platform::windows::window_server) fn minimized(&self, id: WindowHandle) -> bool {
        self.state.borrow().windows[&id].minimized
    }

    pub(in crate::platform::windows::window_server) fn bands(
        &self,
    ) -> (Vec<WindowHandle>, Vec<WindowHandle>) {
        let state = self.state.borrow();
        (state.topmost.clone(), state.normal.clone())
    }

    pub(in crate::platform::windows::window_server) fn external_move(
        &self,
        id: WindowHandle,
        frame: PixelRect<Physical>,
    ) {
        self.state.borrow_mut().windows.get_mut(&id).unwrap().frame = frame;
    }

    pub(in crate::platform::windows::window_server) fn set_monitor(
        &self,
        id: WindowHandle,
        monitor: dome_core::MonitorHandle,
    ) {
        self.state
            .borrow_mut()
            .windows
            .get_mut(&id)
            .unwrap()
            .monitor = monitor;
    }

    pub(in crate::platform::windows::window_server) fn set_readable(
        &self,
        id: WindowHandle,
        readable: bool,
    ) {
        self.state
            .borrow_mut()
            .windows
            .get_mut(&id)
            .unwrap()
            .readable = readable;
    }

    pub(in crate::platform::windows::window_server) fn resist_geometry(
        &self,
        id: WindowHandle,
        resists: bool,
    ) {
        self.state
            .borrow_mut()
            .windows
            .get_mut(&id)
            .unwrap()
            .resists_geometry = resists;
    }

    pub(in crate::platform::windows::window_server) fn set_minimized(
        &self,
        id: WindowHandle,
        minimized: bool,
    ) {
        self.state
            .borrow_mut()
            .windows
            .get_mut(&id)
            .unwrap()
            .minimized = minimized;
    }

    pub(in crate::platform::windows::window_server) fn resist_show_cmd(
        &self,
        id: WindowHandle,
        resists: bool,
    ) {
        self.state
            .borrow_mut()
            .windows
            .get_mut(&id)
            .unwrap()
            .resists_show_cmd = resists;
    }
}

impl State {
    fn order(&mut self, id: WindowHandle, order: WindowOrder) {
        if !self.windows.contains_key(&id) {
            return;
        }
        let topmost = self.topmost.contains(&id);
        match order {
            WindowOrder::Unchanged => {}
            WindowOrder::NotTopmost if !topmost => {}
            WindowOrder::Topmost => {
                self.normal.retain(|window| *window != id);
                self.topmost.retain(|window| *window != id);
                self.topmost.insert(0, id);
            }
            WindowOrder::NotTopmost => {
                self.topmost.retain(|window| *window != id);
                self.normal.insert(0, id);
            }
        }
    }
}

#[async_trait::async_trait(?Send)]
impl WindowServer for SimulatedWindowServer {
    fn native_order(&self, order: WindowOrder) -> NativeWindowOrder {
        match order {
            WindowOrder::Topmost => NativeWindowOrder::Topmost,
            WindowOrder::NotTopmost => NativeWindowOrder::NotTopmost,
            WindowOrder::Unchanged => NativeWindowOrder::Unchanged,
        }
    }

    fn set_position(&self, id: WindowHandle, order: WindowOrder, frame: PixelRect<Physical>) {
        self.submitted(Some(id), "place");
        let mut state = self.state.borrow_mut();
        state.placements.push((id, frame));
        if let Some(window) = state.windows.get_mut(&id)
            && !window.resists_geometry
        {
            window.frame = match window.maximum_size {
                Some((width, height)) => PixelRect::new(
                    frame.x().value(),
                    frame.y().value(),
                    frame.width().value().min(width),
                    frame.height().value().min(height),
                ),
                None => frame,
            };
        }
        state.order(id, order);
    }

    fn place_window(
        &self,
        id: WindowHandle,
        order: WindowOrder,
        rectangle: PixelRect<Physical>,
        _landing_dpi: u32,
    ) -> anyhow::Result<()> {
        self.set_position(id, order, rectangle);
        Ok(())
    }

    fn activate(&self, id: WindowHandle) -> anyhow::Result<()> {
        self.submitted(Some(id), "activate");
        let mut state = self.state.borrow_mut();
        if state
            .windows
            .get(&id)
            .is_some_and(|window| !window.minimized)
        {
            state.focused = Some(id);
        }
        Ok(())
    }

    fn read_current_focus(&self) -> Option<WindowHandle> {
        self.state.borrow().focused
    }

    fn observe_movement(&self, id: WindowHandle) -> super::super::MovementObservation {
        let read_started_at = std::time::Instant::now();
        let state = self.state.borrow();
        let window = state.windows.get(&id).filter(|window| window.readable);
        super::super::MovementObservation {
            id,
            read_started_at,
            rect: window.map(|window| window.frame),
            monitor: window.map(|window| window.monitor),
            minimized: window.map(|window| window.minimized),
        }
    }

    async fn read_window(
        &self,
        id: WindowHandle,
    ) -> anyhow::Result<(
        super::super::WindowObservation,
        PixelRect<Physical>,
        dome_core::MonitorHandle,
    )> {
        let state = self.state.borrow();
        let window = state
            .windows
            .get(&id)
            .filter(|window| window.readable)
            .ok_or_else(|| anyhow::anyhow!("window unavailable"))?;
        Ok((
            super::super::WindowObservation {
                id,
                pid: 1234,
                state: super::super::NativeWindowState {
                    visible: true,
                    minimized: window.minimized,
                    cloaked: false,
                    is_root: true,
                    style: 0,
                    extended_style: 0,
                },
                metadata: super::super::WindowMetadata {
                    title: Some("simulated window".into()),
                    process: "test.exe".into(),
                    process_path: None,
                    class: None,
                    aumid: None,
                    app_name: None,
                },
                corner_radius: dome_core::FractionalLength::ZERO,
                constraints: window.constraints,
            },
            window.frame,
            window.monitor,
        ))
    }

    async fn read_placement(
        &self,
        id: WindowHandle,
    ) -> anyhow::Result<(
        super::super::PlacementObservation,
        dome_core::LimitObservation<Physical>,
    )> {
        let state = self.state.borrow();
        let window = state
            .windows
            .get(&id)
            .filter(|window| window.readable)
            .ok_or_else(|| anyhow::anyhow!("window unavailable"))?;
        let placement = if window.minimized {
            super::super::PlacementObservation::Minimized
        } else {
            super::super::PlacementObservation::Visible {
                rect: window.frame,
                monitor: window.monitor,
                corner_radius: dome_core::FractionalLength::ZERO,
            }
        };
        Ok((placement, window.constraints))
    }

    fn set_z_order(&self, id: WindowHandle, order: WindowOrder) {
        self.submitted(Some(id), "set_z_order");
        self.state.borrow_mut().order(id, order);
    }

    fn is_topmost(&self, id: WindowHandle) -> Option<bool> {
        let state = self.state.borrow();
        state
            .windows
            .contains_key(&id)
            .then(|| state.topmost.contains(&id))
    }

    fn move_offscreen(&self, id: WindowHandle) {
        self.submitted(Some(id), "hide");
        let mut state = self.state.borrow_mut();
        let Some(window) = state.windows.get_mut(&id) else {
            return;
        };
        if !window.resists_geometry {
            window.frame = PixelRect::from_pixels(
                OFFSCREEN_POS,
                OFFSCREEN_POS,
                window.frame.width(),
                window.frame.height(),
            );
        }
        state.topmost.retain(|window| *window != id);
        state.normal.retain(|window| *window != id);
        state.normal.push(id);
    }

    fn show_cmd(&self, id: WindowHandle, command: ShowCmd) -> anyhow::Result<()> {
        self.submitted(
            Some(id),
            match command {
                ShowCmd::Restore => "restore",
                ShowCmd::Minimize => "minimize",
            },
        );
        let mut state = self.state.borrow_mut();
        let window = state
            .windows
            .get_mut(&id)
            .ok_or_else(|| anyhow::anyhow!("missing window"))?;
        if window.resists_show_cmd {
            anyhow::bail!("show_cmd refused by simulation");
        }
        window.minimized = matches!(command, ShowCmd::Minimize);
        Ok(())
    }

    fn close(&self, id: WindowHandle) -> anyhow::Result<()> {
        self.submitted(Some(id), "close");
        let mut state = self.state.borrow_mut();
        state
            .windows
            .get(&id)
            .ok_or_else(|| anyhow::anyhow!("missing window"))?;
        assert!(state.identities.contains(id));
        state.identities.consume(&NativeEvent::WindowDestroyed(id));
        state.windows.remove(&id);
        state.topmost.retain(|window| *window != id);
        state.normal.retain(|window| *window != id);
        Ok(())
    }

    fn request_constraints(&self, windows: Vec<WindowHandle>) {
        self.constraint_requests.borrow_mut().push(windows);
    }

    async fn read_monitors(
        &self,
    ) -> anyhow::Result<
        Option<(
            Vec<dome_core::ReportedMonitor<dome_core::Physical>>,
            dome_core::MonitorHandle,
        )>,
    > {
        let monitors = self.configured_monitors.borrow().clone();
        if monitors.is_empty() {
            return Ok(None);
        }
        if !crate::platform::windows::dome::validate_monitors(&monitors) {
            return Ok(None);
        }
        let primary = crate::platform::windows::dome::select_primary(&monitors);
        let reported = monitors.iter().map(Into::into).collect();
        Ok(Some((reported, primary)))
    }

    fn remove_tab(&self, id: WindowHandle) {
        self.submitted(Some(id), "remove_tab");
    }
}
