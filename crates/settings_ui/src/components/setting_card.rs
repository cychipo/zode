use gpui::{Div, Hsla, Stateful, relative};
use ui::design_metrics::settings as metrics;
use ui::prelude::*;

/// The colours of the card a section's rows share: the editor fill, one outline
/// round the whole card and a hairline between the rows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardColors {
    pub fill: Hsla,
    pub border: Hsla,
}

impl CardColors {
    pub fn resolve(cx: &App) -> Self {
        let colors = cx.theme().colors();
        Self {
            fill: colors.editor_background,
            border: colors.border,
        }
    }
}

/// Where a row sits in its section's card. The first row carries the top
/// corners and edge, the last the bottom ones, and every row after the first a
/// hairline above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowPosition {
    pub first: bool,
    pub last: bool,
}

/// One row of a section's card.
///
/// The settings page is a flat virtual list, so a card cannot be a container:
/// every row draws its own side edges, and the first and last close the outline.
pub fn card_row(row: Stateful<Div>, position: RowPosition, colors: CardColors) -> Stateful<Div> {
    let radius = px(metrics::CARD_RADIUS);
    row.w_full()
        .min_w_0()
        .items_center()
        .gap(rems_from_px(metrics::ROW_GAP))
        .px(rems_from_px(metrics::ROW_PADDING_X))
        .py(rems_from_px(metrics::ROW_PADDING_Y))
        .bg(colors.fill)
        .border_color(colors.border)
        .border_l_1()
        .border_r_1()
        .when(!position.first, |this| this.border_t_1())
        .when(position.first, |this| this.border_t_1().rounded_t(radius))
        .when(position.last, |this| this.border_b_1().rounded_b(radius))
}

/// The grey line under a setting's title, at the design's 1.45 line height.
pub fn description(text: impl Into<SharedString>) -> Div {
    div()
        .line_height(relative(metrics::DESCRIPTION_LINE_HEIGHT))
        .child(
            Label::new(text)
                .size(LabelSize::Small)
                .color(Color::Muted)
                .render_code_spans(),
        )
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;
    use theme::{Appearance, DEFAULT_DARK_THEME, DEFAULT_LIGHT_THEME, GlobalTheme, ThemeRegistry};

    use super::*;

    #[gpui::test]
    fn a_card_is_the_editor_fill_with_a_plain_border_in_both_appearances(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let store = settings::SettingsStore::test(cx);
            cx.set_global(store);
            theme_settings::init(theme::LoadThemes::JustBase, cx);
            for (appearance, name) in [
                (Appearance::Dark, DEFAULT_DARK_THEME),
                (Appearance::Light, DEFAULT_LIGHT_THEME),
            ] {
                let theme = ThemeRegistry::global(cx)
                    .get(name)
                    .expect("the base themes are registered");
                GlobalTheme::update_theme(cx, std::sync::Arc::new((*theme).clone()));
                let colors = cx.theme().colors().clone();
                assert_eq!(
                    CardColors::resolve(cx),
                    CardColors {
                        fill: colors.editor_background,
                        border: colors.border,
                    },
                    "{appearance:?}"
                );
            }
        });
    }
}
