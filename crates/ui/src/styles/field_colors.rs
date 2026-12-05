use gpui::{App, BoxShadow, Hsla, point, px};
use theme::ActiveTheme;

use crate::design_metrics::input as metrics;

/// What a text field draws: the chrome fill, its border, and, while it has focus,
/// the strong border and the three-pixel ring.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldColors {
    pub background: Hsla,
    pub border: Hsla,
    pub ring: Option<Hsla>,
}

impl FieldColors {
    pub fn resolve(focused: bool, cx: &App) -> Self {
        let colors = cx.theme().colors();
        Self {
            background: colors.background,
            border: if focused {
                colors.border_focused
            } else {
                colors.border
            },
            ring: focused.then(|| crate::brand_focus_ring(cx)),
        }
    }

    /// The focus ring as a shadow: GPUI draws a `box-shadow` outside the element,
    /// which is where the design's `0 0 0 3px` ring goes.
    pub fn ring_shadow(&self) -> Vec<BoxShadow> {
        self.ring
            .map(|color| {
                vec![BoxShadow {
                    color,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(metrics::FOCUS_RING_WIDTH),
                }]
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::styles::test_support::{APPEARANCES, use_appearance};

    #[gpui::test]
    fn an_idle_field_is_chrome_with_a_plain_border_and_no_ring(cx: &mut TestAppContext) {
        for appearance in APPEARANCES {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                let colors = cx.theme().colors().clone();
                let field = FieldColors::resolve(false, cx);
                assert_eq!(field.background, colors.background, "{appearance:?}");
                assert_eq!(field.border, colors.border, "{appearance:?}");
                assert_eq!(field.ring, None, "{appearance:?}");
                assert!(field.ring_shadow().is_empty(), "{appearance:?}");
            });
        }
    }

    #[gpui::test]
    fn a_focused_field_takes_the_strong_border_and_a_three_pixel_ring(cx: &mut TestAppContext) {
        for appearance in APPEARANCES {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                let colors = cx.theme().colors().clone();
                let field = FieldColors::resolve(true, cx);
                assert_eq!(field.border, colors.border_focused, "{appearance:?}");
                assert_eq!(
                    field.ring,
                    Some(crate::brand_focus_ring(cx)),
                    "{appearance:?}"
                );
                let shadow = field.ring_shadow();
                assert_eq!(shadow.len(), 1, "{appearance:?}");
                assert_eq!(shadow[0].spread_radius, px(3.), "{appearance:?}");
                assert_eq!(shadow[0].blur_radius, px(0.), "{appearance:?}");
            });
        }
    }
}
