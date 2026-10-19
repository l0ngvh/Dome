use super::{
    BorderDisplayPlacement, BorderWindow, MirrorPlacement, OverlayPlacements,
    TilingOverlayPlacement, WindowLevel,
};
use crate::platform::overlay_scene::{NativeRepresentation, OverlayScene};
use dome_core::{FractionalCoordinate, FractionalLength, Logical, PublishedState};
use std::collections::HashMap;
pub(in crate::platform::macos) fn overlay_placements(
    state: &PublishedState<Logical>,
    scene: &OverlayScene<Logical>,
) -> OverlayPlacements {
    let primary_full_height = state
        .monitors
        .iter()
        .find(|m| {
            m.bounds.x == FractionalCoordinate::ZERO && m.bounds.y == FractionalCoordinate::ZERO
        })
        .or_else(|| state.monitors.first())
        .map(|m| m.bounds.height)
        .unwrap_or(FractionalLength::ZERO);

    let cocoa_frame = |dimension| {
        crate::platform::macos::dome::layout::dimension_to_ns_rect_cocoa(
            primary_full_height,
            dimension,
        )
    };

    let mut result = OverlayPlacements {
        tiling: HashMap::new(),
        borders: Vec::new(),
        border_displays: HashMap::new(),
        mirrors: HashMap::new(),
    };

    for (&window, native) in scene.native_iter() {
        let Some(published) = state
            .windows
            .get(&window)
            .filter(|window| !window.minimized)
        else {
            continue;
        };
        let visible = state
            .workspaces
            .iter()
            .filter(|workspace| {
                Some(workspace.id) == published.workspace
                    && state
                        .monitors
                        .iter()
                        .any(|monitor| monitor.active_workspace == workspace.id)
            })
            .flat_map(|workspace| &workspace.layout)
            .any(|(id, layout)| {
                *id == window
                    && match layout {
                        dome_core::WorkspaceEntry::Tiling {
                            visible_rectangle, ..
                        } => !visible_rectangle.is_empty(),
                        _ => true,
                    }
            });
        if !visible {
            continue;
        }
        if let NativeRepresentation::Mirror {
            rectangle,
            source,
            source_size,
            scale,
            floating,
        } = native.representation
        {
            result.mirrors.insert(
                window,
                MirrorPlacement {
                    cocoa_frame: cocoa_frame(rectangle.to_dimension()),
                    source: source.to_dimension(),
                    source_size,
                    scale,
                    border: None,
                    level: if floating {
                        WindowLevel::Floating
                    } else {
                        WindowLevel::Bottom
                    },
                },
            );
        }
    }

    for monitor in &state.monitors {
        let scale = monitor.scale.expect("macOS reports backing scale");
        let border_thickness = FractionalLength::from_pixels(monitor.border_thickness);
        let monitor_dimension = monitor.work_area.to_dimension();

        result.border_displays.insert(
            monitor.handle,
            BorderDisplayPlacement {
                bounds: monitor.bounds,
                cocoa_frame: cocoa_frame(monitor.bounds),
                scale,
            },
        );

        let tiling = TilingOverlayPlacement {
            cocoa_frame: cocoa_frame(monitor_dimension),
        };

        // Find the active workspace for this monitor.
        let workspace = state
            .workspaces
            .iter()
            .find(|ws| ws.id == monitor.active_workspace);

        if let Some(ws) = workspace {
            if ws.fullscreen.is_none() {
                for (handle, layout) in &ws.layout {
                    let Some(native) = scene.native_appearance(handle) else {
                        continue;
                    };
                    if matches!(native.representation, NativeRepresentation::Hidden) {
                        continue;
                    }
                    let is_highlighted = match layout {
                        dome_core::publication::WorkspaceEntry::Tiling {
                            visible_rectangle,
                            is_highlighted,
                            ..
                        } => {
                            if visible_rectangle.is_empty() {
                                continue;
                            }
                            *is_highlighted
                        }
                        dome_core::publication::WorkspaceEntry::Float {
                            is_highlighted, ..
                        } => {
                            let displayed = match native.representation {
                                NativeRepresentation::Mirror { rectangle, .. } => rectangle,
                                _ => native.actual_frame,
                            };
                            if displayed.is_empty() {
                                continue;
                            }
                            *is_highlighted
                        }
                        dome_core::publication::WorkspaceEntry::Fullscreen { .. } => continue,
                    };
                    let border = BorderWindow {
                        id: *handle,
                        is_highlighted,
                        urgent: state
                            .windows
                            .get(handle)
                            .is_some_and(|window| window.urgent),
                        thickness: border_thickness,
                        corner_radius: native.corner_radius,
                    };
                    if let NativeRepresentation::Mirror { .. } = native.representation {
                        if let Some(mirror) = result.mirrors.get_mut(handle) {
                            mirror.border = Some(border);
                        }
                    } else {
                        result.borders.push(border);
                    }
                }
            }
        }

        result.tiling.insert(monitor.handle, tiling);
    }

    result
}

pub(in crate::platform::macos) fn workspaces_from_published(
    state: &PublishedState<Logical>,
) -> Vec<crate::action::WorkspaceInfo> {
    use crate::action::{WorkspaceInfo, WorkspaceState};
    use dome_core::publication::Attachment;

    state
        .workspaces
        .iter()
        .map(|ws| {
            let monitor_entry = state.monitors.iter().find(|m| m.handle == ws.monitor);
            let (monitor_name, cg_display_id, gdi_device) = match monitor_entry {
                Some(m) => (m.unique_name.clone(), m.cg_display_id, m.gdi_device.clone()),
                None => (String::new(), None, None),
            };
            let is_visible = state.monitors.iter().any(|m| m.active_workspace == ws.id);
            let ws_state = match &ws.attachment {
                Attachment::Attached => WorkspaceState::Attached,
                Attachment::Parked { .. } => WorkspaceState::Parked,
            };
            WorkspaceInfo {
                name: ws.name.clone(),
                monitor: monitor_name,
                cg_display_id,
                gdi_device,
                state: ws_state,
                is_focused: ws.id == state.focused_workspace,
                is_visible,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::overlay_scene::tests::published_tabbed_state;
    use crate::platform::overlay_scene::{NativeAppearance, NativeAppearanceUpdate};
    use dome_core::PixelRect;

    #[test]
    fn tiled_borders_follow_visible_content_and_published_thickness() {
        let (mut logical, _) = published_tabbed_state();
        let window = *logical.windows.keys().next().unwrap();
        let workspace = logical.windows[&window].workspace.unwrap();
        let monitor = logical
            .monitors
            .iter_mut()
            .find(|monitor| monitor.active_workspace == workspace)
            .unwrap();
        monitor.border_thickness = dome_core::Length::new(3);
        let rectangle = PixelRect::new(-20, 10, 100, 80);
        let mut scene = OverlayScene::new();
        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window,
            appearance: NativeAppearance {
                actual_frame: rectangle,
                corner_radius: FractionalLength::new(7.0),
                native_focused: false,
                representation: NativeRepresentation::RealWindow,
            },
        });
        for (visible_rectangle, urgent) in [
            (rectangle, false),
            (rectangle, true),
            (rectangle, false),
            (PixelRect::new(0, 20, 80, 70), true),
            (PixelRect::ZERO, true),
        ] {
            logical.windows.get_mut(&window).unwrap().urgent = urgent;
            logical
                .workspaces
                .iter_mut()
                .find(|entry| entry.id == workspace)
                .unwrap()
                .layout = vec![(
                window,
                dome_core::WorkspaceEntry::Tiling {
                    rectangle,
                    visible_rectangle,
                    is_highlighted: true,
                    spawn_direction: None,
                    corner_radius: FractionalLength::ZERO,
                },
            )];
            scene.replace_logical_state(logical.clone());
            let projected = overlay_placements(scene.logical().unwrap(), &scene);
            if visible_rectangle.is_empty() {
                assert!(projected.borders.is_empty());
            } else {
                assert_eq!(projected.borders.len(), 1);
                let border = &projected.borders[0];
                assert_eq!(border.id, window);
                assert_eq!(border.thickness, FractionalLength::new(3.0));
                assert_eq!(border.corner_radius, FractionalLength::new(7.0));
                assert!(border.is_highlighted);
                assert_eq!(border.urgent, urgent);
            }
            assert!(projected.mirrors.is_empty());
        }
    }

    #[test]
    fn unequal_display_heights_keep_cocoa_frames_fixed_when_secondary_is_focused() {
        use crate::platform::keymap::{KeymapPublisher, KeymapView};
        use dome_core::{Dome, MonitorHandle, PlatformOperations, ReportedMonitor};
        use futures::StreamExt;
        use objc2_foundation::{NSPoint, NSRect, NSSize};

        let primary = MonitorHandle::new(1);
        let secondary = MonitorHandle::new(2);
        let (fixture, _) = published_tabbed_state();
        let (&window, managed) = fixture.windows.iter().next().unwrap();
        let rectangle = PixelRect::new(-40, 50, 800, 600);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let mut logical = runtime.block_on(tokio::task::LocalSet::new().run_until(async {
            let operations = PlatformOperations {
                read_file: Box::new(|path| {
                    Box::pin(async move {
                        match path.as_str() {
                            "projection-test.lua" => Ok("return {}".to_owned()),
                            "unused.json" => {
                                Err(std::io::Error::from(std::io::ErrorKind::NotFound).into())
                            }
                            _ => panic!("unexpected projection test path"),
                        }
                    })
                }),
                save_layout: Box::new(|_, _| panic!("not used in projection tests")),
                execute: Box::new(|_, _| panic!("not used in projection tests")),
                launch_completion: Box::new(|_, _| panic!("not used in projection tests")),
                set_log_level: Box::new(|_| {}),
                sync_login_item: Box::new(|_| {}),
                exit: Box::new(|| panic!("not used in projection tests")),
            };
            let (sender, _receiver) = std::sync::mpsc::channel();
            let (mut core, handle) = Dome::<Logical>::new(
                "projection-test.lua".to_owned(),
                "unused.json".to_owned(),
                vec![
                    ReportedMonitor {
                        handle: primary,
                        device_name: "primary".to_string(),
                        bounds: PixelRect::new(0, 0, 1200, 800).to_dimension(),
                        work_area: PixelRect::new(0, 20, 1200, 780),
                        scale: Some(1.0),
                        cg_display_id: None,
                        gdi_device: None,
                    },
                    ReportedMonitor {
                        handle: secondary,
                        device_name: "secondary".to_string(),
                        bounds: PixelRect::new(1200, -100, 1600, 1000).to_dimension(),
                        work_area: PixelRect::new(1200, -80, 1600, 980),
                        scale: Some(2.0),
                        cg_display_id: None,
                        gdi_device: None,
                    },
                ],
                primary,
                operations,
                Box::new(KeymapPublisher::new(KeymapView::new(), sender)),
            )
            .await
            .unwrap();
            let mut updates = core.subscribe();
            handle.insert_window(
                window,
                managed.metadata.clone(),
                rectangle,
                FractionalLength::ZERO,
                false,
            );
            let running = core.run();
            tokio::pin!(running);
            let state = loop {
                tokio::select! {
                    () = &mut running => panic!("Core stopped before projection publication"),
                    update = updates.next() => {
                        let state = update.expect("projection publication").state;
                        if state.windows.contains_key(&window) {
                            break state;
                        }
                    }
                }
            };
            handle.request_stop();
            running.await;
            state
        }));
        assert_eq!(logical.monitors.len(), 2);
        assert_eq!(logical.focused_monitor, primary);
        for (monitor, height) in [(primary, 800.0), (secondary, 1000.0)] {
            let published = logical
                .monitors
                .iter()
                .find(|entry| entry.handle == monitor)
                .unwrap();
            assert_eq!(published.bounds.height, FractionalLength::new(height));
        }
        // Keep the secondary first so vector order cannot substitute for the Quartz origin.
        logical
            .monitors
            .sort_by_key(|monitor| monitor.handle == primary);
        let mut scene = OverlayScene::new();
        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window,
            appearance: NativeAppearance {
                actual_frame: rectangle,
                corner_radius: FractionalLength::ZERO,
                native_focused: false,
                representation: NativeRepresentation::Mirror {
                    rectangle,
                    source: PixelRect::new(0, 0, 800, 600),
                    source_size: rectangle.size(),
                    scale: 1.0,
                    floating: false,
                },
            },
        });
        for focused_monitor in [primary, secondary, primary] {
            logical.focused_monitor = focused_monitor;
            scene.replace_logical_state(logical.clone());
            let projected = overlay_placements(scene.logical().unwrap(), &scene);
            assert_eq!(
                projected.border_displays[&primary].cocoa_frame,
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1200.0, 800.0)),
            );
            assert_eq!(
                projected.border_displays[&secondary].cocoa_frame,
                NSRect::new(NSPoint::new(1200.0, -100.0), NSSize::new(1600.0, 1000.0)),
            );
            assert_eq!(
                projected.tiling[&primary].cocoa_frame,
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1200.0, 780.0)),
            );
            assert_eq!(
                projected.tiling[&secondary].cocoa_frame,
                NSRect::new(NSPoint::new(1200.0, -100.0), NSSize::new(1600.0, 980.0)),
            );
            assert_eq!(
                projected.mirrors[&window].cocoa_frame,
                NSRect::new(NSPoint::new(-40.0, 150.0), NSSize::new(800.0, 600.0)),
            );
        }
    }

    #[test]
    fn native_only_mirror_changes_and_retirement_drive_the_real_renderer_projection() {
        use dome_core::WorkspaceEntry;
        let (mut logical, _) = published_tabbed_state();
        let window = *logical.windows.keys().next().unwrap();
        let workspace = logical.windows[&window].workspace.unwrap();
        let entry = logical
            .workspaces
            .iter_mut()
            .find(|entry| entry.id == workspace)
            .unwrap();
        entry.layout = vec![(
            window,
            WorkspaceEntry::Float {
                is_highlighted: true,
                corner_radius: FractionalLength::ZERO,
            },
        )];
        logical.selected_window = Some(window);
        logical.windows.get_mut(&window).unwrap().urgent = true;
        let mut scene = OverlayScene::new();
        scene.replace_logical_state(logical.clone());
        let rectangle = PixelRect::new(-40, 50, 800, 600);
        let mut presentation = NativeAppearance {
            actual_frame: rectangle,
            corner_radius: FractionalLength::new(7.0),
            native_focused: false,
            representation: NativeRepresentation::Mirror {
                rectangle,
                source: PixelRect::new(0, 0, 800, 600),
                source_size: rectangle.size(),
                scale: 2.0,
                floating: true,
            },
        };
        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window,
            appearance: presentation.clone(),
        });
        let projected = overlay_placements(scene.logical().unwrap(), &scene);
        assert_eq!(
            projected.mirrors[&window].source,
            PixelRect::new(0, 0, 800, 600).to_dimension()
        );
        assert_eq!(projected.mirrors[&window].cocoa_frame.size.width, 800.0);
        assert!(projected.borders.is_empty());
        let border = projected.mirrors[&window].border.unwrap();
        assert_eq!(border.id, window);
        assert!(border.is_highlighted);
        assert!(border.urgent);
        assert_eq!(border.corner_radius, FractionalLength::new(7.0));
        presentation.native_focused = true;
        presentation.representation = NativeRepresentation::RealWindow;
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window,
            appearance: presentation.clone(),
        });
        let focused = overlay_placements(scene.logical().unwrap(), &scene);
        assert!(focused.mirrors.is_empty());
        assert_eq!(focused.borders, vec![border]);

        logical
            .workspaces
            .iter_mut()
            .find(|entry| entry.id == workspace)
            .unwrap()
            .layout = vec![(
            window,
            WorkspaceEntry::Float {
                is_highlighted: false,
                corner_radius: FractionalLength::ZERO,
            },
        )];
        scene.replace_logical_state(logical.clone());
        presentation.native_focused = false;
        presentation.corner_radius = FractionalLength::new(12.0);
        presentation.representation = NativeRepresentation::Mirror {
            rectangle,
            source: PixelRect::new(10, 20, 800, 600),
            source_size: dome_core::Size::new(850, 650),
            scale: 1.5,
            floating: true,
        };
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window,
            appearance: presentation.clone(),
        });
        let unfocused = overlay_placements(scene.logical().unwrap(), &scene);
        assert!(unfocused.borders.is_empty());
        let mirror = &unfocused.mirrors[&window];
        assert_eq!(
            mirror.source,
            PixelRect::new(10, 20, 800, 600).to_dimension()
        );
        assert_eq!(mirror.source_size, dome_core::Size::new(850, 650));
        assert_ne!(mirror.source_size, presentation.actual_frame.size());
        assert_eq!(mirror.scale, 1.5);
        assert!(!mirror.border.unwrap().is_highlighted);
        assert_eq!(
            mirror.border.unwrap().corner_radius,
            FractionalLength::new(12.0)
        );

        logical
            .workspaces
            .iter_mut()
            .find(|entry| entry.id == workspace)
            .unwrap()
            .layout = vec![(
            window,
            WorkspaceEntry::Tiling {
                rectangle,
                visible_rectangle: rectangle,
                is_highlighted: false,
                spawn_direction: None,
                corner_radius: FractionalLength::ZERO,
            },
        )];
        scene.replace_logical_state(logical.clone());
        let tiled = overlay_placements(scene.logical().unwrap(), &scene);
        assert_eq!(tiled.mirrors[&window].border, mirror.border);
        assert!(tiled.borders.is_empty());

        presentation.representation = NativeRepresentation::RealWindow;
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window,
            appearance: presentation.clone(),
        });
        let tiled = overlay_placements(scene.logical().unwrap(), &scene);
        assert!(tiled.mirrors.is_empty());
        assert_eq!(tiled.borders, vec![mirror.border.unwrap()]);

        presentation.representation = NativeRepresentation::Hidden;
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window,
            appearance: presentation.clone(),
        });
        let hidden = overlay_placements(scene.logical().unwrap(), &scene);
        assert!(hidden.borders.is_empty());
        assert!(hidden.mirrors.is_empty());
        presentation.representation = NativeRepresentation::RealWindow;
        scene.update_native_appearance(NativeAppearanceUpdate::Retired(window));
        scene.replace_logical_state(logical);
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window,
            appearance: presentation,
        });
        let retired = overlay_placements(scene.logical().unwrap(), &scene);
        assert!(retired.mirrors.is_empty());
        assert!(retired.borders.is_empty());
        assert!(!retired.tiling.is_empty());
    }
}
