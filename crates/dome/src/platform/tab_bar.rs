use std::sync::{Arc, Mutex};

use crate::theme::Theme;
use dome_core::{
    Child, ContainerId, Dimension, FractionalCoordinate, FractionalLength, FractionalSize, Logical,
    TabEntry,
};
use egui::{Align, CornerRadius, Layout, Rect, RichText, Sense, StrokeKind, TextStyle, pos2, vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct TabTarget {
    pub(super) container: ContainerId,
    pub(super) child: Child,
}

/// The canvas can be taller than the surface, which clips rather than squashes it.
#[derive(Clone, PartialEq)]
pub(super) struct TabBarContent {
    pub(super) scale: f64,
    pub(super) surface_size: FractionalSize<Logical>,
    pub(super) canvas_size: FractionalSize<Logical>,
    pub(super) border: FractionalLength<Logical>,
    pub(super) tabs: Vec<TabEntry>,
    pub(super) active_index: usize,
    pub(super) is_highlighted: bool,
}

pub(in crate::platform) struct TabPaintContent {
    container: ContainerId,
    content: TabBarContent,
    theme: Theme,
    action: Option<TabTarget>,
}

impl TabPaintContent {
    pub(in crate::platform) fn new(container: ContainerId, theme: Theme, scale: f64) -> Self {
        Self {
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
            theme,
            action: None,
        }
    }

    pub(in crate::platform) fn replace_content(&mut self, content: TabBarContent) -> bool {
        if self.content == content {
            return false;
        }
        self.content = content;
        true
    }

    pub(in crate::platform) fn replace_style(&mut self, theme: Theme) {
        self.theme = theme;
    }

    pub(in crate::platform) fn take_action(&mut self) -> Option<TabTarget> {
        self.action.take()
    }

    pub(in crate::platform) fn clear_action(&mut self) {
        self.action = None;
    }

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

pub(in crate::platform) fn tab_paint_callback(
    content: TabPaintContent,
) -> (
    Arc<Mutex<TabPaintContent>>,
    Arc<egui::DeferredViewportUiCallback>,
) {
    let content = Arc::new(Mutex::new(content));
    let callback = {
        let content = Arc::clone(&content);
        Arc::new(move |user_interface: &mut egui::Ui| {
            content.lock().unwrap().paint(user_interface);
        }) as Arc<egui::DeferredViewportUiCallback>
    };
    (content, callback)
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
pub(in crate::platform) fn test_tab_input<U: dome_core::UnitKind>() -> (
    dome_core::test_harness::TestCore<U>,
    ContainerId,
    TabBarContent,
) {
    use dome_core::test_harness::{TestCore, TestEffects};
    use dome_core::{PixelRect, ReportedMonitor, WindowHandle, WindowMatcher, WindowMetadata};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone, Debug)]
    struct InputWindow;

    impl std::fmt::Display for InputWindow {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("Same title")
        }
    }

    impl WindowMetadata for InputWindow {
        fn app_name(&self) -> Option<String> {
            None
        }
        fn title(&self) -> Option<&str> {
            Some("Same title")
        }
        fn set_title(&mut self, _title: String) {}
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
                    .is_some_and(|pattern| dome_core::pattern_matches(pattern, "Same title"))
        }
        fn to_window_matcher(&self) -> WindowMatcher {
            WindowMatcher {
                title: Some("Same title".to_owned()),
                ..WindowMatcher::default()
            }
        }
    }

    let monitor = dome_core::MonitorHandle::new(1);
    let effects = Rc::new(RefCell::new(TestEffects::default()));
    effects.borrow_mut().files.insert(
        "tab-input.lua".to_owned(),
        "return { layout = 'partition_tree', ignore = {}, keymaps = {}, partition_tree = { automatic_tiling = false } }".to_owned(),
    );
    let mut core = futures::executor::block_on(TestCore::<U>::new(
        "tab-input.lua".to_owned(),
        "unused-layout.lua".to_owned(),
        vec![ReportedMonitor {
            handle: monitor,
            device_name: "tab-input".to_owned(),
            bounds: PixelRect::<U>::new(0, 0, 900, 600).to_dimension(),
            work_area: PixelRect::<U>::new(0, 0, 900, 600),
            scale: Some(1.0),
            cg_display_id: None,
            gdi_device: None,
        }],
        monitor,
        effects,
    ))
    .unwrap();
    let handle = core.handle();
    let now = tokio::time::Instant::now();
    core.step(now);
    for raw in 1..=3 {
        handle.insert_window(
            WindowHandle::new(raw),
            Box::new(InputWindow),
            PixelRect::new(0, 0, 300, 200),
            false,
        );
    }
    handle.handle_action(dome_ipc::action::Action::Toggle {
        target: dome_ipc::action::ToggleTarget::Layout,
    });
    let publication = core.step(now);
    let container = publication
        .state
        .monitors
        .iter()
        .flat_map(|monitor| match &monitor.layout {
            dome_core::MonitorLayout::Tiled {
                tabbed_containers, ..
            } => tabbed_containers.as_slice(),
            dome_core::MonitorLayout::Fullscreen { .. } => &[],
        })
        .find(|container| container.tabs.len() == 3)
        .expect("Core publishes three equal-title tabs");
    let content = TabBarContent {
        scale: 1.0,
        surface_size: FractionalSize::new(300.0, 40.0),
        canvas_size: FractionalSize::new(300.0, 40.0),
        border: FractionalLength::new(2.0),
        tabs: container.tabs.clone(),
        active_index: container.active_tab_index,
        is_highlighted: true,
    };
    (core, container.id, content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Flavor;
    use dome_core::test_harness::{TestCore, TestEffects};
    use dome_core::{PixelRect, ReportedMonitor, WindowHandle, WindowMatcher, WindowMetadata};
    use egui::epaint::{RectShape, Shape};
    use egui::{Color32, Event, FullOutput, Modifiers, PointerButton, RawInput};
    use std::cell::RefCell;
    use std::rc::Rc;

    struct PaintInput {
        paint: TabPaintContent,
        frame: Rect,
        surface: Rect,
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
    fn callback_keeps_shared_paint_state_alive_until_it_is_dropped() {
        let (paint, callback) = tab_paint_callback(TabPaintContent::new(
            input().paint.container,
            Theme::from_flavor(Flavor::Mocha),
            1.0,
        ));
        let weak = Arc::downgrade(&paint);
        drop(paint);
        assert!(weak.upgrade().is_some());
        drop(callback);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn content_and_action_state_replace_clear_and_take_explicitly() {
        let mut input = input();
        let content = input.paint.content.clone();
        assert!(!input.paint.replace_content(content.clone()));
        let mut changed = content;
        changed.is_highlighted = !changed.is_highlighted;
        assert!(input.paint.replace_content(changed));

        let target = TabTarget {
            container: input.paint.container,
            child: input.paint.content.tabs[0].child,
        };
        input.paint.action = Some(target);
        input.paint.clear_action();
        assert_eq!(input.paint.take_action(), None);
        input.paint.action = Some(target);
        assert_eq!(input.paint.take_action(), Some(target));
        assert_eq!(input.paint.take_action(), None);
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
        let (container, tabs) = {
            let effects = Rc::new(RefCell::new(TestEffects::default()));
            effects.borrow_mut().files.insert(
                "tab-painter.lua".to_owned(),
                "return { layout = 'partition_tree', ignore = {}, keymaps = {}, partition_tree = { automatic_tiling = false } }".to_owned(),
            );
            effects
                .borrow_mut()
                .files
                .insert("unused-layout.lua".to_owned(), "return {}".to_owned());
            let mut core = futures::executor::block_on(TestCore::<Logical>::new(
                "tab-painter.lua".to_owned(),
                "unused-layout.lua".to_owned(),
                vec![ReportedMonitor {
                    handle: dome_core::MonitorHandle::new(1),
                    device_name: "painting-input".to_owned(),
                    bounds: PixelRect::<Logical>::new(0, 0, 900, 600).to_dimension(),
                    work_area: PixelRect::<Logical>::new(0, 0, 900, 600),
                    scale: Some(1.0),
                    cg_display_id: None,
                    gdi_device: None,
                }],
                dome_core::MonitorHandle::new(1),
                effects,
            ))
            .unwrap();
            let handle = core.handle();
            let now = tokio::time::Instant::now();
            core.step(now);
            for (index, title) in ["First", "Second", "Third"].into_iter().enumerate() {
                handle.insert_window(
                    WindowHandle::new((index + 1) as isize),
                    Box::new(InputTitle(title.to_owned())),
                    PixelRect::new(0, 0, 300, 200),
                    false,
                );
            }
            handle.set_focus(WindowHandle::new(1));
            handle.handle_action(dome_ipc::action::Action::Toggle {
                target: dome_ipc::action::ToggleTarget::Layout,
            });
            let publication = core.step(now);
            let container = publication
                .state
                .monitors
                .iter()
                .flat_map(|monitor| match &monitor.layout {
                    dome_core::MonitorLayout::Tiled {
                        tabbed_containers, ..
                    } => tabbed_containers.as_slice(),
                    dome_core::MonitorLayout::Fullscreen { .. } => &[],
                })
                .find(|container| container.tabs.len() == 3)
                .expect("Core publishes the admitted windows in one container");
            let result = (container.id, container.tabs.clone());
            core.stop(now);
            result
        };
        let mut theme = Theme::from_flavor(Flavor::Mocha);
        theme.unfocused_border = Color32::from_rgb(100, 110, 120);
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
                theme,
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
