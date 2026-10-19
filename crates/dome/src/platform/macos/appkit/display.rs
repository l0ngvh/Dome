use anyhow::{Context, Result};
use block2::RcBlock;
use dome_core::{Dimension, FractionalCoordinate, FractionalLength, Logical, PixelRect};
use objc2::{MainThreadMarker, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{NSApplicationDidChangeScreenParametersNotification, NSScreen};
use objc2_core_graphics::{CGDirectDisplayID, CGDisplayBounds, CGMainDisplayID};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSNumber, NSObjectProtocol, NSOperationQueue, NSString,
};
use std::ptr::NonNull;

use super::event_loop::AppDelegate;
use crate::platform::macos::EventSender;

pub(in crate::platform::macos) struct DisplayObserver {
    registration: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

impl DisplayObserver {
    pub(in crate::platform::macos) fn new(
        events: EventSender<Result<Vec<MonitorObservation>>>,
    ) -> Self {
        let registration = unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSApplicationDidChangeScreenParametersNotification),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &RcBlock::new(move |_: NonNull<NSNotification>| {
                    if let Err(error) = events.send(Self::get_all_monitors()) {
                        tracing::debug!(%error, "Display notification rejected");
                    }
                    AppDelegate::with(AppDelegate::update_clock);
                }),
            )
        };
        Self { registration }
    }
}

impl Drop for DisplayObserver {
    fn drop(&mut self) {
        unsafe {
            NSNotificationCenter::defaultCenter()
                .removeObserver(ProtocolObject::as_ref(&self.registration));
        }
    }
}

#[derive(Clone)]
pub(in crate::platform::macos) struct MonitorObservation {
    pub(in crate::platform::macos) display_id: CGDirectDisplayID,
    pub(in crate::platform::macos) name: String,
    pub(in crate::platform::macos) x: f64,
    pub(in crate::platform::macos) y: f64,
    pub(in crate::platform::macos) width: f64,
    pub(in crate::platform::macos) height: f64,
    pub(in crate::platform::macos) top_inset: f64,
    pub(in crate::platform::macos) bottom_inset: f64,
    pub(in crate::platform::macos) is_primary: bool,
    pub(in crate::platform::macos) backing_scale: f64,
}

impl DisplayObserver {
    pub(in crate::platform::macos) fn get_all_monitors() -> Result<Vec<MonitorObservation>> {
        let main_thread = MainThreadMarker::new().expect("monitor reads require main thread");
        let primary_id = CGMainDisplayID();

        NSScreen::screens(main_thread)
            .iter()
            .map(|screen| {
                let display_id = get_display_id(&screen)?;
                let name = screen.localizedName().to_string();
                let bounds = CGDisplayBounds(display_id);
                let frame = screen.frame();
                let visible = screen.visibleFrame();

                let top_inset =
                    (frame.origin.y + frame.size.height) - (visible.origin.y + visible.size.height);
                let bottom_inset = visible.origin.y - frame.origin.y;

                Ok(MonitorObservation {
                    display_id,
                    name,
                    x: bounds.origin.x,
                    y: bounds.origin.y,
                    width: bounds.size.width,
                    height: bounds.size.height,
                    top_inset,
                    bottom_inset,
                    is_primary: display_id == primary_id,
                    backing_scale: screen.backingScaleFactor(),
                })
            })
            .collect()
    }
}

pub(super) fn get_display_id(screen: &NSScreen) -> Result<CGDirectDisplayID> {
    let description = screen.deviceDescription();
    let key = NSString::from_str("NSScreenNumber");
    let object = description
        .objectForKey(&key)
        .context("NSScreen deviceDescription is missing NSScreenNumber")?;
    let number: &NSNumber = object
        .downcast_ref()
        .context("NSScreenNumber is not an NSNumber")?;
    Ok(number.unsignedIntValue())
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::platform::macos) struct MonitorInfo {
    pub(in crate::platform::macos) display_id: CGDirectDisplayID,
    pub(in crate::platform::macos) name: String,
    /// Visible area after subtracting the menu bar and dock insets.
    pub(in crate::platform::macos) work_area: PixelRect<Logical>,
    /// Full Quartz logical bounds for overlap and crossing checks.
    pub(in crate::platform::macos) bounds: Dimension<Logical>,
    pub(in crate::platform::macos) is_primary: bool,
    /// Observed backing density, retained for topology comparison.
    pub(in crate::platform::macos) backing_scale: f64,
}

impl From<crate::platform::macos::appkit::MonitorObservation> for MonitorInfo {
    fn from(screen: crate::platform::macos::appkit::MonitorObservation) -> Self {
        Self {
            display_id: screen.display_id,
            name: screen.name,
            work_area: PixelRect::from_dimension_inward(Dimension::new(
                FractionalCoordinate::new(screen.x),
                FractionalCoordinate::new(screen.y + screen.top_inset),
                FractionalLength::new(screen.width),
                FractionalLength::new(
                    (screen.height - screen.top_inset - screen.bottom_inset).max(0.0),
                ),
            )),
            bounds: Dimension::new(
                FractionalCoordinate::new(screen.x),
                FractionalCoordinate::new(screen.y),
                FractionalLength::new(screen.width),
                FractionalLength::new(screen.height),
            ),
            is_primary: screen.is_primary,
            backing_scale: screen.backing_scale,
        }
    }
}

impl std::fmt::Display for MonitorInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} (id={}, work_area={:?}, backing_scale={})",
            self.name, self.display_id, self.work_area, self.backing_scale
        )
    }
}
