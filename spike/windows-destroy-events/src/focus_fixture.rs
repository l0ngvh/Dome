use crate::{
    fixture::{
        create, create_with_ex_style, dispatch, emit, post, read_command, register_class,
        setup_failed, show,
    },
    win32::{Result, handle},
};
use serde_json::json;
use std::{sync::mpsc, thread};
use windows::{
    Win32::{
        System::Threading::GetCurrentThreadId,
        UI::WindowsAndMessaging::{
            GetMessageW, MSG, SetParent, WM_APP, WM_QUIT, WS_CAPTION, WS_CHILD, WS_EX_TOPMOST,
            WS_OVERLAPPEDWINDOW, WS_POPUP, WS_SYSMENU, WS_VISIBLE,
        },
    },
    core::w,
};

const ADOPT_THEN_SHOW: u32 = WM_APP + 3;
const SHOW_THEN_ADOPT: u32 = WM_APP + 4;

struct ParentThreadWindows {
    thread_id: u32,
    handles: Vec<(&'static str, usize)>,
}

fn adopt(window: usize, parent: usize) -> Result<()> {
    unsafe { SetParent(handle(window), Some(handle(parent))) }?;
    Ok(())
}

/// The top-level windows are topmost so that the user's other windows cannot
/// cover a click target. Each click target's centre stays clear of every other
/// window, so a click there lands on that window alone.
fn create_parent_windows() -> Result<ParentThreadWindows> {
    let parent = create_with_ex_style(
        WS_EX_TOPMOST,
        w!("focus spike parent"),
        WS_OVERLAPPEDWINDOW,
        (60, 60, 720, 460),
        None,
    )?;
    let adopted = create(
        w!("focus spike adopted, same thread"),
        WS_OVERLAPPEDWINDOW,
        (20, 20, 260, 150),
        None,
    )?;
    adopt(adopted, parent)?;
    show(adopted);
    let child_control = create(
        w!("child control"),
        WS_CHILD | WS_VISIBLE,
        (20, 200, 300, 180),
        Some(parent),
    )?;
    let nested_child_control = create(
        w!("nested child control"),
        WS_CHILD | WS_VISIBLE,
        (180, 20, 100, 80),
        Some(child_control),
    )?;
    let owned_popup = create_with_ex_style(
        WS_EX_TOPMOST,
        w!("focus spike owned popup"),
        WS_POPUP | WS_CAPTION | WS_SYSMENU,
        (820, 60, 260, 160),
        Some(parent),
    )?;
    let neutral = create_with_ex_style(
        WS_EX_TOPMOST,
        w!("focus spike neutral"),
        WS_OVERLAPPEDWINDOW,
        (820, 260, 260, 160),
        None,
    )?;
    show(parent);
    show(owned_popup);
    show(neutral);
    Ok(ParentThreadWindows {
        thread_id: unsafe { GetCurrentThreadId() },
        handles: vec![
            ("parent", parent),
            ("adopted_same_thread", adopted),
            ("child_control", child_control),
            ("nested_child_control", nested_child_control),
            ("owned_popup", owned_popup),
            ("neutral", neutral),
        ],
    })
}

/// Creates a window and adopts it while the collector's hooks run, so the hooks
/// can see whether `SetParent` raises `EVENT_OBJECT_PARENTCHANGE` and what Dome's
/// discovery would see for the window's show event.
fn adopt_new(parent: usize, show_first: bool) -> Result<usize> {
    let window = create(
        w!("focus spike adopted under the hooks"),
        WS_OVERLAPPEDWINDOW,
        (360, 200, 120, 80),
        None,
    )?;
    if show_first {
        show(window);
        adopt(window, parent)?;
    } else {
        adopt(window, parent)?;
        show(window);
    }
    Ok(window)
}

fn parent_thread(
    created: mpsc::Sender<std::result::Result<ParentThreadWindows, String>>,
    adopted: mpsc::Sender<std::result::Result<usize, String>>,
) {
    let windows = match create_parent_windows() {
        Ok(windows) => windows,
        Err(error) => {
            let _ = created.send(Err(error.to_string()));
            return;
        }
    };
    let parent = windows.handles[0].1;
    let _ = created.send(Ok(windows));
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        if message.hwnd.is_invalid()
            && (message.message == ADOPT_THEN_SHOW || message.message == SHOW_THEN_ADOPT)
        {
            let result = adopt_new(parent, message.message == SHOW_THEN_ADOPT);
            let _ = adopted.send(result.map_err(|error| error.to_string()));
            continue;
        }
        dispatch(&message);
    }
}

fn other_thread(parent: usize, created: mpsc::Sender<std::result::Result<(u32, usize), String>>) {
    let window = create(
        w!("focus spike adopted, other thread"),
        WS_OVERLAPPEDWINDOW,
        (340, 20, 340, 150),
        None,
    )
    .and_then(|window| {
        adopt(window, parent)?;
        show(window);
        Ok(window)
    });
    match window {
        Ok(window) => {
            let _ = created.send(Ok((unsafe { GetCurrentThreadId() }, window)));
        }
        Err(error) => {
            let _ = created.send(Err(error.to_string()));
            return;
        }
    }
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        dispatch(&message);
    }
}

/// Runs in a separate process for the same reason as the destroy fixture: the
/// collector's `WINEVENT_SKIPOWNPROCESS` hooks must see another process's windows.
pub fn run() -> Result<()> {
    register_class()?;
    let (created_sender, created) = mpsc::channel();
    let (adopted_sender, adopted) = mpsc::channel();
    let parent_thread = thread::spawn(move || parent_thread(created_sender, adopted_sender));
    let windows = match created.recv()? {
        Ok(windows) => windows,
        Err(error) => return setup_failed(error),
    };
    let parent = windows.handles[0].1;
    let (other_sender, other) = mpsc::channel();
    let other_thread = thread::spawn(move || other_thread(parent, other_sender));
    let (other_thread_id, other_window) = match other.recv()? {
        Ok(window) => window,
        Err(error) => return setup_failed(error),
    };
    let mut handles = serde_json::Map::new();
    for (role, window) in windows.handles.iter().copied() {
        handles.insert(role.into(), json!(window));
    }
    handles.insert("adopted_other_thread".into(), json!(other_window));
    emit(json!({"kind": "setup", "handles": handles}))?;

    loop {
        let command = read_command()?;
        let message = match command.as_str() {
            "adopt_then_show" => ADOPT_THEN_SHOW,
            "show_then_adopt" => SHOW_THEN_ADOPT,
            "finish" => break,
            command => return Err(format!("unknown focus fixture command {command:?}").into()),
        };
        post(windows.thread_id, message)?;
        let reply = match adopted.recv()? {
            Ok(window) => json!({"kind": "adopted", "hwnd": window, "error": null}),
            Err(error) => json!({"kind": "adopted", "hwnd": null, "error": error}),
        };
        emit(reply)?;
    }
    let _ = post(windows.thread_id, WM_QUIT);
    let _ = post(other_thread_id, WM_QUIT);
    let _ = parent_thread.join();
    let _ = other_thread.join();
    Ok(())
}
