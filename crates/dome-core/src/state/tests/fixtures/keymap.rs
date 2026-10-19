use std::collections::{HashMap, HashSet};

use crate::config::Keystroke;
use crate::config::lua::KeymapEffects;

#[derive(Default)]
pub struct RecordingKeymap {
    pub switched: Vec<String>,
    pub bound: HashMap<String, HashSet<Keystroke>>,
    pub publications: usize,
}

impl RecordingKeymap {
    pub fn published(&self) -> Vec<String> {
        let mut published: Vec<String> = self
            .bound
            .iter()
            .flat_map(|(mode, bindings)| {
                bindings
                    .iter()
                    .map(move |keystroke| format!("{mode} {keystroke}"))
            })
            .collect();
        published.sort();
        published
    }
}

impl KeymapEffects for std::rc::Rc<std::cell::RefCell<RecordingKeymap>> {
    fn switch_mode(&mut self, name: &str) {
        self.borrow_mut().switched.push(name.to_string());
    }
    fn update_keymaps(&mut self, keymaps: HashMap<String, HashSet<Keystroke>>) {
        let mut keymap = self.borrow_mut();
        keymap.bound = keymaps;
        keymap.publications += 1;
    }
}
