use std::sync::Arc;

use egui::{Context, FontData, FontDefinitions, FontFamily, FontId, TextStyle};

#[cfg(target_os = "macos")]
use crate::platform::macos::overlays::{Renderer, resolve_system_font};
#[cfg(target_os = "windows")]
use crate::platform::windows::overlays::{Renderer, resolve_system_font};

use crate::theme::{Flavor, Theme, apply_catppuccin};
use dome_core::font::FontConfig;
use dome_core::{Physical, Size};

pub(crate) struct OverlayRenderer {
    renderer: Renderer,
    #[cfg(target_os = "macos")]
    style: OverlayStyle,
    #[cfg(target_os = "macos")]
    callback: Option<Arc<egui::DeferredViewportUiCallback>>,
}

pub(crate) struct OverlayStyle {
    flavor: Flavor,
    font: FontConfig,
}

impl OverlayRenderer {
    pub(crate) fn new(renderer: Renderer, flavor: Flavor, font: &FontConfig) -> Self {
        let context = renderer.context().clone();
        #[cfg(target_os = "macos")]
        let style = OverlayStyle::new(&context, flavor, font);
        #[cfg(target_os = "windows")]
        renderer
            .style()
            .borrow_mut()
            .get_or_insert_with(|| OverlayStyle::new(&context, flavor, font));
        Self {
            renderer,
            #[cfg(target_os = "macos")]
            style,
            #[cfg(target_os = "macos")]
            callback: None,
        }
    }

    pub(crate) fn resize(&mut self, scale: f32, size: Size<Physical>) {
        self.renderer.resize(scale, size);
    }

    pub(crate) fn set_input_size(&mut self, size: Size<Physical>) {
        self.renderer.set_input_size(size);
    }

    pub(crate) fn theme(&self) -> Theme {
        #[cfg(target_os = "macos")]
        let flavor = self.style.flavor;
        #[cfg(target_os = "windows")]
        let flavor = self
            .renderer
            .style()
            .borrow()
            .as_ref()
            .expect("overlay style initialized")
            .flavor;
        Theme::from_flavor(flavor)
    }

    pub(crate) fn set_theme(&mut self, flavor: Flavor) {
        let context = self.renderer.context().clone();
        #[cfg(target_os = "macos")]
        self.style.set_theme(&context, flavor);
        #[cfg(target_os = "windows")]
        if self
            .renderer
            .style()
            .borrow_mut()
            .as_mut()
            .expect("overlay style initialized")
            .set_theme(&context, flavor)
        {
            self.renderer.mark_all_dirty();
        }
    }

    pub(crate) fn set_font(&mut self, font: &FontConfig) {
        let context = self.renderer.context().clone();
        #[cfg(target_os = "macos")]
        self.style.set_font(&context, font);
        #[cfg(target_os = "windows")]
        if self
            .renderer
            .style()
            .borrow_mut()
            .as_mut()
            .expect("overlay style initialized")
            .set_font(&context, font)
        {
            self.renderer.mark_all_dirty();
        }
    }

    pub(crate) fn set_callback(&mut self, callback: Arc<egui::DeferredViewportUiCallback>) {
        #[cfg(target_os = "macos")]
        {
            self.callback = Some(callback);
        }
        #[cfg(target_os = "windows")]
        self.renderer.set_callback(callback);
    }

    pub(crate) fn process_callback(&mut self, scale: f32, events: Vec<egui::Event>) {
        #[cfg(target_os = "macos")]
        {
            let callback = self
                .callback
                .as_ref()
                .expect("tab callback initialized")
                .clone();
            self.renderer.process(scale, events, move |ui| callback(ui));
        }
        #[cfg(target_os = "windows")]
        self.renderer.process(scale, events);
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn child(&self) -> &Renderer {
        &self.renderer
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn mark_dirty(&self) {
        self.renderer.mark_dirty();
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn retire(&mut self) {
        self.renderer.retire();
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn present(&mut self) {
        self.renderer.present();
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn process<R>(&mut self, scale: f32, paint: impl FnMut(&mut egui::Ui) -> R) -> R {
        self.renderer.process(scale, Vec::new(), paint)
    }
}

impl OverlayStyle {
    fn new(context: &Context, flavor: Flavor, font: &FontConfig) -> Self {
        context.global_style_mut(|style| style.interaction.selectable_labels = false);
        apply_catppuccin(context, flavor);
        if let Some(family) = font.family.as_deref() {
            install_family(context, family);
        }
        context.global_style_mut(|style| {
            style.text_styles.insert(
                TextStyle::Body,
                FontId::new(font.size, FontFamily::Proportional),
            );
        });
        Self {
            flavor,
            font: font.clone(),
        }
    }

    fn set_theme(&mut self, context: &Context, flavor: Flavor) -> bool {
        if self.flavor == flavor {
            return false;
        }
        apply_catppuccin(context, flavor);
        self.flavor = flavor;
        true
    }

    fn set_font(&mut self, context: &Context, font: &FontConfig) -> bool {
        if self.font == *font {
            return false;
        }
        if self.font.family != font.family
            && let Some(family) = font.family.as_deref()
        {
            install_family(context, family);
        }
        context.global_style_mut(|style| {
            style.text_styles.insert(
                TextStyle::Body,
                FontId::new(font.size, FontFamily::Proportional),
            );
        });
        self.font = font.clone();
        true
    }
}

fn install_family(context: &Context, family: &str) {
    match resolve_system_font(family) {
        Ok(bytes) => install_fonts(bytes, context),
        Err(error) => {
            tracing::warn!(operation = "install_font", family = %family, error = %error, "Font resolution failed, keeping current fonts")
        }
    }
}

fn install_fonts(bytes: Vec<u8>, context: &Context) {
    let mut definitions = FontDefinitions::default();
    let key = "user_font".to_string();
    definitions
        .font_data
        .insert(key.clone(), Arc::new(FontData::from_owned(bytes)));
    definitions
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .push(key);
    context.set_fonts(definitions);
}
