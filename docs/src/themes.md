---
title: Themes - Zode
description: Zode ships two built-in themes, Zode Dark and Zode Light. Choose between them, or let the system appearance decide.
---

# Themes

Zode has two themes, both built in: **Zode Dark** and **Zode Light**. There is no theme selector, and Zode does not load themes from extensions or from a themes folder.

## Choosing a Theme

Open your settings file from the command palette with {#action zode::OpenSettingsFile} (bound to {#kb zode::OpenSettingsFile}) and set `mode`:

```json [settings]
{
  "theme": {
    "mode": "system",
    "light": "Zode Light",
    "dark": "Zode Dark"
  }
}
```

| `mode`     | Theme used                              |
| ---------- | --------------------------------------- |
| `"system"` | Follows the system appearance (default) |
| `"light"`  | The `light` theme, Zode Light           |
| `"dark"`   | The `dark` theme, Zode Dark             |

You can also set `theme` to a single name, `"Zode Dark"` or `"Zode Light"`. Any other name falls back to the theme that matches the current appearance.

### Toggle Theme Mode from the Keyboard

Use {#kb theme::ToggleMode} to switch between light and dark. It changes only `theme.mode` in your settings file.

## Colour Overrides Are Ignored

`theme_overrides` and `experimental.theme_overrides` no longer change any colour. Zode keeps reading them so an existing settings file still loads, but the two themes look the same whatever they hold.

One field in them still applies: `background.appearance` (`"opaque"`, `"transparent"` or `"blurred"`), which sets how the window background is drawn. An entry under the active theme's name, such as `"theme_overrides": { "Zode Dark": { "background.appearance": "blurred" } }`, wins over `experimental.theme_overrides`.

The window effects apply on top of that: [`window_opacity`](./reference/all-settings.md#window-opacity), `window_vibrancy`, `window_vibrancy_opacity` and `window_background_image`. See [All Settings](./reference/all-settings.md).

## Old Theme Names Are Renamed

When Zode starts with a settings file written for an older build, it renames the theme names in it for you: "Dark 2026" becomes "Zode Dark" and "Light 2026" becomes "Zode Light". Any other name becomes the Zode theme for the slot it sits in (`light` or `dark`), or, for a plain name, the theme its name suggests. A plain name that gives no hint is dropped, and the default applies.

## Going Back to the Defaults

To undo every change you made to your settings, run `zode::ResetAllSettings` from the command palette, or use the **Reset All Settings** button in the Settings window. See [Configuring Zode](./configuring-zode.md#reset-all-settings).

## Related

- [Icon Themes](./icon-themes.md) — the Zode Icons set that follows the theme
- [Appearance](./appearance.md) — fonts, density and other visual settings
