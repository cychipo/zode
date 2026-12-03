use gpui::{App, BoxShadow, point, px};
use theme::{ActiveTheme, Appearance};

/// The shadow each kind of overlay casts (`docs/system/design-tokens.md` 6.5).
///
/// One shadow per overlay, tall and soft: the offset and blur grow with how far
/// the overlay floats above the page. The colour is the palette's opaque shadow
/// colour; only the alpha differs per appearance, because the same alpha that
/// reads on a black page is far too heavy on a light one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayShadow {
    Modal,
    Popover,
    Toast,
    Tooltip,
}

impl OverlayShadow {
    fn offset_y(self) -> f32 {
        match self {
            OverlayShadow::Modal => 24.,
            OverlayShadow::Popover => 20.,
            OverlayShadow::Toast => 16.,
            OverlayShadow::Tooltip => 12.,
        }
    }

    fn blur(self) -> f32 {
        match self {
            OverlayShadow::Modal => 60.,
            OverlayShadow::Popover => 50.,
            OverlayShadow::Toast => 40.,
            OverlayShadow::Tooltip => 30.,
        }
    }

    fn alpha(self, appearance: Appearance) -> f32 {
        match (appearance, self) {
            (Appearance::Dark, OverlayShadow::Tooltip) => 0.55,
            (Appearance::Dark, _) => 0.6,
            (Appearance::Light, OverlayShadow::Modal) => 0.15,
            (Appearance::Light, OverlayShadow::Popover | OverlayShadow::Toast) => 0.14,
            (Appearance::Light, OverlayShadow::Tooltip) => 0.12,
        }
    }

    pub fn shadows(self, cx: &App) -> Vec<BoxShadow> {
        let color = crate::brand_shadow(cx).alpha(self.alpha(cx.theme().appearance()));
        vec![BoxShadow {
            color,
            offset: point(px(0.), px(self.offset_y())),
            blur_radius: px(self.blur()),
            spread_radius: px(0.),
        }]
    }
}

/// The two soft layers under the commit button: a tight contact shadow and a wide
/// one, so the primary action reads as standing a little above the panel.
pub fn button_lift_shadows(cx: &App) -> Vec<BoxShadow> {
    let appearance = cx.theme().appearance();
    let (contact, spread) = match appearance {
        Appearance::Dark => (0.5, 0.35),
        Appearance::Light => (0.12, 0.08),
    };
    let base = crate::brand_shadow(cx);
    vec![
        BoxShadow {
            color: base.alpha(contact),
            offset: point(px(0.), px(1.)),
            blur_radius: px(2.),
            spread_radius: px(0.),
        },
        BoxShadow {
            color: base.alpha(spread),
            offset: point(px(0.), px(6.)),
            blur_radius: px(16.),
            spread_radius: px(0.),
        },
    ]
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::styles::test_support::{APPEARANCES, use_appearance};

    #[gpui::test]
    fn each_overlay_has_its_own_offset_and_blur(cx: &mut TestAppContext) {
        cx.update(|cx| {
            use_appearance(cx, Appearance::Dark);
            let cases = [
                (OverlayShadow::Modal, 24., 60.),
                (OverlayShadow::Popover, 20., 50.),
                (OverlayShadow::Toast, 16., 40.),
                (OverlayShadow::Tooltip, 12., 30.),
            ];
            for (overlay, offset_y, blur) in cases {
                let shadows = overlay.shadows(cx);
                assert_eq!(shadows.len(), 1, "{overlay:?}");
                assert_eq!(
                    shadows[0].offset,
                    point(px(0.), px(offset_y)),
                    "{overlay:?}"
                );
                assert_eq!(shadows[0].blur_radius, px(blur), "{overlay:?}");
                assert_eq!(shadows[0].spread_radius, px(0.), "{overlay:?}");
            }
        });
    }

    #[gpui::test]
    fn the_shadow_is_black_on_dark_and_a_soft_ink_on_light(cx: &mut TestAppContext) {
        for appearance in APPEARANCES {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                for overlay in [
                    OverlayShadow::Modal,
                    OverlayShadow::Popover,
                    OverlayShadow::Toast,
                    OverlayShadow::Tooltip,
                ] {
                    let color = overlay.shadows(cx)[0].color;
                    let base = crate::brand_shadow(cx);
                    assert_eq!((color.h, color.s, color.l), (base.h, base.s, base.l));
                    let (low, high) = match appearance {
                        Appearance::Dark => (0.55, 0.6),
                        Appearance::Light => (0.12, 0.15),
                    };
                    assert!(
                        (low..=high).contains(&color.a),
                        "{overlay:?} {appearance:?}: alpha {} outside {low}..={high}",
                        color.a
                    );
                }
            });
        }
    }

    #[gpui::test]
    fn a_light_shadow_is_lighter_than_a_dark_one(cx: &mut TestAppContext) {
        let dark = cx.update(|cx| {
            use_appearance(cx, Appearance::Dark);
            OverlayShadow::Modal.shadows(cx)[0].color.a
        });
        let light = cx.update(|cx| {
            use_appearance(cx, Appearance::Light);
            OverlayShadow::Modal.shadows(cx)[0].color.a
        });
        assert!(light < dark);
    }

    #[gpui::test]
    fn the_commit_button_casts_a_contact_shadow_and_a_wide_one(cx: &mut TestAppContext) {
        for (appearance, contact, wide) in [
            (Appearance::Dark, 0.5, 0.35),
            (Appearance::Light, 0.12, 0.08),
        ] {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                let shadows = button_lift_shadows(cx);
                assert_eq!(shadows.len(), 2, "{appearance:?}");
                assert_eq!(shadows[0].offset, point(px(0.), px(1.)), "{appearance:?}");
                assert_eq!(shadows[0].blur_radius, px(2.), "{appearance:?}");
                assert_eq!(shadows[0].color.a, contact, "{appearance:?}");
                assert_eq!(shadows[1].offset, point(px(0.), px(6.)), "{appearance:?}");
                assert_eq!(shadows[1].blur_radius, px(16.), "{appearance:?}");
                assert_eq!(shadows[1].color.a, wide, "{appearance:?}");
            });
        }
    }
}
