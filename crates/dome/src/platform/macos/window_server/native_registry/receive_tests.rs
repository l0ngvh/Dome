use super::tests::{acquire, observed_window, server_with_services};
use super::*;
use crate::platform::macos::appkit::{ApplicationObservation, SimulatedNativeServices};
use crate::platform::macos::window_server::{NativeEvent, SimulatedWindowServer};
use dome_core::PixelRect;
use std::time::Duration;

fn services() -> SimulatedNativeServices {
    let services = SimulatedNativeServices::new();
    services.set_applications(vec![ApplicationObservation {
        pid: -41,
        visible: true,
        name: Some("Editor".into()),
        bundle_id: None,
    }]);
    services
}

#[tokio::test(flavor = "current_thread")]
async fn application_window_hint_retires_before_attribute_reads_and_retains_on_failures() {
    for outcome in ["closed", "failed", "unavailable"] {
        let id = WindowHandle::new(41);
        let services = services();
        services.set_current_native_windows(if outcome == "closed" {
            Some(HashMap::new())
        } else {
            None
        });
        let (server, mut notifications) = server_with_services(services);
        let windows = SimulatedWindowServer::new(&[(id, PixelRect::new(10, 20, 300, 200))]);
        acquire(&server, 41, &windows);
        notifications.try_recv().unwrap();
        let mut reads = server
            .applications
            .lock()
            .unwrap()
            .register_controlled_reads(-41);
        let acquisition = tokio::task::LocalSet::new();
        acquisition
            .run_until(async {
                server
                    .receive(NativeEvent::AppWindowsChanged { pid: -41 })
                    .await;
                assert_eq!(server.contains_window(id), outcome != "closed");
                if outcome == "closed" {
                    assert!(matches!(
                        notifications.try_recv(),
                        Ok(WindowNotification::WindowRemoved(removed)) if removed == id
                    ));
                    let discovery = tokio::time::timeout(Duration::from_secs(1), reads.recv())
                        .await
                        .unwrap()
                        .unwrap();
                    assert!(discovery.ids.is_empty());
                    assert!(notifications.try_recv().is_err());
                    // A stale discovery reply must not undo complete membership removal.
                    assert!(
                        discovery
                            .reply
                            .send(Ok(Some(NativeAppObservation {
                                pid: -41,
                                listed: vec![observed_window(41, -41, "Closed")],
                                requested: HashMap::new(),
                                requested_ids: discovery.ids,
                                invalid: vec![],
                            })))
                            .is_ok()
                    );
                }
                let read = tokio::time::timeout(Duration::from_secs(1), reads.recv())
                    .await
                    .unwrap()
                    .unwrap();
                assert!(notifications.try_recv().is_err());
                let reply = match outcome {
                    "closed" => {
                        assert!(read.ids.is_empty(), "retirement precedes attribute reads");
                        Ok(Some(NativeAppObservation {
                            pid: -41,
                            listed: vec![],
                            requested: HashMap::new(),
                            requested_ids: read.ids,
                            invalid: vec![],
                        }))
                    }
                    "failed" => {
                        assert_eq!(read.ids, [41]);
                        Err(anyhow::anyhow!("Accessibility inventory failed"))
                    }
                    "unavailable" => {
                        assert_eq!(read.ids, [41]);
                        Ok(None)
                    }
                    _ => unreachable!(),
                };
                assert!(read.reply.send(reply).is_ok());
            })
            .await;
        tokio::time::timeout(Duration::from_secs(1), acquisition)
            .await
            .expect("native reads complete after their held replies");
        if outcome == "closed" {
            let WindowNotification::AppWindows(observation) = notifications.try_recv().unwrap()
            else {
                panic!("expected completed empty attribute inventory");
            };
            assert!(observation.listed.is_empty());
            assert!(observation.requested_ids.is_empty());
        }
        assert!(notifications.try_recv().is_err(), "{outcome}");
        assert_eq!(server.contains_window(id), outcome != "closed");
        assert!(
            windows.exists(id),
            "retirement never closes the external window"
        );
        server.close_applications().unwrap();
    }
}

#[tokio::test(flavor = "current_thread")]
async fn discovery_resamples_membership_after_held_accessibility_reply() {
    for outcome in ["current", "absent", "different_owner", "failed"] {
        let services = services();
        services.set_current_native_windows(Some(HashMap::from([(41, -41), (42, -41)])));
        let (server, mut notifications) = server_with_services(services.clone());
        let id = WindowHandle::new(41);
        let windows = SimulatedWindowServer::new(&[(id, PixelRect::new(10, 20, 300, 200))]);
        windows.set_title(id, Some("Original application".into()));
        acquire(&server, 41, &windows);
        notifications.try_recv().unwrap();
        let mut reads = server
            .applications
            .lock()
            .unwrap()
            .register_controlled_reads(-41);
        let acquisition = tokio::task::LocalSet::new();
        acquisition
            .run_until(async {
                server
                    .receive(NativeEvent::AppWindowsChanged { pid: -41 })
                    .await;
                let discovery = tokio::time::timeout(Duration::from_secs(1), reads.recv())
                    .await
                    .unwrap()
                    .unwrap();
                assert!(discovery.ids.is_empty());
                let attributes = tokio::time::timeout(Duration::from_secs(1), reads.recv())
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(attributes.ids, [41]);
                assert!(!server.contains_window(WindowHandle::new(42)));
                assert!(notifications.try_recv().is_err());
                services.set_current_native_windows(match outcome {
                    "current" => Some(HashMap::from([(41, -41), (42, -41)])),
                    "absent" => Some(HashMap::from([(41, -41)])),
                    "different_owner" => Some(HashMap::from([(41, -41), (42, -42)])),
                    "failed" => None,
                    _ => unreachable!(),
                });
                assert!(
                    discovery
                        .reply
                        .send(Ok(Some(NativeAppObservation {
                            pid: -41,
                            listed: vec![
                                observed_window(41, -41, "New read"),
                                observed_window(42, -41, "Discovered"),
                            ],
                            requested: HashMap::new(),
                            requested_ids: discovery.ids,
                            invalid: vec![],
                        })))
                        .is_ok()
                );
                assert!(attributes.reply.send(Ok(None)).is_ok());
            })
            .await;
        tokio::time::timeout(Duration::from_secs(1), acquisition)
            .await
            .expect("discovery completes after held replies");
        assert_eq!(
            server.contains_window(WindowHandle::new(42)),
            outcome == "current"
        );
        assert_eq!(
            server.read_title(id).await,
            Some(Some("Original application".into())),
            "discovery retains the original operation handle"
        );
        let mut acquired = Vec::new();
        while let Ok(notification) = notifications.try_recv() {
            let WindowNotification::Acquired(window) = notification else {
                panic!("unexpected discovery notification");
            };
            acquired.push(window.id);
        }
        let expected = match outcome {
            "current" => vec![id, WindowHandle::new(42)],
            "failed" => vec![],
            _ => vec![id],
        };
        assert_eq!(acquired, expected, "{outcome}");
        server.close_applications().unwrap();
    }
}
