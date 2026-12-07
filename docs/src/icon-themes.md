---
title: Icon Themes
description: "Zode's file and folder icons are the built-in Zode Icons, tinted by file type, and cannot be changed."
---

# Icon Themes

Zode ships one icon theme, Zode Icons — a thin outline set tinted by file type. It is drawn in a dark and a light version, and the one matching the active theme (Zode Dark or Zode Light) is shown; the switch happens as soon as the theme or its mode changes. Zode does not offer a choice of icon themes. There is no Icon Theme Selector, and no other icon theme takes effect, whether named in settings or contributed by an extension.

File and folder name matching for icons is case-insensitive, so names like `Dockerfile`, `README.MD`, or `.PNG` still resolve to the right icon.

## The `icon_theme` Setting

The `icon_theme` setting still exists in the settings schema — including the object form for light/dark variants — because the settings machinery resolves it unconditionally and a missing key would be a startup panic. Whatever name you put here has no effect on which icons are drawn:

```json [settings]
{
  "icon_theme": "Zode Icons"
}
```

This is the shipped default. Writing any other name, or the `{ "mode", "light", "dark" }` object form, does not change the icons shown.

## Old Values Are Rewritten

When Zode starts with a settings file written for an older build, it rewrites any `icon_theme` value, in either slot of the object form, to `"Zode Icons"`.

## Extensions

Icon themes from extensions are not loaded; see [Developing Icon Themes](./extensions/icon-themes.md).
