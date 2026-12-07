#![allow(missing_docs)]

use collections::HashMap;
use gpui::{
    App, Context, Font, FontFallbacks, FontStyle, Global, Pixels, Subscription, Window, px,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
pub use settings::{FontFamilyName, IconThemeName, ThemeAppearanceMode, ThemeName};
use settings::{IntoGpui, RegisterSetting, Settings, SettingsContent};
use std::{collections::BTreeMap, sync::Arc};
use theme::{Appearance, DEFAULT_ICON_THEME_NAME, Theme, UiDensity};

const MIN_FONT_SIZE: Pixels = px(6.0);
const MAX_FONT_SIZE: Pixels = px(100.0);
const MIN_LINE_HEIGHT: f32 = 1.0;

pub(crate) fn ui_density_from_settings(val: settings::UiDensity) -> UiDensity {
    match val {
        settings::UiDensity::Compact => UiDensity::Compact,
        settings::UiDensity::Default => UiDensity::Default,
        settings::UiDensity::Comfortable => UiDensity::Comfortable,
    }
}

pub fn appearance_to_mode(appearance: Appearance) -> ThemeAppearanceMode {
    match appearance {
        Appearance::Light => ThemeAppearanceMode::Light,
        Appearance::Dark => ThemeAppearanceMode::Dark,
    }
}

/// The default `window_vibrancy_opacity`: how much of `window_opacity` the
/// backgrounds keep while vibrancy or a background image is on. Tabby's look
/// measured about 88% opaque (its 40% backgrounds are stacked several deep),
/// and Zode sits a little below it so more of what is behind the window shows
/// through. `default.json` carries the same value for the settings UI.
pub const GLASS_OPACITY: f32 = 0.80;

/// Customizable settings for the UI and theme system.
#[derive(Clone, PartialEq, RegisterSetting)]
pub struct ThemeSettings {
    /// The UI font size. Determines the size of text in the UI,
    /// as well as the size of a [gpui::Rems] unit.
    ///
    /// Changing this will impact the size of all UI elements.
    ui_font_size: Pixels,
    /// The font used for UI elements.
    pub ui_font: Font,
    /// The font size used for buffers, and the terminal.
    ///
    /// The terminal font size can be overridden using it's own setting.
    buffer_font_size: Pixels,
    /// The font used for buffers, and the terminal.
    ///
    /// The terminal font family can be overridden using it's own setting.
    pub buffer_font: Font,
    /// The font of the monospace text in the Docker and Database views:
    /// `data_tools.font_family`, else the terminal's family, else the buffer's.
    /// Fallbacks, features and weight follow the terminal's.
    pub data_font: Font,
    /// The agent font size. Determines the size of text in the agent panel. Falls back to the UI font size if unset.
    /// The agent buffer font size. Determines the size of user messages in the agent panel.
    /// The line height for buffers, and the terminal.
    ///
    /// Changing this may affect the spacing of some UI elements.
    ///
    /// The terminal font family can be overridden using it's own setting.
    pub buffer_line_height: BufferLineHeight,
    /// The current theme selection.
    pub theme: ThemeSelection,
    /// Overrides for the active theme. Only `background.appearance` is applied:
    /// it is about the window. Zode ships two fixed themes, so the colours,
    /// players, accents and syntax in it are parsed, so that an existing
    /// settings file still loads, and then ignored.
    pub experimental_theme_overrides: Option<settings::ThemeStyleContent>,
    /// Overrides per theme name, read the same way as
    /// [`Self::experimental_theme_overrides`]. The entry for the active theme is
    /// applied after it, so it wins.
    pub theme_overrides: HashMap<String, settings::ThemeStyleContent>,
    /// The current icon theme selection.
    pub icon_theme: IconThemeSelection,
    /// The density of the UI.
    /// Note: This setting is still experimental. See [this tracking issue](
    pub ui_density: UiDensity,
    /// The amount of fading applied to unnecessary code.
    pub unnecessary_code_fade: f32,
    /// How opaque the window's surfaces are, 0 to 1.
    pub window_opacity: f32,
    /// Whether the window shows what is behind it, blurred, through its
    /// backgrounds.
    pub window_vibrancy: bool,
    /// How much of `window_opacity` the backgrounds keep while vibrancy or a
    /// background image is on, 0 to 1.
    pub window_vibrancy_opacity: f32,
    /// The image behind the window's surfaces, by path. Read from there and
    /// never copied.
    pub window_background_image: Option<std::path::PathBuf>,
}

/// See [`ThemeSettings::window_background_overrides`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WindowBackgroundOverrides {
    experimental: Option<settings::WindowBackgroundContent>,
    per_theme: BTreeMap<String, settings::WindowBackgroundContent>,
}

/// Returns the name of the default theme for the given [`Appearance`].
pub fn default_theme(appearance: Appearance) -> &'static str {
    match appearance {
        Appearance::Light => settings::DEFAULT_LIGHT_THEME,
        Appearance::Dark => settings::DEFAULT_DARK_THEME,
    }
}

#[derive(Default)]
struct BufferFontSize(Pixels);

impl Global for BufferFontSize {}

#[derive(Default)]
pub(crate) struct UiFontSize(Pixels);

impl Global for UiFontSize {}

/// Represents the selection of a theme, which can be either static or dynamic.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(untagged)]
pub enum ThemeSelection {
    /// A static theme selection, represented by a single theme name.
    Static(ThemeName),
    /// A dynamic theme selection, which can change based the [ThemeMode].
    Dynamic {
        /// The mode used to determine which theme to use.
        #[serde(default)]
        mode: ThemeAppearanceMode,
        /// The theme to use for light mode.
        light: ThemeName,
        /// The theme to use for dark mode.
        dark: ThemeName,
    },
}

impl From<settings::ThemeSelection> for ThemeSelection {
    fn from(selection: settings::ThemeSelection) -> Self {
        match selection {
            settings::ThemeSelection::Static(theme) => ThemeSelection::Static(theme),
            settings::ThemeSelection::Dynamic { mode, light, dark } => {
                ThemeSelection::Dynamic { mode, light, dark }
            }
        }
    }
}

impl ThemeSelection {
    /// Returns the theme name for the selected [ThemeMode].
    pub fn name(&self, system_appearance: Appearance) -> ThemeName {
        match self {
            Self::Static(theme) => theme.clone(),
            Self::Dynamic { mode, light, dark } => match mode {
                ThemeAppearanceMode::Light => light.clone(),
                ThemeAppearanceMode::Dark => dark.clone(),
                ThemeAppearanceMode::System => match system_appearance {
                    Appearance::Light => light.clone(),
                    Appearance::Dark => dark.clone(),
                },
            },
        }
    }

    /// Returns the [ThemeMode] for the [ThemeSelection].
    pub fn mode(&self) -> Option<ThemeAppearanceMode> {
        match self {
            ThemeSelection::Static(_) => None,
            ThemeSelection::Dynamic { mode, .. } => Some(*mode),
        }
    }

    /// The appearance the selection asks for: the mode's when it pins one, the
    /// system's otherwise.
    pub fn appearance(&self, system_appearance: Appearance) -> Appearance {
        match self.mode() {
            Some(ThemeAppearanceMode::Light) => Appearance::Light,
            Some(ThemeAppearanceMode::Dark) => Appearance::Dark,
            Some(ThemeAppearanceMode::System) | None => system_appearance,
        }
    }
}

/// Represents the selection of an icon theme, which can be either static or dynamic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IconThemeSelection {
    /// A static icon theme selection, represented by a single icon theme name.
    Static(IconThemeName),
    /// A dynamic icon theme selection, which can change based on the [`ThemeMode`].
    Dynamic {
        /// The mode used to determine which theme to use.
        mode: ThemeAppearanceMode,
        /// The icon theme to use for light mode.
        light: IconThemeName,
        /// The icon theme to use for dark mode.
        dark: IconThemeName,
    },
}

impl From<settings::IconThemeSelection> for IconThemeSelection {
    fn from(selection: settings::IconThemeSelection) -> Self {
        match selection {
            settings::IconThemeSelection::Static(theme) => IconThemeSelection::Static(theme),
            settings::IconThemeSelection::Dynamic { mode, light, dark } => {
                IconThemeSelection::Dynamic { mode, light, dark }
            }
        }
    }
}

impl IconThemeSelection {
    /// Returns the icon theme name based on the given [`Appearance`].
    pub fn name(&self, system_appearance: Appearance) -> IconThemeName {
        match self {
            Self::Static(theme) => theme.clone(),
            Self::Dynamic { mode, light, dark } => match mode {
                ThemeAppearanceMode::Light => light.clone(),
                ThemeAppearanceMode::Dark => dark.clone(),
                ThemeAppearanceMode::System => match system_appearance {
                    Appearance::Light => light.clone(),
                    Appearance::Dark => dark.clone(),
                },
            },
        }
    }

    /// Returns the [`ThemeMode`] for the [`IconThemeSelection`].
    pub fn mode(&self) -> Option<ThemeAppearanceMode> {
        match self {
            IconThemeSelection::Static(_) => None,
            IconThemeSelection::Dynamic { mode, .. } => Some(*mode),
        }
    }
}

/// Sets the icon theme for the given appearance to the icon theme with the specified name.
pub fn set_icon_theme(
    current: &mut SettingsContent,
    icon_theme_name: IconThemeName,
    appearance: Appearance,
) {
    if let Some(selection) = current.theme.icon_theme.as_mut() {
        let icon_theme_to_update = match selection {
            settings::IconThemeSelection::Static(theme) => theme,
            settings::IconThemeSelection::Dynamic { mode, light, dark } => match mode {
                ThemeAppearanceMode::Light => light,
                ThemeAppearanceMode::Dark => dark,
                ThemeAppearanceMode::System => match appearance {
                    Appearance::Light => light,
                    Appearance::Dark => dark,
                },
            },
        };

        *icon_theme_to_update = icon_theme_name;
    } else {
        current.theme.icon_theme = Some(settings::IconThemeSelection::Static(icon_theme_name));
    }
}

/// Sets the theme selection to `mode` with the two Zode themes, whatever it held.
pub fn set_theme_mode(content: &mut SettingsContent, mode: ThemeAppearanceMode) {
    content.theme.theme = Some(settings::ThemeSelection::Dynamic {
        mode,
        light: ThemeName(settings::DEFAULT_LIGHT_THEME.into()),
        dark: ThemeName(settings::DEFAULT_DARK_THEME.into()),
    });
}

/// Sets the mode for the theme.
pub fn set_mode(content: &mut SettingsContent, mode: ThemeAppearanceMode) {
    set_theme_mode(content, mode);
    let theme = content.theme.as_mut();

    if let Some(selection) = theme.icon_theme.as_mut() {
        match selection {
            settings::IconThemeSelection::Static(icon_theme) => {
                *selection = settings::IconThemeSelection::Dynamic {
                    mode,
                    light: icon_theme.clone(),
                    dark: icon_theme.clone(),
                };
            }
            settings::IconThemeSelection::Dynamic {
                mode: mode_to_update,
                ..
            } => *mode_to_update = mode,
        }
    } else {
        theme.icon_theme = Some(settings::IconThemeSelection::Static(IconThemeName(
            DEFAULT_ICON_THEME_NAME.into(),
        )));
    }
}

/// The buffer's line height.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum BufferLineHeight {
    /// A less dense line height.
    #[default]
    Comfortable,
    /// The default line height.
    Standard,
    /// A custom line height, where 1.0 is the font's height. Must be at least 1.0.
    Custom(f32),
}

impl From<settings::BufferLineHeight> for BufferLineHeight {
    fn from(value: settings::BufferLineHeight) -> Self {
        match value {
            settings::BufferLineHeight::Comfortable => BufferLineHeight::Comfortable,
            settings::BufferLineHeight::Standard => BufferLineHeight::Standard,
            settings::BufferLineHeight::Custom(line_height) => {
                BufferLineHeight::Custom(line_height)
            }
        }
    }
}

impl BufferLineHeight {
    /// Returns the value of the line height.
    pub fn value(&self) -> f32 {
        match self {
            BufferLineHeight::Comfortable => 1.618,
            BufferLineHeight::Standard => 1.3,
            BufferLineHeight::Custom(line_height) => *line_height,
        }
    }
}

impl ThemeSettings {
    /// Returns the buffer font size.
    pub fn buffer_font_size(&self, cx: &App) -> Pixels {
        let font_size = cx
            .try_global::<BufferFontSize>()
            .map(|size| size.0)
            .unwrap_or(self.buffer_font_size);
        clamp_font_size(font_size)
    }

    /// Returns the UI font size.
    pub fn ui_font_size(&self, cx: &App) -> Pixels {
        let font_size = cx
            .try_global::<UiFontSize>()
            .map(|size| size.0)
            .unwrap_or(self.ui_font_size);
        clamp_font_size(font_size)
    }

    /// Returns the agent panel font size. Falls back to the UI font size if unset.
    /// Returns the agent panel buffer font size.
    /// Returns the buffer font size, read from the settings.
    ///
    /// The real buffer font size is stored in-memory, to support temporary font size changes.
    /// Use [`Self::buffer_font_size`] to get the real font size.
    pub fn buffer_font_size_settings(&self) -> Pixels {
        self.buffer_font_size
    }

    /// Returns the UI font size, read from the settings.
    ///
    /// The real UI font size is stored in-memory, to support temporary font size changes.
    /// Use [`Self::ui_font_size`] to get the real font size.
    pub fn ui_font_size_settings(&self) -> Pixels {
        self.ui_font_size
    }

    /// Returns the agent font size, read from the settings.
    ///
    /// The real agent font size is stored in-memory, to support temporary font size changes.
    /// Returns the agent buffer font size, read from the settings.
    ///
    /// The real agent buffer font size is stored in-memory, to support temporary font size changes.
    /// Returns the buffer's line height.
    pub fn line_height(&self) -> f32 {
        f32::max(self.buffer_line_height.value(), MIN_LINE_HEIGHT)
    }

    /// Applies the window background override, then the window effects, to
    /// `arc_theme`.
    ///
    /// The colour overrides in the settings are not applied; see
    /// [`Self::theme_overrides`]. The effects come last because they are about
    /// the window and hold whichever theme is picked.
    pub fn apply_theme_overrides(&self, arc_theme: Arc<Theme>) -> Arc<Theme> {
        let mut theme = (*arc_theme).clone();
        let override_for_theme = self
            .theme_overrides
            .get(theme.name.as_ref())
            .and_then(|overrides| overrides.window_background_appearance);
        let experimental_override = self
            .experimental_theme_overrides
            .as_ref()
            .and_then(|overrides| overrides.window_background_appearance);
        if let Some(appearance) = override_for_theme.or(experimental_override) {
            theme.styles.window_background_appearance = appearance.into_gpui();
        }
        crate::apply_window_effects(&mut theme, self.window_effects());
        Arc::new(theme)
    }

    /// The part of the theme overrides that `apply_theme_overrides` reads, kept
    /// to compare one settings load with the next: the theme has to be rebuilt
    /// when it changes, and for nothing else in the overrides.
    pub(crate) fn window_background_overrides(&self) -> WindowBackgroundOverrides {
        WindowBackgroundOverrides {
            experimental: self
                .experimental_theme_overrides
                .as_ref()
                .and_then(|overrides| overrides.window_background_appearance),
            per_theme: self
                .theme_overrides
                .iter()
                .filter_map(|(name, overrides)| {
                    Some((name.clone(), overrides.window_background_appearance?))
                })
                .collect(),
        }
    }

    /// How opaque the window's backgrounds are. With vibrancy or a background
    /// image it is `window_vibrancy_opacity` of `window_opacity`, so the glass
    /// shows as soon as either is turned on, as it does in Tabby; without
    /// either it is `window_opacity` as set.
    pub fn background_opacity(&self) -> f32 {
        if self.window_vibrancy || self.window_background_image.is_some() {
            self.window_opacity * self.window_vibrancy_opacity
        } else {
            self.window_opacity
        }
    }

    /// Where the platform cannot make only the backgrounds see-through, the
    /// background image is laid over the window instead, at this opacity: the
    /// window at `background_opacity` over the image looks like the image at
    /// `1 - background_opacity` over the window.
    pub fn background_image_opacity(&self) -> f32 {
        1.0 - self.background_opacity()
    }

    /// The window's see-through settings, as the theme needs them.
    pub fn window_effects(&self) -> crate::WindowEffects {
        crate::WindowEffects {
            opacity: self.background_opacity(),
            vibrancy: self.window_vibrancy,
            has_background_image: self.window_background_image.is_some(),
        }
    }
}

/// Observe changes to the adjusted buffer font size.
pub fn observe_buffer_font_size_adjustment<V: 'static>(
    cx: &mut Context<V>,
    f: impl 'static + Fn(&mut V, &mut Context<V>),
) -> Subscription {
    cx.observe_global::<BufferFontSize>(f)
}

/// Observe changes to the adjusted UI font size.
pub fn observe_ui_font_size_adjustment<V: 'static>(
    cx: &mut Context<V>,
    f: impl 'static + Fn(&mut V, &mut Context<V>),
) -> Subscription {
    cx.observe_global::<UiFontSize>(f)
}

/// Gets the font size, adjusted by the difference between the current buffer font size and the one set in the settings.
pub fn adjusted_font_size(size: Pixels, cx: &App) -> Pixels {
    let adjusted_font_size =
        if let Some(BufferFontSize(adjusted_size)) = cx.try_global::<BufferFontSize>() {
            let buffer_font_size = ThemeSettings::get_global(cx).buffer_font_size;
            let delta = *adjusted_size - buffer_font_size;
            size + delta
        } else {
            size
        };
    clamp_font_size(adjusted_font_size)
}

/// Adjusts the buffer font size, without persisting the result in the settings.
/// This will be effective until the app is restarted.
pub fn adjust_buffer_font_size(cx: &mut App, f: impl FnOnce(Pixels) -> Pixels) {
    let buffer_font_size = ThemeSettings::get_global(cx).buffer_font_size;
    let adjusted_size = cx
        .try_global::<BufferFontSize>()
        .map_or(buffer_font_size, |adjusted_size| adjusted_size.0);
    cx.set_global(BufferFontSize(clamp_font_size(f(adjusted_size))));
    cx.refresh_windows();
}

/// Resets the buffer font size to the default value.
pub fn reset_buffer_font_size(cx: &mut App) {
    if cx.has_global::<BufferFontSize>() {
        cx.remove_global::<BufferFontSize>();
        cx.refresh_windows();
    }
}

#[allow(missing_docs)]
pub fn setup_ui_font(window: &mut Window, cx: &mut App) -> gpui::Font {
    let (ui_font, ui_font_size) = ui_font_and_size(cx);
    window.set_rem_size(ui_font_size);
    ui_font
}

/// The UI font and its size, for a view that scopes them itself rather than
/// setting the window's rem the way the workspace root does.
pub fn ui_font_and_size(cx: &App) -> (gpui::Font, Pixels) {
    let theme_settings = ThemeSettings::get_global(cx);
    (
        theme_settings.ui_font.clone(),
        theme_settings.ui_font_size(cx),
    )
}

/// Sets the adjusted UI font size.
pub fn adjust_ui_font_size(cx: &mut App, f: impl FnOnce(Pixels) -> Pixels) {
    let ui_font_size = ThemeSettings::get_global(cx).ui_font_size(cx);
    let adjusted_size = cx
        .try_global::<UiFontSize>()
        .map_or(ui_font_size, |adjusted_size| adjusted_size.0);
    cx.set_global(UiFontSize(clamp_font_size(f(adjusted_size))));
    cx.refresh_windows();
}

/// Resets the UI font size to the default value.
pub fn reset_ui_font_size(cx: &mut App) {
    if cx.has_global::<UiFontSize>() {
        cx.remove_global::<UiFontSize>();
        cx.refresh_windows();
    }
}

/// Sets the adjusted font size of agent responses in the agent panel.
/// Resets the agent response font size in the agent panel to the default value.
/// Sets the adjusted font size of user messages in the agent panel.
/// Resets the user message font size in the agent panel to the default value.
/// Ensures font size is within the valid range.
pub fn clamp_font_size(size: Pixels) -> Pixels {
    size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
}

/// The font of the Docker and Database views, resolved here once so that no
/// crate drawing them has to depend on the terminal's.
pub(crate) fn data_font_from_settings(content: &SettingsContent, buffer_font: &Font) -> Font {
    let terminal = content.terminal.as_ref();
    let family = content
        .data_tools
        .as_ref()
        .and_then(|data_tools| data_tools.font_family.as_ref())
        .or_else(|| terminal.and_then(|terminal| terminal.font_family.as_ref()))
        .map_or_else(
            || buffer_font.family.clone(),
            |family| family.0.clone().into(),
        );
    let fallbacks = terminal
        .and_then(|terminal| terminal.font_fallbacks.clone())
        .map_or_else(
            || buffer_font.fallbacks.clone(),
            |fallbacks| font_fallbacks_from_settings(Some(fallbacks)),
        );
    // Ligatures off unless the terminal says otherwise, as the terminal does:
    // `->` and `!=` in a log line or a cell must read as typed.
    let features = terminal
        .and_then(|terminal| terminal.font_features.clone())
        .map_or_else(gpui::FontFeatures::disable_ligatures, IntoGpui::into_gpui);
    let weight = terminal
        .and_then(|terminal| terminal.font_weight)
        .map_or(buffer_font.weight, IntoGpui::into_gpui);
    Font {
        family,
        features,
        fallbacks,
        weight,
        style: FontStyle::default(),
    }
}

fn font_fallbacks_from_settings(
    fallbacks: Option<Vec<settings::FontFamilyName>>,
) -> Option<FontFallbacks> {
    fallbacks.map(|fallbacks| {
        FontFallbacks::from_fonts(
            fallbacks
                .into_iter()
                .map(|font_family| font_family.0.to_string())
                .collect(),
        )
    })
}

impl settings::Settings for ThemeSettings {
    fn from_settings(content: &settings::SettingsContent) -> Self {
        let full_content = content;
        let content = &content.theme;
        let theme_selection: ThemeSelection = content.theme.clone().unwrap().into();
        let icon_theme_selection: IconThemeSelection = content.icon_theme.clone().unwrap().into();
        let buffer_font = Font {
            family: content
                .buffer_font_family
                .as_ref()
                .unwrap()
                .0
                .clone()
                .into(),
            features: content.buffer_font_features.clone().unwrap().into_gpui(),
            fallbacks: font_fallbacks_from_settings(content.buffer_font_fallbacks.clone()),
            weight: content.buffer_font_weight.unwrap().into_gpui(),
            style: FontStyle::default(),
        };
        Self {
            ui_font_size: clamp_font_size(content.ui_font_size.unwrap().into_gpui()),
            ui_font: Font {
                family: content.ui_font_family.as_ref().unwrap().0.clone().into(),
                features: content.ui_font_features.clone().unwrap().into_gpui(),
                fallbacks: font_fallbacks_from_settings(content.ui_font_fallbacks.clone()),
                weight: content.ui_font_weight.unwrap().into_gpui(),
                style: Default::default(),
            },
            data_font: data_font_from_settings(full_content, &buffer_font),
            buffer_font,
            buffer_font_size: clamp_font_size(content.buffer_font_size.unwrap().into_gpui()),
            buffer_line_height: content.buffer_line_height.unwrap().into(),
            theme: theme_selection,
            experimental_theme_overrides: content.experimental_theme_overrides.clone(),
            theme_overrides: content.theme_overrides.clone(),
            icon_theme: icon_theme_selection,
            ui_density: ui_density_from_settings(content.ui_density.unwrap_or_default()),
            unnecessary_code_fade: content.unnecessary_code_fade.unwrap().0.clamp(0.0, 0.9),
            window_opacity: content
                .window_opacity
                .map_or(1.0, |opacity| opacity.0)
                .clamp(0.0, 1.0),
            window_vibrancy: content.window_vibrancy.unwrap_or(false),
            window_vibrancy_opacity: content
                .window_vibrancy_opacity
                .map_or(GLASS_OPACITY, |opacity| opacity.0)
                .clamp(0.0, 1.0),
            window_background_image: content
                .window_background_image
                .as_ref()
                .map(|path| path.0.trim())
                .filter(|path| !path.is_empty())
                .map(|path| match path.strip_prefix("~/") {
                    Some(rest) => util::paths::home_dir().join(rest),
                    None => std::path::PathBuf::from(path),
                }),
        }
    }
}
