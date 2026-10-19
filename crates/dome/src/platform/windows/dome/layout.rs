use dome_core::{Physical, PublishedState};

use crate::action::WorkspaceInfo;

pub(in crate::platform::windows) fn workspaces_from_published(
    state: &PublishedState<Physical>,
) -> Vec<WorkspaceInfo> {
    state
        .workspaces
        .iter()
        .filter(|ws| {
            let is_visible = state.monitors.iter().any(|m| m.active_workspace == ws.id);
            is_visible || !ws.members.is_empty()
        })
        .map(|ws| {
            let is_visible = state.monitors.iter().any(|m| m.active_workspace == ws.id);
            let (monitor_name, cg_display_id, gdi_device, workspace_state) = match &ws.attachment {
                dome_core::Attachment::Attached => {
                    let monitor = state.monitors.iter().find(|m| m.handle == ws.monitor);
                    match monitor {
                        Some(m) => (
                            m.unique_name.clone(),
                            m.cg_display_id,
                            m.gdi_device.clone(),
                            crate::action::WorkspaceState::Attached,
                        ),
                        None => (
                            String::new(),
                            None,
                            None,
                            crate::action::WorkspaceState::Attached,
                        ),
                    }
                }
                dome_core::Attachment::Parked { origin } => (
                    origin.clone(),
                    None,
                    None,
                    crate::action::WorkspaceState::Parked,
                ),
            };
            WorkspaceInfo {
                name: ws.name.clone(),
                monitor: monitor_name,
                cg_display_id,
                gdi_device,
                state: workspace_state,
                is_focused: ws.id == state.focused_workspace,
                is_visible,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::platform::keymap::{KeymapPublisher, KeymapView};
    use dome_core::{
        Dome, FractionalLength, Length, Physical, PixelRect, ReportedMonitor, WindowHandle,
        WorkspaceEntry,
    };
    use futures::StreamExt;

    fn published_state(windows: &[WindowHandle]) -> dome_core::PublishedState<Physical> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(tokio::task::LocalSet::new().run_until(async {
                let operations = dome_core::PlatformOperations {
                    read_file: Box::new(|path| {
                        assert!(matches!(
                            path.as_str(),
                            "overlay-input.lua" | "overlay-layout.lua"
                        ));
                        Box::pin(async { Ok("return {}".to_owned()) })
                    }),
                    save_layout: Box::new(|_, _| panic!("no layout writes")),
                    execute: Box::new(|_, _| panic!("no commands")),
                    launch_completion: Box::new(|_, _| panic!("no launch")),
                    set_log_level: Box::new(|_| {}),
                    sync_login_item: Box::new(|_| {}),
                    exit: Box::new(|| panic!("no exit")),
                };
                let (sender, _receiver) = std::sync::mpsc::channel();
                let (mut core, handle) = Dome::<Physical>::new(
                    "overlay-input.lua".to_owned(),
                    "overlay-layout.lua".to_owned(),
                    vec![ReportedMonitor::<Physical> {
                        handle: dome_core::MonitorHandle::new(1),
                        device_name: "screen".to_string(),
                        bounds: PixelRect::<Physical>::new(0, 0, 1200, 900).to_dimension(),
                        work_area: PixelRect::<Physical>::new(0, 0, 1200, 900),
                        scale: Some(1.5),
                        cg_display_id: None,
                        gdi_device: Some("DISPLAY1".to_string()),
                    }],
                    dome_core::MonitorHandle::new(1),
                    operations,
                    Box::new(KeymapPublisher::new(KeymapView::new(), sender)),
                )
                .await
                .unwrap();
                let mut updates = core.subscribe();
                let running = tokio::task::spawn_local(core.run());
                for &id in windows {
                    handle.insert_window(
                        id,
                        Box::new(crate::platform::windows::window_server::WindowMetadata {
                            title: Some("editor".to_owned()),
                            process: "editor.exe".to_owned(),
                            process_path: None,
                            class: None,
                            aumid: None,
                            app_name: None,
                        }),
                        PixelRect::<Physical>::new(100, 100, 400, 300),
                        FractionalLength::ZERO,
                        false,
                    );
                }
                let state = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                    loop {
                        let state = updates.next().await.expect("Core publication").state;
                        if windows.iter().all(|id| state.windows.contains_key(id)) {
                            break state;
                        }
                    }
                })
                .await
                .expect("window admission publication");
                handle.request_stop();
                running.await.unwrap();
                state
            }))
    }

    fn published_monitor(
        workspace: dome_core::WorkspaceId,
    ) -> dome_core::publication::PublishedMonitor<Physical> {
        dome_core::publication::PublishedMonitor {
            handle: dome_core::MonitorHandle::new(1),
            device_name: "screen".to_string(),
            unique_name: "screen".to_string(),
            cg_display_id: None,
            gdi_device: Some("DISPLAY1".to_string()),
            bounds: PixelRect::<Physical>::new(0, 0, 1200, 900).to_dimension(),
            system_work_area: PixelRect::<Physical>::new(0, 0, 1200, 900),
            work_area: PixelRect::<Physical>::new(0, 0, 1200, 900),
            scale: Some(1.5),
            active_workspace: workspace,
            border_thickness: Length::new(4),
        }
    }

    fn published_state_with_layout(
        layout: Vec<(WindowHandle, WorkspaceEntry<Physical>)>,
        windows: &[WindowHandle],
    ) -> dome_core::publication::PublishedState<Physical> {
        let workspace = published_state(&[]).focused_workspace;
        let monitor = published_monitor(workspace);
        dome_core::publication::PublishedState {
            appearance: dome_core::config::Appearance {
                theme: dome_core::theme::Flavor::Mocha,
                font: dome_core::font::FontConfig {
                    size: 12.0,
                    family: None,
                },
            },
            monitors: vec![monitor],
            workspaces: vec![dome_core::publication::PublishedWorkspace {
                id: workspace,
                name: "1".to_string(),
                monitor: dome_core::MonitorHandle::new(1),
                attachment: dome_core::publication::Attachment::Attached,
                members: windows.to_vec(),
                selected_window: None,
                fullscreen: None,
                layout,
                containers: Vec::new(),
            }],
            windows: windows
                .iter()
                .map(|&id| {
                    (
                        id,
                        dome_core::publication::ManagedWindow {
                            metadata: Box::new(
                                crate::platform::windows::window_server::WindowMetadata {
                                    title: Some("test".to_string()),
                                    process: "test.exe".to_string(),
                                    process_path: None,
                                    class: None,
                                    aumid: None,
                                    app_name: None,
                                },
                            ),
                            workspace: Some(workspace),
                            display_mode: dome_core::publication::DisplayMode::Tiling,
                            minimized: false,
                            urgent: false,
                        },
                    )
                })
                .collect(),
            selected_window: None,
            focused_monitor: dome_core::MonitorHandle::new(1),
            focused_workspace: workspace,
        }
    }

    #[test]
    fn prepare_partial_tile_converts_border_thickness_to_logical_scale() {
        let id = WindowHandle::new(1);
        let state = published_state_with_layout(
            vec![(
                id,
                WorkspaceEntry::Tiling {
                    rectangle: PixelRect::<Physical>::new(-40, -20, 200, 120),
                    visible_rectangle: PixelRect::<Physical>::new(0, 0, 160, 100),
                    is_highlighted: true,
                    spawn_direction: None,
                    corner_radius: FractionalLength::new(8.0),
                },
            )],
            &[id],
        );
        let monitors: Vec<_> = state
            .monitors
            .iter()
            .filter_map(|m| m.scale.map(|s| (m, s)))
            .collect();
        let result = crate::platform::windows::overlays::scene::overlay_placements_from_published(
            &state, &monitors,
        );
        assert_eq!(result.borders.len(), 1);
        let border = &result.borders[0];
        assert_eq!(border.id, id);
        assert_eq!(border.thickness, FractionalLength::new(4.0 / 1.5));
        assert_eq!(border.corner_radius, FractionalLength::new(8.0));
    }

    #[test]
    fn prepare_tile_filters_empty_content_but_not_zero_radius() {
        let id = WindowHandle::new(1);
        for (name, layout_entry, border_expected) in [
            (
                "partial",
                WorkspaceEntry::Tiling {
                    rectangle: PixelRect::<Physical>::new(-40, -20, 200, 120),
                    visible_rectangle: PixelRect::<Physical>::new(0, 0, 160, 100),
                    is_highlighted: true,
                    spawn_direction: None,
                    corner_radius: FractionalLength::new(8.0),
                },
                true,
            ),
            (
                "square",
                WorkspaceEntry::Tiling {
                    rectangle: PixelRect::<Physical>::new(-40, -20, 200, 120),
                    visible_rectangle: PixelRect::<Physical>::new(0, 0, 160, 100),
                    is_highlighted: true,
                    spawn_direction: None,
                    corner_radius: FractionalLength::ZERO,
                },
                true,
            ),
            (
                "fully visible",
                WorkspaceEntry::Tiling {
                    rectangle: PixelRect::<Physical>::new(-40, -20, 200, 120),
                    visible_rectangle: PixelRect::<Physical>::new(-40, -20, 200, 120),
                    is_highlighted: true,
                    spawn_direction: None,
                    corner_radius: FractionalLength::new(8.0),
                },
                true,
            ),
            (
                "empty visible rectangle",
                WorkspaceEntry::Tiling {
                    rectangle: PixelRect::<Physical>::new(-40, -20, 200, 120),
                    visible_rectangle: PixelRect::ZERO,
                    is_highlighted: true,
                    spawn_direction: None,
                    corner_radius: FractionalLength::new(8.0),
                },
                false,
            ),
        ] {
            let state = published_state_with_layout(vec![(id, layout_entry.clone())], &[id]);
            let monitors: Vec<_> = state
                .monitors
                .iter()
                .filter_map(|m| m.scale.map(|s| (m, s)))
                .collect();
            let result =
                crate::platform::windows::overlays::scene::overlay_placements_from_published(
                    &state, &monitors,
                );
            assert_eq!(result.borders.len(), usize::from(border_expected), "{name}");
            if border_expected && let WorkspaceEntry::Tiling { corner_radius, .. } = &layout_entry {
                assert_eq!(result.borders[0].corner_radius, *corner_radius);
            }
        }
    }

    #[test]
    fn prepare_clipped_tab_band_preserves_taller_canvas_at_live_scale() {
        let mut state = published_state(&[WindowHandle::new(1), WindowHandle::new(2)]);
        let container_id = state.workspaces[0]
            .containers
            .first()
            .expect("core allocated container")
            .id;
        state.workspaces[0].containers = vec![dome_core::publication::ContainerPlacement {
            id: container_id,
            border_box: PixelRect::ZERO,
            visible_border_box: PixelRect::ZERO,
            is_tabbed: true,
            tab_bar_band: PixelRect::<Physical>::new(100, 200, 600, 48),
            visible_tab_bar_band: PixelRect::<Physical>::new(100, 200, 600, 12),
            spawn_direction: None,
            tabs: vec![
                dome_core::TabEntry {
                    child: dome_core::Child::Window(WindowHandle::new(1)),
                    title: "editor".to_string(),
                },
                dome_core::TabEntry {
                    child: dome_core::Child::Window(WindowHandle::new(2)),
                    title: "editor".to_string(),
                },
            ],
            active_tab_index: 1,
            is_highlighted: true,
        }];
        let container = state.workspaces[0].containers[0].clone();
        state.monitors[0].border_thickness = Length::new(3);
        for scale in [1.5, 2.0] {
            state.monitors[0].scale = Some(scale);
            let result =
                crate::platform::windows::overlays::scene::tab_placements_from_logical(&state);
            let tab = &result[&container_id];
            assert_eq!(
                tab.native_frame,
                PixelRect::<Physical>::new(100, 200, 600, 12)
            );
            assert_eq!(
                tab.content.surface_size,
                dome_core::FractionalSize::new(600.0 / scale, 12.0 / scale)
            );
            assert_eq!(
                tab.content.canvas_size,
                dome_core::FractionalSize::new(600.0 / scale, 48.0 / scale)
            );
            assert_eq!(tab.content.border, FractionalLength::new(3.0 / scale));
            assert_eq!(tab.content.tabs, container.tabs);
            assert_eq!(tab.content.active_index, 1);
            assert!(tab.content.is_highlighted);
        }
        state.workspaces[0].containers[0].visible_tab_bar_band = PixelRect::ZERO;
        let result = crate::platform::windows::overlays::scene::tab_placements_from_logical(&state);
        assert!(result.is_empty());
    }

    #[test]
    fn prepare_float_retains_normal_and_zero_radius_border_candidates() {
        let id = WindowHandle::new(1);
        for (name, corner_radius) in [
            ("normal float", FractionalLength::new(8.0)),
            ("zero radius float", FractionalLength::ZERO),
        ] {
            let state = published_state_with_layout(
                vec![(
                    id,
                    WorkspaceEntry::Float {
                        is_highlighted: false,
                        corner_radius,
                    },
                )],
                &[id],
            );
            let monitors: Vec<_> = state
                .monitors
                .iter()
                .filter_map(|m| m.scale.map(|s| (m, s)))
                .collect();
            let result =
                crate::platform::windows::overlays::scene::overlay_placements_from_published(
                    &state, &monitors,
                );
            assert_eq!(result.borders.len(), 1, "{name}");
            let border = &result.borders[0];
            assert_eq!(border.id, id, "{name}");
            assert_eq!(border.corner_radius, corner_radius, "{name}");
        }
    }
    #[test]
    fn native_presentation_controls_thumbnail_while_logical_selection_only_highlights() {
        use crate::platform::overlay_scene::{
            NativeAppearance, NativeAppearanceUpdate, NativeRepresentation, OverlayScene,
        };
        use crate::platform::windows::overlays::scene::render_inputs;
        let id = WindowHandle::new(1);
        let rectangle = PixelRect::new(-40, -20, 200, 120);
        let visible_rectangle = PixelRect::new(0, 0, 160, 100);
        let mut state = published_state_with_layout(
            vec![(
                id,
                WorkspaceEntry::Tiling {
                    rectangle,
                    visible_rectangle,
                    is_highlighted: true,
                    spawn_direction: None,
                    corner_radius: FractionalLength::ZERO,
                },
            )],
            &[id],
        );
        state.selected_window = Some(id);
        let mut scene = OverlayScene::new();
        scene.replace_logical_state(state.clone());
        let mut native = NativeAppearance {
            actual_frame: rectangle,
            corner_radius: FractionalLength::new(7.0),
            native_focused: false,
            representation: NativeRepresentation::Thumbnail {
                rectangle: visible_rectangle,
                source: PixelRect::new(40, 20, 160, 100),
            },
        };
        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window: id,
            appearance: native.clone(),
        });
        let first = render_inputs(&scene).unwrap();
        assert_eq!(
            first.overlays.thumbnails[&id].source_rect,
            PixelRect::new(40, 20, 160, 100)
        );
        assert!(first.overlays.borders[0].is_highlighted);
        assert_eq!(
            first.overlays.borders[0].corner_radius,
            FractionalLength::new(7.0)
        );
        native.native_focused = true;
        native.representation = NativeRepresentation::RealWindow;
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window: id,
            appearance: native.clone(),
        });
        let focused = render_inputs(&scene).unwrap();
        assert!(focused.overlays.thumbnails.is_empty());
        assert_eq!(focused.reported_frames[&id].frame, rectangle);
        scene.update_native_appearance(NativeAppearanceUpdate::Retired(id));
        scene.replace_logical_state(state);
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window: id,
            appearance: native,
        });
        let retired = render_inputs(&scene).unwrap();
        assert!(retired.overlays.thumbnails.is_empty());
        assert!(retired.overlays.retained_borders.is_empty());
        assert!(retired.overlays.borders.is_empty());
        assert!(retired.reported_frames.is_empty());
        assert!(!scene.logical().unwrap().monitors.is_empty());
    }
}
