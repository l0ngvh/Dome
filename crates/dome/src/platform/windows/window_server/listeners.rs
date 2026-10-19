use std::cell::OnceCell;
use std::thread::JoinHandle;
use std::time::Instant;
use tokio::sync::oneshot;

use anyhow::{Result, anyhow};
use windows::Win32::Foundation::{GetLastError, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_CREATE, EVENT_OBJECT_DESTROY,
    EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SHOW,
    EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
    EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZESTART,
    GetForegroundWindow, GetMessageW, MSG, OBJID_WINDOW, PM_NOREMOVE, PeekMessageW,
    PostThreadMessageW, TranslateMessage, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT,
};

use crate::platform::windows::events::{BackgroundCommand, EventSender};
use crate::platform::windows::window_server::NativeEvent;

pub(super) struct EventHookHandle {
    thread_id: u32,
    join_handle: Option<JoinHandle<()>>,
}

impl Drop for EventHookHandle {
    fn drop(&mut self) {
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) }
            .inspect_err(|error| tracing::debug!(%error, thread_id = self.thread_id, operation = "stop_event_hooks", "Event hook quit delivery failed, hook may already be stopped"));
        if let Some(thread) = self.join_handle.take()
            && thread.join().is_err()
        {
            tracing::error!("Event hook thread panicked");
        }
    }
}

pub(super) async fn start_event_hooks(
    observations: EventSender<NativeEvent>,
    shutdown: EventSender<BackgroundCommand>,
) -> Result<EventHookHandle> {
    let (event_ready, event_readiness) = oneshot::channel();
    let event_thread = std::thread::Builder::new()
        .name("dome-event-hooks".to_owned())
        .spawn(move || run_event_hooks(observations, shutdown, event_ready))?;
    let (mut handle, event_thread) =
        crate::platform::startup::finish_thread_start(event_readiness, event_thread).await?;
    handle.join_handle = Some(event_thread);
    Ok(handle)
}

pub(super) fn run_event_hooks(
    sender: EventSender<NativeEvent>,
    shutdown: EventSender<BackgroundCommand>,
    ready: oneshot::Sender<Result<EventHookHandle>>,
) {
    let _shutdown = StopApplicationOnExit(shutdown);
    let thread_id = unsafe { GetCurrentThreadId() };
    let _ = unsafe { PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE) };
    let _hooks = match install_event_hooks(sender) {
        Ok(hooks) => hooks,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let handle = EventHookHandle {
        thread_id,
        join_handle: None,
    };
    if ready.send(Ok(handle)).is_err() {
        return;
    }
    let mut message = MSG::default();
    loop {
        let result = unsafe { GetMessageW(&mut message, None, 0, 0) }.0;
        if result <= 0 {
            if result < 0 {
                tracing::error!(error = %windows::core::Error::from_thread(), "Event hook message pump failed");
            }
            break;
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

struct StopApplicationOnExit(EventSender<BackgroundCommand>);

impl Drop for StopApplicationOnExit {
    fn drop(&mut self) {
        if let Err(error) = self.0.send(BackgroundCommand::Stop) {
            tracing::debug!(%error, "Background already stopped");
        }
    }
}

thread_local! {
    static SENDER: OnceCell<EventSender<NativeEvent>> = const { OnceCell::new() };
}

struct EventHooks(Vec<HWINEVENTHOOK>);

impl Drop for EventHooks {
    fn drop(&mut self) {
        tracing::info!(
            operation = "unhook_events",
            hook_count = self.0.len(),
            "Native window observation stopping"
        );
        for hook in &self.0 {
            if !unsafe { UnhookWinEvent(*hook) }.as_bool() {
                tracing::warn!(operation = "UnhookWinEvent", hook = ?hook, "Native event hook removal failed");
            }
        }
    }
}

fn install_event_hooks(sender: EventSender<NativeEvent>) -> Result<EventHooks> {
    SENDER.with(|s| s.set(sender).ok());

    // SetWinEventHook accepts contiguous ranges. One broad range would deliver
    // thousands of unrelated events between the groups below.
    let ranges = [
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MOVESIZEEND),
        (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
        (EVENT_OBJECT_CREATE, EVENT_OBJECT_NAMECHANGE),
        (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
    ];

    let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
    let mut hooks = EventHooks(Vec::with_capacity(ranges.len()));

    for (min, max) in ranges {
        let hook = unsafe { SetWinEventHook(min, max, None, Some(event_hook_proc), 0, 0, flags) };
        if hook.is_invalid() {
            let err = unsafe { GetLastError() };
            return Err(anyhow!(
                "Failed to install event hook for range {min}-{max}: {err:?}"
            ));
        }
        hooks.0.push(hook);
    }

    tracing::info!(
        operation = "install_event_hooks",
        hook_count = hooks.0.len(),
        "Native window observation started"
    );
    Ok(hooks)
}

unsafe extern "system" fn event_hook_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _id_event_thread: u32,
    _event_time: u32,
) {
    let focus_trace = (event == EVENT_SYSTEM_FOREGROUND)
        .then(|| dome_core::core_handle::FocusTrace::new("win_event_callback", None));
    tracing::trace!(window_handle = %crate::platform::windows::win32::window_handle(hwnd), source = event, id_object, id_child = _id_child, event_thread = _id_event_thread, native_event_time_ms = _event_time, operation = "win_event_callback", "WinEvent callback received");
    if let Some(trace) = focus_trace {
        trace.stage(
            "callback_arrival",
            Some(crate::platform::windows::win32::window_handle(hwnd)),
        );
        trace.stage("focus_read_start", None);
    }
    let foreground = (event == EVENT_SYSTEM_FOREGROUND).then(|| unsafe { GetForegroundWindow() });
    if let Some(trace) = focus_trace {
        trace.stage(
            "focus_read_completion",
            foreground.map(crate::platform::windows::win32::window_handle),
        );
    }
    let decoded = decode_event(event, hwnd, id_object, foreground, Instant::now());
    if decoded.is_none()
        && let Some(trace) = focus_trace
    {
        let _span = trace.span().entered();
        trace.stage(
            "callback_rejected",
            Some(crate::platform::windows::win32::window_handle(hwnd)),
        );
        tracing::debug!(window_handle = %crate::platform::windows::win32::window_handle(hwnd),
            native_focus = foreground.map(|window| crate::platform::windows::win32::window_handle(window).to_string()).as_deref().unwrap_or("none"), id_object,
            reason = "stale_foreground_or_invalid_window_object", "Native focus callback rejected");
    }
    if let Some(mut event) = decoded {
        if let NativeEvent::WindowFocused(window, trace) = &mut event {
            *trace = focus_trace.expect("foreground callback context");
            trace.process_id = crate::platform::windows::win32::focus_process_id(*window);
        }
        SENDER.with(|sender| {
            if let Some(sender) = sender.get()
                && let Err(error) = sender.send(event)
            {
                tracing::debug!(window_handle = %crate::platform::windows::win32::window_handle(hwnd), %error, operation = "win_event_callback", reason = "receiver_closed", "WinEvent submission rejected");
            }
        });
    }
}

fn decode_event(
    event: u32,
    hwnd: HWND,
    object: i32,
    foreground: Option<HWND>,
    observed_at: Instant,
) -> Option<NativeEvent> {
    if object != OBJID_WINDOW.0 || hwnd.is_invalid() {
        return None;
    }
    let hwnd_id = crate::platform::windows::win32::window_handle(hwnd);
    Some(match event {
        EVENT_OBJECT_CREATE => NativeEvent::WindowCreated(hwnd_id),
        EVENT_OBJECT_SHOW => NativeEvent::WindowShown(hwnd_id),
        EVENT_OBJECT_UNCLOAKED => NativeEvent::WindowUncloaked(hwnd_id),
        EVENT_SYSTEM_MINIMIZEEND => NativeEvent::WindowRestored { hwnd_id },
        EVENT_OBJECT_NAMECHANGE => NativeEvent::WindowTitleChanged(hwnd_id),
        EVENT_OBJECT_DESTROY => NativeEvent::WindowDestroyed(hwnd_id),
        EVENT_OBJECT_HIDE => NativeEvent::WindowHidden(hwnd_id),
        EVENT_OBJECT_CLOAKED => NativeEvent::WindowCloaked(hwnd_id),
        EVENT_SYSTEM_MINIMIZESTART => NativeEvent::WindowMinimized {
            hwnd_id,
            observed_at: std::time::Instant::now(),
        },
        EVENT_SYSTEM_FOREGROUND if foreground == Some(hwnd) => NativeEvent::WindowFocused(
            hwnd_id,
            dome_core::core_handle::FocusTrace {
                origin: "win_event_callback",
                started_at: observed_at,
                process_id: None,
            },
        ),
        EVENT_SYSTEM_MOVESIZESTART => NativeEvent::MoveSizeStart(hwnd_id),
        EVENT_SYSTEM_MOVESIZEEND => NativeEvent::MoveSizeEnd {
            hwnd_id,
            observed_at,
        },
        EVENT_OBJECT_LOCATIONCHANGE => NativeEvent::LocationChanged {
            hwnd_id,
            observed_at,
        },
        _ => return None,
    })
}

#[cfg(test)]
pub(in crate::platform::windows) use tests::application::menu_selection_changes_workspace;

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) mod application;

    #[test]
    fn decode_foreground_rejects_stale_handle_and_nonwindow_objects() {
        let window = HWND(71 as *mut _);
        let replacement = HWND(72 as *mut _);
        let observed_at = Instant::now();
        assert!(
            decode_event(
                EVENT_SYSTEM_FOREGROUND,
                window,
                OBJID_WINDOW.0,
                Some(replacement),
                observed_at
            )
            .is_none()
        );
        assert!(
            decode_event(
                EVENT_SYSTEM_FOREGROUND,
                window,
                1,
                Some(window),
                observed_at
            )
            .is_none()
        );
        assert!(
            decode_event(
                EVENT_SYSTEM_FOREGROUND,
                HWND::default(),
                OBJID_WINDOW.0,
                Some(HWND::default()),
                observed_at
            )
            .is_none()
        );
        assert!(
            matches!(decode_event(EVENT_SYSTEM_FOREGROUND, replacement, OBJID_WINDOW.0, Some(replacement), observed_at), Some(NativeEvent::WindowFocused(id, trace)) if id == crate::platform::windows::win32::window_handle(replacement) && trace.started_at == observed_at)
        );
    }

    #[test]
    fn decode_movement_preserves_observation_time_and_ignores_reorder() {
        let window = HWND(71 as *mut _);
        let observed_at = Instant::now();
        let location = decode_event(
            EVENT_OBJECT_LOCATIONCHANGE,
            window,
            OBJID_WINDOW.0,
            None,
            observed_at,
        );
        assert!(
            matches!(location, Some(NativeEvent::LocationChanged { hwnd_id, observed_at: time }) if hwnd_id == crate::platform::windows::win32::window_handle(window) && time == observed_at)
        );
        let completion = decode_event(
            EVENT_SYSTEM_MOVESIZEEND,
            window,
            OBJID_WINDOW.0,
            None,
            observed_at,
        );
        assert!(
            matches!(completion, Some(NativeEvent::MoveSizeEnd { hwnd_id, observed_at: time }) if hwnd_id == crate::platform::windows::win32::window_handle(window) && time == observed_at)
        );
        let restored = decode_event(
            EVENT_SYSTEM_MINIMIZEEND,
            window,
            OBJID_WINDOW.0,
            None,
            observed_at,
        );
        assert!(
            matches!(restored, Some(NativeEvent::WindowRestored { hwnd_id }) if hwnd_id == crate::platform::windows::win32::window_handle(window))
        );
        for (handle, object) in [(HWND::default(), 1), (window, OBJID_WINDOW.0)] {
            assert!(
                decode_event(
                    windows::Win32::UI::WindowsAndMessaging::EVENT_OBJECT_REORDER,
                    handle,
                    object,
                    None,
                    observed_at,
                )
                .is_none()
            );
        }
    }
}
