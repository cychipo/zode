use gpui::{Along, Axis, Bounds, Hsla, Pixels, Size, point};

use crate::design_metrics::split_handle as metrics;
use crate::prelude::*;

const GROUP: &str = "split-grip";

/// Where the grip sits on a split's strip: centred on it, 36 long across the seam
/// and 2 thick along it.
///
/// `axis` is the axis the panes are laid out along, so `Axis::Vertical` (panes
/// stacked) is a horizontal seam with a wide grip and `Axis::Horizontal` (panes
/// side by side) is a vertical seam with the grip turned upright. Elements that
/// paint their own quads, such as the pane group, call this; everything else
/// draws a [`SplitGrip`].
pub fn split_grip_bounds(strip: Bounds<Pixels>, axis: Axis) -> Bounds<Pixels> {
    let size = Size::default()
        .apply_along(axis, |_| px(metrics::GRIP_THICKNESS))
        .apply_along(axis.invert(), |_| px(metrics::GRIP_LENGTH));
    let center = strip.center();
    Bounds {
        origin: point(center.x - size.width / 2., center.y - size.height / 2.),
        size,
    }
}

/// The grip's colour: the selected-border grey at rest, the focus grey while the
/// pointer is over the seam or it is being dragged.
pub fn split_grip_color(highlighted: bool, cx: &App) -> Hsla {
    let colors = cx.theme().colors();
    if highlighted {
        colors.border_focused
    } else {
        colors.border_selected
    }
}

/// What the strip behind the grip is painted with, if anything.
///
/// Most seams are a gap between two surfaces, and the strip in the window
/// background is what fills that gap. A dock's handle instead lies over the
/// dock's own card, and a painted strip there covers the card's border and its
/// rounded corners.
pub fn split_grip_strip_background(paints_strip: bool, cx: &App) -> Option<Hsla> {
    paints_strip.then(|| cx.theme().colors().background)
}

/// The mark on a resizable split: a 6px strip in the window background with a
/// small rounded bar centred on it, so the seam reads as something to grab.
///
/// Put it where a split's resize handle is. The strip is 6px thick along `axis`
/// and fills the seam across it; the grip brightens while the pointer is over the
/// strip, or while `highlighted` is set, which the caller sets for the length of
/// a drag because the pointer leaves the strip then.
#[derive(IntoElement)]
pub struct SplitGrip {
    axis: Axis,
    highlighted: bool,
    paints_strip: bool,
}

impl SplitGrip {
    /// A grip for a seam between panes laid out along `axis`.
    pub fn new(axis: Axis) -> Self {
        Self {
            axis,
            highlighted: false,
            paints_strip: true,
        }
    }

    /// Draws only the bar, leaving whatever is under the strip visible. For a
    /// handle that lies over a surface rather than in a gap between two.
    pub fn without_strip(mut self) -> Self {
        self.paints_strip = false;
        self
    }

    pub fn highlighted(mut self, highlighted: bool) -> Self {
        self.highlighted = highlighted;
        self
    }
}

impl RenderOnce for SplitGrip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors();
        let hover_color = colors.border_focused;
        let (grip_width, grip_height) = match self.axis {
            Axis::Vertical => (metrics::GRIP_LENGTH, metrics::GRIP_THICKNESS),
            Axis::Horizontal => (metrics::GRIP_THICKNESS, metrics::GRIP_LENGTH),
        };

        div()
            .debug_selector(|| "SPLIT_GRIP".to_string())
            .group(GROUP)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .when_some(
                split_grip_strip_background(self.paints_strip, cx),
                |strip, background| strip.bg(background),
            )
            .map(|strip| match self.axis {
                Axis::Vertical => strip.w_full().h(px(metrics::SIZE)),
                Axis::Horizontal => strip.h_full().w(px(metrics::SIZE)),
            })
            .child(
                div()
                    .debug_selector(|| "SPLIT_GRIP_BAR".to_string())
                    .w(px(grip_width))
                    .h(px(grip_height))
                    .flex_none()
                    .rounded(px(metrics::GRIP_RADIUS))
                    .bg(split_grip_color(self.highlighted, cx))
                    .when(!self.highlighted, |bar| {
                        bar.group_hover(GROUP, move |style| style.bg(hover_color))
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::styles::test_support::{APPEARANCES, use_appearance};
    use gpui::{TestAppContext, size};

    fn strip(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(width), px(height)),
        }
    }

    #[test]
    fn a_grip_on_a_horizontal_seam_is_36_wide_and_2_tall() {
        assert_eq!(
            split_grip_bounds(strip(0., 197., 1280., 6.), Axis::Vertical),
            strip(622., 199., 36., 2.)
        );
    }

    #[test]
    fn a_grip_on_a_vertical_seam_stands_upright() {
        assert_eq!(
            split_grip_bounds(strip(637., 0., 6., 760.), Axis::Horizontal),
            strip(639., 362., 2., 36.)
        );
    }

    struct Seam {
        axis: Axis,
    }

    impl Render for Seam {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(300.))
                .h(px(300.))
                .child(SplitGrip::new(self.axis))
        }
    }

    #[gpui::test]
    fn the_grip_element_is_a_six_pixel_strip_with_the_bar_centred_on_it(cx: &mut TestAppContext) {
        cx.update(|cx| use_appearance(cx, theme::Appearance::Dark));
        for (axis, strip_size, bar_size) in [
            (
                Axis::Vertical,
                size(px(300.), px(6.)),
                size(px(36.), px(2.)),
            ),
            (
                Axis::Horizontal,
                size(px(6.), px(300.)),
                size(px(2.), px(36.)),
            ),
        ] {
            let (_, cx) = cx.add_window_view(|_, _| Seam { axis });
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            let strip = cx.debug_bounds("SPLIT_GRIP").expect("the strip is drawn");
            let bar = cx.debug_bounds("SPLIT_GRIP_BAR").expect("the bar is drawn");
            assert_eq!(strip.size, strip_size, "{axis:?}");
            assert_eq!(bar.size, bar_size, "{axis:?}");
            assert_eq!(bar.center(), strip.center(), "{axis:?}");
        }
    }

    #[gpui::test]
    fn only_a_grip_without_a_strip_leaves_the_strip_unpainted(cx: &mut TestAppContext) {
        for appearance in APPEARANCES {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                assert_eq!(
                    split_grip_strip_background(true, cx),
                    Some(cx.theme().colors().background)
                );
                assert_eq!(
                    split_grip_strip_background(false, cx),
                    None,
                    "a handle over a card must not paint over its border"
                );
            });
        }
    }

    #[gpui::test]
    fn the_grip_brightens_when_highlighted(cx: &mut TestAppContext) {
        for appearance in APPEARANCES {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                let colors = cx.theme().colors();
                assert_eq!(split_grip_color(false, cx), colors.border_selected);
                assert_eq!(split_grip_color(true, cx), colors.border_focused);
            });
        }
    }
}
