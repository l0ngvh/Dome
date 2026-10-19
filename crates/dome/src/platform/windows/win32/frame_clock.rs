use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use super::desktop_shell::DesktopShellHandle;

pub(super) struct FrameClock {
    stop: FrameStop,
    worker: Option<JoinHandle<()>>,
}

impl FrameClock {
    pub(super) fn start(desktop_shell: DesktopShellHandle) -> anyhow::Result<Self> {
        let stop = FrameStop::default();
        let cancellation = stop.clone();
        let worker = std::thread::Builder::new().name("dome-compositor-clock".into()).spawn(move || {
            loop {
                if cancellation.is_stopped() { break; }
                let status = unsafe {
                    windows::Win32::Graphics::DirectComposition::DCompositionWaitForCompositorClock(None, 100)
                };
                let (stopped, changed) = &*cancellation.0;
                let guard = stopped.lock().unwrap();
                if *guard { break; }
                if status == 0 {
                    if let Err(error) = desktop_shell.wake_frame() {
                        tracing::warn!(%error, operation = "wake_compositor_clock", "Compositor clock wake failed");
                    }
                } else {
                    let (guard, _) = changed.wait_timeout_while(guard, Duration::from_millis(100), |stopped| !*stopped).unwrap();
                    if *guard { break; }
                }
            }
        })?;
        Ok(Self {
            stop,
            worker: Some(worker),
        })
    }
}

impl Drop for FrameClock {
    fn drop(&mut self) {
        self.stop.stop();
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            tracing::error!("Compositor clock worker panicked");
        }
    }
}

#[derive(Clone, Default)]
struct FrameStop(Arc<(Mutex<bool>, Condvar)>);

impl FrameStop {
    fn stop(&self) {
        let (stopped, changed) = &*self.0;
        *stopped.lock().unwrap() = true;
        changed.notify_all();
    }

    fn is_stopped(&self) -> bool {
        *self.0.0.lock().unwrap()
    }
}
