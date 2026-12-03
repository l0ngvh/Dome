use windows::Win32::{
    Foundation::HWND,
    System::SystemInformation::GetTickCount64,
    UI::WindowsAndMessaging::{
        DispatchMessageW, IsWindow, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
    },
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub const ROLES: [&str; 6] = [
    "parent",
    "adopted_same_thread",
    "adopted_other_thread",
    "child_control",
    "nested_child_control",
    "owned_popup",
];

pub fn handle(value: usize) -> HWND {
    HWND(value as *mut _)
}

pub fn number(hwnd: HWND) -> usize {
    hwnd.0 as usize
}

pub fn tick() -> u64 {
    unsafe { GetTickCount64() }
}

pub fn exists(hwnd: usize) -> bool {
    unsafe { IsWindow(Some(handle(hwnd))) }.as_bool()
}

pub fn pump() {
    let mut message = MSG::default();
    for _ in 0..256 {
        if !unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
