use std::sync::Arc;
use std::{fmt::Debug, path::Path};

use anyhow::Result;
use collections::HashMap;
use gpui::{App, AssetSource, Global, SharedString};
use parking_lot::RwLock;
use thiserror::Error;

use crate::{
    Appearance, AppearanceContent, ChevronIcons, DEFAULT_DARK_THEME, DEFAULT_ICON_THEME_NAME,
    DEFAULT_LIGHT_THEME, DirectoryIcons, IconDefinition, IconTheme, IconThemeFamilyContent, Theme,
    ThemeFamily, default_icon_theme,
};

/// The metadata for a theme.
#[derive(Debug, Clone)]
pub struct ThemeMeta {
    /// The name of the theme.
    pub name: SharedString,
    /// The appearance of the theme.
    pub appearance: Appearance,
}

/// An error indicating that the theme with the given name was not found.
///
/// Only reachable if the registry holds neither bundled theme, which
/// [`ThemeRegistry::new`] rules out.
#[derive(Debug, Error, Clone)]
#[error("theme not found: {0}")]
pub struct ThemeNotFoundError(pub SharedString);

fn is_bundled_name(name: &str) -> bool {
    name == DEFAULT_DARK_THEME || name == DEFAULT_LIGHT_THEME
}

/// An error indicating that the icon theme with the given name was not found.
#[derive(Debug, Error, Clone)]
#[error("icon theme not found: {0}")]
pub struct IconThemeNotFoundError(pub SharedString);

/// The global [`ThemeRegistry`].
///
/// This newtype exists for obtaining a unique [`TypeId`](std::any::TypeId) when
/// inserting the [`ThemeRegistry`] into the context as a global.
///
/// This should not be exposed outside of this module.
#[derive(Default)]
struct GlobalThemeRegistry(Arc<ThemeRegistry>);

impl std::ops::DerefMut for GlobalThemeRegistry {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl std::ops::Deref for GlobalThemeRegistry {
    type Target = Arc<ThemeRegistry>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Global for GlobalThemeRegistry {}

struct ThemeRegistryState {
    themes: HashMap<SharedString, Arc<Theme>>,
    icon_themes: HashMap<SharedString, Arc<IconTheme>>,
    /// Whether the extensions have been loaded yet.
    extensions_loaded: bool,
}

/// The registry for themes.
pub struct ThemeRegistry {
    state: RwLock<ThemeRegistryState>,
    assets: Box<dyn AssetSource>,
}

impl ThemeRegistry {
    /// Returns the global [`ThemeRegistry`].
    pub fn global(cx: &App) -> Arc<Self> {
        cx.global::<GlobalThemeRegistry>().0.clone()
    }

    /// Returns the global [`ThemeRegistry`].
    ///
    /// Inserts a default [`ThemeRegistry`] if one does not yet exist.
    pub fn default_global(cx: &mut App) -> Arc<Self> {
        cx.default_global::<GlobalThemeRegistry>().0.clone()
    }

    /// Returns the global [`ThemeRegistry`] if it exists.
    pub fn try_global(cx: &mut App) -> Option<Arc<Self>> {
        cx.try_global::<GlobalThemeRegistry>().map(|t| t.0.clone())
    }

    /// Sets the global [`ThemeRegistry`].
    pub(crate) fn set_global(assets: Box<dyn AssetSource>, cx: &mut App) {
        cx.set_global(GlobalThemeRegistry(Arc::new(ThemeRegistry::new(assets))));
    }

    /// Returns the asset source used by this registry.
    pub fn assets(&self) -> &dyn AssetSource {
        self.assets.as_ref()
    }

    /// Creates a new [`ThemeRegistry`] with the given [`AssetSource`].
    pub fn new(assets: Box<dyn AssetSource>) -> Self {
        let registry = Self {
            state: RwLock::new(ThemeRegistryState {
                themes: HashMap::default(),
                icon_themes: HashMap::default(),
                extensions_loaded: false,
            }),
            assets,
        };

        // The compile-time pair stands in until the bundled asset file replaces it,
        // and is what tests and a failed asset load run on.
        registry.insert_theme_families([crate::fallback_themes::zode_fallback_themes()]);

        registry
    }

    /// Returns whether the extensions have been loaded.
    pub fn extensions_loaded(&self) -> bool {
        self.state.read().extensions_loaded
    }

    /// Sets the flag indicating that the extensions have loaded.
    pub fn set_extensions_loaded(&self) {
        self.state.write().extensions_loaded = true;
    }

    /// Inserts the given theme families into the registry.
    ///
    /// Only the two bundled themes are accepted; see [`Self::get`].
    pub fn insert_theme_families(&self, families: impl IntoIterator<Item = ThemeFamily>) {
        for family in families.into_iter() {
            self.insert_themes(family.themes);
        }
    }

    /// Registers theme families for use in tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn register_test_themes(&self, families: impl IntoIterator<Item = ThemeFamily>) {
        let mut state = self.state.write();
        for theme in families.into_iter().flat_map(|family| family.themes) {
            state.themes.insert(theme.name.clone(), Arc::new(theme));
        }
    }

    /// Registers icon themes for use in tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn register_test_icon_themes(&self, icon_themes: impl IntoIterator<Item = IconTheme>) {
        let mut state = self.state.write();
        for icon_theme in icon_themes {
            state
                .icon_themes
                .insert(icon_theme.name.clone(), Arc::new(icon_theme));
        }
    }

    /// Inserts the given themes into the registry.
    ///
    /// A theme is accepted only under one of the two bundled names. Zode ships
    /// "Zode Dark" and "Zode Light" and nothing else is selectable, so a family
    /// from an extension or from the user's themes folder has no way in: it would
    /// be listed, never chosen, and a bundled name taken by it would repaint the
    /// built-in theme for everyone.
    pub fn insert_themes(&self, themes: impl IntoIterator<Item = Theme>) {
        let mut state = self.state.write();
        for theme in themes.into_iter() {
            if is_bundled_name(&theme.name) {
                state.themes.insert(theme.name.clone(), Arc::new(theme));
            } else {
                log::debug!(
                    "not registering theme {:?}: only the bundled themes are",
                    theme.name
                );
            }
        }
    }

    /// Removes the themes with the given names from the registry.
    ///
    /// The bundled themes are not removable. Every lookup resolves to them (see
    /// [`Self::get`]), and an extension being uninstalled is enough to reach this
    /// with their names in hand.
    pub fn remove_user_themes(&self, themes_to_remove: &[SharedString]) {
        self.state
            .write()
            .themes
            .retain(|name, _| is_bundled_name(name) || !themes_to_remove.contains(name))
    }

    /// Returns the names of all themes in the registry.
    pub fn list_names(&self) -> Vec<SharedString> {
        let mut names = self.state.read().themes.keys().cloned().collect::<Vec<_>>();
        names.sort();
        names
    }

    /// Returns the metadata of all themes in the registry.
    pub fn list(&self) -> Vec<ThemeMeta> {
        self.state
            .read()
            .themes
            .values()
            .map(|theme| ThemeMeta {
                name: theme.name.clone(),
                appearance: theme.appearance(),
            })
            .collect()
    }

    /// Returns the bundled theme with the given name, if that is one.
    pub fn find(&self, name: &str) -> Option<Arc<Theme>> {
        self.state.read().themes.get(name).cloned()
    }

    /// Returns the theme with the given name, or the dark theme when the name is
    /// not one of the bundled two.
    ///
    /// **The name is only a preference.** The theme set is fixed: a `theme` written
    /// into settings by an older version or another editor, and a theme an
    /// extension ships, all resolve here, and none of them can fail. Use
    /// [`Self::find`] to tell a bundled name from any other, and
    /// [`Self::get_for_appearance`] to answer "the light one" or "the dark one".
    pub fn get(&self, name: &str) -> Result<Arc<Theme>, ThemeNotFoundError> {
        let state = self.state.read();
        state
            .themes
            .get(name)
            .or_else(|| state.themes.get(DEFAULT_DARK_THEME))
            .cloned()
            .ok_or_else(|| ThemeNotFoundError(DEFAULT_DARK_THEME.into()))
    }

    /// Returns the bundled theme of the given appearance.
    pub fn get_for_appearance(
        &self,
        appearance: Appearance,
    ) -> Result<Arc<Theme>, ThemeNotFoundError> {
        self.get(match appearance {
            Appearance::Light => DEFAULT_LIGHT_THEME,
            Appearance::Dark => DEFAULT_DARK_THEME,
        })
    }

    /// Returns the default icon theme, the set made for dark surfaces.
    pub fn default_icon_theme(&self) -> Result<Arc<IconTheme>, IconThemeNotFoundError> {
        self.get_icon_theme(DEFAULT_ICON_THEME_NAME)
    }

    /// Returns the metadata of all icon themes in the registry.
    ///
    /// Always exactly one: this build ships a single icon theme and does not offer
    /// a choice of them — see [`Self::get_icon_theme`]. It is drawn once per
    /// appearance, but under one name, so that is still one entry.
    pub fn list_icon_themes(&self) -> Vec<ThemeMeta> {
        vec![ThemeMeta {
            name: DEFAULT_ICON_THEME_NAME.into(),
            appearance: Appearance::Dark,
        }]
    }

    /// Returns this build's icon theme, whatever was asked for.
    ///
    /// **The name is deliberately ignored.** The icon set is fixed: a `icon_theme`
    /// written into settings, an icon theme contributed by an extension, and the
    /// icon-theme picker all resolve here, and all get the same answer. That is the
    /// intent — the file icons are part of what this build *is*, not a preference.
    ///
    /// Locked here rather than by deleting the setting and every control that
    /// reaches it: the resolution path is shared with the *colour* theme, which is
    /// freely configurable, and pulling the icon half out of those functions would
    /// put a working feature at risk to remove a dead one.
    ///
    /// The answer is the dark-surface set; callers that know the surface use
    /// [`Self::icon_theme_for_appearance`]. It stays a `Result` because extension
    /// plumbing resolves icon themes by name and expects a miss to be possible.
    pub fn get_icon_theme(&self, _name: &str) -> Result<Arc<IconTheme>, IconThemeNotFoundError> {
        Ok(crate::default_icon_theme())
    }

    /// Returns the icon set made for `appearance`: its tints are baked into the
    /// artwork, so the one drawn on a light surface is not the one drawn on a dark
    /// one. Both carry the same name and the same associations.
    pub fn icon_theme_for_appearance(&self, appearance: Appearance) -> Arc<IconTheme> {
        crate::icon_theme_for_appearance(appearance)
    }

    /// Removes the icon themes with the given names from the registry.
    ///
    /// The built-in icon theme is not in the registry's table at all — it is
    /// served directly — so an extension being uninstalled cannot take the file
    /// icons with it, whatever names it passes.
    pub fn remove_icon_themes(&self, icon_themes_to_remove: &[SharedString]) {
        self.state
            .write()
            .icon_themes
            .retain(|name, _| !icon_themes_to_remove.contains(name))
    }

    /// Loads the icon theme from the icon theme family and adds it to the registry.
    ///
    /// The `icons_root_dir` parameter indicates the root directory from which
    /// the relative paths to icons in the theme should be resolved against.
    pub fn load_icon_theme(
        &self,
        icon_theme_family: IconThemeFamilyContent,
        icons_root_dir: &Path,
    ) -> Result<()> {
        let resolve_icon_path = |path: SharedString| {
            icons_root_dir
                .join(path.as_ref())
                .to_string_lossy()
                .to_string()
                .into()
        };

        let default_icon_theme = default_icon_theme();

        let mut state = self.state.write();
        for icon_theme in icon_theme_family.themes {
            let mut file_stems = default_icon_theme.file_stems.clone();
            file_stems.extend(icon_theme.file_stems);

            let mut file_suffixes = default_icon_theme.file_suffixes.clone();
            file_suffixes.extend(icon_theme.file_suffixes);

            let mut named_directory_icons = default_icon_theme.named_directory_icons.clone();
            named_directory_icons.extend(icon_theme.named_directory_icons.into_iter().map(
                |(key, value)| {
                    (
                        key,
                        DirectoryIcons {
                            collapsed: value.collapsed.map(resolve_icon_path),
                            expanded: value.expanded.map(resolve_icon_path),
                        },
                    )
                },
            ));

            let icon_theme = IconTheme {
                id: uuid::Uuid::new_v4().to_string(),
                name: icon_theme.name.into(),
                appearance: match icon_theme.appearance {
                    AppearanceContent::Light => Appearance::Light,
                    AppearanceContent::Dark => Appearance::Dark,
                },
                directory_icons: DirectoryIcons {
                    collapsed: icon_theme.directory_icons.collapsed.map(resolve_icon_path),
                    expanded: icon_theme.directory_icons.expanded.map(resolve_icon_path),
                },
                named_directory_icons,
                chevron_icons: ChevronIcons {
                    collapsed: icon_theme.chevron_icons.collapsed.map(resolve_icon_path),
                    expanded: icon_theme.chevron_icons.expanded.map(resolve_icon_path),
                },
                file_stems,
                file_suffixes,
                file_icons: icon_theme
                    .file_icons
                    .into_iter()
                    .map(|(key, icon)| {
                        (
                            key,
                            IconDefinition {
                                path: resolve_icon_path(icon.path),
                            },
                        )
                    })
                    .collect(),
            };

            // The built-in name is reserved. Every lookup resolves to this one key
            // now (see `get_icon_theme`), so an extension shipping an icon theme
            // that happens to carry the same name would replace every file icon in
            // the editor for anyone who installs it — and with the user's own
            // `icon_theme` setting no longer consulted, there would be no way to
            // pick something else. Loading it is fine; taking the name is not.
            if icon_theme.name.as_ref() == DEFAULT_ICON_THEME_NAME {
                log::warn!(
                    "an extension contributed an icon theme named {DEFAULT_ICON_THEME_NAME:?}, \
                     which is the built-in set's reserved name -- ignoring it"
                );
                continue;
            }

            state
                .icon_themes
                .insert(icon_theme.name.clone(), Arc::new(icon_theme));
        }

        Ok(())
    }
}

impl Default for ThemeRegistry {
    fn default() -> Self {
        Self::new(Box::new(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::IconThemeContent;

    /// An icon theme family the way an extension ships one — enough to register,
    /// nothing more.
    fn contributed_family(theme_name: &str) -> IconThemeFamilyContent {
        IconThemeFamilyContent {
            name: "Contributed".into(),
            author: "an extension".into(),
            themes: vec![IconThemeContent {
                name: theme_name.into(),
                appearance: AppearanceContent::Dark,
                directory_icons: Default::default(),
                named_directory_icons: Default::default(),
                chevron_icons: Default::default(),
                file_stems: Default::default(),
                file_suffixes: Default::default(),
                file_icons: Default::default(),
            }],
        }
    }

    fn theme_named(name: &str, appearance: Appearance) -> Theme {
        let mut theme = crate::fallback_themes::fallback_theme(appearance);
        theme.name = name.to_string().into();
        theme
    }

    fn family_of(themes: Vec<Theme>) -> ThemeFamily {
        ThemeFamily {
            id: "test".into(),
            name: "Test".into(),
            author: String::new().into(),
            themes,
            scales: crate::default_color_scales(),
        }
    }

    fn zode_names() -> Vec<SharedString> {
        vec![
            crate::DEFAULT_DARK_THEME.into(),
            crate::DEFAULT_LIGHT_THEME.into(),
        ]
    }

    /// The fixed pair, whatever else is asked of the registry.
    #[test]
    fn a_fresh_registry_lists_exactly_the_two_themes() {
        assert_eq!(ThemeRegistry::default().list_names(), zode_names());
    }

    /// An old setting, a hand-typed name or a theme an extension used to ship all
    /// still resolve, to the dark theme.
    #[test]
    fn a_name_that_is_not_bundled_resolves_to_the_dark_theme() {
        let registry = ThemeRegistry::default();
        for asked_for in ["One Dark", "", "zode dark", "Ayu Light"] {
            assert_eq!(
                registry
                    .get(asked_for)
                    .map(|theme| theme.name.to_string())
                    .ok(),
                Some(crate::DEFAULT_DARK_THEME.to_string()),
                "asking for {asked_for:?}"
            );
        }
        assert_eq!(
            registry
                .get(crate::DEFAULT_LIGHT_THEME)
                .map(|theme| theme.appearance)
                .ok(),
            Some(Appearance::Light),
            "the light theme is still reachable by its own name"
        );
    }

    #[test]
    fn the_theme_for_an_appearance_is_the_one_of_that_appearance() {
        let registry = ThemeRegistry::default();
        for (appearance, name) in [
            (Appearance::Dark, crate::DEFAULT_DARK_THEME),
            (Appearance::Light, crate::DEFAULT_LIGHT_THEME),
        ] {
            let theme = registry.get_for_appearance(appearance).ok();
            assert_eq!(theme.as_ref().map(|theme| theme.name.as_ref()), Some(name));
            assert_eq!(theme.map(|theme| theme.appearance), Some(appearance));
        }
    }

    /// Families arrive from a bundled asset file and from nowhere else; a family
    /// carrying any other name is dropped rather than listed.
    #[test]
    fn a_theme_with_another_name_is_not_accepted() {
        let registry = ThemeRegistry::default();
        registry.insert_theme_families([family_of(vec![
            theme_named("One Dark", Appearance::Dark),
            theme_named("Gruvbox", Appearance::Light),
        ])]);

        assert_eq!(registry.list_names(), zode_names());
        assert_eq!(
            registry
                .get("Gruvbox")
                .map(|theme| theme.name.to_string())
                .ok(),
            Some(crate::DEFAULT_DARK_THEME.to_string())
        );
    }

    /// Uninstalling an extension reaches `remove_user_themes` with whatever names
    /// it carried; the bundled pair must survive that.
    #[test]
    fn the_bundled_themes_cannot_be_removed() {
        let registry = ThemeRegistry::default();
        registry.remove_user_themes(&zode_names());

        assert_eq!(registry.list_names(), zode_names());
    }

    /// The locked contract, asserted directly rather than inferred from the
    /// icons that come out the other end.
    #[test]
    fn get_icon_theme_ignores_the_name_argument() {
        let registry = ThemeRegistry::default();
        registry
            .load_icon_theme(contributed_family("Something Else"), Path::new("icons"))
            .unwrap();

        for asked_for in [
            "Something Else",
            "a name nothing registered",
            "",
            DEFAULT_ICON_THEME_NAME,
        ] {
            assert_eq!(
                registry.get_icon_theme(asked_for).unwrap().name.as_ref(),
                DEFAULT_ICON_THEME_NAME,
                "asking for {asked_for:?} must still resolve to the built-in set"
            );
        }
    }

    #[test]
    fn the_icon_theme_is_zode_icons() {
        let registry = ThemeRegistry::default();
        assert_eq!(
            registry.get_icon_theme("").unwrap().name.as_ref(),
            "Zode Icons"
        );
        assert_eq!(
            registry
                .get_icon_theme("Material Icon Theme")
                .unwrap()
                .name
                .as_ref(),
            "Zode Icons"
        );
    }

    /// One name for the setting, two sets of artwork: the tints are baked into
    /// the files, so a light surface needs its own.
    #[test]
    fn the_icon_theme_for_an_appearance_draws_from_that_appearances_set() {
        let registry = ThemeRegistry::default();
        for (appearance, directory) in
            [(Appearance::Dark, "/dark/"), (Appearance::Light, "/light/")]
        {
            let theme = registry.icon_theme_for_appearance(appearance);
            assert_eq!(theme.name.as_ref(), DEFAULT_ICON_THEME_NAME);
            assert_eq!(theme.appearance, appearance);
            assert!(
                theme
                    .file_icons
                    .values()
                    .all(|icon| icon.path.contains(directory)),
                "{appearance:?}"
            );
        }
    }

    #[test]
    fn only_zode_icons_are_listed() {
        let registry = ThemeRegistry::default();
        registry
            .load_icon_theme(contributed_family("Something Else"), Path::new("icons"))
            .unwrap();

        let names = registry
            .list_icon_themes()
            .into_iter()
            .map(|meta| meta.name.to_string())
            .collect::<Vec<_>>();
        assert_eq!(names, vec!["Zode Icons".to_string()]);
    }

    /// A registered-but-unreachable theme must not be advertised as a choice —
    /// this is what the settings JSON schema enumerates.
    #[test]
    fn list_icon_themes_reports_exactly_one() {
        let registry = ThemeRegistry::default();
        registry
            .load_icon_theme(contributed_family("Something Else"), Path::new("icons"))
            .unwrap();

        let listed = registry.list_icon_themes();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name.as_ref(), DEFAULT_ICON_THEME_NAME);
    }

    /// The name is reserved. An extension taking it would silently replace every
    /// file icon in the editor, and with the user's setting no longer consulted
    /// there would be nothing to switch back to.
    #[test]
    fn an_extension_cannot_take_the_built_in_name() {
        let registry = ThemeRegistry::default();
        let built_in = registry.get_icon_theme("").unwrap();

        registry
            .load_icon_theme(
                contributed_family(DEFAULT_ICON_THEME_NAME),
                Path::new("icons"),
            )
            .unwrap();

        let after = registry.get_icon_theme("").unwrap();
        assert_eq!(
            after.id, built_in.id,
            "the built-in set must still be the one served"
        );
        assert!(
            !after.file_suffixes.is_empty(),
            "and it must still carry its associations"
        );
    }

    /// Uninstalling an extension must not be able to take the icons with it.
    #[test]
    fn the_built_in_icon_theme_cannot_be_removed() {
        let registry = ThemeRegistry::default();
        registry.remove_icon_themes(&[DEFAULT_ICON_THEME_NAME.into()]);

        assert_eq!(
            registry.get_icon_theme("").unwrap().name.as_ref(),
            DEFAULT_ICON_THEME_NAME
        );
    }
}
