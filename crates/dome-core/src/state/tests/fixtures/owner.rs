use std::pin::Pin;

use futures::future::LocalBoxFuture;
use futures::{Stream, StreamExt};

use crate::{CoreHandle, Dome, DomeUpdate, UnitKind};

pub(crate) struct TestOwner<U: UnitKind> {
    running: LocalBoxFuture<'static, ()>,
    handle: CoreHandle<U>,
    pub outputs: [Pin<Box<dyn Stream<Item = DomeUpdate<U>>>>; 3],
}

impl<U: UnitKind> TestOwner<U> {
    pub fn new(mut core: Dome<U>, handle: CoreHandle<U>) -> Self {
        let outputs = std::array::from_fn(|_| {
            Box::pin(core.subscribe()) as Pin<Box<dyn Stream<Item = DomeUpdate<U>>>>
        });
        Self {
            running: Box::pin(core.run()),
            handle,
            outputs,
        }
    }

    pub async fn poll_pending(&mut self) {
        assert!(futures::poll!(self.running.as_mut()).is_pending());
    }

    pub async fn publications(&mut self) -> [DomeUpdate<U>; 3] {
        let [compositor, desktop_shell, ipc] = &mut self.outputs;
        tokio::select! {
            () = self.running.as_mut() => panic!("Core stopped before publication"),
            updates = async {
                [
                    compositor.next().await.unwrap(),
                    desktop_shell.next().await.unwrap(),
                    ipc.next().await.unwrap(),
                ]
            } => updates,
        }
    }

    pub async fn finish(&mut self) {
        self.running.as_mut().await;
    }

    pub async fn stop(&mut self) {
        self.handle.request_stop();
        self.finish().await;
    }
}
