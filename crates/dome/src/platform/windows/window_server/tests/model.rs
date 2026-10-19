use crate::platform::windows::window_server::{ShowCmd, WindowOperations, WindowOrder};
use dome_core::{Coordinate, Physical, PixelRect, WindowHandle};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use tokio::sync::oneshot;
use windows::Win32::Foundation::HWND;

/// The position that production's offscreen move requests from Windows.
pub(in crate::platform::windows::window_server) const OFFSCREEN_POS: Coordinate<Physical> =
    Coordinate::new(-32000);

type PlacementRead = (
    super::super::PlacementObservation,
    dome_core::LimitObservation<Physical>,
);

pub(in crate::platform::windows::window_server) struct SimulatedWindowServer {
    state: RefCell<State>,
    pub(in crate::platform::windows::window_server) constraint_reads: RefCell<Vec<WindowHandle>>,
    pub(in crate::platform::windows::window_server) configured_monitors:
        RefCell<Vec<crate::platform::windows::win32::MonitorInfo>>,
    held_window_reads: RefCell<VecDeque<HeldRead<super::super::WindowRead>>>,
    held_title_reads: RefCell<VecDeque<HeldRead<Option<String>>>>,
    held_constraint_reads: RefCell<VecDeque<HeldRead<dome_core::LimitObservation<Physical>>>>,
    held_placement_reads: RefCell<VecDeque<HeldRead<PlacementRead>>>,
}

struct HeldRead<T> {
    window: WindowHandle,
    arrived: oneshot::Sender<()>,
    reply: oneshot::Receiver<anyhow::Result<T>>,
}

pub(in crate::platform::windows::window_server) struct HeldReadControl<T> {
    pub arrived: oneshot::Receiver<()>,
    pub reply: oneshot::Sender<anyhow::Result<T>>,
}

struct State {
    windows: HashMap<WindowHandle, ExternalWindow>,
    placement_contexts: HashMap<WindowHandle, super::super::PlacementContext>,
    observations: HashMap<WindowHandle, super::super::WindowObservation>,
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
            constraint_reads: RefCell::new(Vec::new()),
            configured_monitors: RefCell::new(Vec::new()),
            held_window_reads: RefCell::new(VecDeque::new()),
            held_title_reads: RefCell::new(VecDeque::new()),
            held_constraint_reads: RefCell::new(VecDeque::new()),
            held_placement_reads: RefCell::new(VecDeque::new()),
            state: RefCell::new(State {
                windows: HashMap::new(),
                placement_contexts: HashMap::new(),
                observations: HashMap::new(),
                topmost: Vec::new(),
                normal: Vec::new(),
                next_handle: 1,
                focused: None,
                submissions: Vec::new(),
                placements: Vec::new(),
            }),
        }
    }

    pub(in crate::platform::windows::window_server) fn read_window_facts(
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
            self.observation(&state, id, window),
            window.frame,
            window.monitor,
        ))
    }

    fn observation(
        &self,
        state: &State,
        id: WindowHandle,
        window: &ExternalWindow,
    ) -> super::super::WindowObservation {
        state
            .observations
            .get(&id)
            .cloned()
            .unwrap_or_else(|| super::super::WindowObservation {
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
            })
    }

    pub(in crate::platform::windows::window_server) fn set_observation(
        &self,
        window: super::super::WindowObservation,
    ) {
        self.state
            .borrow_mut()
            .observations
            .insert(window.id, window);
    }

    fn hold_read<T>(
        reads: &RefCell<VecDeque<HeldRead<T>>>,
        window: WindowHandle,
    ) -> HeldReadControl<T> {
        let (arrived, arrival) = oneshot::channel();
        let (reply, response) = oneshot::channel();
        reads.borrow_mut().push_back(HeldRead {
            window,
            arrived,
            reply: response,
        });
        HeldReadControl {
            arrived: arrival,
            reply,
        }
    }

    pub(in crate::platform::windows::window_server) fn hold_window_read(
        &self,
        window: WindowHandle,
    ) -> HeldReadControl<super::super::WindowRead> {
        Self::hold_read(&self.held_window_reads, window)
    }

    pub(in crate::platform::windows::window_server) fn hold_title_read(
        &self,
        window: WindowHandle,
    ) -> HeldReadControl<Option<String>> {
        Self::hold_read(&self.held_title_reads, window)
    }

    pub(in crate::platform::windows::window_server) fn hold_constraint_read(
        &self,
        window: WindowHandle,
    ) -> HeldReadControl<dome_core::LimitObservation<Physical>> {
        Self::hold_read(&self.held_constraint_reads, window)
    }

    pub(in crate::platform::windows::window_server) fn hold_placement_read(
        &self,
        window: WindowHandle,
    ) -> HeldReadControl<PlacementRead> {
        Self::hold_read(&self.held_placement_reads, window)
    }

    pub(in crate::platform::windows::window_server) fn set_placement_context(
        &self,
        window: WindowHandle,
        context: super::super::PlacementContext,
    ) {
        self.state
            .borrow_mut()
            .placement_contexts
            .insert(window, context);
    }

    pub(in crate::platform::windows::window_server) fn window_read(
        &self,
        id: WindowHandle,
    ) -> anyhow::Result<super::super::WindowRead> {
        let state = self.state.borrow();
        let window = state
            .windows
            .get(&id)
            .filter(|window| window.readable)
            .ok_or_else(|| anyhow::anyhow!("window unavailable"))?;
        Ok(super::super::WindowRead {
            observation: self.observation(&state, id, window),
            rectangle: window.frame,
            monitor: window.monitor,
            placement_context: state
                .placement_contexts
                .get(&id)
                .copied()
                .unwrap_or_default(),
        })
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
        state.windows.insert(
            native,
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
        state.normal.insert(0, native);
        native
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
impl WindowOperations for SimulatedWindowServer {
    fn enumerate_windows(&self) -> Vec<WindowHandle> {
        self.state.borrow().windows.keys().copied().collect()
    }

    fn is_root(&self, window: WindowHandle) -> bool {
        self.state.borrow().windows.contains_key(&window)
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
        context: super::super::PlacementContext,
    ) -> anyhow::Result<()> {
        assert_eq!(
            context,
            self.state
                .borrow()
                .placement_contexts
                .get(&id)
                .copied()
                .unwrap_or_default()
        );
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

    fn read_current_focus(&self) -> Option<(WindowHandle, Option<u32>)> {
        self.state
            .borrow()
            .focused
            .map(|window| (window, Some(1234)))
    }

    fn observe_movement(
        &self,
        id: WindowHandle,
        now: tokio::time::Instant,
    ) -> super::super::MovementObservation {
        let state = self.state.borrow();
        let window = state.windows.get(&id).filter(|window| window.readable);
        super::super::MovementObservation {
            id,
            read_started_at: now,
            rect: window.map(|window| window.frame),
            monitor: window.map(|window| window.monitor),
            minimized: window.map(|window| window.minimized),
        }
    }

    async fn read_window(&self, id: WindowHandle) -> anyhow::Result<super::super::WindowRead> {
        if let Some(read) = take_held_read(&self.held_window_reads, id) {
            return complete_held_read(read).await;
        }
        self.window_read(id)
    }

    async fn read_title(&self, id: WindowHandle) -> anyhow::Result<Option<String>> {
        if let Some(read) = take_held_read(&self.held_title_reads, id) {
            return complete_held_read(read).await;
        }
        let state = self.state.borrow();
        state
            .windows
            .get(&id)
            .filter(|window| window.readable)
            .map(|_| Some("simulated window".into()))
            .ok_or_else(|| anyhow::anyhow!("window unavailable"))
    }

    async fn read_constraints(
        &self,
        id: WindowHandle,
    ) -> anyhow::Result<dome_core::LimitObservation<Physical>> {
        self.constraint_reads.borrow_mut().push(id);
        if let Some(read) = take_held_read(&self.held_constraint_reads, id) {
            return complete_held_read(read).await;
        }
        let state = self.state.borrow();
        state
            .windows
            .get(&id)
            .filter(|window| window.readable)
            .map(|window| window.constraints)
            .ok_or_else(|| anyhow::anyhow!("window unavailable"))
    }

    async fn read_placement(
        &self,
        id: WindowHandle,
    ) -> anyhow::Result<(
        super::super::PlacementObservation,
        dome_core::LimitObservation<Physical>,
    )> {
        if let Some(read) = take_held_read(&self.held_placement_reads, id) {
            return complete_held_read(read).await;
        }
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
        if !state.windows.contains_key(&id) {
            anyhow::bail!("missing window");
        }
        state.windows.remove(&id);
        state.topmost.retain(|window| *window != id);
        state.normal.retain(|window| *window != id);
        Ok(())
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

fn take_held_read<T>(
    reads: &RefCell<VecDeque<HeldRead<T>>>,
    window: WindowHandle,
) -> Option<HeldRead<T>> {
    let position = reads
        .borrow()
        .iter()
        .position(|read| read.window == window)?;
    reads.borrow_mut().remove(position)
}

async fn complete_held_read<T>(read: HeldRead<T>) -> anyhow::Result<T> {
    let _ = read.arrived.send(());
    read.reply
        .await
        .map_err(|_| anyhow::anyhow!("held read reply dropped"))?
}
