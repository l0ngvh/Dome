use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

pub(super) struct Dispatcher {
    pool: rayon::ThreadPool,
}

impl Dispatcher {
    pub(super) fn new() -> Self {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(50)
            .thread_name(|index| format!("dome-worker-{index}"))
            .start_handler(|_| {
                // Property-store queries require COM. Workers have no message pump.
                let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                assert!(
                    result.is_ok(),
                    "CoInitializeEx failed on worker: {result:?}"
                );
            })
            .exit_handler(|_| unsafe { CoUninitialize() })
            .build()
            .expect("Failed to create dispatcher thread pool");
        Self { pool }
    }

    pub(super) fn dispatch<Output: Send + 'static>(
        &self,
        work: impl FnOnce(&DispatcherMarker) -> Output + Send + 'static,
    ) -> futures::channel::oneshot::Receiver<Output> {
        let (sender, result) = futures::channel::oneshot::channel();
        let span = tracing::Span::current();
        let work = move || {
            let _ =
                sender.send(span.in_scope(|| work(&DispatcherMarker(std::marker::PhantomData))));
        };
        self.pool.spawn(work);
        result
    }
}

pub(super) struct DispatcherMarker(std::marker::PhantomData<std::rc::Rc<()>>);
