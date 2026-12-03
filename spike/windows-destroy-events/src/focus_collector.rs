use crate::{
    collector::{Fixture, Log, bounded, pump_for, root, thread_of, windows_version},
    win32::{self, Result, handle, number, tick},
};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_MOUSE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN,
            MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEINPUT, SendInput,
        },
        WindowsAndMessaging::{
            EVENT_OBJECT_CREATE, EVENT_OBJECT_DESTROY, EVENT_OBJECT_FOCUS,
            EVENT_OBJECT_PARENTCHANGE, EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND, GUITHREADINFO,
            GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, GetSystemMetrics, GetWindowRect,
            GetWindowThreadProcessId, OBJID_WINDOW, SM_SWAPBUTTON, SetCursorPos,
            WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WindowFromPoint,
        },
    },
};

pub const USAGE: &str =
    "usage: windows-destroy-events focus [--repeats N] [--settle-ms MS] [--out FILE]";

const TARGETS: [&str; 6] = [
    "parent",
    "adopted_same_thread",
    "adopted_other_thread",
    "child_control",
    "nested_child_control",
    "owned_popup",
];
const ADOPTIONS: [&str; 2] = ["adopt_then_show", "show_then_adopt"];

pub struct Options {
    repeats: u64,
    settle_ms: u64,
    out: String,
}

impl Options {
    pub fn parse(arguments: &[String]) -> Result<Self> {
        let mut options = Self {
            repeats: 5,
            settle_ms: 500,
            out: "focus-events.jsonl".into(),
        };
        let mut arguments = arguments.iter();
        while let Some(flag) = arguments.next() {
            let value = arguments
                .next()
                .ok_or_else(|| format!("{flag} needs a value\n{USAGE}"))?;
            match flag.as_str() {
                "--repeats" => options.repeats = bounded(value, 1, 100, flag)?,
                "--settle-ms" => options.settle_ms = bounded(value, 100, 10_000, flag)?,
                "--out" => options.out = value.clone(),
                _ => return Err(format!("unknown flag {flag}\n{USAGE}").into()),
            }
        }
        Ok(options)
    }
}

struct Event {
    event: u32,
    hwnd: usize,
    object: i32,
    child: i32,
    delivered_tick: u64,
    foreground_at_callback: usize,
    root_at_callback: usize,
}

thread_local! {
    static FIXTURE_PROCESS: Cell<u32> = const { Cell::new(0) };
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
}

fn process_of(hwnd: HWND) -> u32 {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
    process
}

/// Keeps every foreground event, because it can name a window of any process, and
/// every other event that names one of the fixture's windows.
unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _native_tick: u32,
) {
    let fixture = FIXTURE_PROCESS.with(Cell::get);
    if event != EVENT_SYSTEM_FOREGROUND && (fixture == 0 || process_of(hwnd) != fixture) {
        return;
    }
    let foreground = number(unsafe { GetForegroundWindow() });
    let window = number(hwnd);
    EVENTS.with(|events| {
        events.borrow_mut().push(Event {
            event,
            hwnd: window,
            object,
            child,
            delivered_tick: tick(),
            foreground_at_callback: foreground,
            root_at_callback: root(window),
        })
    });
}

struct Hooks(Vec<HWINEVENTHOOK>);

impl Hooks {
    /// Uses Dome's flags, so the events these hooks miss are events Dome misses.
    fn install() -> Result<Self> {
        let ranges = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW),
            (EVENT_OBJECT_FOCUS, EVENT_OBJECT_FOCUS),
            (EVENT_OBJECT_PARENTCHANGE, EVENT_OBJECT_PARENTCHANGE),
        ];
        let mut hooks = Self(Vec::new());
        for (min, max) in ranges {
            let hook = unsafe {
                SetWinEventHook(
                    min,
                    max,
                    None,
                    Some(on_event),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if hook.is_invalid() {
                return Err(format!("SetWinEventHook failed for {min:#x}-{max:#x}").into());
            }
            hooks.0.push(hook);
        }
        Ok(hooks)
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        for hook in &self.0 {
            unsafe {
                let _ = UnhookWinEvent(*hook);
            }
        }
    }
}

fn drain() -> Vec<Event> {
    EVENTS.with(|events| std::mem::take(&mut *events.borrow_mut()))
}

fn event_name(event: u32) -> &'static str {
    match event {
        EVENT_SYSTEM_FOREGROUND => "foreground",
        EVENT_OBJECT_CREATE => "create",
        EVENT_OBJECT_DESTROY => "destroy",
        EVENT_OBJECT_SHOW => "show",
        EVENT_OBJECT_FOCUS => "keyboard_focus",
        EVENT_OBJECT_PARENTCHANGE => "parent_change",
        _ => "other",
    }
}

struct Roles(BTreeMap<usize, String>);

impl Roles {
    fn name(&self, hwnd: usize) -> String {
        if hwnd == 0 {
            return "none".into();
        }
        self.0
            .get(&hwnd)
            .cloned()
            .unwrap_or_else(|| "outside_fixture".into())
    }
}

/// Dome's `decode_event` keeps a foreground event only when its object is the
/// window and `GetForegroundWindow` still names it, and Dome's registry holds only
/// windows that are their own `GA_ROOT`.
fn dome_outcome(event: &Event) -> &'static str {
    if event.object != OBJID_WINDOW.0 || event.foreground_at_callback != event.hwnd {
        "rejected_by_decode_event"
    } else if event.root_at_callback == event.hwnd {
        "reaches_registry_as_root"
    } else {
        "dropped_not_its_own_root"
    }
}

fn event_json(event: &Event, roles: &Roles, since: u64) -> Value {
    json!({
        "event": event_name(event.event), "hwnd": event.hwnd, "role": roles.name(event.hwnd),
        "object": event.object, "child": event.child,
        "after_ms": event.delivered_tick.saturating_sub(since),
        "foreground_at_callback": roles.name(event.foreground_at_callback),
        "root_at_callback": roles.name(event.root_at_callback),
        "dome_outcome": (event.event == EVENT_SYSTEM_FOREGROUND).then(|| dome_outcome(event)),
    })
}

fn rectangle(hwnd: usize) -> Option<RECT> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(handle(hwnd), &mut rect) }
        .ok()
        .map(|()| rect)
}

/// The parent's lower right is clear of every window the fixture places inside
/// it. Every other target is clicked at its centre.
fn click_point(role: &str, hwnd: usize) -> Option<POINT> {
    let rect = rectangle(hwnd)?;
    Some(if role == "parent" {
        POINT {
            x: rect.right - 40,
            y: rect.bottom - 40,
        }
    } else {
        POINT {
            x: (rect.left + rect.right) / 2,
            y: (rect.top + rect.bottom) / 2,
        }
    })
}

fn mouse(flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

/// Refuses to click unless the window under the point is the intended one, so a
/// click never lands on a window outside the fixture.
fn click(role: &str, hwnd: usize) -> std::result::Result<POINT, String> {
    let point = click_point(role, hwnd).ok_or("target rectangle unreadable")?;
    unsafe { SetCursorPos(point.x, point.y) }.map_err(|error| error.to_string())?;
    let hit = number(unsafe { WindowFromPoint(point) });
    if hit != hwnd {
        return Err(format!(
            "window under the click point is {hit}, not the target"
        ));
    }
    let mut cursor = POINT::default();
    unsafe { GetCursorPos(&mut cursor) }.map_err(|error| error.to_string())?;
    if cursor != point {
        return Err("cursor moved before the click".into());
    }
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let (down, up) = if swapped {
        (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
    } else {
        (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
    };
    let inputs = [mouse(down), mouse(up)];
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent != 2 {
        return Err(format!("SendInput inserted {sent} of 2 events"));
    }
    Ok(point)
}

fn focus_state(roles: &Roles) -> Value {
    let foreground = number(unsafe { GetForegroundWindow() });
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let read = unsafe { GetGUIThreadInfo(thread_of(foreground), &mut info) };
    json!({
        "foreground": roles.name(foreground),
        "foreground_root": roles.name(root(foreground)),
        "active": read.as_ref().ok().map(|()| roles.name(number(info.hwndActive))),
        "keyboard_focus": read.as_ref().ok().map(|()| roles.name(number(info.hwndFocus))),
        "thread_info_error": read.err().map(|error| error.to_string()),
    })
}

struct ClickResult {
    target: &'static str,
    evaluable: bool,
    foreground: String,
    keyboard_focus: String,
    dome_outcomes: Vec<String>,
}

fn click_trial(
    target: &'static str,
    repeat: u64,
    handles: &BTreeMap<String, usize>,
    roles: &Roles,
    options: &Options,
    log: &mut Log,
) -> Result<ClickResult> {
    let mut result = ClickResult {
        target,
        evaluable: false,
        foreground: String::new(),
        keyboard_focus: String::new(),
        dome_outcomes: Vec::new(),
    };
    if let Err(error) = click("neutral", handles["neutral"]) {
        log.write(
            "click_not_evaluable",
            json!({"target": target, "repeat": repeat, "phase": "reset", "reason": error}),
        )?;
        return Ok(result);
    }
    pump_for(options.settle_ms);
    let before = focus_state(roles);
    if before["foreground"] != "neutral" {
        log.write(
            "click_not_evaluable",
            json!({"target": target, "repeat": repeat, "phase": "reset", "reason": "neutral window did not become foreground", "state": before}),
        )?;
        return Ok(result);
    }
    drain();
    let clicked_at = tick();
    let point = match click(target, handles[target]) {
        Ok(point) => point,
        Err(error) => {
            log.write(
                "click_not_evaluable",
                json!({"target": target, "repeat": repeat, "phase": "click", "reason": error}),
            )?;
            return Ok(result);
        }
    };
    pump_for(options.settle_ms);
    let events = drain();
    let after = focus_state(roles);
    let events_json: Vec<Value> = events
        .iter()
        .map(|event| event_json(event, roles, clicked_at))
        .collect();
    result.evaluable = true;
    result.foreground = after["foreground"].as_str().unwrap_or("").into();
    result.keyboard_focus = after["keyboard_focus"]
        .as_str()
        .unwrap_or("unreadable")
        .into();
    result.dome_outcomes = events
        .iter()
        .filter(|event| event.event == EVENT_SYSTEM_FOREGROUND)
        .map(|event| format!("{}:{}", roles.name(event.hwnd), dome_outcome(event)))
        .collect();
    log.write(
        "click_result",
        json!({
            "target": target, "repeat": repeat, "point": [point.x, point.y],
            "state": after, "events": events_json,
        }),
    )?;
    Ok(result)
}

struct AdoptionResult {
    variant: &'static str,
    evaluable: bool,
    parent_change: bool,
    show_as_root: bool,
    show_not_root: bool,
}

fn adoption_trial(
    variant: &'static str,
    repeat: u64,
    fixture: &mut Fixture,
    roles: &mut Roles,
    options: &Options,
    log: &mut Log,
) -> Result<AdoptionResult> {
    drain();
    let started = tick();
    fixture.send(variant)?;
    let reply = fixture.receive()?;
    pump_for(options.settle_ms);
    let events = drain();
    let mut result = AdoptionResult {
        variant,
        evaluable: false,
        parent_change: false,
        show_as_root: false,
        show_not_root: false,
    };
    let Some(window) = reply["hwnd"].as_u64().map(|hwnd| hwnd as usize) else {
        log.write(
            "adoption_not_evaluable",
            json!({"variant": variant, "repeat": repeat, "reply": reply}),
        )?;
        return Ok(result);
    };
    roles.0.insert(window, format!("{variant}_window"));
    let own: Vec<&Event> = events.iter().filter(|event| event.hwnd == window).collect();
    result.evaluable = root(window) != window;
    result.parent_change = own
        .iter()
        .any(|event| event.event == EVENT_OBJECT_PARENTCHANGE);
    let shows = own.iter().filter(|event| event.event == EVENT_OBJECT_SHOW);
    for show in shows {
        if show.root_at_callback == window {
            result.show_as_root = true;
        } else {
            result.show_not_root = true;
        }
    }
    let events_json: Vec<Value> = own
        .iter()
        .map(|event| event_json(event, roles, started))
        .collect();
    log.write(
        "adoption_result",
        json!({
            "variant": variant, "repeat": repeat, "hwnd": window,
            "adopted": result.evaluable, "events": events_json,
        }),
    )?;
    Ok(result)
}

fn count<'a>(values: impl Iterator<Item = &'a str>) -> String {
    let mut counts: BTreeMap<&str, u32> = BTreeMap::new();
    for value in values {
        *counts.entry(value).or_default() += 1;
    }
    counts
        .iter()
        .map(|(value, count)| format!("{value}={count}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn summarize(clicks: &[ClickResult], adoptions: &[AdoptionResult], log: &mut Log) -> Result<()> {
    println!();
    println!(
        "Clicks: final foreground window, keyboard focus, and what Dome does with each foreground event"
    );
    for target in TARGETS {
        let trials: Vec<&ClickResult> = clicks
            .iter()
            .filter(|trial| trial.target == target && trial.evaluable)
            .collect();
        let skipped = clicks
            .iter()
            .filter(|trial| trial.target == target && !trial.evaluable)
            .count();
        println!(
            "{target} ({} trials, {skipped} not evaluable)",
            trials.len()
        );
        println!(
            "  foreground:     {}",
            count(trials.iter().map(|trial| trial.foreground.as_str()))
        );
        println!(
            "  keyboard focus: {}",
            count(trials.iter().map(|trial| trial.keyboard_focus.as_str()))
        );
        println!(
            "  Dome:           {}",
            count(
                trials
                    .iter()
                    .flat_map(|trial| trial.dome_outcomes.iter().map(String::as_str))
            )
        );
    }
    println!();
    println!("Adoptions: events for a window that SetParent adopts while the hooks run");
    for variant in ADOPTIONS {
        let trials: Vec<&AdoptionResult> = adoptions
            .iter()
            .filter(|trial| trial.variant == variant && trial.evaluable)
            .collect();
        let with = |predicate: fn(&AdoptionResult) -> bool| {
            trials.iter().filter(|trial| predicate(trial)).count()
        };
        println!(
            "{variant}: {} trials, parent_change in {}, show while its own root in {}, show while adopted in {}",
            trials.len(),
            with(|trial| trial.parent_change),
            with(|trial| trial.show_as_root),
            with(|trial| trial.show_not_root),
        );
    }
    log.write("summary", json!({"printed": true}))
}

pub fn run(options: Options) -> Result<()> {
    let dpi = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut log = Log::create(&options.out)?;
    let mut cursor = POINT::default();
    let cursor_read = unsafe { GetCursorPos(&mut cursor) }.is_ok();
    log.write(
        "session",
        json!({
            "windows_version": windows_version(),
            "collector_process": std::process::id(),
            "repeats": options.repeats, "settle_ms": options.settle_ms,
            "dpi_awareness_error": dpi.err().map(|error| error.to_string()),
            "buttons_swapped": unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0,
        }),
    )?;
    win32::pump();
    let _hooks = Hooks::install()?;
    let mut fixture = Fixture::spawn("focus-fixture")?;
    let setup = fixture.receive()?;
    if setup["kind"] != "setup" {
        log.write("setup_failed", setup)?;
        return Err("focus fixture setup failed, see the log".into());
    }
    FIXTURE_PROCESS.with(|process| process.set(fixture.process_id()));
    let handles: BTreeMap<String, usize> = setup["handles"]
        .as_object()
        .ok_or("setup reply lacks handles")?
        .iter()
        .filter_map(|(role, hwnd)| Some((role.clone(), hwnd.as_u64()? as usize)))
        .collect();
    for role in TARGETS.iter().chain(&["neutral"]) {
        if !handles.contains_key(*role) {
            return Err(format!("setup reply lacks a handle for {role}").into());
        }
    }
    let mut roles = Roles(
        handles
            .iter()
            .map(|(role, hwnd)| (*hwnd, role.clone()))
            .collect(),
    );
    let facts: BTreeMap<&String, Value> = handles
        .iter()
        .map(|(role, hwnd)| {
            (
                role,
                json!({"hwnd": hwnd, "ga_root": roles.name(root(*hwnd)), "rect": rectangle(*hwnd).map(|rect| [rect.left, rect.top, rect.right, rect.bottom])}),
            )
        })
        .collect();
    log.write("setup", json!({"windows": facts}))?;
    pump_for(options.settle_ms);

    let mut clicks = Vec::new();
    for repeat in 0..options.repeats {
        for target in TARGETS {
            print!("\rclick {}/{} {target:<24}", repeat + 1, options.repeats);
            std::io::Write::flush(&mut std::io::stdout())?;
            clicks.push(click_trial(
                target, repeat, &handles, &roles, &options, &mut log,
            )?);
        }
    }
    let mut adoptions = Vec::new();
    for repeat in 0..options.repeats {
        for variant in ADOPTIONS {
            print!(
                "\radoption {}/{} {variant:<24}",
                repeat + 1,
                options.repeats
            );
            std::io::Write::flush(&mut std::io::stdout())?;
            adoptions.push(adoption_trial(
                variant,
                repeat,
                &mut fixture,
                &mut roles,
                &options,
                &mut log,
            )?);
        }
    }
    fixture.send("finish")?;
    fixture.wait_for_exit()?;
    if cursor_read {
        unsafe {
            let _ = SetCursorPos(cursor.x, cursor.y);
        }
    }
    summarize(&clicks, &adoptions, &mut log)?;
    println!("Log written to {}", options.out);
    Ok(())
}
