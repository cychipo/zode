use anyhow::Result;
use serde_json::{Map, Value};

use crate::migrations::migrate_settings;

const ZODE_DARK: &str = "Zode Dark";
const ZODE_LIGHT: &str = "Zode Light";
const ZODE_ICONS: &str = "Zode Icons";

const RENAMES: [(&str, &str); 2] = [("Dark 2026", ZODE_DARK), ("Light 2026", ZODE_LIGHT)];

#[derive(Clone, Copy)]
enum Slot {
    Light,
    Dark,
}

/// Zode ships two themes and nothing else resolves any more, so a `theme` that names
/// anything else would fail to load. The 2026 names move to their Zode names; any
/// other name moves to the Zode theme of the same appearance, taken from the slot it
/// sits in or, failing that, from the name itself. A bare name with no hint of its
/// appearance is dropped, so the default applies.
pub fn move_themes_to_zode_dark_and_light(value: &mut Value) -> Result<()> {
    migrate_settings(value, &mut migrate_one)
}

/// The file icons are one built-in set, "Zode Icons", and nothing else resolves, so
/// an `icon_theme` that names anything else would point at a set that is gone.
/// Every name, in a bare value or in either slot of the `{ mode, light, dark }`
/// form, moves to it. A missing key stays missing.
pub fn move_icon_theme_to_zode_icons(value: &mut Value) -> Result<()> {
    migrate_settings(value, &mut migrate_icon_theme)
}

fn migrate_icon_theme(obj: &mut Map<String, Value>) -> Result<()> {
    match obj.get_mut("icon_theme") {
        Some(Value::String(name)) => set_zode_icons(name),
        Some(Value::Object(selection)) => {
            for key in ["light", "dark"] {
                if let Some(Value::String(name)) = selection.get_mut(key) {
                    set_zode_icons(name);
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn set_zode_icons(name: &mut String) {
    if name != ZODE_ICONS {
        *name = ZODE_ICONS.to_string();
    }
}

fn zode_name(name: &str, slot: Option<Slot>) -> Option<&'static str> {
    if let Some((_, renamed)) = RENAMES.iter().find(|(old, _)| *old == name) {
        return Some(renamed);
    }
    if name == ZODE_DARK {
        return Some(ZODE_DARK);
    }
    if name == ZODE_LIGHT {
        return Some(ZODE_LIGHT);
    }
    match slot {
        Some(Slot::Dark) => Some(ZODE_DARK),
        Some(Slot::Light) => Some(ZODE_LIGHT),
        // "dark" is checked first so a name that says both reads as dark: a light
        // theme is rarely described as dark, but "Light Dark Hybrid" is not worth a
        // guess either way.
        None => {
            let lowercase = name.to_lowercase();
            if lowercase.contains("dark") {
                Some(ZODE_DARK)
            } else if lowercase.contains("light") {
                Some(ZODE_LIGHT)
            } else {
                None
            }
        }
    }
}

fn migrate_one(obj: &mut Map<String, Value>) -> Result<()> {
    let mut remove_theme = false;
    match obj.get_mut("theme") {
        Some(Value::String(name)) => match zode_name(name, None) {
            Some(renamed) => *name = renamed.to_string(),
            None => remove_theme = true,
        },
        Some(Value::Object(selection)) => {
            for (key, slot) in [("light", Slot::Light), ("dark", Slot::Dark)] {
                if let Some(Value::String(name)) = selection.get_mut(key)
                    && let Some(renamed) = zode_name(name, Some(slot))
                {
                    *name = renamed.to_string();
                }
            }
        }
        _ => {}
    }
    if remove_theme {
        obj.remove("theme");
    }

    if let Some(Value::Object(overrides)) = obj.get_mut("theme_overrides") {
        for (old, renamed) in RENAMES {
            // An override already written for the new name is the one in effect.
            if overrides.contains_key(renamed) {
                continue;
            }
            if let Some(style) = overrides.remove(old) {
                overrides.insert(renamed.to_string(), style);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn migrate(input: Value) -> Value {
        let mut value = input;
        move_themes_to_zode_dark_and_light(&mut value).unwrap();
        value
    }

    #[test]
    fn the_2026_theme_names_become_the_zode_names() {
        assert_eq!(
            migrate(json!({ "theme": "Dark 2026" })),
            json!({ "theme": "Zode Dark" })
        );
        assert_eq!(
            migrate(json!({ "theme": "Light 2026" })),
            json!({ "theme": "Zode Light" })
        );
    }

    #[test]
    fn a_dynamic_selection_moves_each_slot() {
        assert_eq!(
            migrate(json!({
                "theme": { "mode": "system", "light": "Light 2026", "dark": "Dark 2026" }
            })),
            json!({
                "theme": { "mode": "system", "light": "Zode Light", "dark": "Zode Dark" }
            })
        );
    }

    #[test]
    fn other_names_in_a_slot_take_that_slots_zode_theme() {
        assert_eq!(
            migrate(json!({
                "theme": { "mode": "dark", "light": "Ayu Mirage", "dark": "Gruvbox Soft" }
            })),
            json!({
                "theme": { "mode": "dark", "light": "Zode Light", "dark": "Zode Dark" }
            })
        );
    }

    #[test]
    fn a_dynamic_selection_without_a_mode_keeps_it_absent() {
        assert_eq!(
            migrate(json!({ "theme": { "light": "One Light", "dark": "One Dark" } })),
            json!({ "theme": { "light": "Zode Light", "dark": "Zode Dark" } })
        );
    }

    #[test]
    fn a_bare_name_takes_the_appearance_it_spells_out() {
        assert_eq!(
            migrate(json!({ "theme": "One Dark" })),
            json!({ "theme": "Zode Dark" })
        );
        assert_eq!(
            migrate(json!({ "theme": "Solarized light" })),
            json!({ "theme": "Zode Light" })
        );
        assert_eq!(
            migrate(json!({ "theme": "Gruvbox Dark Hard" })),
            json!({ "theme": "Zode Dark" })
        );
    }

    #[test]
    fn a_bare_name_with_no_appearance_hint_is_removed() {
        assert_eq!(
            migrate(json!({ "theme": "Ayu Mirage", "vim_mode": true })),
            json!({ "vim_mode": true })
        );
    }

    #[test]
    fn settings_without_a_theme_are_untouched() {
        let before = json!({ "vim_mode": true, "buffer_font_size": 14 });
        assert_eq!(migrate(before.clone()), before);
    }

    #[test]
    fn platform_release_channel_and_profile_blocks_are_migrated() {
        assert_eq!(
            migrate(json!({
                "macos": { "theme": "Dark 2026" },
                "nightly": { "theme": { "light": "One Light", "dark": "One Dark" } },
                "profiles": {
                    "Present": { "settings": { "theme": "Ayu Mirage" } },
                    "Bare": { "theme": "Light 2026" }
                }
            })),
            json!({
                "macos": { "theme": "Zode Dark" },
                "nightly": { "theme": { "light": "Zode Light", "dark": "Zode Dark" } },
                "profiles": {
                    "Present": { "settings": {} },
                    "Bare": { "theme": "Zode Light" }
                }
            })
        );
    }

    #[test]
    fn overrides_for_the_2026_themes_move_to_the_zode_names() {
        assert_eq!(
            migrate(json!({
                "theme_overrides": {
                    "Dark 2026": { "editor.background": "#000000" },
                    "Light 2026": { "editor.background": "#ffffff" },
                    "One Dark": { "editor.background": "#111111" }
                }
            })),
            json!({
                "theme_overrides": {
                    "Zode Dark": { "editor.background": "#000000" },
                    "Zode Light": { "editor.background": "#ffffff" },
                    "One Dark": { "editor.background": "#111111" }
                }
            })
        );
    }

    #[test]
    fn an_existing_zode_override_is_not_replaced_by_an_old_one() {
        let before = json!({
            "theme_overrides": {
                "Dark 2026": { "editor.background": "#000000" },
                "Zode Dark": { "editor.background": "#111111" }
            }
        });
        assert_eq!(migrate(before.clone()), before);
    }

    #[test]
    fn only_the_theme_and_icon_theme_keys_change() {
        let mut value = json!({
            "theme": "Dark 2026",
            "icon_theme": "Material Icon Theme",
            "ui_font_size": 15,
            "terminal": { "theme": "Dark 2026", "icon_theme": "Material Icon Theme" }
        });
        move_themes_to_zode_dark_and_light(&mut value).unwrap();
        move_icon_theme_to_zode_icons(&mut value).unwrap();
        assert_eq!(
            value,
            json!({
                "theme": "Zode Dark",
                "icon_theme": "Zode Icons",
                "ui_font_size": 15,
                "terminal": { "theme": "Dark 2026", "icon_theme": "Material Icon Theme" }
            })
        );
    }

    #[test]
    fn migrating_twice_equals_migrating_once() {
        let once = migrate(json!({
            "theme": { "light": "Light 2026", "dark": "One Dark" },
            "theme_overrides": { "Dark 2026": { "text": "#ffffff" } },
            "linux": { "theme": "Ayu Mirage" }
        }));
        assert_eq!(migrate(once.clone()), once);
    }

    fn migrate_icons(input: Value) -> Value {
        let mut value = input;
        move_icon_theme_to_zode_icons(&mut value).unwrap();
        value
    }

    #[test]
    fn a_named_icon_theme_becomes_zode_icons() {
        for old in ["Material Icon Theme", "Zed (Default)", "Something Else"] {
            assert_eq!(
                migrate_icons(json!({ "icon_theme": old, "vim_mode": true })),
                json!({ "icon_theme": "Zode Icons", "vim_mode": true }),
                "{old}"
            );
        }
    }

    #[test]
    fn a_dynamic_icon_selection_moves_each_slot() {
        assert_eq!(
            migrate_icons(json!({
                "icon_theme": {
                    "mode": "system",
                    "light": "Material Icon Theme",
                    "dark": "Catppuccin Mocha"
                }
            })),
            json!({
                "icon_theme": { "mode": "system", "light": "Zode Icons", "dark": "Zode Icons" }
            })
        );
        assert_eq!(
            migrate_icons(json!({ "icon_theme": { "light": "A", "dark": "B" } })),
            json!({ "icon_theme": { "light": "Zode Icons", "dark": "Zode Icons" } }),
            "a selection without a mode keeps it absent"
        );
    }

    #[test]
    fn a_missing_icon_theme_stays_missing() {
        let before = json!({ "theme": "Zode Dark", "vim_mode": true });
        assert_eq!(migrate_icons(before.clone()), before);
    }

    #[test]
    fn an_icon_theme_that_is_already_zode_icons_is_untouched() {
        let before = json!({
            "icon_theme": "Zode Icons",
            "linux": { "icon_theme": { "mode": "dark", "light": "Zode Icons", "dark": "Zode Icons" } }
        });
        assert_eq!(migrate_icons(before.clone()), before);
    }

    #[test]
    fn icon_theme_values_of_another_shape_are_left_alone() {
        let before = json!({ "icon_theme": 3, "macos": { "icon_theme": null } });
        assert_eq!(migrate_icons(before.clone()), before);
    }

    #[test]
    fn icon_themes_in_platform_release_channel_and_profile_blocks_are_migrated() {
        assert_eq!(
            migrate_icons(json!({
                "macos": { "icon_theme": "Material Icon Theme" },
                "nightly": { "icon_theme": { "light": "One", "dark": "Two" } },
                "profiles": {
                    "Present": { "settings": { "icon_theme": "Material Icon Theme" } },
                    "Bare": { "icon_theme": "Material Icon Theme" }
                }
            })),
            json!({
                "macos": { "icon_theme": "Zode Icons" },
                "nightly": { "icon_theme": { "light": "Zode Icons", "dark": "Zode Icons" } },
                "profiles": {
                    "Present": { "settings": { "icon_theme": "Zode Icons" } },
                    "Bare": { "icon_theme": "Zode Icons" }
                }
            })
        );
    }

    #[test]
    fn only_the_icon_theme_keys_change() {
        assert_eq!(
            migrate_icons(json!({
                "icon_theme": "Material Icon Theme",
                "theme": "Material Icon Theme",
                "terminal": { "icon_theme": "Material Icon Theme" }
            })),
            json!({
                "icon_theme": "Zode Icons",
                "theme": "Material Icon Theme",
                "terminal": { "icon_theme": "Material Icon Theme" }
            })
        );
    }

    #[test]
    fn migrating_the_icon_theme_twice_equals_migrating_once() {
        let once = migrate_icons(json!({
            "icon_theme": { "mode": "light", "light": "A", "dark": "B" },
            "windows": { "icon_theme": "C" }
        }));
        assert_eq!(migrate_icons(once.clone()), once);
    }
}
