use super::*;
use crate::action::ToggleTarget;

mod fallback;

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn exclusive_fullscreen_observation_blocks_layout_and_workspace_writes() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        application.workspace("home").await;
        let id = application.window("exclusive").await;
        application.windows.external_move(id, AREA);
        application.core_handle.set_fullscreen(id, false);
        let inputs = application
            .wait_for(
                "exclusive fullscreen restriction and presentation",
                |application, inputs| {
                    application
                        .scene
                        .logical()
                        .unwrap()
                        .windows
                        .get(&id)
                        .map(|window| window.display_mode)
                        == Some(dome_core::DisplayMode::Fullscreen)
                        && inputs.overlays.borders.is_empty()
                        && inputs.overlays.retained_borders.contains(&id)
                        && inputs.taskbar.get(&id) == Some(&true)
                },
            )
            .await;
        assert_eq!(
            application
                .scene
                .logical()
                .unwrap()
                .windows
                .get(&id)
                .map(|window| window.display_mode),
            Some(dome_core::DisplayMode::Fullscreen)
        );
        assert!(inputs.overlays.borders.is_empty());
        assert!(inputs.overlays.retained_borders.contains(&id));
        assert!(inputs.taskbar[&id]);
        application
            .action(Action::Toggle {
                target: ToggleTarget::Float,
            })
            .await;
        application.action(Action::Grow).await;
        let after = application.action(workspace_action("away")).await;
        assert!(
            after
                .workspaces
                .iter()
                .any(|workspace| workspace.name == "home" && workspace.is_focused)
        );
        assert_eq!(application.windows.frame(id), AREA);
        assert!(!application.windows.minimized(id));
    })
    .await;
}
