use crate::WindowHandle;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct WindowLabels(BTreeMap<WindowHandle, String>);

impl WindowLabels {
    pub fn insert(&mut self, label: &str) -> WindowHandle {
        assert!(
            !self.0.values().any(|existing| existing == label),
            "test windows need distinct labels, use window(title).label(label) for duplicate titles"
        );
        let id = WindowHandle::new(self.0.len().try_into().unwrap());
        self.0.insert(id, label.to_owned());
        id
    }

    pub fn entries(&self) -> &BTreeMap<WindowHandle, String> {
        &self.0
    }
}
