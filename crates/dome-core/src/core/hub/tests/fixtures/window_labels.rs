use crate::WindowHandle;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct WindowLabels(BTreeMap<WindowHandle, String>);

impl WindowLabels {
    pub fn insert(&mut self, label: &str) -> WindowHandle {
        let id = WindowHandle::new(self.0.len().try_into().unwrap());
        self.insert_as(id, label);
        id
    }

    pub fn insert_as(&mut self, id: WindowHandle, label: &str) {
        self.0.remove(&id);
        assert!(
            !self.0.values().any(|existing| existing == label),
            "test windows need distinct labels, use window(title).label(label) for duplicate titles"
        );
        self.0.insert(id, label.to_owned());
    }

    pub fn entries(&self) -> &BTreeMap<WindowHandle, String> {
        &self.0
    }
}
