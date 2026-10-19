# Configuration

On first launch, Dome writes its own configuration file to these locations:

- macOS: `~/.config/dome/config.lua` (or `$XDG_CONFIG_HOME/dome/config.lua`).
- Windows: `%APPDATA%\dome\config.lua`.

Both can be overridden with `dome launch -c <path>`. The configuration is
automatically applied on save.

```lua
local config = dome.defaults()

config.theme = "latte"
config.font_size = 15.0

config.keymaps.main[Meta + Space] = function(actions)
  actions.execute("open -a Raycast")
end

local terminal = dome.os == "macos" and "open -a Terminal" or "wt"
config.keymaps.main[Meta + Return] = function(actions)
  actions.execute(terminal)
end

-- Ignore windows that match a rule.
-- All keys must match, and the first matching rule wins. Wrap a value in /.../ for a regex match.
config.ignore = { { app = "Finder", title = "Trash" }, { app = "/IINA|VLC/" } }

return config
```

## Defining key bindings

Bindings live in named keymaps, and the default has only `main`.
[`resources/default.lua`](../resources/default.lua) holds the default bindings.

```lua
local config = dome.defaults()

config.keymaps.main[Meta + "h"] = function(actions) actions.focus_left() end
config.keymaps.main[Meta + Shift + "1"] = function(actions)
  actions.move_to_workspace("1")
  actions.focus_workspace("1")
end
local hyper = Meta + Alt + Shift + Ctrl
config.keymaps.main[hyper + Space] = function(actions)
  actions.execute("open -a Terminal")
end
-- a plain string works as well
config.keymaps.main["meta+return"] = function(actions) actions.execute("open -a Terminal") end
```

To add another keymap table:

```lua
config.keymaps.main[Meta + "m"] = function(actions) actions.mode("monitor") end
config.keymaps.monitor = {
  ["h"] = function(actions) actions.focus_monitor_left() end,
  ["l"] = function(actions) actions.focus_monitor_right() end,
  -- keep a binding back to main, or the keyboard stays in this keymap until Dome restarts
  ["escape"] = function(actions) actions.mode("main") end,
}
```

To replace the defaults outright:

```lua
config.keymaps = {
  main = {
    [Meta + "h"] = function(actions) actions.focus_left() end,
    [Meta + "r"] = function(actions) actions.mode("resize") end,
  },
  resize = {
    ["h"] = function(actions) actions.shrink() end,
    ["l"] = function(actions) actions.grow() end,
    ["escape"] = function(actions) actions.mode("main") end,
  },
}
```

## Built-in helpers

### `dome.os`

The platform Dome runs on, `"macos"` or `"windows"`.

### `dome.env`

The environment variables that Dome started with.

### `dome.defaults(): Config`

Build the default config table. See [`resources/default.lua`](../resources/default.lua).

### `dome.with_default_modifier(m: Modifier): dome.Builder`

Change the modifier in the default keymap that `defaults()` returns to `m`.
`m` must be `Meta` or `Alt`.

Example:
```lua
local config = dome.with_default_modifier(Meta).defaults()
```

### `dome.log_debug(...: any)`, `log_info(...: any)`, `log_warn(...: any)`, `log_error(...: any)`

Log a message at the level in the function name.

Example:
```lua
dome.log_info("loaded on", dome.os, "with", 3, "keymaps")
```

### `Meta`/`Alt`/`Ctrl`/`Shift`

Combines with a key or another modifier using `+`, for example
`Meta + Shift + "1"`. Each modifier also has a string form:

- `Meta`, `Cmd`, or `Win`:
  `"meta"`, `"cmd"`, or `"win"`
- `Alt`, `Opt`, or `Option`: `"alt"`, `"opt"`, or `"option"`
- `Ctrl` or `Control`: `"ctrl"` or `"control"`
- `Shift`: `"shift"`

### `Space`/`Enter`/`Escape`/`Tab`/`Backspace`/`Up`/`Down`/`Left`/`Right`

Represents non-character keys. Each key also has a string form:

- `Space`: `"space"`
- `Enter` or `Return` (also numpad Enter): `"return"` or `"enter"`
- `Escape` or `Esc`: `"escape"`
- `Tab`: `"tab"`
- `Backspace`: `"backspace"`
- `Up`, `Down`, `Left`, `Right`: `"up"`, `"down"`, `"left"`, `"right"`

## Actions

Dome passes an `actions` handle to each binding function.

### `actions.focus_left()`, `focus_right()`, `focus_up()`, `focus_down()`

Focus the neighboring window in that direction.

### `actions.focus_parent()`

Focus the parent container.

### `actions.focus_workspace(name: string)`

Switch to the workspace named `name`. Any string is valid.

### `actions.focus_monitor_left()`, `focus_monitor_right()`, `focus_monitor_up()`, `focus_monitor_down()`

Focus the nearest monitor in that direction.

### `actions.focus_monitor(name: string)`

Focus the monitor named `name`. `dome query monitors` lists the monitor names.

### `actions.focus_tab_next()`, `focus_tab_prev()`

Focus the next or previous tab in a tabbed container.

### `actions.move_left()`, `move_right()`, `move_up()`, `move_down()`

Move the focused window one step in that direction.

### `actions.move_to_workspace(name: string)`

Move the focused window to the workspace named `name`.

### `actions.move_to_monitor_left()`, `move_to_monitor_right()`, `move_to_monitor_up()`, `move_to_monitor_down()`

Move the focused window to the nearest monitor in that direction.

### `actions.move_to_monitor(name: string)`

Move the focused window to the monitor named `name`.

### `actions.toggle_split()`

Toggle the spawn direction between horizontal and vertical.

### `actions.rotate()`

Flip the parent container's split direction between horizontal and vertical.

### `actions.toggle_tabbed()`

Toggle the parent container between split and tabbed layout. A new window does
not join a tabbed container.

### `actions.toggle_float()`

Toggle the focused window between tiling and floating.

### `actions.toggle_fullscreen()`

Toggle the focused window between normal and fullscreen.

### `actions.grow()`, `shrink()`

Widen or narrow the column of the focused window by 5% of the work area width.

### `actions.increase_master_count()`, `decrease_master_count()`

Add or remove one window slot in the master area, with a minimum of 1.

### `actions.execute(command: string): Task<CommandOutput>`

Await the task to read its output:

- `stdout` contains standard output.
- `stderr` contains standard error.
- `status` contains the exit code in `code`, or the terminating signal in `signal`.

Helpers can declare the task's result type without awaiting it:

```lua
---@param actions Actions
---@return Task<CommandOutput>
local function echo_ready(actions)
  return actions.execute("echo ready")
end

config.keymaps.main[Meta + "o"] = function(actions)
  local output = echo_ready(actions):await()
  if output.status.code == 0 then
    dome.log_info(output.stdout)
  else
    dome.log_warn(output.stderr, output.status.code, output.status.signal)
  end
end
```

### `actions.save_layout(): Task<nil>`

Saving starts when `save_layout` is called. Await the returned task to wait for
persistence and receive any save error. Discarding the task does not cancel the
save.

```lua
config.keymaps.main[Meta + "s"] = function(actions)
  actions.save_layout():await()
end
```

### `actions.apply_layout(): Task<nil>`

Applying starts when `apply_layout` is called. Await the returned task to wait
until Dome has read, parsed, and applied the saved layout. Read and parse errors
are raised by the await. Discarding the task does not cancel the apply.

```lua
config.keymaps.main[Meta + "a"] = function(actions)
  actions.apply_layout():await()
end
```

### `actions.close()`

Close the focused window.

### `actions.exit()`

Stop Dome and restore all windows.

### `actions.mode(name: string)`

Switch to the keymap named `name`. `actions.mode("main")` returns to the `main`
keymap.
