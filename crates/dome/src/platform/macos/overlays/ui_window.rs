use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSFloatingWindowLevel, NSNormalWindowLevel, NSResponder,
    NSView, NSWindow, NSWindowCollectionBehavior, NSWindowLevel, NSWindowStyleMask,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};
use objc2_quartz_core::CALayer;

use super::placements::physical_size;
use super::window_input::WindowInput;
use dome_core::Logical;
pub use dome_core::{Point, Size};

/// macOS enforces the stacking band for the window's lifetime.
#[derive(Clone, Copy, Debug)]
pub(in crate::platform::macos) enum WindowLevel {
    /// Above normal application windows.
    Floating,
    /// Below normal application windows.
    Bottom,
    Border,
    FocusAnchor,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::platform::macos) struct WindowAttributes {
    pub position: Point<Logical>,
    pub size: Size<Logical>,
    pub click_through: bool,
    /// Sets focus eligibility without requesting focus.
    pub focusable: bool,
}

pub(in crate::platform::macos) struct Window {
    window: Retained<AuxiliaryNSWindow>,
    view: Retained<AuxiliaryView>,
}

impl Window {
    pub(in crate::platform::macos) fn new(
        attributes: &WindowAttributes,
        input: Option<WindowInput>,
    ) -> Self {
        let mtm = MainThreadMarker::new().expect("Window::new must run on the main thread");
        let frame = to_nsrect(attributes.position, attributes.size);
        let window = AuxiliaryNSWindow::new(
            mtm,
            frame,
            NSWindowStyleMask::Borderless,
            attributes.focusable,
        );
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setOpaque(false);
        window.setCollectionBehavior(auxiliary_collection_behavior());
        unsafe { window.setReleasedWhenClosed(false) };
        window.setIgnoresMouseEvents(attributes.click_through);

        let view = AuxiliaryView::new(mtm, NSRect::new(NSPoint::new(0.0, 0.0), frame.size), input);
        window.setContentView(Some(&view));

        Self { window, view }
    }

    pub(super) fn clear_input(&self) {
        self.view.ivars().input.take();
    }

    pub(in crate::platform::macos) fn set_frame(
        &self,
        position: Point<Logical>,
        size: Size<Logical>,
    ) {
        self.window
            .setFrame_display(to_nsrect(position, size), true);
    }

    pub(in crate::platform::macos) fn window_handle(
        &self,
    ) -> anyhow::Result<dome_core::WindowHandle> {
        let number = self.window.windowNumber();
        anyhow::ensure!(number > 0, "Window number unavailable");
        Ok(dome_core::WindowHandle::new(number))
    }

    pub(in crate::platform::macos) fn set_fractional_frame(&self, frame: NSRect) {
        self.window.setFrame_display(frame, true);
    }

    pub(in crate::platform::macos) fn set_visible(&self, visible: bool) {
        self.window.setIsVisible(visible);
    }

    pub(in crate::platform::macos) fn set_content_layer(&self, layer: &CALayer) {
        self.view.setLayer(Some(layer));
        self.view.setWantsLayer(true);
    }

    pub(in crate::platform::macos) fn set_level(&self, level: WindowLevel) {
        self.window.setLevel(level.to_ns());
    }

    pub(in crate::platform::macos) fn focus(&self) {
        tracing::debug!(window_handle = %dome_core::WindowHandle::new(self.window.windowNumber()), process_id = std::process::id(), operation = "make_key_and_order_front", "Requesting auxiliary window focus and raise");
        self.window.makeKeyAndOrderFront(None);
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        tracing::debug!(window_handle = %dome_core::WindowHandle::new(self.window.windowNumber()), process_id = std::process::id(), operation = "close", "Closing auxiliary window");
        self.window.close();
    }
}

impl WindowLevel {
    pub(super) fn to_ns(self) -> NSWindowLevel {
        match self {
            Self::Floating => NSFloatingWindowLevel,
            Self::Bottom => NSNormalWindowLevel - 1,
            Self::Border => NSNormalWindowLevel + 1,
            Self::FocusAnchor => NSNormalWindowLevel - 2,
        }
    }
}

fn auxiliary_collection_behavior() -> NSWindowCollectionBehavior {
    NSWindowCollectionBehavior::Default
        | NSWindowCollectionBehavior::FullScreenNone
        | NSWindowCollectionBehavior::FullScreenDisallowsTiling
        | NSWindowCollectionBehavior::IgnoresCycle
        | NSWindowCollectionBehavior::Auxiliary
        | NSWindowCollectionBehavior::Transient
}

struct AuxiliaryWindowIvars {
    can_become_key: bool,
}

define_class!(
    // A borderless NSWindow returns false from canBecomeKeyWindow and has no runtime
    // setter, so honoring can_become_key needs this subclass rather than a plain window.
    #[unsafe(super(NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = AuxiliaryWindowIvars]
    struct AuxiliaryNSWindow;

    unsafe impl NSObjectProtocol for AuxiliaryNSWindow {}

    impl AuxiliaryNSWindow {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            self.ivars().can_become_key
        }
    }
);

impl AuxiliaryNSWindow {
    fn new(
        mtm: MainThreadMarker,
        frame: NSRect,
        style: NSWindowStyleMask,
        can_become_key: bool,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(AuxiliaryWindowIvars { can_become_key });
        unsafe {
            msg_send![
                super(this),
                initWithContentRect: frame,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        }
    }
}

struct AuxiliaryViewIvars {
    input: RefCell<Option<WindowInput>>,
}

define_class!(
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = AuxiliaryViewIvars]
    struct AuxiliaryView;

    unsafe impl NSObjectProtocol for AuxiliaryView {}

    impl AuxiliaryView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let at = event_pos(self, event);
            if let Some(input) = self.ivars().input.borrow_mut().as_mut() {
                let scale = self.window().expect("input view window").backingScaleFactor();
                let size = self.bounds().size;
                input.set_geometry(scale, physical_size(size.width, size.height, scale));
                input.mouse_down(at);
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let at = event_pos(self, event);
            if let Some(input) = self.ivars().input.borrow_mut().as_mut() {
                let scale = self.window().expect("input view window").backingScaleFactor();
                let size = self.bounds().size;
                input.set_geometry(scale, physical_size(size.width, size.height, scale));
                input.mouse_up(at);
            }
        }
    }
);

impl AuxiliaryView {
    fn new(mtm: MainThreadMarker, frame: NSRect, input: Option<WindowInput>) -> Retained<Self> {
        let ivars = AuxiliaryViewIvars {
            input: RefCell::new(input),
        };
        let this = Self::alloc(mtm).set_ivars(ivars);
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

fn to_nsrect(position: Point<Logical>, size: Size<Logical>) -> NSRect {
    NSRect::new(
        NSPoint::new(position.x().value() as f64, position.y().value() as f64),
        NSSize::new(size.width().value() as f64, size.height().value() as f64),
    )
}

fn event_pos(view: &NSView, event: &NSEvent) -> Point<Logical> {
    let loc = event.locationInWindow();
    let view_loc = view.convertPoint_fromView(loc, None);
    Point::new(view_loc.x as i32, view_loc.y as i32)
}
