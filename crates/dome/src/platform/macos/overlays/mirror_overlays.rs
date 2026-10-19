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
pub(in crate::platform::macos) struct MirrorOverlay {
    capture: CaptureStream,
    window: Window,
    root: Retained<CALayer>,
    layer: Retained<CALayer>,
    pending_surface: Option<Retained<IOSurface>>,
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
        // The flipped hosting view makes min-Y the upper edge.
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

    fn set_contents(&self, surface: &IOSurface) {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        unsafe { self.layer.setContents(Some(surface)) };
        CATransaction::commit();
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
}

#[cfg(test)]
mod tests {
    use super::super::placements::BorderWindow;
    use super::super::ui_window::WindowLevel;
    use super::*;
    use crate::theme::Flavor;
    use dome_core::PixelRect;
    use objc2_core_graphics::CGColor;

    fn placement() -> MirrorPlacement {
        MirrorPlacement {
            cocoa_frame: NSRect::new(NSPoint::new(-40.25, 10.5), NSSize::new(100.5, 40.25)),
            source: PixelRect::new(10, 20, 200, 80).to_dimension(),
            source_size: dome_core::Size::new(210, 100),
            scale: 1.5,
            level: WindowLevel::Floating,
            border: Some(BorderWindow {
                id: WindowHandle::new(10),
                is_highlighted: true,
                urgent: false,
                thickness: FractionalLength::new(3.25),
                corner_radius: FractionalLength::ZERO,
            }),
        }
    }

    #[test]
    fn border_changes_preserve_fractional_content_placement_and_capture() {
        let mut show = placement();
        let theme = Theme::from_flavor(Flavor::Mocha);
        let capture = show.capture_settings();
        let root = CALayer::layer();
        let image = CALayer::layer();
        root.addSublayer(&image);
        let geometry = MirrorGeometry::new(&show, &theme);
        assert_eq!(
            geometry.window_frame,
            NSRect::new(NSPoint::new(-43.5, 7.25), NSSize::new(107.0, 46.75))
        );
        for (thickness, corner_radius, expected_radius) in [
            (3.25, 0.0, 0.0),
            (3.25, 7.0, 10.25),
            (3.25, 1000.0, 23.375),
            (0.0, 7.0, 0.0),
            (1.5, 7.0, 8.5),
        ] {
            let border = show.border.as_mut().unwrap();
            border.thickness = FractionalLength::new(thickness);
            border.corner_radius = FractionalLength::new(corner_radius);
            let geometry = MirrorGeometry::new(&show, &theme);
            geometry.apply_layers(&root, &image, show.scale);
            assert_eq!(root.frame().size, geometry.window_frame.size);
            assert_eq!(image.frame().origin, NSPoint::new(thickness, thickness));
            assert_eq!(image.frame().size, show.cocoa_frame.size);
            assert_eq!(
                geometry.window_frame.origin.x + image.frame().origin.x,
                show.cocoa_frame.origin.x
            );
            assert_eq!(
                geometry.window_frame.origin.y + image.frame().origin.y,
                show.cocoa_frame.origin.y
            );
            assert_eq!(root.borderWidth(), thickness);
            assert_eq!(root.cornerRadius(), expected_radius);
            assert_eq!(image.contentsScale(), show.scale);
            assert!(show.capture_settings() == capture);
        }
        show.cocoa_frame.size = NSSize::new(20.25, 100.5);
        show.border.as_mut().unwrap().corner_radius = FractionalLength::new(1000.0);
        let geometry = MirrorGeometry::new(&show, &theme);
        geometry.apply_layers(&root, &image, show.scale);
        assert_eq!(root.cornerRadius(), 11.625);
        assert_eq!(image.frame().size, show.cocoa_frame.size);
        assert!(show.capture_settings() == capture);

        show.border = None;
        let geometry = MirrorGeometry::new(&show, &theme);
        geometry.apply_layers(&root, &image, show.scale);
        assert_eq!(geometry.window_frame, show.cocoa_frame);
        assert_eq!(
            image.frame(),
            NSRect::new(NSPoint::new(0.0, 0.0), show.cocoa_frame.size)
        );
        assert_eq!(root.borderWidth(), 0.0);
        assert_eq!(root.cornerRadius(), 0.0);
        assert!(show.capture_settings() == capture);
    }

    #[test]
    fn cropped_edges_square_only_adjoining_corners_and_restore_rounding() {
        let mut show = placement();
        show.border.as_mut().unwrap().corner_radius = FractionalLength::new(7.0);
        show.source_size = dome_core::Size::new(200, 160);
        let full_source = PixelRect::new(0, 0, 200, 160).to_dimension();
        let theme = Theme::from_flavor(Flavor::Mocha);
        let root = CALayer::layer();
        let image = CALayer::layer();
        root.setGeometryFlipped(true);
        root.addSublayer(&image);
        let initial = MirrorGeometry::new(&show, &theme);
        let top_left = CACornerMask::LayerMinXMinYCorner;
        let top_right = CACornerMask::LayerMaxXMinYCorner;
        let bottom_left = CACornerMask::LayerMinXMaxYCorner;
        let bottom_right = CACornerMask::LayerMaxXMaxYCorner;
        let square = CACornerMask::empty();
        for (insets, expected_corners) in [
            ([0, 0, 0, 0], CACornerMask::all()),
            ([10, 0, 0, 0], top_right | bottom_right),
            ([0, 20, 0, 0], bottom_left | bottom_right),
            ([0, 0, 30, 0], top_left | bottom_left),
            ([0, 0, 0, 40], top_left | top_right),
            ([10, 20, 0, 0], bottom_right),
            ([0, 20, 30, 0], bottom_left),
            ([0, 0, 30, 40], top_left),
            ([10, 0, 0, 40], top_right),
            ([10, 0, 30, 0], square),
            ([0, 20, 0, 40], square),
            ([10, 20, 30, 0], square),
            ([10, 20, 0, 40], square),
            ([10, 0, 30, 40], square),
            ([0, 20, 30, 40], square),
            ([10, 20, 30, 40], square),
        ] {
            let [left, top, right, bottom] = insets;
            let cropped = Dimension::new(
                FractionalCoordinate::new(f64::from(left)),
                FractionalCoordinate::new(f64::from(top)),
                FractionalLength::new(f64::from(200 - left - right)),
                FractionalLength::new(f64::from(160 - top - bottom)),
            );
            for (source, corners) in [
                (cropped, expected_corners),
                (full_source, CACornerMask::all()),
            ] {
                show.source = source;
                let capture = show.capture_settings();
                let geometry = MirrorGeometry::new(&show, &theme);
                geometry.apply_layers(&root, &image, show.scale);
                assert_eq!(
                    root.maskedCorners(),
                    corners,
                    "insets {insets:?}, source {source:?}"
                );
                assert_eq!(root.cornerRadius(), 10.25);
                assert_eq!(root.borderWidth(), 3.25);
                assert_eq!(geometry.window_frame, initial.window_frame);
                assert_eq!(image.frame(), initial.content_frame);
                assert_eq!(image.contentsScale(), show.scale);
                assert!(show.capture_settings() == capture);
            }
        }
    }

    #[test]
    fn layer_color_tracks_theme_urgency_highlight_and_unmultiplied_alpha() {
        let mut show = placement();
        let root = CALayer::layer();
        let image = CALayer::layer();
        for flavor in [Flavor::Mocha, Flavor::Latte] {
            let mut theme = Theme::from_flavor(flavor);
            theme.unfocused_border = Color32::from_rgba_unmultiplied(80, 120, 160, 128);
            for (highlighted, urgent) in [
                (true, false),
                (false, true),
                (true, true),
                (false, false),
                (true, false),
            ] {
                let border = show.border.as_mut().unwrap();
                border.is_highlighted = highlighted;
                border.urgent = urgent;
                let geometry = MirrorGeometry::new(&show, &theme);
                geometry.apply_layers(&root, &image, show.scale);
                let expected = if urgent {
                    theme.urgent_border
                } else if highlighted {
                    theme.focused_border
                } else {
                    theme.unfocused_border
                };
                let color = root.borderColor().unwrap();
                assert_eq!(CGColor::number_of_components(Some(&color)), 4);
                let components =
                    unsafe { std::slice::from_raw_parts(CGColor::components(Some(&color)), 4) };
                for (actual, expected) in components.iter().zip(expected.to_srgba_unmultiplied()) {
                    assert!((actual - f64::from(expected) / 255.0).abs() < 1e-6);
                }
            }
        }
    }
}
