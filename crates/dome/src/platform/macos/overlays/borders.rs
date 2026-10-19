use std::collections::{HashMap, HashSet};

use super::drawing::{WgpuContext, create_drawing};
use super::placements::{
    BorderDisplayPlacement, BorderWindow, TilingOverlayPlacement, frame_attrs, physical_size,
};
use super::ui_window::{Window, WindowAttributes, WindowLevel};
use crate::config::Appearance;
use crate::platform::macos::window_server::{OrderedWindowSample, SampledWindow};
use crate::platform::overlay_renderer::OverlayRenderer;
use crate::theme::Theme;
use dome_core::{
    Dimension, FractionalCoordinate, FractionalLength, Logical, MonitorHandle, WindowHandle,
};
use egui::{Id, LayerId, Order, Rect, StrokeKind, pos2};

pub(super) struct BorderOverlay {
    renderer: OverlayRenderer,
    pub(super) window: Window,
}

pub(super) struct TilingOverlay {
    window: Window,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ClippedBorder {
    outer: Dimension<Logical>,
    clips: Vec<Dimension<Logical>>,
    radius: f64,
    thickness: f64,
    highlighted: bool,
    urgent: bool,
}

impl BorderOverlay {
    pub(super) fn new(
        gpu: &WgpuContext,
        appearance: &Appearance,
        display: &BorderDisplayPlacement,
    ) -> Self {
        let frame = display.cocoa_frame;
        let (renderer, surface) = create_drawing(
            gpu,
            display.scale,
            physical_size(frame.size.width, frame.size.height, display.scale),
            appearance,
        );
        let (position, size) = frame_attrs(frame);
        let window = Window::new(
            &WindowAttributes {
                position,
                size,
                click_through: true,
                focusable: false,
            },
            None,
        );
        window.set_level(WindowLevel::Border);
        surface.attach(&window);
        Self { renderer, window }
    }

    pub(super) fn update(
        &mut self,
        display: &BorderDisplayPlacement,
        borders: &[ClippedBorder],
        appearance: &Appearance,
    ) {
        self.window.set_fractional_frame(display.cocoa_frame);
        self.renderer.resize(
            display.scale as f32,
            physical_size(
                display.bounds.width.value(),
                display.bounds.height.value(),
                display.scale,
            ),
        );
        self.renderer.set_theme(appearance.theme);
        let theme = self.renderer.theme();
        self.renderer.process(display.scale as f32, |ui| {
            paint_borders(ui.ctx(), display, borders, &theme)
        });
    }

    pub(super) fn paint(&mut self) {
        self.renderer.present();
    }

    pub(super) fn hide(&self) {
        self.window.set_visible(false);
    }
}

impl TilingOverlay {
    pub(super) fn new(placement: &TilingOverlayPlacement) -> Self {
        let (position, size) = frame_attrs(placement.cocoa_frame);
        let window = Window::new(
            &WindowAttributes {
                position,
                size,
                click_through: true,
                focusable: true,
            },
            None,
        );
        window.set_level(WindowLevel::FocusAnchor);
        window.set_visible(true);
        Self { window }
    }

    pub(super) fn update(&mut self, placement: &TilingOverlayPlacement) {
        let (position, size) = frame_attrs(placement.cocoa_frame);
        self.window.set_frame(position, size);
    }

    pub(super) fn focus(&self) {
        crate::platform::macos::accessibility::activate_self();
        self.window.focus();
    }
}

pub(super) fn compose_borders(
    sample: &OrderedWindowSample,
    targets: &HashMap<WindowHandle, BorderWindow>,
    excluded: &HashSet<WindowHandle>,
    displays: &HashMap<MonitorHandle, BorderDisplayPlacement>,
) -> HashMap<MonitorHandle, Vec<ClippedBorder>> {
    let mut output: HashMap<_, Vec<_>> = HashMap::new();
    let mut occluders = Vec::new();
    for SampledWindow {
        window,
        frame,
        level,
    } in &sample.front_to_back
    {
        if excluded.contains(window) {
            continue;
        }
        if let Some(target) = targets.get(window) {
            if let Some((outer, radius)) = target.shape(*frame) {
                let thickness = target.thickness.value();
                let outer = edges(outer);
                for (id, display) in displays {
                    if !display.scale.is_finite() || display.scale <= 0.0 {
                        continue;
                    }
                    let size = physical_size(
                        display.bounds.width.value(),
                        display.bounds.height.value(),
                        display.scale,
                    );
                    let surface = [
                        0.0,
                        0.0,
                        size.width().value() as f64,
                        size.height().value() as f64,
                    ];
                    let Some(clip) = intersection(pixel_coverage(outer, display), surface) else {
                        continue;
                    };
                    let mut clips = vec![clip];
                    for occluder in &occluders {
                        let cover = pixel_coverage(*occluder, display);
                        clips = clips
                            .into_iter()
                            .flat_map(|clip| subtract(clip, cover))
                            .collect();
                    }
                    if !clips.is_empty() {
                        output.entry(*id).or_default().push(ClippedBorder {
                            outer: dimension(outer),
                            clips: clips
                                .into_iter()
                                .map(|clip| {
                                    dimension([
                                        clip[0] / display.scale + display.bounds.x.value(),
                                        clip[1] / display.scale + display.bounds.y.value(),
                                        clip[2] / display.scale + display.bounds.x.value(),
                                        clip[3] / display.scale + display.bounds.y.value(),
                                    ])
                                })
                                .collect(),
                            radius,
                            thickness,
                            highlighted: target.is_highlighted,
                            urgent: target.urgent,
                        });
                    }
                }
            }
        }
        let frame = edges(*frame);
        // macOS composites higher-level windows above the border surface, including transparency.
        if (*level as isize) <= WindowLevel::Border.to_ns()
            && frame[2] > frame[0]
            && frame[3] > frame[1]
        {
            occluders.push(frame);
        }
    }
    for borders in output.values_mut() {
        borders.reverse();
    }
    output
}

fn paint_borders(
    context: &egui::Context,
    display: &BorderDisplayPlacement,
    borders: &[ClippedBorder],
    theme: &Theme,
) {
    let painter = context.layer_painter(LayerId::new(Order::Middle, Id::new("managed-borders")));
    let local = |frame| {
        let [left, top, right, bottom] = edges(frame);
        Rect::from_min_max(
            pos2(
                (left - display.bounds.x.value()) as f32,
                (top - display.bounds.y.value()) as f32,
            ),
            pos2(
                (right - display.bounds.x.value()) as f32,
                (bottom - display.bounds.y.value()) as f32,
            ),
        )
    };
    for border in borders {
        let color = theme.border_color(border.highlighted, border.urgent);
        for clip in &border.clips {
            painter.with_clip_rect(local(*clip)).rect_stroke(
                local(border.outer),
                border.radius as f32,
                (border.thickness as f32, color),
                StrokeKind::Inside,
            );
        }
    }
}

fn edges(frame: Dimension<Logical>) -> [f64; 4] {
    [
        frame.x.value(),
        frame.y.value(),
        frame.x.value() + frame.width.value(),
        frame.y.value() + frame.height.value(),
    ]
}

fn dimension([left, top, right, bottom]: [f64; 4]) -> Dimension<Logical> {
    Dimension::new(
        FractionalCoordinate::new(left),
        FractionalCoordinate::new(top),
        FractionalLength::new(right - left),
        FractionalLength::new(bottom - top),
    )
}

fn pixel_coverage(
    [left, top, right, bottom]: [f64; 4],
    display: &BorderDisplayPlacement,
) -> [f64; 4] {
    [
        ((left - display.bounds.x.value()) * display.scale).floor(),
        ((top - display.bounds.y.value()) * display.scale).floor(),
        ((right - display.bounds.x.value()) * display.scale).ceil(),
        ((bottom - display.bounds.y.value()) * display.scale).ceil(),
    ]
}

fn intersection(first: [f64; 4], second: [f64; 4]) -> Option<[f64; 4]> {
    let result = [
        first[0].max(second[0]),
        first[1].max(second[1]),
        first[2].min(second[2]),
        first[3].min(second[3]),
    ];
    (result[2] > result[0] && result[3] > result[1]).then_some(result)
}

fn subtract(piece: [f64; 4], cover: [f64; 4]) -> Vec<[f64; 4]> {
    let Some(overlap) = intersection(piece, cover) else {
        return vec![piece];
    };
    [
        [piece[0], piece[1], piece[2], overlap[1]],
        [piece[0], overlap[3], piece[2], piece[3]],
        [piece[0], overlap[1], overlap[0], overlap[3]],
        [overlap[2], overlap[1], piece[2], overlap[3]],
    ]
    .into_iter()
    .filter(|rect| rect[2] > rect[0] && rect[3] > rect[1])
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dome_core::WindowHandle;
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    #[test]
    fn composed_border_paints_urgency_until_the_flag_clears() {
        let monitor = MonitorHandle::new(1);
        let window = WindowHandle::new(10);
        let display = BorderDisplayPlacement {
            bounds: dimension([0.0, 0.0, 100.0, 80.0]),
            cocoa_frame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(100.0, 80.0)),
            scale: 1.0,
        };
        let displays = HashMap::from([(monitor, display)]);
        let sample = OrderedWindowSample {
            front_to_back: vec![SampledWindow {
                window,
                frame: dimension([10.0, 10.0, 90.0, 70.0]),
                level: 0,
            }],
        };
        let theme = Theme::from_flavor(crate::theme::Flavor::Mocha);
        for (highlighted, urgent, expected) in [
            (false, false, theme.unfocused_border),
            (false, true, theme.urgent_border),
            (true, true, theme.urgent_border),
            (true, false, theme.focused_border),
        ] {
            let targets = HashMap::from([(
                window,
                BorderWindow {
                    id: window,
                    is_highlighted: highlighted,
                    urgent,
                    thickness: FractionalLength::new(3.0),
                    corner_radius: FractionalLength::ZERO,
                },
            )]);
            let composed = compose_borders(&sample, &targets, &HashSet::new(), &displays);
            let context = egui::Context::default();
            let output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 80.0))),
                    ..Default::default()
                },
                |ui| paint_borders(ui.ctx(), &displays[&monitor], &composed[&monitor], &theme),
            );
            let colors: Vec<_> = output
                .shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    egui::Shape::Rect(rectangle) => Some(rectangle.stroke.color),
                    _ => None,
                })
                .collect();
            assert_eq!(colors, [expected]);
        }
    }

    #[test]
    fn compose_and_paint_spanning_ring_respects_window_levels_at_each_display_scale() {
        let first = MonitorHandle::new(1);
        let second = MonitorHandle::new(2);
        let display = |left, scale| BorderDisplayPlacement {
            bounds: dimension([left, 0.0, left + 100.0, 80.0]),
            cocoa_frame: NSRect::new(NSPoint::new(left, 0.0), NSSize::new(100.0, 80.0)),
            scale,
        };
        let displays = HashMap::from([(first, display(0.0, 1.5)), (second, display(100.0, 2.0))]);
        let target = WindowHandle::new(10);
        let overlay = WindowHandle::new(11);
        let occluder = WindowHandle::new(12);
        let dock = WindowHandle::new(13);
        let border_level = WindowLevel::Border.to_ns() as i32;
        let frame = dimension([95.25, 10.5, 110.75, 40.25]);
        let cover = [99.2, 0.0, 101.4, 60.0];
        let mut sample = OrderedWindowSample {
            front_to_back: vec![
                SampledWindow {
                    window: dock,
                    frame: dimension([0.0, 0.0, 200.0, 80.0]),
                    level: 20,
                },
                SampledWindow {
                    window: overlay,
                    frame: dimension([0.0, 0.0, 200.0, 80.0]),
                    level: border_level,
                },
                SampledWindow {
                    window: occluder,
                    frame: dimension(cover),
                    level: 0,
                },
                SampledWindow {
                    window: target,
                    frame,
                    level: 0,
                },
            ],
        };
        let targets = HashMap::from([(
            target,
            BorderWindow {
                id: WindowHandle::new(10),
                is_highlighted: true,
                urgent: false,
                thickness: FractionalLength::new(3.25),
                corner_radius: FractionalLength::new(7.0),
            },
        )]);
        let composed = compose_borders(&sample, &targets, &HashSet::from([overlay]), &displays);
        assert_eq!(composed.len(), 2);
        let theme = Theme::from_flavor(crate::theme::Flavor::Mocha);
        let expected_scissors = HashMap::from([
            (first, [138.0, 10.0, 148.0, 66.0]),
            (second, [3.0, 14.0, 28.0, 87.0]),
        ]);
        for (id, display) in &displays {
            let borders = &composed[id];
            assert_eq!(borders.len(), 1);
            assert_eq!(edges(borders[0].outer), [92.0, 7.25, 114.0, 43.5]);
            assert_eq!(borders[0].radius, 10.25);
            let context = egui::Context::default();
            let output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 80.0))),
                    ..Default::default()
                },
                |ui| paint_borders(ui.ctx(), display, borders, &theme),
            );
            let shapes: Vec<_> = output
                .shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    egui::Shape::Rect(rectangle) => Some((shape.clip_rect, rectangle)),
                    _ => None,
                })
                .collect();
            assert_eq!(shapes.len(), 1);
            for (clip, rectangle) in shapes {
                assert_eq!(
                    rectangle.rect.min.x,
                    (92.0 - display.bounds.x.value()) as f32
                );
                assert_eq!(
                    rectangle.rect.max.x,
                    (114.0 - display.bounds.x.value()) as f32
                );
                assert_eq!(rectangle.corner_radius, egui::CornerRadius::same(10));
                assert_eq!(rectangle.stroke.color, theme.focused_border);
                assert_eq!(rectangle.stroke.width, 3.25);
                let scissor = [
                    (clip.min.x as f64 * display.scale).round(),
                    (clip.min.y as f64 * display.scale).round(),
                    (clip.max.x as f64 * display.scale).round(),
                    (clip.max.y as f64 * display.scale).round(),
                ];
                assert_eq!(scissor, expected_scissors[id]);
            }
        }
        assert!(compose_borders(&sample, &targets, &HashSet::new(), &displays).is_empty());
        sample.front_to_back[0].level = 3;
        assert_eq!(
            compose_borders(&sample, &targets, &HashSet::from([overlay]), &displays),
            composed,
        );
        sample.front_to_back[0].level = 0;
        assert!(
            compose_borders(&sample, &targets, &HashSet::from([overlay]), &displays).is_empty()
        );
        sample.front_to_back[0].level = border_level + 1;
        assert_eq!(
            compose_borders(&sample, &targets, &HashSet::from([overlay]), &displays),
            composed,
        );
        sample.front_to_back[0].level = border_level;
        assert!(
            compose_borders(&sample, &targets, &HashSet::from([overlay]), &displays).is_empty()
        );
        sample.front_to_back.remove(0);
        assert_eq!(
            compose_borders(&sample, &targets, &HashSet::from([overlay]), &displays),
            composed,
        );
        let different_handle = HashMap::from([(WindowHandle::new(99), targets[&target])]);
        assert!(
            compose_borders(
                &sample,
                &different_handle,
                &HashSet::from([overlay]),
                &displays
            )
            .is_empty()
        );
    }
}
