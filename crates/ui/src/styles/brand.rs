//! The chrome's handle on the design values no theme key can hold.
//!
//! The palette, and where each value comes from, live in `theme`'s
//! [`BrandColors`]. These helpers read it for the active theme's appearance.
//!
//! [`crate::Color`]'s own documentation warns that a colour detached from the theme
//! loses its semantic meaning across themes. These functions take that trade
//! knowingly, and only for values the theme file has no key for: the primary
//! button's gradient, the secondary and prose text steps, the hover border, the
//! focus ring, a switch that is on, the destructive button and the status dot's
//! glow. Anything a theme key can carry should be read from the theme instead, so
//! a user can still override it per theme.

use gpui::{App, Background, Hsla, linear_color_stop, linear_gradient};
use theme::{ActiveTheme, BrandColors};

fn brand(cx: &App) -> BrandColors {
    BrandColors::for_appearance(cx.theme().appearance())
}

/// The primary button's top-to-bottom gradient, for a tile that wears the same
/// fill: the reminders icon, the avatar of a selected project.
pub fn brand_primary_gradient(cx: &App) -> Background {
    let brand = brand(cx);
    linear_gradient(
        180.,
        linear_color_stop(brand.solid, 0.),
        linear_color_stop(brand.solid_bottom, 1.),
    )
}

/// The accent for links and accent text.
pub fn brand_accent(cx: &App) -> Hsla {
    brand(cx).accent
}

/// [`brand_accent`] with the pointer over it.
pub fn brand_accent_hovered(cx: &App) -> Hsla {
    brand(cx).accent_hovered
}

/// The fill behind a primary button, and the top of its gradient.
pub fn brand_solid(cx: &App) -> Hsla {
    brand(cx).solid
}

/// The bottom of a primary button's gradient.
pub fn brand_solid_bottom(cx: &App) -> Hsla {
    brand(cx).solid_bottom
}

/// A primary button's border.
pub fn brand_solid_border(cx: &App) -> Hsla {
    brand(cx).solid_border
}

/// The highlight along a primary button's top edge; translucent.
pub fn brand_solid_highlight(cx: &App) -> Hsla {
    brand(cx).solid_highlight
}

/// [`brand_solid`] with the pointer over it.
pub fn brand_solid_hovered(cx: &App) -> Hsla {
    brand(cx).solid_hovered
}

/// [`brand_solid_bottom`] with the pointer over it.
pub fn brand_solid_bottom_hovered(cx: &App) -> Hsla {
    brand(cx).solid_bottom_hovered
}

/// [`brand_solid_border`] with the pointer over it.
pub fn brand_solid_border_hovered(cx: &App) -> Hsla {
    brand(cx).solid_border_hovered
}

/// The highlight along the top edge of a raised surface such as the active tab;
/// translucent.
pub fn brand_raised_highlight(cx: &App) -> Hsla {
    brand(cx).raised_highlight
}

/// [`brand_solid`] while it is being pressed.
pub fn brand_solid_active(cx: &App) -> Hsla {
    brand(cx).solid_active
}

/// The label and icon colour to use *on top of* [`brand_solid`].
///
/// Not a general foreground -- it is only legible against the solid fill, and
/// is wrong anywhere else.
pub fn brand_on_solid(cx: &App) -> Hsla {
    brand(cx).on_solid
}

/// Idle menu items, diff context and secondary labels.
pub fn brand_text_secondary(cx: &App) -> Hsla {
    brand(cx).text_secondary
}

/// Table cells and markdown body text.
pub fn brand_text_prose(cx: &App) -> Hsla {
    brand(cx).text_prose
}

/// A secondary button's border while the pointer is over it.
pub fn brand_border_hover(cx: &App) -> Hsla {
    brand(cx).border_hover
}

/// The ring around a focused input; translucent.
pub fn brand_focus_ring(cx: &App) -> Hsla {
    brand(cx).focus_ring
}

/// The border of a switch that is on.
pub fn brand_toggle_on_border(cx: &App) -> Hsla {
    brand(cx).toggle_on_border
}

/// The knob of a switch that is on.
pub fn brand_toggle_on_knob(cx: &App) -> Hsla {
    brand(cx).toggle_on_knob
}

/// An enabled destructive confirm button's fill.
pub fn brand_danger_background(cx: &App) -> Hsla {
    brand(cx).danger_background
}

/// An enabled destructive confirm button's border.
pub fn brand_danger_border(cx: &App) -> Hsla {
    brand(cx).danger_border
}

/// An enabled destructive button's text, and a link inside an error banner.
pub fn brand_danger_text(cx: &App) -> Hsla {
    brand(cx).danger_text
}

/// The border of the "Experimental" tag.
pub fn brand_warning_chip_border(cx: &App) -> Hsla {
    brand(cx).warning_chip_border
}

/// The glow around a running or connected status dot; translucent.
pub fn brand_status_dot_glow(cx: &App) -> Hsla {
    brand(cx).status_dot_glow
}

/// Initials drawn on a coloured project tile.
pub fn brand_tile_on_color(cx: &App) -> Hsla {
    brand(cx).tile_on_color
}

/// The colour of every elevation shadow, opaque; the overlay sets the alpha.
pub fn brand_shadow(cx: &App) -> Hsla {
    brand(cx).shadow
}

/// A well one step below the editor: a list well, the empty side of a split diff.
pub fn brand_sunken(cx: &App) -> Hsla {
    brand(cx).sunken
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::calculate_contrast_ratio;
    use crate::{ButtonStyle, Color, TintColor};
    use theme::Appearance;

    /// The surfaces the palette is drawn on, in each appearance: the chrome
    /// (title bar, rail, inputs), the editor, and the panel.
    struct Surfaces {
        chrome: u32,
        editor: u32,
        panel: u32,
    }

    const DARK_SURFACES: Surfaces = Surfaces {
        chrome: 0x0D0D0F,
        editor: 0x111113,
        panel: 0x171719,
    };
    const LIGHT_SURFACES: Surfaces = Surfaces {
        chrome: 0xEEEEF1,
        editor: 0xFAFAFB,
        panel: 0xF4F4F6,
    };

    fn contrast(foreground: Hsla, surface: u32) -> f32 {
        calculate_contrast_ratio(foreground, gpui::rgb(surface).into())
    }

    fn each_appearance() -> [(&'static str, BrandColors, Surfaces); 2] {
        [
            (
                "dark",
                BrandColors::for_appearance(Appearance::Dark),
                DARK_SURFACES,
            ),
            (
                "light",
                BrandColors::for_appearance(Appearance::Light),
                LIGHT_SURFACES,
            ),
        ]
    }

    /// Reads the palette rather than colour literals, so editing a value in
    /// `theme`'s brand module is what turns this red.
    #[test]
    fn the_palette_meets_its_contrast_floors() {
        for (name, brand, surfaces) in each_appearance() {
            for (surface_name, surface) in [
                ("chrome", surfaces.chrome),
                ("editor", surfaces.editor),
                ("panel", surfaces.panel),
            ] {
                for (role, colour) in [
                    ("link", brand.accent),
                    ("link hover", brand.accent_hovered),
                    ("secondary text", brand.text_secondary),
                    ("prose text", brand.text_prose),
                ] {
                    assert!(
                        contrast(colour, surface) >= 4.5,
                        "{role} on the {name} {surface_name} fell under 4.5:1"
                    );
                }
            }
        }
    }

    /// Every state of the primary button, not just its resting fill: each state
    /// carries the label, so each one is measured rather than assumed to follow.
    #[test]
    fn the_primary_button_label_is_legible_in_every_state() {
        for (name, brand, _) in each_appearance() {
            for (state, fill) in [
                ("enabled", brand.solid),
                ("bottom of the gradient", brand.solid_bottom),
                ("hovered", brand.solid_hovered),
                ("active", brand.solid_active),
            ] {
                assert!(
                    calculate_contrast_ratio(brand.on_solid, fill) >= 4.5,
                    "the {name} primary label fell under 4.5:1 on its own fill when {state}"
                );
            }
        }
    }

    #[test]
    fn the_destructive_button_label_is_legible_on_its_fill() {
        for (name, brand, _) in each_appearance() {
            assert!(
                calculate_contrast_ratio(brand.danger_text, brand.danger_background) >= 4.5,
                "the {name} destructive button's text fell under 4.5:1 on its fill"
            );
        }
    }

    /// The switch's knob sits on a track one step off the border colour; it has to
    /// read against the surface it is drawn on.
    #[test]
    fn a_switch_that_is_on_keeps_its_knob_visible() {
        for (name, brand, surfaces) in each_appearance() {
            assert!(
                contrast(brand.toggle_on_knob, surfaces.panel) >= 4.5,
                "the {name} knob fell under 4.5:1 on the panel"
            );
        }
    }

    /// The design is monochrome: the primary button is neutral, never a hue.
    #[test]
    fn the_primary_button_is_neutral() {
        for (name, brand, _) in each_appearance() {
            for (role, fill) in [
                ("solid", brand.solid),
                ("solid_bottom", brand.solid_bottom),
                ("solid_border", brand.solid_border),
                ("on_solid", brand.on_solid),
            ] {
                assert!(
                    fill.s < 0.1,
                    "the {name} primary button's {role} is a hue ({fill:?}), not a grey"
                );
            }
        }
    }

    /// Catches the branch being dropped -- a palette that ignored its appearance
    /// would still compile and still return a colour.
    #[test]
    fn the_palette_answers_differently_per_appearance() {
        let light = BrandColors::for_appearance(Appearance::Light);
        let dark = BrandColors::for_appearance(Appearance::Dark);
        for (role, light_value, dark_value) in [
            ("accent", light.accent, dark.accent),
            ("solid", light.solid, dark.solid),
            ("solid_hovered", light.solid_hovered, dark.solid_hovered),
            ("on_solid", light.on_solid, dark.on_solid),
            ("text_secondary", light.text_secondary, dark.text_secondary),
            ("focus_ring", light.focus_ring, dark.focus_ring),
            (
                "danger_background",
                light.danger_background,
                dark.danger_background,
            ),
        ] {
            assert_ne!(
                light_value, dark_value,
                "the palette's {role} answered the same in both appearances"
            );
        }
    }

    /// The hover pair of the primary gradient: Dark brightens both stops (the
    /// design's `brightness(1.12)`), and the pair keeps its top lighter than its
    /// bottom in both appearances so the gradient still reads.
    #[test]
    fn the_primary_hover_keeps_a_gradient_and_brightens_on_dark() {
        let dark = BrandColors::for_appearance(Appearance::Dark);
        assert!(dark.solid_hovered.l > dark.solid.l);
        assert!(dark.solid_bottom_hovered.l > dark.solid_bottom.l);
        for (name, brand, _) in each_appearance() {
            assert!(
                brand.solid_hovered.l > brand.solid_bottom_hovered.l,
                "the {name} hover gradient lost its direction"
            );
        }
    }

    #[test]
    fn the_raised_highlight_is_translucent_white_and_differs_per_appearance() {
        let dark = BrandColors::for_appearance(Appearance::Dark);
        let light = BrandColors::for_appearance(Appearance::Light);
        for brand in [dark, light] {
            assert_eq!(brand.raised_highlight.l, 1.);
            assert!(brand.raised_highlight.a < 1.);
        }
        assert!(light.raised_highlight.a > dark.raised_highlight.a);
    }

    /// A selected `Tinted(Accent)` button is the primary fill, and its icon colour
    /// has to be the label colour on that fill. On Light the fill is white, so a
    /// hard-coded white glyph would vanish.
    #[test]
    fn a_tinted_accent_button_uses_the_label_colour_on_the_fill() {
        assert_eq!(
            Color::from(ButtonStyle::Tinted(TintColor::Accent)),
            Color::OnBrand
        );
    }
}
