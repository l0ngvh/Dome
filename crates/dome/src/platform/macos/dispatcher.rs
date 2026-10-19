use dispatch2::{DispatchQoS, DispatchQueue, DispatchRetained, GlobalQueueIdentifier};
use objc2::rc::autoreleasepool;

pub(super) struct Dispatcher {
    queue: DispatchRetained<DispatchQueue>,
}

impl Dispatcher {
    pub(super) fn new() -> Self {
        Self {
            queue: DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(
                DispatchQoS::UserInitiated,
            )),
        }
    }

    /// Runs the work inside the caller's current span. Dropping the receiver does not cancel
    /// work.
    pub(super) fn dispatch<Output: Send + 'static>(
        &self,
        work: impl FnOnce() -> Output + Send + 'static,
    ) -> futures::channel::oneshot::Receiver<Output> {
        let (sender, result) = futures::channel::oneshot::channel();
        let span = tracing::Span::current();
        let work = move || {
            sender.send(span.in_scope(work)).ok();
        };
        self.queue.exec_async(move || autoreleasepool(|_| work()));
        result
    }
}
