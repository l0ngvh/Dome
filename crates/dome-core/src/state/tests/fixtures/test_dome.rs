use std::cell::RefCell;
use std::rc::Rc;

use crate::action::Action;
use crate::state::DomeState;
use crate::tests::fixtures::window_labels::WindowLabels;

use crate::config::{Config, Keystroke};
use crate::publication::DomeUpdate;
use crate::tests::fixtures::configuration::config_source;
use crate::tests::fixtures::directory::ConfigDirectory;
use crate::tests::fixtures::effects::TestEffects;
use crate::tests::fixtures::keymap::RecordingKeymap;
use crate::{
    ContainerId, LimitObservation, Logical, MonitorHandle, PixelRect, PreferredLayouts,
    ReportedMonitor, UnitKind, WindowHandle, WindowMatcher, WindowMetadata,
};

pub(crate) struct TestDome<U: UnitKind = Logical> {
    core: Rc<RefCell<DomeState<U>>>,
    monitors: Vec<ReportedMonitor<U>>,
    next_monitor_handle: isize,
    // local drops before runtime, so spawned tasks complete first.
    local: tokio::task::LocalSet,
    runtime: tokio::runtime::Runtime,
    directory: ConfigDirectory,
    effects: Rc<RefCell<TestEffects>>,
    keymap: Rc<RefCell<RecordingKeymap>>,
    window_labels: WindowLabels,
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
        crate::tests::fixtures::logging::initialize();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .unwrap();
        let local = tokio::task::LocalSet::new();
        let keymap = Rc::new(RefCell::new(RecordingKeymap::default()));
        let effects = Rc::new(RefCell::new(TestEffects::default()));
        let crate::tests::fixtures::configuration::Configuration {
            directory,
            runtime: lua,
            config: loaded,
            layouts,
        } = runtime.block_on(local.run_until(
            crate::tests::fixtures::configuration::Configuration::<U>::new(config, layout),
        ));
        let primary = ReportedMonitor {
            handle: MonitorHandle::new(0),
            device_name: "primary".to_owned(),
            bounds: work_area.to_dimension(),
            work_area,
            scale: Some(1.0),
            cg_display_id: None,
            gdi_device: None,
        };
        let mut lua_runtime = lua;
        lua_runtime.set_platform_operations(
            crate::tests::fixtures::effects::TestEffects::platform_operations(effects.clone()),
        );
        let core = runtime
            .block_on(local.run_until(DomeState::new(
                lua_runtime,
                loaded,
                vec![primary.clone()],
                MonitorHandle::new(0),
                layouts,
                Box::new(keymap.clone()),
            )))
            .unwrap();
        let monitors = vec![primary];
        Self {
            core,
            monitors,
            next_monitor_handle: 1,
            local,
            runtime,
            directory,
            effects,
            keymap,
            window_labels: WindowLabels::default(),
        }
    }
}

impl<U: UnitKind> TestDome<U> {
    pub(crate) fn open(&mut self, window: TestWindow<U>) -> WindowHandle {
        let id = self.window_labels.insert(&window.label);
        let metadata = TestMetadata {
            title: Some(window.title),
            process: None,
        };
        assert!(
            self.core.borrow_mut().insert_window(
                id,
                Box::new(metadata),
                window.frame,
                crate::FractionalLength::ZERO,
            ),
            "no ignore rule matches a test window"
        );
        id
    }

    /// Admit a window, then report native focus at the current processing time.
    /// The observation does not override an active focus-adoption guard.
    pub(crate) fn open_focused(&mut self, window: TestWindow<U>) -> WindowHandle {
        let id = self.open(window);
        self.focus(id);
        id
    }

    pub(crate) fn close(&mut self, id: WindowHandle) {
        self.core.borrow_mut().window_destroyed(id);
    }

    pub(crate) fn focus(&mut self, id: WindowHandle) {
        self.core.borrow_mut().window_focused(id, self.now());
    }

    pub(crate) fn now(&self) -> std::time::Instant {
        let _entered = self.runtime.enter();
        tokio::time::Instant::now().into_std()
    }

    pub(crate) fn advance_time(&mut self, duration: std::time::Duration) {
        self.runtime
            .block_on(async { tokio::time::advance(duration).await });
    }

    fn advance_to(&mut self, now: std::time::Instant) {
        let duration = now
            .checked_duration_since(self.now())
            .expect("fixture time cannot go backwards");
        if !duration.is_zero() {
            self.advance_time(duration);
        }
    }

    pub(crate) fn focus_at(&mut self, id: WindowHandle, now: std::time::Instant) {
        self.advance_to(now);
        self.focus(id);
    }

    pub(crate) fn column_container(&self, window: WindowHandle) -> ContainerId {
        let placements = self.core.borrow().hub.get_visible_placements();
        let matches: Vec<_> = placements
            .monitors
            .iter()
            .flat_map(|monitor| {
                let crate::core::MonitorLayout::Normal {
                    tiling_windows,
                    containers,
                    ..
                } = &monitor.layout
                else {
                    return Vec::new();
                };
                let Some(window) = tiling_windows
                    .iter()
                    .find(|placement| placement.id == window)
                else {
                    return Vec::new();
                };
                containers
                    .iter()
                    .filter(|container| {
                        !container.is_tabbed
                            && window
                                .visible_content_box
                                .clip(container.visible_border_box)
                                == Some(window.visible_content_box)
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

    pub(crate) fn tab_container(&self, titles: &[&str]) -> ContainerId {
        let matches: Vec<_> = self
            .core
            .borrow()
            .hub
            .get_visible_placements()
            .monitors
            .into_iter()
            .flat_map(|monitor| match monitor.layout {
                crate::core::MonitorLayout::Normal { containers, .. } => containers,
                crate::core::MonitorLayout::Fullscreen(_) => Vec::new(),
            })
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

    pub(crate) fn tab_child(&self, container: ContainerId, index: usize) -> crate::Child {
        self.core
            .borrow()
            .hub
            .get_visible_placements()
            .monitors
            .into_iter()
            .flat_map(|monitor| match monitor.layout {
                crate::core::MonitorLayout::Normal { containers, .. } => containers,
                crate::core::MonitorLayout::Fullscreen(_) => Vec::new(),
            })
            .find(|placement| placement.id == container)
            .and_then(|placement| placement.tabs.get(index).map(|tab| tab.child))
            .expect("clicked tab must exist in the current placement")
    }

    pub(crate) fn click_tab_index(&mut self, container: ContainerId, index: usize) {
        self.click_tab(container, self.tab_child(container, index));
    }

    pub(crate) fn click_tab(&mut self, container: ContainerId, child: crate::Child) {
        self.core
            .borrow_mut()
            .focus_tab(container, child, self.now());
    }

    pub(crate) fn set_constraint(&mut self, id: WindowHandle, observed: LimitObservation<U>) {
        self.core.borrow_mut().set_window_constraint(id, observed);
    }

    pub(crate) fn press(&mut self, mode: &str, keystroke: &str) {
        let keystroke: Keystroke = keystroke.parse().expect("the test keystroke should parse");
        let invocation = self.core.borrow().run_binding(mode, &keystroke);
        if let Err(error) = self.runtime.block_on(self.local.run_until(invocation)) {
            tracing::warn!(%error, "Binding failed");
        }
    }

    pub(crate) fn published_keymap_modes(&self) -> Vec<String> {
        let mut modes: Vec<_> = self.keymap.borrow().bound.keys().cloned().collect();
        modes.sort();
        modes
    }

    pub(crate) fn published_keymaps(&self) -> Vec<String> {
        self.keymap.borrow().published()
    }

    pub(crate) fn reload(&mut self, config: &str) -> Option<Box<Config>> {
        let path = self.directory.write("config.lua", &config_source(config));
        let source = std::fs::read_to_string(path).map_err(Into::into);
        self.effects
            .borrow_mut()
            .file_sources
            .push_back(Box::pin(async { source }));
        let reloading = self.core.borrow().reload();
        self.runtime
            .block_on(self.local.run_until(reloading))
            .ok()?;
        Some(Box::new(self.core.borrow().config.clone()))
    }

    pub(crate) fn apply_layout(&mut self, layout: &str) {
        let path = self.directory.write("layout.lua", layout);
        let layouts = PreferredLayouts::from_lua(path.to_str().expect("UTF-8 path"), layout)
            .expect("the test layout should load");
        self.core.borrow_mut().apply_preferred_layouts(layouts);
    }

    pub(crate) fn apply_preferred_layouts(&mut self, layouts: PreferredLayouts) {
        self.core.borrow_mut().apply_preferred_layouts(layouts);
    }

    pub(crate) fn capture_live_layouts(&self) -> PreferredLayouts {
        self.core.borrow().capture_live_layouts()
    }

    pub(crate) fn save_layout(&mut self) -> String {
        let path = self.directory.path("layout.lua");
        self.core
            .borrow()
            .capture_live_layouts()
            .save(&path)
            .expect("the layout should save");
        std::fs::read_to_string(&path).expect("the saved layout should read")
    }

    pub(crate) fn layout_backup(&self) -> String {
        std::fs::read_to_string(self.directory.path("layout.lua.bak"))
            .expect("save_layout should have copied the previous layout.lua")
    }

    pub(crate) fn set_title(&mut self, id: WindowHandle, title: &str) {
        self.core
            .borrow_mut()
            .set_window_title(id, title.to_owned());
    }

    pub(crate) fn monitor_names(&self) -> Vec<String> {
        self.core.borrow().monitor_names()
    }

    pub(crate) fn minimize(&mut self, id: WindowHandle) {
        self.core.borrow_mut().window_minimized(id);
    }

    pub(crate) fn set_fullscreen(&mut self, id: WindowHandle) {
        self.core.borrow_mut().set_fullscreen(id);
    }

    pub(crate) fn unset_fullscreen(&mut self, id: WindowHandle) {
        self.core.borrow_mut().unset_fullscreen(id);
    }

    pub(crate) fn unminimize(&mut self, id: WindowHandle) {
        self.core.borrow_mut().window_restored(id);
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

    fn apply_monitors(&mut self) {
        let primary = MonitorHandle::new(0);
        self.core
            .borrow_mut()
            .apply_monitors(self.monitors.clone(), primary);
        let evaluation = self.core.borrow().evaluate_reserved_areas();
        let reserved_areas = self.runtime.block_on(self.local.run_until(evaluation));
        assert!(self.core.borrow_mut().apply_reserved_areas(reserved_areas));
    }

    pub(crate) fn publish(&mut self, now: std::time::Instant) -> DomeUpdate<U> {
        self.advance_to(now);
        self.core.borrow_mut().take_update()
    }

    pub(crate) fn run_action(&mut self, action: Action) {
        self.core
            .borrow_mut()
            .handle_action(&action, self.now())
            .unwrap();
    }

    pub(crate) fn run_action_at(&mut self, action: Action, now: std::time::Instant) {
        self.advance_to(now);
        self.run_action(action);
    }

    pub(crate) fn snapshot(&mut self) -> String {
        let effects = std::mem::take(&mut *self.effects.borrow_mut());
        let modes = std::mem::take(&mut self.keymap.borrow_mut().switched);
        let update = self.core.borrow_mut().take_update();
        crate::tests::fixtures::snapshot::render(
            &self.core.borrow().hub.get_visible_placements(),
            &update,
            &effects.executed,
            effects.exited,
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
