use std::rc::Rc;
use std::time::{Duration, Instant};

use dome_core::{
    DisplayMode, DomeUpdate, FractionalCoordinate, FractionalLength, Logical, ManagedWindow,
    MonitorHandle, PixelRect, PublishedState, ReportedMonitor, WindowHandle, WorkspaceEntry,
};
use futures::StreamExt;

use super::{
    AREA, CompositorConsumer, INITIAL, PROCESS_ID, configured_core, native_window_server,
    observed_window, primary_monitor,
};
use crate::action::{Action, FocusTarget, ToggleTarget};
use crate::platform::macos::appkit::{DesktopShellCommand, SimulatedNativeServices};
use crate::platform::macos::dome::compositor::tests::CoreCompositor;
use crate::platform::macos::overlays::scene::overlay_placements;
use crate::platform::macos::overlays::{OverlayPlacements, WindowLevel};
use crate::platform::macos::window_server::{
    AppObservation, NativeFullscreenObservation, NativeWindowServer, SimulatedWindowServer,
    WindowNotification, WindowObservation,
};
use crate::platform::overlay_scene::{NativeRepresentation, OverlayScene};

fn window_id() -> WindowHandle {
    WindowHandle::new(41)
}
fn second_window() -> WindowHandle {
    WindowHandle::new(42)
}

fn secondary_monitor(height: u32) -> ReportedMonitor<Logical> {
    ReportedMonitor {
        handle: MonitorHandle::new(20),
        device_name: "Secondary".into(),
        bounds: PixelRect::new(1200, 0, 1200, height).to_dimension(),
        work_area: PixelRect::new(1200, 20, 1200, height - 20),
        scale: Some(2.0),
        cg_display_id: Some(20),
        gdi_device: None,
    }
}

fn inventory(window: WindowObservation) -> AppObservation {
    AppObservation::new(
        PROCESS_ID,
        vec![window.clone()],
        [(window.id, window.clone())].into(),
        [window.id].into(),
        Instant::now(),
    )
}

fn focus(id: WindowHandle) -> WindowNotification {
    WindowNotification::Focus {
        id,
        minimized: false,
        trace: dome_core::core_handle::FocusTrace::new("presentation_test", None),
    }
}

fn workspace(name: &str) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: None,
        },
    }
}

fn set_tiled_geometry(
    state: &mut PublishedState<Logical>,
    rectangle: PixelRect<Logical>,
    visible_rectangle: PixelRect<Logical>,
) {
    let entry = state
        .workspaces
        .iter_mut()
        .flat_map(|workspace| &mut workspace.layout)
        .find(|(id, _)| *id == window_id())
        .unwrap();
    entry.1 = WorkspaceEntry::Tiling {
        rectangle,
        visible_rectangle,
        is_highlighted: true,
        spawn_direction: None,
        corner_radius: FractionalLength::new(16.0),
    };
    state.windows.get_mut(&window_id()).unwrap().display_mode = DisplayMode::Tiling;
}

async fn presentation_consumer(
    monitors: Vec<ReportedMonitor<Logical>>,
    include_second: bool,
) -> (
    CompositorConsumer,
    SimulatedWindowServer,
    PublishedState<Logical>,
    OverlayScene<Logical>,
) {
    let windows = SimulatedWindowServer::new(&[(window_id(), INITIAL), (second_window(), INITIAL)]);
    let (server, mut notifications) =
        native_window_server(&windows, SimulatedNativeServices::new());
    let mut consumer = CompositorConsumer::new(server.clone(), monitors).await;
    server.state.borrow_mut().apps.insert(PROCESS_ID, true);
    let observation = observed_window(window_id(), INITIAL);
    server.acquire_window(observation.clone(), Rc::new(windows.clone()));
    consumer
        .compositor
        .notification(notifications.try_recv().unwrap(), Instant::now());
    let mut state = consumer.initial_state.clone();
    let workspace = state
        .workspaces
        .iter_mut()
        .find(|workspace| workspace.id == state.focused_workspace)
        .unwrap();
    workspace.members = vec![window_id()];
    workspace.selected_window = Some(window_id());
    workspace.layout = vec![(
        window_id(),
        WorkspaceEntry::Tiling {
            rectangle: AREA,
            visible_rectangle: AREA,
            is_highlighted: true,
            spawn_direction: None,
            corner_radius: FractionalLength::new(16.0),
        },
    )];
    state.windows.insert(
        window_id(),
        ManagedWindow {
            metadata: Box::new(observation.metadata),
            workspace: Some(workspace.id),
            display_mode: DisplayMode::Tiling,
            minimized: false,
            urgent: false,
        },
    );
    if include_second {
        let observation = observed_window(second_window(), INITIAL);
        server.acquire_window(observation.clone(), Rc::new(windows.clone()));
        consumer
            .compositor
            .notification(notifications.try_recv().unwrap(), Instant::now());
        workspace.members.push(second_window());
        workspace.layout.push((
            second_window(),
            WorkspaceEntry::Tiling {
                rectangle: AREA,
                visible_rectangle: AREA,
                is_highlighted: false,
                spawn_direction: None,
                corner_radius: FractionalLength::new(16.0),
            },
        ));
        state.windows.insert(
            second_window(),
            ManagedWindow {
                metadata: Box::new(observation.metadata),
                workspace: Some(workspace.id),
                display_mode: DisplayMode::Tiling,
                minimized: false,
                urgent: false,
            },
        );
    }
    state.selected_window = Some(window_id());
    consumer
        .updates
        .unbounded_send(DomeUpdate {
            state: state.clone(),
            commands: vec![],
        })
        .unwrap();
    consumer.compositor.clock();
    let mut scene = OverlayScene::new();
    scene.replace_logical_state(state.clone());
    drawing(&mut consumer, &mut scene);
    (consumer, windows, state, scene)
}

fn drawing(
    consumer: &mut CompositorConsumer,
    scene: &mut OverlayScene<Logical>,
) -> OverlayPlacements {
    while let Ok(command) = consumer.presentations.try_recv() {
        if let DesktopShellCommand::NativePresentation(update) = command {
            scene.update_native_appearance(update);
        }
    }
    overlay_placements(scene.logical().unwrap(), scene)
}

fn assert_tiled_mirror(
    drawing: &OverlayPlacements,
    rectangle: PixelRect<Logical>,
    visible: PixelRect<Logical>,
) {
    let mirror = &drawing.mirrors[&window_id()];
    assert_eq!(mirror.source_size, rectangle.size());
    assert!(matches!(mirror.level, WindowLevel::Bottom));
    assert_eq!(
        mirror.source,
        PixelRect::new(
            visible.x().value() - rectangle.x().value(),
            visible.y().value() - rectangle.y().value(),
            visible.width().value(),
            visible.height().value()
        )
        .to_dimension()
    );
    assert_eq!(mirror.cocoa_frame.origin.x, f64::from(visible.x().value()));
    assert_eq!(
        mirror.cocoa_frame.origin.y,
        800.0 - f64::from(visible.bottom().value())
    );
    assert_eq!(
        mirror.cocoa_frame.size.width,
        f64::from(visible.width().value())
    );
    assert_eq!(
        mirror.cocoa_frame.size.height,
        f64::from(visible.height().value())
    );
    assert_eq!(mirror.border.as_ref().unwrap().id, window_id());
    assert!(
        !drawing
            .borders
            .iter()
            .any(|border| border.id == window_id())
    );
}

#[tokio::test(flavor = "current_thread")]
async fn native_focus_alone_parks_and_shows_a_logically_selected_float_on_the_next_tick() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, mut state, mut scene) =
                presentation_consumer(vec![primary_monitor()], true).await;
            state.windows.get_mut(&window_id()).unwrap().display_mode = DisplayMode::Float;
            state
                .workspaces
                .iter_mut()
                .find(|workspace| workspace.members.contains(&window_id()))
                .unwrap()
                .layout = vec![(
                window_id(),
                WorkspaceEntry::Float {
                    is_highlighted: true,
                    corner_radius: FractionalLength::new(16.0),
                },
            )];
            consumer.compositor.update_native_focus(Some(window_id()));
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state: state.clone(),
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            scene.replace_logical_state(state);
            assert!(
                !drawing(&mut consumer, &mut scene)
                    .mirrors
                    .contains_key(&window_id())
            );
            let displayed = windows.frame(window_id());
            consumer
                .compositor
                .update_native_focus(Some(second_window()));
            consumer.compositor.clock();
            let projected = drawing(&mut consumer, &mut scene);
            assert_eq!(
                projected.mirrors[&window_id()].source,
                PixelRect::new(0, 0, displayed.width().value(), displayed.height().value())
                    .to_dimension()
            );
            assert!(matches!(
                projected.mirrors[&window_id()].level,
                WindowLevel::Floating
            ));
            assert!(
                !scene
                    .native_appearance(&window_id())
                    .unwrap()
                    .native_focused
            );
            assert_ne!(windows.frame(window_id()), displayed);
            assert_eq!(windows.frame(window_id()).size(), displayed.size());
            assert_eq!(scene.logical().unwrap().selected_window, Some(window_id()));
            consumer.compositor.update_native_focus(Some(window_id()));
            consumer.compositor.clock();
            assert!(
                !drawing(&mut consumer, &mut scene)
                    .mirrors
                    .contains_key(&window_id())
            );
            assert_eq!(windows.frame(window_id()), displayed);
            assert!(
                scene
                    .native_appearance(&window_id())
                    .unwrap()
                    .native_focused
            );
            assert_eq!(scene.logical().unwrap().selected_window, Some(window_id()));
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn tiled_mirror_crops_top_and_left_while_parking_the_full_native_window() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, mut state, mut scene) =
                presentation_consumer(vec![primary_monitor()], false).await;
            let rectangle = PixelRect::new(-100, -80, 500, 400);
            let visible = PixelRect::new(0, 20, 400, 300);
            set_tiled_geometry(&mut state, rectangle, visible);
            consumer.compositor.update_native_focus(None);
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state: state.clone(),
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            scene.replace_logical_state(state.clone());
            let projected = drawing(&mut consumer, &mut scene);
            assert_tiled_mirror(&projected, rectangle, visible);
            assert_eq!(projected.mirrors[&window_id()].scale, 2.0);
            assert_eq!(
                windows.frame(window_id()),
                PixelRect::new(1199, 799, 500, 400)
            );
            state.windows.get_mut(&window_id()).unwrap().display_mode = DisplayMode::Float;
            state
                .workspaces
                .iter_mut()
                .find(|workspace| workspace.members.contains(&window_id()))
                .unwrap()
                .layout = vec![(
                window_id(),
                WorkspaceEntry::Float {
                    is_highlighted: true,
                    corner_radius: FractionalLength::new(16.0),
                },
            )];
            consumer.compositor.update_native_focus(Some(window_id()));
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state: state.clone(),
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            scene.replace_logical_state(state);
            assert!(
                !drawing(&mut consumer, &mut scene)
                    .mirrors
                    .contains_key(&window_id())
            );
            assert_eq!(windows.frame(window_id()), rectangle);
            consumer.compositor.update_native_focus(None);
            consumer.compositor.clock();
            let projected = drawing(&mut consumer, &mut scene);
            let mirror = &projected.mirrors[&window_id()];
            assert!(matches!(mirror.level, WindowLevel::Floating));
            assert_eq!(mirror.source, PixelRect::new(0, 0, 500, 400).to_dimension());
            assert_eq!(mirror.source_size, rectangle.size());
            assert_eq!(mirror.cocoa_frame.size.width, 500.0);
            assert_eq!(mirror.cocoa_frame.size.height, 400.0);
            assert_eq!(windows.frame(window_id()).size(), rectangle.size());
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn tiled_mirror_requires_top_clipping_or_a_center_in_another_monitor() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, mut state, mut scene) =
                presentation_consumer(vec![primary_monitor(), secondary_monitor(800)], false).await;
            state.monitors[1].work_area = PixelRect::new(1200, 20, 1200, 680);
            consumer.compositor.update_native_focus(None);
            for (name, rectangle, mirrored) in [
                ("fully visible", PixelRect::new(100, 100, 400, 300), false),
                ("left clipped", PixelRect::new(-100, 100, 400, 300), false),
                ("right clipped", PixelRect::new(1000, 100, 300, 300), false),
                ("bottom clipped", PixelRect::new(100, 600, 400, 300), false),
                (
                    "two ordinary edges",
                    PixelRect::new(1000, 600, 300, 300),
                    false,
                ),
                (
                    "center in no monitor",
                    PixelRect::new(-700, 100, 800, 300),
                    false,
                ),
                (
                    "center below adjacent monitor",
                    PixelRect::new(1000, 700, 800, 300),
                    false,
                ),
                (
                    "center in adjacent monitor outside its work area",
                    PixelRect::new(1000, 600, 800, 300),
                    true,
                ),
                (
                    "fractional center inside",
                    PixelRect::new(1000, 100, 399, 300),
                    false,
                ),
                (
                    "center on shared edge",
                    PixelRect::new(1000, 100, 400, 300),
                    true,
                ),
                (
                    "center beyond shared edge",
                    PixelRect::new(1000, 100, 800, 300),
                    true,
                ),
                ("top clipped", PixelRect::new(100, 0, 400, 300), true),
            ] {
                set_tiled_geometry(&mut state, rectangle, rectangle.clip(AREA).unwrap());
                consumer
                    .updates
                    .unbounded_send(DomeUpdate {
                        state: state.clone(),
                        commands: vec![],
                    })
                    .unwrap();
                consumer.compositor.clock();
                scene.replace_logical_state(state.clone());
                let projected = drawing(&mut consumer, &mut scene);
                assert_eq!(
                    consumer.compositor.controls[&window_id()]
                        .should_display_as_mirror(false, &state),
                    mirrored,
                    "{name}"
                );
                assert_eq!(
                    projected.mirrors.contains_key(&window_id()),
                    mirrored,
                    "{name}"
                );
                if mirrored {
                    assert_ne!(
                        windows.frame(window_id()).position(),
                        rectangle.position(),
                        "{name}"
                    );
                    assert_eq!(
                        windows.frame(window_id()).size(),
                        rectangle.size(),
                        "{name}"
                    );
                } else {
                    assert_eq!(windows.frame(window_id()), rectangle, "{name}");
                    assert!(
                        projected
                            .borders
                            .iter()
                            .any(|border| border.id == window_id()),
                        "{name}"
                    );
                }
            }
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn native_focus_alone_restores_and_reparks_a_clipped_tile_without_a_new_publication() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, mut state, mut scene) =
                presentation_consumer(vec![primary_monitor()], true).await;
            let rectangle = PixelRect::new(100, -80, 400, 400);
            let visible = rectangle.clip(AREA).unwrap();
            set_tiled_geometry(&mut state, rectangle, visible);
            consumer.compositor.update_native_focus(Some(window_id()));
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state: state.clone(),
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            scene.replace_logical_state(state);
            assert_eq!(windows.frame(window_id()), rectangle);
            assert!(
                !drawing(&mut consumer, &mut scene)
                    .mirrors
                    .contains_key(&window_id())
            );
            for native_focus in [Some(second_window()), Some(window_id()), None] {
                consumer.compositor.update_native_focus(native_focus);
                consumer.compositor.clock();
                let projected = drawing(&mut consumer, &mut scene);
                if native_focus == Some(window_id()) {
                    assert_eq!(windows.frame(window_id()), rectangle);
                    assert!(!projected.mirrors.contains_key(&window_id()));
                } else {
                    assert_tiled_mirror(&projected, rectangle, visible);
                    assert_eq!(
                        windows.frame(window_id()),
                        PixelRect::new(1199, 799, 400, 400)
                    );
                }
                assert_eq!(scene.logical().unwrap().selected_window, Some(window_id()));
            }
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn tiled_visible_region_changes_recrop_hide_and_restore_an_unchanged_full_rectangle() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, mut state, mut scene) =
                presentation_consumer(vec![primary_monitor()], false).await;
            consumer.compositor.update_native_focus(None);
            let rectangle = PixelRect::new(100, 40, 400, 300);
            for visible in [
                PixelRect::new(100, 80, 400, 260),
                PixelRect::new(150, 120, 300, 220),
                PixelRect::new(150, 120, 300, 180),
                PixelRect::ZERO,
                PixelRect::new(100, 80, 400, 260),
                rectangle,
            ] {
                set_tiled_geometry(&mut state, rectangle, visible);
                consumer
                    .updates
                    .unbounded_send(DomeUpdate {
                        state: state.clone(),
                        commands: vec![],
                    })
                    .unwrap();
                consumer.compositor.clock();
                scene.replace_logical_state(state.clone());
                let projected = drawing(&mut consumer, &mut scene);
                if visible.is_empty() {
                    assert!(!projected.mirrors.contains_key(&window_id()));
                    assert!(projected.borders.is_empty());
                    assert_ne!(windows.frame(window_id()).position(), rectangle.position());
                    consumer.compositor.update_native_focus(Some(window_id()));
                    consumer.compositor.clock();
                    let focused = drawing(&mut consumer, &mut scene);
                    assert!(!focused.mirrors.contains_key(&window_id()));
                    assert!(focused.borders.is_empty());
                    consumer.compositor.update_native_focus(None);
                } else if visible == rectangle {
                    assert!(!projected.mirrors.contains_key(&window_id()));
                    assert_eq!(windows.frame(window_id()), rectangle);
                } else {
                    assert_tiled_mirror(&projected, rectangle, visible);
                    assert_eq!(windows.frame(window_id()).size(), rectangle.size());
                    assert_ne!(windows.frame(window_id()).position(), rectangle.position());
                }
            }
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn tiled_mirror_recomputes_for_monitor_bounds_scale_and_assignment_changes() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, mut state, mut scene) =
                presentation_consumer(vec![primary_monitor(), secondary_monitor(800)], false).await;
            consumer.compositor.update_native_focus(None);
            let rectangle = PixelRect::new(1000, 100, 800, 300);
            let visible = rectangle.clip(AREA).unwrap();
            set_tiled_geometry(&mut state, rectangle, visible);
            for (adjacent_x, scale, mirrored) in [
                (1200.0, 2.0, true),
                (2400.0, 2.0, false),
                (1200.0, 1.5, true),
                (1200.0, 2.0, true),
            ] {
                state.monitors[1].bounds.x = FractionalCoordinate::new(adjacent_x);
                state.monitors[0].scale = Some(scale);
                consumer
                    .updates
                    .unbounded_send(DomeUpdate {
                        state: state.clone(),
                        commands: vec![],
                    })
                    .unwrap();
                consumer.compositor.clock();
                scene.replace_logical_state(state.clone());
                let projected = drawing(&mut consumer, &mut scene);
                assert_eq!(projected.mirrors.contains_key(&window_id()), mirrored);
                if mirrored {
                    assert_tiled_mirror(&projected, rectangle, visible);
                    assert_eq!(projected.mirrors[&window_id()].scale, scale);
                    assert_ne!(windows.frame(window_id()).position(), rectangle.position());
                    assert_eq!(windows.frame(window_id()).size(), rectangle.size());
                } else {
                    assert_eq!(windows.frame(window_id()), rectangle);
                }
            }
            let assigned = state.windows[&window_id()].workspace.unwrap();
            let other = state.monitors[1].active_workspace;
            state.monitors[0].active_workspace = other;
            state.monitors[1].active_workspace = assigned;
            for workspace in &mut state.workspaces {
                if workspace.id == assigned {
                    workspace.monitor = state.monitors[1].handle;
                } else if workspace.id == other {
                    workspace.monitor = state.monitors[0].handle;
                }
            }
            set_tiled_geometry(&mut state, rectangle, PixelRect::new(1200, 100, 600, 300));
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state: state.clone(),
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            scene.replace_logical_state(state);
            assert!(
                !drawing(&mut consumer, &mut scene)
                    .mirrors
                    .contains_key(&window_id())
            );
            assert_eq!(windows.frame(window_id()), rectangle);
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn admitted_monitor_bounds_and_scale_reach_published_overlays_with_empty_primary_work_area() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut primary = primary_monitor();
            primary.work_area = PixelRect::ZERO;
            primary.bounds = PixelRect::new(0, 0, 1000, 900).to_dimension();
            primary.bounds.height = FractionalLength::new(900.5);
            primary.scale = Some(1.5);
            let mut secondary = secondary_monitor(800);
            secondary.bounds.x = FractionalCoordinate::new(1000.0);
            secondary.work_area = PixelRect::new(1000, 20, 1200, 780);
            let (mut core, handle) = configured_core("return {}", vec![primary, secondary]).await;
            let mut publications = core.subscribe();
            let task = tokio::task::spawn_local(core.run());
            let state = publications.next().await.unwrap().state;
            let mut scene = OverlayScene::new();
            scene.replace_logical_state(state.clone());
            let projected = overlay_placements(&state, &scene);
            assert_eq!(state.focused_monitor, MonitorHandle::new(10));
            assert_eq!(state.selected_window, None);
            assert!(state.monitors[0].work_area.is_empty());
            assert_eq!(state.monitors[0].bounds.x.value(), 0.0);
            assert_eq!(state.monitors[0].bounds.y.value(), 0.0);
            assert_eq!(state.monitors[0].bounds.height.value(), 900.5);
            assert!(projected.borders.is_empty());
            assert_eq!(
                projected.border_displays[&MonitorHandle::new(10)].scale,
                1.5
            );
            assert_eq!(
                projected.border_displays[&MonitorHandle::new(20)].scale,
                2.0
            );
            assert_eq!(
                projected.border_displays[&MonitorHandle::new(20)].bounds,
                PixelRect::new(1000, 0, 1200, 800).to_dimension()
            );
            assert_eq!(
                projected.tiling[&MonitorHandle::new(20)]
                    .cocoa_frame
                    .origin
                    .y,
                100.5
            );
            handle.request_stop();
            task.await.unwrap();
        })
        .await;
}

async fn running_presentation() -> (
    CoreCompositor,
    Rc<NativeWindowServer>,
    SimulatedWindowServer,
) {
    let windows = SimulatedWindowServer::new(&[(window_id(), INITIAL), (second_window(), INITIAL)]);
    let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
    let (core, handle) = configured_core(
        "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
        vec![primary_monitor()],
    ).await;
    let owners = CoreCompositor::start(core, handle, server.clone(), notifications, 1);
    server.state.borrow_mut().apps.insert(PROCESS_ID, true);
    (owners, server, windows)
}

async fn wait_for_presentation(
    owners: &mut CoreCompositor,
    scene: &mut OverlayScene<Logical>,
    condition: impl Fn(&OverlayScene<Logical>, &OverlayPlacements) -> bool,
) -> OverlayPlacements {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Some(state) = scene.logical() {
                let projected = overlay_placements(state, scene);
                if condition(scene, &projected) { return projected; }
            }
            tokio::select! {
                update = owners.publications.next() => { scene.replace_logical_state(update.expect("Core publication stream closed").state); }
                command = owners.presentations.recv() => {
                    if let DesktopShellCommand::NativePresentation(update) = command.expect("presentation stream closed") { scene.update_native_appearance(update); }
                }
                _ = tokio::time::sleep(Duration::from_millis(5)) => {}
            }
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "expected publication and native presentation, selection={:?}, windows={:?}, first appearance={:?}, second appearance={:?}",
            scene.logical().map(|state| state.selected_window),
            scene.logical().map(|state| {
                state.windows.iter()
                    .map(|(id, window)| (id, window.display_mode, window.minimized))
                    .collect::<Vec<_>>()
            }),
            scene.native_appearance(&window_id()),
            scene.native_appearance(&second_window())
        )
    })
}

#[tokio::test(flavor = "current_thread")]
async fn accepted_missing_and_zero_radius_reach_borders_without_losing_focus_or_movement() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut owners, server, windows) = running_presentation().await;
            let mut scene = OverlayScene::new();
            server.acquire_window(
                observed_window(window_id(), INITIAL),
                Rc::new(windows.clone()),
            );
            wait_for_presentation(&mut owners, &mut scene, |_, drawing| {
                drawing.borders.iter().any(|border| {
                    border.id == window_id() && border.corner_radius == FractionalLength::new(16.0)
                })
            })
            .await;
            let mut observation = observed_window(window_id(), windows.frame(window_id()));
            observation.corner_radius = Some(FractionalLength::new(4.0));
            server
                .state
                .borrow()
                .notifications
                .send(WindowNotification::AppWindows(AppObservation::new(
                    PROCESS_ID,
                    vec![observation],
                    Default::default(),
                    Default::default(),
                    Instant::now(),
                )))
                .unwrap();
            wait_for_presentation(&mut owners, &mut scene, |_, drawing| {
                drawing.borders.iter().any(|border| {
                    border.id == window_id() && border.corner_radius == FractionalLength::new(4.0)
                })
            })
            .await;
            tokio::time::sleep(Duration::from_millis(510)).await;
            server
                .state
                .borrow()
                .notifications
                .send(WindowNotification::AppWindows(AppObservation::new(
                    PROCESS_ID,
                    vec![observed_window(window_id(), windows.frame(window_id()))],
                    Default::default(),
                    Default::default(),
                    Instant::now(),
                )))
                .unwrap();
            server
                .state
                .borrow()
                .notifications
                .send(focus(window_id()))
                .unwrap();
            wait_for_presentation(&mut owners, &mut scene, |scene, drawing| {
                scene
                    .native_appearance(&window_id())
                    .is_some_and(|appearance| appearance.native_focused)
                    && drawing.borders.iter().any(|border| {
                        border.id == window_id()
                            && border.is_highlighted
                            && border.corner_radius == FractionalLength::new(4.0)
                    })
            })
            .await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            let moved = PixelRect::new(10, 40, 1200, 780);
            windows.move_externally(window_id(), moved);
            server
                .state
                .borrow()
                .notifications
                .send(WindowNotification::PostMovementGeometryObserved {
                    app: inventory(observed_window(window_id(), moved)),
                })
                .unwrap();
            wait_for_presentation(&mut owners, &mut scene, |scene, drawing| {
                scene
                    .native_appearance(&window_id())
                    .is_some_and(|appearance| appearance.actual_frame == moved)
                    && drawing.borders.iter().any(|border| {
                        border.id == window_id()
                            && border.corner_radius == FractionalLength::new(4.0)
                    })
            })
            .await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            let mut zero = observed_window(window_id(), windows.frame(window_id()));
            zero.corner_radius = Some(FractionalLength::ZERO);
            server
                .state
                .borrow()
                .notifications
                .send(WindowNotification::PostMovementGeometryObserved {
                    app: inventory(zero),
                })
                .unwrap();
            wait_for_presentation(&mut owners, &mut scene, |_, drawing| {
                drawing.borders.iter().any(|border| {
                    border.id == window_id() && border.corner_radius == FractionalLength::ZERO
                })
            })
            .await;
            owners.core_handle.handle_action(Action::Toggle {
                target: ToggleTarget::Float,
            });
            wait_for_presentation(&mut owners, &mut scene, |scene, drawing| {
                scene.logical().unwrap().windows[&window_id()].display_mode == DisplayMode::Float
                    && !drawing.mirrors.contains_key(&window_id())
                    && drawing.borders.iter().any(|border| {
                        border.id == window_id() && border.corner_radius == FractionalLength::ZERO
                    })
            })
            .await;
            owners.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn refresh_hidden_radius_discards_minimized_changes_and_removal_drops_tracking() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut owners, server, windows) = running_presentation().await;
            let mut scene = OverlayScene::new();
            server.acquire_window(
                observed_window(window_id(), INITIAL),
                Rc::new(windows.clone()),
            );
            wait_for_presentation(&mut owners, &mut scene, |_, drawing| {
                drawing
                    .borders
                    .iter()
                    .any(|border| border.id == window_id())
            })
            .await;
            let home = scene
                .logical()
                .unwrap()
                .workspaces
                .iter()
                .find(|workspace| workspace.id == scene.logical().unwrap().focused_workspace)
                .unwrap()
                .name
                .clone();
            owners.core_handle.handle_action(workspace("other"));
            wait_for_presentation(&mut owners, &mut scene, |scene, drawing| {
                drawing.borders.is_empty()
                    && scene
                        .native_appearance(&window_id())
                        .is_some_and(|appearance| {
                            appearance.representation == NativeRepresentation::Hidden
                        })
            })
            .await;
            let mut hidden = observed_window(window_id(), windows.frame(window_id()));
            hidden.corner_radius = Some(FractionalLength::new(8.0));
            server
                .state
                .borrow()
                .notifications
                .send(WindowNotification::AppWindows(AppObservation::new(
                    PROCESS_ID,
                    vec![hidden],
                    Default::default(),
                    Default::default(),
                    Instant::now(),
                )))
                .unwrap();
            wait_for_presentation(&mut owners, &mut scene, |scene, drawing| {
                drawing.borders.is_empty()
                    && scene
                        .native_appearance(&window_id())
                        .is_some_and(|appearance| {
                            appearance.representation == NativeRepresentation::Hidden
                                && appearance.corner_radius == FractionalLength::new(8.0)
                        })
            })
            .await;
            owners.core_handle.handle_action(workspace(&home));
            wait_for_presentation(&mut owners, &mut scene, |_, drawing| {
                windows.frame(window_id()) == AREA
                    && drawing.borders.iter().any(|border| {
                        border.id == window_id()
                            && border.corner_radius == FractionalLength::new(8.0)
                    })
            })
            .await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            let mut minimized = observed_window(window_id(), windows.frame(window_id()));
            minimized.minimized = Some(true);
            server
                .state
                .borrow()
                .notifications
                .send(WindowNotification::AppWindows(inventory(minimized)))
                .unwrap();
            wait_for_presentation(&mut owners, &mut scene, |scene, drawing| {
                scene.logical().unwrap().windows[&window_id()].minimized
                    && drawing.borders.is_empty()
            })
            .await;
            for radius in [Some(2.0), None] {
                let mut observation = observed_window(window_id(), windows.frame(window_id()));
                observation.corner_radius = radius.map(FractionalLength::new);
                server
                    .state
                    .borrow()
                    .notifications
                    .send(WindowNotification::AppWindows(AppObservation::new(
                        PROCESS_ID,
                        vec![observation],
                        Default::default(),
                        Default::default(),
                        Instant::now(),
                    )))
                    .unwrap();
            }
            tokio::time::sleep(Duration::from_millis(510)).await;
            server
                .state
                .borrow()
                .notifications
                .send(focus(window_id()))
                .unwrap();
            server
                .state
                .borrow()
                .notifications
                .send(WindowNotification::AppWindows(inventory(observed_window(
                    window_id(),
                    INITIAL,
                ))))
                .unwrap();
            wait_for_presentation(&mut owners, &mut scene, |scene, drawing| {
                !scene.logical().unwrap().windows[&window_id()].minimized
                    && drawing.borders.iter().any(|border| {
                        border.id == window_id()
                            && border.corner_radius == FractionalLength::new(8.0)
                    })
            })
            .await;
            server
                .state
                .borrow()
                .notifications
                .send(WindowNotification::WindowRemoved(window_id()))
                .unwrap();
            wait_for_presentation(&mut owners, &mut scene, |scene, drawing| {
                !scene.logical().unwrap().windows.contains_key(&window_id())
                    && scene.native_appearance(&window_id()).is_none()
                    && drawing.borders.is_empty()
            })
            .await;
            let mut late = observed_window(window_id(), INITIAL);
            late.corner_radius = Some(FractionalLength::new(12.0));
            server
                .state
                .borrow()
                .notifications
                .send(WindowNotification::PostMovementGeometryObserved {
                    app: inventory(late),
                })
                .unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            owners.core_handle.handle_action(workspace("other"));
            wait_for_presentation(&mut owners, &mut scene, |scene, drawing| {
                scene.logical().unwrap().workspaces.iter().any(|workspace| {
                    workspace.id == scene.logical().unwrap().focused_workspace
                        && workspace.name == "other"
                }) && !scene.logical().unwrap().windows.contains_key(&window_id())
                    && scene.native_appearance(&window_id()).is_none()
                    && drawing.borders.is_empty()
            })
            .await;
            assert!(windows.exists(window_id()));
            owners.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn rejected_admission_and_invalid_movement_do_not_publish_radius() {
    tokio::task::LocalSet::new()
        .run_until(async {
            use crate::platform::macos::window_server::reconcile::WindowChange;
            let windows = SimulatedWindowServer::new(&[(window_id(), INITIAL)]);
            let (server, mut notifications) =
                native_window_server(&windows, SimulatedNativeServices::new());
            let mut consumer =
                CompositorConsumer::new(server.clone(), vec![primary_monitor()]).await;
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            let mut rejected = observed_window(window_id(), INITIAL);
            rejected.size_settable = false;
            rejected.corner_radius = Some(FractionalLength::new(8.0));
            server.acquire_window(rejected.clone(), Rc::new(windows.clone()));
            assert!(
                consumer
                    .compositor
                    .reconcile(notifications.try_recv().unwrap(), Instant::now())
                    .is_empty()
            );
            assert!(
                consumer
                    .compositor
                    .reconcile(
                        WindowNotification::PostMovementGeometryObserved {
                            app: inventory(rejected),
                        },
                        Instant::now()
                    )
                    .is_empty()
            );
            assert!(!consumer.compositor.controls.contains_key(&window_id()));
            assert!(!consumer.initial_state.windows.contains_key(&window_id()));
            let mut scene = OverlayScene::new();
            scene.replace_logical_state(consumer.initial_state.clone());
            assert!(drawing(&mut consumer, &mut scene).borders.is_empty());
            let mut accepted = observed_window(window_id(), INITIAL);
            accepted.corner_radius = Some(FractionalLength::new(8.0));
            server.acquire_window(accepted, Rc::new(windows.clone()));
            consumer
                .compositor
                .notification(notifications.try_recv().unwrap(), Instant::now());
            let mut state = consumer.initial_state.clone();
            let workspace = state
                .workspaces
                .iter_mut()
                .find(|workspace| workspace.id == state.focused_workspace)
                .unwrap();
            workspace.members = vec![window_id()];
            workspace.layout = vec![(
                window_id(),
                WorkspaceEntry::Tiling {
                    rectangle: AREA,
                    visible_rectangle: AREA,
                    is_highlighted: true,
                    spawn_direction: None,
                    corner_radius: FractionalLength::new(8.0),
                },
            )];
            state.windows.insert(
                window_id(),
                ManagedWindow {
                    metadata: Box::new(observed_window(window_id(), INITIAL).metadata),
                    workspace: Some(workspace.id),
                    display_mode: DisplayMode::Tiling,
                    minimized: false,
                    urgent: false,
                },
            );
            state.selected_window = Some(window_id());
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state: state.clone(),
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            scene.replace_logical_state(state);
            assert_eq!(
                drawing(&mut consumer, &mut scene).borders[0].corner_radius,
                FractionalLength::new(8.0)
            );
            assert_eq!(windows.frame(window_id()), AREA);
            tokio::time::sleep(Duration::from_millis(210)).await;
            for missing in ["valid", "rect", "fullscreen", "none"] {
                let mut observation = observed_window(window_id(), AREA);
                observation.corner_radius = Some(FractionalLength::ZERO);
                match missing {
                    "valid" => observation.valid = false,
                    "rect" => observation.rect = None,
                    "fullscreen" => observation.native_fullscreen = None,
                    _ => {}
                }
                let changes = consumer.compositor.reconcile(
                    WindowNotification::PostMovementGeometryObserved {
                        app: inventory(observation),
                    },
                    Instant::now(),
                );
                let radius = changes.iter().find_map(|change| match change {
                    WindowChange::CornerRadius {
                        window_id: observed_window,
                        corner_radius,
                    } if *observed_window == window_id() => Some(*corner_radius),
                    _ => None,
                });
                assert_eq!(
                    radius,
                    (missing == "none").then_some(FractionalLength::ZERO),
                    "{missing}"
                );
                assert_eq!(
                    drawing(&mut consumer, &mut scene).borders[0].corner_radius,
                    FractionalLength::new(if missing == "none" { 0.0 } else { 8.0 }),
                    "{missing}"
                );
            }
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn native_fullscreen_admission_and_missing_radius_exit_preserve_fallback_and_geometry_guards()
{
    tokio::task::LocalSet::new()
        .run_until(async {
            let windows = SimulatedWindowServer::new(&[(window_id(), INITIAL)]);
            let (server, mut notifications) =
                native_window_server(&windows, SimulatedNativeServices::new());
            let mut consumer =
                CompositorConsumer::new(server.clone(), vec![primary_monitor()]).await;
            let changes = consumer.compositor.reconcile(
                WindowNotification::NativeFullscreen(NativeFullscreenObservation::new(
                    window_id(),
                    PROCESS_ID,
                    Some(true),
                    None,
                    None,
                )),
                Instant::now(),
            );
            assert!(changes.is_empty());
            assert!(!consumer.compositor.controls.contains_key(&window_id()));
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            let mut missing = observed_window(window_id(), INITIAL);
            missing.rect = None;
            server.acquire_window(missing, Rc::new(windows.clone()));
            assert!(notifications.try_recv().is_err());
            assert!(!consumer.compositor.controls.contains_key(&window_id()));
            consumer.stop_core().await;
            let (mut owners, server, windows) = running_presentation().await;
            let mut scene = OverlayScene::new();
            let mut observation = observed_window(window_id(), AREA);
            observation.native_fullscreen = Some(true);
            server.acquire_window(observation, Rc::new(windows.clone()));
            wait_for_presentation(&mut owners, &mut scene, |scene, _| {
                scene.logical().unwrap().windows.contains_key(&window_id())
            })
            .await;
            server
                .state
                .borrow()
                .notifications
                .send(WindowNotification::NativeFullscreen(
                    NativeFullscreenObservation::new(
                        window_id(),
                        PROCESS_ID,
                        Some(true),
                        None,
                        None,
                    ),
                ))
                .unwrap();
            wait_for_presentation(&mut owners, &mut scene, |scene, _| {
                scene.logical().unwrap().windows[&window_id()].display_mode
                    == DisplayMode::Fullscreen
            })
            .await;
            for missing_position in [true, false] {
                let exit = NativeFullscreenObservation::new(
                    window_id(),
                    PROCESS_ID,
                    Some(false),
                    (!missing_position).then_some((
                        FractionalCoordinate::new(70.0),
                        FractionalCoordinate::new(90.0),
                    )),
                    missing_position
                        .then_some((FractionalLength::new(300.0), FractionalLength::new(200.0))),
                );
                server
                    .state
                    .borrow()
                    .notifications
                    .send(WindowNotification::NativeFullscreen(exit))
                    .unwrap();
                let deadline = tokio::time::sleep(Duration::from_millis(100));
                tokio::pin!(deadline);
                loop {
                    tokio::select! {
                        update = owners.publications.next() => {
                            let state = update.unwrap().state;
                            assert_eq!(state.windows[&window_id()].display_mode, DisplayMode::Fullscreen);
                            scene.replace_logical_state(state);
                        }
                        command = owners.presentations.recv() => {
                            if let DesktopShellCommand::NativePresentation(update) = command.unwrap() {
                                scene.update_native_appearance(update);
                            }
                        }
                        _ = &mut deadline => break,
                    }
                }
            }
            let exit = NativeFullscreenObservation::new(
                window_id(),
                PROCESS_ID,
                Some(false),
                Some((
                    FractionalCoordinate::new(70.0),
                    FractionalCoordinate::new(90.0),
                )),
                Some((FractionalLength::new(300.0), FractionalLength::new(200.0))),
            );
            server
                .state
                .borrow()
                .notifications
                .send(WindowNotification::NativeFullscreen(exit))
                .unwrap();
            wait_for_presentation(&mut owners, &mut scene, |scene, drawing| {
                scene.logical().unwrap().windows[&window_id()].display_mode == DisplayMode::Tiling
                    && windows.frame(window_id()) == AREA
                    && drawing.borders.iter().any(|border| {
                        border.id == window_id()
                            && border.corner_radius == FractionalLength::new(16.0)
                    })
            })
            .await;
            owners.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_omission_and_return_publish_complete_float_and_mirror_placements() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut owners, server, windows) = running_presentation().await;
            let mut scene = OverlayScene::new();
            server.acquire_window(
                observed_window(window_id(), INITIAL),
                Rc::new(windows.clone()),
            );
            wait_for_presentation(&mut owners, &mut scene, |_, drawing| {
                drawing
                    .borders
                    .iter()
                    .any(|border| border.id == window_id())
            })
            .await;
            tokio::time::sleep(Duration::from_millis(510)).await;
            server
                .state
                .borrow()
                .notifications
                .send(focus(window_id()))
                .unwrap();
            wait_for_presentation(&mut owners, &mut scene, |scene, _| {
                scene.logical().unwrap().selected_window == Some(window_id())
                    && scene
                        .native_appearance(&window_id())
                        .is_some_and(|appearance| appearance.native_focused)
            })
            .await;
            owners.core_handle.handle_action(Action::Toggle {
                target: ToggleTarget::Float,
            });
            wait_for_presentation(&mut owners, &mut scene, |scene, _| {
                scene.logical().unwrap().windows[&window_id()].display_mode == DisplayMode::Float
            })
            .await;
            server.acquire_window(
                observed_window(second_window(), INITIAL),
                Rc::new(windows.clone()),
            );
            wait_for_presentation(&mut owners, &mut scene, |scene, _| {
                scene
                    .logical()
                    .unwrap()
                    .windows
                    .contains_key(&second_window())
            })
            .await;
            tokio::time::sleep(Duration::from_millis(510)).await;
            server
                .state
                .borrow()
                .notifications
                .send(focus(second_window()))
                .unwrap();
            let first = wait_for_presentation(&mut owners, &mut scene, |_, drawing| {
                drawing
                    .mirrors
                    .get(&window_id())
                    .and_then(|mirror| mirror.border.as_ref())
                    .is_some_and(|border| border.id == window_id())
            })
            .await;
            let home = scene
                .logical()
                .unwrap()
                .workspaces
                .iter()
                .find(|workspace| workspace.id == scene.logical().unwrap().focused_workspace)
                .unwrap()
                .name
                .clone();
            owners.core_handle.handle_action(workspace("other"));
            wait_for_presentation(&mut owners, &mut scene, |scene, drawing| {
                scene.logical().unwrap().workspaces.iter().any(|workspace| {
                    workspace.id == scene.logical().unwrap().focused_workspace
                        && workspace.name == "other"
                }) && !drawing.mirrors.contains_key(&window_id())
                    && scene
                        .native_appearance(&window_id())
                        .is_some_and(|appearance| {
                            appearance.representation == NativeRepresentation::Hidden
                        })
            })
            .await;
            owners.core_handle.handle_action(workspace(&home));
            let shown = wait_for_presentation(&mut owners, &mut scene, |_, drawing| {
                drawing
                    .mirrors
                    .get(&window_id())
                    .and_then(|mirror| mirror.border.as_ref())
                    .is_some_and(|border| border.id == window_id())
            })
            .await;
            assert_eq!(
                shown.mirrors[&window_id()].source,
                first.mirrors[&window_id()].source
            );
            assert_eq!(shown.mirrors[&window_id()].scale, 2.0);
            assert_eq!(
                shown.mirrors[&window_id()]
                    .border
                    .as_ref()
                    .unwrap()
                    .corner_radius,
                first.mirrors[&window_id()]
                    .border
                    .as_ref()
                    .unwrap()
                    .corner_radius
            );
            owners.shutdown().await;
        })
        .await;
}
