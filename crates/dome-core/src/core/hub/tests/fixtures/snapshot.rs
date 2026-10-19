use std::collections::BTreeMap;
use std::fmt;

use crate::publication::{
    Attachment, CompositorCommand, DomeUpdate, MonitorLayout, PublishedMonitor, PublishedState,
    TabbedContainer, WorkspaceEntry,
};
use crate::{PixelRect, WindowHandle};

#[derive(PartialEq, Eq)]
pub(crate) struct Snapshot(String);

impl fmt::Display for Snapshot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl fmt::Debug for Snapshot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

pub fn render<U>(
    update: &DomeUpdate<U>,
    executed: &[String],
    exited: bool,
    modes: &[String],
    labels: &BTreeMap<WindowHandle, String>,
) -> Snapshot {
    let mut monitors: Vec<_> = update.state.monitors.iter().collect();
    monitors.sort_by_key(|monitor| (monitor.system_work_area.x(), monitor.system_work_area.y()));
    let mut lines = vec![
        focused_line(&update.state, labels),
        workspaces_line(&update.state),
    ];
    lines.extend(minimized_line(&update.state, labels));
    lines.extend(effects_line(
        executed,
        exited,
        modes,
        &update.commands,
        labels,
    ));
    for monitor in &monitors {
        lines.push(monitor_line(monitor, labels));
        lines.extend(
            placement_lines(&monitor.layout, labels)
                .into_iter()
                .map(|line| format!("  {line}")),
        );
    }
    let grids: Vec<String> = monitors
        .iter()
        .filter(|monitor| !monitor.work_area.is_empty())
        .map(|monitor| grid(monitor, labels))
        .collect();
    Snapshot(format!("{}\n{}", lines.join("\n"), grids.join("\n\n")))
}

fn focused_line<U>(state: &PublishedState<U>, labels: &BTreeMap<WindowHandle, String>) -> String {
    let window = state
        .selected_window
        .map_or_else(|| "none".to_owned(), |id| labels[&id].clone());
    let monitor = state
        .monitors
        .iter()
        .find(|monitor| monitor.handle == state.focused_monitor)
        .expect("the focused monitor should be published");
    format!("focused {window} on {}", monitor.unique_name)
}

fn workspaces_line<U>(state: &PublishedState<U>) -> String {
    let entries: Vec<String> = state
        .workspaces
        .iter()
        .map(|workspace| {
            let (location, monitor_name) = match &workspace.attachment {
                Attachment::Attached => (
                    "on",
                    state
                        .monitors
                        .iter()
                        .find(|monitor| monitor.handle == workspace.monitor)
                        .expect("attached workspace should have a monitor")
                        .unique_name
                        .as_str(),
                ),
                Attachment::Parked { origin } => ("parked from", origin.as_str()),
            };
            let marker = if workspace.id == state.focused_workspace {
                " (focused)"
            } else if state
                .monitors
                .iter()
                .any(|monitor| monitor.active_workspace == workspace.id)
            {
                " (visible)"
            } else {
                ""
            };
            format!("{} {location} {monitor_name}{marker}", workspace.name)
        })
        .collect();
    format!("workspaces: {}", entries.join(", "))
}

fn minimized_line<U>(
    state: &PublishedState<U>,
    labels: &BTreeMap<WindowHandle, String>,
) -> Option<String> {
    let mut minimized: Vec<_> = state
        .windows
        .iter()
        .filter(|(_, window)| window.minimized)
        .collect();
    minimized.sort_by_key(|(handle, _)| &labels[*handle]);
    let entries: Vec<String> = minimized
        .into_iter()
        .map(|(handle, window)| {
            format!(
                "{} {:?}",
                labels[handle],
                window.metadata.title().unwrap_or_default()
            )
        })
        .collect();
    (!entries.is_empty()).then(|| format!("minimized: {}", entries.join(", ")))
}

fn effects_line(
    executed: &[String],
    exited: bool,
    modes: &[String],
    commands: &[CompositorCommand],
    labels: &BTreeMap<WindowHandle, String>,
) -> Option<String> {
    let mut entries: Vec<String> = Vec::new();
    for command in commands {
        let entry = match command {
            CompositorCommand::Close(id) => format!(
                "close {}",
                labels
                    .get(id)
                    .map_or_else(|| format!("{id:?}"), |l| l.clone())
            ),
            CompositorCommand::Minimize(id) => format!(
                "minimize {}",
                labels
                    .get(id)
                    .map_or_else(|| format!("{id:?}"), |l| l.clone())
            ),
            CompositorCommand::Restore(id) => format!(
                "unminimize {}",
                labels
                    .get(id)
                    .map_or_else(|| format!("{id:?}"), |l| l.clone())
            ),
        };
        entries.push(entry);
    }
    entries.extend(
        executed
            .iter()
            .map(|command| format!("execute {command:?}")),
    );
    entries.extend(modes.iter().map(|mode| format!("mode {mode}")));
    if exited {
        entries.push("exit".to_owned());
    }
    (!entries.is_empty()).then(|| format!("effects: {}", entries.join(", ")))
}

fn monitor_line<U>(
    monitor: &PublishedMonitor<U>,
    labels: &BTreeMap<WindowHandle, String>,
) -> String {
    let mut line = format!(
        "{} {} border {}",
        monitor.unique_name,
        rectangle(monitor.work_area),
        monitor.border_thickness.value()
    );
    if let MonitorLayout::Fullscreen { window, .. } = &monitor.layout {
        line.push_str(&format!(" fullscreen {}", labels[window]));
    }
    if let Some(id) = monitor.cg_display_id {
        line.push_str(&format!(" cg_display_id {id}"));
    }
    if let Some(device) = &monitor.gdi_device {
        line.push_str(&format!(" gdi_device {device}"));
    }
    line
}

fn rectangle<U>(rect: PixelRect<U>) -> String {
    format!(
        "{},{} {}x{}",
        rect.x().value(),
        rect.y().value(),
        rect.width().value(),
        rect.height().value()
    )
}

fn markers(highlighted: bool) -> String {
    if highlighted {
        " highlighted".to_owned()
    } else {
        String::new()
    }
}

fn placement_lines<U>(
    layout: &MonitorLayout<U>,
    labels: &BTreeMap<WindowHandle, String>,
) -> Vec<String> {
    let MonitorLayout::Tiled {
        windows,
        tabbed_containers,
    } = layout
    else {
        return Vec::new();
    };
    let mut windows: Vec<_> = windows
        .iter()
        .map(|(id, entry)| {
            let line = match entry {
                WorkspaceEntry::Tiling {
                    rectangle: content,
                    visible_rectangle,
                    is_highlighted,
                } => {
                    let off_screen = if visible_rectangle != content {
                        " off-screen"
                    } else {
                        ""
                    };
                    format!(
                        "{} {}{}{off_screen}",
                        labels[id],
                        rectangle(*content),
                        markers(*is_highlighted)
                    )
                }
                WorkspaceEntry::Float { is_highlighted } => {
                    format!("{} float{}", labels[id], markers(*is_highlighted))
                }
            };
            (&labels[id], line)
        })
        .collect();
    windows.sort_by_key(|(label, _)| *label);
    let mut lines: Vec<_> = windows.into_iter().map(|(_, line)| line).collect();
    let mut container_lines: Vec<_> = tabbed_containers
        .iter()
        .map(|container| {
            let band = container.tab_bar_band;
            let position = format!(
                "{},{} {}x",
                band.x().value(),
                band.y().value(),
                band.width().value()
            );
            let line = format!(
                "container tabbed active={} titles=[{}]{}",
                container.active_tab_index,
                container
                    .tabs
                    .iter()
                    .map(|tab| tab.title.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                markers(container.is_highlighted)
            );
            (position, line)
        })
        .collect();
    // A tab bar starts at its container's corner, so sorting by the tab bar's
    // position string gives containers a stable order by position.
    container_lines.sort();
    lines.extend(container_lines.into_iter().map(|(_, line)| line));
    lines
}

fn grid<U>(monitor: &PublishedMonitor<U>, labels: &BTreeMap<WindowHandle, String>) -> String {
    let work_area = monitor.work_area;
    let mut cells =
        vec![vec![' '; work_area.width().value() as usize]; work_area.height().value() as usize];
    match &monitor.layout {
        MonitorLayout::Fullscreen {
            window, rectangle, ..
        } => draw_box(
            &mut cells,
            relative(*rectangle, work_area),
            &labels[window],
            [false; 4],
        ),
        MonitorLayout::Tiled {
            windows,
            tabbed_containers,
        } => draw_tiled(&mut cells, windows, tabbed_containers, work_area, labels),
    }
    cells
        .iter()
        .map(|row| row.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn draw_tiled<U>(
    cells: &mut [Vec<char>],
    windows: &[(WindowHandle, WorkspaceEntry<U>)],
    tabbed_containers: &[TabbedContainer<U>],
    work_area: PixelRect<U>,
    labels: &BTreeMap<WindowHandle, String>,
) {
    {
        let tiling: Vec<_> = windows
            .iter()
            .filter_map(|(id, entry)| match entry {
                WorkspaceEntry::Tiling {
                    rectangle,
                    visible_rectangle,
                    is_highlighted,
                } => Some((id, *rectangle, *visible_rectangle, *is_highlighted)),
                _ => None,
            })
            .collect();
        for (id, rectangle, visible, _) in &tiling {
            draw_box(
                cells,
                relative(*visible, work_area),
                &labels[*id],
                clip_edges(*rectangle, *visible),
            );
        }
        for container in tabbed_containers {
            draw_tab_bar(cells, container, work_area);
        }
        let highlighted_float = windows.iter().any(|(_, entry)| {
            matches!(
                entry,
                WorkspaceEntry::Float {
                    is_highlighted: true
                }
            )
        });
        if !highlighted_float {
            for (_, rectangle, visible, _) in tiling.iter().filter(|(.., highlighted)| *highlighted)
            {
                draw_border(
                    cells,
                    relative(*visible, work_area),
                    clip_edges(*rectangle, *visible),
                    true,
                );
            }
        }
    }
}

fn relative<U>(rect: PixelRect<U>, work_area: PixelRect<U>) -> PixelRect<U> {
    PixelRect::new(
        rect.x().value() - work_area.x().value(),
        rect.y().value() - work_area.y().value(),
        rect.width().value(),
        rect.height().value(),
    )
}

fn clip_edges<U>(border_box: PixelRect<U>, visible: PixelRect<U>) -> [bool; 4] {
    [
        visible.x() > border_box.x(),
        visible.right() < border_box.right(),
        visible.y() > border_box.y(),
        visible.bottom() < border_box.bottom(),
    ]
}

fn put(grid: &mut [Vec<char>], x: i32, y: i32, character: char) {
    if let Ok(row) = usize::try_from(y)
        && let Ok(column) = usize::try_from(x)
        && let Some(cell) = grid.get_mut(row).and_then(|row| row.get_mut(column))
    {
        *cell = character;
    }
}

fn draw_border<U>(grid: &mut [Vec<char>], rect: PixelRect<U>, clip: [bool; 4], highlighted: bool) {
    if rect.is_empty() {
        return;
    }
    let left = rect.x().value();
    let right = rect.right().value() - 1;
    let top = rect.y().value();
    let bottom = rect.bottom().value() - 1;
    let [clip_left, clip_right, clip_top, clip_bottom] = clip;
    let horizontal = if highlighted { '*' } else { '-' };
    let vertical = if highlighted { '*' } else { '|' };
    let corner = if highlighted { '*' } else { '+' };
    for column in left..=right {
        if !clip_top {
            put(grid, column, top, horizontal);
        }
        if !clip_bottom {
            put(grid, column, bottom, horizontal);
        }
    }
    for row in top..=bottom {
        if !clip_left {
            put(grid, left, row, vertical);
        }
        if !clip_right {
            put(grid, right, row, vertical);
        }
    }
    for (x, y, clipped) in [
        (left, top, clip_left || clip_top),
        (right, top, clip_right || clip_top),
        (left, bottom, clip_left || clip_bottom),
        (right, bottom, clip_right || clip_bottom),
    ] {
        if !clipped {
            put(grid, x, y, corner);
        }
    }
}

fn draw_box<U>(grid: &mut [Vec<char>], rect: PixelRect<U>, label: &str, clip: [bool; 4]) {
    if rect.is_empty() {
        return;
    }
    draw_border(grid, rect, clip, false);
    let middle = (rect.x().value() as f64 + rect.width().value() as f64 / 2.0).round() as i32;
    let row = (rect.y() + (rect.height() - crate::Length::new(1)).to_length() / 2).value();
    let start = middle - label.chars().count() as i32 / 2;
    for (index, character) in label.chars().enumerate() {
        let column = start + index as i32;
        if column > rect.x().value() && column < rect.right().value() - 1 {
            put(grid, column, row, character);
        }
    }
}

fn draw_tab_bar<U>(
    grid: &mut [Vec<char>],
    container: &TabbedContainer<U>,
    work_area: PixelRect<U>,
) {
    let band = relative(container.visible_tab_bar_band, work_area);
    if band.is_empty() {
        return;
    }
    let left = band.x().value();
    let right = band.right().value() - 1;
    let top = band.y().value();
    let bottom = band.bottom().value() - 1;
    for column in left..=right {
        put(grid, column, top, '-');
    }
    put(grid, left, top, '+');
    put(grid, right, top, '+');
    for row in top + 1..=bottom {
        put(grid, left, row, '|');
        put(grid, right, row, '|');
    }
    if container.tabs.is_empty() {
        return;
    }
    let width = (right - left - 1).max(0) / container.tabs.len() as i32;
    let label_row = (band.y() + band.height() / 2).value();
    for (index, tab) in container.tabs.iter().enumerate() {
        let title = &tab.title;
        let start = left + 1 + index as i32 * width;
        let end = if index + 1 == container.tabs.len() {
            right - 1
        } else {
            start + width - 1
        };
        let display = if index == container.active_tab_index {
            format!("[{title}]")
        } else {
            title.clone()
        };
        let label_start = (start + end) / 2 - display.chars().count() as i32 / 2;
        for (offset, character) in display.chars().enumerate() {
            let column = label_start + offset as i32;
            if column >= start && column <= end {
                put(grid, column, label_row, character);
            }
        }
        if index + 1 < container.tabs.len() && end + 1 > left && end + 1 < right {
            for row in top + 1..=bottom {
                put(grid, end + 1, row, '|');
            }
        }
    }
}
