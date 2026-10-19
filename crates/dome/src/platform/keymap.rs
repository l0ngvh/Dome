use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;

use tracing::Instrument;
use tracing::instrument::Instrumented;

use crate::config::{BASE_MODE, KeymapEffects, Keystroke};

/// Holds bound keystrokes without their functions, because this view has to
/// stay `Send` and an `mlua::Function` is not.
#[derive(Debug, Clone)]
pub(super) struct KeymapView {
    bound: HashMap<String, HashSet<Keystroke>>,
    active_mode: String,
}

impl KeymapView {
    pub(super) fn new() -> Self {
        Self {
            bound: HashMap::new(),
            active_mode: BASE_MODE.to_string(),
        }
    }

    pub(super) fn resolve(&self, keystroke: &Keystroke) -> Option<&str> {
        let (name, keystrokes) = match self.bound.get_key_value(&self.active_mode) {
            Some(entry) => entry,
            None => self.bound.get_key_value(BASE_MODE)?,
        };
        keystrokes.contains(keystroke).then_some(name.as_str())
    }

    fn switch_mode(&mut self, name: &str) {
        if self.bound.contains_key(name) {
            tracing::debug!(prior_mode = %self.active_mode, mode = name, "Keymap mode selected");
            self.active_mode = name.to_string();
        } else {
            tracing::warn!(mode = name, prior_mode = %self.active_mode, "Unknown mode, staying in current mode");
        }
    }

    /// Preserves `active_mode`.
    fn update_keymaps(&mut self, keymaps: HashMap<String, HashSet<Keystroke>>) {
        self.bound = keymaps;
        if self.active_mode != BASE_MODE && !self.bound.contains_key(&self.active_mode) {
            tracing::warn!(mode = %self.active_mode, base = BASE_MODE,
                fallback_available = self.bound.contains_key(BASE_MODE),
                "Active mode missing from updated keymaps, resolving through the base mode");
        }
    }
}

pub(super) struct KeymapPublisher {
    view: KeymapView,
    tx: Sender<Instrumented<KeymapView>>,
}

impl KeymapPublisher {
    pub(super) fn new(view: KeymapView, tx: Sender<Instrumented<KeymapView>>) -> Self {
        Self { view, tx }
    }
}

impl KeymapEffects for KeymapPublisher {
    fn switch_mode(&mut self, name: &str) {
        self.view.switch_mode(name);
        if self.tx.send(self.view.clone().in_current_span()).is_err() {
            tracing::warn!(mode = %self.view.active_mode, "Keymap mode publication failed");
        }
    }

    fn update_keymaps(&mut self, keymaps: HashMap<String, HashSet<Keystroke>>) {
        self.view.update_keymaps(keymaps);
        if self.tx.send(self.view.clone().in_current_span()).is_err() {
            tracing::warn!("Keymaps publication failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    #[test]
    fn switching_to_custom_mode_excludes_base_only_keystrokes() {
        let (mut publisher, receiver) = publisher();
        publisher.update_keymaps(bindings(&[
            (BASE_MODE, &["meta+h", "meta+j"]),
            ("resize", &["meta+j", "meta+k"]),
        ]));
        assert_eq!(
            receiver
                .try_recv()
                .unwrap()
                .into_inner()
                .resolve(&keystroke("meta+h")),
            Some(BASE_MODE)
        );
        publisher.switch_mode("resize");
        let active = receiver.try_recv().unwrap().into_inner();
        assert_eq!(active.resolve(&keystroke("meta+h")), None);
        assert_eq!(active.resolve(&keystroke("meta+j")), Some("resize"));
        assert_eq!(active.resolve(&keystroke("meta+k")), Some("resize"));
    }

    #[test]
    fn switching_to_empty_mode_resolves_no_published_keystrokes() {
        let (mut publisher, receiver) = publisher();
        publisher.update_keymaps(bindings(&[
            (BASE_MODE, &["meta+h"]),
            ("resize", &["meta+j"]),
            ("paused", &[]),
        ]));
        assert_eq!(
            receiver
                .try_recv()
                .unwrap()
                .into_inner()
                .resolve(&keystroke("meta+h")),
            Some(BASE_MODE)
        );
        publisher.switch_mode("paused");
        let active = receiver.try_recv().unwrap().into_inner();
        for text in ["meta+h", "meta+j", "meta+k"] {
            assert_eq!(active.resolve(&keystroke(text)), None);
        }
    }

    #[test]
    fn switching_to_unknown_mode_preserves_current_resolution() {
        let (mut publisher, receiver) = publisher();
        publisher.update_keymaps(bindings(&[
            (BASE_MODE, &["meta+h"]),
            ("resize", &["meta+j"]),
        ]));
        assert_eq!(
            receiver
                .try_recv()
                .unwrap()
                .into_inner()
                .resolve(&keystroke("meta+h")),
            Some(BASE_MODE)
        );
        publisher.switch_mode("resize");
        assert_eq!(
            receiver
                .try_recv()
                .unwrap()
                .into_inner()
                .resolve(&keystroke("meta+j")),
            Some("resize")
        );
        publisher.switch_mode("unknown");
        let active = receiver.try_recv().unwrap().into_inner();
        assert_eq!(active.resolve(&keystroke("meta+j")), Some("resize"));
        assert_eq!(active.resolve(&keystroke("meta+h")), None);
    }

    #[test]
    fn replacing_bindings_removes_old_keystrokes_and_preserves_surviving_active_modes() {
        for active_mode in ["resize", "paused"] {
            let (mut publisher, receiver) = publisher();
            publisher.update_keymaps(bindings(&[
                (BASE_MODE, &["meta+h"]),
                ("resize", &["meta+j"]),
                ("paused", &[]),
            ]));
            assert_eq!(
                receiver
                    .try_recv()
                    .unwrap()
                    .into_inner()
                    .resolve(&keystroke("meta+h")),
                Some(BASE_MODE)
            );
            publisher.switch_mode(active_mode);
            let before = receiver.try_recv().unwrap().into_inner();
            assert_eq!(
                before.resolve(&keystroke("meta+j")),
                (active_mode == "resize").then_some("resize")
            );
            publisher.update_keymaps(bindings(&[
                (BASE_MODE, &["meta+l"]),
                ("resize", &["meta+k"]),
                ("paused", &[]),
            ]));
            let after = receiver.try_recv().unwrap().into_inner();
            for removed_or_base in ["meta+h", "meta+j", "meta+l"] {
                assert_eq!(after.resolve(&keystroke(removed_or_base)), None);
            }
            assert_eq!(
                after.resolve(&keystroke("meta+k")),
                (active_mode == "resize").then_some("resize")
            );
        }
    }

    #[test]
    fn removing_active_mode_resolves_against_new_base_bindings() {
        let (mut publisher, receiver) = publisher();
        publisher.update_keymaps(bindings(&[
            (BASE_MODE, &["meta+h"]),
            ("resize", &["meta+j"]),
        ]));
        assert_eq!(
            receiver
                .try_recv()
                .unwrap()
                .into_inner()
                .resolve(&keystroke("meta+h")),
            Some(BASE_MODE)
        );
        publisher.switch_mode("resize");
        assert_eq!(
            receiver
                .try_recv()
                .unwrap()
                .into_inner()
                .resolve(&keystroke("meta+j")),
            Some("resize")
        );
        publisher.update_keymaps(bindings(&[(BASE_MODE, &["meta+k"])]));
        let after = receiver.try_recv().unwrap().into_inner();
        assert_eq!(after.resolve(&keystroke("meta+h")), None);
        assert_eq!(after.resolve(&keystroke("meta+j")), None);
        assert_eq!(after.resolve(&keystroke("meta+k")), Some(BASE_MODE));
    }

    fn bindings(entries: &[(&str, &[&str])]) -> HashMap<String, HashSet<Keystroke>> {
        entries
            .iter()
            .map(|(name, keystrokes)| {
                (
                    (*name).to_owned(),
                    keystrokes.iter().map(|text| keystroke(text)).collect(),
                )
            })
            .collect()
    }

    fn keystroke(text: &str) -> Keystroke {
        text.parse().unwrap()
    }

    fn publisher() -> (KeymapPublisher, Receiver<Instrumented<KeymapView>>) {
        let (sender, receiver) = channel();
        (KeymapPublisher::new(KeymapView::new(), sender), receiver)
    }
}
