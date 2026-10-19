use std::time::Duration;
use tokio::time::Instant;
use tracing::Instrument;
use tracing::instrument::Instrumented;

pub(super) struct Throttle<T: 'static> {
    interval: Duration,
    last_sent: Option<Instant>,
    value: Option<Instrumented<T>>,
    callback: Box<dyn Fn(T)>,
}

impl<T: 'static> Throttle<T> {
    pub(super) fn new(interval: Duration, callback: impl Fn(T) + 'static) -> Self {
        Self {
            interval,
            last_sent: None,
            value: None,
            callback: Box::new(callback),
        }
    }

    pub(super) fn submit(&mut self, value: T, now: Instant) {
        let deadline = self.last_sent.map(|last| last + self.interval);
        if deadline.is_none_or(|deadline| now >= deadline) {
            self.last_sent = Some(now);
            self.value = None;
            (self.callback)(value);
        } else {
            self.value = Some(value.in_current_span());
        }
    }

    /// Returns when the latest held value becomes deliverable.
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.value.as_ref()?;
        self.last_sent.map(|last| last + self.interval)
    }

    /// Delivers the latest held value once its deadline has passed, inside the span that was
    /// current when the value was submitted.
    pub(super) fn elapsed(&mut self, now: Instant) {
        if self.deadline().is_none_or(|deadline| now < deadline) {
            return;
        }
        if let Some(value) = self.value.take() {
            self.last_sent = Some(now);
            let span = value.span().clone();
            span.in_scope(|| (self.callback)(value.into_inner()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn submit_burst_delivers_leading_then_latest_observation() {
        let received = Rc::new(RefCell::new(Vec::new()));
        let observations = received.clone();
        let mut throttle = Throttle::new(Duration::from_millis(100), move |value| {
            observations.borrow_mut().push(value);
        });
        let started = Instant::now();
        throttle.submit("leading", started);
        assert_eq!(received.take(), ["leading"]);
        throttle.submit("superseded", started + Duration::from_millis(20));
        throttle.submit("latest", started + Duration::from_millis(20));
        assert_eq!(
            throttle.deadline(),
            Some(started + Duration::from_millis(100))
        );
        throttle.elapsed(started + Duration::from_millis(99));
        assert!(received.take().is_empty());
        throttle.elapsed(started + Duration::from_millis(100));
        assert_eq!(received.take(), ["latest"]);
        assert_eq!(throttle.deadline(), None);
        throttle.elapsed(started + Duration::from_millis(150));
        assert!(received.take().is_empty());
        throttle.submit("new leading", started + Duration::from_millis(200));
        assert_eq!(received.take(), ["new leading"]);
    }
}
