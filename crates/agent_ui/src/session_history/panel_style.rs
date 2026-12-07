//! The panel's own pieces of the design: the count pill, the chips under a
//! session, and the colours both read.

use gpui::{FontWeight, Hsla};
use ui::design_metrics::{badge, panel};
use ui::{Icon, IconName, IconSize, prelude::*};

/// What a chip under a session draws with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ChipColors {
    pub fill: Hsla,
    pub border: Hsla,
    pub text: Color,
}

impl ChipColors {
    /// A selected chip looks like the active segment of a segmented control;
    /// any other is a hairline outline with muted words.
    pub(crate) fn resolve(selected: bool, cx: &App) -> Self {
        let colors = cx.theme().colors();
        if selected {
            Self {
                fill: colors.element_selected,
                border: colors.border_focused,
                text: Color::Default,
            }
        } else {
            Self {
                fill: gpui::transparent_black(),
                border: colors.border_selected,
                text: Color::Muted,
            }
        }
    }
}

/// How many sessions an agent or a project holds: a raised pill with the count in
/// muted 11px.
pub(crate) fn count_pill(count: usize, cx: &App) -> impl IntoElement {
    div()
        .flex_none()
        .px(px(badge::COUNT_RADIUS - 3.))
        .rounded(px(badge::COUNT_RADIUS))
        .bg(cx.theme().colors().element_background)
        .child(
            Label::new(count.to_string())
                .size(LabelSize::XSmall)
                .color(Color::Muted),
        )
}

/// A chip under a session's facts: "Open", the worktree, the branch.
pub(crate) fn session_chip(
    label: impl Into<SharedString>,
    icon: Option<IconName>,
    selected: bool,
    colour: Option<Color>,
    cx: &App,
) -> impl IntoElement {
    let chip = ChipColors::resolve(selected, cx);
    let text = colour.unwrap_or(chip.text);
    h_flex()
        .min_w_0()
        .gap_1()
        .px(px(panel::SESSION_CHIP_PADDING_X))
        .py(px(panel::SESSION_CHIP_PADDING_Y))
        .rounded(px(badge::CHIP_RADIUS))
        .border_1()
        .border_color(chip.border)
        .bg(chip.fill)
        .overflow_hidden()
        .children(icon.map(|icon| Icon::new(icon).size(IconSize::XSmall).color(text)))
        .child(
            Label::new(label)
                .size(LabelSize::XSmall)
                .color(text)
                .when(selected, |label| label.weight(FontWeight::MEDIUM))
                .truncate(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    fn use_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let settings_store = settings::SettingsStore::test(cx);
            cx.set_global(settings_store);
            theme_settings::init(theme::LoadThemes::JustBase, cx);
        });
    }

    #[gpui::test]
    fn a_selected_chip_is_the_active_segment_and_the_rest_are_outlines(cx: &mut TestAppContext) {
        use_theme(cx);
        cx.update(|cx| {
            let colors = cx.theme().colors().clone();
            let selected = ChipColors::resolve(true, cx);
            assert_eq!(selected.fill, colors.element_selected);
            assert_eq!(selected.border, colors.border_focused);
            assert_eq!(selected.text, Color::Default);

            let idle = ChipColors::resolve(false, cx);
            assert_eq!(idle.fill, gpui::transparent_black());
            assert_eq!(idle.border, colors.border_selected);
            assert_eq!(idle.text, Color::Muted);
        });
    }
}
