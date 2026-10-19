use crate::platform::keymap::KeymapView;
use std::cell::RefCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;

use tokio::sync::oneshot;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LCONTROL, VK_LEFT, VK_LMENU,
    VK_LSHIFT, VK_LWIN, VK_MENU, VK_OEM_4, VK_OEM_6, VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU,
    VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, MSG,
    PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetWindowsHookExW, TranslateMessage,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::config::{Keystroke, Modifiers};

use crate::platform::windows::events::{BackgroundCommand, EventSender};

pub(super) async fn start_keyboard_hook(
    keymap_receiver: mpsc::Receiver<KeymapView>,
    core_handle: dome_core::CoreHandle<dome_core::Physical>,
    shutdown: EventSender<BackgroundCommand>,
) -> anyhow::Result<KeyboardHookHandle> {
    let (keyboard_ready, keyboard_readiness) = tokio::sync::oneshot::channel();
    let keyboard_thread = std::thread::Builder::new()
        .name("dome-keyboard-hook".to_owned())
        .spawn(move || run_keyboard_hook(keymap_receiver, core_handle, shutdown, keyboard_ready))?;
    let (handle, keyboard_thread) =
        crate::platform::startup::finish_thread_start(keyboard_readiness, keyboard_thread).await?;
    Ok(handle.with_thread(keyboard_thread))
}

pub(super) struct KeyboardHookHandle {
    thread_id: u32,
    join_handle: Option<JoinHandle<()>>,
}

impl KeyboardHookHandle {
    fn with_thread(mut self, join_handle: JoinHandle<()>) -> Self {
        self.join_handle = Some(join_handle);
        self
    }
}

fn run_keyboard_hook(
    keymap_rx: mpsc::Receiver<KeymapView>,
    core_handle: dome_core::CoreHandle<dome_core::Physical>,
    shutdown: EventSender<BackgroundCommand>,
    ready: oneshot::Sender<Result<KeyboardHookHandle, windows::core::Error>>,
) {
    let _shutdown = StopApplicationOnExit(shutdown);
    CORE_HANDLE.set(core_handle).ok();
    KEYMAP_RX.with(|cell| *cell.borrow_mut() = Some(keymap_rx));
    let thread_id = unsafe { GetCurrentThreadId() };
    // PostThreadMessageW requires a message queue before publishing the handle.
    let _ = unsafe { PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE) };
    match unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), None, 0) } {
        Ok(hook) => {
            let handle = KeyboardHookHandle {
                thread_id,
                join_handle: None,
            };
            if ready.send(Ok(handle)).is_ok() {
                tracing::info!(
                    operation = "keyboard_hook",
                    result = "started",
                    thread_id,
                    "Native keyboard bindings ready"
                );
                let mut message = MSG::default();
                loop {
                    let result = unsafe { GetMessageW(&mut message, None, 0, 0) }.0;
                    if result <= 0 {
                        if result < 0 {
                            tracing::error!(error = %windows::core::Error::from_thread(), "Keyboard hook pump failed");
                        }
                        break;
                    }
                    unsafe {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
            }
            if let Err(e) = unsafe { UnhookWindowsHookEx(hook) } {
                tracing::warn!(error = %e, operation = "UnhookWindowsHookEx", thread_id, "Keyboard hook removal failed");
            } else {
                tracing::info!(
                    operation = "keyboard_hook",
                    result = "stopped",
                    thread_id,
                    "Native keyboard bindings stopped"
                );
            }
        }
        Err(e) => {
            ready.send(Err(e)).ok();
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

static CORE_HANDLE: OnceLock<dome_core::CoreHandle<dome_core::Physical>> = OnceLock::new();

/// Tracks physical sides because releasing one must not clear the other.
/// In-hook polling is unreliable because the OS updates async key state after
/// the hook. Only the hook thread touches this, so Relaxed ordering is enough.
/// https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc
static MODIFIERS: AtomicU8 = AtomicU8::new(0);

impl Drop for KeyboardHookHandle {
    fn drop(&mut self) {
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) }
            .inspect_err(|error| tracing::debug!(%error, thread_id = self.thread_id, operation = "stop_keyboard_hook", "Keyboard quit delivery failed, hook may already be stopped"));
        if let Some(thread) = self.join_handle.take()
            && thread.join().is_err()
        {
            tracing::error!(
                thread_id = self.thread_id,
                operation = "join_keyboard_hook",
                "Keyboard hook thread panicked"
            );
        }
    }
}

unsafe extern "system" fn keyboard_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let keyboard = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if let Some((keymap, keystroke)) =
            resolve_keyboard_event(wparam.0 as u32, keyboard, &MODIFIERS)
            && let Some(core_handle) = CORE_HANDLE.get()
        {
            tracing::trace!(%keymap, %keystroke, "Keystroke matched binding");
            core_handle.run_binding(keymap, keystroke);
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn resolve_keyboard_event(
    message: u32,
    keyboard: &KBDLLHOOKSTRUCT,
    physical_modifiers: &AtomicU8,
) -> Option<(String, Keystroke)> {
    let is_down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
    if let Some(bit) = physical_modifier_bit(keyboard) {
        if is_down {
            physical_modifiers.fetch_or(bit, Ordering::Relaxed);
        } else if message == WM_KEYUP || message == WM_SYSKEYUP {
            physical_modifiers.fetch_and(!bit, Ordering::Relaxed);
        }
        return None;
    }
    if !is_down {
        return None;
    }
    let physical = physical_modifiers.load(Ordering::Relaxed);
    let mut modifiers = Modifiers::empty();
    for (sides, modifier) in [
        (0b0000_0011, Modifiers::CTRL),
        (0b0000_1100, Modifiers::SHIFT),
        (0b0011_0000, Modifiers::ALT),
        (0b1100_0000, Modifiers::META),
    ] {
        if physical & sides != 0 {
            modifiers |= modifier;
        }
    }
    resolve_key(VIRTUAL_KEY(keyboard.vkCode as u16), modifiers)
}

fn physical_modifier_bit(keyboard: &KBDLLHOOKSTRUCT) -> Option<u8> {
    let side = match VIRTUAL_KEY(keyboard.vkCode as u16) {
        VK_LCONTROL => 0,
        VK_RCONTROL => 1,
        VK_LSHIFT => 2,
        VK_RSHIFT => 3,
        VK_LMENU => 4,
        VK_RMENU => 5,
        VK_LWIN => 6,
        VK_RWIN => 7,
        VK_CONTROL => u8::from(keyboard.flags.contains(LLKHF_EXTENDED)),
        VK_MENU => 4 + u8::from(keyboard.flags.contains(LLKHF_EXTENDED)),
        // Missing or unrecognized scan codes retain generic-key support by
        // falling back to the left side.
        VK_SHIFT => 2 + u8::from(keyboard.scanCode == 0x36),
        _ => return None,
    };
    Some(1 << side)
}

// A `Receiver` is not `Sync`, so the hook thread owns it instead of a global static.
thread_local! {
    static KEYMAP: RefCell<KeymapView> = RefCell::new(KeymapView::new());
    static KEYMAP_RX: RefCell<Option<mpsc::Receiver<KeymapView>>> = const { RefCell::new(None) };
}

fn resolve_key(vk: VIRTUAL_KEY, modifiers: Modifiers) -> Option<(String, Keystroke)> {
    let key = vk_to_string(vk)?;
    let keystroke = Keystroke { key, modifiers };

    KEYMAP_RX.with(|rx| {
        if let Some(rx) = rx.borrow().as_ref() {
            KEYMAP.with(|local| {
                while let Ok(next) = rx.try_recv() {
                    *local.borrow_mut() = next;
                }
            });
        }
    });
    let keymap = KEYMAP.with(|local| local.borrow().resolve(&keystroke).map(str::to_string))?;
    Some((keymap, keystroke))
}

fn vk_to_string(vk: VIRTUAL_KEY) -> Option<String> {
    let s = match vk {
        VK_RETURN => "return",
        VK_BACK => "backspace",
        VK_ESCAPE => "escape",
        VK_TAB => "tab",
        VK_SPACE => "space",
        VK_UP => "up",
        VK_DOWN => "down",
        VK_LEFT => "left",
        VK_RIGHT => "right",
        VK_OEM_4 => "[",
        VK_OEM_6 => "]",
        _ => {
            let code = vk.0 as u8;
            if matches!(code, b'0'..=b'9' | b'A'..=b'Z') {
                return Some((code.to_ascii_lowercase() as char).to_string());
            }
            return None;
        }
    };
    Some(s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{BASE_MODE, KeymapEffects};
    use crate::platform::keymap::KeymapPublisher;
    use std::collections::{HashMap, HashSet};

    fn key(key: VIRTUAL_KEY, scan_code: u32, extended: bool) -> KBDLLHOOKSTRUCT {
        KBDLLHOOKSTRUCT {
            vkCode: u32::from(key.0),
            scanCode: scan_code,
            flags: if extended {
                LLKHF_EXTENDED
            } else {
                Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn release_modifier_side_preserves_remaining_side_in_binding_resolution() {
        std::thread::spawn(|| {
            let (sender, receiver) = mpsc::channel();
            let mut publisher = KeymapPublisher::new(KeymapView::new(), sender);
            publisher.update_keymaps(HashMap::from([(
                BASE_MODE.to_string(),
                [
                    Modifiers::empty(),
                    Modifiers::CTRL,
                    Modifiers::ALT,
                    Modifiers::SHIFT,
                    Modifiers::META,
                ]
                .into_iter()
                .map(|modifiers| Keystroke {
                    key: "a".to_string(),
                    modifiers,
                })
                .collect::<HashSet<_>>(),
            )]));
            KEYMAP_RX.with(|slot| *slot.borrow_mut() = Some(receiver));
            let letter = key(VIRTUAL_KEY(u16::from(b'A')), 0, false);
            for (left, right, modifier) in [
                (
                    key(VK_LCONTROL, 0, false),
                    key(VK_RCONTROL, 0, true),
                    Modifiers::CTRL,
                ),
                (
                    key(VK_CONTROL, 0, false),
                    key(VK_CONTROL, 0, true),
                    Modifiers::CTRL,
                ),
                (
                    key(VK_LMENU, 0, false),
                    key(VK_RMENU, 0, true),
                    Modifiers::ALT,
                ),
                (
                    key(VK_MENU, 0, false),
                    key(VK_MENU, 0, true),
                    Modifiers::ALT,
                ),
                (
                    key(VK_LSHIFT, 0x2a, false),
                    key(VK_RSHIFT, 0x36, false),
                    Modifiers::SHIFT,
                ),
                (
                    key(VK_SHIFT, 0x2a, false),
                    key(VK_SHIFT, 0x36, false),
                    Modifiers::SHIFT,
                ),
                (
                    key(VK_LWIN, 0, false),
                    key(VK_RWIN, 0, true),
                    Modifiers::META,
                ),
            ] {
                let physical = AtomicU8::new(0);
                assert!(resolve_keyboard_event(WM_KEYDOWN, &left, &physical).is_none());
                assert!(resolve_keyboard_event(WM_SYSKEYDOWN, &right, &physical).is_none());
                assert!(resolve_keyboard_event(WM_KEYUP, &left, &physical).is_none());
                assert_eq!(
                    resolve_keyboard_event(WM_SYSKEYDOWN, &letter, &physical),
                    Some((
                        BASE_MODE.to_string(),
                        Keystroke {
                            key: "a".to_string(),
                            modifiers: modifier
                        }
                    ))
                );
                assert!(resolve_keyboard_event(WM_SYSKEYUP, &right, &physical).is_none());
                assert_eq!(
                    resolve_keyboard_event(WM_KEYDOWN, &letter, &physical),
                    Some((
                        BASE_MODE.to_string(),
                        Keystroke {
                            key: "a".to_string(),
                            modifiers: Modifiers::empty()
                        }
                    ))
                );
                assert!(resolve_keyboard_event(WM_KEYUP, &letter, &physical).is_none());
            }
        })
        .join()
        .expect("keyboard resolution thread");
    }
}
