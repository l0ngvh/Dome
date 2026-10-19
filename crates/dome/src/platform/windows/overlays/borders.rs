use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use super::drawing::{RenderedWindow, Renderer, SharedRenderer};
use super::placements::BorderWindow;
use super::ui_window::WindowAttributes;
use crate::config::Appearance;
use crate::platform::windows::events::EventSender;
use crate::platform::windows::win32::{
    DisplayEvent, NativeWindowOrder, native_is_topmost, native_predecessor, window_handle,
};
use crate::theme::Theme;
use anyhow::Context;
use dome_core::{FractionalLength, Logical, Physical, PixelRect, WindowHandle};
use egui::{Color32, CornerRadius, Id, LayerId, Order, Rect, StrokeKind, pos2, vec2};

pub(super) struct BorderOverlay {
    renderer: Renderer,
    content: Arc<Mutex<BorderPaintContent>>,
    output: RenderedWindow,
    visible: bool,
    target: Option<BorderTarget>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct BorderTarget {
    pub(super) native: WindowHandle,
    pub(super) frame: PixelRect<Physical>,
    pub(super) scale: f64,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct BorderPaintContent {
    /// The border window's frame, which is `ring` cut to the border's clip area.
    frame: PixelRect<Physical>,
    /// The whole ring, which extends past `frame` where the clip area cuts it.
    ring: PixelRect<Physical>,
    scale: f64,
    thickness: FractionalLength<Logical>,
    corner_radius: FractionalLength<Logical>,
    color: Color32,
}

impl BorderPaintContent {
    pub(super) fn new(target: BorderTarget, window: &BorderWindow, theme: &Theme) -> Option<Self> {
        if !target.scale.is_finite() || target.scale <= 0.0 || target.frame.is_empty() {
            return None;
        }
        let pixels = (window.thickness.value() * target.scale).round();
        if !pixels.is_finite() || pixels <= 0.0 || pixels > i32::MAX as f64 {
            return None;
        }
        let pixels = pixels as i64;
        let left = i64::from(target.frame.x().value()) - pixels;
        let top = i64::from(target.frame.y().value()) - pixels;
        let width = i64::from(target.frame.width().value()) + 2 * pixels;
        let height = i64::from(target.frame.height().value()) + 2 * pixels;
        i32::try_from(left + width).ok()?;
        i32::try_from(top + height).ok()?;
        i32::try_from(width).ok()?;
        i32::try_from(height).ok()?;
        let ring = PixelRect::new(
            i32::try_from(left).ok()?,
            i32::try_from(top).ok()?,
            u32::try_from(width).ok()?,
            u32::try_from(height).ok()?,
        );
        let frame = match window.clip {
            Some(clip) => ring.clip(clip)?,
            None => ring,
        };
        Some(Self {
            frame,
            ring,
            scale: target.scale,
            thickness: FractionalLength::new(pixels as f64 / target.scale),
            corner_radius: window.corner_radius,
            color: theme.border_color(window.is_highlighted, window.urgent),
        })
    }

    fn paint(&self, context: &egui::Context) {
        let frame = self.frame.to_logical(self.scale);
        let ring = self.ring.to_logical(self.scale);
        let surface = Rect::from_min_size(
            pos2(0.0, 0.0),
            vec2(frame.width.logical() as f32, frame.height.logical() as f32),
        );
        let ring = Rect::from_min_size(
            pos2(
                (ring.x - frame.x).logical() as f32,
                (ring.y - frame.y).logical() as f32,
            ),
            vec2(ring.width.logical() as f32, ring.height.logical() as f32),
        );
        let radius = if self.corner_radius > FractionalLength::ZERO {
            (self.corner_radius + self.thickness).logical() as f32
        } else {
            0.0
        };
        let radius = radius.min(ring.width() / 2.0).min(ring.height() / 2.0);
        context
            .layer_painter(LayerId::new(Order::Middle, Id::new("border")))
            .with_clip_rect(surface)
            .rect_stroke(
                ring,
                CornerRadius::from(radius),
                (self.thickness.logical() as f32, self.color),
                StrokeKind::Inside,
            );
    }
}

impl BorderOverlay {
    pub(super) fn new(
        dpi_changes: EventSender<DisplayEvent>,
        drawing: &Rc<RefCell<SharedRenderer>>,
        appearance: &Appearance,
        content: BorderPaintContent,
    ) -> anyhow::Result<Self> {
        let frame = content.frame;
        let (mut renderer, drawing) =
            SharedRenderer::create_drawing(drawing, frame.size(), appearance)?;
        let content = Arc::new(Mutex::new(content));
        renderer.set_callback({
            let content = content.clone();
            Arc::new(move |ui| content.lock().unwrap().paint(ui.ctx()))
        });
        let output = RenderedWindow::new(
            drawing,
            &renderer,
            &WindowAttributes {
                position: frame.position(),
                size: frame.size(),
                click_through: true,
                focusable: false,
                redirection_bitmap: false,
                dpi_changes: Some(dpi_changes),
            },
            None,
        )?;
        Ok(Self {
            renderer,
            content,
            output,
            visible: false,
            target: None,
        })
    }

    pub(super) fn set_appearance(&mut self, appearance: &Appearance) {
        self.renderer.set_theme(appearance.theme);
        self.renderer.set_font(&appearance.font);
    }

    pub(super) fn update(
        &mut self,
        target: BorderTarget,
        content: BorderPaintContent,
    ) -> anyhow::Result<()> {
        let changed = *self.content.lock().unwrap() != content || self.target != Some(target);
        if changed || !self.visible {
            self.renderer.mark_dirty();
            self.output
                .window
                .set_frame_without_redraw(content.frame.position(), content.frame.size())?;
        }
        *self.content.lock().unwrap() = content;
        self.target = Some(target);
        self.renderer
            .resize(content.scale as f32, content.frame.size());
        Ok(())
    }

    pub(super) fn is_visible(&self) -> bool {
        self.visible
    }

    pub(super) fn hide(&mut self) {
        self.visible = false;
        self.output.window.set_visible(false);
    }

    pub(super) fn repair_order(&mut self, target: WindowHandle) -> anyhow::Result<()> {
        let target_topmost = native_is_topmost(target).context("Border target unavailable")?;
        let window = &self.output.window;
        let border_topmost =
            native_is_topmost(window_handle(window.hwnd())).context("Border window unavailable")?;
        if target_topmost && !border_topmost {
            window.set_z_order(NativeWindowOrder::Topmost)?;
        }
        if target_topmost != border_topmost || native_predecessor(window.hwnd()) != Some(target) {
            window.set_z_order(NativeWindowOrder::After(target))?;
            tracing::debug!(window_handle = %target, target_topmost, border_topmost, "Border order repaired");
        }
        Ok(())
    }

    pub(super) fn paint(&mut self) {
        let content = *self.content.lock().unwrap();
        self.output
            .paint(&self.renderer, content.scale as f32, content.frame.size());
    }

    pub(super) fn show(&mut self) {
        self.visible = true;
        self.output.window.set_visible(true);
    }
}

impl Drop for BorderOverlay {
    fn drop(&mut self) {
        self.renderer.retire();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paint_reported_target_full_outward_ring_at_target_scale() {
        let theme = Theme::from_flavor(crate::theme::Flavor::Mocha);
        for (highlighted, urgent) in [(true, false), (false, true), (true, true), (false, false)] {
            for radius in [0.0, 8.0] {
                let target = BorderTarget {
                    native: WindowHandle::new(1),
                    frame: PixelRect::new(-27, -12, 144, 84),
                    scale: 1.5,
                };
                let content = BorderPaintContent::new(
                    target,
                    &BorderWindow {
                        id: target.native,
                        is_highlighted: highlighted,
                        urgent,
                        thickness: FractionalLength::new(2.0),
                        corner_radius: FractionalLength::new(radius),
                        clip: None,
                    },
                    &theme,
                )
                .unwrap();
                assert_eq!(content.frame, PixelRect::new(-30, -15, 150, 90));
                let context = egui::Context::default();
                let output = context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 100.0))),
                        ..Default::default()
                    },
                    |ui| content.paint(ui.ctx()),
                );
                let rectangles: Vec<_> = output
                    .shapes
                    .into_iter()
                    .filter_map(|shape| match shape.shape {
                        egui::Shape::Rect(rectangle) => Some((shape.clip_rect, rectangle)),
                        _ => None,
                    })
                    .collect();
                assert_eq!(rectangles.len(), 1);
                let (clip, rectangle) = &rectangles[0];
                assert_eq!(
                    *clip,
                    Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 60.0))
                );
                assert_eq!(rectangle.rect, *clip);
                assert_eq!(rectangle.stroke.width, 2.0);
                assert_eq!(
                    rectangle.stroke.color,
                    if urgent {
                        theme.border_color(false, true)
                    } else if highlighted {
                        theme.focused_border
                    } else {
                        theme.unfocused_border
                    }
                );
                assert_eq!(rectangle.stroke_kind, StrokeKind::Inside);
                assert_eq!(
                    rectangle.corner_radius,
                    CornerRadius::same(if radius == 0.0 { 0 } else { 10 })
                );
            }
        }
    }

    #[test]
    fn clipped_ring_keeps_full_shape_and_drops_parts_outside_the_clip_area() {
        let theme = Theme::from_flavor(crate::theme::Flavor::Mocha);
        let target = BorderTarget {
            native: WindowHandle::new(1),
            frame: PixelRect::new(0, -10, 100, 60),
            scale: 1.0,
        };
        let window = |clip| BorderWindow {
            id: target.native,
            is_highlighted: false,
            urgent: false,
            thickness: FractionalLength::new(2.0),
            corner_radius: FractionalLength::ZERO,
            clip: Some(clip),
        };
        let content =
            BorderPaintContent::new(target, &window(PixelRect::new(0, 0, 200, 100)), &theme)
                .unwrap();
        assert_eq!(content.frame, PixelRect::new(0, 0, 102, 52));
        let output = egui::Context::default().run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 100.0))),
                ..Default::default()
            },
            |ui| content.paint(ui.ctx()),
        );
        let rectangles: Vec<_> = output
            .shapes
            .into_iter()
            .filter_map(|shape| match shape.shape {
                egui::Shape::Rect(rectangle) => Some((shape.clip_rect, rectangle.rect)),
                _ => None,
            })
            .collect();
        assert_eq!(
            rectangles,
            vec![(
                Rect::from_min_size(pos2(0.0, 0.0), vec2(102.0, 52.0)),
                Rect::from_min_size(pos2(-2.0, -12.0), vec2(104.0, 64.0)),
            )]
        );
        assert!(
            BorderPaintContent::new(target, &window(PixelRect::new(0, 100, 200, 100)), &theme)
                .is_none()
        );
    }
}
