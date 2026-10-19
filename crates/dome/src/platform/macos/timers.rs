use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
use tokio::time::Instant;

pub(super) struct Throttle<T: 'static> {
    interval: Duration,
    state: Rc<RefCell<Pending<T>>>,
    callback: Rc<dyn Fn(T)>,
}

impl<T: 'static> Throttle<T> {
    pub(super) fn new(interval: Duration, callback: impl Fn(T) + 'static) -> Self {
        Self {
            interval,
            state: Rc::new(RefCell::new(Pending {
                last_sent: None,
                value: None,
                timer: None,
            })),
            callback: Rc::new(callback),
        }
    }

    pub(super) fn submit(&self, value: T) {
        let now = Instant::now();
        let mut state = self.state.borrow_mut();
        let deadline = state.last_sent.map(|last| last + self.interval);
        if deadline.is_none_or(|deadline| now >= deadline) {
            state.timer.take();
            state.last_sent = Some(now);
            state.value = None;
            drop(state);
            (self.callback)(value);
        } else {
            state.value = Some(value);
            if state.timer.is_none() {
                let deadline = deadline.expect("throttled deadline");
                let pending = Rc::downgrade(&self.state);
                let callback = self.callback.clone();
                state.timer = Some(Timer::at(deadline, move || {
                    let Some(pending) = pending.upgrade() else {
                        return;
                    };
                    let mut state = pending.borrow_mut();
                    state.timer.take();
                    let value = state.value.take();
                    if value.is_some() {
                        state.last_sent = Some(Instant::now());
                    }
                    drop(state);
                    if let Some(value) = value {
                        callback(value);
                    }
                }));
            }
        }
    }
}

pub(super) struct Timer(tokio::task::AbortHandle);

impl Timer {
    pub(super) fn once(delay: Duration, callback: impl FnOnce() + 'static) -> Self {
        Self::at(Instant::now() + delay, callback)
    }
    fn at(deadline: Instant, callback: impl FnOnce() + 'static) -> Self {
        Self(
            tokio::task::spawn_local(async move {
                tokio::time::sleep_until(deadline).await;
                callback();
            })
            .abort_handle(),
        )
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct Pending<T> {
    last_sent: Option<Instant>,
    value: Option<T>,
    timer: Option<Timer>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn submit_burst_delivers_leading_then_latest_observation() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let (observations, mut received) = tokio::sync::mpsc::unbounded_channel();
                let throttle = Throttle::new(Duration::from_millis(100), move |value| {
                    observations.send(value).expect("observation receiver");
                });
                let started = Instant::now();
                throttle.submit("leading");
                assert_eq!(received.try_recv().unwrap(), "leading");
                tokio::time::advance(Duration::from_millis(20)).await;
                throttle.submit("superseded");
                throttle.submit("latest");
                tokio::task::yield_now().await;
                tokio::time::advance(Duration::from_millis(79)).await;
                tokio::task::yield_now().await;
                assert!(matches!(
                    received.try_recv(),
                    Err(tokio::sync::mpsc::error::TryRecvError::Empty)
                ));
                tokio::time::advance(Duration::from_millis(1)).await;
                assert_eq!(received.recv().await, Some("latest"));
                assert_eq!(Instant::now() - started, Duration::from_millis(100));
                assert!(matches!(
                    received.try_recv(),
                    Err(tokio::sync::mpsc::error::TryRecvError::Empty)
                ));
                tokio::time::advance(Duration::from_millis(100)).await;
                throttle.submit("new leading");
                assert_eq!(received.try_recv().unwrap(), "new leading");
            })
            .await;
    }
}
