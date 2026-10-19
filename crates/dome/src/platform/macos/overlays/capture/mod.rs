use async_trait::async_trait;
use block2::{Block, RcBlock};
use capture_stream::{Capture, CreateCapture};
use dispatch2::{DispatchQueue, DispatchRetained};
use dome_core::{Dimension, Logical, WindowHandle};
use futures::StreamExt;
use futures::channel::{mpsc, oneshot};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AnyThread, DefinedClass, available, define_class, msg_send};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGWindowID, kCGColorSpaceSRGB};
use objc2_core_media::CMSampleBuffer;
use objc2_foundation::{NSError, NSObject, NSObjectProtocol};
use objc2_io_surface::IOSurface;
use objc2_screen_capture_kit::{
    SCCaptureResolutionType, SCContentFilter, SCShareableContent, SCStream, SCStreamConfiguration,
    SCStreamOutput, SCStreamOutputType,
};
use std::sync::Mutex;

pub(in crate::platform::macos) use capture_stream::{CaptureHandle, FrameTarget, run_captures};
pub(in crate::platform::macos::overlays) use capture_stream::{CaptureSettings, CaptureStream};

mod capture_stream;

pub(in crate::platform::macos) struct NativeCaptures {
    queue: DispatchRetained<DispatchQueue>,
}

impl NativeCaptures {
    pub(in crate::platform::macos) fn new() -> Self {
        Self {
            queue: DispatchQueue::new("dome.capture", None),
        }
    }
}

#[async_trait(?Send)]
impl CreateCapture for NativeCaptures {
    async fn create(
        &self,
        window_id: WindowHandle,
    ) -> anyhow::Result<Option<capture_stream::CaptureSession>> {
        let native_window_id = CGWindowID::try_from(window_id.get()).ok();
        Ok(create_capture(native_window_id, &self.queue)
            .await?
            .map(|session| capture_stream::CaptureSession {
                capture: Box::new(session.capture),
                frames: session.frames.boxed_local(),
            }))
    }
}

pub(in crate::platform::macos) struct WindowCapture {
    stream: Retained<SCStream>,
    handler: Retained<StreamOutputHandler>,
    running: bool,
}

pub(in crate::platform::macos) struct CaptureSession {
    pub capture: WindowCapture,
    pub frames: mpsc::UnboundedReceiver<Retained<IOSurface>>,
}

pub(in crate::platform::macos) async fn create_capture(
    native_window_id: Option<CGWindowID>,
    queue: &DispatchQueue,
) -> anyhow::Result<Option<CaptureSession>> {
    let content = shareable_content().await?;
    let Some(cg_id) = native_window_id else {
        return Ok(None);
    };
    let available_windows = unsafe { content.windows() };
    let Some(window) = available_windows
        .iter()
        .find(|window| unsafe { window.windowID() } == cg_id)
    else {
        return Ok(None);
    };
    let filter = unsafe {
        SCContentFilter::initWithDesktopIndependentWindow(
            <SCContentFilter as AnyThread>::alloc(),
            &window,
        )
    };
    let config = unsafe { SCStreamConfiguration::new() };
    unsafe {
        config.setQueueDepth(3);
    }
    let (sender, frames) = mpsc::unbounded();
    let handler = StreamOutputHandler::new(sender);
    let stream = unsafe {
        SCStream::initWithFilter_configuration_delegate(
            <SCStream as AnyThread>::alloc(),
            &filter,
            &config,
            None,
        )
    };
    if let Err(error) = unsafe {
        stream.addStreamOutput_type_sampleHandlerQueue_error(
            ProtocolObject::from_ref(&*handler),
            SCStreamOutputType::Screen,
            Some(queue),
        )
    } {
        tracing::warn!(window_handle = %WindowHandle::new(cg_id as isize), operation = "register_capture_output", %error, "Capture output registration failed");
        return Ok(None);
    }
    Ok(Some(CaptureSession {
        capture: WindowCapture {
            stream,
            handler,
            running: false,
        },
        frames,
    }))
}

/// Uses Quartz top-left-origin coordinates.
fn dimension_to_cg_rect(dim: Dimension<Logical>) -> CGRect {
    CGRect {
        origin: CGPoint {
            x: dim.x.value(),
            y: dim.y.value(),
        },
        size: CGSize {
            width: dim.width.value(),
            height: dim.height.value(),
        },
    }
}

impl WindowCapture {
    fn is_running(&self) -> bool {
        self.running
    }

    /// `source` is the captured part of the window, relative to the window's top-left corner.
    /// `scale` is the destination display's backing scale. The captured window may be parked on another display.
    async fn update_configuration(
        &mut self,
        source: Dimension<Logical>,
        scale: f64,
    ) -> anyhow::Result<()> {
        let width = (source.width.value() * scale) as usize;
        let height = (source.height.value() * scale) as usize;

        let config = unsafe { SCStreamConfiguration::new() };
        unsafe {
            config.setWidth(width);
            config.setHeight(height);
            config.setSourceRect(dimension_to_cg_rect(source));
            config.setPixelFormat(u32::from_be_bytes(*b"BGRA"));
            config.setColorSpaceName(kCGColorSpaceSRGB);
            config.setCapturesAudio(false);
            config.setCaptureMicrophone(false);
            config.setExcludesCurrentProcessAudio(false);
            config.setShowsCursor(false);
            if available!(macos = 14.0) {
                // With the shadow, the output also holds the shadow margin. The window's
                // transparent rounded corners then fill with shadow pixels.
                config.setIgnoreShadowsSingleWindow(true);
                // A parked window lies mostly off the screen. The global clip would crop that part.
                config.setIgnoreGlobalClipSingleWindow(true);
                config.setCaptureResolution(SCCaptureResolutionType::Best);
            }
        }
        await_completion(|completion| unsafe {
            self.stream
                .updateConfiguration_completionHandler(&config, Some(completion));
        })
        .await
    }

    async fn start(&mut self) -> anyhow::Result<()> {
        if !self.running {
            self.running = true;
            if let Err(error) = await_completion(|completion| unsafe {
                self.stream
                    .startCaptureWithCompletionHandler(Some(completion));
            })
            .await
            {
                self.running = false;
                return Err(error);
            }
        }
        Ok(())
    }

    async fn stop(&mut self) -> anyhow::Result<()> {
        if self.running {
            await_completion(|completion| unsafe {
                self.stream
                    .stopCaptureWithCompletionHandler(Some(completion));
            })
            .await?;
            self.running = false;
        }
        Ok(())
    }
}

#[async_trait(?Send)]
impl Capture for WindowCapture {
    fn is_running(&self) -> bool {
        self.is_running()
    }

    async fn update_configuration(
        &mut self,
        source: Dimension<Logical>,
        scale: f64,
    ) -> anyhow::Result<()> {
        self.update_configuration(source, scale).await
    }

    async fn start(&mut self) -> anyhow::Result<()> {
        self.start().await
    }

    async fn stop(&mut self) -> anyhow::Result<()> {
        self.stop().await
    }
}

impl Drop for WindowCapture {
    fn drop(&mut self) {
        // Capture can still need stopping if its start or stop future was dropped before native completion.
        if self.running {
            unsafe { self.stream.stopCaptureWithCompletionHandler(None) };
        }
        unsafe {
            self.stream
                .removeStreamOutput_type_error(
                    ProtocolObject::from_ref(&*self.handler),
                    SCStreamOutputType::Screen,
                )
                .ok();
        }
    }
}

async fn await_completion(
    operation: impl FnOnce(&Block<dyn Fn(*mut NSError)>),
) -> anyhow::Result<()> {
    let (sender, completion) = oneshot::channel();
    let sender = Mutex::new(Some(sender));
    let block = RcBlock::new(move |error: *mut NSError| {
        let result = if error.is_null() {
            Ok(())
        } else {
            Err(anyhow::anyhow!("{}", unsafe { &*error }))
        };
        if let Some(sender) = sender.lock().unwrap().take() {
            let _ = sender.send(result);
        }
    });
    operation(&block);
    completion.await?
}

async fn shareable_content() -> anyhow::Result<Retained<SCShareableContent>> {
    let (sender, completion) = oneshot::channel();
    let sender = Mutex::new(Some(sender));
    let block = RcBlock::new(
        move |content: *mut SCShareableContent, error: *mut NSError| {
            let result = if !error.is_null() {
                Err(anyhow::anyhow!("{}", unsafe { &*error }))
            } else {
                unsafe { Retained::retain(content) }.ok_or_else(|| {
                    anyhow::anyhow!("ScreenCaptureKit returned no shareable content")
                })
            };
            if let Some(sender) = sender.lock().unwrap().take() {
                let _ = sender.send(result);
            }
        },
    );
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&block) };
    completion.await?
}

struct StreamOutputHandlerIvars {
    frames: mpsc::UnboundedSender<Retained<IOSurface>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[ivars = StreamOutputHandlerIvars]
    struct StreamOutputHandler;

    unsafe impl NSObjectProtocol for StreamOutputHandler {}

    unsafe impl SCStreamOutput for StreamOutputHandler {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn did_output_sample_buffer(
            &self,
            _stream: &SCStream,
            buffer: &CMSampleBuffer,
            output_type: SCStreamOutputType,
        ) {
            if output_type == SCStreamOutputType::Screen
                && let Some(surface) = extract_io_surface(buffer)
            {
                let _ = self.ivars().frames.unbounded_send(surface);
            }
        }
    }
);

impl StreamOutputHandler {
    fn new(frames: mpsc::UnboundedSender<Retained<IOSurface>>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(StreamOutputHandlerIvars { frames });
        unsafe { msg_send![super(this), init] }
    }
}

fn extract_io_surface(buffer: &CMSampleBuffer) -> Option<Retained<IOSurface>> {
    unsafe {
        let image_buffer = buffer.image_buffer()?;
        let surface = objc2_core_video::CVPixelBufferGetIOSurface(Some(&image_buffer))?;
        let ptr = CFRetained::into_raw(surface).as_ptr() as *mut IOSurface;
        Some(Retained::from_raw(ptr).unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::dimension_to_cg_rect;
    use dome_core::{Dimension, FractionalCoordinate, FractionalLength};

    #[test]
    fn convert_capture_source_preserves_fractional_top_left_coordinates() {
        let source = dimension_to_cg_rect(Dimension::new(
            FractionalCoordinate::new(-12.25),
            FractionalCoordinate::new(7.75),
            FractionalLength::new(203.5),
            FractionalLength::new(91.25),
        ));
        assert_eq!((source.origin.x, source.origin.y), (-12.25, 7.75));
        assert_eq!((source.size.width, source.size.height), (203.5, 91.25));
    }
}
