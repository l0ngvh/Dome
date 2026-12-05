use super::capture::{CaptureHandle, CaptureSettings, CaptureStream, FrameTarget};
use super::placements::{MirrorPlacement, frame_attrs};
use super::ui_window::Window;
use super::ui_window::WindowAttributes;
use super::window_input::WindowInput;
use crate::theme::Theme;
use dome_core::{Dimension, FractionalCoordinate, FractionalLength, WindowHandle};
use egui::Color32;
use objc2::rc::Retained;
use objc2_app_kit::NSColor;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_io_surface::IOSurface;
use objc2_quartz_core::{CACornerMask, CALayer, CATransaction, kCAGravityResize};

/// A captured window image with an optional border owned by the same native window.
pub(super) struct MirrorOverlay {
    capture: CaptureStream,
    window: Window,
    root: Retained<CALayer>,
    layer: Retained<CALayer>,
    pending_surface: Option<Retained<IOSurface>>,
}

impl MirrorOverlay {
    pub(super) fn new(
        window_id: WindowHandle,
        show: &MirrorPlacement,
        theme: &Theme,
        captures: &CaptureHandle,
        core_handle: dome_core::CoreHandle<dome_core::Logical>,
    ) -> Self {
        let geometry = MirrorGeometry::new(show, theme);
        let (position, size) = frame_attrs(geometry.window_frame);
        let window = Window::new(
            &WindowAttributes {
                position,
                size,
                click_through: false,
                focusable: false,
            },
            Some(WindowInput::Mirror(window_id, core_handle)),
        );
        let root = CALayer::layer();
        let layer = CALayer::layer();
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        unsafe { layer.setContentsGravity(kCAGravityResize) };
        root.addSublayer(&layer);
        window.set_content_layer(&root);
        window.set_fractional_frame(geometry.window_frame);
        geometry.apply_layers(&root, &layer, show.scale);
        CATransaction::commit();
        window.set_level(show.level);
        window.set_visible(true);
        let capture = captures.start_stream(window_id, show.capture_settings());
        Self {
            capture,
            window,
            root,
            layer,
            pending_surface: None,
        }
    }

    pub(super) fn request_recovery(&self) {
        self.capture.request_recovery();
    }

    pub(super) fn receive(&mut self, target: &FrameTarget, surface: Retained<IOSurface>) {
        self.capture
            .deliver(target, |_| self.pending_surface = Some(surface));
    }

    pub(super) fn present(&mut self) {
        if let Some(surface) = self.pending_surface.take() {
            self.set_contents(&surface);
        }
    }

    pub(super) fn update(&mut self, show: &MirrorPlacement, theme: &Theme) {
        let geometry = MirrorGeometry::new(show, theme);
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        self.window.set_fractional_frame(geometry.window_frame);
        geometry.apply_layers(&self.root, &self.layer, show.scale);
        CATransaction::commit();
        self.window.set_level(show.level);
        self.window.set_visible(true);
        self.capture.on_frame(show.capture_settings());
    }

    fn set_contents(&self, surface: &IOSurface) {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        unsafe { self.layer.setContents(Some(surface)) };
        CATransaction::commit();
    }
}

struct MirrorGeometry {
    window_frame: NSRect,
    content_frame: NSRect,
    thickness: f64,
    radius: f64,
    rounded_corners: CACornerMask,
    color: Color32,
}

impl MirrorGeometry {
    fn new(show: &MirrorPlacement, theme: &Theme) -> Self {
        let frame = show.cocoa_frame;
        let shape = show.border.and_then(|border| {
            border.shape(Dimension::new(
                FractionalCoordinate::new(frame.origin.x),
                FractionalCoordinate::new(frame.origin.y),
                FractionalLength::new(frame.size.width),
                FractionalLength::new(frame.size.height),
            ))
        });
        let (window_frame, thickness, radius) = match (shape, show.border) {
            (Some((outer, radius)), Some(border)) => (
                NSRect::new(
                    NSPoint::new(outer.x.value(), outer.y.value()),
                    NSSize::new(outer.width.value(), outer.height.value()),
                ),
                border.thickness.value(),
                radius,
            ),
            _ => (frame, 0.0, 0.0),
        };
        let color = match show.border {
            Some(border) => theme.border_color(border.is_highlighted, border.urgent),
            None => Color32::TRANSPARENT,
        };
        // The hosting view is flipped, so min-Y is the upper edge. Each edge cropped from the
        // source loses the rounded corners on that edge.
        let mut rounded_corners = CACornerMask::all();
        if show.source.x.value() > 0.0 {
            rounded_corners
                .remove(CACornerMask::LayerMinXMinYCorner | CACornerMask::LayerMinXMaxYCorner);
        }
        if show.source.y.value() > 0.0 {
            rounded_corners
                .remove(CACornerMask::LayerMinXMinYCorner | CACornerMask::LayerMaxXMinYCorner);
        }
        if show.source.x.value() + show.source.width.value()
            < f64::from(show.source_size.width.value())
        {
            rounded_corners
                .remove(CACornerMask::LayerMaxXMinYCorner | CACornerMask::LayerMaxXMaxYCorner);
        }
        if show.source.y.value() + show.source.height.value()
            < f64::from(show.source_size.height.value())
        {
            rounded_corners
                .remove(CACornerMask::LayerMinXMaxYCorner | CACornerMask::LayerMaxXMaxYCorner);
        }
        Self {
            window_frame,
            content_frame: NSRect::new(NSPoint::new(thickness, thickness), frame.size),
            thickness,
            radius,
            rounded_corners,
            color,
        }
    }

    fn apply_layers(&self, root: &CALayer, image: &CALayer, scale: f64) {
        root.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), self.window_frame.size));
        root.setContentsScale(scale);
        root.setBorderWidth(self.thickness);
        root.setCornerRadius(self.radius);
        root.setMaskedCorners(self.rounded_corners);
        let [red, green, blue, alpha] = self.color.to_srgba_unmultiplied();
        let color = NSColor::colorWithSRGBRed_green_blue_alpha(
            f64::from(red) / 255.0,
            f64::from(green) / 255.0,
            f64::from(blue) / 255.0,
            f64::from(alpha) / 255.0,
        );
        root.setBorderColor(Some(&color.CGColor()));
        image.setFrame(self.content_frame);
        image.setContentsScale(scale);
    }
}

impl MirrorPlacement {
    fn capture_settings(&self) -> CaptureSettings {
        CaptureSettings {
            source: self.source,
            scale: self.scale,
        }
    }
}
