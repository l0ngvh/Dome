use std::sync::{Arc, Mutex};

use crate::platform::overlay_renderer::OverlayRenderer;
use crate::theme::{Flavor, Theme};
use dome_core::font::FontConfig;
use dome_core::{
    Child, ContainerId, Dimension, FractionalCoordinate, FractionalLength, FractionalSize, Logical,
    Physical, Size, TabEntry,
};
use egui::{Align, CornerRadius, Layout, Rect, RichText, Sense, StrokeKind, TextStyle, pos2, vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct TabTarget {
    pub(crate) container: ContainerId,
    pub(crate) child: Child,
}

/// The canvas can be taller than the surface, which clips rather than squashes it.
#[derive(Clone, PartialEq)]
pub(crate) struct TabBarContent {
    pub(crate) scale: f64,
    pub(crate) surface_size: FractionalSize<Logical>,
    pub(crate) canvas_size: FractionalSize<Logical>,
    pub(crate) border: FractionalLength<Logical>,
    pub(crate) tabs: Vec<TabEntry>,
    pub(crate) active_index: usize,
    pub(crate) is_highlighted: bool,
}

pub(crate) struct TabBarWidget {
    renderer: OverlayRenderer,
    paint: Arc<Mutex<TabPaintContent>>,
    events: Vec<egui::Event>,
    scale: f64,
}

struct TabPaintContent {
    container: ContainerId,
    content: TabBarContent,
    theme: Theme,
    action: Option<TabTarget>,
}

impl TabBarWidget {
    pub(crate) fn new(mut renderer: OverlayRenderer, container: ContainerId, scale: f64) -> Self {
        let paint = Arc::new(Mutex::new(TabPaintContent {
            container,
            content: TabBarContent {
                scale,
                surface_size: FractionalSize::new(0.0, 0.0),
                canvas_size: FractionalSize::new(0.0, 0.0),
                border: FractionalLength::ZERO,
                tabs: Vec::new(),
                active_index: 0,
                is_highlighted: false,
            },
            theme: renderer.theme(),
            action: None,
        }));
        renderer.set_callback({
            let paint = paint.clone();
            Arc::new(move |ui| paint.lock().unwrap().paint(ui))
        });
        Self {
            renderer,
            paint,
            events: Vec::new(),
            scale,
        }
    }

    pub(crate) fn set_content(&mut self, content: TabBarContent) {
        let scale = content.scale;
        self.scale = scale;
        let surface_size = Size::new(
            (content.surface_size.width().logical() * scale)
                .round()
                .max(1.0) as u32,
            (content.surface_size.height().logical() * scale)
                .round()
                .max(1.0) as u32,
        );
        let mut paint = self.paint.lock().unwrap();
        if paint.content != content {
            paint.content = content;
            #[cfg(target_os = "windows")]
            self.renderer.mark_dirty();
        }
        drop(paint);
        self.renderer.resize(scale as f32, surface_size);
    }

    pub(crate) fn set_input_geometry(&mut self, scale: f64, surface_size: Size<Physical>) {
        self.scale = scale;
        self.renderer.set_input_size(surface_size);
    }

    pub(crate) fn set_style(&mut self, theme: Flavor, font: &FontConfig) {
        self.renderer.set_theme(theme);
        self.renderer.set_font(font);
        self.paint.lock().unwrap().theme = self.renderer.theme();
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn scale(&self) -> f64 {
        self.scale
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn push_pointer_moved(&mut self, pos: egui::Pos2) {
        self.events.push(egui::Event::PointerMoved(pos));
    }

    pub(crate) fn push_pointer_button(&mut self, pos: egui::Pos2, pressed: bool) {
        self.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn render(&mut self) {
        self.process_events(Vec::new());
        self.renderer.present();
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn prepare_drawing(&mut self) -> crate::platform::windows::overlays::Renderer {
        self.paint.lock().unwrap().action = None;
        self.renderer.child().clone()
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn prepare_retirement(&mut self) -> crate::platform::windows::overlays::Renderer {
        self.events.clear();
        self.prepare_drawing()
    }

    pub(crate) fn process(&mut self) -> Option<TabTarget> {
        let events = std::mem::take(&mut self.events);
        self.process_events(events)
    }

    fn process_events(&mut self, events: Vec<egui::Event>) -> Option<TabTarget> {
        self.paint.lock().unwrap().action = None;
        self.renderer.process_callback(self.scale as f32, events);
        self.paint.lock().unwrap().action.take()
    }
}

impl TabPaintContent {
    fn paint(&mut self, ui: &mut egui::Ui) {
        if let Some(target) = self.paint_tab_bar(
            ui.ctx(),
            Dimension::new(
                FractionalCoordinate::ZERO,
                FractionalCoordinate::ZERO,
                self.content.canvas_size.width(),
                self.content.canvas_size.height(),
            ),
        ) {
            self.action.get_or_insert(target);
        }
    }

    /// `frame` is the tab bar's rect in window-local logical points.
    fn paint_tab_bar(
        &self,
        context: &egui::Context,
        frame: Dimension<Logical>,
    ) -> Option<TabTarget> {
        let origin = vec2(frame.x.logical() as f32, frame.y.logical() as f32);
        let mut clicked = None;
        egui::Area::new(egui::Id::new(("tab_bar", self.container)))
            .order(egui::Order::Foreground)
            .fixed_pos(origin.to_pos2())
            .constrain(false)
            .fade_in(false)
            .show(context, |ui| {
                // Remove this discard when egui Area sizing passes emit visible shapes.
                if ui.is_sizing_pass() {
                    context.request_discard("tab bar first frame");
                    return;
                }
                let rectangle = Rect::from_min_size(
                    origin.to_pos2(),
                    vec2(frame.width.logical() as f32, frame.height.logical() as f32),
                );
                ui.set_clip_rect(rectangle.intersect(context.content_rect()));
                clicked = self.paint_tab_bar_into_ui(ui, rectangle);
            });
        clicked
    }

    fn paint_tab_bar_into_ui(&self, ui: &mut egui::Ui, rectangle: Rect) -> Option<TabTarget> {
        let ox = rectangle.min.x;
        let oy = rectangle.min.y;
        let w = rectangle.width();
        let th = rectangle.height();
        let b = self.content.border.logical() as f32;
        let border_c = if self.content.is_highlighted {
            self.theme.focused_border
        } else {
            self.theme.unfocused_border
        };

        let bg = self.theme.tab_bar_bg;
        let active_bg = self.theme.active_tab_bg;
        let tab_cr = tab_bar_corner_radius(th);
        let tab_bar_cr = CornerRadius::same(cr_u8(tab_cr));

        ui.painter().rect_filled(rectangle, tab_bar_cr, bg);

        ui.painter()
            .rect_stroke(rectangle, tab_bar_cr, (b, border_c), StrokeKind::Inside);

        let tab_width = w / self.content.tabs.len() as f32;
        let mut clicked = None;
        let focused_c = self.theme.focused_border;

        for (i, tab) in self.content.tabs.iter().enumerate() {
            let tab_x = ox + i as f32 * tab_width;
            let tab_rect = Rect::from_min_size(pos2(tab_x, oy), vec2(tab_width, th));
            let is_active = i == self.content.active_index;

            if is_active {
                let active_cr = active_tab_corner_radius(i, self.content.tabs.len(), tab_cr);
                ui.painter().rect_filled(tab_rect, active_cr, active_bg);

                if self.content.is_highlighted {
                    ui.painter().rect_stroke(
                        tab_rect,
                        active_cr,
                        (b, focused_c),
                        StrokeKind::Inside,
                    );
                }
            }

            if i > 0 && !is_active && i != self.content.active_index + 1 {
                ui.painter().rect_filled(
                    Rect::from_min_size(pos2(tab_rect.min.x - b / 2.0, oy), vec2(b, th)),
                    CornerRadius::ZERO,
                    border_c,
                );
            }

            let response = ui.interact(
                tab_rect,
                egui::Id::new(("tab", self.container, tab.child)),
                Sense::click(),
            );
            if response.clicked() {
                clicked = Some(TabTarget {
                    container: self.container,
                    child: tab.child,
                });
            }
            let inner = tab_rect.shrink2(vec2(b * 2.0, 0.0));
            let mut tab_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(inner)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            tab_ui.add(
                egui::Label::new(
                    RichText::new(if tab.title.is_empty() {
                        "Untitled"
                    } else {
                        tab.title.as_str()
                    })
                    .color(self.theme.tab_text)
                    .text_style(TextStyle::Body),
                )
                .truncate()
                .halign(Align::Center),
            );
        }

        clicked
    }
}

fn effective_radius(r: f32, w: f32, h: f32) -> f32 {
    r.max(0.0).min(w / 2.0).min(h / 2.0)
}

fn cr_u8(r: f32) -> u8 {
    r.clamp(0.0, 255.0).round() as u8
}

fn tab_bar_corner_radius(tab_bar_height: f32) -> f32 {
    effective_radius(tab_bar_height * 0.25, tab_bar_height, tab_bar_height)
}

/// Keeps the active tab's outer corners matching the tab bar wherever the tab
/// sits on a tab-bar outer corner. Assumes the tab bar has all four outer
/// corners rounded with `tab_cr`, so this needs updating in lockstep with the
/// tab-bar outline.
fn active_tab_corner_radius(index: usize, tab_count: usize, tab_cr: f32) -> CornerRadius {
    let r = cr_u8(tab_cr);
    let is_first = index == 0;
    let is_last = index + 1 == tab_count;
    CornerRadius {
        nw: if is_first { r } else { 0 },
        sw: if is_first { r } else { 0 },
        ne: if is_last { r } else { 0 },
        se: if is_last { r } else { 0 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::keymap::{KeymapPublisher, KeymapView};
    use dome_core::{
        Dome, PixelRect, PlatformOperations, ReportedMonitor, WindowHandle, WindowMatcher,
        WindowMetadata,
    };
    use egui::epaint::{RectShape, Shape};
    use egui::{Color32, Event, FullOutput, Modifiers, PointerButton, RawInput};
    use futures::StreamExt;

    struct PaintInput {
        paint: TabPaintContent,
        frame: Rect,
        surface: Rect,
    }

    fn input_operations() -> PlatformOperations {
        PlatformOperations {
            read_file: Box::new(|path| {
                Box::pin(async move {
                    match path.as_str() {
                    "tab-painter.lua" => Ok("return { layout = 'partition_tree', ignore = {}, keymaps = {}, partition_tree = { automatic_tiling = false } }".to_owned()),
                    "unused-layout.lua" => Ok("return {}".to_owned()),
                    _ => panic!("unexpected painting input path {path}"),
                }
                })
            }),
            save_layout: Box::new(|_, _| {
                panic!("painting input construction does not save layouts")
            }),
            execute: Box::new(|_, _| {
                panic!("painting input construction does not execute commands")
            }),
            launch_completion: Box::new(|_, _| {
                panic!("painting input construction does not launch commands")
            }),
            set_log_level: Box::new(|_| {}),
            sync_login_item: Box::new(|_| {}),
            exit: Box::new(|| panic!("painting input construction does not exit")),
        }
    }

    #[derive(Clone, Debug)]
    struct InputTitle(String);

    impl std::fmt::Display for InputTitle {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            self.0.fmt(formatter)
        }
    }

    impl WindowMetadata for InputTitle {
        fn app_name(&self) -> Option<String> {
            None
        }
        fn title(&self) -> Option<&str> {
            Some(&self.0)
        }
        fn set_title(&mut self, title: String) {
            self.0 = title;
        }
        fn clone_box(&self) -> Box<dyn WindowMetadata> {
            Box::new(self.clone())
        }
        fn matches_window_matcher(&self, matcher: &WindowMatcher) -> bool {
            matcher.app.is_none()
                && matcher.bundle_id.is_none()
                && matcher.process.is_none()
                && matcher.class.is_none()
                && matcher.aumid.is_none()
                && matcher
                    .title
                    .as_deref()
                    .is_some_and(|pattern| dome_core::pattern_matches(pattern, &self.0))
        }
        fn to_window_matcher(&self) -> WindowMatcher {
            WindowMatcher {
                title: Some(self.0.clone()),
                ..WindowMatcher::default()
            }
        }
    }

    #[test]
    fn pressing_tab_selects_nothing_until_release() {
        let input = input();
        let context = egui::Context::default();
        paint(&context, &input, Vec::new());
        let position = pos2(162.0, 36.0);
        let (pressed, _) = paint(
            &context,
            &input,
            vec![
                Event::PointerMoved(position),
                primary_button(position, true),
            ],
        );
        assert_eq!(pressed, None);
        let (released, _) = paint(&context, &input, vec![primary_button(position, false)]);
        assert_eq!(
            released,
            Some(TabTarget {
                container: input.paint.container,
                child: input.paint.content.tabs[1].child
            })
        );
    }

    #[test]
    fn releasing_batched_primary_gesture_selects_child() {
        let input = input();
        let context = egui::Context::default();
        paint(&context, &input, Vec::new());
        let position = pos2(262.0, 36.0);
        let (selected, _) = paint(
            &context,
            &input,
            vec![
                Event::PointerMoved(position),
                primary_button(position, true),
                primary_button(position, false),
            ],
        );
        assert_eq!(
            selected,
            Some(TabTarget {
                container: input.paint.container,
                child: input.paint.content.tabs[2].child
            })
        );
    }

    #[test]
    fn clicking_equal_titles_returns_distinct_children() {
        let mut input = input();
        for tab in &mut input.paint.content.tabs {
            tab.title = "Same title".to_owned();
        }
        let mut selected_children = Vec::new();
        for (index, horizontal) in [62.0, 162.0, 262.0].into_iter().enumerate() {
            let context = egui::Context::default();
            paint(&context, &input, Vec::new());
            let position = pos2(horizontal, 36.0);
            let (selected, _) = paint(
                &context,
                &input,
                vec![
                    Event::PointerMoved(position),
                    primary_button(position, true),
                    primary_button(position, false),
                ],
            );
            let selected = selected.expect("each equal-title tab remains selectable");
            assert_eq!(
                selected,
                TabTarget {
                    container: input.paint.container,
                    child: input.paint.content.tabs[index].child
                }
            );
            selected_children.push(selected.child);
        }
        assert_ne!(selected_children[0], selected_children[1]);
        assert_ne!(selected_children[1], selected_children[2]);
        assert_ne!(selected_children[0], selected_children[2]);
    }

    #[test]
    fn painting_active_tabs_matches_outer_corners_and_keeps_inner_corners_square() {
        let mut input = input();
        for (index, left, corners) in [
            (
                0,
                12.0,
                CornerRadius {
                    nw: 10,
                    sw: 10,
                    ne: 0,
                    se: 0,
                },
            ),
            (1, 112.0, CornerRadius::ZERO),
            (
                2,
                212.0,
                CornerRadius {
                    nw: 0,
                    sw: 0,
                    ne: 10,
                    se: 10,
                },
            ),
        ] {
            input.paint.content.active_index = index;
            let (_, output) = paint(&egui::Context::default(), &input, Vec::new());
            let background = filled_rectangle(&output, input.paint.theme.tab_bar_bg);
            assert_eq!(background.rect, input.frame);
            assert_eq!(background.corner_radius, CornerRadius::same(10));
            let active = filled_rectangle(&output, input.paint.theme.active_tab_bg);
            assert_eq!(
                active.rect,
                Rect::from_min_size(pos2(left, 16.0), vec2(100.0, 40.0))
            );
            assert_eq!(active.corner_radius, corners);
        }
        input.paint.content.tabs.truncate(1);
        input.paint.content.active_index = 0;
        let (_, output) = paint(&egui::Context::default(), &input, Vec::new());
        let active = filled_rectangle(&output, input.paint.theme.active_tab_bg);
        assert_eq!(active.rect, input.frame);
        assert_eq!(active.corner_radius, CornerRadius::same(10));
    }

    #[test]
    fn painting_on_short_surface_clips_taller_canvas_without_compression() {
        let mut input = input();
        input.frame = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 40.0));
        input.surface = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 17.0));
        let (_, output) = paint(&egui::Context::default(), &input, Vec::new());
        let background = filled_rectangle(&output, input.paint.theme.tab_bar_bg);
        let active = filled_rectangle(&output, input.paint.theme.active_tab_bg);
        assert_eq!(background.rect, input.frame);
        assert_eq!(
            active.rect,
            Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 40.0))
        );
        assert_eq!(background.corner_radius, CornerRadius::same(10));
        let painted_rectangles = output
            .shapes
            .iter()
            .filter(|shape| matches!(&shape.shape, Shape::Rect(_)))
            .collect::<Vec<_>>();
        assert!(!painted_rectangles.is_empty());
        for rectangle in painted_rectangles {
            assert_eq!(rectangle.clip_rect, input.surface);
        }
    }

    #[test]
    fn highlighting_paints_focused_outlines_without_changing_tab_geometry() {
        let mut input = input();
        input.paint.content.is_highlighted = false;
        let (_, unfocused) = paint(&egui::Context::default(), &input, Vec::new());
        input.paint.content.is_highlighted = true;
        let (_, focused) = paint(&egui::Context::default(), &input, Vec::new());
        let unfocused_outline = outline(&unfocused, input.frame);
        assert_eq!(
            unfocused_outline.stroke.color,
            input.paint.theme.unfocused_border
        );
        assert_eq!(unfocused_outline.stroke.width, 2.0);
        let focused_outline = outline(&focused, input.frame);
        assert_eq!(
            focused_outline.stroke.color,
            input.paint.theme.focused_border
        );
        assert_eq!(focused_outline.stroke.width, 2.0);
        assert_eq!(
            focused_outline.corner_radius,
            unfocused_outline.corner_radius
        );
        let active = filled_rectangle(&focused, input.paint.theme.active_tab_bg);
        let previously_active = filled_rectangle(&unfocused, input.paint.theme.active_tab_bg);
        assert_eq!(active.rect, previously_active.rect);
        assert_eq!(active.corner_radius, previously_active.corner_radius);
        let active_outline = outline(&focused, active.rect);
        assert_eq!(
            active_outline.stroke.color,
            input.paint.theme.focused_border
        );
        assert_eq!(active_outline.stroke.width, 2.0);
        assert_eq!(active_outline.corner_radius, active.corner_radius);
        assert!(
            !rectangles(&unfocused)
                .any(|rectangle| rectangle.rect == active.rect && rectangle.stroke.width > 0.0)
        );
    }

    fn filled_rectangle(output: &FullOutput, fill: Color32) -> &RectShape {
        rectangles(output)
            .find(|rectangle| rectangle.fill == fill && rectangle.stroke.width == 0.0)
            .expect("requested tab fill is painted")
    }

    fn input() -> PaintInput {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let (container, tabs) = tokio::task::LocalSet::new().block_on(&runtime, async {
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                let (sender, _receiver) = std::sync::mpsc::channel();
                let (mut owner, handle) = Dome::<Logical>::new(
                    "tab-painter.lua".to_owned(),
                    "unused-layout.lua".to_owned(),
                    vec![ReportedMonitor {
                        handle: dome_core::MonitorHandle::new(1),
                        device_name: "painting-input".to_owned(),
                        bounds: PixelRect::new(0, 0, 900, 600).to_dimension(),
                        work_area: PixelRect::new(0, 0, 900, 600),
                        scale: Some(1.0),
                        cg_display_id: None,
                        gdi_device: None,
                    }],
                    dome_core::MonitorHandle::new(1),
                    input_operations(),
                    Box::new(KeymapPublisher::new(KeymapView::new(), sender)),
                )
                .await
                .unwrap();
                let mut updates = owner.subscribe();
                for (index, title) in ["First", "Second", "Third"].into_iter().enumerate() {
                    handle.insert_window(
                        WindowHandle::new((index + 1) as isize),
                        Box::new(InputTitle(title.to_owned())),
                        PixelRect::new(0, 0, 300, 200),
                        FractionalLength::ZERO,
                        false,
                    );
                }
                handle.set_focus(WindowHandle::new(1));
                handle.handle_action(dome_ipc::action::Action::Toggle {
                    target: dome_ipc::action::ToggleTarget::Layout,
                });
                let task = tokio::task::spawn_local(owner.run());
                let publication = loop {
                    let update = updates.next().await.unwrap();
                    if update
                        .state
                        .workspaces
                        .iter()
                        .flat_map(|workspace| &workspace.containers)
                        .any(|container| container.tabs.len() == 3)
                    {
                        break update;
                    }
                };
                let container = publication
                    .state
                    .workspaces
                    .iter()
                    .flat_map(|workspace| &workspace.containers)
                    .find(|container| container.tabs.len() == 3)
                    .expect("Core publishes the admitted windows in one container");
                let result = (container.id, container.tabs.clone());
                handle.request_stop();
                task.await.unwrap();
                result
            })
            .await
            .expect("painting input owner did not publish its windows")
        });
        PaintInput {
            paint: TabPaintContent {
                container,
                content: TabBarContent {
                    scale: 1.0,
                    surface_size: FractionalSize::new(400.0, 100.0),
                    canvas_size: FractionalSize::new(300.0, 40.0),
                    border: FractionalLength::new(2.0),
                    tabs,
                    active_index: 0,
                    is_highlighted: true,
                },
                theme: Theme {
                    unfocused_border: Color32::from_rgb(100, 110, 120),
                    ..Theme::from_flavor(Flavor::Mocha)
                },
                action: None,
            },
            frame: Rect::from_min_size(pos2(12.0, 16.0), vec2(300.0, 40.0)),
            surface: Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 100.0)),
        }
    }

    fn outline(output: &FullOutput, rect: Rect) -> &RectShape {
        rectangles(output)
            .find(|rectangle| rectangle.rect == rect && rectangle.stroke.width > 0.0)
            .expect("requested tab outline is painted")
    }

    fn paint(
        context: &egui::Context,
        input: &PaintInput,
        events: Vec<Event>,
    ) -> (Option<TabTarget>, FullOutput) {
        // Label text must not consume tab clicks.
        context.global_style_mut(|style| style.interaction.selectable_labels = false);
        let mut selected = None;
        let output = context.run_ui(
            RawInput {
                screen_rect: Some(input.surface),
                events,
                ..RawInput::default()
            },
            |user_interface| {
                selected = input.paint.paint_tab_bar(
                    user_interface.ctx(),
                    Dimension::new(
                        FractionalCoordinate::new(input.frame.min.x as f64),
                        FractionalCoordinate::new(input.frame.min.y as f64),
                        FractionalLength::new(input.frame.width() as f64),
                        FractionalLength::new(input.frame.height() as f64),
                    ),
                );
            },
        );
        (selected, output)
    }

    fn primary_button(position: egui::Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos: position,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn rectangles(output: &FullOutput) -> impl Iterator<Item = &RectShape> {
        output.shapes.iter().filter_map(|shape| match &shape.shape {
            Shape::Rect(rectangle) => Some(rectangle),
            _ => None,
        })
    }
}
