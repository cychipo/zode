#![deny(missing_docs)]

//! # Theme Settings
//!
//! This crate provides theme settings integration for Zode,
//! bridging the theme system with the settings infrastructure.

mod schema;
mod settings;
mod window_effects;

use std::sync::Arc;

use ::settings::{IntoGpui, Settings, SettingsStore};
use anyhow::{Context as _, Result};
use gpui::{App, Font, HighlightStyle, Pixels, Refineable, px};
use gpui_util::ResultExt;
use theme::{
    AccentColors, Appearance, AppearanceContent, GlobalTheme, LoadThemes, PlayerColor,
    PlayerColors, StatusColors, SyntaxTheme, SystemAppearance, SystemColors, Theme, ThemeColors,
    ThemeFamily, ThemeRegistry, ThemeSettingsProvider, ThemeStyles, default_color_scales,
    try_parse_color,
};

pub use crate::schema::{
    FontStyleContent, FontWeightContent, HighlightStyleContent, StatusColorsContent,
    ThemeColorsContent, ThemeContent, ThemeFamilyContent, ThemeStyleContent,
    WindowBackgroundContent, status_colors_refinement, syntax_overrides, theme_colors_refinement,
};
pub use crate::settings::GLASS_OPACITY;
use crate::settings::adjust_buffer_font_size;
pub use crate::settings::{
    BufferLineHeight, FontFamilyName, IconThemeName, IconThemeSelection, ThemeAppearanceMode,
    ThemeName, ThemeSelection, ThemeSettings, adjust_ui_font_size, adjusted_font_size,
    appearance_to_mode, clamp_font_size, default_theme, observe_buffer_font_size_adjustment,
    observe_ui_font_size_adjustment, reset_buffer_font_size, reset_ui_font_size, set_icon_theme,
    set_mode, set_theme_mode, setup_ui_font, ui_font_and_size,
};
pub use theme::UiDensity;
pub use window_effects::{WindowEffects, apply_window_effects};

struct ThemeSettingsProviderImpl;

impl ThemeSettingsProvider for ThemeSettingsProviderImpl {
    fn ui_font<'a>(&'a self, cx: &'a App) -> &'a Font {
        &ThemeSettings::get_global(cx).ui_font
    }

    fn buffer_font<'a>(&'a self, cx: &'a App) -> &'a Font {
        &ThemeSettings::get_global(cx).buffer_font
    }

    fn data_font<'a>(&'a self, cx: &'a App) -> &'a Font {
        &ThemeSettings::get_global(cx).data_font
    }

    fn ui_font_size(&self, cx: &App) -> Pixels {
        ThemeSettings::get_global(cx).ui_font_size(cx)
    }

    fn buffer_font_size(&self, cx: &App) -> Pixels {
        ThemeSettings::get_global(cx).buffer_font_size(cx)
    }

    fn ui_density(&self, cx: &App) -> UiDensity {
        ThemeSettings::get_global(cx).ui_density
    }
}

/// Initialize the theme system with settings integration.
///
/// This is the full initialization for the application. It calls [`theme::init`]
/// and then wires up settings observation for theme/font changes.
pub fn init(themes_to_load: LoadThemes, cx: &mut App) {
    let load_bundled = matches!(&themes_to_load, LoadThemes::All(_));

    theme::init(themes_to_load, cx);
    theme::set_theme_settings_provider(Box::new(ThemeSettingsProviderImpl), cx);

    if load_bundled {
        let registry = ThemeRegistry::global(cx);
        load_bundled_themes(&registry);
    }

    let theme = configured_theme(cx);
    GlobalTheme::update_theme(cx, theme);
    let icon_theme = configured_icon_theme(cx);
    GlobalTheme::update_icon_theme(cx, icon_theme);

    let settings = ThemeSettings::get_global(cx);

    let mut prev_buffer_font_size_settings = settings.buffer_font_size_settings();
    let mut prev_ui_font_size_settings = settings.ui_font_size_settings();
    let mut prev_theme_name = settings.theme.name(SystemAppearance::global(cx).0);
    let mut prev_icon_theme_name = settings.icon_theme.name(SystemAppearance::global(cx).0);
    // The window's opacity, blur and image are applied to the theme too, so
    // changing one has to rebuild it like changing the theme does. So is the
    // window background from the overrides. The colour overrides are not
    // compared: they change nothing.
    let mut prev_window_effects = settings.window_effects();
    let mut prev_window_background_overrides = settings.window_background_overrides();
    // Nothing that draws with the data font observes settings, so a change to
    // it only shows when the windows are drawn again.
    let mut prev_data_font = settings.data_font.clone();

    cx.observe_global::<SettingsStore>(move |cx| {
        let settings = ThemeSettings::get_global(cx);

        let buffer_font_size_settings = settings.buffer_font_size_settings();
        let ui_font_size_settings = settings.ui_font_size_settings();
        let theme_name = settings.theme.name(SystemAppearance::global(cx).0);
        let icon_theme_name = settings.icon_theme.name(SystemAppearance::global(cx).0);
        let window_effects = settings.window_effects();
        let window_background_overrides = settings.window_background_overrides();
        let data_font_changed = settings.data_font != prev_data_font;
        if data_font_changed {
            prev_data_font = settings.data_font.clone();
        }

        if buffer_font_size_settings != prev_buffer_font_size_settings {
            prev_buffer_font_size_settings = buffer_font_size_settings;
            reset_buffer_font_size(cx);
        }

        if ui_font_size_settings != prev_ui_font_size_settings {
            prev_ui_font_size_settings = ui_font_size_settings;
            reset_ui_font_size(cx);
        }

        if theme_name != prev_theme_name
            || window_effects != prev_window_effects
            || window_background_overrides != prev_window_background_overrides
        {
            prev_theme_name = theme_name;
            prev_window_effects = window_effects;
            prev_window_background_overrides = window_background_overrides;
            reload_theme(cx);
        }

        if icon_theme_name != prev_icon_theme_name {
            prev_icon_theme_name = icon_theme_name;
            reload_icon_theme(cx);
        }

        if data_font_changed {
            cx.refresh_windows();
        }
    })
    .detach();
}

fn configured_theme(cx: &mut App) -> Arc<Theme> {
    let themes = ThemeRegistry::default_global(cx);
    let theme_settings = ThemeSettings::get_global(cx);
    let system_appearance = SystemAppearance::global(cx);

    let theme_name = theme_settings.theme.name(*system_appearance);

    // A name that is not one of the two bundled themes is a stale setting, not
    // an error: it resolves to the theme of the chosen mode.
    let theme = themes.find(&theme_name.0).or_else(|| {
        themes
            .get_for_appearance(theme_settings.theme.appearance(*system_appearance))
            .log_err()
    });
    let theme = theme.unwrap_or_else(|| GlobalTheme::theme(cx).clone());
    theme_settings.apply_theme_overrides(theme)
}

/// The icon set made for the surface the active theme draws.
///
/// The `icon_theme` setting is not read: the registry serves one icon theme
/// whatever it names (see [`ThemeRegistry::get_icon_theme`]). What varies is the
/// appearance, and that is the theme's, not the system's — a Zode Light window
/// on a dark desktop needs the light set.
fn configured_icon_theme(cx: &mut App) -> Arc<theme::IconTheme> {
    let appearance = GlobalTheme::theme(cx).appearance;
    ThemeRegistry::default_global(cx).icon_theme_for_appearance(appearance)
}

/// Reloads the current theme from settings, and the icons with it: the icon set
/// follows the theme's appearance, so a theme change can change it.
pub fn reload_theme(cx: &mut App) {
    let theme = configured_theme(cx);
    GlobalTheme::update_theme(cx, theme);
    let icon_theme = configured_icon_theme(cx);
    GlobalTheme::update_icon_theme(cx, icon_theme);
    cx.refresh_windows();
}

/// Reloads the current icon theme for the active theme's appearance.
pub fn reload_icon_theme(cx: &mut App) {
    let icon_theme = configured_icon_theme(cx);
    GlobalTheme::update_icon_theme(cx, icon_theme);
    cx.refresh_windows();
}

/// Loads the themes bundled with the Zode binary into the registry.
pub fn load_bundled_themes(registry: &ThemeRegistry) {
    let theme_paths = registry
        .assets()
        .list("themes/")
        .expect("failed to list theme assets")
        .into_iter()
        .filter(|path| path.ends_with(".json"));

    for path in theme_paths {
        let Some(theme) = registry.assets().load(&path).log_err().flatten() else {
            continue;
        };

        let Some(theme_family) = serde_json::from_slice(&theme)
            .with_context(|| format!("failed to parse theme at path \"{path}\""))
            .log_err()
        else {
            continue;
        };

        let refined = refine_theme_family(theme_family);
        registry.insert_theme_families([refined]);
    }
}

/// Accepts a user theme and adds nothing to the registry.
///
/// Zode has two themes. A theme from an extension or the themes folder is still
/// parsed, so a malformed file reports an error as it always did, but it is not
/// registered.
pub fn load_user_theme(_registry: &ThemeRegistry, bytes: &[u8]) -> Result<()> {
    static NOTICE: std::sync::Once = std::sync::Once::new();

    let theme = deserialize_user_theme(bytes)?;
    NOTICE.call_once(|| {
        log::debug!(
            "ignoring user theme {:?}: Zode ships two fixed themes",
            theme.name
        );
    });
    Ok(())
}

/// Deserializes a user theme from the given bytes.
pub fn deserialize_user_theme(bytes: &[u8]) -> Result<ThemeFamilyContent> {
    let theme_family: ThemeFamilyContent = serde_json_lenient::from_slice(bytes)?;

    for theme in &theme_family.themes {
        if theme
            .style
            .colors
            .deprecated_scrollbar_thumb_background
            .is_some()
        {
            log::warn!(
                r#"Theme "{theme_name}" is using a deprecated style property: scrollbar_thumb.background. Use `scrollbar.thumb.background` instead."#,
                theme_name = theme.name
            )
        }
    }

    Ok(theme_family)
}

/// Refines a [`ThemeFamilyContent`] and its [`ThemeContent`]s into a [`ThemeFamily`].
pub fn refine_theme_family(theme_family_content: ThemeFamilyContent) -> ThemeFamily {
    let id = uuid::Uuid::new_v4().to_string();
    let name = theme_family_content.name.clone();
    let author = theme_family_content.author.clone();

    let themes: Vec<Theme> = theme_family_content
        .themes
        .iter()
        .map(|theme_content| refine_theme(theme_content))
        .collect();

    ThemeFamily {
        id,
        name: name.into(),
        author: author.into(),
        themes,
        scales: default_color_scales(),
    }
}

/// Refines a [`ThemeContent`] into a [`Theme`].
pub fn refine_theme(theme: &ThemeContent) -> Theme {
    let appearance = match theme.appearance {
        AppearanceContent::Light => Appearance::Light,
        AppearanceContent::Dark => Appearance::Dark,
    };

    let mut refined_status_colors = match theme.appearance {
        AppearanceContent::Light => StatusColors::light(),
        AppearanceContent::Dark => StatusColors::dark(),
    };
    let mut status_colors_refinement = status_colors_refinement(&theme.style.status);
    theme::apply_status_color_defaults(&mut status_colors_refinement);
    refined_status_colors.refine(&status_colors_refinement);

    let mut refined_player_colors = match theme.appearance {
        AppearanceContent::Light => PlayerColors::light(),
        AppearanceContent::Dark => PlayerColors::dark(),
    };
    merge_player_colors(&mut refined_player_colors, &theme.style.players);

    let mut refined_theme_colors = match theme.appearance {
        AppearanceContent::Light => ThemeColors::light(),
        AppearanceContent::Dark => ThemeColors::dark(),
    };
    let mut theme_colors_refinement =
        theme_colors_refinement(&theme.style.colors, &status_colors_refinement);
    theme::apply_theme_color_defaults(&mut theme_colors_refinement, &refined_player_colors);
    refined_theme_colors.refine(&theme_colors_refinement);

    let mut refined_accent_colors = match theme.appearance {
        AppearanceContent::Light => AccentColors::light(),
        AppearanceContent::Dark => AccentColors::dark(),
    };
    merge_accent_colors(&mut refined_accent_colors, &theme.style.accents);

    let syntax_highlights = theme.style.syntax.iter().map(|(syntax_token, highlight)| {
        (
            syntax_token.clone(),
            HighlightStyle {
                color: highlight
                    .color
                    .as_ref()
                    .and_then(|color| try_parse_color(color).ok()),
                background_color: highlight
                    .background_color
                    .as_ref()
                    .and_then(|color| try_parse_color(color).ok()),
                font_style: highlight.font_style.map(|s| s.into_gpui()),
                font_weight: highlight.font_weight.map(|w| w.into_gpui()),
                ..Default::default()
            },
        )
    });
    let syntax_theme = Arc::new(SyntaxTheme::new(syntax_highlights));

    let window_background_appearance = theme
        .style
        .window_background_appearance
        .map(|w| w.into_gpui())
        .unwrap_or_default();

    Theme {
        id: uuid::Uuid::new_v4().to_string(),
        name: theme.name.clone().into(),
        appearance,
        styles: ThemeStyles {
            system: SystemColors::default(),
            window_background_appearance,
            accents: refined_accent_colors,
            colors: refined_theme_colors,
            status: refined_status_colors,
            player: refined_player_colors,
            syntax: syntax_theme,
        },
    }
}

/// Merges player color overrides into the given [`PlayerColors`].
pub fn merge_player_colors(
    player_colors: &mut PlayerColors,
    user_player_colors: &[::settings::PlayerColorContent],
) {
    if user_player_colors.is_empty() {
        return;
    }

    for (idx, player) in user_player_colors.iter().enumerate() {
        let cursor = player
            .cursor
            .as_ref()
            .and_then(|color| try_parse_color(color).ok());
        let background = player
            .background
            .as_ref()
            .and_then(|color| try_parse_color(color).ok());
        let selection = player
            .selection
            .as_ref()
            .and_then(|color| try_parse_color(color).ok());

        if let Some(player_color) = player_colors.0.get_mut(idx) {
            *player_color = PlayerColor {
                cursor: cursor.unwrap_or(player_color.cursor),
                background: background.unwrap_or(player_color.background),
                selection: selection.unwrap_or(player_color.selection),
            };
        } else {
            player_colors.0.push(PlayerColor {
                cursor: cursor.unwrap_or_default(),
                background: background.unwrap_or_default(),
                selection: selection.unwrap_or_default(),
            });
        }
    }
}

/// Merges accent color overrides into the given [`AccentColors`].
pub fn merge_accent_colors(
    accent_colors: &mut AccentColors,
    user_accent_colors: &[::settings::AccentContent],
) {
    if user_accent_colors.is_empty() {
        return;
    }

    let colors = user_accent_colors
        .iter()
        .filter_map(|accent_color| {
            accent_color
                .0
                .as_ref()
                .and_then(|color| try_parse_color(color).ok())
        })
        .collect::<Vec<_>>();

    if !colors.is_empty() {
        accent_colors.0 = Arc::from(colors);
    }
}

/// Increases the buffer font size by 1 pixel, without persisting the result in the settings.
/// This will be effective until the app is restarted.
pub fn increase_buffer_font_size(cx: &mut App) {
    adjust_buffer_font_size(cx, |size| size + px(1.0));
}

/// Decreases the buffer font size by 1 pixel, without persisting the result in the settings.
/// This will be effective until the app is restarted.
pub fn decrease_buffer_font_size(cx: &mut App) {
    adjust_buffer_font_size(cx, |size| size - px(1.0));
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::UpdateGlobal as _;
    use std::path::PathBuf;

    fn bundled_theme_files() -> Vec<PathBuf> {
        let themes_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/themes");
        let mut files = Vec::new();
        let mut dirs = vec![themes_dir];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).expect("failed to read themes dir") {
                let path = entry.expect("failed to read theme dir entry").path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|ext| ext == "json") {
                    files.push(path);
                }
            }
        }
        assert!(!files.is_empty(), "no bundled themes found");
        files.sort();
        files
    }

    fn parse_family(path: &PathBuf) -> ThemeFamilyContent {
        let bytes = std::fs::read(path).expect("failed to read theme");
        // Mirrors the call in `load_bundled_themes`, which swallows parse failures
        // via `log_err()` — a broken theme is silently absent at runtime, so it has
        // to be caught here instead.
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|err| panic!("failed to parse theme at {}: {err}", path.display()))
    }

    fn init_settings(cx: &mut App) {
        let settings_store = SettingsStore::test(cx);
        cx.set_global(settings_store);
        init(LoadThemes::JustBase, cx);
    }

    /// The shipped defaults, merged with this platform's block, are the design's
    /// type: the macOS block used to swap in Apple's fonts.
    #[gpui::test]
    fn the_shipped_defaults_load_the_designs_type(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let settings_store = SettingsStore::new(cx, &::settings::default_settings());
            cx.set_global(settings_store);
            init(LoadThemes::JustBase, cx);

            let theme_settings = ThemeSettings::get_global(cx);
            assert_eq!(theme_settings.ui_font.family.as_ref(), "Inter");
            assert_eq!(theme_settings.ui_font.weight, gpui::FontWeight::NORMAL);
            assert_eq!(theme_settings.ui_font_size_settings(), px(16.));
            assert_eq!(theme_settings.buffer_font.family.as_ref(), "JetBrains Mono");
            assert_eq!(theme_settings.buffer_font.weight, gpui::FontWeight::NORMAL);
            assert_eq!(theme_settings.buffer_font_size_settings(), px(13.));
            assert_eq!(theme_settings.line_height(), 1.75);
        });
    }

    fn data_font_family(cx: &mut gpui::TestAppContext) -> String {
        cx.update(|cx| ThemeSettings::get_global(cx).data_font.family.to_string())
    }

    fn update_settings(
        cx: &mut gpui::TestAppContext,
        update: impl FnOnce(&mut ::settings::SettingsContent),
    ) {
        cx.update(|cx| {
            SettingsStore::update_global(cx, |store, cx| store.update_user_settings(cx, update));
        });
    }

    /// The Docker and Database views take the terminal's font until their own
    /// setting names one, and go back to it when that setting is cleared.
    #[gpui::test]
    fn the_data_font_follows_the_terminal_until_it_is_set_itself(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let settings_store = SettingsStore::new(cx, &::settings::default_settings());
            cx.set_global(settings_store);
            init(LoadThemes::JustBase, cx);
        });
        assert_eq!(
            data_font_family(cx),
            "JetBrains Mono",
            "the shipped terminal family"
        );
        cx.update(|cx| {
            let data_font = &ThemeSettings::get_global(cx).data_font;
            assert_eq!(
                data_font.features,
                gpui::FontFeatures(std::sync::Arc::new(vec![("calt".into(), 0)])),
                "the terminal's features come along: ligatures stay off"
            );
        });

        update_settings(cx, |settings| {
            settings.terminal.get_or_insert_default().font_family =
                Some(::settings::FontFamilyName("Menlo".into()));
        });
        assert_eq!(data_font_family(cx), "Menlo");

        update_settings(cx, |settings| {
            settings.data_tools.get_or_insert_default().font_family =
                Some(::settings::FontFamilyName("Fira Code".into()));
        });
        assert_eq!(data_font_family(cx), "Fira Code", "its own setting wins");

        update_settings(cx, |settings| {
            settings.data_tools.get_or_insert_default().font_family = None;
        });
        assert_eq!(data_font_family(cx), "Menlo", "cleared, it follows again");
    }

    /// Without a terminal family either, it is the buffer's, and with no
    /// terminal features ligatures are off, as in the terminal itself.
    #[test]
    fn the_data_font_falls_back_to_the_buffer_font() {
        let buffer = gpui::Font {
            family: "Iosevka".into(),
            features: gpui::FontFeatures::default(),
            fallbacks: None,
            weight: gpui::FontWeight::LIGHT,
            style: gpui::FontStyle::default(),
        };
        let content = ::settings::SettingsContent::default();
        let font = crate::settings::data_font_from_settings(&content, &buffer);
        assert_eq!(font.family.as_ref(), "Iosevka");
        assert_eq!(font.weight, gpui::FontWeight::LIGHT);
        assert_eq!(font.features, gpui::FontFeatures::disable_ligatures());
    }

    /// A view that draws with the data font has to be drawn again when the
    /// font changes, though nothing it observes changed.
    #[gpui::test]
    fn changing_the_data_font_redraws_the_windows(cx: &mut gpui::TestAppContext) {
        struct Counter(std::rc::Rc<std::cell::Cell<usize>>);
        impl gpui::Render for Counter {
            fn render(
                &mut self,
                _window: &mut gpui::Window,
                _cx: &mut gpui::Context<Self>,
            ) -> impl gpui::IntoElement {
                self.0.set(self.0.get() + 1);
                gpui::Empty
            }
        }

        cx.update(|cx| init_settings(cx));
        let renders = std::rc::Rc::new(std::cell::Cell::new(0));
        cx.add_window({
            let renders = renders.clone();
            move |_window, _cx| Counter(renders)
        });
        cx.run_until_parked();
        let before = renders.get();

        update_settings(cx, |settings| {
            settings.data_tools.get_or_insert_default().font_family =
                Some(::settings::FontFamilyName("Fira Code".into()));
        });
        cx.run_until_parked();
        assert!(
            renders.get() > before,
            "a changed data font must reach views that do not observe settings"
        );
    }

    /// The reported defect: changing the window's opacity or vibrancy in settings
    /// did nothing until the theme itself was changed, because the theme was
    /// only rebuilt when its name or overrides moved.
    #[gpui::test]
    fn changing_the_window_settings_rebuilds_the_active_theme(cx: &mut gpui::TestAppContext) {
        use theme::ActiveTheme as _;

        cx.update(|cx| init_settings(cx));
        let solid = cx.update(|cx| cx.theme().colors().editor_background.a);

        cx.update(|cx| {
            SettingsStore::update_global(cx, |store, cx| {
                store.update_user_settings(cx, |settings| {
                    settings.theme.window_opacity = Some(::settings::WindowOpacity(0.4));
                    settings.theme.window_vibrancy = Some(true);
                });
            });
        });

        cx.update(|cx| {
            let theme = cx.theme();
            assert_eq!(
                theme.window_background_appearance(),
                gpui::WindowBackgroundAppearance::Vibrancy,
                "the window lets the blurred desktop through as soon as the setting changes"
            );
            assert_eq!(
                theme.colors().editor_background.a,
                solid,
                "surfaces keep their colour: the window fades as a whole"
            );
            assert_eq!(
                ThemeSettings::get_global(cx).background_opacity(),
                0.4 * crate::GLASS_OPACITY,
                "vibrancy fades the backgrounds the opacity left"
            );
        });
    }

    /// The reported case: opacity left at 1 with a blur (or an image) on showed
    /// nothing at all. Turning vibrancy or an image on makes the glass show at
    /// [`crate::GLASS_OPACITY`].
    #[gpui::test]
    fn vibrancy_or_an_image_shows_glass_even_at_full_opacity(cx: &mut gpui::TestAppContext) {
        use theme::ActiveTheme as _;

        cx.update(|cx| init_settings(cx));
        let set = |vibrancy: bool, image: &str, cx: &mut gpui::TestAppContext| {
            let image = ::settings::WindowBackgroundImagePath(image.to_string());
            cx.update(|cx| {
                SettingsStore::update_global(cx, |store, cx| {
                    store.update_user_settings(cx, |settings| {
                        settings.theme.window_opacity = Some(::settings::WindowOpacity(1.0));
                        settings.theme.window_vibrancy = Some(vibrancy);
                        settings.theme.window_background_image = Some(image.clone());
                    });
                });
            });
        };

        set(true, "", cx);
        cx.update(|cx| {
            assert_eq!(
                ThemeSettings::get_global(cx).background_opacity(),
                crate::GLASS_OPACITY
            );
            assert_eq!(
                cx.theme().window_background_appearance(),
                gpui::WindowBackgroundAppearance::Vibrancy
            );
        });

        set(false, "/pictures/wall.png", cx);
        cx.update(|cx| {
            assert_eq!(
                ThemeSettings::get_global(cx).background_opacity(),
                crate::GLASS_OPACITY
            );
        });

        set(false, "", cx);
        cx.update(|cx| {
            assert_eq!(
                ThemeSettings::get_global(cx).background_opacity(),
                1.0,
                "with neither, the window stays solid"
            );
        });
    }

    /// How much glass shows is the person's to choose: the share of
    /// `window_opacity` the backgrounds keep with vibrancy or an image on comes
    /// from `window_vibrancy_opacity`, held to 0..1, and means nothing with
    /// neither turned on.
    #[gpui::test]
    fn the_vibrancy_opacity_sets_how_much_glass_shows(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| init_settings(cx));
        let set = |opacity: f32, vibrancy: bool, share: f32, cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                SettingsStore::update_global(cx, |store, cx| {
                    store.update_user_settings(cx, |settings| {
                        settings.theme.window_opacity = Some(::settings::WindowOpacity(opacity));
                        settings.theme.window_vibrancy = Some(vibrancy);
                        settings.theme.window_vibrancy_opacity =
                            Some(::settings::WindowOpacity(share));
                    });
                });
            });
            cx.update(|cx| ThemeSettings::get_global(cx).background_opacity())
        };

        assert_eq!(set(1.0, true, 0.5, cx), 0.5);
        assert_eq!(
            set(0.6, true, 0.5, cx),
            0.3,
            "a share of the opacity, not instead of it"
        );
        assert_eq!(
            set(1.0, true, 1.0, cx),
            1.0,
            "1 keeps the backgrounds as opaque as set"
        );
        assert_eq!(set(1.0, true, 1.7, cx), 1.0, "values past 1 are held to 1");
        assert_eq!(
            set(1.0, true, -0.2, cx),
            0.0,
            "values below 0 are held to 0"
        );
        assert_eq!(
            set(0.9, false, 0.5, cx),
            0.9,
            "with neither vibrancy nor an image the share does nothing"
        );
    }

    /// The settings UI draws an item only when the default settings give it a
    /// value; a `null` default left the image picker as a "NO DEFAULT" chip.
    #[gpui::test]
    fn the_window_settings_have_defaults(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            init_settings(cx);
            let defaults = cx.global::<SettingsStore>().raw_default_settings();
            assert!(defaults.theme.window_opacity.is_some());
            assert!(defaults.theme.window_vibrancy.is_some());
            assert_eq!(
                defaults.theme.window_vibrancy_opacity,
                Some(::settings::WindowOpacity(crate::GLASS_OPACITY)),
                "the default the settings UI shows is the one the window uses"
            );
            assert!(
                defaults.theme.window_background_image.is_some(),
                "an empty path, not null, so the picker has a value to show"
            );
            assert_eq!(
                ThemeSettings::get_global(cx).window_background_image,
                None,
                "an empty path means no image"
            );
        });
    }

    fn zode_family_path() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/themes/zode/zode.json")
    }

    fn zode_theme(name: &str) -> ThemeContent {
        parse_family(&zode_family_path())
            .themes
            .into_iter()
            .find(|theme| theme.name == name)
            .unwrap_or_else(|| panic!("{name} is bundled in the Zode family"))
    }

    /// Nothing is laid over a theme after it loads: the colours in the file are the
    /// colours on screen, and the palette `ui` reads is the same one the file holds.
    #[gpui::test]
    fn the_zode_themes_reach_the_window_exactly_as_defined(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            init_settings(cx);
            let settings = ThemeSettings::get_global(cx);
            for content in parse_family(&zode_family_path()).themes {
                let refined = refine_theme(&content);
                let applied = settings.apply_theme_overrides(Arc::new(refined.clone()));
                let brand = theme::BrandColors::for_appearance(applied.appearance());
                let name = &applied.name;

                assert_eq!(applied.colors(), refined.colors(), "{name}: colours");
                assert_eq!(applied.players(), refined.players(), "{name}: players");
                assert_eq!(
                    applied.colors().text_accent,
                    brand.accent,
                    "{name}: text.accent is the palette's link colour"
                );
                assert_eq!(
                    applied.players().local(),
                    brand.local_player(),
                    "{name}: the local cursor and selection match the palette"
                );
                assert_eq!(
                    applied.colors().element_selection_background,
                    refined.colors().element_selection_background,
                    "{name}: element selection"
                );
            }
        });
    }

    /// A theme other than Zode's is not repainted either: the overlay that used to
    /// turn every theme's accent orange is gone.
    #[gpui::test]
    fn no_bundled_theme_is_repainted_after_it_loads(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            init_settings(cx);
            let settings = ThemeSettings::get_global(cx);
            for path in bundled_theme_files() {
                for content in parse_family(&path).themes {
                    let refined = refine_theme(&content);
                    let applied = settings.apply_theme_overrides(Arc::new(refined.clone()));
                    assert_eq!(
                        applied.colors(),
                        refined.colors(),
                        "{} in {}",
                        applied.name,
                        path.display()
                    );
                    assert_eq!(applied.players(), refined.players(), "{}", applied.name);
                }
            }
        });
    }

    /// The design's key values, spelled out so a regenerated file cannot drift from
    /// the token sheet unnoticed.
    #[test]
    fn the_zode_themes_carry_the_design_values() {
        let expectations = [
            (
                "Zode Dark",
                AppearanceContent::Dark,
                [
                    ("background", "#0d0d0fff"),
                    ("editor.background", "#111113ff"),
                    ("panel.background", "#171719ff"),
                    ("element.background", "#202023ff"),
                    ("border", "#2b2b2fff"),
                    ("text", "#e8e8eaff"),
                    ("text.muted", "#85858cff"),
                    ("text.accent", "#8ab4f8ff"),
                    ("terminal.background", "#111113ff"),
                ],
                ("#85858cff", "#8ab4f840"),
            ),
            (
                "Zode Light",
                AppearanceContent::Light,
                [
                    ("background", "#eeeef1ff"),
                    ("editor.background", "#fafafbff"),
                    ("panel.background", "#f4f4f6ff"),
                    ("element.background", "#ffffffff"),
                    ("border", "#e3e3e7ff"),
                    ("text", "#18181bff"),
                    ("text.muted", "#6b6b73ff"),
                    ("text.accent", "#2563c9ff"),
                    ("terminal.background", "#fafafbff"),
                ],
                ("#6b6b73ff", "#2563c940"),
            ),
        ];

        for (name, appearance, keys, (cursor, selection)) in expectations {
            let content = zode_theme(name);
            assert_eq!(content.appearance, appearance, "{name}: appearance");
            let json = serde_json::to_value(&content.style).expect("the style serialises");
            for (key, expected) in keys {
                assert_eq!(
                    json.get(key).and_then(|value| value.as_str()),
                    Some(expected),
                    "{name}: {key}"
                );
            }
            let local = content.style.players.first().expect("player 0 is defined");
            assert_eq!(local.cursor.as_deref(), Some(cursor), "{name}: cursor");
            assert_eq!(
                local.selection.as_deref(),
                Some(selection),
                "{name}: selection"
            );
            assert_eq!(content.style.players.len(), 8, "{name}: players");
            assert_eq!(content.style.accents.len(), 6, "{name}: accents");
        }
    }

    /// Zode ships two fixed themes, so the colour overrides in settings change
    /// nothing. The window's opacity and vibrancy are separate settings, and keep
    /// working.
    #[gpui::test]
    fn colour_overrides_are_ignored_but_window_effects_still_apply(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            init_settings(cx);
            let content = zode_theme(::settings::DEFAULT_DARK_THEME);

            SettingsStore::update_global(cx, |store, cx| {
                store.update_user_settings(cx, |settings| {
                    settings.theme.experimental_theme_overrides = Some(ThemeStyleContent {
                        colors: ThemeColorsContent {
                            icon_accent: Some("#ff00ffff".to_string()),
                            ..Default::default()
                        },
                        window_background_appearance: Some(WindowBackgroundContent::Opaque),
                        ..Default::default()
                    });
                    settings.theme.theme_overrides.insert(
                        content.name.clone(),
                        ThemeStyleContent {
                            colors: ThemeColorsContent {
                                text_accent: Some("#00ff00ff".to_string()),
                                element_selection_background: Some("#0000ff80".to_string()),
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                    );
                    settings.theme.window_opacity = Some(::settings::WindowOpacity(0.5));
                });
            });

            let refined = refine_theme(&content);
            let applied =
                ThemeSettings::get_global(cx).apply_theme_overrides(Arc::new(refined.clone()));

            assert_eq!(applied.colors(), refined.colors(), "colours");
            assert_eq!(applied.players(), refined.players(), "players");
            assert_eq!(applied.accents(), refined.accents(), "accents");
            assert_eq!(
                applied.styles.window_background_appearance,
                gpui::WindowBackgroundAppearance::Transparent,
                "the window opacity still reaches the theme, and an override cannot undo it"
            );
        });
    }

    fn set_background_overrides(
        experimental: Option<WindowBackgroundContent>,
        per_theme: &[(&str, WindowBackgroundContent)],
        cx: &mut App,
    ) {
        SettingsStore::update_global(cx, |store, cx| {
            store.update_user_settings(cx, |settings| {
                settings.theme.experimental_theme_overrides =
                    experimental.map(|appearance| ThemeStyleContent {
                        window_background_appearance: Some(appearance),
                        colors: ThemeColorsContent {
                            icon_accent: Some("#ff00ffff".to_string()),
                            ..Default::default()
                        },
                        ..Default::default()
                    });
                settings.theme.theme_overrides = per_theme
                    .iter()
                    .map(|(name, appearance)| {
                        (
                            name.to_string(),
                            ThemeStyleContent {
                                window_background_appearance: Some(*appearance),
                                ..Default::default()
                            },
                        )
                    })
                    .collect();
            });
        });
    }

    /// `background.appearance` is the one part of an override that still counts:
    /// it is about the window, not the palette. The entry for the active theme is
    /// applied after the experimental one, so it wins, and an entry for the other
    /// theme is not this theme's.
    #[gpui::test]
    fn a_window_background_override_applies_from_either_source(cx: &mut gpui::TestAppContext) {
        use gpui::WindowBackgroundAppearance as Background;

        cx.update(|cx| {
            init_settings(cx);
            let content = zode_theme(::settings::DEFAULT_DARK_THEME);
            let refined = refine_theme(&content);
            let applied = |cx: &mut App| {
                ThemeSettings::get_global(cx).apply_theme_overrides(Arc::new(refined.clone()))
            };

            set_background_overrides(None, &[], cx);
            assert_eq!(
                applied(cx).styles.window_background_appearance,
                Background::Opaque,
                "no override leaves the theme's own appearance"
            );

            set_background_overrides(Some(WindowBackgroundContent::Blurred), &[], cx);
            let theme = applied(cx);
            assert_eq!(
                theme.styles.window_background_appearance,
                Background::Blurred,
                "experimental.theme_overrides"
            );
            assert_eq!(
                theme.colors(),
                refined.colors(),
                "the colours beside it are still ignored"
            );

            set_background_overrides(
                None,
                &[(&content.name, WindowBackgroundContent::Transparent)],
                cx,
            );
            assert_eq!(
                applied(cx).styles.window_background_appearance,
                Background::Transparent,
                "theme_overrides for the active theme"
            );

            set_background_overrides(
                Some(WindowBackgroundContent::Blurred),
                &[(&content.name, WindowBackgroundContent::Transparent)],
                cx,
            );
            assert_eq!(
                applied(cx).styles.window_background_appearance,
                Background::Transparent,
                "the per-theme entry wins"
            );

            set_background_overrides(
                Some(WindowBackgroundContent::Blurred),
                &[(
                    ::settings::DEFAULT_LIGHT_THEME,
                    WindowBackgroundContent::Transparent,
                )],
                cx,
            );
            assert_eq!(
                applied(cx).styles.window_background_appearance,
                Background::Blurred,
                "an entry for the other theme leaves this one alone"
            );
        });
    }

    /// The override has to reach the window while the app runs: the theme is only
    /// rebuilt when something it depends on moves, so the override is one of them.
    #[gpui::test]
    fn changing_a_window_background_override_rebuilds_the_active_theme(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::WindowBackgroundAppearance as Background;
        use theme::ActiveTheme as _;

        cx.update(|cx| init_settings(cx));
        let active = |cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                (
                    cx.theme().name.to_string(),
                    cx.theme().window_background_appearance(),
                )
            })
        };
        let (name, solid) = active(cx);
        assert_eq!(solid, Background::Opaque);
        let other = if name == ::settings::DEFAULT_LIGHT_THEME {
            ::settings::DEFAULT_DARK_THEME
        } else {
            ::settings::DEFAULT_LIGHT_THEME
        };

        cx.update(|cx| set_background_overrides(Some(WindowBackgroundContent::Blurred), &[], cx));
        assert_eq!(active(cx).1, Background::Blurred, "experimental override");

        cx.update(|cx| {
            set_background_overrides(
                Some(WindowBackgroundContent::Blurred),
                &[(&name, WindowBackgroundContent::Transparent)],
                cx,
            )
        });
        assert_eq!(
            active(cx).1,
            Background::Transparent,
            "an entry for the active theme"
        );

        cx.update(|cx| {
            set_background_overrides(
                Some(WindowBackgroundContent::Blurred),
                &[(other, WindowBackgroundContent::Transparent)],
                cx,
            )
        });
        assert_eq!(
            active(cx).1,
            Background::Blurred,
            "an entry for the other theme leaves the active one alone"
        );

        cx.update(|cx| set_background_overrides(None, &[], cx));
        assert_eq!(active(cx).1, Background::Opaque, "both overrides cleared");
    }

    /// A settings file written for another editor, or by an older Zode, names a
    /// theme that does not exist here. It must land on the theme of the chosen mode
    /// rather than on whatever the system happens to be showing. (The settings
    /// migration rewrites such names before they get this far, and the registry
    /// resolves any that slip through; this checks the end of the chain.)
    #[gpui::test]
    fn an_unknown_theme_name_resolves_by_the_mode(cx: &mut gpui::TestAppContext) {
        use theme::ActiveTheme as _;

        cx.update(|cx| init_settings(cx));
        let set = |selection: ::settings::ThemeSelection, cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                SettingsStore::update_global(cx, |store, cx| {
                    store.update_user_settings(cx, |settings| {
                        settings.theme.theme = Some(selection.clone());
                    });
                });
            });
            cx.update(|cx| cx.theme().name.to_string())
        };
        let stale = |mode| ::settings::ThemeSelection::Dynamic {
            mode,
            light: ThemeName("One Light".into()),
            dark: ThemeName("One Dark".into()),
        };

        assert_eq!(set(stale(ThemeAppearanceMode::Light), cx), "Zode Light");
        assert_eq!(set(stale(ThemeAppearanceMode::Dark), cx), "Zode Dark");

        for (system, expected) in [
            (Appearance::Dark, "Zode Dark"),
            (Appearance::Light, "Zode Light"),
        ] {
            cx.update(|cx| SystemAppearance::global_mut(cx).0 = system);
            assert_eq!(
                set(
                    ::settings::ThemeSelection::Static(ThemeName(
                        format!("Gruvbox {expected}").into()
                    )),
                    cx
                ),
                expected,
                "a bare name has no mode, so the system's appearance picks"
            );
        }
    }

    fn file_icon_path(cx: &App) -> String {
        GlobalTheme::icon_theme(cx).file_icons["rust"]
            .path
            .to_string()
    }

    /// The icons carry their colours, so the set drawn has to be the one made for
    /// the surface it is drawn on: a light-theme tint on a black window is
    /// unreadable, and the reverse is worse. Choosing a mode in settings must swap
    /// the set while the app runs.
    #[gpui::test]
    fn the_icon_set_follows_the_theme_mode(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| init_settings(cx));
        let choose = |mode, cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                SettingsStore::update_global(cx, |store, cx| {
                    store.update_user_settings(cx, |settings| {
                        settings.theme.theme = Some(::settings::ThemeSelection::Dynamic {
                            mode,
                            light: ThemeName("Zode Light".into()),
                            dark: ThemeName("Zode Dark".into()),
                        });
                    });
                });
            });
            cx.update(|cx| file_icon_path(cx))
        };

        assert_eq!(
            choose(ThemeAppearanceMode::Dark, cx),
            "icons/file_icons/zode/dark/rust.svg"
        );
        assert_eq!(
            choose(ThemeAppearanceMode::Light, cx),
            "icons/file_icons/zode/light/rust.svg"
        );
        assert_eq!(
            choose(ThemeAppearanceMode::Dark, cx),
            "icons/file_icons/zode/dark/rust.svg"
        );
    }

    /// In `system` mode the OS decides. The window reports its appearance and
    /// reloads the theme and the icons; the icons must follow the theme that
    /// results.
    #[gpui::test]
    fn the_icon_set_follows_the_system_appearance(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| init_settings(cx));
        cx.update(|cx| {
            SettingsStore::update_global(cx, |store, cx| {
                store.update_user_settings(cx, |settings| {
                    settings.theme.theme = Some(::settings::ThemeSelection::Dynamic {
                        mode: ThemeAppearanceMode::System,
                        light: ThemeName("Zode Light".into()),
                        dark: ThemeName("Zode Dark".into()),
                    });
                });
            });
        });

        for (system, expected) in [
            (Appearance::Light, "icons/file_icons/zode/light/rust.svg"),
            (Appearance::Dark, "icons/file_icons/zode/dark/rust.svg"),
        ] {
            cx.update(|cx| {
                SystemAppearance::global_mut(cx).0 = system;
                reload_theme(cx);
                reload_icon_theme(cx);
                assert_eq!(file_icon_path(cx), expected);
            });
        }
    }

    /// The theme can change without the icon setting moving (the system flips from
    /// dark to light), so reloading the theme has to bring the icons along.
    #[gpui::test]
    fn reloading_the_theme_alone_moves_the_icons(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| init_settings(cx));
        cx.update(|cx| {
            SettingsStore::update_global(cx, |store, cx| {
                store.update_user_settings(cx, |settings| {
                    settings.theme.theme = Some(::settings::ThemeSelection::Dynamic {
                        mode: ThemeAppearanceMode::System,
                        light: ThemeName("Zode Light".into()),
                        dark: ThemeName("Zode Dark".into()),
                    });
                });
            });
            SystemAppearance::global_mut(cx).0 = Appearance::Dark;
            reload_theme(cx);
            assert_eq!(file_icon_path(cx), "icons/file_icons/zode/dark/rust.svg");

            SystemAppearance::global_mut(cx).0 = Appearance::Light;
            reload_theme(cx);
            assert_eq!(file_icon_path(cx), "icons/file_icons/zode/light/rust.svg");
        });
    }

    /// The mode control in the settings window and the onboarding page both write
    /// through here; whatever theme names the file held, it ends up naming the two
    /// themes Zode ships.
    #[test]
    fn choosing_a_mode_writes_the_two_zode_themes() {
        for existing in [
            None,
            Some(::settings::ThemeSelection::Static(ThemeName(
                "Gruvbox".into(),
            ))),
            Some(::settings::ThemeSelection::Dynamic {
                mode: ThemeAppearanceMode::Light,
                light: ThemeName("One Light".into()),
                dark: ThemeName("One Dark".into()),
            }),
        ] {
            for write in [set_mode, set_theme_mode] {
                let mut content = ::settings::SettingsContent::default();
                content.theme.theme = existing.clone();
                write(&mut content, ThemeAppearanceMode::Dark);
                assert_eq!(
                    content.theme.theme,
                    Some(::settings::ThemeSelection::Dynamic {
                        mode: ThemeAppearanceMode::Dark,
                        light: ThemeName("Zode Light".into()),
                        dark: ThemeName("Zode Dark".into()),
                    }),
                    "starting from {existing:?}"
                );
            }
        }
    }

    fn contributed_theme_bytes(theme_name: &str) -> Vec<u8> {
        serde_json::json!({
            "name": "Contributed",
            "author": "someone",
            "themes": [{
                "name": theme_name,
                "appearance": "dark",
                "style": { "background": "#ff0000ff" }
            }]
        })
        .to_string()
        .into_bytes()
    }

    /// The path a theme extension, or a file dropped in the themes folder, used to
    /// take: it parses, reports success and changes nothing.
    #[test]
    fn a_user_theme_adds_nothing_to_the_registry() {
        let registry = ThemeRegistry::default();
        let before = registry.list_names();

        load_user_theme(&registry, &contributed_theme_bytes("Moonlight"))
            .expect("a valid theme is accepted without error");

        assert_eq!(registry.list_names(), before);
        assert_eq!(before.len(), 2);
    }

    /// Taking a bundled name would repaint the built-in theme for everyone who
    /// installs the extension.
    #[test]
    fn a_user_theme_cannot_replace_a_bundled_one() {
        let registry = ThemeRegistry::default();
        let before = registry
            .get(theme::DEFAULT_DARK_THEME)
            .expect("the dark theme is registered")
            .colors()
            .background;

        load_user_theme(
            &registry,
            &contributed_theme_bytes(theme::DEFAULT_DARK_THEME),
        )
        .expect("a valid theme is accepted without error");

        assert_eq!(
            registry
                .get(theme::DEFAULT_DARK_THEME)
                .expect("the dark theme is registered")
                .colors()
                .background,
            before
        );
    }

    #[test]
    fn bundled_themes_parse() {
        for path in bundled_theme_files() {
            let family = parse_family(&path);
            for theme in &family.themes {
                assert_eq!(
                    theme.style.players.len(),
                    8,
                    "{} in {} must define 8 player colors: index 0 drives the local editor \
                     and terminal cursor, index 7 drives the agent/absent color, and \
                     `merge_player_colors` silently keeps the built-in palette when the list \
                     is short",
                    theme.name,
                    path.display()
                );
                assert!(
                    !theme.style.syntax.is_empty(),
                    "{} in {} has no syntax styles",
                    theme.name,
                    path.display()
                );
            }
        }
    }

    #[test]
    fn bundled_theme_colors_parse() {
        fn check(value: &serde_json::Value, path: &PathBuf) {
            match value {
                serde_json::Value::String(string) if string.starts_with('#') => {
                    assert!(
                        try_parse_color(string).is_ok(),
                        "unparsable color {string:?} in {}",
                        path.display()
                    );
                }
                serde_json::Value::Array(items) => items.iter().for_each(|item| check(item, path)),
                serde_json::Value::Object(entries) => {
                    entries.values().for_each(|entry| check(entry, path))
                }
                _ => {}
            }
        }

        for path in bundled_theme_files() {
            let bytes = std::fs::read(&path).expect("failed to read theme");
            let value: serde_json::Value =
                serde_json::from_slice(&bytes).expect("failed to parse theme as JSON");
            check(&value, &path);
        }
    }

    #[test]
    fn default_themes_are_bundled() {
        let bundled = bundled_theme_files()
            .iter()
            .flat_map(|path| parse_family(path).themes)
            .map(|theme| theme.name)
            .collect::<Vec<_>>();

        // The app ships exactly these two names; the constants must say the same.
        assert_eq!(::settings::DEFAULT_DARK_THEME, "Zode Dark");
        assert_eq!(::settings::DEFAULT_LIGHT_THEME, "Zode Light");
        assert_eq!(theme::DEFAULT_DARK_THEME, "Zode Dark");
        for name in ["Zode Dark", "Zode Light"] {
            assert!(
                bundled.iter().any(|bundled_name| bundled_name == name),
                "{name:?} is not among the bundled themes {bundled:?}"
            );
        }

        // The first two are the configured defaults; the third is the last-resort
        // fallback that `configured_theme` reaches for.
        for default in [
            ::settings::DEFAULT_LIGHT_THEME,
            ::settings::DEFAULT_DARK_THEME,
            theme::DEFAULT_DARK_THEME,
        ] {
            assert!(
                bundled.iter().any(|name| name == default),
                "default theme {default:?} is not among the bundled themes {bundled:?}"
            );
        }

        // `assets/settings/default.json` is what actually drives a fresh install;
        // the constants above only mirror it. A name that matches neither a bundled
        // theme nor the constants means the app silently falls back at startup.
        let defaults =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/settings/default.json");
        let bytes = std::fs::read(&defaults).expect("failed to read default settings");
        let settings: serde_json_lenient::Value =
            serde_json_lenient::from_slice(&bytes).expect("failed to parse default settings");
        for (mode, expected) in [("light", "Zode Light"), ("dark", "Zode Dark")] {
            let name = settings["theme"][mode]
                .as_str()
                .unwrap_or_else(|| panic!("default.json has no theme.{mode}"));
            assert_eq!(name, expected, "default.json theme.{mode}");
            assert!(
                bundled.iter().any(|bundled_name| bundled_name == name),
                "default.json theme.{mode} = {name:?} is not among the bundled themes {bundled:?}"
            );
        }
    }

    /// The primary button's saturated fill used to bleed into `element.disabled`
    /// through the importer, leaving a disabled button looking live. The design's
    /// disabled fill is a neutral raised surface, never a colour.
    #[test]
    fn the_zode_disabled_state_is_a_neutral_surface() {
        for name in ["Zode Dark", "Zode Light"] {
            let content = zode_theme(name);
            let disabled = content
                .style
                .colors
                .element_disabled
                .as_ref()
                .unwrap_or_else(|| panic!("{name} has no element.disabled"));
            let disabled = try_parse_color(disabled).expect("a valid colour");
            assert!(
                disabled.s < 0.1,
                "{name} paints element.disabled with a saturated colour ({disabled:?})"
            );
        }
    }

    /// The design layers its surfaces: the chrome (title bar, tab bar, status bar,
    /// window background) is one shade, and the editor sits a step above it.
    #[test]
    fn the_zode_chrome_is_one_surface_a_step_below_the_editor() {
        for name in ["Zode Dark", "Zode Light"] {
            let content = zode_theme(name);
            let colors = &content.style.colors;
            let editor = colors
                .editor_background
                .as_ref()
                .unwrap_or_else(|| panic!("{name} has no editor.background"));
            let chrome = colors
                .background
                .as_ref()
                .unwrap_or_else(|| panic!("{name} has no background"));
            assert_ne!(chrome, editor, "{name}: chrome and editor are one shade");

            for (field, value) in [
                ("title_bar.background", &colors.title_bar_background),
                (
                    "title_bar.inactive_background",
                    &colors.title_bar_inactive_background,
                ),
                ("status_bar.background", &colors.status_bar_background),
                ("tab_bar.background", &colors.tab_bar_background),
            ] {
                assert_eq!(
                    value.as_ref(),
                    Some(chrome),
                    "{name} sets {field} away from the chrome shade ({chrome})"
                );
            }
        }
    }
}
