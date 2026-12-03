use std::sync::Arc;

use gpui::{App, Font, Pixels, font, px};
use theme::{
    Appearance, DEFAULT_DARK_THEME, DEFAULT_LIGHT_THEME, GlobalTheme, LoadThemes, ThemeRegistry,
    ThemeSettingsProvider, UiDensity,
};

/// The settings the app starts with: the design's 16px UI size at the default
/// density, so a test measures what a user sees.
struct DefaultSettings {
    ui_font: Font,
    buffer_font: Font,
}

impl ThemeSettingsProvider for DefaultSettings {
    fn ui_font<'a>(&'a self, _cx: &'a App) -> &'a Font {
        &self.ui_font
    }

    fn buffer_font<'a>(&'a self, _cx: &'a App) -> &'a Font {
        &self.buffer_font
    }

    fn ui_font_size(&self, _cx: &App) -> Pixels {
        px(16.)
    }

    fn buffer_font_size(&self, _cx: &App) -> Pixels {
        px(13.)
    }

    fn ui_density(&self, _cx: &App) -> UiDensity {
        UiDensity::Default
    }
}

/// Sets the active theme to the base Zode theme of `appearance`, so a test can
/// read a component's colours in both Dark and Light.
pub(crate) fn use_appearance(cx: &mut App, appearance: Appearance) {
    theme::init(LoadThemes::JustBase, cx);
    theme::set_theme_settings_provider(
        Box::new(DefaultSettings {
            ui_font: font("Inter"),
            buffer_font: font("JetBrains Mono"),
        }),
        cx,
    );
    let name = match appearance {
        Appearance::Dark => DEFAULT_DARK_THEME,
        Appearance::Light => DEFAULT_LIGHT_THEME,
    };
    let theme = ThemeRegistry::global(cx)
        .get(name)
        .expect("the base themes are registered by theme::init");
    GlobalTheme::update_theme(cx, Arc::new((*theme).clone()));
}

pub(crate) const APPEARANCES: [Appearance; 2] = [Appearance::Dark, Appearance::Light];
