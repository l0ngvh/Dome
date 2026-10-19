use std::collections::{HashMap, HashSet};

use dome_core::{
    ContainerId, FractionalLength, Logical, MonitorHandle, PixelRect, PublishedState, WindowHandle,
};

pub(in crate::platform) struct OverlayScene<U> {
    logical: Option<PublishedState<U>>,
    native: HashMap<WindowHandle, NativeAppearance<U>>,
    pending_redraw: HashSet<MonitorHandle>,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::platform) struct NativeAppearance<U> {
    pub actual_frame: PixelRect<U>,
    pub corner_radius: FractionalLength<Logical>,
    pub native_focused: bool,
    pub representation: NativeRepresentation<U>,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::platform) enum NativeRepresentation<U> {
    RealWindow,
    Hidden,
    #[cfg(target_os = "macos")]
    Mirror {
        rectangle: PixelRect<Logical>,
        source: PixelRect<Logical>,
        // Full placement size in the same coordinate basis as the source crop.
        source_size: dome_core::Size<Logical>,
        scale: f64,
        floating: bool,
    },
    #[cfg(target_os = "windows")]
    Thumbnail {
        rectangle: PixelRect<dome_core::Physical>,
        source: PixelRect<dome_core::Physical>,
    },
    #[doc(hidden)]
    _Phantom(std::marker::PhantomData<U>),
}

pub(in crate::platform) enum NativeAppearanceUpdate<U> {
    Registered {
        window: WindowHandle,
        appearance: NativeAppearance<U>,
    },
    Changed {
        window: WindowHandle,
        appearance: NativeAppearance<U>,
    },
    Retired(WindowHandle),
}

impl<U: Clone + PartialEq> OverlayScene<U> {
    pub fn new() -> Self {
        Self {
            logical: None,
            native: HashMap::new(),
            pending_redraw: HashSet::new(),
        }
    }

    pub fn logical(&self) -> Option<&PublishedState<U>> {
        self.logical.as_ref()
    }

    pub fn native_appearance(&self, window: &WindowHandle) -> Option<&NativeAppearance<U>> {
        self.native.get(window)
    }

    pub fn native_iter(&self) -> impl Iterator<Item = (&WindowHandle, &NativeAppearance<U>)> {
        self.native.iter()
    }

    pub fn take_pending_redraws(&mut self) -> HashSet<MonitorHandle> {
        std::mem::take(&mut self.pending_redraw)
    }

    pub fn replace_logical_state(&mut self, state: PublishedState<U>) {
        let unchanged = self.logical.as_ref().is_some_and(|previous| {
            let next = &state;
            previous.appearance.theme == next.appearance.theme
                && previous.appearance.font == next.appearance.font
                && previous.monitors == next.monitors
                && previous.workspaces == next.workspaces
                && previous.selected_window == next.selected_window
                && previous.focused_monitor == next.focused_monitor
                && previous.focused_workspace == next.focused_workspace
                && previous.windows.len() == next.windows.len()
                && previous.windows.iter().all(|(id, window)| {
                    next.windows.get(id).is_some_and(|next| {
                        window.minimized == next.minimized
                            && window.workspace == next.workspace
                            && window.urgent == next.urgent
                    })
                })
        });
        if unchanged {
            self.logical = Some(state);
            return;
        }
        for monitor in &state.monitors {
            self.pending_redraw.insert(monitor.handle);
        }
        if let Some(previous) = &self.logical {
            for monitor in &previous.monitors {
                self.pending_redraw.insert(monitor.handle);
            }
        }
        self.logical = Some(state);
    }

    pub fn update_native_appearance(&mut self, update: NativeAppearanceUpdate<U>) {
        match update {
            NativeAppearanceUpdate::Registered {
                window,
                appearance: presentation,
            } => {
                let changed = self.native.get(&window) != Some(&presentation);
                self.native.insert(window, presentation);
                if changed {
                    self.invalidate_monitors_for_window(&window);
                }
            }
            NativeAppearanceUpdate::Changed {
                window,
                appearance: presentation,
            } => {
                use std::collections::hash_map::Entry;
                if let Entry::Occupied(mut entry) = self.native.entry(window)
                    && entry.get() != &presentation
                {
                    entry.insert(presentation);
                    self.invalidate_monitors_for_window(&window);
                }
            }
            NativeAppearanceUpdate::Retired(window) => {
                self.native.remove(&window);
                self.invalidate_monitors_for_window(&window);
            }
        }
    }

    #[cfg(any(target_os = "macos", test))]
    pub fn request_redraw(&mut self, monitor: MonitorHandle) {
        self.pending_redraw.insert(monitor);
    }

    pub fn is_container_covered_by_fullscreen(&self, container: ContainerId) -> bool {
        let Some(state) = &self.logical else {
            return false;
        };
        state
            .workspaces
            .iter()
            .any(|ws| ws.fullscreen.is_some() && ws.containers.iter().any(|c| c.id == container))
    }

    fn invalidate_monitors_for_window(&mut self, window: &WindowHandle) {
        let Some(state) = &self.logical else { return };
        if let Some(published_window) = state.windows.get(window) {
            if let Some(workspace_id) = published_window.workspace {
                for monitor in &state.monitors {
                    if monitor.active_workspace == workspace_id {
                        self.pending_redraw.insert(monitor.handle);
                    }
                }
            }
        } else {
            for monitor in &state.monitors {
                self.pending_redraw.insert(monitor.handle);
            }
        }
    }
}

pub(in crate::platform) fn receive_updates<S: futures::Stream + Unpin>(
    updates: &mut S,
    waker: &std::task::Waker,
) -> Vec<S::Item> {
    let mut context = std::task::Context::from_waker(waker);
    let mut received = Vec::new();
    while let std::task::Poll::Ready(Some(update)) =
        std::pin::Pin::new(&mut *updates).poll_next(&mut context)
    {
        received.push(update);
    }
    received
}

#[cfg(any(target_os = "windows", test))]
pub(in crate::platform) fn receive_prefix<T>(
    receiver: &mut tokio::sync::mpsc::UnboundedReceiver<T>,
    waker: &std::task::Waker,
) -> Vec<T> {
    let count = receiver.len().max(1);
    let mut context = std::task::Context::from_waker(waker);
    let mut received = Vec::new();
    for _ in 0..count {
        match receiver.poll_recv(&mut context) {
            std::task::Poll::Ready(Some(update)) => received.push(update),
            _ => return received,
        }
    }
    waker.wake_by_ref();
    received
}

#[cfg(test)]
pub(in crate::platform) mod tests {
    use super::*;

    fn zero_rect() -> PixelRect<Logical> {
        PixelRect::new(0, 0, 0, 0)
    }

    fn test_presentation() -> NativeAppearance<Logical> {
        NativeAppearance {
            actual_frame: zero_rect(),
            corner_radius: FractionalLength::ZERO,
            native_focused: false,
            representation: NativeRepresentation::RealWindow,
        }
    }

    #[test]
    fn receive_native_registered_creates_entry() {
        let mut scene = OverlayScene::<Logical>::new();
        let window = WindowHandle::new(1);
        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window,
            appearance: test_presentation(),
        });
        assert!(scene.native_appearance(&window).is_some());
    }

    #[test]
    fn receive_native_retired_removes_entry() {
        let mut scene = OverlayScene::<Logical>::new();
        let window = WindowHandle::new(1);
        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window,
            appearance: test_presentation(),
        });
        scene.update_native_appearance(NativeAppearanceUpdate::Retired(window));
        assert!(scene.native_appearance(&window).is_none());
    }

    #[test]
    fn changed_without_prior_registration_is_ignored() {
        let mut scene = OverlayScene::<Logical>::new();
        let window = WindowHandle::new(1);
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window,
            appearance: test_presentation(),
        });
        assert!(scene.native_appearance(&window).is_none());
    }

    #[test]
    fn take_pending_redraws_clears_state() {
        let mut scene = OverlayScene::<Logical>::new();
        scene.request_redraw(MonitorHandle::new(1));
        let first = scene.take_pending_redraws();
        assert!(first.contains(&MonitorHandle::new(1)));
        let second = scene.take_pending_redraws();
        assert!(second.is_empty());
    }

    pub(in crate::platform) fn published_tabbed_state()
    -> (dome_core::PublishedState<Logical>, ContainerId) {
        use crate::platform::keymap::{KeymapPublisher, KeymapView};
        use dome_core::{Dome, FractionalLength, ReportedMonitor, action::Action};

        fn platform_operations() -> dome_core::PlatformOperations {
            dome_core::PlatformOperations {
                read_file: Box::new(|path| {
                    Box::pin(async move {
                        if path.ends_with(".lua") {
                            Ok("return {}".to_owned())
                        } else {
                            Err(std::io::Error::from(std::io::ErrorKind::NotFound).into())
                        }
                    })
                }),
                save_layout: Box::new(|_, _| panic!("not used in scene tests")),
                execute: Box::new(|_, _| panic!("not used in scene tests")),
                launch_completion: Box::new(|_, _| panic!("not used in scene tests")),
                set_log_level: Box::new(|_| {}),
                sync_login_item: Box::new(|_| {}),
                exit: Box::new(|| panic!("not used in scene tests")),
            }
        }

        #[derive(Debug, Clone)]
        struct TestMetadata(String);
        impl std::fmt::Display for TestMetadata {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(formatter, "{}", self.0)
            }
        }
        impl dome_core::WindowMetadata for TestMetadata {
            fn app_name(&self) -> Option<String> {
                None
            }
            fn title(&self) -> Option<&str> {
                Some(&self.0)
            }
            fn set_title(&mut self, title: String) {
                self.0 = title;
            }
            fn clone_box(&self) -> Box<dyn dome_core::WindowMetadata> {
                Box::new(self.clone())
            }
            fn matches_window_matcher(&self, _: &dome_core::WindowMatcher) -> bool {
                false
            }
            fn to_window_matcher(&self) -> dome_core::WindowMatcher {
                dome_core::WindowMatcher::default()
            }
        }
        use futures::StreamExt;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(tokio::task::LocalSet::new().run_until(async {
            let (sender, _receiver) = std::sync::mpsc::channel();
            let (mut core, handle) = Dome::<Logical>::new(
                "scene-test.lua".to_owned(),
                "unused.json".to_owned(),
                vec![ReportedMonitor::<Logical> {
                    handle: MonitorHandle::new(1),
                    device_name: "screen".to_string(),
                    bounds: dome_core::PixelRect::<Logical>::new(0, 0, 1200, 800).to_dimension(),
                    work_area: dome_core::PixelRect::<Logical>::new(0, 20, 1200, 780),
                    scale: Some(1.0),
                    cg_display_id: None,
                    gdi_device: None,
                }],
                MonitorHandle::new(1),
                platform_operations(),
                Box::new(KeymapPublisher::new(KeymapView::new(), sender)),
            )
            .await
            .unwrap();
            let mut updates = core.subscribe();
            for id in 1..=3 {
                handle.insert_window(
                    WindowHandle::new(id),
                    Box::new(TestMetadata(format!("window-{id}"))),
                    PixelRect::new(0, 0, 300, 200),
                    FractionalLength::ZERO,
                    false,
                );
            }
            handle.window_focused(WindowHandle::new(3), false);
            handle.handle_action(Action::Toggle {
                target: dome_core::action::ToggleTarget::Layout,
            });
            let running = core.run();
            tokio::pin!(running);
            let state = loop {
                tokio::select! {
                    () = &mut running => panic!("Core stopped before scene publication"),
                    update = updates.next() => {
                        let state = update.expect("scene publication").state;
                        if state.workspaces.iter().any(|workspace| workspace.containers.iter().any(|container| container.is_tabbed)) {
                            break state;
                        }
                    }
                }
            };
            handle.request_stop();
            running.await;
            let container_id = state.workspaces[0]
                .containers
                .iter()
                .find(|c| c.is_tabbed)
                .expect("tabbed container")
                .id;
            (state, container_id)
        }))
    }

    #[test]
    fn container_not_covered_without_fullscreen() {
        let (state, container_id) = published_tabbed_state();
        assert!(state.workspaces[0].fullscreen.is_none());
        let mut scene = OverlayScene::<Logical>::new();
        scene.replace_logical_state(state);
        assert!(!scene.is_container_covered_by_fullscreen(container_id));
    }

    #[test]
    fn container_covered_when_workspace_has_fullscreen() {
        let (mut state, container_id) = published_tabbed_state();
        state.workspaces[0].fullscreen = Some(WindowHandle::new(99));
        let mut scene = OverlayScene::<Logical>::new();
        scene.replace_logical_state(state);
        assert!(scene.is_container_covered_by_fullscreen(container_id));
    }

    #[test]
    fn no_logical_state_means_not_covered() {
        let (_, container_id) = published_tabbed_state();
        let scene = OverlayScene::<Logical>::new();
        assert!(!scene.is_container_covered_by_fullscreen(container_id));
    }
    #[test]
    fn identical_publications_preserve_pending_redraw_without_creating_more() {
        let (state, _) = published_tabbed_state();
        let monitor = state.monitors[0].handle;
        let mut scene = OverlayScene::new();
        scene.replace_logical_state(state.clone());
        scene.take_pending_redraws();
        scene.replace_logical_state(state.clone());
        assert!(scene.take_pending_redraws().is_empty());
        scene.request_redraw(monitor);
        scene.replace_logical_state(state);
        assert_eq!(scene.take_pending_redraws(), HashSet::from([monitor]));
    }

    #[test]
    fn urgency_changes_redraw_without_clearing_the_published_flag() {
        let (mut state, _) = published_tabbed_state();
        let window = *state.windows.keys().next().unwrap();
        let monitors = state
            .monitors
            .iter()
            .map(|monitor| monitor.handle)
            .collect();
        let mut scene = OverlayScene::new();
        state.windows.get_mut(&window).unwrap().urgent = false;
        scene.replace_logical_state(state.clone());
        scene.take_pending_redraws();
        for urgent in [true, false] {
            state.windows.get_mut(&window).unwrap().urgent = urgent;
            scene.replace_logical_state(state.clone());
            assert_eq!(scene.take_pending_redraws(), monitors);
            assert_eq!(scene.logical().unwrap().windows[&window].urgent, urgent);
            scene.replace_logical_state(state.clone());
            assert!(scene.take_pending_redraws().is_empty());
            assert_eq!(scene.logical().unwrap().windows[&window].urgent, urgent);
        }
    }

    #[test]
    fn publication_intake_stops_at_the_stream_pending_boundary() {
        use std::task::Poll;
        let mut polls = 0;
        let mut updates = futures::stream::poll_fn(move |context| {
            polls += 1;
            match polls {
                1 => Poll::Ready(Some(1)),
                2 => Poll::Ready(Some(2)),
                3 => {
                    context.waker().wake_by_ref();
                    Poll::Pending
                }
                4 => Poll::Ready(Some(3)),
                _ => Poll::Ready(None),
            }
        });
        let waker = futures::task::noop_waker();
        assert_eq!(receive_updates(&mut updates, &waker), [1, 2]);
        assert_eq!(receive_updates(&mut updates, &waker), [3]);
        assert!(receive_updates(&mut updates, &waker).is_empty());
    }

    #[test]
    fn native_mailbox_wakes_without_a_frame_and_receives_a_finite_prefix() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        struct WakeCount(AtomicUsize);
        impl std::task::Wake for WakeCount {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let counter = Arc::new(WakeCount(AtomicUsize::new(0)));
        let waker = std::task::Waker::from(counter.clone());
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        assert!(receive_prefix(&mut receiver, &waker).is_empty());
        sender.send(1).unwrap();
        sender.send(2).unwrap();
        assert!(counter.0.load(Ordering::SeqCst) > 0);
        let before_prefix = counter.0.load(Ordering::SeqCst);
        let first = receive_prefix(&mut receiver, &waker);
        assert_eq!(first, [1, 2]);
        assert!(counter.0.load(Ordering::SeqCst) > before_prefix);

        assert!(receive_prefix(&mut receiver, &waker).is_empty());
        let before_send = counter.0.load(Ordering::SeqCst);
        sender.send(3).unwrap();
        assert!(counter.0.load(Ordering::SeqCst) > before_send);
        assert_eq!(receive_prefix(&mut receiver, &waker), [3]);
    }
}
