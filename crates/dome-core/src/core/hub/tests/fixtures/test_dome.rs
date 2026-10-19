use std::cell::RefCell;
use std::rc::Rc;

use crate::action::Action;
use crate::config::Keystroke;
use crate::publication::{CompositorCommand, DomeUpdate, PublishedState};
use crate::test_harness::{RecordingKeymap, TestEffects, TestOwner};
use crate::tests::fixtures::configuration::config_source;
use crate::tests::fixtures::window_labels::WindowLabels;
use crate::{
    ContainerId, CoreHandle, FractionalLength, LimitObservation, Logical, MonitorHandle, PixelRect,
    PreferredLayouts, ReportedMonitor, UnitKind, WindowHandle, WindowMatcher, WindowMetadata,
};

pub(crate) struct TestDome<U: UnitKind = Logical> {
    owner: TestOwner<U>,
    handle: CoreHandle<U>,
    monitors: Vec<ReportedMonitor<U>>,
    next_monitor_handle: isize,
    // local drops before runtime, so remaining spawned tasks are dropped first.
    local: tokio::task::LocalSet,
    runtime: tokio::runtime::Runtime,
    effects: Rc<RefCell<TestEffects>>,
    keymap: Rc<RefCell<RecordingKeymap>>,
    window_labels: WindowLabels,
    latest: PublishedState<U>,
    accumulated_commands: Vec<CompositorCommand>,
    pending_advance: bool,
    dirty: bool,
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
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()?;
        let local = tokio::task::LocalSet::new();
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
        let (owner, handle, initial) = runtime.block_on(local.run_until(async {
            let mut owner = TestOwner::new(
                config_path.clone(),
                layout_path.clone(),
                monitors.clone(),
                primary,
                effects.clone(),
            )
            .await?;
            let handle = owner.handle();
            let initial = owner.start().await;
            anyhow::Ok((owner, handle, initial))
        }))?;

        let keymap = owner.keymaps().clone();
        let latest = initial.state;

        Ok(Self {
            owner,
            handle,
            monitors,
            next_monitor_handle,
            local,
            runtime,
            effects,
            keymap,
            window_labels: WindowLabels::default(),
            latest,
            accumulated_commands: initial.commands,
            pending_advance: false,
            dirty: false,
            config_path,
            layout_path,
        })
    }
}

impl<U: UnitKind> TestDome<U> {
    /// Process queued operations and return all updates since the last step.
    fn do_step(&mut self) -> Vec<DomeUpdate<U>> {
        let runtime = &self.runtime;
        let local = &self.local;
        let updates = runtime.block_on(local.run_until(self.owner.step()));
        for update in &updates {
            self.accumulated_commands
                .extend(update.commands.iter().cloned());
        }
        if let Some(last) = updates.last() {
            self.latest = last.state.clone();
        }
        self.pending_advance = false;
        self.dirty = false;
        updates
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
        };
        self.handle.insert_window(
            id,
            Box::new(metadata),
            window.frame,
            window.corner_radius,
            false,
        );
        self.dirty = true;
    }

    /// Admit a window, then report native focus at the current processing time.
    /// The observation does not override an active focus-adoption guard.
    pub(crate) fn open_focused(&mut self, window: TestWindow<U>) -> WindowHandle {
        let id = self.open(window);
        self.focus(id);
        id
    }

    pub(crate) fn close(&mut self, id: WindowHandle) {
        self.handle.window_destroyed(id);
        self.dirty = true;
    }

    pub(crate) fn focus(&mut self, id: WindowHandle) {
        self.handle.window_focused(id, false);
        self.dirty = true;
    }

    pub(crate) fn now(&self) -> tokio::time::Instant {
        let _entered = self.runtime.enter();
        tokio::time::Instant::now()
    }

    pub(crate) fn advance_time(&mut self, duration: std::time::Duration) {
        if duration.is_zero() {
            return;
        }
        // Process any queued operations at the current time before advancing,
        // matching the old synchronous Hub behavior where mutations took effect
        // immediately at the time they were issued.
        if self.dirty {
            self.do_step();
        }
        if self.pending_advance {
            self.do_step();
        }
        let runtime = &self.runtime;
        let local = &self.local;
        runtime.block_on(local.run_until(self.owner.advance(duration)));
        self.pending_advance = true;
    }

    fn advance_to(&mut self, target: tokio::time::Instant) {
        let entered_at = self.now();
        target
            .checked_duration_since(entered_at)
            .expect("fixture time cannot go backwards");
        // Flush queued operations at the current time before computing the
        // remaining duration, so that mutations issued before this call take
        // effect at the pre-advance time.
        if self.dirty {
            self.do_step();
        }
        let now = self.now();
        let duration = target
            .checked_duration_since(now)
            .expect("fixture time cannot go backwards after processing queued input");
        if duration.is_zero() {
            return;
        }
        if self.pending_advance {
            self.do_step();
        }
        let runtime = &self.runtime;
        let local = &self.local;
        runtime.block_on(local.run_until(self.owner.advance(duration)));
        self.pending_advance = true;
    }

    pub(crate) fn focus_at(&mut self, id: WindowHandle, now: tokio::time::Instant) {
        self.advance_to(now);
        self.focus(id);
    }

    fn ensure_stepped(&mut self) {
        if self.dirty {
            self.do_step();
        }
    }

    pub(crate) fn column_container(&mut self, window: WindowHandle) -> ContainerId {
        self.ensure_stepped();
        Self::find_column_container(&self.latest.workspaces, window)
    }

    fn find_column_container(
        workspaces: &[crate::PublishedWorkspace<U>],
        window: WindowHandle,
    ) -> ContainerId {
        let matches: Vec<_> = workspaces
            .iter()
            .flat_map(|workspace| {
                let Some(visible) = workspace.layout.iter().find_map(|(id, entry)| match entry {
                    crate::WorkspaceEntry::Tiling {
                        visible_rectangle, ..
                    } if *id == window => Some(*visible_rectangle),
                    _ => None,
                }) else {
                    return Vec::new();
                };
                workspace
                    .containers
                    .iter()
                    .filter(|container| {
                        !container.is_tabbed
                            && visible.clip(container.visible_border_box) == Some(visible)
                    })
                    .map(|container| container.id)
                    .collect()
            })
            .collect();
        assert_eq!(
            matches.len(),
            1,
            "expected one visible column containing {window:?}"
        );
        matches[0]
    }

    pub(crate) fn tab_container(&mut self, titles: &[&str]) -> ContainerId {
        self.ensure_stepped();
        Self::find_tab_container(&self.latest.workspaces, titles)
    }

    fn find_tab_container(
        workspaces: &[crate::PublishedWorkspace<U>],
        titles: &[&str],
    ) -> ContainerId {
        let matches: Vec<_> = workspaces
            .iter()
            .flat_map(|workspace| &workspace.containers)
            .filter(|container| {
                container.is_tabbed
                    && container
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
        self.ensure_stepped();
        Self::find_tab_child(&self.latest.workspaces, container, index)
    }

    fn find_tab_child(
        workspaces: &[crate::PublishedWorkspace<U>],
        container: ContainerId,
        index: usize,
    ) -> crate::Child {
        workspaces
            .iter()
            .flat_map(|workspace| &workspace.containers)
            .find(|placement| placement.id == container)
            .and_then(|placement| placement.tabs.get(index).map(|tab| tab.child))
            .expect("clicked tab must exist in the current placement")
    }

    pub(crate) fn click_tab_index(&mut self, container: ContainerId, index: usize) {
        self.ensure_stepped();
        let child = Self::find_tab_child(&self.latest.workspaces, container, index);
        self.click_tab(container, child);
    }

    pub(crate) fn click_tab(&mut self, container: ContainerId, child: crate::Child) {
        self.handle.focus_tab(container, child);
        self.dirty = true;
    }

    pub(crate) fn set_constraint(&mut self, id: WindowHandle, observed: LimitObservation<U>) {
        self.handle.set_window_constraint(id, observed);
        self.dirty = true;
    }

    pub(crate) fn press(&mut self, mode: &str, keystroke: &str) {
        let keystroke: Keystroke = keystroke.parse().expect("the test keystroke should parse");
        self.handle.run_binding(mode.to_string(), keystroke);
        self.dirty = true;
    }

    pub(crate) fn published_keymap_modes(&self) -> Vec<String> {
        let mut modes: Vec<_> = self.keymap.borrow().bound.keys().cloned().collect();
        modes.sort();
        modes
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
        self.do_step();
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
        let runtime = &self.runtime;
        let local = &self.local;
        let handle = self.handle.clone();
        let result = runtime.block_on(local.run_until(handle.apply_layout()));
        self.do_step();
        result
    }

    pub(crate) fn apply_preferred_layouts(&mut self, layouts: PreferredLayouts) {
        self.apply_layout(&crate::core::export::render_layout(&layouts));
    }

    pub(crate) fn save_layout(&mut self) -> String {
        self.try_save_layout().expect("the test layout should save")
    }

    pub(crate) fn try_save_layout(&mut self) -> anyhow::Result<String> {
        let before = self.effects.borrow().saved_layouts.len();
        let runtime = &self.runtime;
        let local = &self.local;
        let handle = self.handle.clone();
        runtime.block_on(local.run_until(handle.save_layout()))?;
        self.do_step();
        Ok(self.effects.borrow().saved_layouts[before..]
            .last()
            .expect("save_layout should have produced a rendered layout")
            .clone())
    }

    pub(crate) fn set_title(&mut self, id: WindowHandle, title: &str) {
        self.handle.set_window_title(id, title.to_owned());
        self.dirty = true;
    }

    pub(crate) fn set_corner_radius(
        &mut self,
        id: WindowHandle,
        corner_radius: FractionalLength<Logical>,
    ) {
        self.handle.set_window_corner_radius(id, corner_radius);
        self.dirty = true;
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
        self.ensure_stepped();
        self.latest.clone()
    }

    pub(crate) fn monitor_names(&mut self) -> Vec<String> {
        if self.dirty {
            self.do_step();
        }
        self.latest
            .monitors
            .iter()
            .map(|m| m.unique_name.clone())
            .collect()
    }

    pub(crate) fn minimize(&mut self, id: WindowHandle) {
        self.handle.window_minimized(id);
        self.dirty = true;
    }

    pub(crate) fn set_fullscreen(&mut self, id: WindowHandle) {
        self.handle.set_fullscreen(id, false);
        self.dirty = true;
    }

    pub(crate) fn set_fullscreen_after_restore(&mut self, id: WindowHandle) {
        self.handle.set_fullscreen(id, true);
        self.dirty = true;
    }

    pub(crate) fn unset_fullscreen(&mut self, id: WindowHandle) {
        self.handle.unset_fullscreen(id);
        self.dirty = true;
    }

    pub(crate) fn unminimize(&mut self, id: WindowHandle) {
        self.handle.window_restored(id);
        self.dirty = true;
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
        self.do_step();
    }

    fn apply_monitors(&mut self) {
        self.apply_reported_monitors(self.monitors.clone(), MonitorHandle::new(0));
    }

    /// Process queued input and publish no earlier than `not_before`.
    ///
    /// Processing queued input may advance the paused runtime past the lower
    /// bound before the publication is observed. Timestamped input methods use
    /// [`Self::advance_to`] instead and reject that overshoot.
    pub(crate) fn publish(&mut self, not_before: tokio::time::Instant) -> DomeUpdate<U> {
        let entered_at = self.now();
        not_before
            .checked_duration_since(entered_at)
            .expect("fixture time cannot go backwards");
        if self.dirty {
            self.do_step();
        }
        let now = self.now();
        if let Some(duration) = not_before.checked_duration_since(now)
            && !duration.is_zero()
        {
            if self.pending_advance {
                self.do_step();
            }
            let runtime = &self.runtime;
            let local = &self.local;
            runtime.block_on(local.run_until(self.owner.advance(duration)));
            self.pending_advance = true;
        }
        if self.dirty || self.pending_advance {
            self.do_step();
        }
        DomeUpdate {
            state: self.latest.clone(),
            commands: std::mem::take(&mut self.accumulated_commands),
        }
    }

    pub(crate) fn run_action(&mut self, action: Action) {
        self.handle.handle_action(action);
        self.dirty = true;
    }

    pub(crate) fn launch_completion(&mut self, command: &str) -> anyhow::Result<()> {
        let runtime = &self.runtime;
        let local = &self.local;
        let result = runtime.block_on(local.run_until(self.handle.handle_action_with_completion(
            Action::Execute {
                command: command.to_owned(),
            },
        )));
        self.do_step();
        result
    }

    pub(crate) fn run_action_at(&mut self, action: Action, now: tokio::time::Instant) {
        self.advance_to(now);
        self.run_action(action);
    }

    pub(crate) fn snapshot(&mut self) -> String {
        self.do_step();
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
    corner_radius: FractionalLength<Logical>,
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

    pub(crate) fn corner_radius(mut self, corner_radius: f64) -> Self {
        self.corner_radius = FractionalLength::new(corner_radius);
        self
    }
}

pub(crate) fn window(title: &str) -> TestWindow {
    TestWindow {
        title: title.to_owned(),
        label: title.to_owned(),
        frame: PRIMARY_WORK_AREA,
        corner_radius: FractionalLength::ZERO,
    }
}

pub(crate) fn window_in<U: UnitKind>(title: &str, work_area: PixelRect<U>) -> TestWindow<U> {
    TestWindow {
        title: title.to_owned(),
        label: title.to_owned(),
        frame: work_area,
        corner_radius: FractionalLength::ZERO,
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

#[derive(Debug, Clone, Default)]
pub(crate) struct TestMetadata {
    pub(crate) title: Option<String>,
    pub(crate) process: Option<String>,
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
}
