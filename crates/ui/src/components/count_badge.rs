use gpui::FontWeight;

use crate::design_metrics::badge as metrics;
use crate::prelude::*;

/// A small, pill-shaped badge that displays a numeric count.
///
/// The count is capped at 99 and displayed as "99+" beyond that.
#[derive(IntoElement, RegisterComponent)]
pub struct CountBadge {
    count: usize,
}

impl CountBadge {
    pub fn new(count: usize) -> Self {
        Self { count }
    }
}

/// The label a count is drawn as: capped at 99.
fn count_label(count: usize) -> String {
    if count > 99 {
        "99+".to_string()
    } else {
        count.to_string()
    }
}

impl RenderOnce for CountBadge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors();

        h_flex()
            .absolute()
            .top_0()
            .right_0()
            .h(px(metrics::COUNT_HEIGHT))
            .min_w(px(metrics::COUNT_HEIGHT))
            .px(px(5.))
            .rounded(px(metrics::COUNT_RADIUS))
            .justify_center()
            .text_center()
            .border_1()
            .border_color(colors.border_selected)
            .bg(colors.element_background)
            .child(
                Label::new(count_label(self.count))
                    .size(LabelSize::Custom(rems_from_px(10.5)))
                    .weight(FontWeight::MEDIUM),
            )
    }
}

impl Component for CountBadge {
    fn scope() -> ComponentScope {
        ComponentScope::Status
    }

    fn description() -> Option<&'static str> {
        Some("A small, pill-shaped badge that displays a numeric count.")
    }

    fn preview(_window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let container = || {
            div()
                .relative()
                .size_8()
                .border_1()
                .border_color(cx.theme().colors().border)
                .bg(cx.theme().colors().background)
        };

        Some(
            v_flex()
                .gap_6()
                .child(example_group_with_title(
                    "Count Badge",
                    vec![
                        single_example(
                            "Basic Count",
                            container().child(CountBadge::new(3)).into_any_element(),
                        ),
                        single_example(
                            "Capped Count",
                            container().child(CountBadge::new(150)).into_any_element(),
                        ),
                    ],
                ))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_over_ninety_nine_reads_ninety_nine_plus() {
        assert_eq!(count_label(0), "0");
        assert_eq!(count_label(99), "99");
        assert_eq!(count_label(100), "99+");
    }
}
