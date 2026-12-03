use crate::win32::{self, ROLES, Result, exists, handle, number, tick};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashSet},
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, BufWriter, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, SetLastError, WIN32_ERROR},
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            WindowsAndMessaging::{
                EVENT_OBJECT_DESTROY, EnumWindows, GA_PARENT, GA_ROOT, GW_OWNER, GWL_STYLE,
                GetAncestor, GetWindow, GetWindowLongPtrW, GetWindowThreadProcessId, OBJID_WINDOW,
                WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WS_CHILD,
            },
        },
    },
    core::BOOL,
};

pub const USAGE: &str =
    "usage: windows-destroy-events run [--repeats N] [--settle-ms MS] [--out FILE]";

const REPLY_TIMEOUT_MS: u64 = 10_000;
const EXIT_TIMEOUT_MS: u64 = 5_000;

pub struct Options {
    repeats: u64,
    settle_ms: u64,
    out: String,
}

impl Options {
    pub fn parse(arguments: &[String]) -> Result<Self> {
        let mut options = Self {
            repeats: 10,
            settle_ms: 1_000,
            out: "destroy-events.jsonl".into(),
        };
        let mut arguments = arguments.iter();
        while let Some(flag) = arguments.next() {
            let value = arguments
                .next()
                .ok_or_else(|| format!("{flag} needs a value\n{USAGE}"))?;
            match flag.as_str() {
                "--repeats" => options.repeats = bounded(value, 1, 1_000, flag)?,
                "--settle-ms" => options.settle_ms = bounded(value, 1, 60_000, flag)?,
                "--out" => options.out = value.clone(),
                _ => return Err(format!("unknown flag {flag}\n{USAGE}").into()),
            }
        }
        Ok(options)
    }
}

pub fn bounded(value: &str, low: u64, high: u64, flag: &str) -> Result<u64> {
    let parsed: u64 = value
        .parse()
        .map_err(|_| format!("{flag} expects a number, got {value:?}"))?;
    if !(low..=high).contains(&parsed) {
        return Err(format!("{flag} must be between {low} and {high}").into());
    }
    Ok(parsed)
}

#[derive(Clone, Copy)]
enum Method {
    DestroyParent,
    ExitThread,
    KillProcess,
}

const METHODS: [Method; 3] = [
    Method::DestroyParent,
    Method::ExitThread,
    Method::KillProcess,
];

impl Method {
    fn name(self) -> &'static str {
        match self {
            Method::DestroyParent => "destroy_parent",
            Method::ExitThread => "exit_thread",
            Method::KillProcess => "kill_process",
        }
    }
}

pub struct Log(BufWriter<File>);

impl Log {
    pub fn create(path: &str) -> Result<Self> {
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|error| format!("cannot create {path}: {error}"))?;
        Ok(Self(BufWriter::new(file)))
    }

    pub fn write(&mut self, kind: &str, fields: Value) -> Result<()> {
        writeln!(
            self.0,
            "{}",
            json!({"kind": kind, "tick": tick(), "fields": fields})
        )?;
        self.0.flush()?;
        Ok(())
    }
}

struct DestroyEvent {
    hwnd: usize,
    object: i32,
    child: i32,
    thread: u32,
    native_tick: u32,
    delivered_tick: u64,
}

thread_local! {
    static WATCHED: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    static EVENTS: RefCell<Vec<DestroyEvent>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn on_destroy(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    thread: u32,
    native_tick: u32,
) {
    let hwnd = number(hwnd);
    if WATCHED.with(|watched| watched.borrow().contains(&hwnd)) {
        let delivered_tick = tick();
        EVENTS.with(|events| {
            events.borrow_mut().push(DestroyEvent {
                hwnd,
                object,
                child,
                thread,
                native_tick,
                delivered_tick,
            })
        });
    }
}

/// Installed with Dome's flags, so a destroy event this hook misses is one Dome misses.
struct Hook(HWINEVENTHOOK);

impl Hook {
    fn install() -> Result<Self> {
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_DESTROY,
                EVENT_OBJECT_DESTROY,
                None,
                Some(on_destroy),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if hook.is_invalid() {
            return Err("SetWinEventHook failed".into());
        }
        Ok(Self(hook))
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        unsafe {
            let _ = UnhookWinEvent(self.0);
        }
    }
}

fn watch(handles: &BTreeMap<&'static str, usize>) {
    WATCHED.with(|watched| *watched.borrow_mut() = handles.values().copied().collect());
    EVENTS.with(|events| events.borrow_mut().clear());
}

fn unwatch() -> Vec<DestroyEvent> {
    WATCHED.with(|watched| watched.borrow_mut().clear());
    EVENTS.with(|events| std::mem::take(&mut *events.borrow_mut()))
}

/// Out-of-context WinEvents reach this thread only through its message queue, so
/// every wait pumps.
pub fn pump_for(milliseconds: u64) {
    let deadline = tick() + milliseconds;
    while tick() < deadline {
        win32::pump();
        thread::sleep(Duration::from_millis(1));
    }
    win32::pump();
}

pub struct Fixture {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<std::io::Result<String>>,
}

impl Fixture {
    pub fn spawn(mode: &str) -> Result<Self> {
        let mut child = Command::new(std::env::current_exe()?)
            .arg(mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let stdin = child.stdin.take().ok_or("fixture stdin unavailable")?;
        let stdout = child.stdout.take().ok_or("fixture stdout unavailable")?;
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            stdin,
            lines,
        })
    }

    pub fn process_id(&self) -> u32 {
        self.child.id()
    }

    pub fn send(&mut self, command: &str) -> Result<()> {
        writeln!(self.stdin, "{command}")?;
        self.stdin.flush()?;
        Ok(())
    }

    pub fn receive(&self) -> Result<Value> {
        let deadline = tick() + REPLY_TIMEOUT_MS;
        loop {
            win32::pump();
            match self.lines.try_recv() {
                Ok(line) => return Ok(serde_json::from_str(&line?)?),
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err("fixture exited without replying".into());
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
            if tick() >= deadline {
                return Err("fixture reply timed out".into());
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn wait_for_exit(&mut self) -> Result<Option<String>> {
        let deadline = tick() + EXIT_TIMEOUT_MS;
        loop {
            win32::pump();
            if let Some(status) = self.child.try_wait()? {
                return Ok(Some(status.to_string()));
            }
            if tick() >= deadline {
                return Ok(None);
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn has_child_style(hwnd: usize) -> bool {
    let style = unsafe { GetWindowLongPtrW(handle(hwnd), GWL_STYLE) } as u32;
    style & WS_CHILD.0 != 0
}

pub fn root(hwnd: usize) -> usize {
    number(unsafe { GetAncestor(handle(hwnd), GA_ROOT) })
}

pub fn parent(hwnd: usize) -> usize {
    number(unsafe { GetAncestor(handle(hwnd), GA_PARENT) })
}

pub fn owner(hwnd: usize) -> Option<usize> {
    unsafe { GetWindow(handle(hwnd), GW_OWNER) }
        .ok()
        .map(number)
}

pub fn thread_of(hwnd: usize) -> u32 {
    unsafe { GetWindowThreadProcessId(handle(hwnd), None) }
}

unsafe extern "system" fn collect_top_level(hwnd: HWND, parameter: LPARAM) -> BOOL {
    let handles = unsafe { &mut *(parameter.0 as *mut HashSet<usize>) };
    handles.insert(number(hwnd));
    BOOL(1)
}

pub fn top_level_windows() -> Result<HashSet<usize>> {
    let mut handles = HashSet::new();
    unsafe {
        SetLastError(WIN32_ERROR(0));
        EnumWindows(
            Some(collect_top_level),
            LPARAM(&mut handles as *mut _ as isize),
        )
    }?;
    Ok(handles)
}

struct Facts {
    exists: bool,
    child_style: bool,
    root: usize,
    parent: usize,
    owner: Option<usize>,
    thread: u32,
    listed_by_enum_windows: bool,
}

impl Facts {
    fn read(hwnd: usize, top_level: &HashSet<usize>) -> Self {
        Self {
            exists: exists(hwnd),
            child_style: has_child_style(hwnd),
            root: root(hwnd),
            parent: parent(hwnd),
            owner: owner(hwnd),
            thread: thread_of(hwnd),
            listed_by_enum_windows: top_level.contains(&hwnd),
        }
    }

    fn json(&self, hwnd: usize) -> Value {
        json!({
            "hwnd": hwnd,
            "exists": self.exists,
            "ws_child": self.child_style,
            "ga_root": self.root,
            "ga_parent": self.parent,
            "gw_owner": self.owner,
            "thread": self.thread,
            "listed_by_enum_windows": self.listed_by_enum_windows,
        })
    }
}

fn precondition_failures(
    handles: &BTreeMap<&'static str, usize>,
    facts: &BTreeMap<&'static str, Facts>,
) -> Vec<String> {
    let mut failures = Vec::new();
    let parent = handles["parent"];
    let parent_thread = facts["parent"].thread;
    for role in ROLES {
        let fact = &facts[role];
        let hwnd = handles[role];
        let expectations: Vec<(bool, &str)> = match role {
            "parent" => vec![
                (!fact.child_style, "has WS_CHILD"),
                (fact.root == hwnd, "is not its own GA_ROOT"),
                (fact.listed_by_enum_windows, "is not listed by EnumWindows"),
            ],
            "adopted_same_thread" => vec![
                (!fact.child_style, "has WS_CHILD"),
                (fact.root == parent, "GA_ROOT is not the parent"),
                (
                    fact.thread == parent_thread,
                    "is not on the parent's thread",
                ),
            ],
            "adopted_other_thread" => vec![
                (!fact.child_style, "has WS_CHILD"),
                (fact.root == parent, "GA_ROOT is not the parent"),
                (fact.thread != parent_thread, "is on the parent's thread"),
            ],
            "child_control" => vec![
                (fact.child_style, "lacks WS_CHILD"),
                (fact.parent == parent, "GA_PARENT is not the parent"),
            ],
            "nested_child_control" => vec![
                (fact.child_style, "lacks WS_CHILD"),
                (
                    fact.parent == handles["child_control"],
                    "GA_PARENT is not the child control",
                ),
                (fact.root == parent, "GA_ROOT is not the parent"),
            ],
            "owned_popup" => vec![
                (!fact.child_style, "has WS_CHILD"),
                (fact.root == hwnd, "is not its own GA_ROOT"),
                (fact.owner == Some(parent), "GW_OWNER is not the parent"),
            ],
            _ => vec![],
        };
        if !fact.exists {
            failures.push(format!("{role} does not exist"));
        }
        for (holds, failure) in expectations {
            if !holds {
                failures.push(format!("{role} {failure}"));
            }
        }
    }
    failures
}

fn classify(hwnd: usize, original_thread: u32, events: &[DestroyEvent]) -> &'static str {
    let own: Vec<&DestroyEvent> = events.iter().filter(|event| event.hwnd == hwnd).collect();
    let window_object = own.iter().any(|event| event.object == OBJID_WINDOW.0);
    let alive = exists(hwnd);
    let reused = alive && thread_of(hwnd) != original_thread;
    if window_object {
        return if alive && !reused {
            "destroy_event_but_window_exists"
        } else {
            "destroy_event"
        };
    }
    match (own.is_empty(), alive, reused) {
        (_, true, true) => "missing_destroy_event_handle_reused",
        (true, true, false) => "window_still_exists",
        (false, true, false) => "only_events_dome_ignores_window_exists",
        (true, false, _) => "missing_destroy_event",
        (false, false, _) => "only_events_dome_ignores",
    }
}

struct Trial {
    method: Method,
    evaluable: bool,
    outcomes: BTreeMap<&'static str, &'static str>,
    adopted_listed: Vec<bool>,
}

pub fn parse_handles(setup: &Value) -> Result<BTreeMap<&'static str, usize>> {
    let mut handles = BTreeMap::new();
    for role in ROLES {
        let value = setup["handles"][role]
            .as_u64()
            .ok_or_else(|| format!("setup reply lacks a handle for {role}"))?;
        handles.insert(role, value as usize);
    }
    Ok(handles)
}

fn act(method: Method, fixture: &mut Fixture) -> Result<Value> {
    match method {
        Method::DestroyParent | Method::ExitThread => {
            fixture.send(method.name())?;
            fixture.receive()
        }
        Method::KillProcess => {
            fixture.child.kill()?;
            let status = fixture.wait_for_exit()?;
            Ok(json!({"kind": "acted", "error": null, "exit_status": status}))
        }
    }
}

fn trial(method: Method, repeat: u64, options: &Options, log: &mut Log) -> Result<Trial> {
    let not_evaluable = Trial {
        method,
        evaluable: false,
        outcomes: BTreeMap::new(),
        adopted_listed: Vec::new(),
    };
    let mut fixture = Fixture::spawn("fixture")?;
    let setup = fixture.receive()?;
    if setup["kind"] != "setup" {
        log.write(
            "trial_not_evaluable",
            json!({"method": method.name(), "repeat": repeat, "reason": "setup_failed", "reply": setup}),
        )?;
        return Ok(not_evaluable);
    }
    let handles = parse_handles(&setup)?;
    let top_level = top_level_windows()?;
    let facts: BTreeMap<&'static str, Facts> = handles
        .iter()
        .map(|(role, hwnd)| (*role, Facts::read(*hwnd, &top_level)))
        .collect();
    let failures = precondition_failures(&handles, &facts);
    let described: BTreeMap<&str, Value> = handles
        .iter()
        .map(|(role, hwnd)| (*role, facts[role].json(*hwnd)))
        .collect();
    log.write(
        "trial_setup",
        json!({"method": method.name(), "repeat": repeat, "windows": described, "precondition_failures": failures}),
    )?;

    watch(&handles);
    let acted_tick = tick();
    let action = act(method, &mut fixture);
    pump_for(options.settle_ms);
    let events = unwatch();

    for event in &events {
        let role = handles
            .iter()
            .find(|(_, hwnd)| **hwnd == event.hwnd)
            .map(|(role, _)| *role);
        log.write(
            "destroy_event",
            json!({
                "method": method.name(), "repeat": repeat, "role": role, "hwnd": event.hwnd,
                "object": event.object, "child": event.child, "thread": event.thread,
                "native_tick": event.native_tick, "delivered_tick": event.delivered_tick,
                "after_action_ms": event.delivered_tick.saturating_sub(acted_tick),
            }),
        )?;
    }

    let action_error = match &action {
        Ok(reply) if reply["kind"] == "acted" && reply["error"].is_null() => None,
        Ok(reply) => Some(reply.to_string()),
        Err(error) => Some(error.to_string()),
    };
    let outcomes: BTreeMap<&'static str, &'static str> = handles
        .iter()
        .map(|(role, hwnd)| (*role, classify(*hwnd, facts[role].thread, &events)))
        .collect();
    let top_level_after = top_level_windows()?;
    let survivors: BTreeMap<&str, Value> = handles
        .iter()
        .filter(|(_, hwnd)| exists(**hwnd))
        .map(|(role, hwnd)| (*role, Facts::read(*hwnd, &top_level_after).json(*hwnd)))
        .collect();

    if !matches!(method, Method::KillProcess) {
        let _ = fixture.send("finish");
    }
    let exit_status = fixture.wait_for_exit()?;
    let evaluable = failures.is_empty() && action_error.is_none();
    log.write(
        "trial_result",
        json!({
            "method": method.name(), "repeat": repeat, "evaluable": evaluable,
            "action_error": action_error, "outcomes": outcomes, "survivors": survivors,
            "fixture_exit_status": exit_status,
        }),
    )?;
    let adopted_listed = ["adopted_same_thread", "adopted_other_thread"]
        .iter()
        .map(|role| facts[role].listed_by_enum_windows)
        .collect();
    Ok(Trial {
        method,
        evaluable,
        outcomes,
        adopted_listed,
    })
}

pub fn windows_version() -> String {
    Command::new("cmd")
        .args(["/C", "ver"])
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_else(|error| format!("unavailable: {error}"))
}

fn summarize(trials: &[Trial], log: &mut Log) -> Result<()> {
    let mut table: BTreeMap<(&str, &str), BTreeMap<&str, u32>> = BTreeMap::new();
    let mut not_evaluable: BTreeMap<&str, u32> = BTreeMap::new();
    for trial in trials {
        if !trial.evaluable {
            *not_evaluable.entry(trial.method.name()).or_default() += 1;
            continue;
        }
        for (role, outcome) in &trial.outcomes {
            *table
                .entry((trial.method.name(), role))
                .or_default()
                .entry(outcome)
                .or_default() += 1;
        }
    }
    let listed = trials
        .iter()
        .flat_map(|trial| trial.adopted_listed.iter())
        .filter(|listed| **listed)
        .count();
    let adopted_checks = trials
        .iter()
        .map(|trial| trial.adopted_listed.len())
        .sum::<usize>();

    println!();
    println!("{:<16} {:<24} outcomes", "method", "role");
    for method in METHODS {
        for role in ROLES {
            let Some(counts) = table.get(&(method.name(), role)) else {
                continue;
            };
            let counts: Vec<String> = counts
                .iter()
                .map(|(outcome, count)| format!("{outcome}={count}"))
                .collect();
            println!("{:<16} {:<24} {}", method.name(), role, counts.join(" "));
        }
    }
    for (method, count) in &not_evaluable {
        println!("{method}: {count} trial(s) not evaluable, see the log");
    }
    println!("EnumWindows listed an adopted window in {listed} of {adopted_checks} checks.");

    let rows: Vec<Value> = table
        .iter()
        .map(|((method, role), counts)| json!({"method": method, "role": role, "counts": counts}))
        .collect();
    log.write(
        "summary",
        json!({
            "rows": rows, "not_evaluable": not_evaluable,
            "enum_windows_listed_adopted": listed, "enum_windows_adopted_checks": adopted_checks,
        }),
    )
}

pub fn run(options: Options) -> Result<()> {
    let mut log = Log::create(&options.out)?;
    log.write(
        "session",
        json!({
            "windows_version": windows_version(),
            "collector_process": std::process::id(),
            "repeats": options.repeats,
            "settle_ms": options.settle_ms,
        }),
    )?;
    win32::pump();
    let _hook = Hook::install()?;
    let mut trials = Vec::new();
    for repeat in 0..options.repeats {
        for method in METHODS {
            print!(
                "\rrepeat {}/{} {:<16}",
                repeat + 1,
                options.repeats,
                method.name()
            );
            std::io::stdout().flush()?;
            match trial(method, repeat, &options, &mut log) {
                Ok(trial) => trials.push(trial),
                Err(error) => {
                    unwatch();
                    log.write(
                        "trial_not_evaluable",
                        json!({"method": method.name(), "repeat": repeat, "reason": error.to_string()}),
                    )?;
                    trials.push(Trial {
                        method,
                        evaluable: false,
                        outcomes: BTreeMap::new(),
                        adopted_listed: Vec::new(),
                    });
                }
            }
        }
    }
    summarize(&trials, &mut log)?;
    println!("Log written to {}", options.out);
    Ok(())
}
