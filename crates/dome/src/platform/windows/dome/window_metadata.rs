use crate::platform::windows::window_server::WindowMetadata;
use dome_core::{WindowMatcher, pattern_matches};

impl dome_core::WindowMetadata for WindowMetadata {
    fn app_name(&self) -> Option<String> {
        self.app_name
            .clone()
            .or_else(|| Some(display_from_process(&self.process)))
    }
    fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }
    fn executable_path(&self) -> Option<String> {
        self.process_path.clone()
    }
    fn set_title(&mut self, title: String) {
        self.title = Some(title);
    }
    fn clone_box(&self) -> Box<dyn dome_core::WindowMetadata> {
        Box::new(self.clone())
    }

    fn hook_fields(&self) -> dome_core::WindowHookFields {
        dome_core::WindowHookFields {
            title: self.title.clone(),
            application: self.app_name(),
            platform: Some(dome_core::WindowHookPlatformFields::Windows {
                process: self.process.clone(),
                process_path: self.process_path.clone(),
                class: self.class.clone(),
                aumid: self.aumid.clone(),
                style: self.style,
                ex_style: self.ex_style,
                is_owned: self.is_owned,
            }),
        }
    }

    fn matches_window_matcher(&self, matcher: &WindowMatcher) -> bool {
        let app = self.app_name.as_deref();
        let title = self.title.as_deref();
        let class = self.class.as_deref();
        let aumid = self.aumid.as_deref();

        if let Some(p) = matcher.process.as_deref()
            && !pattern_matches(p, &self.process)
        {
            return false;
        }
        if let Some(p) = matcher.title.as_deref()
            && !title.is_some_and(|t| pattern_matches(p, t))
        {
            return false;
        }
        if let Some(p) = matcher.class.as_deref()
            && !class.is_some_and(|c| pattern_matches(p, c))
        {
            return false;
        }
        if let Some(p) = matcher.aumid.as_deref()
            && !aumid.is_some_and(|a| pattern_matches(p, a))
        {
            return false;
        }
        if let Some(p) = matcher.app.as_deref()
            && !app.is_some_and(|a| pattern_matches(p, a))
        {
            return false;
        }
        matcher.app.is_some()
            || matcher.process.is_some()
            || matcher.title.is_some()
            || matcher.class.is_some()
            || matcher.aumid.is_some()
    }

    fn to_window_matcher(&self) -> WindowMatcher {
        WindowMatcher {
            app: self.app_name.clone(),
            process: Some(self.process.clone()),
            title: self.title.clone(),
            class: self.class.clone(),
            aumid: self.aumid.clone(),
            ..Default::default()
        }
    }
}

fn display_from_process(process: &str) -> String {
    process.strip_suffix(".exe").unwrap_or(process).to_string()
}
