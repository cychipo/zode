use gpui::{AnyView, ClickEvent, Hsla, MouseButton, hsla};

use crate::prelude::*;

/// One of the three dots at the start of a macOS-style title bar.
///
/// At rest a dot is the strong border colour, as the design draws it. While the
/// pointer is over the `group` the dots share, each takes its own `color` and
/// fades its glyph in, so hovering one reveals all three -- as a macOS window
/// does -- and revealing it never changes a dot's size. A dot with no handler
/// stays in a neutral colour and does nothing, the way macOS greys out a
/// control a window does not offer.
///
/// The debug selector carries the id, which is what tests find a dot by.
pub fn window_control(
    id: &'static str,
    group: &'static str,
    color: Hsla,
    glyph: IconName,
    tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
    cx: &App,
) -> impl IntoElement {
    let enabled = on_click.is_some();
    let fill = resting_fill(enabled, cx);
    div().debug_selector(move || id.into()).child(
        div()
            .id(id)
            .size(px(crate::design_metrics::floating_window::DOT_SIZE))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(fill)
            .when(enabled, |dot| {
                // The dots sit on a title bar that moves its window on a press,
                // and a press that drifts a pixel would move it instead of
                // clicking the dot.
                dot.cursor_pointer()
                    .group_hover(group, move |style| style.bg(color))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            })
            .tooltip(tooltip)
            .when_some(on_click, |dot, on_click| dot.on_click(on_click))
            .child(
                div()
                    .opacity(0.)
                    .when(enabled, |glyph| {
                        glyph.group_hover(group, |style| style.opacity(1.))
                    })
                    .child(
                        Icon::new(glyph)
                            .size(IconSize::Custom(rems(0.5)))
                            .color(Color::Custom(hsla(0., 0., 0., 0.6))),
                    ),
            ),
    )
}

/// What a dot is painted while the pointer is away: the strong border colour
/// when it does something, the plain border when it does not.
fn resting_fill(enabled: bool, cx: &App) -> Hsla {
    let colors = cx.theme().colors();
    if enabled {
        colors.border_focused
    } else {
        colors.border
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::styles::test_support::{APPEARANCES, use_appearance};

    #[gpui::test]
    fn a_dot_rests_in_the_strong_border_and_a_disabled_one_in_the_plain_border(
        cx: &mut TestAppContext,
    ) {
        for appearance in APPEARANCES {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                let colors = cx.theme().colors().clone();
                assert_eq!(
                    resting_fill(true, cx),
                    colors.border_focused,
                    "{appearance:?}"
                );
                assert_eq!(resting_fill(false, cx), colors.border, "{appearance:?}");
            });
        }
    }
}
