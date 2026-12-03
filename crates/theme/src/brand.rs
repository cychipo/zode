//! The values of the Zode design that no theme key can hold, per appearance.
//!
//! A theme file carries surfaces, text, status and syntax colours. The design also
//! uses a few more: the primary button's gradient, the secondary and prose text
//! steps, the hover border, the focus ring, the switch's "on" parts, the
//! destructive button and the status dot's glow. They live here, next to the two
//! fixed themes they were drawn with, and `ui` reads them through the helpers in
//! its `styles::brand`. Nothing here is laid over a theme after it loads, so a
//! `theme_overrides` entry always wins over what the theme file says.
//!
//! Every value mirrors the token sheet in `docs/system/design-tokens.md`
//! (sections 1 and 7.1). `Zode Dark` and `Zode Light` carry the same `accent`,
//! cursor and selection in `assets/themes/zode/zode.json`; a test in
//! `theme_settings` keeps the two in step.

use gpui::Hsla;

use crate::{Appearance, PlayerColor};

// The primary button is a grey gradient, not a colour: it is the same surface step
// as a raised control with a brighter top edge. Its label is the primary text
// colour (not white), because on Light the fill is white.
//
// Hover is the design's `brightness(1.12)` for Dark: `solid_hovered` and
// `solid_bottom_hovered` are the two gradient stops multiplied by 1.12, and the
// border goes to the `#55555C` Main draws. Light's fill is already white, so
// brightening cannot be seen there; hover steps both stops down by one step and the
// border stays (derived: the design draws no Light hover). A press settles on the
// gradient's bottom.

struct Palette {
    accent: u32,
    accent_hovered: u32,
    solid: u32,
    solid_bottom: u32,
    solid_border: u32,
    solid_highlight: u32,
    solid_hovered: u32,
    solid_bottom_hovered: u32,
    solid_border_hovered: u32,
    solid_active: u32,
    raised_highlight: u32,
    on_solid: u32,
    selection: u32,
    cursor: u32,
    text_secondary: u32,
    text_prose: u32,
    border_hover: u32,
    focus_ring: u32,
    toggle_on_border: u32,
    toggle_on_knob: u32,
    danger_background: u32,
    danger_border: u32,
    danger_text: u32,
    warning_chip_border: u32,
    status_dot_glow: u32,
    tile_on_color: u32,
    shadow: u32,
    sunken: u32,
}

const DARK: Palette = Palette {
    accent: 0x8AB4F8FF,
    accent_hovered: 0xB3CDFBFF,
    solid: 0x38383DFF,
    solid_bottom: 0x2D2D31FF,
    solid_border: 0x45454BFF,
    solid_highlight: 0xFFFFFF12,
    solid_hovered: 0x3F3F44FF,
    solid_bottom_hovered: 0x323237FF,
    solid_border_hovered: 0x55555CFF,
    solid_active: 0x2D2D31FF,
    raised_highlight: 0xFFFFFF0D,
    on_solid: 0xE8E8EAFF,
    selection: 0x8AB4F840,
    cursor: 0x85858CFF,
    text_secondary: 0xB8B8BEFF,
    text_prose: 0xC9C9CEFF,
    border_hover: 0x3A3A3FFF,
    focus_ring: 0x85858C26,
    toggle_on_border: 0x55555CFF,
    toggle_on_knob: 0xE8E8EAFF,
    danger_background: 0x3A2424FF,
    danger_border: 0x6B3A3AFF,
    danger_text: 0xF0B4B4FF,
    warning_chip_border: 0x4A4232FF,
    status_dot_glow: 0x7FC8A01F,
    tile_on_color: 0x0D0D0FFF,
    shadow: 0x000000FF,
    sunken: 0x141416FF,
};

const LIGHT: Palette = Palette {
    accent: 0x2563C9FF,
    accent_hovered: 0x1A4FA8FF,
    solid: 0xFFFFFFFF,
    solid_bottom: 0xEEEEF1FF,
    solid_border: 0xC4C4CBFF,
    solid_highlight: 0xFFFFFFE6,
    solid_hovered: 0xF4F4F6FF,
    solid_bottom_hovered: 0xE6E6EAFF,
    solid_border_hovered: 0xC4C4CBFF,
    solid_active: 0xEEEEF1FF,
    raised_highlight: 0xFFFFFFE6,
    on_solid: 0x18181BFF,
    selection: 0x2563C940,
    cursor: 0x6B6B73FF,
    text_secondary: 0x46464DFF,
    text_prose: 0x2C2C31FF,
    border_hover: 0xCDCDD3FF,
    focus_ring: 0x6B6B7324,
    toggle_on_border: 0xA9A9B1FF,
    toggle_on_knob: 0x18181BFF,
    danger_background: 0xFBE4E4FF,
    danger_border: 0xE0A0A0FF,
    danger_text: 0xA82020FF,
    warning_chip_border: 0xE6D3A3FF,
    status_dot_glow: 0x1E845024,
    tile_on_color: 0xEEEEF1FF,
    shadow: 0x181820FF,
    sunken: 0xF6F6F8FF,
};

// The alpha both Zode themes give every player's background.
const LOCAL_BACKGROUND_ALPHA: f32 = 0x4d as f32 / 255.0;

// Packed rgba rather than `Hsla`, because `Hsla` has no const constructor.
fn hsla(packed: u32) -> Hsla {
    gpui::rgba(packed).into()
}

/// Zode's design values that sit outside the theme file, resolved for one
/// appearance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrandColors {
    /// Links and accent text: the theme's `text.accent`.
    pub accent: Hsla,
    /// [`Self::accent`] with the pointer over it.
    pub accent_hovered: Hsla,
    /// The primary button's fill, and the top of its gradient.
    pub solid: Hsla,
    /// The bottom of the primary button's gradient.
    pub solid_bottom: Hsla,
    /// The primary button's border.
    pub solid_border: Hsla,
    /// The one-pixel highlight along the primary button's top edge; translucent.
    pub solid_highlight: Hsla,
    /// [`Self::solid`] with the pointer over it.
    pub solid_hovered: Hsla,
    /// [`Self::solid_bottom`] with the pointer over it.
    pub solid_bottom_hovered: Hsla,
    /// [`Self::solid_border`] with the pointer over it.
    pub solid_border_hovered: Hsla,
    /// [`Self::solid`] while it is being pressed.
    pub solid_active: Hsla,
    /// The one-pixel highlight along the top edge of a raised surface such as the
    /// active tab; translucent.
    pub raised_highlight: Hsla,
    /// The label and icon colour on top of [`Self::solid`]; only legible there.
    pub on_solid: Hsla,
    /// The fill behind selected text, translucent so the text stays legible.
    pub selection: Hsla,
    /// The local player's cursor.
    pub cursor: Hsla,
    /// Idle menu items, diff context, secondary labels: one step under `text`.
    pub text_secondary: Hsla,
    /// Table cells and markdown body: between `text` and `text_secondary`.
    pub text_prose: Hsla,
    /// A secondary button's border while the pointer is over it.
    pub border_hover: Hsla,
    /// The three-pixel ring around a focused input; translucent.
    pub focus_ring: Hsla,
    /// A switch that is on: its border.
    pub toggle_on_border: Hsla,
    /// A switch that is on: its knob.
    pub toggle_on_knob: Hsla,
    /// An enabled destructive confirm button's fill.
    pub danger_background: Hsla,
    /// An enabled destructive confirm button's border.
    pub danger_border: Hsla,
    /// An enabled destructive button's text, and a link inside an error banner.
    pub danger_text: Hsla,
    /// The border of the "Experimental" tag.
    pub warning_chip_border: Hsla,
    /// The glow around a running or connected status dot; translucent.
    pub status_dot_glow: Hsla,
    /// Initials drawn on a coloured project tile.
    pub tile_on_color: Hsla,
    /// The colour every elevation shadow is drawn in, fully opaque; the overlay's
    /// own alpha is applied by the component that casts it.
    pub shadow: Hsla,
    /// A well sunk one step below the editor: the list well of the GitHub page and
    /// the empty side of a split diff.
    pub sunken: Hsla,
}

impl BrandColors {
    /// The palette for `appearance`.
    ///
    /// This is the palette's only light/dark branch, so a later surface cannot
    /// quietly grow a second one -- a second `if is_light` downstream means the
    /// split landed in the wrong place.
    pub fn for_appearance(appearance: Appearance) -> Self {
        let palette = match appearance {
            Appearance::Light => &LIGHT,
            Appearance::Dark => &DARK,
        };
        Self {
            accent: hsla(palette.accent),
            accent_hovered: hsla(palette.accent_hovered),
            solid: hsla(palette.solid),
            solid_bottom: hsla(palette.solid_bottom),
            solid_border: hsla(palette.solid_border),
            solid_highlight: hsla(palette.solid_highlight),
            solid_hovered: hsla(palette.solid_hovered),
            solid_bottom_hovered: hsla(palette.solid_bottom_hovered),
            solid_border_hovered: hsla(palette.solid_border_hovered),
            solid_active: hsla(palette.solid_active),
            raised_highlight: hsla(palette.raised_highlight),
            on_solid: hsla(palette.on_solid),
            selection: hsla(palette.selection),
            cursor: hsla(palette.cursor),
            text_secondary: hsla(palette.text_secondary),
            text_prose: hsla(palette.text_prose),
            border_hover: hsla(palette.border_hover),
            focus_ring: hsla(palette.focus_ring),
            toggle_on_border: hsla(palette.toggle_on_border),
            toggle_on_knob: hsla(palette.toggle_on_knob),
            danger_background: hsla(palette.danger_background),
            danger_border: hsla(palette.danger_border),
            danger_text: hsla(palette.danger_text),
            warning_chip_border: hsla(palette.warning_chip_border),
            status_dot_glow: hsla(palette.status_dot_glow),
            tile_on_color: hsla(palette.tile_on_color),
            shadow: hsla(palette.shadow),
            sunken: hsla(palette.sunken),
        }
    }

    /// The local player's cursor, selection and background, as the Zode themes
    /// define their first player.
    pub fn local_player(&self) -> PlayerColor {
        PlayerColor {
            cursor: self.cursor,
            background: self.cursor.alpha(LOCAL_BACKGROUND_ALPHA),
            selection: self.selection,
        }
    }
}
