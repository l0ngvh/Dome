use std::sync::Arc;

use egui::{Context, FontData, FontDefinitions, FontFamily, FontId, TextStyle};

#[cfg(target_os = "macos")]
use crate::platform::macos::overlays::resolve_system_font;
#[cfg(target_os = "windows")]
use crate::platform::windows::overlays::resolve_system_font;

use crate::theme::{Flavor, Theme, apply_catppuccin};
use dome_core::font::FontConfig;

/// Theme and font installed into one egui context.
pub(super) struct OverlayStyle {
    flavor: Flavor,
    font: FontConfig,
}

impl OverlayStyle {
    pub(super) fn new(context: &Context, flavor: Flavor, font: &FontConfig) -> Self {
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

    pub(super) fn theme(&self) -> Theme {
        Theme::from_flavor(self.flavor)
    }

    pub(super) fn set_theme(&mut self, context: &Context, flavor: Flavor) -> bool {
        if self.flavor == flavor {
            return false;
        }
        apply_catppuccin(context, flavor);
        self.flavor = flavor;
        true
    }

    pub(super) fn set_font(&mut self, context: &Context, font: &FontConfig) -> bool {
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
