use crate::WindowHandle;
use crate::action::{Action, MoveTarget};
use crate::tests::fixtures::{TestDome, window};

type Leave = fn(&mut TestDome, WindowHandle);

/// The one successor guarantee: when the focused window leaves its workspace,
/// the window that had focus before it is selected.
#[test]
fn focused_window_leaving_selects_the_window_focused_before_it() {
    let leaves: [(&str, Leave); 3] = [
        ("close", |dome, leaving| dome.close(leaving)),
        ("minimize", |dome, leaving| dome.minimize(leaving)),
        ("move to workspace", |dome, _| {
            dome.run_action(Action::Move {
                target: MoveTarget::Workspace {
                    name: "1".into(),
                    monitor: None,
                },
            });
        }),
    ];
    for (name, leave) in leaves {
        let mut dome = TestDome::new("return {}");
        let earlier = dome.open_focused(window("earlier"));
        dome.open_focused(window("neighbour"));
        let leaving = dome.open_focused(window("leaving"));
        dome.focus(earlier);
        dome.focus(leaving);
        leave(&mut dome, leaving);
        let state = dome.publish(dome.now()).state;
        assert_eq!(state.selected_window, Some(earlier), "{name}");
    }
}
