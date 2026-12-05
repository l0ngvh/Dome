use std::cell::RefCell;
use std::rc::Rc;

use futures::FutureExt;
use tokio::time::Instant;

use crate::action::Action;
use crate::config::Keystroke;
use crate::publication::{
    CompositorCommand, DomeUpdate, MonitorLayout, PublishedMonitor, PublishedState,
    TabbedContainer, WorkspaceEntry,
};
use crate::test_harness::{RecordingKeymap, TestEffects, TestOwner};
use crate::tests::fixtures::configuration::config_source;
use crate::tests::fixtures::window_labels::WindowLabels;
use crate::{
    AttributeValue, ContainerId, CoreHandle, InitialWindowObservation, LimitObservation, Logical,
    MonitorHandle, PartialWindowMetadata, PixelRect, ReportedMonitor, UnitKind, WindowAttributes,
    WindowHandle, WindowMatcher, WindowMetadata, WorkspaceId,
};

/// Synchronous Core fixture. Inputs queue until the next read or time change,
/// and every read steps Core once at the fixture's own time, which moves only
/// when the test advances it.
pub(crate) struct TestDome<U: UnitKind = Logical> {
    owner: TestOwner<U>,
    handle: CoreHandle<U>,
    monitors: Vec<ReportedMonitor<U>>,
    next_monitor_handle: isize,
    now: Instant,
    effects: Rc<RefCell<TestEffects>>,
    keymap: Rc<RefCell<RecordingKeymap>>,
    window_labels: WindowLabels,
    latest: PublishedState<U>,
    accumulated_commands: Vec<CompositorCommand>,
    config_path: String,
    layout_path: String,
}

const PRIMARY_WORK_AREA: PixelRect<Logical> = PixelRect::new(0, 0, 100, 20);

impl TestDome<Logical> {
    pub(crate) fn new(config: &str) -> Self {
        Self::boot(config, None, PRIMARY_WORK_AREA)
    }

    pub(crate) fn with_layout(config: &str, layout: &str) -> Self {
        Self::boot(config, Some(layout), PRIMARY_WORK_AREA)
    }

    pub(crate) fn with_primary_work_area(config: &str, work_area: PixelRect<Logical>) -> Self {
        Self::boot(config, None, work_area)
    }

    /// Admit a window with caller-supplied metadata and process the admission, so its
    /// detected hook has finished before the next input.
    pub(crate) fn open_raw_hooked(
        &mut self,
        label: &str,
        metadata: Box<dyn WindowMetadata>,
    ) -> WindowHandle {
        let id = self.window_labels.insert(label);
        self.insert_window_metadata(id, metadata, PRIMARY_WORK_AREA);
        self.step();
        id
    }
}

impl<U: UnitKind> TestDome<U> {
    pub(crate) fn boot(config: &str, layout: Option<&str>, work_area: PixelRect<U>) -> Self {
        let primary = ReportedMonitor {
            handle: MonitorHandle::new(0),
            device_name: "primary".to_owned(),
            bounds: work_area.to_dimension(),
            work_area,
            scale: Some(1.0),
            cg_display_id: None,
            gdi_device: None,
        };
        Self::try_boot_with_topology(config, layout, vec![primary], MonitorHandle::new(0))
            .expect("TestDome construction should succeed")
    }

    pub(crate) fn try_boot_with_topology(
        config: &str,
        layout: Option<&str>,
        monitors: Vec<ReportedMonitor<U>>,
        primary: MonitorHandle,
    ) -> anyhow::Result<Self> {
        crate::tests::fixtures::logging::initialize();
        let effects = Rc::new(RefCell::new(TestEffects::default()));

        let config_path = "config.lua".to_string();
        let layout_path = "layout.lua".to_string();
        effects
            .borrow_mut()
            .files
            .insert(config_path.clone(), config_source(config));
        if let Some(layout_source) = layout {
            effects
                .borrow_mut()
                .files
                .insert(layout_path.clone(), layout_source.to_string());
        }

        let next_monitor_handle = monitors
            .iter()
            .map(|monitor| monitor.handle.get())
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let mut owner = futures::executor::block_on(TestOwner::new(
            config_path.clone(),
            layout_path.clone(),
            monitors.clone(),
            primary,
            effects.clone(),
        ))?;
        let handle = owner.handle();
        let now = Instant::now();
        let initial = owner.step(now);

        let keymap = owner.keymaps().clone();
        let latest = initial.state;

        Ok(Self {
            owner,
            handle,
            monitors,
            next_monitor_handle,
            now,
            effects,
            keymap,
            window_labels: WindowLabels::default(),
            latest,
            accumulated_commands: initial.commands,
            config_path,
            layout_path,
        })
    }
}

impl<U: UnitKind> TestDome<U> {
    /// Process queued input at the fixture's time and publish once.
    fn step(&mut self) -> DomeUpdate<U> {
        let update = self.owner.step(self.now);
        self.accumulated_commands
            .extend(update.commands.iter().cloned());
        self.latest = update.state.clone();
        update
    }

    pub(crate) fn reserve_window_handle(&mut self, label: &str) -> WindowHandle {
        self.window_labels.insert(label)
    }

    pub(crate) fn track_window(&mut self, id: WindowHandle, title: &str) {
        self.track_window_with_border_box(id, title, Some(PixelRect::new(0, 0, 40, 20)));
    }

    /// Track a window while preserving the platform's distinction between a known
    /// first-sight rectangle and one that was unavailable.
    pub(crate) fn track_window_with_border_box(
        &mut self,
        id: WindowHandle,
        title: &str,
        first_sight_border_box: Option<PixelRect<U>>,
    ) {
        let initial = InitialWindowObservation {
            first_sight_border_box,
            metadata: PartialWindowMetadata {
                title: Some(title.to_owned()),
                macos_role: Some(AttributeValue::Value("AXWindow".to_owned())),
                macos_subrole: Some(AttributeValue::Value("AXStandardWindow".to_owned())),
            },
        };
        self.handle.track_window(id, initial);
    }

    pub(crate) fn complete_window_attributes(
        &mut self,
        id: WindowHandle,
        title: &str,
        is_fullscreen: bool,
    ) {
        let attributes = WindowAttributes {
            metadata: self.metadata(title),
            is_fullscreen,
            is_root: None,
            elevated: None,
            native_fullscreen: None,
        };
        self.handle.complete_window_attributes(id, attributes);
    }

    pub(crate) fn metadata(&self, title: &str) -> Box<dyn WindowMetadata> {
        Box::new(TestMetadata {
            title: Some(title.to_owned()),
            process: None,
            ..Default::default()
        })
    }

    pub(crate) fn open(&mut self, window: TestWindow<U>) -> WindowHandle {
        let id = self.window_labels.insert(&window.label);
        self.insert_window(id, window);
        id
    }

    pub(crate) fn open_as(&mut self, id: WindowHandle, window: TestWindow<U>) {
        self.window_labels.insert_as(id, &window.label);
        self.insert_window(id, window);
    }

    fn insert_window(&mut self, id: WindowHandle, window: TestWindow<U>) {
        let metadata = TestMetadata {
            title: Some(window.title),
            process: None,
            ..Default::default()
        };
        self.insert_window_metadata(id, Box::new(metadata), window.frame);
    }

    fn insert_window_metadata(
        &mut self,
        id: WindowHandle,
        metadata: Box<dyn WindowMetadata>,
        frame: PixelRect<U>,
    ) {
        self.handle.insert_window(
            id,
            crate::WindowSnapshot {
                metadata,
                is_fullscreen: false,
                limits: crate::SnapshotSizeLimits::default(),
            },
            frame,
        );
    }

    /// Admit a window and process the admission, so its detected hook has finished
    /// before the next input.
    pub(crate) fn open_hooked(&mut self, window: TestWindow<U>) -> WindowHandle {
        let id = self.open(window);
        self.step();
        id
    }

    pub(crate) fn open_hooked_focused(&mut self, window: TestWindow<U>) -> WindowHandle {
        let id = self.open_hooked(window);
        self.focus(id);
        id
    }

    /// Admit a window, then intentionally select it at the current processing time.
    pub(crate) fn open_focused(&mut self, window: TestWindow<U>) -> WindowHandle {
        let id = self.open(window);
        self.focus(id);
        id
    }

    pub(crate) fn close(&mut self, id: WindowHandle) {
        self.handle.window_destroyed(id);
    }

    pub(crate) fn focus(&mut self, id: WindowHandle) {
        self.handle.set_focus(id);
    }

    pub(crate) fn observe_focus(&mut self, id: WindowHandle) {
        self.handle.window_focused_with_trace(
            id,
            false,
            crate::core_handle::FocusTrace::new("test_focus", None),
        );
    }

    pub(crate) fn observe_focus_after_restore(&mut self, id: WindowHandle) {
        self.handle.window_focused_with_trace(
            id,
            true,
            crate::core_handle::FocusTrace::new("test_focus", None),
        );
    }

    pub(crate) fn now(&self) -> Instant {
        self.now
    }

    /// Process queued input at the current time, then move the fixture's time.
    pub(crate) fn advance_time(&mut self, duration: std::time::Duration) {
        self.step();
        self.now += duration;
    }

    fn advance_to(&mut self, target: Instant) {
        let duration = target
            .checked_duration_since(self.now)
            .expect("fixture time cannot go backwards");
        self.advance_time(duration);
    }

    pub(crate) fn focus_at(&mut self, id: WindowHandle, now: Instant) {
        self.advance_to(now);
        self.observe_focus(id);
    }

    pub(crate) fn tab_container(&mut self, titles: &[&str]) -> ContainerId {
        self.step();
        Self::find_tab_container(&self.latest.monitors, titles)
    }

    fn find_tab_container(monitors: &[PublishedMonitor<U>], titles: &[&str]) -> ContainerId {
        let matches: Vec<_> = monitors
            .iter()
            .flat_map(|monitor| tabbed_containers(&monitor.layout))
            .filter(|container| {
                container
                    .tabs
                    .iter()
                    .map(|tab| tab.title.as_str())
                    .eq(titles.iter().copied())
            })
            .map(|container| container.id)
            .collect();
        assert_eq!(
            matches.len(),
            1,
            "expected one visible tabbed container with titles {titles:?}"
        );
        matches[0]
    }

    pub(crate) fn tab_child(&mut self, container: ContainerId, index: usize) -> crate::Child {
        self.step();
        Self::find_tab_child(&self.latest.monitors, container, index)
    }

    fn find_tab_child(
        monitors: &[PublishedMonitor<U>],
        container: ContainerId,
        index: usize,
    ) -> crate::Child {
        monitors
            .iter()
            .flat_map(|monitor| tabbed_containers(&monitor.layout))
            .find(|placement| placement.id == container)
            .and_then(|placement| placement.tabs.get(index).map(|tab| tab.child))
            .expect("clicked tab must exist in the current placement")
    }

    pub(crate) fn click_tab_index(&mut self, container: ContainerId, index: usize) {
        self.step();
        let child = Self::find_tab_child(&self.latest.monitors, container, index);
        self.click_tab(container, child);
    }

    pub(crate) fn click_tab(&mut self, container: ContainerId, child: crate::Child) {
        self.handle.focus_tab(container, child);
    }

    pub(crate) fn set_constraint(&mut self, id: WindowHandle, observed: LimitObservation<U>) {
        self.handle.set_window_constraint(id, observed);
    }

    pub(crate) fn press(&mut self, mode: &str, keystroke: &str) {
        let keystroke: Keystroke = keystroke.parse().expect("the test keystroke should parse");
        self.handle.run_binding(mode.to_string(), keystroke);
    }

    pub(crate) fn published_keymaps(&self) -> Vec<String> {
        self.keymap.borrow().published()
    }

    pub(crate) fn reload(&mut self, config: &str) -> bool {
        let source = config_source(config);
        self.effects
            .borrow_mut()
            .files
            .insert(self.config_path.clone(), source);
        let before = self.effects.borrow().configuration_effects.len();
        self.handle.reload();
        self.step();
        self.effects.borrow().configuration_effects.len() > before
    }

    pub(crate) fn apply_layout(&mut self, layout: &str) {
        self.try_apply_layout(layout)
            .expect("the test layout should apply");
    }

    pub(crate) fn try_apply_layout(&mut self, layout: &str) -> anyhow::Result<()> {
        self.effects
            .borrow_mut()
            .files
            .insert(self.layout_path.clone(), layout.to_string());
        self.try_apply_current_layout()
    }

    pub(crate) fn try_apply_current_layout(&mut self) -> anyhow::Result<()> {
        let completion = self.handle.apply_layout();
        self.step();
        completion
            .now_or_never()
            .expect("layout application finishes within one step")
    }

    pub(crate) fn save_layout(&mut self) -> String {
        self.try_save_layout().expect("the test layout should save")
    }

    pub(crate) fn try_save_layout(&mut self) -> anyhow::Result<String> {
        let before = self.effects.borrow().saved_layouts.len();
        let completion = self.handle.save_layout();
        self.step();
        completion
            .now_or_never()
            .expect("the layout save finishes within one step")?;
        Ok(self.effects.borrow().saved_layouts[before..]
            .last()
            .expect("save_layout should have produced a rendered layout")
            .clone())
    }

    pub(crate) fn set_title(&mut self, id: WindowHandle, title: &str) {
        self.handle.set_window_title(id, title.to_owned());
    }

    pub(crate) fn set_role_and_subrole(
        &mut self,
        id: WindowHandle,
        role: Option<&str>,
        subrole: Option<&str>,
    ) {
        self.handle.set_window_role(
            id,
            role.map_or(AttributeValue::Absent, |value| {
                AttributeValue::Value(value.to_owned())
            }),
            subrole.map_or(AttributeValue::Absent, |value| {
                AttributeValue::Value(value.to_owned())
            }),
        );
    }

    pub(crate) fn handle(&self) -> CoreHandle<U> {
        self.handle.clone()
    }

    pub(crate) fn effects(&self) -> &Rc<RefCell<TestEffects>> {
        &self.effects
    }

    pub(crate) fn hold_execute(
        &self,
    ) -> futures::channel::oneshot::Sender<anyhow::Result<std::process::Output>> {
        self.effects.borrow_mut().hold_execute()
    }

    pub(crate) fn published_state(&mut self) -> PublishedState<U> {
        self.step();
        self.latest.clone()
    }

    pub(crate) fn monitor_names(&mut self) -> Vec<String> {
        self.step();
        self.latest
            .monitors
            .iter()
            .map(|m| m.unique_name.clone())
            .collect()
    }

    pub(crate) fn minimize(&mut self, id: WindowHandle) {
        self.handle.window_minimized(id);
    }

    pub(crate) fn set_fullscreen(&mut self, id: WindowHandle) {
        self.handle.set_fullscreen(id, false);
    }

    pub(crate) fn observe_fullscreen(&mut self, id: WindowHandle, value: bool) {
        self.handle.set_window_fullscreen_observation(id, value);
    }

    pub(crate) fn set_fullscreen_after_restore(&mut self, id: WindowHandle) {
        self.handle.set_fullscreen(id, true);
    }

    pub(crate) fn unset_fullscreen(&mut self, id: WindowHandle) {
        self.handle.unset_fullscreen(id);
    }

    pub(crate) fn unminimize(&mut self, id: WindowHandle) {
        self.handle.window_restored(id);
    }

    pub(crate) fn add_monitor(&mut self, monitor: TestMonitor<U>) -> MonitorHandle {
        let handle = MonitorHandle::new(self.next_monitor_handle);
        self.next_monitor_handle += 1;
        self.monitors.push(monitor.reported(handle));
        self.apply_monitors();
        handle
    }

    pub(crate) fn remove_monitor(&mut self, id: MonitorHandle) {
        assert_ne!(id, MonitorHandle::new(0), "cannot remove primary");
        self.monitors.retain(|input| input.handle != id);
        self.apply_monitors();
    }

    pub(crate) fn update_monitor(
        &mut self,
        id: MonitorHandle,
        monitor: TestMonitor<U>,
        displaced: Option<MonitorHandle>,
    ) {
        self.monitors
            .retain(|input| displaced.is_none() || Some(input.handle) != displaced);
        *self
            .monitors
            .iter_mut()
            .find(|input| input.handle == id)
            .unwrap() = monitor.reported(id);
        self.apply_monitors();
    }

    pub(crate) fn apply_reported_monitors(
        &mut self,
        monitors: Vec<ReportedMonitor<U>>,
        primary: MonitorHandle,
    ) {
        self.monitors = monitors;
        self.handle.apply_monitors(self.monitors.clone(), primary);
        self.step();
    }

    fn apply_monitors(&mut self) {
        self.apply_reported_monitors(self.monitors.clone(), MonitorHandle::new(0));
    }

    /// Process queued input at the current time, then publish at `not_before`.
    pub(crate) fn publish(&mut self, not_before: Instant) -> DomeUpdate<U> {
        self.advance_to(not_before);
        self.step();
        DomeUpdate {
            state: self.latest.clone(),
            commands: std::mem::take(&mut self.accumulated_commands),
        }
    }

    pub(crate) fn workspace_layout(
        &mut self,
        monitor: MonitorHandle,
        name: &str,
    ) -> Vec<(WindowHandle, WorkspaceEntry<U>)> {
        match self.shown_layout(monitor, name) {
            None => Vec::new(),
            Some(MonitorLayout::Tiled { windows, .. }) => windows,
            Some(layout @ MonitorLayout::Fullscreen { .. }) => {
                panic!("workspace {name} shows a fullscreen window: {layout:?}")
            }
        }
    }

    /// The window that covers the workspace in fullscreen, or `None` when the workspace is
    /// hidden or tiled.
    pub(crate) fn workspace_fullscreen(
        &mut self,
        monitor: MonitorHandle,
        name: &str,
    ) -> Option<WindowHandle> {
        self.shown_layout(monitor, name)
            .as_ref()
            .and_then(fullscreen_window)
    }

    /// The layout of the monitor showing the workspace, or `None` when no monitor shows it.
    pub(crate) fn shown_layout(
        &mut self,
        monitor: MonitorHandle,
        name: &str,
    ) -> Option<MonitorLayout<U>> {
        self.step();
        let workspace = self
            .latest
            .workspaces
            .iter()
            .find(|workspace| workspace.monitor == monitor && workspace.name == name)
            .unwrap_or_else(|| panic!("missing workspace {name}"));
        self.latest
            .monitors
            .iter()
            .find(|monitor| monitor.active_workspace == workspace.id)
            .map(|monitor| monitor.layout.clone())
    }

    pub(crate) fn run_action(&mut self, action: Action) {
        self.handle.handle_action(action);
    }

    pub(crate) fn launch_completion(&mut self, command: &str) -> anyhow::Result<()> {
        let completion = self.handle.handle_action_with_completion(Action::Execute {
            command: command.to_owned(),
        });
        self.step();
        completion
            .now_or_never()
            .expect("the launch finishes within one step")
    }

    pub(crate) fn run_action_at(&mut self, action: Action, now: Instant) {
        self.advance_to(now);
        self.run_action(action);
    }

    pub(crate) fn snapshot(&mut self) -> crate::tests::fixtures::snapshot::Snapshot {
        self.step();
        let (executed, exited) = {
            let mut effects = self.effects.borrow_mut();
            (
                std::mem::take(&mut effects.executed),
                std::mem::replace(&mut effects.exited, false),
            )
        };
        let modes = std::mem::take(&mut self.keymap.borrow_mut().switched);
        let update = DomeUpdate {
            state: self.latest.clone(),
            commands: std::mem::take(&mut self.accumulated_commands),
        };
        crate::tests::fixtures::snapshot::render(
            &update,
            &executed,
            exited,
            &modes,
            self.window_labels.entries(),
        )
    }
}

pub(crate) struct TestWindow<U: UnitKind = Logical> {
    title: String,
    label: String,
    frame: PixelRect<U>,
}

impl<U: UnitKind> TestWindow<U> {
    pub(crate) fn label(mut self, label: &str) -> Self {
        self.label = label.to_owned();
        self
    }

    pub(crate) fn frame(mut self, [x, y, width, height]: [i32; 4]) -> Self {
        self.frame =
            PixelRect::<U>::new(x, y, width.try_into().unwrap(), height.try_into().unwrap());
        self
    }
}

pub(crate) fn window(title: &str) -> TestWindow {
    TestWindow {
        title: title.to_owned(),
        label: title.to_owned(),
        frame: PRIMARY_WORK_AREA,
    }
}

pub(crate) fn window_in<U: UnitKind>(title: &str, work_area: PixelRect<U>) -> TestWindow<U> {
    TestWindow {
        title: title.to_owned(),
        label: title.to_owned(),
        frame: work_area,
    }
}

pub(crate) struct TestMonitor<U: UnitKind = Logical> {
    name: String,
    frame: PixelRect<U>,
    scale: f64,
    cg_display_id: Option<u32>,
    gdi_device: Option<String>,
}

impl<U: UnitKind> TestMonitor<U> {
    pub(crate) fn cg_display_id(mut self, id: u32) -> Self {
        self.cg_display_id = Some(id);
        self
    }

    pub(crate) fn gdi_device(mut self, device: &str) -> Self {
        self.gdi_device = Some(device.to_owned());
        self
    }

    pub(crate) fn scale(mut self, scale: f64) -> Self {
        self.scale = scale;
        self
    }

    fn reported(self, handle: MonitorHandle) -> ReportedMonitor<U> {
        ReportedMonitor {
            handle,
            device_name: self.name,
            bounds: self.frame.to_dimension(),
            work_area: self.frame,
            scale: Some(self.scale),
            cg_display_id: self.cg_display_id,
            gdi_device: self.gdi_device,
        }
    }
}

pub(crate) fn monitor(name: &str, [x, y, width, height]: [i32; 4]) -> TestMonitor {
    TestMonitor {
        name: name.to_owned(),
        frame: PixelRect::<Logical>::new(
            x,
            y,
            width.try_into().unwrap(),
            height.try_into().unwrap(),
        ),
        scale: 1.0,
        cg_display_id: None,
        gdi_device: None,
    }
}

pub(crate) fn monitor_in<U: UnitKind>(
    name: &str,
    [x, y, width, height]: [i32; 4],
) -> TestMonitor<U> {
    TestMonitor {
        name: name.to_owned(),
        frame: PixelRect::<U>::new(x, y, width.try_into().unwrap(), height.try_into().unwrap()),
        scale: 1.0,
        cg_display_id: None,
        gdi_device: None,
    }
}

/// The layout of the monitor that shows the workspace, or `None` when the workspace is hidden.
pub(crate) fn shown_layout<U>(
    state: &PublishedState<U>,
    workspace: WorkspaceId,
) -> Option<&MonitorLayout<U>> {
    state
        .monitors
        .iter()
        .find(|monitor| monitor.active_workspace == workspace)
        .map(|monitor| &monitor.layout)
}

/// The windows of a tiled layout. A fullscreen layout has none.
pub(crate) fn tiled_windows<U>(layout: &MonitorLayout<U>) -> &[(WindowHandle, WorkspaceEntry<U>)] {
    match layout {
        MonitorLayout::Tiled { windows, .. } => windows,
        MonitorLayout::Fullscreen { .. } => &[],
    }
}

pub(crate) fn fullscreen_window<U>(layout: &MonitorLayout<U>) -> Option<WindowHandle> {
    match layout {
        MonitorLayout::Fullscreen { window, .. } => Some(*window),
        MonitorLayout::Tiled { .. } => None,
    }
}

pub(crate) fn tabbed_containers<U>(layout: &MonitorLayout<U>) -> &[TabbedContainer<U>] {
    match layout {
        MonitorLayout::Tiled {
            tabbed_containers, ..
        } => tabbed_containers,
        MonitorLayout::Fullscreen { .. } => &[],
    }
}

pub(crate) fn workspace_entry<U: UnitKind>(
    layout: &[(WindowHandle, WorkspaceEntry<U>)],
    window: WindowHandle,
) -> &WorkspaceEntry<U> {
    &layout
        .iter()
        .find(|(handle, _)| *handle == window)
        .unwrap_or_else(|| panic!("{window:?} missing from {layout:?}"))
        .1
}

pub(crate) fn tiling_rectangle<U: UnitKind>(
    layout: &[(WindowHandle, WorkspaceEntry<U>)],
    window: WindowHandle,
) -> PixelRect<U> {
    match workspace_entry(layout, window) {
        WorkspaceEntry::Tiling { rectangle, .. } => *rectangle,
        other => panic!("{window:?} is not tiled: {other:?}"),
    }
}

pub(crate) fn is_float<U: UnitKind>(
    layout: &[(WindowHandle, WorkspaceEntry<U>)],
    window: WindowHandle,
) -> bool {
    matches!(
        workspace_entry(layout, window),
        WorkspaceEntry::Float { .. }
    )
}

pub(crate) fn is_tiled<U: UnitKind>(
    layout: &[(WindowHandle, WorkspaceEntry<U>)],
    window: WindowHandle,
) -> bool {
    matches!(
        workspace_entry(layout, window),
        WorkspaceEntry::Tiling { .. }
    )
}

#[derive(Debug, Clone)]
pub(crate) struct TestMetadata {
    pub(crate) title: Option<String>,
    pub(crate) process: Option<String>,
    pub(crate) role: Option<String>,
    pub(crate) subrole: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct WindowsTestMetadata {
    pub(crate) title: Option<String>,
    pub(crate) process: String,
    pub(crate) style: u32,
    pub(crate) ex_style: u32,
}

impl std::fmt::Display for WindowsTestMetadata {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.title.as_deref().unwrap_or(""))
    }
}

impl WindowMetadata for WindowsTestMetadata {
    fn app_name(&self) -> Option<String> {
        None
    }

    fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    fn set_title(&mut self, title: String) {
        self.title = Some(title);
    }

    fn clone_box(&self) -> Box<dyn WindowMetadata> {
        Box::new(self.clone())
    }

    fn matches_window_matcher(&self, matcher: &WindowMatcher) -> bool {
        if matcher.app.is_some()
            || matcher.bundle_id.is_some()
            || matcher.class.is_some()
            || matcher.aumid.is_some()
        {
            return false;
        }
        if let Some(pattern) = matcher.process.as_deref()
            && !crate::core::pattern_matches(pattern, &self.process)
        {
            return false;
        }
        if let Some(pattern) = matcher.title.as_deref()
            && !self
                .title
                .as_deref()
                .is_some_and(|title| crate::core::pattern_matches(pattern, title))
        {
            return false;
        }
        matcher.process.is_some() || matcher.title.is_some()
    }

    fn to_window_matcher(&self) -> WindowMatcher {
        WindowMatcher {
            title: self.title.clone(),
            process: Some(self.process.clone()),
            ..Default::default()
        }
    }

    fn hook_fields(&self) -> crate::WindowHookFields {
        crate::WindowHookFields {
            title: self.title.clone(),
            application: None,
            platform: Some(crate::WindowHookPlatformFields::Windows {
                process: self.process.clone(),
                process_path: None,
                class: None,
                aumid: None,
                style: self.style,
                ex_style: self.ex_style,
                is_owned: false,
            }),
        }
    }
}

impl Default for TestMetadata {
    fn default() -> Self {
        Self {
            title: None,
            process: None,
            role: Some("AXWindow".to_owned()),
            subrole: Some("AXStandardWindow".to_owned()),
        }
    }
}

impl std::fmt::Display for TestMetadata {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.title.as_deref().unwrap_or(""))
    }
}

impl WindowMetadata for TestMetadata {
    fn app_name(&self) -> Option<String> {
        None
    }

    fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    fn set_title(&mut self, title: String) {
        self.title = Some(title);
    }

    fn clone_box(&self) -> Box<dyn WindowMetadata> {
        Box::new(self.clone())
    }

    fn matches_window_matcher(&self, matcher: &WindowMatcher) -> bool {
        if matcher.app.is_some()
            || matcher.bundle_id.is_some()
            || matcher.class.is_some()
            || matcher.aumid.is_some()
        {
            return false;
        }
        if let Some(pattern) = matcher.process.as_deref()
            && !self
                .process
                .as_deref()
                .is_some_and(|process| crate::core::pattern_matches(pattern, process))
        {
            return false;
        }
        if let Some(pattern) = matcher.title.as_deref()
            && !self
                .title
                .as_deref()
                .is_some_and(|title| crate::core::pattern_matches(pattern, title))
        {
            return false;
        }
        matcher.process.is_some() || matcher.title.is_some()
    }

    fn to_window_matcher(&self) -> WindowMatcher {
        WindowMatcher {
            title: self.title.clone(),
            process: self.process.clone(),
            ..Default::default()
        }
    }

    fn hook_fields(&self) -> crate::WindowHookFields {
        crate::WindowHookFields {
            title: self.title.clone(),
            application: None,
            platform: Some(crate::WindowHookPlatformFields::Macos {
                bundle_id: None,
                role: self
                    .role
                    .clone()
                    .map_or(crate::AttributeValue::Absent, |value| {
                        crate::AttributeValue::Value(value)
                    }),
                subrole: self
                    .subrole
                    .clone()
                    .map_or(crate::AttributeValue::Absent, |value| {
                        crate::AttributeValue::Value(value)
                    }),
                position_settable: Some(true),
                size_settable: Some(true),
                main_settable: Some(true),
            }),
        }
    }

    fn set_macos_role(
        &mut self,
        role: crate::AttributeValue<String>,
        subrole: crate::AttributeValue<String>,
    ) -> bool {
        let role = match role {
            crate::AttributeValue::Value(value) => Some(value),
            crate::AttributeValue::Absent => None,
        };
        let subrole = match subrole {
            crate::AttributeValue::Value(value) => Some(value),
            crate::AttributeValue::Absent => None,
        };
        if self.role == role && self.subrole == subrole {
            return false;
        }
        self.role = role;
        self.subrole = subrole;
        true
    }
}

/// Metadata whose macOS role and subrole the detected default unmanages.
#[derive(Debug, Clone)]
pub(crate) struct NonStandardRoleMetadata {
    pub(crate) title: Option<String>,
}

impl std::fmt::Display for NonStandardRoleMetadata {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.title.as_deref().unwrap_or(""))
    }
}

impl WindowMetadata for NonStandardRoleMetadata {
    fn app_name(&self) -> Option<String> {
        None
    }

    fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    fn set_title(&mut self, title: String) {
        self.title = Some(title);
    }

    fn clone_box(&self) -> Box<dyn WindowMetadata> {
        Box::new(self.clone())
    }

    fn matches_window_matcher(&self, _matcher: &WindowMatcher) -> bool {
        false
    }

    fn to_window_matcher(&self) -> WindowMatcher {
        WindowMatcher {
            title: self.title.clone(),
            ..Default::default()
        }
    }

    fn hook_fields(&self) -> crate::WindowHookFields {
        crate::WindowHookFields {
            title: self.title.clone(),
            application: None,
            platform: None,
        }
    }
}
