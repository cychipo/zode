use std::sync::Arc;

use gpui::{FontStyle, FontWeight, HighlightStyle, Hsla, WindowBackgroundAppearance, rgb};

use crate::{
    AccentColors, Appearance, DEFAULT_DARK_THEME, DEFAULT_LIGHT_THEME, PlayerColors, StatusColors,
    StatusColorsRefinement, SyntaxTheme, SystemColors, Theme, ThemeColors, ThemeColorsRefinement,
    ThemeFamily, ThemeStyles, default_color_scales,
};

/// The compile-time copy of the two Zode themes.
///
/// Carries the core tokens of the design only (surfaces, borders, text, link and
/// status colours); the full themes are the bundled asset file, which replaces
/// these once loaded. This is what a failed asset load, and every test that does
/// not load assets, runs on.
pub fn zode_fallback_themes() -> ThemeFamily {
    ThemeFamily {
        id: "zode-fallback".to_string(),
        name: "Zode".into(),
        author: "".into(),
        themes: vec![
            fallback_theme(Appearance::Dark),
            fallback_theme(Appearance::Light),
        ],
        scales: default_color_scales(),
    }
}

// If a theme customizes a foreground version of a status color, but does not
// customize the background color, then use a partly-transparent version of the
// foreground color for the background color.
/// Applies default status color backgrounds from their foreground counterparts.
pub fn apply_status_color_defaults(status: &mut StatusColorsRefinement) {
    for (fg_color, bg_color) in [
        (&status.deleted, &mut status.deleted_background),
        (&status.created, &mut status.created_background),
        (&status.modified, &mut status.modified_background),
        (&status.conflict, &mut status.conflict_background),
        (&status.error, &mut status.error_background),
        (&status.hidden, &mut status.hidden_background),
    ] {
        if bg_color.is_none()
            && let Some(fg_color) = fg_color
        {
            *bg_color = Some(fg_color.opacity(0.25));
        }
    }
}

/// Applies default theme color values derived from player colors.
pub fn apply_theme_color_defaults(
    theme_colors: &mut ThemeColorsRefinement,
    player_colors: &PlayerColors,
) {
    if theme_colors.element_selection_background.is_none() {
        let mut selection = player_colors.local().selection;
        if selection.a == 1.0 {
            selection.a = 0.25;
        }
        theme_colors.element_selection_background = Some(selection);
    }
}

/// The design's core tokens for one appearance, as `0xRRGGBB`.
struct Palette {
    chrome: u32,
    editor: u32,
    panel: u32,
    raised: u32,
    active: u32,
    border: u32,
    border_strong: u32,
    text: u32,
    text_secondary: u32,
    muted: u32,
    faint: u32,
    link: u32,
    success: u32,
    error: u32,
    warning: u32,
    purple: u32,
    cyan: u32,
    string: u32,
}

const DARK: Palette = Palette {
    chrome: 0x0D0D0F,
    editor: 0x111113,
    panel: 0x171719,
    raised: 0x202023,
    active: 0x303034,
    border: 0x2B2B2F,
    border_strong: 0x45454B,
    text: 0xE8E8EA,
    text_secondary: 0xB8B8BE,
    muted: 0x85858C,
    faint: 0x45454B,
    link: 0x8AB4F8,
    success: 0x7FC8A0,
    error: 0xE8A0A0,
    warning: 0xD9B86C,
    purple: 0xC79BF2,
    cyan: 0x7FB8E8,
    string: 0x9CCFA8,
};

const LIGHT: Palette = Palette {
    chrome: 0xEEEEF1,
    editor: 0xFAFAFB,
    panel: 0xF4F4F6,
    raised: 0xFFFFFF,
    active: 0xDCDCE1,
    border: 0xE3E3E7,
    border_strong: 0xC4C4CB,
    text: 0x18181B,
    text_secondary: 0x46464D,
    muted: 0x6B6B73,
    faint: 0xC4C4CB,
    link: 0x2563C9,
    success: 0x1E8450,
    error: 0xBE3434,
    warning: 0x9A6A12,
    purple: 0x7E45C9,
    cyan: 0x2A73B5,
    string: 0x2A7F4F,
};

fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

pub(crate) fn fallback_theme(appearance: Appearance) -> Theme {
    let (name, id, palette, mut colors, mut status, mut player) = match appearance {
        Appearance::Dark => (
            DEFAULT_DARK_THEME,
            "zode_dark",
            DARK,
            ThemeColors::dark(),
            StatusColors::dark(),
            PlayerColors::dark(),
        ),
        Appearance::Light => (
            DEFAULT_LIGHT_THEME,
            "zode_light",
            LIGHT,
            ThemeColors::light(),
            StatusColors::light(),
            PlayerColors::light(),
        ),
    };
    let p = &palette;

    let tinted = |tone: u32| (color(tone), color(tone).opacity(0.2));
    (status.error, status.error_background) = tinted(p.error);
    (status.deleted, status.deleted_background) = tinted(p.error);
    (status.success, status.success_background) = tinted(p.success);
    (status.created, status.created_background) = tinted(p.success);
    (status.warning, status.warning_background) = tinted(p.warning);
    (status.modified, status.modified_background) = tinted(p.warning);
    (status.conflict, status.conflict_background) = tinted(p.warning);
    (status.info, status.info_background) = tinted(p.link);
    (status.renamed, status.renamed_background) = tinted(p.link);

    colors.background = color(p.chrome);
    colors.surface_background = color(p.panel);
    colors.elevated_surface_background = color(p.panel);
    colors.panel_background = color(p.panel);
    colors.status_bar_background = color(p.chrome);
    colors.title_bar_background = color(p.chrome);
    colors.title_bar_inactive_background = color(p.chrome);
    colors.tab_bar_background = color(p.chrome);
    colors.tab_inactive_background = color(p.chrome);
    colors.tab_active_background = color(p.editor);
    colors.toolbar_background = color(p.editor);
    colors.editor_background = color(p.editor);
    colors.editor_gutter_background = color(p.editor);
    colors.terminal_background = color(p.editor);
    colors.terminal_foreground = color(p.text_secondary);
    colors.editor_foreground = color(p.text);
    colors.editor_active_line_background = color(p.panel);
    colors.editor_line_number = color(p.faint);
    colors.editor_active_line_number = color(p.text);
    colors.element_background = color(p.raised);
    colors.element_hover = color(p.active);
    colors.element_active = color(p.active);
    colors.element_selected = color(p.raised);
    colors.ghost_element_hover = color(p.raised);
    colors.ghost_element_active = color(p.raised);
    colors.ghost_element_selected = color(p.raised);
    colors.border = color(p.border);
    colors.border_variant = color(p.border);
    colors.border_focused = color(p.border_strong);
    colors.border_selected = color(p.border_strong);
    colors.text = color(p.text);
    colors.text_muted = color(p.muted);
    colors.text_placeholder = color(p.muted);
    colors.text_disabled = color(p.faint);
    colors.text_accent = color(p.link);
    colors.link_text_hover = color(p.link);
    colors.icon = color(p.text);
    colors.icon_muted = color(p.muted);
    colors.icon_disabled = color(p.faint);
    colors.icon_accent = color(p.link);

    if let Some(local) = player.0.first_mut() {
        local.cursor = color(p.muted);
        local.background = color(p.muted).opacity(0.3);
        local.selection = color(p.link).opacity(0.25);
    }
    colors.element_selection_background = color(p.link).opacity(0.25);

    let italic = HighlightStyle {
        color: Some(color(p.muted)),
        font_style: Some(FontStyle::Italic),
        ..HighlightStyle::default()
    };
    let syntax = [
        ("keyword", color(p.purple)),
        ("string", color(p.string)),
        ("type", color(p.link)),
        ("constructor", color(p.link)),
        ("attribute", color(p.link)),
        ("function", color(p.warning)),
        ("number", color(p.warning)),
        ("boolean", color(p.warning)),
        ("constant", color(p.cyan)),
        ("punctuation", color(p.muted)),
        ("operator", color(p.muted)),
        ("link_text", color(p.link)),
        ("link_uri", color(p.link)),
        ("variable", color(p.text)),
    ]
    .into_iter()
    .map(|(token, tone)| (token.to_string(), HighlightStyle::from(tone)))
    .chain([
        ("comment".to_string(), italic),
        ("comment.doc".to_string(), italic),
        (
            "emphasis.strong".to_string(),
            HighlightStyle {
                font_weight: Some(FontWeight::BOLD),
                ..HighlightStyle::default()
            },
        ),
    ]);

    Theme {
        id: id.to_string(),
        name: name.into(),
        appearance,
        styles: ThemeStyles {
            window_background_appearance: WindowBackgroundAppearance::Opaque,
            system: SystemColors::default(),
            accents: AccentColors(Arc::from(vec![
                color(p.warning),
                color(p.error),
                color(p.success),
                color(p.purple),
                color(p.cyan),
                color(p.link),
            ])),
            colors,
            status,
            player,
            syntax: Arc::new(SyntaxTheme::new(syntax)),
        },
    }
}
