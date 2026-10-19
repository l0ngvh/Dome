use crate::action::{Action, FocusTarget, WorkspaceInfo, WorkspaceState};
use objc2::rc::Retained;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSControlStateValueOff, NSControlStateValueOn, NSImage, NSMenu, NSMenuItem, NSStatusBar,
    NSStatusBarButton, NSStatusItem,
};
use objc2_foundation::{NSData, NSObject, NSObjectProtocol, NSSize, NSString};
use std::rc::Rc;

pub(super) struct NativeMenuBar {
    button: Retained<NSStatusBarButton>,
    status_item: StatusItem,
    on_action: Rc<dyn Fn(Action)>,
}

impl NativeMenuBar {
    pub(super) fn new(image: &NSImage, on_action: Rc<dyn Fn(Action)>) -> Self {
        let marker = MainThreadMarker::new().expect("menu bar created on main thread");
        let status_item = StatusItem(
            NSStatusBar::systemStatusBar()
                .statusItemWithLength(objc2_app_kit::NSSquareStatusItemLength),
        );
        let button = status_item
            .0
            .button(marker)
            .expect("status item has a button");
        button.setImage(Some(image));
        Self {
            button,
            status_item,
            on_action,
        }
    }

    pub(super) fn update_workspaces(&self, workspaces: &[WorkspaceInfo]) {
        let marker = MainThreadMarker::new().expect("menu bar used on main thread");
        self.button
            .setToolTip(Some(&NSString::from_str(&focused_tooltip(workspaces))));
        let entries = build_menu(workspaces, self.on_action.clone());
        self.status_item
            .0
            .setMenu(Some(&build_native_menu(marker, &entries)));
    }
}

pub(in crate::platform::macos) fn load_icon(bytes: &[u8]) -> anyhow::Result<Retained<NSImage>> {
    let data = NSData::with_bytes(bytes);
    let image = NSImage::initWithData(NSImage::alloc(), &data)
        .ok_or_else(|| anyhow::anyhow!("status bar icon must decode"))?;
    image.setSize(NSSize::new(22.0, 22.0));
    image.setTemplate(true);
    Ok(image)
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DomeMenuAction"]
    #[ivars = Rc<dyn Fn()>]
    struct MenuAction;

    unsafe impl NSObjectProtocol for MenuAction {}

    impl MenuAction {
        #[unsafe(method(menuClicked:))]
        fn menu_clicked(&self, _sender: &NSMenuItem) {
            (self.ivars())();
        }
    }
);

struct StatusItem(Retained<NSStatusItem>);

impl Drop for StatusItem {
    fn drop(&mut self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.0);
    }
}

fn make_item(mtm: MainThreadMarker, item: &MenuItem, empty: &NSString) -> Retained<NSMenuItem> {
    let title = NSString::from_str(&item.label);
    let allocated = MenuAction::alloc(mtm).set_ivars(item.action.clone());
    let action: Retained<MenuAction> = unsafe { msg_send![super(allocated), init] };
    let ns_item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &title,
            Some(sel!(menuClicked:)),
            empty,
        )
    };
    // NSMenuItem does not retain its target, so the row owns it through representedObject.
    unsafe {
        ns_item.setRepresentedObject(Some(&action));
        ns_item.setTarget(Some(&*action));
    }
    ns_item.setState(if item.checked {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    });
    ns_item
}

fn build_native_menu(mtm: MainThreadMarker, entries: &[MenuEntry]) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    let empty = NSString::from_str("");
    for entry in entries {
        match entry {
            MenuEntry::Separator => menu.addItem(&NSMenuItem::separatorItem(mtm)),
            MenuEntry::Item(item) => menu.addItem(&make_item(mtm, item, &empty)),
            MenuEntry::Submenu { label, items } => {
                let ns_title = NSString::from_str(label);
                let parent: Retained<NSMenuItem> = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(mtm),
                        &ns_title,
                        None,
                        &empty,
                    )
                };
                let submenu = NSMenu::new(mtm);
                submenu.setAutoenablesItems(false);
                for item in items {
                    submenu.addItem(&make_item(mtm, item, &empty));
                }
                parent.setSubmenu(Some(&submenu));
                menu.addItem(&parent);
            }
        }
    }
    menu
}

const STATUS_TOOLTIP_MAX_CHARS: usize = 20;

fn build_menu(workspaces: &[WorkspaceInfo], send: Rc<dyn Fn(Action)>) -> Vec<MenuEntry> {
    let mut entries = Vec::new();
    for group in group_by_monitor(workspaces) {
        let items = group
            .rows
            .iter()
            .map(|ws| MenuItem {
                label: ws.name.clone(),
                action: {
                    let action = Action::Focus {
                        target: FocusTarget::Workspace {
                            name: ws.name.clone(),
                            monitor: Some(ws.monitor.clone()),
                        },
                    };
                    let send = send.clone();
                    Rc::new(move || send(action.clone()))
                },
                checked: ws.is_focused,
            })
            .collect();
        let mut label = group.monitor.to_string();
        if group.detached {
            label.push_str(" (detached)");
        }
        entries.push(MenuEntry::Submenu { label, items });
    }
    entries.push(MenuEntry::Separator);
    entries.push(MenuEntry::Item(MenuItem {
        label: "Exit Dome".to_string(),
        action: Rc::new(move || send(Action::Exit)),
        checked: false,
    }));
    entries
}

fn truncate_tooltip(name: &str) -> String {
    if name.chars().count() <= STATUS_TOOLTIP_MAX_CHARS {
        return name.to_string();
    }
    let cutoff: String = name.chars().take(STATUS_TOOLTIP_MAX_CHARS - 1).collect();
    format!("{cutoff}\u{2026}")
}

fn focused_tooltip(workspaces: &[WorkspaceInfo]) -> String {
    workspaces
        .iter()
        .find(|w| w.is_focused)
        .map(|w| truncate_tooltip(&w.name))
        .unwrap_or_default()
}

struct MonitorGroup<'a> {
    monitor: &'a str,
    detached: bool,
    rows: Vec<&'a WorkspaceInfo>,
}

fn group_by_monitor(workspaces: &[WorkspaceInfo]) -> Vec<MonitorGroup<'_>> {
    let mut groups: Vec<MonitorGroup> = Vec::new();
    for ws in workspaces {
        let slot = match groups.iter_mut().find(|g| g.monitor == ws.monitor) {
            Some(g) => g,
            None => {
                groups.push(MonitorGroup {
                    monitor: &ws.monitor,
                    detached: true,
                    rows: Vec::new(),
                });
                groups.last_mut().unwrap()
            }
        };
        slot.rows.push(ws);
        if ws.state == WorkspaceState::Attached {
            slot.detached = false;
        }
    }
    groups
}

#[derive(Clone)]
struct MenuItem {
    label: String,
    action: Rc<dyn Fn()>,
    checked: bool,
}

impl std::fmt::Debug for MenuItem {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MenuItem")
            .field("label", &self.label)
            .field("checked", &self.checked)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug)]
enum MenuEntry {
    Item(MenuItem),
    Separator,
    Submenu { label: String, items: Vec<MenuItem> },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn menu_selection_restores_workspace_on_its_monitor_through_application_channel() {
        use crate::platform::macos::overlays::scene::workspaces_from_published;
        use crate::platform::macos::window_server::compositor_tests::{
            CompositorHarness, primary_monitor,
        };
        use crate::platform::macos::window_server::{SimulatedWindowServer, acquire_test_window};
        use dome_core::{Logical, MonitorHandle, PixelRect, ReportedMonitor, WindowHandle};

        tokio::task::LocalSet::new()
            .run_until(async {
                let id = WindowHandle::new(41);
                let initial = PixelRect::new(70, 90, 300, 200);
                let secondary = PixelRect::new(1200, 20, 900, 780);
                let monitors: Vec<ReportedMonitor<Logical>> = [
                    primary_monitor(),
                    ReportedMonitor {
                        handle: MonitorHandle::new(20),
                        device_name: "Secondary".into(),
                        bounds: PixelRect::new(1200, 0, 900, 800).to_dimension(),
                        work_area: secondary,
                        scale: Some(2.0),
                        cg_display_id: Some(20),
                        gdi_device: None,
                    },
                ]
                .into();
                let windows = SimulatedWindowServer::new(&[(id, initial)]);
                let mut harness = CompositorHarness::start(
                    "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
                    monitors,
                    windows,
                )
                .await;
                harness.handle().handle_action(Action::Focus {
                    target: FocusTarget::Workspace {
                        name: "work".into(),
                        monitor: Some("Secondary".into()),
                    },
                });
                harness.step();
                acquire_test_window(&harness.server, &harness.windows, id, initial);
                harness.deliver_notifications();
                harness.step();
                assert_eq!(harness.windows.frame(id), secondary);

                harness.handle().handle_action(Action::Focus {
                    target: FocusTarget::Workspace {
                        name: "away".into(),
                        monitor: Some("Secondary".into()),
                    },
                });
                harness.step();
                harness.handle().handle_action(Action::Focus {
                    target: FocusTarget::Workspace {
                        name: "work".into(),
                        monitor: Some("Primary".into()),
                    },
                });
                harness.step();
                let before = workspaces_from_published(&harness.latest);
                assert!(before.iter().any(|row| {
                    row.name == "work" && row.monitor == "Primary" && row.is_focused
                }));
                assert!(before.iter().any(|row| {
                    row.name == "work" && row.monitor == "Secondary" && !row.is_visible
                }));
                assert_ne!(harness.windows.frame(id), secondary);
                let handle = harness.handle();
                let menu = build_menu(
                    &before,
                    Rc::new(move |action| handle.handle_action(action)),
                );
                let items = menu
                    .iter()
                    .find_map(|entry| match entry {
                        MenuEntry::Submenu { label, items } if label == "Secondary" => {
                            Some(items)
                        }
                        _ => None,
                    })
                    .expect("attached secondary monitor submenu");
                (items.iter().find(|item| item.label == "work").unwrap().action)();
                harness.step();
                let after = workspaces_from_published(&harness.latest);
                assert!(after.iter().any(|row| {
                    row.name == "work"
                        && row.monitor == "Secondary"
                        && row.is_focused
                        && row.is_visible
                        && row.cg_display_id == Some(20)
                }));
                assert!(after.iter().any(|row| {
                    row.name == "work" && row.monitor == "Primary" && !row.is_focused
                }));
                assert_eq!(harness.windows.frame(id), secondary);
                assert!(!harness.windows.minimized(id));
                harness.shutdown();
            })
            .await;
    }

    fn workspace(name: &str, monitor: &str, state: WorkspaceState, focused: bool) -> WorkspaceInfo {
        WorkspaceInfo {
            name: name.into(),
            monitor: monitor.into(),
            state,
            cg_display_id: None,
            gdi_device: None,
            is_focused: focused,
            is_visible: focused,
        }
    }

    #[test]
    fn build_menu_with_interleaved_monitors_groups_labels_and_marks_focused_workspace() {
        let workspaces = [
            workspace("Code", "Built-in", WorkspaceState::Attached, false),
            workspace("Notes", "Desk", WorkspaceState::Parked, false),
            workspace("Terminal", "Built-in", WorkspaceState::Attached, true),
        ];
        let menu = build_menu(
            &workspaces,
            Rc::new(|_| panic!("painting menu must not run actions")),
        );
        let [
            MenuEntry::Submenu { label, items },
            MenuEntry::Submenu {
                label: detached_label,
                items: detached_items,
            },
            MenuEntry::Separator,
            MenuEntry::Item(exit),
        ] = menu.as_slice()
        else {
            panic!("monitor submenus followed by exit");
        };
        assert_eq!(label, "Built-in");
        assert_eq!(
            items
                .iter()
                .map(|item| (item.label.as_str(), item.checked))
                .collect::<Vec<_>>(),
            [("Code", false), ("Terminal", true)]
        );
        assert_eq!(detached_label, "Desk (detached)");
        assert_eq!(detached_items[0].label, "Notes");
        assert!(!detached_items[0].checked);
        assert_eq!(exit.label, "Exit Dome");
        assert!(!exit.checked);
        assert_eq!(focused_tooltip(&workspaces), "Terminal");
    }

    #[test]
    fn parked_workspace_row_focuses_it_through_its_origin_monitor() {
        let workspaces = [
            workspace("Code", "Built-in", WorkspaceState::Attached, true),
            workspace("Notes", "Desk", WorkspaceState::Parked, false),
        ];
        let sent = Rc::new(std::cell::RefCell::new(Vec::new()));
        let menu = build_menu(&workspaces, {
            let sent = sent.clone();
            Rc::new(move |action| sent.borrow_mut().push(action))
        });
        let item = menu
            .iter()
            .find_map(|entry| match entry {
                MenuEntry::Submenu { label, items } if label == "Desk (detached)" => items.first(),
                _ => None,
            })
            .expect("detached Desk submenu");
        (item.action)();
        assert!(matches!(
            sent.borrow().as_slice(),
            [Action::Focus {
                target: FocusTarget::Workspace {
                    name,
                    monitor: Some(monitor),
                },
            }] if name == "Notes" && monitor == "Desk"
        ));
    }

    #[test]
    fn build_tooltip_with_long_unicode_workspace_truncates_at_character_boundary() {
        let name = "日本語".repeat(8);
        let workspaces = [workspace(&name, "Desk", WorkspaceState::Attached, true)];
        assert_eq!(
            focused_tooltip(&workspaces),
            format!("{}日…", "日本語".repeat(6))
        );
        assert_eq!(
            focused_tooltip(&[workspace("Hidden", "Desk", WorkspaceState::Attached, false)]),
            ""
        );
    }
}
