# Integrations

## YASB

1. Copy [`dome_workspaces.ps1`](../integrations/yasb/dome_workspaces.ps1) to `C:\yasb\dome_workspaces.ps1`.
2. Query the available monitors. Note each monitor's `device_name` and `gdi_device`.

   ```powershell
   dome query monitors | ConvertFrom-Json | Format-Table device_name, gdi_device
   ```

3. Add a bar and a widget to `%USERPROFILE%\.config\yasb\config.yaml`, then reload YASB.

```yaml
bars:
  dome-bar-1:
    enabled: true
    window_flags:
      windows_app_bar: true
    # Substitute with the `device_name` from `dome query monitors`
    screens: ['<DEVICE_NAME>']
    widgets:
      left: ['dome_workspaces_1']

widgets:
  dome_workspaces_1:
    type: 'yasb.custom.CustomWidget'
    options:
      label: '{data}'
      label_alt: '{data}'
      class_name: 'dome-workspaces-widget'
      exec_options:
        # Substitute with the `gdi_device` from `dome query monitors`
        run_cmd: 'powershell -NoProfile -ExecutionPolicy Bypass -File C:\yasb\dome_workspaces.ps1 <GDI_DEVICE>'
        run_interval: 1000
        return_format: 'string'
```

Repeat for each additional monitor, for example:

```yaml
bars:
  dome-bar-1:
    screens: ['DELL P2419H']
    widgets:
      left: ['dome_workspaces_1']
    # ... the rest of the bar config
  dome-bar-2:
    screens: ['LG HDR 4K']
    widgets:
      left: ['dome_workspaces_2']
    # ...

widgets:
  dome_workspaces_1:
    options:
      exec_options:
        run_cmd: 'powershell -NoProfile -ExecutionPolicy Bypass -File C:\yasb\dome_workspaces.ps1 \\.\DISPLAY1'
    # ... the rest of the widget config
  dome_workspaces_2:
    options:
      exec_options:
        run_cmd: 'powershell -NoProfile -ExecutionPolicy Bypass -File C:\yasb\dome_workspaces.ps1 \\.\DISPLAY2'
    # ...
```

## SketchyBar

1. Install Lua and [SbarLua](https://github.com/FelixKratz/SbarLua).
2. Copy [`dome.lua`](../integrations/sketchybar/dome.lua) to `~/.config/sketchybar/dome/dome.lua`.
3. End `sketchybarrc` with this, adjusting the module path to your SbarLua installation:

   ```sh
   export LUA_CPATH="$HOME/.local/share/sketchybar_lua/?.so;;"
   exec lua "$CONFIG_DIR/dome/dome.lua"
   ```

4. Run `sketchybar --reload`.

If you use a custom SketchyBar config directory, copy the `dome` folder there instead.

## Zebar

1. Copy the `integrations/zebar` folder (<https://github.com/l0ngvh/Dome/tree/main/integrations/zebar>) to `%USERPROFILE%\.glzr\zebar\`.
2. Enable the widget pack from the Zebar tray menu.

## Raycast

1. Build the extension from [`integrations/raycast`](../integrations/raycast):

   ```sh
   cd integrations/raycast
   npm ci
   npm run build
   ```

2. Copy the contents of `dist/` to `~/.config/raycast/extensions/dome/`.
3. Restart Raycast.

## Flow Launcher

1. Copy the [`integrations/flow-launcher`](../integrations/flow-launcher) folder to `%APPDATA%\FlowLauncher\Plugins\flow-launcher\`.
2. Install its dependencies:

   ```powershell
   cd "$env:APPDATA\FlowLauncher\Plugins\flow-launcher"
   python -m pip install -r requirements.txt -t lib
   ```

3. Restart Flow Launcher.
