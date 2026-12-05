---@meta

-- Type stubs for config.lua and layout.lua.

-- The handle Dome passes to each binding.
---@class dome.Actions
---@field focus_left fun()
---@field focus_right fun()
---@field focus_up fun()
---@field focus_down fun()
---@field focus_parent fun()
---@field focus_tab_next fun()
---@field focus_tab_prev fun()
---@field focus_workspace fun(name: string)
---@field focus_monitor_left fun()
---@field focus_monitor_right fun()
---@field focus_monitor_up fun()
---@field focus_monitor_down fun()
---@field focus_monitor fun(name: string) Focus the monitor named name.
---@field move_left fun()
---@field move_right fun()
---@field move_up fun()
---@field move_down fun()
---@field move_to_workspace fun(name: string)
---@field move_to_monitor_left fun()
---@field move_to_monitor_right fun()
---@field move_to_monitor_up fun()
---@field move_to_monitor_down fun()
---@field move_to_monitor fun(name: string) Move the focused window to the monitor named name.
---@field toggle_split fun() Toggle the spawn direction between horizontal and vertical.
---@field rotate fun() Flip the parent container's split between horizontal and vertical.
---@field toggle_tabbed fun() Switch the parent container between tiling and tabbed.
---@field toggle_float fun()
---@field toggle_fullscreen fun()
---@field grow fun() Widen the column of the focused window by 5% of the work area width, up to the work area width.
---@field shrink fun() Narrow the column of the focused window by 5% of the work area width.
---@field increase_master_count fun()
---@field decrease_master_count fun() Clamped to a minimum of 1.
---@field execute fun(command: string): dome.Task<dome.CommandOutput> Run through /bin/sh -c on macOS and cmd.exe /C on Windows.
---@field close fun()
---@field exit fun() Stop Dome and restore all windows.
---@field mode fun(name: string) Switch to the keymap named name.

---@class dome.CommandStatus
---@field code number? Exit code, absent after signal termination.
---@field signal number? Terminating signal on macOS, absent on Windows.

---@class dome.CommandOutput
---@field stdout string Standard output as raw bytes.
---@field stderr string Standard error as raw bytes.
---@field status dome.CommandStatus Exit code or terminating signal.

---@class dome.Task<Result>
---@field await fun(self: dome.Task<Result>): Result Await once. Operational failures raise catchable errors.

---@alias dome.Binding fun(actions: dome.Actions)

-- All present fields must match, and the first matching rule wins. Wrap a value in /pattern/ for a regex match.
---@class dome.WindowMatcher
---@field app? string On Windows this is the executable's file description, often absent or localized, so prefer process there.
---@field bundle_id? string macOS only, for example com.apple.finder.
---@field title? string
---@field process? string Windows only, for example explorer.exe.
---@field class? string Windows only, for example Shell_TrayWnd.
---@field aumid? string Windows only. Application User Model ID, for example Microsoft.WindowsCalculator_8wekyb3d8bbwe!App.

-- A keymaps table in the config replaces every default with no merge.
---@alias dome.Keymaps table<string, table<dome.Keystroke, dome.Binding>>

---@class dome.PartitionTree
---@field tab_bar_height? number Logical pixels, and it does not scale with font_size.
---@field automatic_tiling? boolean Take the split direction from the focused window's shape.

---@class dome.MasterConfig
---@field master_ratio? number
---@field master_count? number

---@class dome.ScrollingConfig
---@field column_width? number | string Logical pixels, or "<number>%" of the work area. A config reload applies it to every column of a workspace that layout.lua does not name.

-- The monitor Dome passes to reserved_area.
---@class dome.Monitor
---@field name string The unique_name that dome query monitors lists.

-- Logical pixels. An absent edge is 0.
---@class dome.ReservedArea
---@field top? number
---@field bottom? number
---@field left? number
---@field right? number

---@class dome.HookWorkspace
---@field name string
---@field monitor string Origin monitor unique name.

---@class dome.Size
---@field width number
---@field height number

-- The window Dome passes to on_window_detected and on_window_state_changed.
-- Foreign-platform fields raise errors. Guard with dome.os.
---@class dome.HookWindow
---@field is_fullscreen boolean True when the window covers the work area or is in native fullscreen on macOS.
---@field mode "unmanaged" | "tiling" | "float" | "fullscreen" Frozen when the hook trigger starts.
---@field workspace dome.HookWorkspace? Frozen workspace, nil when unmanaged.
---@field minimum_size dome.Size? Platform units. Nil when unknown.
---@field maximum_size dome.Size? Platform units. Nil when unknown.
---@field title string? Nil when unreadable or absent.
---@field application string? Application name.
---@field bundle_id string? macOS only, for example com.apple.finder.
---@field role string | dome.NoRole macOS only. Apple accessibility role, `<none>` when absent.
---@field subrole string | dome.NoRole macOS only. Apple accessibility subrole, `<none>` when absent.
---@field process string Windows only. Executable name, for example explorer.exe.
---@field process_path string? Windows only. Full path to the executable.
---@field class string? Windows only. Window class name.
---@field aumid string? Windows only. Application User Model ID.
---@field style dome.StyleFlags Windows only. Window style flags.
---@field ex_style dome.StyleFlags Windows only. Extended window style flags.
---@field is_owned boolean Windows only. True when another window owns this window.
---@field tile fun() Set the window's mode to tiling. Takes effect immediately.
---@field float fun() Set the window's mode to floating. Takes effect immediately.
---@field fullscreen fun() Set the window's mode to fullscreen. Takes effect immediately.
---@field unmanage fun() Leave the window unmanaged. Takes effect immediately.

---@class dome.NoRole

-- Flag set for Windows style and ex_style fields.
---@class dome.StyleFlags
---@field has fun(self: dome.StyleFlags, mask: integer): boolean True when every bit of the one nonzero mask is set.

---@class dome.Config
---@field border_size? number Logical pixels.
---@field theme? "latte" | "frappe" | "macchiato" | "mocha" Catppuccin flavor.
---@field log_level? "trace" | "debug" | "info" | "warn" | "error"
---@field start_at_login? boolean
---@field layout? "partition_tree" | "master" | "scrolling"
---@field minimum_width? number | string Logical pixels, or "<number>%" of the work area. 0 means unconstrained.
---@field minimum_height? number | string Logical pixels, or "<number>%" of the work area. 0 means unconstrained.
---@field maximum_width? number | string Logical pixels, or "<number>%" of the work area. 0 means unconstrained.
---@field maximum_height? number | string Logical pixels, or "<number>%" of the work area. 0 means unconstrained.
---@field partition_tree? dome.PartitionTree
---@field master? dome.MasterConfig
---@field scrolling? dome.ScrollingConfig
---@field font_size? number Widget text size, in logical pixels.
---@field font_family? string
---@field env? table<string, string> Extra variables for actions.execute commands.
---@field keymaps? dome.Keymaps
---@field reserved_area? fun(monitor: dome.Monitor): dome.ReservedArea?
---@field on_window_detected? fun(window: dome.HookWindow)
---@field on_window_state_changed? fun(window: dome.HookWindow)

-- Keyed by monitor name.
---@alias dome.Layout table<string, dome.MonitorLayout>

-- Keyed by workspace name.
---@alias dome.MonitorLayout table<string, dome.LayoutWorkspace>

---@class dome.LayoutWorkspace
---@field layout "partition_tree" | "master" | "scrolling"
---@field tree? dome.TreeNode partition_tree only.
---@field master_ratio? number master only.
---@field master_count? number master only.
---@field column_width? number | string scrolling only. Overrides scrolling.column_width.
---@field master? dome.Pane master only.
---@field secondary? dome.Pane master only.
---@field columns? dome.Column[] scrolling only.
---@field float? dome.WindowMatcher[]
---@field fullscreen? dome.WindowMatcher[]

---@alias dome.TreeNode dome.WindowMatcher | dome.TreeNode[] | dome.TreeContainer

---@class dome.TreeContainer
---@field split? "horizontal" | "vertical" | "tabbed"
---@field children dome.TreeNode[]

---@alias dome.Pane dome.WindowMatcher[] | dome.PaneContainer

---@class dome.PaneContainer
---@field display? "tiling" | "tabbed"
---@field children dome.WindowMatcher[]

---@alias dome.Column dome.WindowMatcher | dome.ColumnContainer

---@class dome.ColumnContainer
---@field width? number | string Logical pixels, or "<number>%" of the work area.
---@field children dome.WindowMatcher[] Top to bottom.

-- Built by adding a key to a modifier, for example Meta + "h", or named on its own as Space, Enter, or Escape.
---@class dome.Keystroke

-- Meta (or Cmd, Win) is Command on macOS and the Windows key on Windows. Alt (or Opt, Option) is Option on macOS.
---@class dome.Modifier
---@operator add(string): dome.Keystroke
---@operator add(dome.Keystroke): dome.Keystroke
---@operator add(dome.Modifier): dome.Modifier

---@type dome.Modifier
Meta = nil
---@type dome.Modifier
Alt = nil
---@type dome.Modifier
Ctrl = nil
---@type dome.Modifier
Shift = nil
---@type dome.Modifier
Cmd = nil
---@type dome.Modifier
Win = nil
---@type dome.Modifier
Option = nil
---@type dome.Modifier
Opt = nil
---@type dome.Modifier
Control = nil

---@type dome.Keystroke
Space = nil
---@type dome.Keystroke
Enter = nil
---@type dome.Keystroke
Return = nil
---@type dome.Keystroke
Escape = nil
---@type dome.Keystroke
Esc = nil
---@type dome.Keystroke
Tab = nil
---@type dome.Keystroke
Backspace = nil
---@type dome.Keystroke
Up = nil
---@type dome.Keystroke
Down = nil
---@type dome.Keystroke
Left = nil
---@type dome.Keystroke
Right = nil

---@class dome.Builder
---@field defaults fun(): dome.Config

---@class dome.Dome
---@field os "macos" | "windows"
---@field env table<string, string> The environment that started Dome.
---@field log_info fun(...: any) Log a message at the info level.
---@field log_debug fun(...: any) Same as log_info, at the debug level.
---@field log_warn fun(...: any) Same as log_info, at the warn level.
---@field log_error fun(...: any) Same as log_info, at the error level.
---@field defaults fun(): dome.Config
---@field with_default_modifier fun(modifier: dome.Modifier): dome.Builder Meta or Alt only.

---@type dome.Dome
dome = nil

-- Apple accessibility role constants. Each is a global string equal to its name.
---@type string
AXApplication = nil
---@type string
AXBrowser = nil
---@type string
AXBusyIndicator = nil
---@type string
AXButton = nil
---@type string
AXCell = nil
---@type string
AXCheckBox = nil
---@type string
AXColorWell = nil
---@type string
AXColumn = nil
---@type string
AXComboBox = nil
---@type string
AXDateField = nil
---@type string
AXDisclosureTriangle = nil
---@type string
AXDockItem = nil
---@type string
AXDrawer = nil
---@type string
AXGrid = nil
---@type string
AXGroup = nil
---@type string
AXGrowArea = nil
---@type string
AXHeading = nil
---@type string
AXHandle = nil
---@type string
AXHelpTag = nil
---@type string
AXImage = nil
---@type string
AXIncrementor = nil
---@type string
AXLayoutArea = nil
---@type string
AXLayoutItem = nil
---@type string
AXLevelIndicator = nil
---@type string
AXList = nil
---@type string
AXMatte = nil
---@type string
AXMenu = nil
---@type string
AXMenuBar = nil
---@type string
AXMenuBarItem = nil
---@type string
AXMenuButton = nil
---@type string
AXMenuItem = nil
---@type string
AXOutline = nil
---@type string
AXPopover = nil
---@type string
AXPopUpButton = nil
---@type string
AXProgressIndicator = nil
---@type string
AXRadioButton = nil
---@type string
AXRadioGroup = nil
---@type string
AXRelevanceIndicator = nil
---@type string
AXRow = nil
---@type string
AXRuler = nil
---@type string
AXRulerMarker = nil
---@type string
AXScrollArea = nil
---@type string
AXScrollBar = nil
---@type string
AXSheet = nil
---@type string
AXSlider = nil
---@type string
AXSplitGroup = nil
---@type string
AXSplitter = nil
---@type string
AXStaticText = nil
---@type string
AXSystemWide = nil
---@type string
AXTabGroup = nil
---@type string
AXTable = nil
---@type string
AXTextArea = nil
---@type string
AXTextField = nil
---@type string
AXTimeField = nil
---@type string
AXToolbar = nil
---@type string
AXUnknown = nil
---@type string
AXValueIndicator = nil
---@type string
AXWindow = nil

-- Apple accessibility subrole constants. Each is a global string equal to its name.
---@type string
AXCloseButton = nil
---@type string
AXContentList = nil
---@type string
AXDecrementArrow = nil
---@type string
AXDecrementPage = nil
---@type string
AXDefinitionList = nil
---@type string
AXDescriptionList = nil
---@type string
AXDialog = nil
---@type string
AXFloatingWindow = nil
---@type string
AXFullScreenButton = nil
---@type string
AXIncrementArrow = nil
---@type string
AXIncrementPage = nil
---@type string
AXMinimizeButton = nil
---@type string
AXOutlineRow = nil
---@type string
AXRatingIndicator = nil
---@type string
AXSearchField = nil
---@type string
AXSecureTextField = nil
---@type string
AXSortButton = nil
---@type string
AXStandardWindow = nil
---@type string
AXSwitch = nil
---@type string
AXDecorative = nil
---@type string
AXSystemDialog = nil
---@type string
AXSystemFloatingWindow = nil
---@type string
AXTableRow = nil
---@type string
AXTimeline = nil
---@type string
AXToggle = nil
---@type string
AXToolbarButton = nil
---@type string
AXZoomButton = nil
---@type string
AXApplicationDockItem = nil
---@type string
AXDocumentDockItem = nil
---@type string
AXFolderDockItem = nil
---@type string
AXMinimizedWindowDockItem = nil
---@type string
AXURLDockItem = nil
---@type string
AXDockExtraDockItem = nil
---@type string
AXTrashDockItem = nil
---@type string
AXSeparatorDockItem = nil
---@type string
AXProcessSwitcherList = nil

-- Win32 window style constants (WS_). Each nonzero constant is a global integer.
---@type integer
WS_POPUP = nil
---@type integer
WS_CHILD = nil
---@type integer
WS_MINIMIZE = nil
---@type integer
WS_VISIBLE = nil
---@type integer
WS_DISABLED = nil
---@type integer
WS_CLIPSIBLINGS = nil
---@type integer
WS_CLIPCHILDREN = nil
---@type integer
WS_MAXIMIZE = nil
---@type integer
WS_CAPTION = nil
---@type integer
WS_BORDER = nil
---@type integer
WS_DLGFRAME = nil
---@type integer
WS_VSCROLL = nil
---@type integer
WS_HSCROLL = nil
---@type integer
WS_SYSMENU = nil
---@type integer
WS_THICKFRAME = nil
---@type integer
WS_GROUP = nil
---@type integer
WS_TABSTOP = nil
---@type integer
WS_MINIMIZEBOX = nil
---@type integer
WS_MAXIMIZEBOX = nil
---@type integer
WS_ICONIC = nil
---@type integer
WS_SIZEBOX = nil
---@type integer
WS_CHILDWINDOW = nil
---@type integer
WS_OVERLAPPEDWINDOW = nil
---@type integer
WS_POPUPWINDOW = nil
---@type integer
WS_TILEDWINDOW = nil

-- Win32 extended window style constants (WS_EX_). Each nonzero constant is a global integer.
---@type integer
WS_EX_DLGMODALFRAME = nil
---@type integer
WS_EX_NOPARENTNOTIFY = nil
---@type integer
WS_EX_TOPMOST = nil
---@type integer
WS_EX_ACCEPTFILES = nil
---@type integer
WS_EX_TRANSPARENT = nil
---@type integer
WS_EX_MDICHILD = nil
---@type integer
WS_EX_TOOLWINDOW = nil
---@type integer
WS_EX_WINDOWEDGE = nil
---@type integer
WS_EX_CLIENTEDGE = nil
---@type integer
WS_EX_CONTEXTHELP = nil
---@type integer
WS_EX_RIGHT = nil
---@type integer
WS_EX_RTLREADING = nil
---@type integer
WS_EX_LEFTSCROLLBAR = nil
---@type integer
WS_EX_CONTROLPARENT = nil
---@type integer
WS_EX_STATICEDGE = nil
---@type integer
WS_EX_APPWINDOW = nil
---@type integer
WS_EX_LAYERED = nil
---@type integer
WS_EX_NOINHERITLAYOUT = nil
---@type integer
WS_EX_NOREDIRECTIONBITMAP = nil
---@type integer
WS_EX_LAYOUTRTL = nil
---@type integer
WS_EX_COMPOSITED = nil
---@type integer
WS_EX_NOACTIVATE = nil
---@type integer
WS_EX_OVERLAPPEDWINDOW = nil
---@type integer
WS_EX_PALETTEWINDOW = nil
