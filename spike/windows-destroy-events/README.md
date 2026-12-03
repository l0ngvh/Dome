# Windows destroy events spike

Tests whether Windows sends `EVENT_OBJECT_DESTROY` for a window that an app moved under another window with `SetParent` but that never had the `WS_CHILD` style. Dome calls these adopted windows. The Lua window hooks plan needs to know whether Dome can track them as unmanaged without the parent bookkeeping it skips for child controls.

The collector hooks `EVENT_OBJECT_DESTROY` with Dome's flags (`WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS`) and counts an event only when its object is `OBJID_WINDOW`, as Dome's `decode_event` does. A destroy event the collector misses is one Dome would miss.

Each trial starts a fresh fixture process with these windows:

| Role | Window |
| --- | --- |
| `parent` | Ordinary top-level window |
| `adopted_same_thread` | Top-level window moved under `parent` with `SetParent`, on the parent's thread |
| `adopted_other_thread` | The same, created on another thread |
| `child_control` | `WS_CHILD` window inside `parent` |
| `nested_child_control` | `WS_CHILD` window inside `child_control` |
| `owned_popup` | `WS_POPUP` window owned by `parent`, the control case |

The trial then ends the parent in one of three ways:

- `destroy_parent` calls `DestroyWindow` on the parent.
- `exit_thread` ends the parent's thread without destroying its windows.
- `kill_process` terminates the fixture process.

## Run

Stop Dome first, so it does not move the fixture windows. Run on an ordinary desktop with a current Rust toolchain. The folder is a standalone Cargo project, so it can be copied on its own.

```powershell
cd spike/windows-destroy-events
cargo build --release
.\target\release\windows-destroy-events.exe run --repeats 10 --out destroy-events.jsonl
```

Each trial opens and closes a few small windows. Leave them alone until the summary table prints. Ten repeats take about a minute.

| Flag | Default | Meaning |
| --- | --- | --- |
| `--repeats` | 10 | Trials per method, 1 to 1000 |
| `--settle-ms` | 1000 | How long to wait for late events after ending the parent |
| `--out` | `destroy-events.jsonl` | Log path. An existing file is refused. |

## Read the results

The summary table counts one outcome per role, method and trial:

- `destroy_event` means Dome would see the window go away.
- `missing_destroy_event` means the window is gone and no `OBJID_WINDOW` destroy event arrived within the settle time.
- `only_events_dome_ignores` means destroy events arrived only for other object IDs, which Dome drops.
- `window_still_exists` means the window outlived the parent, for example an adopted window on a thread that is still running. The log lists its parent and root afterwards.
- `missing_destroy_event_handle_reused` means another window already holds the handle and no destroy event arrived.
- `destroy_event_but_window_exists` means the event arrived while the window still exists.

The summary also reports how often `EnumWindows` listed an adopted window. Dome's startup discovery uses `EnumWindows`.

A trial counts only when its setup checks pass. They check styles, `GA_ROOT`, `GA_PARENT`, `GW_OWNER` and threads before the parent ends. The log keeps a `trial_setup` record for every trial with each window's facts and any failed checks, a `destroy_event` record for every matching event with its delay, and a `trial_result` record with the outcomes and the facts of windows that survived.

## Limits

The fixture windows are the spike's own. Real apps can adopt windows with other styles or end in other ways. A result covers this Windows build and desktop, not every Windows setup. It shows whether events arrive, not how often real apps adopt windows or how soon Windows reuses a handle. An event that arrives after the settle time counts as missing.

## Focus mode

Tests what Windows reports when the user clicks an adopted window, and whether `SetParent` raises `EVENT_OBJECT_PARENTCHANGE`. It hooks foreground, create, show, destroy, keyboard focus and parent change events with Dome's flags.

```powershell
.\target\release\windows-destroy-events.exe focus --repeats 5 --out focus-events.jsonl
```

Stop Dome first. Keep the mouse and keyboard still until the summary prints, which takes about a minute. The spike moves the cursor and clicks on its own windows, then puts the cursor back. Its top-level windows are topmost so other windows cannot cover them.

Each click trial first clicks a neutral fixture window so that a fixture window already holds the foreground. It then clicks one target and records:

- the foreground window, and its `GA_ROOT`
- the active window and keyboard focus on the foreground thread, from `GetGUIThreadInfo`
- every foreground event, with what Dome would do with it: `rejected_by_decode_event`, `dropped_not_its_own_root`, or `reaches_registry_as_root`

The targets are the parent, both adopted windows, both `WS_CHILD` controls and the owned popup. A click counts only when `WindowFromPoint` names the target at the click point. Otherwise the log records the trial as not evaluable and the spike clicks nothing.

Each adoption trial creates a new window while the hooks run and adopts it with `SetParent`. In one variant the window is adopted and then shown, in the other shown and then adopted. The summary counts trials with a `parent_change` event, and show events that arrived while the window was its own root or after it was adopted. `discover` in Dome registers a window only on a create, show or uncloak event while the window is its own `GA_ROOT`.

The log keeps a `click_result` record per click and an `adoption_result` record per adoption, each with every event and its delay.

A synthetic click is not a user's click. Windows can treat injected input differently, and the spike tests only its own windows.
