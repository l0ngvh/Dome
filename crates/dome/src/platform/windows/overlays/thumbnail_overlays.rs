use crate::platform::windows::overlays::ThumbnailPlacement;
use crate::platform::windows::overlays::thumbnail::NativeThumbnail;
use crate::platform::windows::overlays::ui_window::Window;
use crate::platform::windows::overlays::ui_window::WindowAttributes;
use crate::platform::windows::overlays::ui_window::WindowInput;
use dome_core::WindowHandle;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_VISIBLE,
};

/// An overlay over a parked tiling window's on-screen part, where DWM draws that part from the
/// window itself. DWM keeps the thumbnail live, so a frame never passes through Dome.
pub(super) struct ThumbnailOverlay {
    thumbnail: NativeThumbnail,
    aux: Window,
    placed_window_frame: Option<(dome_core::PixelRect<dome_core::Physical>, f64)>,
}

impl ThumbnailOverlay {
    pub(super) fn new(
        core_handle: dome_core::CoreHandle<dome_core::Physical>,
        source: WindowHandle,
        show: &ThumbnailPlacement,
    ) -> anyhow::Result<Self> {
        let aux = Window::new(
            &WindowAttributes {
                position: show.frame.position(),
                size: show.frame.size(),
                click_through: false,
                focusable: false,
                redirection_bitmap: false,
                dpi_changes: None,
            },
            Some(WindowInput::Thumbnail(source, core_handle)),
        )?;
        let thumbnail = NativeThumbnail::new(source, &aux)?;
        Ok(Self {
            thumbnail,
            aux,
            placed_window_frame: None,
        })
    }
}

impl ThumbnailOverlay {
    pub(super) fn update(&mut self, show: &ThumbnailPlacement) -> anyhow::Result<()> {
        self.placed_window_frame = None;
        anyhow::ensure!(
            !show.frame.is_empty() && show.scale.is_finite() && show.scale > 0.0,
            "Invalid thumbnail placement"
        );
        self.aux
            .set_frame(show.frame.position(), show.frame.size())?;
        let properties = thumbnail_properties(show, self.thumbnail.invisible_border());
        self.thumbnail.update(&properties)?;
        self.aux.set_visible(true);
        self.placed_window_frame = Some((show.window_frame(), show.scale));
        Ok(())
    }

    /// Targets the whole window rather than the thumbnail, so the border keeps the window's
    /// shape and its clip area removes the part the thumbnail does not show.
    pub(super) fn border_target(&self) -> Option<super::borders::BorderTarget> {
        let (frame, scale) = self.placed_window_frame?;
        Some(super::borders::BorderTarget {
            native: crate::platform::windows::win32::window_handle(self.aux.hwnd()),
            frame,
            scale,
        })
    }
}

fn thumbnail_properties(
    show: &ThumbnailPlacement,
    (border_left, border_top): (i32, i32),
) -> DWM_THUMBNAIL_PROPERTIES {
    let width = show.frame.width().value();
    let height = show.frame.height().value();
    // `rcSource` starts at the invisible resize border reported by `GetWindowRect`,
    // while `source_rect` is relative to the visible frame.
    let source = show.source_rect;
    let left = source.x().value() + border_left;
    let top = source.y().value() + border_top;
    DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE,
        rcDestination: RECT {
            left: 0,
            top: 0,
            right: i32::try_from(width).expect("thumbnail width out of range"),
            bottom: i32::try_from(height).expect("thumbnail height out of range"),
        },
        rcSource: RECT {
            left,
            top,
            right: (source.right() + dome_core::Offset::new(i64::from(border_left))).value(),
            bottom: (source.bottom() + dome_core::Offset::new(i64::from(border_top))).value(),
        },
        fVisible: true.into(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dome_core::PixelRect;

    #[test]
    fn prepare_thumbnail_properties_offsets_crop_by_invisible_resize_border() {
        let placement = ThumbnailPlacement {
            frame: PixelRect::new(-1200, 80, 160, 100),
            source_rect: PixelRect::new(40, 20, 160, 100),
            source_size: dome_core::Size::new(200, 120),
            scale: 1.0,
        };
        let properties = thumbnail_properties(&placement, (8, 12));
        let destination = properties.rcDestination;
        let source = properties.rcSource;
        assert_eq!(
            destination,
            RECT {
                left: 0,
                top: 0,
                right: 160,
                bottom: 100
            }
        );
        assert_eq!(
            source,
            RECT {
                left: 48,
                top: 32,
                right: 208,
                bottom: 132
            }
        );
    }

    #[test]
    fn window_frame_places_whole_window_around_visible_part() {
        let placement = ThumbnailPlacement {
            frame: PixelRect::new(0, 0, 160, 100),
            source_rect: PixelRect::new(40, 20, 160, 100),
            source_size: dome_core::Size::new(200, 120),
            scale: 1.0,
        };
        assert_eq!(placement.window_frame(), PixelRect::new(-40, -20, 200, 120));
    }
}
