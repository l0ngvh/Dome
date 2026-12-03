use crate::win32::{Result, handle, number};
use serde_json::{Value, json};
use std::{
    io::{BufRead, Write},
    sync::mpsc,
    thread,
};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{COLOR_WINDOW, HBRUSH},
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, MSG,
            PostThreadMessageW, RegisterClassW, SW_SHOWNOACTIVATE, SetParent, ShowWindow,
            TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_QUIT, WNDCLASSW,
            WS_CAPTION, WS_CHILD, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_SYSMENU, WS_VISIBLE,
        },
    },
    core::{PCWSTR, w},
};

const CLASS_NAME: PCWSTR = w!("DomeDestroyEventsSpike");
const DESTROY_PARENT: u32 = WM_APP + 1;
const EXIT_THREAD: u32 = WM_APP + 2;

struct ParentWindows {
    thread_id: u32,
    parent: usize,
    adopted: usize,
    child_control: usize,
    nested_child_control: usize,
    owned_popup: usize,
}

struct OtherThreadWindow {
    thread_id: u32,
    window: usize,
}

unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn instance() -> Result<HINSTANCE> {
    Ok(HINSTANCE::from(unsafe { GetModuleHandleW(None) }?))
}

pub fn register_class() -> Result<()> {
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_procedure),
        hInstance: instance()?,
        hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as usize as *mut _),
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err(windows::core::Error::from_thread().into());
    }
    Ok(())
}

/// For a window with `WS_CHILD`, `parent_or_owner` is its parent. For any other
/// window it is the owner, which is how `CreateWindowExW` reads that argument.
pub fn create(
    title: PCWSTR,
    style: WINDOW_STYLE,
    rect: (i32, i32, i32, i32),
    parent_or_owner: Option<usize>,
) -> Result<usize> {
    create_with_ex_style(WINDOW_EX_STYLE(0), title, style, rect, parent_or_owner)
}

pub fn create_with_ex_style(
    ex_style: WINDOW_EX_STYLE,
    title: PCWSTR,
    style: WINDOW_STYLE,
    (x, y, width, height): (i32, i32, i32, i32),
    parent_or_owner: Option<usize>,
) -> Result<usize> {
    let window = unsafe {
        CreateWindowExW(
            ex_style,
            CLASS_NAME,
            title,
            style,
            x,
            y,
            width,
            height,
            parent_or_owner.map(handle),
            None,
            Some(instance()?),
            None,
        )
    }?;
    Ok(number(window))
}

pub fn show(window: usize) {
    unsafe {
        let _ = ShowWindow(handle(window), SW_SHOWNOACTIVATE);
    }
}

/// `SetParent` leaves `WS_CHILD` unset on a window that never had it, which is the
/// adopted case under test.
fn adopt(window: usize, parent: usize) -> Result<()> {
    unsafe { SetParent(handle(window), Some(handle(parent))) }?;
    show(window);
    Ok(())
}

fn create_parent_windows() -> Result<ParentWindows> {
    let parent = create(
        w!("destroy spike parent"),
        WS_OVERLAPPEDWINDOW,
        (60, 60, 520, 340),
        None,
    )?;
    let adopted = create(
        w!("destroy spike adopted, same thread"),
        WS_OVERLAPPEDWINDOW,
        (10, 10, 220, 130),
        None,
    )?;
    adopt(adopted, parent)?;
    let child_control = create(
        w!("child control"),
        WS_CHILD | WS_VISIBLE,
        (10, 160, 180, 110),
        Some(parent),
    )?;
    let nested_child_control = create(
        w!("nested child control"),
        WS_CHILD | WS_VISIBLE,
        (10, 10, 80, 50),
        Some(child_control),
    )?;
    let owned_popup = create(
        w!("destroy spike owned popup"),
        WS_POPUP | WS_CAPTION | WS_SYSMENU,
        (600, 60, 240, 150),
        Some(parent),
    )?;
    show(parent);
    show(owned_popup);
    Ok(ParentWindows {
        thread_id: unsafe { GetCurrentThreadId() },
        parent,
        adopted,
        child_control,
        nested_child_control,
        owned_popup,
    })
}

pub fn dispatch(message: &MSG) {
    unsafe {
        let _ = TranslateMessage(message);
        DispatchMessageW(message);
    }
}

fn parent_thread(
    created: mpsc::Sender<std::result::Result<ParentWindows, String>>,
    destroyed: mpsc::Sender<std::result::Result<(), String>>,
) {
    let windows = match create_parent_windows() {
        Ok(windows) => windows,
        Err(error) => {
            let _ = created.send(Err(error.to_string()));
            return;
        }
    };
    let parent = windows.parent;
    let _ = created.send(Ok(windows));
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        if message.hwnd.is_invalid() {
            match message.message {
                DESTROY_PARENT => {
                    let result = unsafe { DestroyWindow(handle(parent)) };
                    let _ = destroyed.send(result.map_err(|error| error.to_string()));
                    continue;
                }
                // Returning ends the thread without destroying its windows, so the
                // system destroys them as part of thread exit.
                EXIT_THREAD => return,
                _ => {}
            }
        }
        dispatch(&message);
    }
}

fn other_thread(
    parent: usize,
    created: mpsc::Sender<std::result::Result<OtherThreadWindow, String>>,
) {
    let window = create(
        w!("destroy spike adopted, other thread"),
        WS_OVERLAPPEDWINDOW,
        (250, 10, 220, 130),
        None,
    )
    .and_then(|window| adopt(window, parent).map(|()| window));
    let window = match window {
        Ok(window) => window,
        Err(error) => {
            let _ = created.send(Err(error.to_string()));
            return;
        }
    };
    let thread_id = unsafe { GetCurrentThreadId() };
    let _ = created.send(Ok(OtherThreadWindow { thread_id, window }));
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        dispatch(&message);
    }
}

pub fn emit(value: Value) -> Result<()> {
    let mut output = std::io::stdout().lock();
    writeln!(output, "{value}")?;
    output.flush()?;
    Ok(())
}

pub fn read_command() -> Result<String> {
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line)? == 0 {
        return Err("collector closed the fixture input".into());
    }
    Ok(line.trim().to_string())
}

pub fn post(thread_id: u32, message: u32) -> Result<()> {
    unsafe { PostThreadMessageW(thread_id, message, WPARAM(0), LPARAM(0)) }?;
    Ok(())
}

pub fn setup_failed<T>(error: String) -> Result<T> {
    emit(json!({"kind": "setup_failed", "error": error}))?;
    Err(error.into())
}

/// Runs in a separate process so that the collector's `WINEVENT_SKIPOWNPROCESS`
/// hook sees these windows the way Dome sees another application's windows.
pub fn run() -> Result<()> {
    register_class()?;
    let (created_sender, created) = mpsc::channel();
    let (destroyed_sender, destroyed) = mpsc::channel();
    let mut parent_thread = Some(thread::spawn(move || {
        parent_thread(created_sender, destroyed_sender)
    }));
    let parent_windows = match created.recv()? {
        Ok(windows) => windows,
        Err(error) => return setup_failed(error),
    };
    let parent = parent_windows.parent;
    let (other_sender, other) = mpsc::channel();
    let other_thread = thread::spawn(move || other_thread(parent, other_sender));
    let other = match other.recv()? {
        Ok(window) => window,
        Err(error) => return setup_failed(error),
    };
    emit(json!({
        "kind": "setup",
        "handles": {
            "parent": parent_windows.parent,
            "adopted_same_thread": parent_windows.adopted,
            "adopted_other_thread": other.window,
            "child_control": parent_windows.child_control,
            "nested_child_control": parent_windows.nested_child_control,
            "owned_popup": parent_windows.owned_popup,
        },
    }))?;

    match read_command()?.as_str() {
        "destroy_parent" => {
            post(parent_windows.thread_id, DESTROY_PARENT)?;
            let result = destroyed.recv()?;
            emit(json!({"kind": "acted", "error": result.err()}))?;
        }
        "exit_thread" => {
            post(parent_windows.thread_id, EXIT_THREAD)?;
            if let Some(thread) = parent_thread.take() {
                let _ = thread.join();
            }
            emit(json!({"kind": "acted", "error": null}))?;
        }
        command => return Err(format!("unknown fixture command {command:?}").into()),
    }

    read_command()?;
    // A thread that already exited rejects the post, which needs no handling.
    let _ = post(parent_windows.thread_id, WM_QUIT);
    let _ = post(other.thread_id, WM_QUIT);
    if let Some(thread) = parent_thread {
        let _ = thread.join();
    }
    let _ = other_thread.join();
    Ok(())
}
