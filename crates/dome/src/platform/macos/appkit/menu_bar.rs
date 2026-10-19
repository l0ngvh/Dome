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
            MenuEntry::Submenu {
                label,
                items,
                enabled,
            } => {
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
                parent.setEnabled(*enabled);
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
        let enabled = !group.detached;
        entries.push(MenuEntry::Submenu {
            label,
            items,
            enabled,
        });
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
    Submenu {
        label: String,
        items: Vec<MenuItem>,
        enabled: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn menu_selection_restores_workspace_on_its_monitor_through_application_channel() {
        use crate::platform::keymap::{KeymapPublisher, KeymapView};
        use crate::platform::macos::EventSender;
        use crate::platform::macos::appkit::SimulatedNativeServices;
        use crate::platform::macos::dome::compositor::tests::CoreCompositor;
        use crate::platform::macos::overlays::scene::workspaces_from_published;
        use crate::platform::macos::window_server::{
            NativeWindowServer, SimulatedWindowServer, acquire_test_window,
        };
        use dome_core::{
            Dome, Logical, MonitorHandle, PixelRect, PlatformOperations, ReportedMonitor,
            WindowHandle,
        };
        use futures::StreamExt;
        use std::time::Duration;

        tokio::task::LocalSet::new().run_until(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                let id = WindowHandle::new(41);
                let initial = PixelRect::new(70, 90, 300, 200);
                let secondary = PixelRect::new(1200, 20, 900, 780);
                let windows = SimulatedWindowServer::new(&[(id, initial)]);
                let (events, receiver) = EventSender::channel();
                let (server, notifications) = NativeWindowServer::new(windows.suspended.clone(), Box::new(SimulatedNativeServices::new()), events, receiver);
                let monitors: Vec<ReportedMonitor<Logical>> = [(10, "Primary", PixelRect::new(0, 20, 1200, 780)), (20, "Secondary", secondary)].into_iter().map(|(id, name, area)| ReportedMonitor {
                    handle: MonitorHandle::new(id), device_name: name.into(), bounds: PixelRect::new(area.x().value(), 0, area.width().value(), 800).to_dimension(), work_area: area,
                    scale: Some(2.0), cg_display_id: Some(id as u32), gdi_device: None,
                }).collect();
                let (keymaps, _keymap_receiver) = std::sync::mpsc::channel();
                let (core, handle) = Dome::new("menu.lua".into(), "unused.json".into(), monitors, MonitorHandle::new(10), PlatformOperations {
                    read_file: Box::new(|path| Box::pin(async move {
                        if path == "menu.lua" { Ok("return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }".into()) }
                        else { Err(std::io::Error::from(std::io::ErrorKind::NotFound).into()) }
                    })),
                    save_layout: Box::new(|_, _| panic!("unexpected save")), execute: Box::new(|_, _| panic!("unexpected execute")), launch_completion: Box::new(|_, _| panic!("unexpected launch")),
                    set_log_level: Box::new(|_| {}), sync_login_item: Box::new(|_| {}), exit: Box::new(|| panic!("unexpected exit")),
                }, Box::new(KeymapPublisher::new(KeymapView::new(), keymaps))).await.unwrap();
                let mut coordination = CoreCompositor::start(core, handle, server.clone(), notifications, 2);
                coordination.core_handle.handle_action(Action::Focus { target: FocusTarget::Workspace { name: "work".into(), monitor: Some("Secondary".into()) } });
                loop {
                    let state = coordination.publications.next().await.unwrap().state;
                    if workspaces_from_published(&state).iter().any(|row| row.name == "work" && row.monitor == "Secondary" && row.is_focused) { break; }
                }
                acquire_test_window(&server, &windows, id, initial);
                while windows.frame(id) != secondary { tokio::time::sleep(Duration::from_millis(5)).await; }
                coordination.core_handle.handle_action(Action::Focus { target: FocusTarget::Workspace { name: "away".into(), monitor: Some("Secondary".into()) } });
                coordination.core_handle.handle_action(Action::Focus { target: FocusTarget::Workspace { name: "work".into(), monitor: Some("Primary".into()) } });
                let mut before = Vec::new();
                loop {
                    tokio::select! {
                        update = coordination.publications.next() => before = workspaces_from_published(&update.unwrap().state),
                        () = tokio::time::sleep(Duration::from_millis(5)) => {},
                    }
                    if before.iter().any(|row| row.name == "work" && row.monitor == "Primary" && row.is_focused)
                        && before.iter().any(|row| row.name == "work" && row.monitor == "Secondary" && !row.is_visible)
                        && windows.frame(id) != secondary { break; }
                }
                let handle = coordination.core_handle.clone();
                let menu = build_menu(&before, Rc::new(move |action| handle.handle_action(action)));
                let items = menu.iter().find_map(|entry| match entry {
                    MenuEntry::Submenu { label, items, enabled } if label == "Secondary" && *enabled => Some(items),
                    _ => None,
                }).expect("attached secondary monitor submenu");
                (items.iter().find(|item| item.label == "work").unwrap().action)();
                let mut after = Vec::new();
                loop {
                    tokio::select! {
                        update = coordination.publications.next() => after = workspaces_from_published(&update.unwrap().state),
                        () = tokio::time::sleep(Duration::from_millis(5)) => {},
                    }
                    if after.iter().any(|row| row.name == "work" && row.monitor == "Secondary" && row.is_focused && row.is_visible && row.cg_display_id == Some(20))
                        && windows.frame(id) == secondary { break; }
                }
                assert!(after.iter().any(|row| row.name == "work" && row.monitor == "Primary" && !row.is_focused));
                assert!(!windows.minimized(id));
                coordination.shutdown().await;
            }).await.expect("menu callback publication and placement");
        }).await;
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
            MenuEntry::Submenu {
                label,
                items,
                enabled,
            },
            MenuEntry::Submenu {
                label: detached_label,
                items: detached_items,
                enabled: detached_enabled,
            },
            MenuEntry::Separator,
            MenuEntry::Item(exit),
        ] = menu.as_slice()
        else {
            panic!("monitor submenus followed by exit");
        };
        assert_eq!(label, "Built-in");
        assert!(*enabled);
        assert_eq!(
            items
                .iter()
                .map(|item| (item.label.as_str(), item.checked))
                .collect::<Vec<_>>(),
            [("Code", false), ("Terminal", true)]
        );
        assert_eq!(detached_label, "Desk (detached)");
        assert!(!detached_enabled);
        assert_eq!(detached_items[0].label, "Notes");
        assert!(!detached_items[0].checked);
        assert_eq!(exit.label, "Exit Dome");
        assert!(!exit.checked);
        assert_eq!(focused_tooltip(&workspaces), "Terminal");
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
